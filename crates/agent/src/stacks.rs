//! Stacks do docker compose: ler e gravar os ficheiros compose e correr `docker compose` no nó.
//!
//! O agente corre num contentor com `pid: host`, por isso vê os ficheiros do nó em /proc/1/root
//! (não é preciso montar cada pasta) e corre o `docker compose` do próprio nó com nsenter.
//! Os caminhos vêm sempre dos labels do compose nos contentores, nunca do hub.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Stdio,
};

use anyhow::{anyhow, bail, Context, Result};
use bollard::query_parameters::ListContainersOptionsBuilder;
use othrys_protocol::{AgentMsg, StackAction, StackFile, StackOp, StackReply};
use tokio::{io::AsyncReadExt, sync::mpsc};

use crate::docker::Docker;

/// O que os labels dizem de uma stack.
struct Project {
    dir: String,
    files: Vec<String>,
    env_files: Vec<String>,
    /// Destino → origem das pastas montadas em contentores (para stacks do Portainer: /data/compose/N).
    mounts: Vec<(String, String)>,
    /// A stack inclui o próprio agente: correr compose nela matava o comando a meio.
    is_self: bool,
}

/// Caminho no nó visto de dentro do contentor do agente.
pub fn host_path(p: &str) -> PathBuf {
    let host = Path::new("/proc/1/root").join(p.trim_start_matches('/'));
    if Path::new("/proc/1/root/").is_dir() && host.parent().is_some_and(|d| d.exists()) {
        host
    } else {
        PathBuf::from(p)
    }
}

/// Caminho real no nó: um ficheiro de uma stack do Portainer está dentro do volume dele
/// (ex.: /data/compose/12 dentro do contentor = /opt/docker/portainer/data/compose/12 no nó).
fn resolve(p: &str, mounts: &[(String, String)]) -> String {
    if host_path(p).exists() {
        return p.to_string();
    }
    let mut best: Option<(&str, &str)> = None;
    for (dest, src) in mounts {
        let inside = p == dest || p.starts_with(&format!("{}/", dest.trim_end_matches('/')));
        if inside && best.is_none_or(|(d, _)| dest.len() > d.len()) {
            best = Some((dest, src));
        }
    }
    match best {
        Some((dest, src)) => format!("{}{}", src.trim_end_matches('/'), &p[dest.len()..]),
        None => p.to_string(),
    }
}

fn split(v: Option<&String>) -> Vec<String> {
    v.map(|v| v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()).unwrap_or_default()
}

async fn project(docker: &Docker, name: &str) -> Result<Project> {
    let list = docker.inner().list_containers(Some(ListContainersOptionsBuilder::default().all(true).build())).await?;
    let mut found: Option<HashMap<String, String>> = None;
    let mut mounts = Vec::new();
    let mut is_self = false;
    let me = std::env::var("HOSTNAME").unwrap_or_default();
    for c in &list {
        for m in c.mounts.iter().flatten() {
            if let (Some(d), Some(s)) = (&m.destination, &m.source) {
                if !s.is_empty() && d != "/" {
                    mounts.push((d.clone(), s.clone()));
                }
            }
        }
        let labels = c.labels.clone().unwrap_or_default();
        if labels.get("com.docker.compose.project").map(String::as_str) == Some(name) {
            let id = c.id.as_deref().unwrap_or("");
            if (!me.is_empty() && id.starts_with(&me)) || c.image.as_deref().is_some_and(|i| i.starts_with("othrys-agent")) {
                is_self = true;
            }
            if found.is_none() {
                found = Some(labels);
            }
        }
    }
    let labels = found.ok_or_else(|| anyhow!("no containers of the stack {name} on this node"))?;
    let files = split(labels.get("com.docker.compose.project.config_files"));
    if files.is_empty() {
        bail!("{name} has no compose file labels (was it started with docker compose?)");
    }
    Ok(Project {
        dir: labels.get("com.docker.compose.project.working_dir").cloned().unwrap_or_default(),
        files,
        env_files: split(labels.get("com.docker.compose.project.environment_file")),
        mounts,
        is_self,
    })
}

