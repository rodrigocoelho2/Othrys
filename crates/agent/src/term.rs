//! Terminais: um shell no nó (via nsenter no PID 1 do host) ou `docker exec` num contentor.
//! Os bytes vão e vêm em base64 pela ligação WebSocket ao hub.

use std::{
    collections::HashMap,
    io::{Read, Write},
    sync::{Arc, Mutex},
};

use anyhow::{Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use bollard::{
    exec::{CreateExecOptions, ResizeExecOptions, StartExecResults},
};
use futures_util::StreamExt;
use othrys_protocol::{AgentMsg, TermTarget};
use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use tokio::{io::AsyncWriteExt, sync::mpsc};
use tracing::{info, warn};

pub(crate) enum Ctl {
    Input(Vec<u8>),
    Resize(u16, u16),
}

#[derive(Clone, Default)]
pub struct Terminals(Arc<Mutex<HashMap<String, mpsc::UnboundedSender<Ctl>>>>);

pub struct TermConfig {
    /// Comando do shell do nó. Por omissão: entra no host com nsenter e faz login como OTHRYS_SHELL_USER.
    pub host_cmd: Vec<String>,
}

impl TermConfig {
    pub fn from_env() -> Self {
        let host_cmd = match std::env::var("OTHRYS_SHELL_CMD").ok().filter(|s| !s.trim().is_empty()) {
            Some(cmd) => cmd.split_whitespace().map(str::to_string).collect(),
            None => {
                let mut c: Vec<String> = ["nsenter", "-t", "1", "-m", "-u", "-i", "-n", "-p", "--"].iter().map(|s| s.to_string()).collect();
                match std::env::var("OTHRYS_SHELL_USER").ok().filter(|s| !s.trim().is_empty()) {
                    // `su - user -c …` tira o terminal ao comando (sem job control, e o sudo não pede password).
                    // Com `su --pty` há terminal próprio; aí abre-se um bash interativo, que lê o ~/.bashrc
                    // (aliases como o `git` via alpine/git), como no SSH. Sem --pty, fica o `su -` normal.
                    Some(user) => c.extend([
                        "/bin/sh".into(),
                        "-c".into(),
                        "if su --help 2>&1 | grep -q -- '--pty'; then exec su -P - \"$1\" -c 'command -v bash >/dev/null 2>&1 && exec bash -i || exec sh -i'; else exec su - \"$1\"; fi".into(),
                        "sh".into(),
                        user,
                    ]),
                    None => c.extend(["/bin/sh".into(), "-l".into()]),
                }
                c
            }
        };
        Self { host_cmd }
    }
}

impl Terminals {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, mpsc::UnboundedSender<Ctl>>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn input(&self, session: &str, data: &str) {
        if let (Some(tx), Ok(bytes)) = (self.lock().get(session), STANDARD.decode(data)) {
            let _ = tx.send(Ctl::Input(bytes));
        }
    }

    pub fn resize(&self, session: &str, cols: u16, rows: u16) {
        if let Some(tx) = self.lock().get(session) {
            let _ = tx.send(Ctl::Resize(cols, rows));
        }
    }

    /// Fechar = largar o canal; a sessão termina o processo sozinha.
    pub fn close(&self, session: &str) {
        self.lock().remove(session);
    }

    /// Uma sessão só de saída (ex.: docker compose): o canal fecha quando o hub a fecha.
    pub(crate) fn register(&self, session: &str) -> mpsc::UnboundedReceiver<Ctl> {
        let (tx, rx) = mpsc::unbounded_channel();
        self.lock().insert(session.to_string(), tx);
        rx
    }

    pub(crate) fn unregister(&self, session: &str) {
        self.lock().remove(session);
    }

    pub fn close_all(&self) {
        self.lock().clear();
    }

    pub fn open(
        &self,
        session: String,
        target: TermTarget,
        cols: u16,
        rows: u16,
        cfg: &TermConfig,
        docker: Option<crate::docker::Docker>,
        out: mpsc::Sender<AgentMsg>,
    ) {
        let (tx, rx) = mpsc::unbounded_channel();
        self.lock().insert(session.clone(), tx);
        let terms = self.clone();
        let host_cmd = cfg.host_cmd.clone();
        tokio::spawn(async move {
            info!(%session, ?target, "terminal opened");
            let result = match target {
                TermTarget::Host => host(&session, host_cmd, cols, rows, rx, out.clone()).await,
                TermTarget::Container { id } => match docker {
                    Some(d) => container(&session, d.inner(), &id, cols, rows, rx, out.clone()).await,
                    None => Err(anyhow::anyhow!("Docker is not available on this node")),
                },
            };
            terms.lock().remove(&session);
            let message = match result {
                Ok(()) => "session ended".to_string(),
                Err(e) => {
                    warn!(%session, "terminal: {e:#}");
                    format!("{e:#}")
                }
            };
            let _ = out.send(AgentMsg::TermExit { session, message }).await;
        });
    }
}

impl Terminals {
    /// Logs do contentor em direto (últimas `tail` linhas e depois tudo o que vier). Fecha com TermClose.
    pub fn open_logs(&self, session: String, docker: Option<crate::docker::Docker>, id: String, tail: u32, out: mpsc::Sender<AgentMsg>) {
        let (tx, mut rx) = mpsc::unbounded_channel();
        self.lock().insert(session.clone(), tx);
        let terms = self.clone();
        tokio::spawn(async move {
            let result: Result<()> = async {
                let docker = docker.ok_or_else(|| anyhow::anyhow!("Docker is not available on this node"))?;
                let opts = bollard::query_parameters::LogsOptionsBuilder::default()
                    .follow(true)
                    .stdout(true)
                    .stderr(true)
                    .timestamps(true)
                    .tail(&tail.clamp(10, 5000).to_string())
                    .build();
                let mut stream = docker.inner().logs(&id, Some(opts));
                loop {
                    tokio::select! {
                        chunk = stream.next() => match chunk {
                            Some(Ok(log)) => { if out.send(output(&session, &log.into_bytes())).await.is_err() { break; } }
                            Some(Err(e)) => return Err(e.into()),
                            None => break,
                        },
                        ctl = rx.recv() => if ctl.is_none() { break },
                    }
                }
                Ok(())
            }
            .await;
            terms.lock().remove(&session);
            let message = match result {
                Ok(()) => "log stream ended".to_string(),
                Err(e) => format!("{e:#}"),
            };
            let _ = out.send(AgentMsg::TermExit { session, message }).await;
        });
    }
}

pub(crate) fn output(session: &str, bytes: &[u8]) -> AgentMsg {
    AgentMsg::TermOutput { session: session.to_string(), data: STANDARD.encode(bytes) }
}

async fn host(
    session: &str,
    cmd: Vec<String>,
    cols: u16,
    rows: u16,
    mut rx: mpsc::UnboundedReceiver<Ctl>,
    out: mpsc::Sender<AgentMsg>,
) -> Result<()> {
    let pty = native_pty_system();
    let pair = pty.openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 }).context("open pty")?;
    let mut builder = CommandBuilder::new(&cmd[0]);
    builder.args(&cmd[1..]);
    builder.env("TERM", "xterm-256color");
    let mut child = pair.slave.spawn_command(builder).with_context(|| format!("start {}", cmd.join(" ")))?;
    drop(pair.slave);

    let mut reader = pair.master.try_clone_reader()?;
    let mut writer = pair.master.take_writer()?;
    let master = Arc::new(Mutex::new(pair.master));

    // Leitura bloqueante numa thread própria.
    let s = session.to_string();
    let out2 = out.clone();
    let reader_task = tokio::task::spawn_blocking(move || {
        let mut buf = [0u8; 16 * 1024];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if out2.blocking_send(output(&s, &buf[..n])).is_err() {
                        break;
                    }
                }
            }
        }
    });

    let mut killer = child.clone_killer();
    let wait = tokio::task::spawn_blocking(move || child.wait());
    tokio::pin!(wait);

    loop {
        tokio::select! {
            ctl = rx.recv() => match ctl {
                Some(Ctl::Input(b)) => {
                    if writer.write_all(&b).and_then(|_| writer.flush()).is_err() { break; }
                }
                Some(Ctl::Resize(c, r)) => {
                    let _ = master.lock().unwrap_or_else(|e| e.into_inner()).resize(PtySize { rows: r, cols: c, pixel_width: 0, pixel_height: 0 });
                }
                // O hub fechou a sessão.
                None => { let _ = killer.kill(); break; }
            },
            _ = &mut wait => break,
        }
    }
    let _ = reader_task.await;
    Ok(())
}

