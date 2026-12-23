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
    catalog,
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
    /// othrys (criado à mão) ou app (segue um app de contentores)
    pub source: &'static str,
    /// Estado do app que o cartão segue: running, stopped, restarting, missing, unknown.
    pub state: Option<&'static str>,
    pub container: Option<String>,
    pub hidden: bool,
    /// Lugar nos favoritos; 0 = não é.
    pub favourite: i64,
    /// up, down, link, hidden
    pub status: &'static str,
    pub http_status: Option<u16>,
    pub latency_ms: Option<u64>,
    pub checked_at: i64,
    #[serde(skip)]
    pub check_url: Option<String>,
}

/// Portas que não são HTTP (SSH, bases de dados, DNS, Minecraft…): não viram serviços.
// 9001: o Portainer Agent só fala TLS com o Portainer e não tem página; verificá-lo por http
// enchia o log dele de "TLS handshake error" de 30 em 30 segundos.
const NOT_HTTP: &[u16] = &[21, 22, 25, 53, 1433, 1883, 3306, 5432, 5672, 6379, 9001, 25565, 27017];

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

const GENERIC_IMAGES: &[&str] = &["alpine", "busybox", "debian", "ubuntu", "python", "node", "docker", "bash"];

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
        // Imagens base genéricas (alpine, debian, ...) não dizem nada sobre o app: usa só o nome.
        if !GENERIC_IMAGES.contains(&base.as_str()) {
            c.push(base.clone());
        }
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

/// Um app descoberto: um contentor, ou os contentores de um stack com o mesmo prefixo
/// (kardia-website + kardia-webapi + kardia-db-deploy = "kardia").
struct AppGroup<'a> {
    key: String,
    node: String,
    containers: Vec<&'a othrys_protocol::Container>,
}

fn group_key(c: &othrys_protocol::Container) -> String {
    if let Some(stack) = &c.stack {
        let n = c.name.as_str();
        if n == stack || n.starts_with(&format!("{stack}-")) || n.starts_with(&format!("{stack}_")) {
            return stack.clone();
        }
    }
    c.name.clone()
}

fn groups<'a>(nodes: &'a std::collections::BTreeMap<String, crate::state::NodeState>) -> Vec<AppGroup<'a>> {
    let mut out: Vec<AppGroup> = Vec::new();
    for (node, n) in nodes {
        for c in &n.containers {
            let key = group_key(c);
            match out.iter_mut().find(|g| g.key == key && &g.node == node) {
                Some(g) => g.containers.push(c),
                None => out.push(AppGroup { key, node: node.clone(), containers: vec![c] }),
            }
        }
    }
    out
}

/// Estado de um app: running se algum contentor (tirando os que correm uma vez) está a correr.
fn group_state(containers: &[&othrys_protocol::Container]) -> &'static str {
    let main: Vec<_> = containers.iter().filter(|c| !catalog::one_shot(&c.name)).collect();
    if main.is_empty() {
        return "missing";
    }
    if main.iter().any(|c| c.state == "running") {
        "running"
    } else if main.iter().any(|c| c.state == "restarting") {
        "restarting"
    } else {
        "stopped"
    }
}

