//! Serviços e links. O Othrys é a fonte: ficam na base de dados dele e editam-se na UI.
//! A lista que se vê junta, por esta ordem (o primeiro com um URL ganha):
//! 1. os guardados no Othrys (incluindo correções e "esconder" de serviços descobertos);
//! 2. labels `othrys.*` (ou `glance.*`) dos contentores;
//! 3. portas publicadas dos contentores a correr, abertas pelo IP do nó.
//! O glance.yml só é lido UMA vez, no primeiro arranque, para importar bookmarks e sites.

use std::{collections::HashMap, path::Path, sync::Arc, time::{Duration, Instant}};

use futures_util::future::join_all;
use serde::Serialize;
use serde_yaml::Value;
use tracing::{info, warn};

use crate::{
    db::StoredService,
    state::{now, App, Event},
};

/// Entrada lida do glance.yml (só usada na importação).
#[derive(Clone, Debug)]
pub struct ServiceDef {
    pub name: String,
    pub url: String,
    pub node: Option<String>,
    pub group: Option<String>,
    pub icon: Option<String>,
    pub check_url: Option<String>,
    pub kind: &'static str,
}

#[derive(Serialize, Clone, Debug)]
pub struct ServiceView {
    /// Id na base de dados do Othrys; None = descoberto (labels ou portas).
    pub id: Option<i64>,
    pub kind: String,
    pub name: String,
    pub url: String,
    pub node: Option<String>,
    pub group: Option<String>,
    /// Referência do ícone: di:nome, sh:nome, si:nome, https://…, ou auto:a,b
    pub icon: String,
    pub description: Option<String>,
    /// othrys, labels, ports
    pub source: &'static str,
    pub hidden: bool,
    /// up, down, link, hidden
    pub status: &'static str,
    pub http_status: Option<u16>,
    pub latency_ms: Option<u64>,
    pub checked_at: i64,
    #[serde(skip)]
    pub check_url: Option<String>,
}

/// Portas que não são HTTP (SSH, bases de dados, DNS, Minecraft…): não viram serviços.
const NOT_HTTP: &[u16] = &[21, 22, 25, 53, 1433, 1883, 3306, 5432, 5672, 6379, 25565, 27017];

