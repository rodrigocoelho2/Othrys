use std::collections::HashMap;

use anyhow::{bail, Context, Result};

pub struct Discord {
    pub client_id: String,
    pub client_secret: String,
    /// IDs ou nomes de utilizador Discord que podem entrar. Vazio = ninguém.
    pub allowed_ids: Vec<String>,
}

impl Discord {
    pub fn allows(&self, id: &str, login: &str) -> bool {
        self.allowed_ids.iter().any(|a| a == id || (!login.is_empty() && a.trim_start_matches('@').eq_ignore_ascii_case(login)))
    }
}

pub struct Proxmox {
    pub url: String,
    /// PVEAPIToken: utilizador@realm!id=segredo
    pub token: String,
    /// O Proxmox usa um certificado próprio: aceitar sem validar (só na LAN).
    pub insecure: bool,
    /// node-exporter do anfitrião, para a temperatura do CPU. Por omissão <host>:9100;
    /// OTHRYS_PROXMOX_EXPORTER muda o endereço ou desliga ("off").
    pub exporter: Option<String>,
}

pub struct Config {
    pub bind: String,
    pub data_dir: String,
    pub web_dir: String,
    /// token -> nome do nó
    pub agent_tokens: HashMap<String, String>,
    /// glance.yml para a importação única (bookmarks e sites). Depois disso não é lido mais.
    pub glance_file: Option<String>,
    /// Endereço do Glance (ex.: http://192.168.1.191:8091) para copiar os ícones próprios dele
    /// (`/assets/icons/*.svg`) para data/icons-custom. Opcional; só copia os que faltam.
    pub glance_url: Option<String>,
    /// nó -> hosts/IPs que lhe pertencem (para etiquetar serviços)
    pub node_hosts: HashMap<String, Vec<String>>,
    /// Endereços por onde se abre o Othrys (o primeiro é o principal), ex.: o IP na LAN e o
    /// https do Tailscale. O login Discord volta para o mesmo por onde se entrou.
    pub public_urls: Vec<String>,
    pub proxmox: Option<Proxmox>,
    /// Chave de API do Jellyfin (opcional), só para a página Media dizer quantos estão a ver.
    pub jellyfin_key: Option<String>,
    /// Horas sem backup até ser aviso (Proxmox e pastas vigiadas sem horas próprias).
    pub backup_max_hours: i64,
    pub discord: Option<Discord>,
    pub session_secret: Vec<u8>,
    pub retention_days: i64,
}

