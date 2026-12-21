use anyhow::{Context, Result};
use bollard::query_parameters::{
    ListContainersOptionsBuilder, RestartContainerOptionsBuilder, StartContainerOptions,
    StatsOptionsBuilder, StopContainerOptionsBuilder,
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use futures_util::{future::join_all, StreamExt};
use othrys_protocol::{Container, ContainerAction};

/// Última leitura de CPU de cada contentor: (uso total do contentor, uso total do sistema), em ns.
type CpuSamples = Arc<Mutex<HashMap<String, (u64, u64)>>>;
/// Portas configuradas de contentores parados (não mudam enquanto o id for o mesmo).
type Bindings = Arc<Mutex<HashMap<String, Vec<String>>>>;

#[derive(Clone)]
pub struct Docker(bollard::Docker, CpuSamples, Bindings);

impl Docker {
    pub fn connect() -> Result<Self> {
        Ok(Self(
            bollard::Docker::connect_with_local_defaults().context("connect to Docker (is docker.sock mounted?)")?,
            Arc::default(),
            Arc::default(),
        ))
    }

    pub fn inner(&self) -> &bollard::Docker {
        &self.0
    }

    pub async fn containers(&self) -> Result<Vec<Container>> {
        let opts = ListContainersOptionsBuilder::default().all(true).build();
        let list = self.0.list_containers(Some(opts)).await?;
        let mut out: Vec<Container> = list
            .into_iter()
            .map(|c| {
                let labels = c.labels.unwrap_or_default();
                let mut ports: Vec<String> = c
                    .ports
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|p| p.public_port.map(|pub_| format!("{}->{}", pub_, p.private_port)))
                    .collect();
                ports.sort();
                ports.dedup();
                // Labels othrys.* e glance.* (as mesmas que o Glance usa), sem prefixo; othrys.* ganha.
                let mut glance: std::collections::BTreeMap<String, String> = labels
                    .iter()
                    .filter_map(|(k, v)| k.strip_prefix("glance.").map(|k| (k.to_string(), v.clone())))
                    .collect();
                glance.extend(labels.iter().filter_map(|(k, v)| k.strip_prefix("othrys.").map(|k| (k.to_string(), v.clone()))));
                Container {
                    glance,
                    id: c.id.unwrap_or_default(),
                    name: c
                        .names
                        .and_then(|n| n.into_iter().next())
                        .map(|n| n.trim_start_matches('/').to_string())
                        .unwrap_or_default(),
                    image: c.image.unwrap_or_default(),
                    state: c.state.map(|s| s.to_string()).unwrap_or_default(),
                    status: c.status.unwrap_or_default(),
                    stack: labels.get("com.docker.compose.project").cloned(),
                    created: c.created.unwrap_or_default(),
                    ports,
                    cpu_pct: None,
                    mem_bytes: None,
                    stack_dir: labels.get("com.docker.compose.project.working_dir").cloned(),
                    stack_files: labels
                        .get("com.docker.compose.project.config_files")
                        .map(|v| v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
                        .unwrap_or_default(),
                    stack_service: labels.get("com.docker.compose.service").cloned(),
                }
            })
            .collect();

        // Contentores parados não mostram portas na lista: lê as configuradas (uma vez por id).
        let missing: Vec<String> = {
            let cache = self.2.lock().unwrap_or_else(|e| e.into_inner());
            out.iter().filter(|c| c.state != "running" && c.ports.is_empty() && !cache.contains_key(&c.id)).map(|c| c.id.clone()).collect()
        };
        for id in missing {
            let ports = match self.0.inspect_container(&id, None::<bollard::query_parameters::InspectContainerOptions>).await {
                Ok(info) => {
                    let mut p: Vec<String> = info
                        .host_config
                        .and_then(|h| h.port_bindings)
                        .unwrap_or_default()
                        .into_iter()
                        .flat_map(|(private, binds)| {
                            let private = private.split('/').next().unwrap_or("").to_string();
                            binds.unwrap_or_default().into_iter().filter_map(move |b| {
                                b.host_port.filter(|h| !h.is_empty()).map(|h| format!("{h}->{private}"))
                            })
                        })
                        .collect();
                    p.sort();
                    p.dedup();
                    p
                }
                Err(_) => Vec::new(),
            };
            self.2.lock().unwrap_or_else(|e| e.into_inner()).insert(id, ports);
        }
        {
            let cache = self.2.lock().unwrap_or_else(|e| e.into_inner());
            for c in out.iter_mut().filter(|c| c.state != "running" && c.ports.is_empty()) {
                if let Some(p) = cache.get(&c.id) {
                    c.ports = p.clone();
                }
            }
        }

        // CPU e RAM só para os que estão a correr, todos em paralelo.
        let stats = join_all(out.iter().map(|c| {
            let running = c.state == "running";
            let id = c.id.clone();
            async move { if running { self.stats(&id).await.ok() } else { None } }
        }))
        .await;
        for (c, s) in out.iter_mut().zip(stats) {
            if let Some((cpu, mem)) = s {
                c.cpu_pct = cpu;
                c.mem_bytes = mem;
            }
        }
        // Esquece contentores que já não existem.
        {
            let mut samples = self.1.lock().unwrap_or_else(|e| e.into_inner());
            samples.retain(|id, _| out.iter().any(|c| &c.id == id));
            self.2.lock().unwrap_or_else(|e| e.into_inner()).retain(|id, _| out.iter().any(|c| &c.id == id));
        }
        out.sort_by(|a, b| a.stack.cmp(&b.stack).then(a.name.cmp(&b.name)));
        Ok(out)
    }

    async fn stats(&self, id: &str) -> Result<(Option<f32>, Option<u64>)> {
        // one_shot: o Docker responde logo, sem esperar 1 s por uma segunda amostra.
        // O CPU % calcula-se entre esta leitura e a anterior (feita há ~10 s).
        let opts = StatsOptionsBuilder::default().stream(false).one_shot(true).build();
        let mut stream = self.0.stats(id, Some(opts));
        let s = stream.next().await.context("no stats")??;

        let cpu = (|| {
            let cur = s.cpu_stats.as_ref()?;
            let total = cur.cpu_usage.as_ref()?.total_usage?;
            let system = cur.system_cpu_usage?;
            let cpus = cur.online_cpus.unwrap_or(1).max(1) as f64;
            let prev = self.1.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_string(), (total, system));
            let (ptotal, psystem) = prev?;
            let cpu_delta = total.checked_sub(ptotal)? as f64;
            let sys_delta = system.checked_sub(psystem)? as f64;
            (sys_delta > 0.0).then(|| (cpu_delta / sys_delta * cpus * 100.0) as f32)
        })();

        let mem = (|| {
            let m = s.memory_stats.as_ref()?;
            let usage = m.usage?;
            // Igual ao `docker stats`: descontar a cache de ficheiros inativa.
            let inactive = m
                .stats
                .as_ref()
                .and_then(|st| st.get("inactive_file").or_else(|| st.get("total_inactive_file")).copied())
                .unwrap_or(0);
            Some(usage.saturating_sub(inactive))
        })();

        Ok((cpu, mem))
    }

    pub async fn action(&self, id: &str, action: ContainerAction) -> Result<()> {
        match action {
            ContainerAction::Start => {
                self.0.start_container(id, None::<StartContainerOptions>).await?;
            }
            ContainerAction::Stop => {
                self.0.stop_container(id, Some(StopContainerOptionsBuilder::default().t(20).build())).await?;
            }
            ContainerAction::Restart => {
                self.0.restart_container(id, Some(RestartContainerOptionsBuilder::default().t(20).build())).await?;
            }
        }
        Ok(())
    }
}
