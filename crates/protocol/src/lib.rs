//! Mensagens trocadas entre o othrys-agent (em cada nó) e o othrys-hub.
//! Tudo viaja como JSON numa única ligação WebSocket aberta pelo agente.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Versão do protocolo. O hub recusa agentes com uma versão diferente.
pub const PROTOCOL_VERSION: u32 = 2;

/// Maior ficheiro que se lê ou escreve de uma vez (o conteúdo vai em base64 na mensagem).
pub const MAX_FILE_BYTES: u64 = 25 * 1024 * 1024;

/// Mensagens enviadas pelo agente ao hub.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentMsg {
    Hello(NodeInfo),
    Metrics(Metrics),
    Containers { containers: Vec<Container> },
    ActionResult { request_id: String, ok: bool, message: String },
    FileResult { request_id: String, result: Result<FileReply, String> },
    /// Bytes do terminal, em base64.
    TermOutput { session: String, data: String },
    TermExit { session: String, message: String },
}

/// Mensagens enviadas pelo hub ao agente.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HubMsg {
    ContainerAction { request_id: String, container_id: String, action: ContainerAction },
    /// Pede ao agente que volte a enviar a lista de contentores já.
    RefreshContainers,
    File { request_id: String, op: FileOp },
    TermOpen { session: String, target: TermTarget, cols: u16, rows: u16 },
    /// Teclas do browser, em base64.
    TermInput { session: String, data: String },
    TermResize { session: String, cols: u16, rows: u16 },
    TermClose { session: String },
    /// Logs de um contentor em direto; a saída vem como TermOutput/TermExit desta sessão.
    LogsOpen { session: String, container_id: String, tail: u32 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TermTarget {
    /// Shell no próprio nó.
    Host,
    /// `docker exec` num contentor.
    Container { id: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum FileOp {
    List { path: String },
    Read { path: String },
    /// `data` em base64. Com `create_only`, falha se o ficheiro já existir.
    Write { path: String, data: String, create_only: bool },
    Mkdir { path: String },
    Rename { from: String, to: String },
    Delete { path: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "reply", rename_all = "snake_case")]
pub enum FileReply {
    Listing { path: String, parent: Option<String>, entries: Vec<FileEntry> },
    Content { path: String, data: String, size: u64, mtime: i64 },
    Done,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    /// file, dir, symlink, other
    pub kind: String,
    pub size: u64,
    pub mtime: i64,
    /// Permissões unix, ex.: 0o644
    pub mode: u32,
    /// Para symlinks: se o destino é uma pasta.
    pub target_is_dir: bool,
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
    /// Pastas que o explorador de ficheiros pode mostrar neste nó.
    #[serde(default)]
    pub file_roots: Vec<String>,
    /// Se o agente aceita abrir terminais.
    #[serde(default)]
    pub terminal: bool,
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
    /// Labels `othrys.*` e `glance.*` do contentor (name, url, icon, group, description, hide…), sem o prefixo.
    #[serde(default)]
    pub glance: BTreeMap<String, String>,
}