async fn container(
    session: &str,
    docker: &bollard::Docker,
    id: &str,
    cols: u16,
    rows: u16,
    mut rx: mpsc::UnboundedReceiver<Ctl>,
    out: mpsc::Sender<AgentMsg>,
) -> Result<()> {
    let exec = docker
        .create_exec(
            id,
            CreateExecOptions {
                attach_stdin: Some(true),
                attach_stdout: Some(true),
                attach_stderr: Some(true),
                tty: Some(true),
                env: Some(vec!["TERM=xterm-256color".to_string()]),
                // bash se existir, senão sh.
                cmd: Some(vec!["/bin/sh".to_string(), "-c".to_string(), "command -v bash >/dev/null 2>&1 && exec bash || exec sh".to_string()]),
                ..Default::default()
            },
        )
        .await
        .context("create exec")?;
    let StartExecResults::Attached { output: mut stream, mut input } = docker.start_exec(&exec.id, None).await? else {
        anyhow::bail!("exec did not attach");
    };
    let _ = docker.resize_exec(&exec.id, ResizeExecOptions { height: rows, width: cols }).await;

    loop {
        tokio::select! {
            chunk = stream.next() => match chunk {
                Some(Ok(log)) => {
                    if out.send(output(session, &log.into_bytes())).await.is_err() { break; }
                }
                _ => break,
            },
            ctl = rx.recv() => match ctl {
                Some(Ctl::Input(b)) => { if input.write_all(&b).await.is_err() { break; } let _ = input.flush().await; }
                Some(Ctl::Resize(c, r)) => { let _ = docker.resize_exec(&exec.id, ResizeExecOptions { height: r, width: c }).await; }
                None => {
                    // Manda sair o shell; o processo do exec acaba quando o stdin fecha.
                    let _ = input.write_all(b"\x04").await;
                    break;
                }
            },
        }
    }
    Ok(())
}