fn same_url(a: &str, b: &str) -> bool {
    a.trim_end_matches('/').eq_ignore_ascii_case(b.trim_end_matches('/'))
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for ch in s.to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// Nome legível para um contentor descoberto: `nginx-proxy-manager` → "Nginx Proxy Manager",
/// `kardia-website` → "Kardia".
pub fn pretty_name(raw: &str) -> String {
    let mut base = raw.trim().to_lowercase();
    for suffix in ["-website", "-frontend", "-web", "-ui", "-app", "-server"] {
        if let Some(b) = base.strip_suffix(suffix) {
            if !b.is_empty() {
                base = b.to_string();
                break;
            }
        }
    }
    let special = match base.as_str() {
        "qbittorrent" => Some("qBittorrent"),
        "nginx-proxy-manager" => Some("Nginx Proxy Manager"),
        "romm" => Some("RomM"),
        "go2rtc" => Some("go2rtc"),
        _ => None,
    };
    if let Some(s) = special {
        return s.to_string();
    }
    base.split(['-', '_', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| match w {
            "api" | "db" | "sql" | "ui" | "ai" | "vpn" | "dns" | "nas" => w.to_uppercase(),
            _ => {
                let mut c = w.chars();
                c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Nomes de ícone prováveis a partir da imagem e do nome do contentor (ou do serviço).
pub fn icon_candidates(image: Option<&str>, name: &str) -> String {
    let mut c: Vec<String> = Vec::new();
    if let Some(image) = image {
        let no_tag = image.split(['@']).next().unwrap_or(image);
        let no_tag = match no_tag.rsplit_once(':') {
            Some((a, b)) if !b.contains('/') => a,
            _ => no_tag,
        };
        let parts: Vec<&str> = no_tag.split('/').collect();
        let mut last = parts.last().copied().unwrap_or("");
        if ["server", "app", "web", "api", "latest", "website", "webapi", "core"].contains(&last) && parts.len() > 1 {
            last = parts[parts.len() - 2];
        }
        let mut base = slug(last);
        for suffix in ["-ce", "-ee", "-oss", "-server"] {
            if let Some(b) = base.strip_suffix(suffix) {
                base = b.to_string();
            }
        }
        let alias = match base.as_str() {
            "docker-socket-proxy" => Some("docker"),
            "mssql" => Some("microsoft-sql-server"),
            "cloudflared" => Some("cloudflare"),
            "qbittorrent-nox" => Some("qbittorrent"),
            _ => None,
        };
        c.push(base.clone());
        if let Some(a) = alias {
            c.push(a.to_string());
        }
    }
    let n = slug(name);
    c.push(n.clone());
    if let Some((first, _)) = n.split_once('-') {
        c.push(first.to_string());
    }
    c.retain(|x| !x.is_empty());
    c.dedup();
    let mut seen = Vec::new();
    for x in c {
        if !seen.contains(&x) {
            seen.push(x);
        }
    }
    format!("auto:{}", seen.join(","))
}

/// Junta guardados + labels + portas. Sem verificações de rede.
pub async fn collect(app: &App) -> Vec<ServiceView> {
    let stored = app.db.services().unwrap_or_default();
    let mut out: Vec<ServiceView> = stored
        .into_iter()
        .map(|s| ServiceView {
            id: Some(s.id),
            icon: s.icon.clone().filter(|i| !i.trim().is_empty()).unwrap_or_else(|| icon_candidates(None, &s.name)),
            kind: s.kind,
            name: s.name,
            url: s.url,
            node: s.node,
            group: s.group,
            description: s.description,
            source: "othrys",
            hidden: s.hidden,
            status: "unknown",
            http_status: None,
            latency_ms: None,
            checked_at: 0,
            check_url: s.check_url,
        })
        .collect();
    let taken = |out: &Vec<ServiceView>, url: &str| out.iter().any(|x| same_url(&x.url, url));

    let nodes = app.nodes.read().await;
    // Labels othrys.* (ou glance.*, as mesmas que o Glance usava) nos contentores.
    for (node, n) in nodes.iter() {
        for c in &n.containers {
            // O agente junta othrys.* e glance.* (othrys.* ganha) neste mapa, sem o prefixo.
            let g = &c.glance;
            let Some(url) = g.get("url").filter(|u| u.starts_with("http")).cloned() else { continue };
            if g.get("hide").is_some_and(|h| h == "true") || taken(&out, &url) {
                continue;
            }
            let name = g.get("name").cloned().unwrap_or_else(|| pretty_name(&c.name));
            out.push(ServiceView {
                id: None,
                kind: "service".into(),
                icon: g.get("icon").cloned().unwrap_or_else(|| icon_candidates(Some(&c.image), &c.name)),
                name,
                url,
                node: Some(node.clone()),
                group: g.get("group").or_else(|| g.get("parent")).cloned().or_else(|| c.stack.clone()),
                description: g.get("description").cloned(),
                source: "labels",
                hidden: false,
                status: "unknown",
                http_status: None,
                latency_ms: None,
                checked_at: 0,
                check_url: None,
            });
        }
    }
    // Portas publicadas dos contentores a correr.
    for (node, n) in nodes.iter() {
        let Some(host) = app.cfg.node_hosts.get(node).and_then(|h| h.first()) else { continue };
        for c in n.containers.iter().filter(|c| c.state == "running") {
            let mut first = true;
            for p in &c.ports {
                let Some((public, private)) = p.split_once("->") else { continue };
                let (Ok(public), Ok(private)) = (public.parse::<u16>(), private.parse::<u16>()) else { continue };
                if NOT_HTTP.contains(&private) || NOT_HTTP.contains(&public) {
                    continue;
                }
                let scheme = if [443, 8443, 9443].contains(&private) { "https" } else { "http" };
                let url = format!("{scheme}://{host}:{public}");
                if taken(&out, &url) {
                    first = false;
                    continue;
                }
                out.push(ServiceView {
                    id: None,
                    kind: "service".into(),
                    name: if first { pretty_name(&c.name) } else { format!("{} · {public}", pretty_name(&c.name)) },
                    url,
                    node: Some(node.clone()),
                    group: c.stack.clone(),
                    icon: icon_candidates(Some(&c.image), &c.name),
                    description: None,
                    source: "ports",
                    hidden: false,
                    status: "unknown",
                    http_status: None,
                    latency_ms: None,
                    checked_at: 0,
                    check_url: None,
                });
                first = false;
            }
        }
    }
    drop(nodes);
    for v in out.iter_mut() {
        if v.node.is_none() {
            v.node = url::Url::parse(&v.url).ok().and_then(|u| u.host_str().and_then(|h| app.cfg.node_for_host(h)));
        }
    }
    out
}

/// Importa do glance.yml uma única vez (fica marcado na base de dados).
pub fn import_glance_once(app: &App) {
    let Some(path) = &app.cfg.glance_file else { return };
    if app.db.setting("glance_imported").is_some() {
        return;
    }
    if !Path::new(path).exists() {
        return;
    }
    let mut found = Vec::new();
    read_glance(Path::new(path), &mut found, 0);
    let existing = app.db.services().unwrap_or_default();
    let (mut services, mut links) = (0, 0);
    for d in found {
        if existing.iter().any(|e| same_url(&e.url, &d.url)) {
            continue;
        }
        let s = StoredService {
            id: 0,
            kind: d.kind.to_string(),
            name: d.name,
            url: d.url,
            node: d.node,
            group: d.group,
            icon: d.icon,
            description: None,
            check_url: d.check_url,
            hidden: false,
        };
        if app.db.insert_service(&s).is_ok() {
            if d.kind == "link" { links += 1 } else { services += 1 }
        }
    }
    let _ = app.db.set_setting("glance_imported", &now().to_string());
    info!(services, links, "imported from Glance (one time)");
    app.log(None, "info", &format!("Imported {services} services and {links} links from Glance. Othrys no longer reads Glance."), None);
}

/// Lê o glance.yml (e os ficheiros `$include`): só os widgets `monitor` (serviços) e `bookmarks` (links).
/// Widgets como custom-api, rss ou videos têm URLs que não são serviços e ficam de fora.
fn read_glance(path: &Path, out: &mut Vec<ServiceDef>, depth: usize) {
    if depth > 8 {
        return;
    }
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        // Sem glance.yml montado não é um erro: o Othrys usa só o resto.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && depth == 0 => return,
        Err(e) => {
            warn!("read Glance config {}: {e}", path.display());
            return;
        }
    };
    match serde_yaml::from_str::<Value>(&text) {
        Ok(v) => walk(&v, path.parent().unwrap_or(Path::new(".")), out, depth),
        Err(e) => warn!("{}: invalid YAML: {e}", path.display()),
    }
}

fn str_of(m: &serde_yaml::Mapping, k: &str) -> Option<String> {
    m.get(Value::from(k)).and_then(Value::as_str).map(str::to_string)
}

fn seq_of<'a>(m: &'a serde_yaml::Mapping, k: &str) -> &'a [Value] {
    m.get(Value::from(k)).and_then(Value::as_sequence).map(Vec::as_slice).unwrap_or(&[])
}

fn usable(url: &str) -> bool {
    url.starts_with("http") && !url.contains("${")
}

fn walk(v: &Value, dir: &Path, out: &mut Vec<ServiceDef>, depth: usize) {
    match v {
        Value::Sequence(items) => items.iter().for_each(|i| walk(i, dir, out, depth)),
        Value::Mapping(m) => {
            for key in ["$include", "!include"] {
                if let Some(inc) = str_of(m, key) {
                    read_glance(&dir.join(inc), out, depth + 1);
                }
            }
            match str_of(m, "type").as_deref() {
                Some("monitor") => {
                    let group = str_of(m, "title");
                    for site in seq_of(m, "sites").iter().filter_map(Value::as_mapping) {
                        let (Some(name), Some(url)) = (str_of(site, "title"), str_of(site, "url")) else { continue };
                        if !usable(&url) {
                            continue;
                        }
                        out.push(ServiceDef {
                            name,
                            url,
                            node: None,
                            group: group.clone(),
                            icon: str_of(site, "icon"),
                            check_url: str_of(site, "check-url"),
                            kind: "service",
                        });
                    }
                }
                Some("bookmarks") => {
                    for g in seq_of(m, "groups").iter().filter_map(Value::as_mapping) {
                        let group = str_of(g, "title").or_else(|| str_of(m, "title"));
                        for link in seq_of(g, "links").iter().filter_map(Value::as_mapping) {
                            let (Some(name), Some(url)) = (str_of(link, "title"), str_of(link, "url")) else { continue };
                            if !usable(&url) {
                                continue;
                            }
                            out.push(ServiceDef {
                                name,
                                url,
                                node: None,
                                group: group.clone(),
                                icon: str_of(link, "icon"),
                                check_url: None,
                                    kind: "link",
                            });
                        }
                    }
                }
                // Contentores que juntam outros widgets.
                None | Some("group") | Some("split-column") => {
                    for (_, child) in m {
                        walk(child, dir, out, depth);
                    }
                }
                _ => {}
            }
        }
        _ => {}
    }
}

pub async fn run(app: Arc<App>) {
    import_glance_once(&app);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        // Serviços internos com certificados próprios: só verificamos se respondem.
        .danger_accept_invalid_certs(true)
        .redirect(reqwest::redirect::Policy::limited(3))
        .build()
        .expect("http client");
    let mut previous: HashMap<String, &'static str> = HashMap::new();
    // Dá tempo aos agentes de enviarem os contentores antes da 1.ª verificação.
    tokio::time::sleep(Duration::from_secs(5)).await;
    let mut tick = tokio::time::interval(Duration::from_secs(30));
    loop {
        tokio::select! {
            _ = tick.tick() => {}
            // Alguém mudou um serviço na UI: atualizar já.
            _ = app.services_changed.notified() => {}
        }
        let views = collect(&app).await;
        let views: Vec<ServiceView> = join_all(views.into_iter().map(|v| check(&client, v))).await;
        for v in views.iter().filter(|v| v.kind == "service" && !v.hidden) {
            let before = previous.insert(v.url.clone(), v.status);
            match (before, v.status) {
                (Some("up"), "down") => app.log(v.node.as_deref(), "error", &format!("{} stopped responding", v.name), None),
                (Some("down"), "up") => app.log(v.node.as_deref(), "ok", &format!("{} is responding again", v.name), None),
                _ => {}
            }
        }
        *app.services.write().await = views.clone();
        app.emit(Event::Services(views));
    }
}

async fn check(client: &reqwest::Client, mut v: ServiceView) -> ServiceView {
    v.checked_at = now();
    if v.hidden {
        v.status = "hidden";
        return v;
    }
    if v.kind == "link" {
        v.status = "link";
        return v;
    }
    let target = v.check_url.clone().unwrap_or_else(|| v.url.clone());
    let start = Instant::now();
    match client.get(&target).send().await {
        Ok(r) => {
            let code = r.status().as_u16();
            v.status = if code < 500 { "up" } else { "down" };
            v.http_status = Some(code);
            v.latency_ms = Some(start.elapsed().as_millis() as u64);
        }
        Err(_) => v.status = "down",
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pretty_names() {
        assert_eq!(pretty_name("nginx-proxy-manager"), "Nginx Proxy Manager");
        assert_eq!(pretty_name("kardia-website"), "Kardia");
        assert_eq!(pretty_name("shared-sql"), "Shared SQL");
        assert_eq!(pretty_name("othrys-hub"), "Othrys Hub");
        assert_eq!(pretty_name("jellyfin"), "Jellyfin");
    }

    #[test]
    fn icon_names_from_images() {
        assert_eq!(icon_candidates(Some("lscr.io/linuxserver/sonarr:latest"), "sonarr"), "auto:sonarr");
        assert_eq!(icon_candidates(Some("vaultwarden/server:latest"), "vaultwarden"), "auto:vaultwarden");
        assert_eq!(icon_candidates(Some("portainer/portainer-ce:latest"), "portainer"), "auto:portainer");
        assert_eq!(icon_candidates(Some("kardia-website:latest"), "kardia-website"), "auto:kardia-website,kardia");
        assert_eq!(icon_candidates(Some("mcr.microsoft.com/mssql/server:2022-latest"), "shared-sql"), "auto:mssql,microsoft-sql-server,shared-sql,shared");
    }

    #[test]
    fn reads_only_monitor_sites_and_bookmarks() {
        let yaml = r#"
pages:
  - name: Home
    columns:
      - size: full
        widgets:
          - type: custom-api
            title: Now playing
            url: http://192.168.1.179:8096/Sessions
          - type: docker-containers
            title: Apps
          - type: group
            widgets:
              - type: monitor
                title: Media
                sites:
                  - title: Jellyfin
                    url: http://192.168.1.179:8096
                    icon: si:jellyfin
                  - title: Segredo
                    url: ${SECRET_URL}
          - type: bookmarks
            groups:
              - title: Admin
                links:
                  - title: Cloudflare
                    url: https://dash.cloudflare.com
"#;
        let v: Value = serde_yaml::from_str(yaml).unwrap();
        let mut out = Vec::new();
        walk(&v, Path::new("."), &mut out, 0);
        let got: Vec<_> = out.iter().map(|d| (d.name.as_str(), d.group.as_deref(), d.kind)).collect();
        assert_eq!(got, vec![("Jellyfin", Some("Media"), "service"), ("Cloudflare", Some("Admin"), "link")]);
    }
}
