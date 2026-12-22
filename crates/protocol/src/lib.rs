//! Mensagens trocadas entre o othrys-agent (em cada nó) e o othrys-hub.
//! Tudo viaja como JSON numa única ligação WebSocket aberta pelo agente.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Versão do protocolo. O hub recusa agentes com uma versão diferente.
pub const PROTOCOL_VERSION: u32 = 4;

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
    /// Resposta a um HubMsg::Stack.
    StackResult { request_id: String, result: Result<StackReply, String> },
    /// Saúde dos discos (SMART) e dos backups vigiados; enviado no arranque e de 6 em 6 horas.
    Health(Health),
    /// Tarefas agendadas do nó (cron, timers do systemd, contentores com agenda); de 5 em 5 minutos.
    Schedules(Schedules),
    /// Estado dos serviços do sistema escolhidos (OTHRYS_HOST_SERVICES, ex.: tailscaled); de 30 em 30 s.
    HostServices { services: Vec<HostService> },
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
    /// Ler ou gravar os ficheiros compose de uma stack (o agente valida o caminho pelos labels).
    Stack { request_id: String, op: StackOp },
    /// `docker compose <action>` de uma stack no próprio nó; a saída vem como TermOutput/TermExit.
    StackRun { session: String, project: String, action: StackAction },
    /// Ler já a saúde dos discos e backups (botão "Check now").
    RefreshHealth,
    /// Ler já as tarefas agendadas (botão "Check now"). Só para agentes v4+.
    RefreshSchedules,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum StackOp {
    Read { project: String },
    Write { project: String, file: String, data: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "reply", rename_all = "snake_case")]
pub enum StackReply {
    Files {
        project: String,
        dir: String,
        /// Os ficheiros compose (labels com.docker.compose.project.config_files), pela ordem.
        files: Vec<StackFile>,
        env_files: Vec<String>,
        /// false quando os ficheiros não estão no nó (ex.: stack do Portainer em /data/compose/N).
        editable: bool,
        note: Option<String>,
    },
    Saved { file: String, mtime: i64 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StackFile {
    pub path: String,
    pub data: String,
    pub mtime: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StackAction {
    Pull,
    Up,
    Restart,
    Stop,
    Down,
}

impl StackAction {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "pull" => Self::Pull,
            "up" => Self::Up,
            "restart" => Self::Restart,
            "stop" => Self::Stop,
            "down" => Self::Down,
            _ => return None,
        })
    }
    pub fn args(&self) -> &'static [&'static str] {
        match self {
            Self::Pull => &["pull"],
            Self::Up => &["up", "-d", "--remove-orphans"],
            Self::Restart => &["restart"],
            Self::Stop => &["stop"],
            Self::Down => &["down"],
        }
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pull => "pull",
            Self::Up => "up -d",
            Self::Restart => "restart",
            Self::Stop => "stop",
            Self::Down => "down",
        }
    }
}

/// Um serviço do systemd do nó (para apps que não correm em contentores, como o tailscaled).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct HostService {
    /// Sem ".service", ex.: tailscaled
    pub name: String,
    /// active, inactive, failed, activating…
    pub active: String,
    pub sub: String,
    pub description: Option<String>,
    pub since: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Schedules {
    pub ts: i64,
    /// Fuso horário do nó (ex.: Europe/Lisbon), usado para as próximas execuções do cron.
    pub timezone: Option<String>,
    pub jobs: Vec<ScheduledJob>,
    /// O que não se conseguiu ler (ex.: journal sem acesso).
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ScheduledJob {
    /// Estável entre leituras (tipo + origem + linha), para a UI e os avisos.
    pub id: String,
    /// cron, timer, container ou proxmox
    pub kind: String,
    pub name: String,
    /// A expressão tal como está escrita (cron, OnCalendar, "every 30m"…).
    pub schedule: String,
    /// Em palavras, quando se consegue (ex.: "daily at 04:00").
    pub human: Option<String>,
    pub command: Option<String>,
    pub user: Option<String>,
    /// Ficheiro, unidade ou contentor de onde vem.
    pub source: String,
    /// Tarefa do sistema operativo (logrotate, apt, e2scrub…): a UI mostra-as à parte.
    pub system: bool,
    pub enabled: bool,
    pub last_run: Option<i64>,
    pub next_run: Option<i64>,
    /// ok, failed, warning, missed, ran, running, never ou unknown
    pub status: String,
    pub detail: Option<String>,
    /// Última linha de saída que se viu (log redirecionado ou logs do contentor).
    pub last_output: Option<i64>,
    pub log_path: Option<String>,
    pub log_tail: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Health {
    pub ts: i64,
    pub disks: Vec<DiskHealth>,
    pub backups: Vec<BackupCheck>,
    /// Porque não há discos (ex.: smartctl em falta, disco virtual).
    pub note: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct DiskHealth {
    pub device: String,
    pub model: String,
    pub serial: Option<String>,
    /// hdd, ssd ou nvme
    pub kind: String,
    pub size_bytes: u64,
    /// SMART overall-health: Some(true) = PASSED.
    pub passed: Option<bool>,
    pub temp_c: Option<f32>,
    pub power_on_hours: Option<u64>,
    pub reallocated: Option<u64>,
    pub pending: Option<u64>,
    pub uncorrectable: Option<u64>,
    pub media_errors: Option<u64>,
    /// Desgaste de SSD/NVMe, em %.
    pub percent_used: Option<u8>,
    pub error: Option<String>,
    /// Disco virtual de uma VM (sem SMART; a saúde real vê-se no anfitrião).
    #[serde(default)]
    pub virtual_disk: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct BackupCheck {
    pub name: String,
    pub path: String,
    /// Hora (unix) do ficheiro mais recente lá dentro.
    pub newest: Option<i64>,
    pub max_hours: u32,
    pub files: u64,
    pub bytes: u64,
    pub error: Option<String>,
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
    /// O agente sabe ler/gravar stacks e correr docker compose.
    #[serde(default)]
    pub stacks: bool,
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
    /// Pasta e ficheiros compose da stack (labels com.docker.compose.project.*).
    #[serde(default)]
    pub stack_dir: Option<String>,
    #[serde(default)]
    pub stack_files: Vec<String>,
    #[serde(default)]
    pub stack_service: Option<String>,
}
