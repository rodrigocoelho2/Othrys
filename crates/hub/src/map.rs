//! Página Map: o ficheiro .homelab.json do homelab-diagram diz o que está ligado a quê; o hub
//! guarda-o e verifica quais dos aparelhos com IP respondem.

use std::{collections::HashMap, net::IpAddr, sync::Arc, time::{Duration, Instant}};

use axum::{
    body::Bytes,
    extract::State,
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Serialize;
use serde_json::{json, Value};

use crate::{
    auth::{require_admin, require_view},
    state::{now, App},
};

pub const MAX_BYTES: usize = 6 * 1024 * 1024;
const REACH_AGE: i64 = 45;

#[derive(Default)]
pub struct Map {
    checked: i64,
    /// Última vez que uma gravação do editor foi para a atividade.
    logged: i64,
    reach: HashMap<String, Reach>,
    internet_ms: Option<u64>,
}

#[derive(Serialize, Clone)]
pub struct Reach {
    pub up: bool,
    pub ms: Option<u64>,
}

fn path(app: &App) -> std::path::PathBuf {
    std::path::Path::new(&app.cfg.data_dir).join("map.homelab.json")
}

/// O ficheiro guardado, sem os ícones embebidos (o Cronos já tem os seus).
fn load(app: &App) -> Option<(Value, i64)> {
    let p = path(app);
    let mut v: Value = serde_json::from_slice(&std::fs::read(&p).ok()?).ok()?;
    v.as_object_mut()?.remove("icons");
    let at = std::fs::metadata(&p).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
    Some((v, at))
}

/// Verifica que é mesmo um projeto do homelab-diagram antes de o guardar.
fn check(v: &Value) -> Result<(), &'static str> {
    if !v["schemaVersion"].is_number() {
        return Err("this is not a homelab-diagram file (.homelab.json)");
    }
    let nodes = v["nodes"].as_array().filter(|n| !n.is_empty()).ok_or("the diagram has no devices")?;
    if nodes.len() > 3000 || !nodes.iter().all(|n| n["id"].is_string() && n["kind"].is_string()) {
        return Err("the list of devices in this file is not valid");
    }
    if !v["links"].is_null() && !v["links"].as_array().is_some_and(|l| l.iter().all(|x| x["a"]["node"].is_string() && x["b"]["node"].is_string())) {
        return Err("the list of links in this file is not valid");
    }
    Ok(())
}

/// Só endereços da rede de casa ou da Tailscale: o ficheiro não serve para sondar a internet.
fn private(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_private() || (v.octets()[0] == 100 && (64..128).contains(&v.octets()[1])),
        IpAddr::V6(v) => (v.segments()[0] & 0xfe00) == 0xfc00,
    }
}

/// Um aparelho está ligado se aceitar ou recusar uma ligação; se estiver desligado não diz nada.
async fn probe(ip: IpAddr, port: Option<u16>) -> Reach {
    let mut set = tokio::task::JoinSet::new();
    let mut ports = vec![80, 443, 22, 445, 53];
    if let Some(p) = port.filter(|p| !ports.contains(p)) {
        ports.push(p);
    }
    for p in ports {
        set.spawn(async move {
            let t = Instant::now();
            match tokio::time::timeout(Duration::from_millis(1500), tokio::net::TcpStream::connect((ip, p))).await {
                Ok(Ok(_)) => Some(t.elapsed().as_millis() as u64),
                Ok(Err(e)) if e.kind() == std::io::ErrorKind::ConnectionRefused => Some(t.elapsed().as_millis() as u64),
                _ => None,
            }
        });
    }
    while let Some(r) = set.join_next().await {
        if let Ok(Some(ms)) = r {
            return Reach { up: true, ms: Some(ms) };
        }
    }
    Reach { up: false, ms: None }
}

async fn refresh(m: &mut Map, file: &Value) {
    let mut set = tokio::task::JoinSet::new();
    for n in file["nodes"].as_array().into_iter().flatten().filter(|n| n["kind"] == "device") {
        let (Some(id), Some(ip)) = (n["id"].as_str(), n["ip"].as_str().and_then(|s| s.split('/').next()).and_then(|s| s.trim().parse::<IpAddr>().ok())) else { continue };
        if !private(&ip) || set.len() >= 60 {
            continue;
        }
        let (id, port) = (id.to_string(), n["url"].as_str().and_then(|u| url::Url::parse(u).ok()).and_then(|u| u.port_or_known_default()));
        set.spawn(async move { (id, probe(ip, port).await) });
    }
    let t = Instant::now();
    m.internet_ms = matches!(tokio::time::timeout(Duration::from_secs(2), tokio::net::TcpStream::connect("1.1.1.1:443")).await, Ok(Ok(_))).then(|| t.elapsed().as_millis() as u64);
    m.reach = HashMap::new();
    while let Some(r) = set.join_next().await {
        if let Ok((id, r)) = r {
            m.reach.insert(id, r);
        }
    }
    m.checked = now();
}

