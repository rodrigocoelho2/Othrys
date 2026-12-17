//! Mensagens trocadas entre o othrys-agent (em cada nó) e o othrys-hub.
//! Tudo viaja como JSON numa única ligação WebSocket aberta pelo agente.

use serde::{Deserialize, Serialize};

/// Versão do protocolo. O hub recusa agentes com uma versão diferente.
pub const PROTOCOL_VERSION: u32 = 1;

/// Mensagens enviadas pelo agente ao hub.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentMsg {
    Hello(NodeInfo),
    Metrics(Metrics),
    Containers { containers: Vec<Container> },
    ActionResult { request_id: String, ok: bool, message: String },
}

/// Mensagens enviadas pelo hub ao agente.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HubMsg {
    ContainerAction { request_id: String, container_id: String, action: ContainerAction },
    /// Pede ao agente que volte a enviar a lista de contentores já.
    RefreshContainers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContainerAction {
    Start,
    Stop,
    Restart,
}

impl ContainerAction {
    pub fn as_str(&self) -> &'static str {
        match self {
            ContainerAction::Start => "start",
            ContainerAction::Stop => "stop",
            ContainerAction::Restart => "restart",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "start" => Some(Self::Start),
            "stop" => Some(Self::Stop),
            "restart" => Some(Self::Restart),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeInfo {
    pub node: String,
    pub protocol: u32,
    pub agent_version: String,
    pub hostname: String,
    pub os: String,
    pub kernel: String,
    pub cpu_model: String,
    pub cpu_cores: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Metrics {
    /// Unix timestamp em segundos.
    pub ts: i64,
    pub cpu_pct: f32,
    pub mem_used: u64,
    pub mem_total: u64,
    pub swap_used: u64,
    pub swap_total: u64,
    pub load: [f64; 3],
    pub uptime_s: u64,
    pub temp_c: Option<f32>,
    pub net_rx_bps: u64,
    pub net_tx_bps: u64,
    pub disks: Vec<Disk>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Disk {
    pub path: String,
    pub used: u64,
    pub total: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub image: String,
    /// running, exited, restarting, paused, created, dead
    pub state: String,
    /// Texto do Docker, ex.: "Up 3 days (healthy)"
    pub status: String,
    /// Projeto do docker compose / stack do Portainer, se existir.
    pub stack: Option<String>,
    pub created: i64,
    pub ports: Vec<String>,
    pub cpu_pct: Option<f32>,
    pub mem_bytes: Option<u64>,
}