fn mtime(p: &Path) -> i64 {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub async fn run_op(docker: Option<Docker>, op: StackOp) -> Result<StackReply> {
    let docker = docker.ok_or_else(|| anyhow!("Docker is not available on this node"))?;
    match op {
        StackOp::Read { project: name } => {
            let p = project(&docker, &name).await?;
            let mut files = Vec::new();
            let mut missing = false;
            for f in &p.files {
                let real = host_path(&resolve(f, &p.mounts));
                match std::fs::read(&real) {
                    Ok(bytes) if bytes.len() <= 1024 * 1024 => files.push(StackFile { path: f.clone(), data: String::from_utf8_lossy(&bytes).into_owned(), mtime: mtime(&real) }),
                    Ok(_) => bail!("{f} is bigger than 1 MB"),
                    Err(_) => missing = true,
                }
            }
            let note = if missing {
                Some("Some compose files of this stack are not on this node's disk (a Portainer stack on a Portainer Agent keeps them inside its container). Edit it in Portainer.".into())
            } else if p.is_self {
                Some("This is Cronos itself: running compose here would stop the agent half way. Update it with scripts/update.sh on Atlas.".into())
            } else if p.dir.starts_with("/data/compose/") {
                Some("Portainer stack: you edit the same file Portainer shows. Environment variables set in Portainer stay in Portainer.".into())
            } else {
                None
            };
            Ok(StackReply::Files { project: name, dir: p.dir, files, env_files: p.env_files, editable: !missing && !p.is_self, note })
        }
        StackOp::Write { project: name, file, data } => {
            let p = project(&docker, &name).await?;
            if p.is_self {
                bail!("Cronos's own stack is updated with scripts/update.sh");
            }
            if !p.files.iter().any(|f| f == &file) {
                bail!("{file} is not a compose file of {name}");
            }
            if data.len() > 1024 * 1024 {
                bail!("the file is bigger than 1 MB");
            }
            let doc: serde_yaml::Value = serde_yaml::from_str(&data).map_err(|e| anyhow!("not valid YAML: {e}"))?;
            if !doc.as_mapping().is_some_and(|m| m.contains_key("services") || m.contains_key("include")) {
                bail!("a compose file needs a services: section");
            }
            let real = host_path(&resolve(&file, &p.mounts));
            if !real.exists() {
                bail!("{file} is not on this node's disk");
            }
            // Guarda a versão anterior ao lado, para poderes voltar atrás.
            let bak = real.with_file_name(format!("{}.bak", real.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
            let _ = std::fs::copy(&real, &bak);
            let target = real.clone();
            tokio::task::spawn_blocking(move || crate::files::write_atomic(&target, data.as_bytes(), false)).await??;
            Ok(StackReply::Saved { file, mtime: mtime(&real) })
        }
    }
}

/// `docker compose <action>` no nó, com a saída para o hub. Termina com TermExit "exit 0" (ou o erro).
pub fn run(terms: &crate::term::Terminals, session: String, docker: Option<Docker>, name: String, action: StackAction, out: mpsc::Sender<AgentMsg>) {
    let mut ctl = terms.register(&session);
    let terms = terms.clone();
    tokio::spawn(async move {
        let result: Result<String> = async {
            let docker = docker.ok_or_else(|| anyhow!("Docker is not available on this node"))?;
            let p = project(&docker, &name).await?;
            if p.is_self {
                bail!("this is Cronos itself: update it with scripts/update.sh on Atlas");
            }
            let dir = resolve(&p.dir, &p.mounts);
            let mut args: Vec<String> = vec!["compose".into(), "-p".into(), name.clone()];
            for f in &p.files {
                args.push("-f".into());
                args.push(resolve(f, &p.mounts));
            }
            for e in &p.env_files {
                let e = resolve(e, &p.mounts);
                if host_path(&e).exists() {
                    args.push("--env-file".into());
                    args.push(e);
                }
            }
            args.extend(action.args().iter().map(|s| s.to_string()));
            let line = format!("$ cd {dir} && docker {}\n", args.join(" "));
            let _ = out.send(crate::term::output(&session, line.as_bytes())).await;
            // No nó, como root: usa o docker e o compose do próprio nó.
            let script = "cd \"$1\" 2>/dev/null || cd /; shift; exec docker \"$@\" 2>&1";
            // OTHRYS_NSENTER=false: o agente já corre no próprio nó (fora de um contentor).
            let direct = std::env::var("OTHRYS_NSENTER").is_ok_and(|v| v == "false" || v == "0");
            let mut cmd = if direct { tokio::process::Command::new("/bin/sh") } else { tokio::process::Command::new("nsenter") };
            if !direct {
                cmd.args(["-t", "1", "-m", "-u", "-i", "-n", "-p", "--", "/bin/sh"]);
            }
            cmd.args(["-lc", script, "sh"])
                .arg(&dir)
                .args(&args)
                .env("COMPOSE_ANSI", "never")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            let mut child = cmd.spawn().context("start docker compose (nsenter)")?;
            let mut stdout = child.stdout.take().ok_or_else(|| anyhow!("no output"))?;
            let mut stderr = child.stderr.take().ok_or_else(|| anyhow!("no output"))?;
            let (mut a, mut b) = ([0u8; 4096], [0u8; 4096]);
            let (mut open_a, mut open_b) = (true, true);
            while open_a || open_b {
                tokio::select! {
                    n = stdout.read(&mut a), if open_a => match n { Ok(0) | Err(_) => open_a = false, Ok(n) => { let _ = out.send(crate::term::output(&session, &a[..n])).await; } },
                    n = stderr.read(&mut b), if open_b => match n { Ok(0) | Err(_) => open_b = false, Ok(n) => { let _ = out.send(crate::term::output(&session, &b[..n])).await; } },
                    c = ctl.recv() => if c.is_none() { let _ = child.kill().await; bail!("stopped"); },
                }
            }
            let status = child.wait().await?;
            Ok(match status.code() {
                Some(0) => "exit 0".into(),
                Some(c) => format!("exit {c}"),
                None => "killed".into(),
            })
        }
        .await;
        terms.unregister(&session);
        let message = result.unwrap_or_else(|e| format!("{e:#}"));
        let _ = out.send(AgentMsg::TermExit { session, message }).await;
    });
}

#[cfg(test)]
mod tests {
    use super::resolve;

    #[test]
    fn maps_portainer_paths() {
        let mounts = vec![("/data".to_string(), "/opt/docker/portainer/data".to_string()), ("/var/run/docker.sock".to_string(), "/var/run/docker.sock".to_string())];
        assert_eq!(resolve("/data/compose/12/docker-compose.yml", &mounts), "/opt/docker/portainer/data/compose/12/docker-compose.yml");
        assert_eq!(resolve("/database/x.yml", &mounts), "/database/x.yml");
    }
}
