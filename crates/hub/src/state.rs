use std::{
    collections::{BTreeMap, HashMap},
    sync::{atomic::AtomicU64, Arc, Mutex},
    time::Duration,
};

use othrys_protocol::{AgentMsg, Container, Health, HostService, HubMsg, Metrics, NodeInfo, Schedules};
use serde::Serialize;
use tokio::sync::{broadcast, mpsc, oneshot, RwLock};
use tracing::warn;

use crate::{config::Config, db::{Activity, Db}, issues::Issue, proxmox::ProxmoxView, services::ServiceView};

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Default)]
pub struct NodeState {
    pub info: Option<NodeInfo>,
    pub metrics: Option<Metrics>,
    pub containers: Vec<Container>,
    pub containers_known: bool,
    pub connected: bool,
    pub last_seen: i64,
    pub tx: Option<mpsc::Sender<HubMsg>>,
    pub conn_id: u64,
    pub last_db_write: i64,
    pub health: Option<Health>,
    /// Tarefas agendadas (fora do NodeView: são grandes e mudam pouco; ver /api/schedules).
    pub schedules: Option<Schedules>,
    /// Serviços do systemd que o quadro de serviços segue (ex.: tailscaled).
    pub host_services: Vec<HostService>,
    pub host_services_known: bool,
}

#[derive(Serialize, Clone)]
pub struct NodeView {
    pub name: String,
    pub connected: bool,
    pub last_seen: i64,
    pub info: Option<NodeInfo>,
    pub metrics: Option<Metrics>,
    pub containers: Vec<Container>,
    pub health: Option<Health>,
    pub host_services: Vec<HostService>,
}

#[derive(Clone, Serialize)]
#[serde(tag = "event", content = "data", rename_all = "snake_case")]
pub enum Event {
    Node(NodeView),
    Services(Vec<ServiceView>),
    Activity(Activity),
    Proxmox(ProxmoxView),
    Issues(Vec<Issue>),
    /// As tarefas agendadas de um nó mudaram (a UI volta a pedir /api/schedules).
    Schedules(String),
}

pub struct App {
    pub cfg: Config,
    pub db: Db,
    pub nodes: RwLock<BTreeMap<String, NodeState>>,
    pub services: RwLock<Vec<ServiceView>>,
    pub events: broadcast::Sender<Event>,
    /// Pedidos à espera de resposta de um agente (ações, ficheiros), por request_id.
    pub pending: Mutex<HashMap<String, oneshot::Sender<AgentMsg>>>,
    /// Terminais abertos: sessão -> (nó, canal para o browser).
    pub terms: Mutex<HashMap<String, (String, mpsc::Sender<TermEvent>)>>,
    pub conn_seq: AtomicU64,
    /// Acorda o ciclo de serviços quando a UI muda algum.
    pub services_changed: tokio::sync::Notify,
    pub proxmox: RwLock<ProxmoxView>,
    pub proxmox_changed: tokio::sync::Notify,
    pub issues: RwLock<Vec<Issue>>,
    /// Um trinco por página: quem chega a meio de uma recolha espera por ela em vez de fazer outra.
    pub media: tokio::sync::Mutex<crate::media::Media>,
    pub map: tokio::sync::Mutex<crate::map::Map>,
}

pub enum TermEvent {
    Output(Vec<u8>),
    Exit(String),
}

impl App {
    pub fn new(cfg: Config, db: Db) -> Self {
        let mut nodes = BTreeMap::new();
        for node in cfg.agent_tokens.values() {
            nodes.insert(node.clone(), NodeState::default());
        }
        let (events, _) = broadcast::channel(256);
        let cfg_proxmox = cfg.proxmox.is_some();
        Self {
            cfg,
            db,
            nodes: RwLock::new(nodes),
            services: RwLock::new(Vec::new()),
            events,
            pending: Mutex::new(HashMap::new()),
            terms: Mutex::new(HashMap::new()),
            conn_seq: AtomicU64::new(1),
            services_changed: tokio::sync::Notify::new(),
            proxmox: RwLock::new(ProxmoxView { configured: cfg_proxmox, ..Default::default() }),
            proxmox_changed: tokio::sync::Notify::new(),
            issues: RwLock::new(Vec::new()),
            media: Default::default(),
            map: Default::default(),
        }
    }

    pub fn view(name: &str, n: &NodeState) -> NodeView {
        NodeView {
            name: name.to_string(),
            connected: n.connected,
            last_seen: n.last_seen,
            info: n.info.clone(),
            metrics: n.metrics.clone(),
            containers: n.containers.clone(),
            health: n.health.clone(),
            host_services: n.host_services.clone(),
        }
    }

    pub async fn node_views(&self) -> Vec<NodeView> {
        self.nodes.read().await.iter().map(|(k, v)| Self::view(k, v)).collect()
    }

    pub fn emit(&self, e: Event) {
        // Sem ninguém a ouvir não é erro.
        let _ = self.events.send(e);
    }

    pub fn log(&self, node: Option<&str>, kind: &str, text: &str, actor: Option<&str>) {
        match self.db.add_activity(now(), node, kind, text, actor) {
            Ok(a) => self.emit(Event::Activity(a)),
            Err(e) => warn!("could not save activity: {e:#}"),
        }
    }
}

/// Limpeza periódica da base de dados.
pub async fn maintenance(app: Arc<App>) {
    let mut tick = tokio::time::interval(Duration::from_secs(3600));
    loop {
        tick.tick().await;
        let before = now() - app.cfg.retention_days * 86_400;
        if let Err(e) = app.db.prune(before) {
            warn!("database cleanup failed: {e:#}");
        }
    }
}