/// Melhor URL do app: o contentor "web" primeiro, a porta preferida do catálogo, nunca portas não-HTTP.
fn group_url(app: &App, g: &AppGroup, preferred: Option<u16>) -> (Option<String>, Option<u16>) {
    let Some(host) = app.cfg.node_hosts.get(&g.node).and_then(|h| h.first()) else { return (None, None) };
    let mut cs: Vec<_> = g.containers.iter().filter(|c| !catalog::one_shot(&c.name)).collect();
    cs.sort_by_key(|c| !["website", "web", "frontend", "ui"].iter().any(|w| c.name.contains(w)));
    let mut other_port = None;
    for c in cs {
        let mut ports: Vec<(u16, u16)> = c
            .ports
            .iter()
            .filter_map(|p| p.split_once("->"))
            .filter_map(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
            .collect();
        if let Some(pref) = preferred {
            ports.sort_by_key(|(_, private)| *private != pref);
        }
        for (public, private) in ports {
            if NOT_HTTP.contains(&private) || NOT_HTTP.contains(&public) {
                other_port.get_or_insert(public);
                continue;
            }
            let scheme = if [443, 8443, 9443].contains(&private) { "https" } else { "http" };
            return (Some(format!("{scheme}://{host}:{public}")), None);
        }
    }
    (None, other_port)
}

/// Contentores de passagem que não são apps: o nome antigo que o docker compose dá ao recriar
/// (`4306a615cdcd_alloy`), os do Watchtower/Portainer ao trocar a imagem (`sonarr-replaced-48f78e7c5cd5`,
/// `alloy-replacement-8a23e29861f0`) e os `docker run` sem nome, que o Docker chama `kind_booth`.
fn transient(name: &str, stack: Option<&str>) -> bool {
    let hex12 = |s: &str| s.len() == 12 && s.bytes().all(|b| b.is_ascii_hexdigit());
    if name.split_once('_').is_some_and(|(a, b)| hex12(a) && !b.is_empty()) {
        return true;
    }
    for mark in ["-replaced-", "-replacement-"] {
        if let Some(i) = name.rfind(mark) {
            if i > 0 && hex12(&name[i + mark.len()..]) {
                return true;
            }
        }
    }
    stack.is_none() && random_docker_name(name)
}

/// `adjetivo_apelido` (com um número no fim, às vezes): o nome que o Docker inventa.
fn random_docker_name(name: &str) -> bool {
    let Some((a, b)) = name.split_once('_') else { return false };
    let b = b.trim_end_matches(|c: char| c.is_ascii_digit());
    [a, b].iter().all(|w| w.len() >= 2 && w.bytes().all(|c| c.is_ascii_lowercase()))
}

/// Regista no Othrys os apps novos (a correr ou parados). Depois disso são cartões normais,
/// que se editam na UI; um app que desapareça fica como "not deployed".
fn sync_apps(app: &App, nodes: &std::collections::BTreeMap<String, crate::state::NodeState>) {
    let mut stored = app.db.services().unwrap_or_default();
    let all = groups(nodes);
    // Cartões que ficaram de contentores de passagem e já não existem: apagar.
    stored.retain(|s| {
        let Some(key) = s.container.as_deref() else { return true };
        if key.starts_with("systemd:") {
            return true;
        }
        let gone = !all.iter().any(|g| g.key == key && s.node.as_ref().is_none_or(|n| n == &g.node));
        let junk = transient(key, Some("")) || (random_docker_name(key) && s.url.is_empty() && s.group.as_deref() == Some("other"));
        if gone && junk {
            let _ = app.db.delete_service(s.id);
            info!(app = %key, "removed a card for a temporary container");
            return false;
        }
        true
    });
    for g in all {
        if catalog::NOISE.contains(&g.key.as_str()) || group_state(&g.containers) == "missing" {
            continue;
        }
        let main_stack = g.containers.first().and_then(|c| c.stack.as_deref());
        if transient(&g.key, main_stack) {
            continue;
        }
        // Já registado (mesmo que escondido)? Só completa o URL se ainda não tinha.
        if let Some(existing) = stored.iter().find(|s| s.container.as_deref() == Some(g.key.as_str()) && s.node.as_deref().is_none_or(|n| n == g.node)) {
            if existing.url.is_empty() {
                if let (Some(url), _) = group_url(app, &g, catalog::lookup(&g.key).and_then(|k| k.port)) {
                    let _ = app.db.set_url(existing.id, &url);
                }
            }
            continue;
        }
        // Labels othrys.* / glance.* do contentor principal.
        let labels = g.containers.iter().find(|c| !c.glance.is_empty()).map(|c| &c.glance);
        let lab = |k: &str| labels.and_then(|l| l.get(k)).cloned();
        if lab("hide").is_some_and(|h| h == "true") {
            continue;
        }
        let image = g.containers.iter().find(|c| !catalog::one_shot(&c.name)).map(|c| c.image.clone());
        let known = catalog::lookup(&g.key).or_else(|| {
            image.as_deref().and_then(|i| icon_candidates(Some(i), "").strip_prefix("auto:").and_then(|n| n.split(',').next()).and_then(catalog::lookup))
        });
        let (url, other_port) = group_url(app, &g, known.as_ref().and_then(|k| k.port));
        let url = lab("url").or(url).unwrap_or_default();
        // Um serviço antigo com o mesmo URL (editado ou escondido) passa a seguir este app.
        if !url.is_empty() {
            if let Some(old) = stored.iter().find(|s| s.container.is_none() && same_url(&s.url, &url)) {
                let _ = app.db.set_container(old.id, &g.key);
                continue;
            }
        }
        let main = g.containers.iter().find(|c| !catalog::one_shot(&c.name)).copied();
        let s = StoredService {
            id: 0,
            kind: "service".into(),
            name: lab("name").or_else(|| known.as_ref().map(|k| k.name.to_string())).unwrap_or_else(|| pretty_name(&g.key)),
            url,
            node: Some(g.node.clone()),
            group: lab("group")
                .or_else(|| known.as_ref().map(|k| k.category.to_string()))
                .or_else(|| main.and_then(|c| c.stack.clone()))
                .or(Some("other".into())),
            icon: lab("icon").or_else(|| Some(icon_candidates(image.as_deref(), &g.key))),
            description: lab("description")
                .or_else(|| known.as_ref().and_then(|k| k.desc.map(str::to_string)))
                .or_else(|| other_port.map(|p| format!("Port {p}"))),
            check_url: None,
            hidden: false,
            container: Some(g.key.clone()),
            favourite: 0,
        };
        if app.db.insert_service(&s).is_ok() {
            info!(app = %g.key, node = %g.node, "new app on the services board");
        }
    }
    // Serviços do sistema (ex.: o tailscaled instalado no nó, sem contentor): um cartão cada.
    for (node, n) in nodes {
        for u in n.host_services.iter().filter(|u| u.active == "active") {
            let key = unit_key(&u.name);
            if stored.iter().any(|s| s.container.as_deref() == Some(key.as_str()) && s.node.as_deref().is_none_or(|x| x == node)) {
                continue;
            }
            let base = u.name.strip_suffix('d').filter(|b| catalog::lookup(b).is_some()).unwrap_or(&u.name);
            let known = catalog::lookup(base);
            let s = StoredService {
                id: 0,
                kind: "service".into(),
                name: known.as_ref().map(|k| k.name.to_string()).unwrap_or_else(|| pretty_name(&u.name)),
                url: String::new(),
                node: Some(node.clone()),
                group: Some(known.as_ref().map(|k| k.category.to_string()).unwrap_or_else(|| "system".into())),
                icon: Some(icon_candidates(None, base)),
                description: known.as_ref().and_then(|k| k.desc.map(str::to_string)).or_else(|| u.description.clone()),
                check_url: None,
                hidden: false,
                container: Some(key.clone()),
                favourite: 0,
            };
            if app.db.insert_service(&s).is_ok() {
                info!(unit = %u.name, %node, "new system service on the services board");
            }
        }
    }
}

/// Chave de um cartão que segue um serviço do systemd do nó.
fn unit_key(name: &str) -> String {
    format!("systemd:{name}")
}

/// Estado de um serviço do systemd, como o de um app.
fn unit_state(n: &crate::state::NodeState, key: &str) -> &'static str {
    let name = key.trim_start_matches("systemd:");
    match n.host_services.iter().find(|u| u.name == name) {
        None => "missing",
        Some(u) => match u.active.as_str() {
            "active" => "running",
            "activating" | "reloading" | "deactivating" => "restarting",
            _ => "stopped",
        },
    }
}

