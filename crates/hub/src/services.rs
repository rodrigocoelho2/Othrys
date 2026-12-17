//! Lista de serviços e links. Vem de três sítios, lidos de novo a cada ciclo:
//! - config/services.yaml do Othrys (ganha aos outros quando o URL é igual);
//! - labels `glance.*` dos contentores (as mesmas que o widget docker-containers do Glance usa);
//! - glance.yml: sites dos widgets `monitor` (serviços) e links dos `bookmarks` (só links, sem verificação).

use std::{collections::HashMap, path::Path, sync::Arc, time::{Duration, Instant}};

use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use serde_yaml::Value;
use tracing::warn;

use crate::state::{now, App, Event};

#[derive(Deserialize, Clone, Debug)]
pub struct ServiceDef {
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub node: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    /// URL a usar só para a verificação, se for diferente da que abre.
    #[serde(default, alias = "check-url")]
    pub check_url: Option<String>,
    #[serde(skip)]
    pub source: &'static str,
    /// "service" (verificado) ou "link" (bookmark, só abre).
    #[serde(skip, default = "service_kind")]
    pub kind: &'static str,
}

fn service_kind() -> &'static str {
    "service"
}

#[derive(Deserialize)]
struct ServicesFile {
    #[serde(default)]
    services: Vec<ServiceDef>,
}

#[derive(Serialize, Clone, Debug)]
pub struct ServiceView {
    pub name: String,
    pub url: String,
    pub node: Option<String>,
    pub group: Option<String>,
    pub icon: Option<String>,
    pub source: &'static str,
    pub kind: &'static str,
    pub description: Option<String>,
    /// up, down, link
    pub status: &'static str,
    pub http_status: Option<u16>,
    pub latency_ms: Option<u64>,
    pub checked_at: i64,
}

pub async fn load_defs(app: &App) -> Vec<(ServiceDef, Option<String>)> {
    let mut defs: Vec<ServiceDef> = Vec::new();
    let mut descriptions: HashMap<String, String> = HashMap::new();
    if let Some(path) = &app.cfg.services_file {
        match std::fs::read_to_string(path) {
            Ok(text) => match serde_yaml::from_str::<ServicesFile>(&text) {
                Ok(f) => defs.extend(f.services.into_iter().map(|mut d| {
                    d.source = "othrys";
                    d
                })),
                Err(e) => warn!("{path}: invalid YAML: {e}"),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => warn!("read {path}: {e}"),
        }
    }
    // Labels glance.* dos contentores, como o widget docker-containers do Glance.
    for (node, n) in app.nodes.read().await.iter() {
        for c in &n.containers {
            let g = &c.glance;
            let Some(url) = g.get("url").filter(|u| u.starts_with("http")) else { continue };
            if g.get("hide").is_some_and(|h| h == "true") || defs.iter().any(|x| same_url(&x.url, url)) {
                continue;
            }
            if let Some(d) = g.get("description") {
                descriptions.insert(url.clone(), d.clone());
            }
            defs.push(ServiceDef {
                name: g.get("name").cloned().unwrap_or_else(|| c.name.clone()),
                url: url.clone(),
                node: Some(node.clone()),
                group: g.get("parent").cloned().or_else(|| c.stack.clone()),
                icon: g.get("icon").cloned(),
                check_url: None,
                source: "glance-labels",
                kind: "service",
            });
        }
    }
    if let Some(path) = &app.cfg.glance_file {
        let mut found = Vec::new();
        read_glance(Path::new(path), &mut found, 0);
        for d in found {
            if !defs.iter().any(|x| same_url(&x.url, &d.url)) {
                defs.push(d);
            }
        }
    }
    // Por fim, as portas publicadas dos contentores a correr, abertas pelo IP do nó.
    for (node, n) in app.nodes.read().await.iter() {
        let Some(host) = app.cfg.node_hosts.get(node).and_then(|h| h.first()) else { continue };
        for c in n.containers.iter().filter(|c| c.state == "running") {
            if c.glance.get("hide").is_some_and(|h| h == "true") {
                continue;
            }
            let mut first = true;
            for p in &c.ports {
                let Some((public, private)) = p.split_once("->") else { continue };
                let (Ok(public), Ok(private)) = (public.parse::<u16>(), private.parse::<u16>()) else { continue };
                if NOT_HTTP.contains(&private) || NOT_HTTP.contains(&public) {
                    continue;
                }
                let scheme = if [443, 8443, 9443].contains(&private) { "https" } else { "http" };
                let url = format!("{scheme}://{host}:{public}");
                if defs.iter().any(|x| same_url(&x.url, &url)) {
                    continue;
                }
                defs.push(ServiceDef {
                    name: if first { c.name.clone() } else { format!("{} :{public}", c.name) },
                    url,
                    node: Some(node.clone()),
                    group: c.stack.clone(),
                    icon: None,
                    check_url: None,
                    source: "docker-ports",
                    kind: "service",
                });
                first = false;
            }
        }
    }
    defs.into_iter()
        .map(|mut d| {
            if d.node.is_none() {
                d.node = url::Url::parse(&d.url).ok().and_then(|u| u.host_str().and_then(|h| app.cfg.node_for_host(h)));
            }
            let desc = descriptions.get(&d.url).cloned();
            (d, desc)
        })
        .collect()
}

/// Portas que não são HTTP (SSH, bases de dados, DNS, Minecraft…): não viram serviços.
const NOT_HTTP: &[u16] = &[21, 22, 25, 53, 1433, 1883, 3306, 5432, 5672, 6379, 25565, 27017];

fn same_url(a: &str, b: &str) -> bool {
    a.trim_end_matches('/').eq_ignore_ascii_case(b.trim_end_matches('/'))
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
                            source: "glance",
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
                                source: "glance",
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
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        // Serviços internos com certificados próprios: só verificamos se respondem.
        .danger_accept_invalid_certs(true)
        .redirect(reqwest::redirect::Policy::limited(3))
        .build()
        .expect("cliente http");
    let mut previous: HashMap<String, &'static str> = HashMap::new();
    // Dá tempo aos agentes de enviarem os contentores (labels glance.*) antes da 1.ª verificação.
    tokio::time::sleep(Duration::from_secs(5)).await;
    let mut tick = tokio::time::interval(Duration::from_secs(30));
    loop {
        tick.tick().await;
        let defs = load_defs(&app).await;
        let views: Vec<ServiceView> = join_all(defs.into_iter().map(|(d, desc)| check(&client, d, desc))).await;

        for v in views.iter().filter(|v| v.kind == "service") {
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

async fn check(client: &reqwest::Client, d: ServiceDef, description: Option<String>) -> ServiceView {
    if d.kind == "link" {
        return ServiceView {
            name: d.name,
            url: d.url,
            node: d.node,
            group: d.group,
            icon: d.icon,
            source: d.source,
            kind: d.kind,
            description,
            status: "link",
            http_status: None,
            latency_ms: None,
            checked_at: now(),
        };
    }
    let target = d.check_url.clone().unwrap_or_else(|| d.url.clone());
    let start = Instant::now();
    let res = client.get(&target).send().await;
    let latency = start.elapsed().as_millis() as u64;
    let (status, http_status, latency_ms) = match res {
        Ok(r) => {
            let code = r.status().as_u16();
            (if code < 500 { "up" } else { "down" }, Some(code), Some(latency))
        }
        Err(_) => ("down", None, None),
    };
    ServiceView {
        name: d.name,
        url: d.url,
        node: d.node,
        group: d.group,
        icon: d.icon,
        source: d.source,
        kind: d.kind,
        description,
        status,
        http_status,
        latency_ms,
        checked_at: now(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
