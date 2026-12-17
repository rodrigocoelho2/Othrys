use anyhow::{Context, Result};
use bollard::query_parameters::{
    ListContainersOptionsBuilder, RestartContainerOptionsBuilder, StartContainerOptions,
    StatsOptionsBuilder, StopContainerOptionsBuilder,
};
use futures_util::{future::join_all, StreamExt};
use othrys_protocol::{Container, ContainerAction};

#[derive(Clone)]
pub struct Docker(bollard::Docker);

impl Docker {
    pub fn connect() -> Result<Self> {
        Ok(Self(bollard::Docker::connect_with_local_defaults().context("ligar ao Docker (docker.sock montado?)")?))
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
                Container {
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
                }
            })
            .collect();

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
        out.sort_by(|a, b| a.stack.cmp(&b.stack).then(a.name.cmp(&b.name)));
        Ok(out)
    }

    async fn stats(&self, id: &str) -> Result<(Option<f32>, Option<u64>)> {
        let opts = StatsOptionsBuilder::default().stream(false).one_shot(false).build();
        let mut stream = self.0.stats(id, Some(opts));
        let s = stream.next().await.context("sem estatísticas")??;

        let cpu = (|| {
            let cur = s.cpu_stats.as_ref()?;
            let pre = s.precpu_stats.as_ref()?;
            let cpu_delta = cur.cpu_usage.as_ref()?.total_usage? as f64 - pre.cpu_usage.as_ref()?.total_usage? as f64;
            let sys_delta = cur.system_cpu_usage? as f64 - pre.system_cpu_usage? as f64;
            let cpus = cur.online_cpus.unwrap_or(1).max(1) as f64;
            (sys_delta > 0.0 && cpu_delta >= 0.0).then(|| (cpu_delta / sys_delta * cpus * 100.0) as f32)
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