/// Lista para o quadro: o que está guardado no Othrys, com o estado de cada app.
pub async fn collect(app: &App) -> Vec<ServiceView> {
    let nodes = app.nodes.read().await;
    // Só regista apps novos quando todos os nós ligados já mandaram a lista de contentores.
    if nodes.values().all(|n| !n.connected || n.containers_known) {
        sync_apps(app, &nodes);
    }
    let all = groups(&nodes);
    let stored = app.db.services().unwrap_or_default();
    let mut out: Vec<ServiceView> = stored
        .into_iter()
        .map(|s| {
            let state = s.container.as_ref().map(|key| {
                let node_ok = s.node.as_ref().map(|n| nodes.get(n).is_some_and(|x| x.connected && x.containers_known)).unwrap_or(true);
                if !node_ok {
                    return "unknown";
                }
                if key.starts_with("systemd:") {
                    let Some(n) = s.node.as_ref().and_then(|n| nodes.get(n)) else { return "missing" };
                    if !n.host_services_known {
                        return "unknown";
                    }
                    return unit_state(n, key);
                }
                match all.iter().find(|g| &g.key == key && s.node.as_ref().is_none_or(|n| n == &g.node)) {
                    Some(g) => group_state(&g.containers),
                    None => "missing",
                }
            });
            ServiceView {
                id: Some(s.id),
                icon: s.icon.clone().filter(|i| !i.trim().is_empty()).unwrap_or_else(|| icon_candidates(None, &s.name)),
                kind: s.kind,
                name: s.name,
                url: s.url,
                node: s.node,
                group: s.group,
                description: s.description,
                source: if s.container.is_some() { "app" } else { "othrys" },
                hidden: s.hidden,
                favourite: s.favourite,
                state,
                container: s.container,
                status: "unknown",
                http_status: None,
                latency_ms: None,
                checked_at: 0,
                check_url: s.check_url,
            }
        })
        .collect();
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
            container: None,
            favourite: 0,
        };
        if app.db.insert_service(&s).is_ok() {
            if d.kind == "link" { links += 1 } else { services += 1 }
        }
    }
    let _ = app.db.set_setting("glance_imported", &now().to_string());
    info!(services, links, "imported from Glance (one time)");
    app.log(None, "info", &format!("Imported {services} services and {links} links from Glance. Cronos no longer reads Glance."), None);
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

