//! othrys-agent: corre em cada nó, recolhe métricas e contentores e liga-se ao hub.
//! É o agente que abre a ligação (WebSocket de saída), por isso o nó não precisa
//! de nenhuma porta nova aberta.

mod docker;
mod files;
mod health;
mod schedules;
mod metrics;
mod stacks;
mod term;

use std::time::Duration;

use anyhow::{Context, Result};
use futures_util::{SinkExt, StreamExt};
use othrys_protocol::{AgentMsg, HubMsg, TermTarget};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, http::HeaderValue, Message};
use tracing::{info, warn};

struct Config {
    node: String,
    hub_url: String,
    token: String,
    disks: Vec<String>,
    metrics_every: Duration,
    containers_every: Duration,
    files: files::Files,
    terminal: bool,
    term: term::TermConfig,
    /// Ler e gravar stacks e correr docker compose (OTHRYS_STACKS, por omissão ligado).
    stacks: bool,
    backup_checks: Vec<health::Check>,
    smart: bool,
    /// Serviços do systemd que o quadro de serviços segue (OTHRYS_HOST_SERVICES; por omissão tailscaled).
    host_services: Vec<String>,
    /// Ler as tarefas agendadas (OTHRYS_SCHEDULES, por omissão ligado).
    schedules: bool,
}

