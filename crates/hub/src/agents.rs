use std::{sync::{atomic::Ordering, Arc}, time::Duration};

use axum::{
    extract::{ws::{Message, WebSocket}, State, WebSocketUpgrade},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use othrys_protocol::{AgentMsg, Container, HubMsg, PROTOCOL_VERSION};
use tokio::sync::mpsc;
use tracing::{info, warn};

use base64::{engine::general_purpose::STANDARD, Engine};

use crate::state::{now, App, Event, TermEvent};

/// Compara em tempo constante para não dar pistas sobre o token.
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub async fn ws_handler(State(app): State<Arc<App>>, headers: HeaderMap, ws: WebSocketUpgrade) -> Response {
    let presented = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    let node = app
        .cfg
        .agent_tokens
        .iter()
        .fold(None, |found, (token, node)| if ct_eq(token.as_bytes(), presented.as_bytes()) { Some(node.clone()) } else { found });
    let Some(node) = node else {
        warn!("agent refused: invalid token");
        return StatusCode::UNAUTHORIZED.into_response();
    };
    ws.on_upgrade(move |socket| handle(app, node, socket))
}

async fn handle(app: Arc<App>, node: String, mut socket: WebSocket) {
    // 1.ª mensagem: Hello, com o mesmo nome de nó que o token.
    let hello = match tokio::time::timeout(Duration::from_secs(10), socket.recv()).await {
        Ok(Some(Ok(Message::Text(t)))) => serde_json::from_str::<AgentMsg>(&t).ok(),
        _ => None,
    };
    let Some(AgentMsg::Hello(info)) = hello else {
        warn!(%node, "agent did not send Hello");
        return;
    };
    if info.node != node {
        warn!(%node, claimed = %info.node, "agent claims to be another node; refused");
        return;
    }
    // v2 agents still work (no stacks or disk health): the update script updates both anyway.
    if !(2..=PROTOCOL_VERSION).contains(&info.protocol) {
        app.log(Some(&node), "error", &format!("agent speaks protocol v{} but the hub expects v{}: update both", info.protocol, PROTOCOL_VERSION), None);
        return;
    }

    let conn_id = app.conn_seq.fetch_add(1, Ordering::Relaxed);
    let (tx, mut rx) = mpsc::channel::<HubMsg>(32);
    {
        let mut nodes = app.nodes.write().await;
        let n = nodes.entry(node.clone()).or_default();
        n.info = Some(info.clone());
        n.connected = true;
        n.last_seen = now();
        n.tx = Some(tx);
        n.conn_id = conn_id;
        n.containers_known = false;
        n.host_services_known = false;
        app.emit(Event::Node(App::view(&node, n)));
    }
    info!(%node, "agent connected");
    app.log(Some(&node), "ok", &format!("{node} connected (agent v{})", info.agent_version), None);

    loop {
        tokio::select! {
            out = rx.recv() => {
                let Some(msg) = out else { break };
                let text = serde_json::to_string(&msg).unwrap_or_default();
                if socket.send(Message::Text(text.into())).await.is_err() { break; }
            }
            incoming = tokio::time::timeout(Duration::from_secs(60), socket.recv()) => {
                let frame = match incoming {
                    Ok(Some(Ok(f))) => f,
                    Ok(_) => break,
                    Err(_) => { warn!(%node, "no message from agent for 60 s"); break; }
                };
                match frame {
                    Message::Text(t) => match serde_json::from_str::<AgentMsg>(&t) {
                        Ok(msg) => on_message(&app, &node, msg).await,
                        Err(e) => warn!(%node, "invalid message from agent: {e}"),
                    },
                    Message::Close(_) => break,
                    _ => {}
                }
            }
        }
    }

    let mut nodes = app.nodes.write().await;
    if let Some(n) = nodes.get_mut(&node) {
        // Só marca como desligado se não houver já uma ligação mais recente.
        if n.conn_id == conn_id {
            n.connected = false;
            n.tx = None;
            app.emit(Event::Node(App::view(&node, n)));
            drop(nodes);
            let closed: Vec<_> = {
                let mut terms = app.terms.lock().unwrap_or_else(|e| e.into_inner());
                let ids: Vec<String> = terms.iter().filter(|(_, (n, _))| *n == node).map(|(k, _)| k.clone()).collect();
                ids.into_iter().filter_map(|k| terms.remove(&k)).collect()
            };
            for (_, tx) in closed {
                let _ = tx.send(TermEvent::Exit(format!("{node} disconnected"))).await;
            }
            info!(%node, "agent disconnected");
            app.log(Some(&node), "warn", &format!("{node} disconnected"), None);
        }
    }
}

async fn on_message(app: &Arc<App>, node: &str, msg: AgentMsg) {
    match msg {
        AgentMsg::Hello(_) => {}
        AgentMsg::Metrics(m) => {
            let mut nodes = app.nodes.write().await;
            let Some(n) = nodes.get_mut(node) else { return };
            n.last_seen = now();
            // Guarda uma amostra a cada 30 s; as outras só vão para o browser.
            if m.ts - n.last_db_write >= 30 {
                n.last_db_write = m.ts;
                if let Err(e) = app.db.insert_metrics(node, &m) {
                    warn!("save metrics: {e:#}");
                }
            }
            n.metrics = Some(m);
            app.emit(Event::Node(App::view(node, n)));
        }
        AgentMsg::Containers { containers } => {
            let mut nodes = app.nodes.write().await;
            let Some(n) = nodes.get_mut(node) else { return };
            let changes = if n.containers_known { diff(&n.containers, &containers) } else { Vec::new() };
            n.containers = containers;
            n.containers_known = true;
            n.last_seen = now();
            app.emit(Event::Node(App::view(node, n)));
            drop(nodes);
            for (kind, text) in changes {
                app.log(Some(node), kind, &text, None);
            }
        }
        AgentMsg::Schedules(s) => {
            let mut nodes = app.nodes.write().await;
            let Some(n) = nodes.get_mut(node) else { return };
            n.schedules = Some(s);
            drop(nodes);
            app.emit(Event::Schedules(node.to_string()));
        }
        AgentMsg::HostServices { services } => {
            let mut nodes = app.nodes.write().await;
            let Some(n) = nodes.get_mut(node) else { return };
            let changed = n.host_services != services || !n.host_services_known;
            n.host_services = services;
            n.host_services_known = true;
            app.emit(Event::Node(App::view(node, n)));
            drop(nodes);
            if changed {
                app.services_changed.notify_one();
            }
        }
        AgentMsg::Health(h) => {
            let mut nodes = app.nodes.write().await;
            let Some(n) = nodes.get_mut(node) else { return };
            n.health = Some(h);
            app.emit(Event::Node(App::view(node, n)));
        }
        AgentMsg::ActionResult { ref request_id, .. } | AgentMsg::FileResult { ref request_id, .. } | AgentMsg::StackResult { ref request_id, .. } => {
            let id = request_id.clone();
            let waiter = app.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            if let Some(w) = waiter {
                let _ = w.send(msg);
            }
        }
        AgentMsg::TermOutput { session, data } => {
            let tx = app.terms.lock().unwrap_or_else(|e| e.into_inner()).get(&session).map(|(_, tx)| tx.clone());
            if let (Some(tx), Ok(bytes)) = (tx, STANDARD.decode(data)) {
                let _ = tx.send(TermEvent::Output(bytes)).await;
            }
        }
        AgentMsg::TermExit { session, message } => {
            let entry = app.terms.lock().unwrap_or_else(|e| e.into_inner()).remove(&session);
            if let Some((_, tx)) = entry {
                let _ = tx.send(TermEvent::Exit(message)).await;
            }
        }
    }
}

/// Mudanças de estado entre duas listas, em frases para o histórico.
fn diff(old: &[Container], new: &[Container]) -> Vec<(&'static str, String)> {
    // O compose dá nomes temporários (`<12 hex>_nome`) enquanto recria um contentor: ignorar.
    let temp = |n: &str| n.len() > 13 && n.as_bytes()[12] == b'_' && n[..12].bytes().all(|b| b.is_ascii_hexdigit());
    let new: Vec<&Container> = new.iter().filter(|c| !temp(&c.name)).collect();
    let old: Vec<&Container> = old.iter().filter(|c| !temp(&c.name)).collect();
    let mut out = Vec::new();
    for c in new.iter().copied() {
        match old.iter().find(|o| o.name == c.name) {
            None => out.push(("info", format!("new container {}", c.name))),
            Some(o) if o.state != c.state => {
                let (kind, verb) = match c.state.as_str() {
                    "running" => ("ok", "started"),
                    "restarting" => ("warn", "is restarting"),
                    "exited" | "dead" => ("warn", "stopped"),
                    "paused" => ("info", "was paused"),
                    _ => ("info", "changed state"),
                };
                out.push((kind, format!("{} {verb}", c.name)));
            }
            // Imagens locais (`sha256:…` depois de um rebuild) não dizem nada de útil.
            Some(o) if o.image != c.image && !c.image.starts_with("sha256:") => out.push(("info", format!("{} updated to {}", c.name, c.image))),
            // O Watchtower recria o contentor com o mesmo nome e a mesma tag (:latest).
            Some(o) if o.id != c.id || o.image != c.image => out.push(("info", format!("{} was recreated (new image?)", c.name))),
            _ => {}
        }
    }
    for o in old.iter().copied() {
        if !new.iter().any(|c| c.name == o.name) {
            out.push(("info", format!("container {} removed", o.name)));
        }
    }
    out
}