fn get(k: &str) -> Option<String> {
    std::env::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

impl Config {
    pub fn from_env() -> Result<Self> {
        // OTHRYS_AGENT_TOKENS=prometheus:<token>,atlas:<token>
        let mut agent_tokens = HashMap::new();
        for pair in get("OTHRYS_AGENT_TOKENS").context("OTHRYS_AGENT_TOKENS is missing (e.g. prometheus:<token>)")?.split(',') {
            let Some((node, token)) = pair.trim().split_once(':') else {
                bail!("OTHRYS_AGENT_TOKENS is malformed: use node:token, separated by commas");
            };
            if token.len() < 24 {
                bail!("the token for node {node} is empty or too short (at least 24 characters): set PROMETHEUS_AGENT_TOKEN in .env");
            }
            agent_tokens.insert(token.to_string(), node.trim().to_string());
        }

        // OTHRYS_NODE_HOSTS=prometheus=192.168.1.179,100.74.148.14;atlas=192.168.1.50
        let mut node_hosts = HashMap::new();
        if let Some(v) = get("OTHRYS_NODE_HOSTS") {
            for part in v.split(';') {
                if let Some((node, hosts)) = part.split_once('=') {
                    node_hosts.insert(
                        node.trim().to_string(),
                        hosts.split(',').map(|h| h.trim().to_lowercase()).filter(|h| !h.is_empty()).collect(),
                    );
                }
            }
        }

        let discord = match (get("DISCORD_CLIENT_ID"), get("DISCORD_CLIENT_SECRET")) {
            (Some(client_id), Some(client_secret)) => Some(Discord {
                client_id,
                client_secret,
                allowed_ids: get("OTHRYS_DISCORD_ALLOWED_IDS")
                    .unwrap_or_default()
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect(),
            }),
            _ => None,
        };

        let session_secret = match get("OTHRYS_SESSION_SECRET") {
            Some(s) if s.len() >= 32 => s.into_bytes(),
            Some(_) => bail!("OTHRYS_SESSION_SECRET must be at least 32 characters"),
            None if discord.is_some() => bail!("Discord sign-in is on: set OTHRYS_SESSION_SECRET"),
            None => rand::random::<[u8; 32]>().to_vec(),
        };

        Ok(Self {
            bind: get("OTHRYS_BIND").unwrap_or_else(|| "0.0.0.0:7780".into()),
            data_dir: get("OTHRYS_DATA").unwrap_or_else(|| "./data".into()),
            web_dir: get("OTHRYS_WEB_DIR").unwrap_or_else(|| "./web/build".into()),
            agent_tokens,
            glance_file: get("OTHRYS_GLANCE_CONFIG"),
            glance_url: get("OTHRYS_GLANCE_URL").map(|u| u.trim_end_matches('/').to_string()),
            node_hosts,
            public_urls: {
                let v: Vec<String> = get("OTHRYS_PUBLIC_URL")
                    .unwrap_or_else(|| "http://localhost:7780".into())
                    .split(',')
                    .map(|u| u.trim().trim_end_matches('/').to_string())
                    .filter(|u| !u.is_empty())
                    .collect();
                if v.is_empty() { vec!["http://localhost:7780".into()] } else { v }
            },
            proxmox: match (get("OTHRYS_PROXMOX_URL"), get("OTHRYS_PROXMOX_TOKEN")) {
                (Some(url), Some(token)) => {
                    if !token.contains('!') || !token.contains('=') {
                        bail!("OTHRYS_PROXMOX_TOKEN must look like user@pam!othrys=<secret>");
                    }
                    let exporter = match get("OTHRYS_PROXMOX_EXPORTER").as_deref() {
                        Some("off") => None,
                        Some(u) => Some(u.to_string()),
                        None => url::Url::parse(&url).ok().and_then(|u| u.host_str().map(|h| format!("http://{h}:9100/metrics"))),
                    };
                    Some(Proxmox {
                        exporter,
                        url: url.trim_end_matches('/').to_string(),
                        token,
                        insecure: get("OTHRYS_PROXMOX_INSECURE").map(|v| v != "false" && v != "0").unwrap_or(true),
                    })
                }
                _ => None,
            },
            jellyfin_key: get("OTHRYS_JELLYFIN_KEY"),
            backup_max_hours: get("OTHRYS_BACKUP_MAX_HOURS").and_then(|v| v.parse().ok()).unwrap_or(26),
            discord,
            session_secret,
            retention_days: get("OTHRYS_RETENTION_DAYS").and_then(|v| v.parse().ok()).unwrap_or(7),
        })
    }

    /// O endereço público por onde chegou este pedido (Host igual), ou o principal.
    pub fn public_url_for(&self, headers: &axum::http::HeaderMap) -> String {
        let host = headers.get(axum::http::header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
        self.public_urls
            .iter()
            .find(|u| url::Url::parse(u).ok().is_some_and(|p| {
                let h = p.host_str().unwrap_or("").to_lowercase();
                let with_port = match p.port() { Some(port) => format!("{h}:{port}"), None => h.clone() };
                host == with_port || host == h
            }))
            .unwrap_or(&self.public_urls[0])
            .clone()
    }

    /// Nó a que pertence um host (IP ou nome), segundo OTHRYS_NODE_HOSTS.
    pub fn node_for_host(&self, host: &str) -> Option<String> {
        let host = host.to_lowercase();
        self.node_hosts
            .iter()
            .find(|(node, hosts)| hosts.contains(&host) || **node == host)
            .map(|(n, _)| n.clone())
    }
}
