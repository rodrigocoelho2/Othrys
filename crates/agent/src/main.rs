//! othrys-agent: corre em cada nó, recolhe métricas e contentores e liga-se ao hub.
//! É o agente que abre a ligação (WebSocket de saída), por isso o nó não precisa
//! de nenhuma porta nova aberta.

mod docker;
mod metrics;

use std::time::Duration;

use anyhow::{Context, Result};
use futures_util::{SinkExt, StreamExt};
use othrys_protocol::{AgentMsg, HubMsg};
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
}

impl Config {
    fn from_env() -> Result<Self> {
        let get = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        let secs = |k: &str, d: u64| get(k).and_then(|v| v.parse().ok()).unwrap_or(d);
        Ok(Self {
            node: get("OTHRYS_NODE").context("falta OTHRYS_NODE (ex.: prometheus)")?,
            hub_url: get("OTHRYS_HUB_URL").unwrap_or_else(|| "ws://127.0.0.1:7780/agent/ws".into()),
            token: get("OTHRYS_AGENT_TOKEN").context("falta OTHRYS_AGENT_TOKEN")?,
            disks: get("OTHRYS_DISKS")
                .unwrap_or_else(|| "/".into())
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            metrics_every: Duration::from_secs(secs("OTHRYS_METRICS_SECONDS", 2)),
            containers_every: Duration::from_secs(secs("OTHRYS_CONTAINERS_SECONDS", 10)),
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
            warn!("Docker indisponível, sem lista de contentores: {e:#}");
            None
        }
    };
    info!(node = %cfg.node, hub = %cfg.hub_url, "othrys-agent {} a arrancar", env!("CARGO_PKG_VERSION"));

    let mut backoff = 1u64;
    loop {
        match run_session(&cfg, &docker).await {
            Ok(()) => {
                warn!("ligação ao hub fechada; a voltar a ligar");
                backoff = 1;
            }
            Err(e) => warn!("sem ligação ao hub: {e:#}; nova tentativa em {backoff}s"),
        }
        tokio::time::sleep(Duration::from_secs(backoff)).await;
        backoff = (backoff * 2).min(30);
    }
}

async fn run_session(cfg: &Config, docker: &Option<docker::Docker>) -> Result<()> {
    let mut req = cfg.hub_url.as_str().into_client_request()?;
    req.headers_mut()
        .insert("Authorization", HeaderValue::from_str(&format!("Bearer {}", cfg.token))?);
    let (ws, _) = tokio_tungstenite::connect_async(req).await.context("ligar ao hub")?;
    let (mut sink, mut stream) = ws.split();
    info!("ligado ao hub");

    let (tx, mut rx) = mpsc::channel::<AgentMsg>(64);

    tx.send(AgentMsg::Hello(metrics::node_info(&cfg.node))).await?;

    // Métricas do nó.
    let metrics_task = {
        let tx = tx.clone();
        let disks = cfg.disks.clone();
        let every = cfg.metrics_every;
        tokio::spawn(async move {
            let mut collector = match metrics::Collector::new(disks) {
                Ok(c) => c,
                Err(e) => {
                    warn!("não consegui ler as métricas do sistema: {e:#}");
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
                    Err(e) => warn!("erro a listar contentores: {e:#}"),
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
                warn!("mensagem do hub inválida: {e}");
                continue;
            }
        };
        match msg {
            HubMsg::RefreshContainers => {
                let _ = refresh_tx.try_send(());
            }
            HubMsg::ContainerAction { request_id, container_id, action } => {
                let docker = docker.clone();
                let tx = tx.clone();
                let refresh_tx = refresh_tx.clone();
                tokio::spawn(async move {
                    info!(container = %container_id, action = action.as_str(), "ação pedida pelo hub");
                    let (ok, message) = match docker.as_ref() {
                        None => (false, "Docker indisponível neste nó".to_string()),
                        Some(d) => match d.action(&container_id, action).await {
                            Ok(()) => (true, "feito".to_string()),
                            Err(e) => (false, format!("{e:#}")),
                        },
                    };
                    let _ = tx.send(AgentMsg::ActionResult { request_id, ok, message }).await;
                    let _ = refresh_tx.try_send(());
                });
            }
        }
    };

    metrics_task.abort();
    containers_task.abort();
    writer.abort();
    result
}