/// Uma vez: os apps que o Glance mostrava como "not deployed" (sem contentor) ficam também no
/// Othrys, no Atlas. Quando um destes contentores aparecer, o cartão passa a segui-lo.
fn seed_not_deployed_once(app: &App) {
    if app.db.setting("seeded_not_deployed").is_some() {
        return;
    }
    let stored = app.db.services().unwrap_or_default();
    for key in ["holo", "dexo", "hearthstack", "vert", "stirling-pdf", "homepage"] {
        if stored.iter().any(|s| s.container.as_deref() == Some(key)) {
            continue;
        }
        let Some(k) = catalog::lookup(key) else { continue };
        let _ = app.db.insert_service(&StoredService {
            id: 0,
            kind: "service".into(),
            name: k.name.into(),
            url: String::new(),
            node: Some("atlas".into()),
            group: Some(k.category.into()),
            icon: Some(icon_candidates(None, key)),
            description: k.desc.map(str::to_string),
            check_url: None,
            hidden: false,
            container: Some(key.into()),
            favourite: 0,
        });
    }
    if !stored.iter().any(|s| s.url.contains(":8006")) {
        let _ = app.db.insert_service(&StoredService {
            id: 0,
            kind: "link".into(),
            name: "Proxmox".into(),
            url: "https://192.168.1.190:8006".into(),
            node: Some("atlas".into()),
            group: Some("infrastructure".into()),
            icon: Some("di:proxmox".into()),
            description: Some("Hypervisor (atlas-pve)".into()),
            check_url: None,
            hidden: false,
            container: None,
            favourite: 0,
        });
    }
    let _ = app.db.set_setting("seeded_not_deployed", "1");
}

/// Uma vez: os favoritos de partida do topo da Overview. Depois mudam-se na UI, cartão a cartão.
fn seed_favourites_once(app: &App) {
    const START: &[&str] = &["jellyfin", "seerr", "jellyseerr", "vaultwarden", "grafana", "gitea", "kardia", "obol", "milo"];
    if app.db.setting("seeded_favourites").is_some() {
        return;
    }
    let mut any = false;
    let stored = app.db.services().unwrap_or_default();
    for key in START {
        if let Some(s) = stored.iter().find(|s| !s.hidden && s.container.as_deref() == Some(*key)) {
            any |= app.db.set_favourite(s.id, true).unwrap_or(false);
        }
    }
    // Numa instalação nova ainda não há cartões: tenta outra vez quando os agentes ligarem.
    if any {
        let _ = app.db.set_setting("seeded_favourites", "1");
    }
}