impl Config {
    fn from_env() -> Result<Self> {
        let get = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        let secs = |k: &str, d: u64| get(k).and_then(|v| v.parse().ok()).unwrap_or(d);
        Ok(Self {
            node: get("OTHRYS_NODE").context("OTHRYS_NODE is missing (e.g. prometheus)")?,
            hub_url: get("OTHRYS_HUB_URL").unwrap_or_else(|| "ws://127.0.0.1:7780/agent/ws".into()),
            token: get("OTHRYS_AGENT_TOKEN").context("OTHRYS_AGENT_TOKEN is missing: set PROMETHEUS_AGENT_TOKEN in .env")?,
            disks: get("OTHRYS_DISKS")
                .unwrap_or_else(|| "/".into())
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            metrics_every: Duration::from_secs(secs("OTHRYS_METRICS_SECONDS", 2)),
            containers_every: Duration::from_secs(secs("OTHRYS_CONTAINERS_SECONDS", 10)),
            files: files::Files::new(
                &get("OTHRYS_FILE_ROOTS").unwrap_or_default().split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect::<Vec<_>>(),
            ),
            terminal: get("OTHRYS_TERMINAL").map(|v| v != "false" && v != "0").unwrap_or(true),
            term: term::TermConfig::from_env(),
            stacks: get("OTHRYS_STACKS").map(|v| v != "false" && v != "0").unwrap_or(true),
            backup_checks: health::parse_checks(&get("OTHRYS_BACKUP_CHECKS").unwrap_or_default()),
            smart: get("OTHRYS_SMART").map(|v| v != "false" && v != "0").unwrap_or(true),
            host_services: get("OTHRYS_HOST_SERVICES")
                .unwrap_or_else(|| "tailscaled".into())
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && s != "none" && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.@".contains(c)))
                .collect(),
            schedules: get("OTHRYS_SCHEDULES").map(|v| v != "false" && v != "0").unwrap_or(true),
        })
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let cfg = Config::from_env()?;
    // Sem Docker o agente continua a enviar as métricas do nó.
    let docker = match docker::Docker::connect() {
        Ok(d) => Some(d),
        Err(e) => {
            warn!("Docker not available, no container list: {e:#}");
            None
        }
    };
    info!(node = %cfg.node, hub = %cfg.hub_url, "othrys-agent {} starting", env!("CARGO_PKG_VERSION"));

    let mut backoff = 1u64;
    loop {
        match run_session(&cfg, &docker).await {
            Ok(()) => {
                warn!("connection to hub closed; reconnecting");
                backoff = 1;
            }
            Err(e) => warn!("cannot reach hub: {e:#}; retrying in {backoff}s"),
        }
        tokio::time::sleep(Duration::from_secs(backoff)).await;
        backoff = (backoff * 2).min(30);
    }
}

async fn run_session(cfg: &Config, docker: &Option<docker::Docker>) -> Result<()> {
    let mut req = cfg.hub_url.as_str().into_client_request()?;
    req.headers_mut()
        .insert("Authorization", HeaderValue::from_str(&format!("Bearer {}", cfg.token))?);
    let (ws, _) = tokio_tungstenite::connect_async(req).await.context("connect to hub")?;
    let (mut sink, mut stream) = ws.split();
    info!("connected to hub");

    let (tx, mut rx) = mpsc::channel::<AgentMsg>(64);

    let mut info = metrics::node_info(&cfg.node, cfg.files.roots(), cfg.terminal);
    info.stacks = cfg.stacks && docker.is_some();
    tx.send(AgentMsg::Hello(info)).await?;
    let terms = term::Terminals::default();

    // Métricas do nó.
    let metrics_task = {
        let tx = tx.clone();
        let disks = cfg.disks.clone();
        let every = cfg.metrics_every;
        tokio::spawn(async move {
            let mut collector = match metrics::Collector::new(disks) {
                Ok(c) => c,
                Err(e) => {
                    warn!("could not read system metrics: {e:#}");
                    return;
                }
            };
            let mut tick = tokio::time::interval(every);
            loop {
                tick.tick().await;
                let m = collector.sample();
                if tx.send(AgentMsg::Metrics(m)).await.is_err() {
                    break;
                }
            }
        })
    };

    // Contentores (lista rápida sempre; CPU/RAM por contentor em paralelo).
    let (refresh_tx, mut refresh_rx) = mpsc::channel::<()>(4);
    let containers_task = {
        let tx = tx.clone();
        let docker = docker.clone();
        let every = cfg.containers_every;
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(every);
            loop {
                tokio::select! {
                    _ = tick.tick() => {}
                    Some(()) = refresh_rx.recv() => {}
                }
                let Some(docker) = docker.as_ref() else {
                    let _ = tx.send(AgentMsg::Containers { containers: Vec::new() }).await;
                    continue;
                };
                match docker.containers().await {
                    Ok(containers) => {
                        if tx.send(AgentMsg::Containers { containers }).await.is_err() {
                            break;
                        }
                    }
                    Err(e) => warn!("error listing containers: {e:#}"),
                }
            }
        })
    };

    // Discos (SMART de 6 em 6 horas) e backups (de hora a hora).
    let (health_tx, mut health_rx) = mpsc::channel::<()>(2);
    let health_task = {
        let tx = tx.clone();
        let checks = cfg.backup_checks.clone();
        let smart_on = cfg.smart;
        tokio::spawn(async move {
            let mut smart: (Vec<othrys_protocol::DiskHealth>, Option<String>) = (vec![], Some("SMART is off (OTHRYS_SMART=false)".into()));
            let mut smart_at: Option<std::time::Instant> = None;
            let mut tick = tokio::time::interval(Duration::from_secs(3600));
            loop {
                let forced = tokio::select! {
                    _ = tick.tick() => false,
                    Some(()) = health_rx.recv() => true,
                };
                if smart_on && (forced || smart_at.is_none_or(|t| t.elapsed() > Duration::from_secs(6 * 3600))) {
                    smart = tokio::task::spawn_blocking(health::smart).await.unwrap_or_else(|e| (vec![], Some(e.to_string())));
                    smart_at = Some(std::time::Instant::now());
                }
                let checks = checks.clone();
                let s = smart.clone();
                let Ok(h) = tokio::task::spawn_blocking(move || health::collect(&checks, &s)).await else { continue };
                if tx.send(AgentMsg::Health(h)).await.is_err() {
                    break;
                }
            }
        })
    };

    // Tarefas agendadas (de 5 em 5 minutos ou quando o hub pede).
    let (sched_tx, mut sched_rx) = mpsc::channel::<()>(2);
    let sched_task = {
        let tx = tx.clone();
        let docker = docker.clone();
        let on = cfg.schedules;
        tokio::spawn(async move {
            if !on {
                return;
            }
            // Deixa o resto arrancar primeiro.
            tokio::time::sleep(Duration::from_secs(5)).await;
            let mut tick = tokio::time::interval(Duration::from_secs(300));
            loop {
                tokio::select! {
                    _ = tick.tick() => {}
                    Some(()) = sched_rx.recv() => {}
                }
                let s = schedules::collect(docker.clone()).await;
                if tx.send(AgentMsg::Schedules(s)).await.is_err() {
                    break;
                }
            }
        })
    };

    // Serviços do sistema (ex.: tailscaled) para o quadro de serviços.
    let units_task = {
        let tx = tx.clone();
        let units = cfg.host_services.clone();
        tokio::spawn(async move {
            if units.is_empty() {
                return;
            }
            let mut tick = tokio::time::interval(Duration::from_secs(30));
            let mut last: Option<Vec<othrys_protocol::HostService>> = None;
            let mut sent_at = std::time::Instant::now();
            loop {
                tick.tick().await;
                let services = schedules::host_services(&units).await;
                // Só manda quando muda (ou de 5 em 5 minutos).
                if last.as_ref() != Some(&services) || sent_at.elapsed() > Duration::from_secs(300) {
                    sent_at = std::time::Instant::now();
                    last = Some(services.clone());
                    if tx.send(AgentMsg::HostServices { services }).await.is_err() {
                        break;
                    }
                }
            }
        })
    };

    // Escreve no WebSocket tudo o que as tarefas produzem.
    let writer = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            let text = serde_json::to_string(&msg).expect("serializar mensagem");
            if sink.send(Message::text(text)).await.is_err() {
                break;
            }
        }
    });

    // Lê pedidos do hub.
    let result = loop {
        let Some(frame) = stream.next().await else { break Ok(()) };
        let frame = match frame {
            Ok(f) => f,
            Err(e) => break Err(e.into()),
        };
        let Message::Text(text) = frame else { continue };
        let msg: HubMsg = match serde_json::from_str(&text) {
            Ok(m) => m,
            Err(e) => {
                warn!("invalid message from hub: {e}");
                continue;
            }
        };
        match msg {
            HubMsg::RefreshContainers => {
                let _ = refresh_tx.try_send(());
            }
            HubMsg::File { request_id, op } => {
                let files = cfg.files.clone();
                let tx = tx.clone();
                tokio::spawn(async move {
                    let result = tokio::task::spawn_blocking(move || files.run(op))
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r.map_err(|e| format!("{e:#}")));
                    let _ = tx.send(AgentMsg::FileResult { request_id, result }).await;
                });
            }
            HubMsg::TermOpen { session, target, cols, rows } => {
                if !cfg.terminal {
                    let _ = tx.send(AgentMsg::TermExit { session, message: "terminal is off on this node (OTHRYS_TERMINAL=false)".into() }).await;
                } else if matches!(target, TermTarget::Container { .. }) && docker.is_none() {
                    let _ = tx.send(AgentMsg::TermExit { session, message: "Docker is not available on this node".into() }).await;
                } else {
                    terms.open(session, target, cols, rows, &cfg.term, docker.clone(), tx.clone());
                }
            }
            HubMsg::TermInput { session, data } => terms.input(&session, &data),
            HubMsg::TermResize { session, cols, rows } => terms.resize(&session, cols, rows),
            HubMsg::TermClose { session } => terms.close(&session),
            HubMsg::RefreshHealth => {
                let _ = health_tx.try_send(());
            }
            HubMsg::RefreshSchedules => {
                let _ = sched_tx.try_send(());
            }
            HubMsg::Stack { request_id, op } => {
                let tx = tx.clone();
                let docker = docker.clone();
                let on = cfg.stacks;
                tokio::spawn(async move {
                    let result = if on { stacks::run_op(docker, op).await.map_err(|e| format!("{e:#}")) } else { Err("stacks are off on this node (OTHRYS_STACKS=false)".into()) };
                    let _ = tx.send(AgentMsg::StackResult { request_id, result }).await;
                });
            }
            HubMsg::StackRun { session, project, action } => {
                if cfg.stacks {
                    info!(%project, action = action.as_str(), "docker compose requested by hub");
                    stacks::run(&terms, session, docker.clone(), project, action, tx.clone());
                    let refresh_tx = refresh_tx.clone();
                    tokio::spawn(async move {
                        // A lista de contentores muda durante e depois do compose.
                        for s in [3, 10, 30] {
                            tokio::time::sleep(Duration::from_secs(s)).await;
                            let _ = refresh_tx.try_send(());
                        }
                    });
                } else {
                    let _ = tx.send(AgentMsg::TermExit { session, message: "stacks are off on this node (OTHRYS_STACKS=false)".into() }).await;
                }
            }
            HubMsg::LogsOpen { session, container_id, tail } => terms.open_logs(session, docker.clone(), container_id, tail, tx.clone()),
            HubMsg::ContainerAction { request_id, container_id, action } => {
                let docker = docker.clone();
                let tx = tx.clone();
                let refresh_tx = refresh_tx.clone();
                tokio::spawn(async move {
                    info!(container = %container_id, action = action.as_str(), "action requested by hub");
                    let (ok, message) = match docker.as_ref() {
                        None => (false, "Docker is not available on this node".to_string()),
                        Some(d) => match d.action(&container_id, action).await {
                            Ok(()) => (true, "done".to_string()),
                            Err(e) => (false, format!("{e:#}")),
                        },
                    };
                    let _ = tx.send(AgentMsg::ActionResult { request_id, ok, message }).await;
                    let _ = refresh_tx.try_send(());
                });
            }
        }
    };

    terms.close_all();
    metrics_task.abort();
    containers_task.abort();
    health_task.abort();
    sched_task.abort();
    units_task.abort();
    writer.abort();
    result
}