pub async fn view(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    if let Err(c) = require_view(&app, &headers) {
        return c.into_response();
    }
    let file = load(&app);
    let empty = json!({ "nodes": [] });
    let mut m = app.map.lock().await;
    if now() - m.checked >= REACH_AGE {
        refresh(&mut m, file.as_ref().map_or(&empty, |f| &f.0)).await;
    }
    // Quem é quem: o IP de um aparelho do diagrama pode ser um nó do Cronos.
    let known: HashMap<&str, String> = file
        .iter()
        .flat_map(|f| f.0["nodes"].as_array().into_iter().flatten())
        .filter_map(|n| Some((n["id"].as_str()?, app.cfg.node_for_host(n["ip"].as_str()?)?)))
        .collect();
    let px = app.cfg.proxmox.as_ref().and_then(|p| url::Url::parse(&p.url).ok()).and_then(|u| u.host_str().map(str::to_string));
    Json(json!({
        "file": file.as_ref().map(|f| &f.0),
        "updated": file.as_ref().map(|f| f.1),
        "reach": m.reach,
        "internet_ms": m.internet_ms,
        "nodes": known,
        "proxmox_host": px,
    }))
    .into_response()
}

/// Muda com o conteúdo: quem grava diz sobre que versão trabalhou.
fn etag(b: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("\"{}\"", hex::encode(&Sha256::digest(b)[..12]))
}

/// A versão anterior fica ao lado. O editor grava a cada alteração, por isso só uma por dia.
fn keep_previous(p: &std::path::Path) {
    let bak = p.with_extension("json.bak");
    let old = std::fs::metadata(&bak).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
    if old.is_none_or(|d| d > Duration::from_secs(86_400)) {
        let _ = std::fs::copy(p, bak);
    }
}

pub async fn download(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    if let Err(c) = require_view(&app, &headers) {
        return c.into_response();
    }
    match std::fs::read(path(&app)) {
        Ok(b) => ([(header::ETAG, etag(&b)), (header::CONTENT_TYPE, "application/json".into()), (header::CONTENT_DISPOSITION, "attachment; filename=\"cronos.homelab.json\"".into())], b).into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "no diagram yet").into_response(),
    }
}

pub async fn upload(State(app): State<Arc<App>>, headers: HeaderMap, body: Bytes) -> Response {
    let user = match require_admin(&app, &headers) {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };
    let v: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => return (StatusCode::BAD_REQUEST, "this file is not JSON").into_response(),
    };
    if let Err(e) = check(&v) {
        return (StatusCode::BAD_REQUEST, e).into_response();
    }
    let (p, tmp) = (path(&app), path(&app).with_extension("tmp"));
    let mut m = app.map.lock().await;
    if let (Some(want), Ok(b)) = (headers.get(header::IF_MATCH), std::fs::read(&p)) {
        if want.as_bytes() != etag(&b).as_bytes() {
            return (StatusCode::CONFLICT, "the diagram was changed somewhere else").into_response();
        }
    }
    keep_previous(&p);
    if let Err(e) = std::fs::write(&tmp, &body).and_then(|_| std::fs::rename(&tmp, &p)) {
        return (StatusCode::INTERNAL_SERVER_ERROR, format!("could not save the diagram: {e}")).into_response();
    }
    m.checked = 0;
    let editor = headers.contains_key(header::IF_MATCH);
    if !editor || now() - m.logged > 3600 {
        m.logged = now();
        app.log(None, "action", &format!("{} updated the map", user.username), Some(&user.username));
    }
    ([(header::ETAG, etag(&body))], Json(json!({ "ok": true }))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_diagram_files() {
        assert!(check(&json!({"schemaVersion": 3, "nodes": [{"id": "a", "kind": "device"}], "links": [{"a": {"node": "a"}, "b": {"node": "b"}}]})).is_ok());
        assert!(check(&json!({"nodes": [{"id": "a", "kind": "device"}]})).is_err());
        assert!(check(&json!({"schemaVersion": 3, "nodes": []})).is_err());
        assert!(check(&json!({"schemaVersion": 3, "nodes": [{"id": "a", "kind": "device"}], "links": [{}]})).is_err());
    }

    #[test]
    fn versions_differ_by_content() {
        assert_eq!(etag(b"a"), etag(b"a"));
        assert_ne!(etag(b"a"), etag(b"b"));
    }

    #[test]
    fn only_home_addresses_are_probed() {
        for (ip, ok) in [("192.168.1.1", true), ("100.74.148.14", true), ("100.10.0.1", false), ("8.8.8.8", false), ("127.0.0.1", false), ("169.254.169.254", false)] {
            assert_eq!(private(&ip.parse().unwrap()), ok, "{ip}");
        }
    }
}