/// Nome novo de um cartão da própria app, se ainda tiver o nome antigo por omissão.
fn renamed(name: &str) -> Option<&'static str> {
    match name {
        "Othrys" => Some("Cronos"),
        "Othrys Hub" => Some("Cronos hub"),
        "Othrys agent" | "Othrys Agent" => Some("Cronos agent"),
        _ => None,
    }
}

/// Uma vez: a app passou a chamar-se Cronos. Só muda os cartões que ainda têm o nome antigo;
/// contentores, pastas e variáveis continuam `othrys`.
fn rename_cards_once(app: &App) {
    if app.db.setting("renamed_cronos").is_some() {
        return;
    }
    let dir = std::path::Path::new(&app.cfg.data_dir).join("icons-custom");
    let logo = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(dir.join("cronos.svg"), include_str!("cronos.svg")));
    for mut s in app.db.services().unwrap_or_default() {
        let Some(name) = renamed(&s.name) else { continue };
        if !s.container.as_deref().is_some_and(|c| c.starts_with("othrys")) {
            continue;
        }
        s.name = name.into();
        if logo.is_ok() {
            s.icon = Some("custom:cronos.svg".into());
        }
        let _ = app.db.update_service(s.id, &s);
    }
    let _ = app.db.set_setting("renamed_cronos", "1");
}

pub async fn run(app: Arc<App>) {
    import_glance_once(&app);
    rename_cards_once(&app);
    seed_not_deployed_once(&app);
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
        seed_favourites_once(&app);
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
    if v.url.is_empty() || matches!(v.state, Some("stopped") | Some("missing")) {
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
    fn skips_temporary_containers() {
        assert!(transient("4306a615cdcd_alloy", Some("monitoring-nas")));
        assert!(transient("sonarr-replaced-48f78e7c5cd5", Some("arr")));
        assert!(transient("alloy-replacement-8a23e29861f0", None));
        assert!(transient("kind_booth", None));
        assert!(transient("determined_cartwright", None));
        assert!(!transient("kind_booth", Some("x")));
        assert!(!transient("alloy", None));
        assert!(!transient("kardia-website", Some("kardia")));
        assert!(!transient("shared_sql2", Some("db")));
        assert!(!transient("othrys-agent", None));
    }

    #[test]
    fn pretty_names() {
        assert_eq!(pretty_name("nginx-proxy-manager"), "Nginx Proxy Manager");
        assert_eq!(pretty_name("kardia-website"), "Kardia");
        assert_eq!(pretty_name("shared-sql"), "Shared SQL");
        assert_eq!(pretty_name("othrys-hub"), "Othrys Hub");
        assert_eq!(renamed("Othrys"), Some("Cronos"));
        assert_eq!(renamed("My Othrys"), None);
        assert_eq!(pretty_name("jellyfin"), "Jellyfin");
    }

    #[test]
    fn icon_names_from_images() {
        assert_eq!(icon_candidates(Some("lscr.io/linuxserver/sonarr:latest"), "sonarr"), "auto:sonarr");
        assert_eq!(icon_candidates(Some("vaultwarden/server:latest"), "vaultwarden"), "auto:vaultwarden");
        assert_eq!(icon_candidates(Some("portainer/portainer-ce:latest"), "portainer"), "auto:portainer");
        assert_eq!(icon_candidates(Some("kardia-website:latest"), "kardia-website"), "auto:kardia-website,kardia");
        assert_eq!(icon_candidates(Some("mcr.microsoft.com/mssql/server:2022-latest"), "shared-sql"), "auto:mssql,microsoft-sql-server,shared-sql,shared");
        assert_eq!(icon_candidates(Some("alpine:3.20"), "gitea-mirror"), "auto:gitea-mirror,gitea");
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
