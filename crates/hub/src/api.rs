use std::{convert::Infallible, sync::Arc, time::Duration};

use axum::{
    body::Bytes,
    extract::{
        ws::{Message, WebSocket},
        DefaultBodyLimit, Path, Query, State, WebSocketUpgrade,
    },
    http::{header, HeaderMap, StatusCode},
    response::{sse::{Event as SseEvent, KeepAlive, Sse}, IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use futures_util::{Stream, StreamExt};
use othrys_protocol::{AgentMsg, ContainerAction, FileOp, FileReply, HubMsg, StackAction, StackOp, StackReply, TermTarget, MAX_FILE_BYTES};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::mpsc;
use tokio_stream::wrappers::BroadcastStream;

use crate::{
    db::StoredService,
    auth::{current_user, require_admin, require_user, require_view, Session},
    state::{App, Event, TermEvent},
};

pub(crate) type ApiError = (StatusCode, String);

fn err(code: StatusCode, msg: impl Into<String>) -> ApiError {
    (code, msg.into())
}

pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/me", get(me))
        .route("/state", get(state))
        .route("/events", get(events))
        .route("/activity", get(activity))
        .route("/nodes/{node}/history", get(history))
        .route("/nodes/{node}/containers/{id}/{action}", post(container_action))
        .route("/nodes/{node}/files", get(list_files))
        .route(
            "/nodes/{node}/files/content",
            get(read_file).put(write_file).layer(DefaultBodyLimit::max(MAX_FILE_BYTES as usize + 1024)),
        )
        .route("/nodes/{node}/files/mkdir", post(mkdir))
        .route("/nodes/{node}/files/rename", post(rename))
        .route("/nodes/{node}/files/delete", post(delete))
        .route("/nodes/{node}/terminal", get(terminal))
        .route("/nodes/{node}/logs", get(logs))
        .route("/nodes/{node}/stacks/{project}", get(stack_read).put(stack_write).layer(DefaultBodyLimit::max(2 * 1024 * 1024)))
        .route("/nodes/{node}/stacks/{project}/run", get(stack_run))
        .route("/nodes/{node}/health/refresh", post(health_refresh))
        .route("/schedules", get(schedules))
        .route("/nodes/{node}/schedules/refresh", post(schedules_refresh))
        .route("/media", get(crate::media::view))
        .route("/media/{what}/{id}", post(crate::media::action))
        .route("/map", get(crate::map::view).put(crate::map::upload).layer(DefaultBodyLimit::max(crate::map::MAX_BYTES)))
        .route("/map/file", get(crate::map::download))
        .route("/proxmox", get(crate::proxmox::view))
        .route("/proxmox/{node}/{kind}/{vmid}/{action}", post(crate::proxmox::action))
        .route("/icons/custom/{name}", axum::routing::put(crate::icons::upload).layer(DefaultBodyLimit::max(600 * 1024)))
        .route("/icon", get(crate::icons::handler))
        .route("/services", post(create_service))
        .route("/services/{id}/favourite", axum::routing::put(favourite_service))
        .route("/services/{id}", axum::routing::put(update_service).delete(delete_service))
}

// ---------- serviços e links (guardados no Othrys) ----------

fn clean(mut s: StoredService) -> Result<StoredService, ApiError> {
    s.name = s.name.trim().to_string();
    s.url = s.url.trim().to_string();
    if s.name.is_empty() || s.name.len() > 100 {
        return Err(err(StatusCode::BAD_REQUEST, "name is required (max 100 characters)"));
    }
    let no_url_ok = s.url.is_empty() && s.container.as_deref().is_some_and(|c| !c.trim().is_empty());
    if !no_url_ok && (!(s.url.starts_with("http://") || s.url.starts_with("https://")) || url::Url::parse(&s.url).is_err()) {
        return Err(err(StatusCode::BAD_REQUEST, "url must start with http:// or https://"));
    }
    if s.kind != "service" && s.kind != "link" {
        return Err(err(StatusCode::BAD_REQUEST, "kind must be service or link"));
    }
    let opt = |o: Option<String>| o.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    s.node = opt(s.node);
    s.group = opt(s.group);
    s.icon = opt(s.icon);
    s.description = opt(s.description);
    s.check_url = opt(s.check_url);
    s.container = opt(s.container).map(|c| c.to_lowercase());
    if s.container.as_ref().is_some_and(|c| c.len() > 80 || !c.chars().all(|ch| ch.is_ascii_alphanumeric() || "-_.".contains(ch))) {
        return Err(err(StatusCode::BAD_REQUEST, "container must be a stack or container name"));
    }
    Ok(s)
}

async fn create_service(State(app): State<Arc<App>>, headers: HeaderMap, Json(body): Json<StoredService>) -> Response {
    let user = match require_admin(&app, &headers) {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };
    let s = match clean(body) {
        Ok(s) => s,
        Err(e) => return e.into_response(),
    };
    match app.db.insert_service(&s) {
        Ok(id) => {
            let what = if s.hidden { "hid" } else { "added" };
            app.log(s.node.as_deref(), "action", &format!("{} {what} {} {}", user.username, s.kind, s.name), Some(&user.username));
            app.services_changed.notify_one();
            Json(json!({ "ok": true, "id": id })).into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

async fn update_service(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<i64>, Json(body): Json<StoredService>) -> Response {
    let user = match require_admin(&app, &headers) {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };
    let s = match clean(body) {
        Ok(s) => s,
        Err(e) => return e.into_response(),
    };
    match app.db.update_service(id, &s) {
        Ok(true) => {
            app.log(s.node.as_deref(), "action", &format!("{} edited {} {}", user.username, s.kind, s.name), Some(&user.username));
            app.services_changed.notify_one();
            Json(json!({ "ok": true })).into_response()
        }
        Ok(false) => (StatusCode::NOT_FOUND, "unknown service").into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

#[derive(Deserialize)]
struct Favourite {
    on: bool,
}

/// Pôr ou tirar um cartão dos favoritos do topo.
async fn favourite_service(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<i64>, Json(body): Json<Favourite>) -> Response {
    if let Err(e) = require_admin(&app, &headers) {
        return e.into_response();
    }
    match app.db.set_favourite(id, body.on) {
        Ok(true) => {
            app.services_changed.notify_one();
            Json(json!({ "ok": true })).into_response()
        }
        Ok(false) => (StatusCode::NOT_FOUND, "unknown service").into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

async fn delete_service(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<i64>) -> Response {
    let user = match require_admin(&app, &headers) {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };
    // Um cartão que segue um app voltaria na próxima descoberta: apagar = esconder.
    if let Some(s) = app.db.services().unwrap_or_default().into_iter().find(|s| s.id == id && s.container.is_some()) {
        let _ = app.db.set_hidden(id, true);
        app.log(s.node.as_deref(), "action", &format!("{} hid {}", user.username, s.name), Some(&user.username));
        app.services_changed.notify_one();
        return Json(json!({ "ok": true, "hidden": true })).into_response();
    }
    match app.db.delete_service(id) {
        Ok(Some(s)) => {
            app.log(s.node.as_deref(), "action", &format!("{} removed {} {}", user.username, s.kind, s.name), Some(&user.username));
            app.services_changed.notify_one();
            Json(json!({ "ok": true })).into_response()
        }
        Ok(None) => (StatusCode::NOT_FOUND, "unknown service").into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

async fn me(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    Json(json!({
        "discord": app.cfg.discord.is_some(),
        "user": current_user(&app, &headers),
    }))
    .into_response()
}

async fn state(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let user = match require_view(&app, &headers) {
        Ok(u) => u,
        Err(code) => return code.into_response(),
    };
    Json(json!({
        "nodes": app.node_views().await,
        "services": *app.services.read().await,
        "activity": app.db.recent_activity(200).unwrap_or_default(),
        "proxmox": *app.proxmox.read().await,
        "issues": *app.issues.read().await,
        "user": user,
        "actions_enabled": app.cfg.discord.is_some() && user.is_some(),
    }))
    .into_response()
}

async fn events(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
) -> Result<Sse<impl Stream<Item = Result<SseEvent, Infallible>>>, StatusCode> {
    require_view(&app, &headers)?;
    let stream = BroadcastStream::new(app.events.subscribe()).filter_map(|e| async move {
        // Um cliente lento perde eventos (Lagged); o próximo evento do nó volta a pô-lo em dia.
        let e = e.ok()?;
        let name = match &e {
            Event::Node(_) => "node",
            Event::Services(_) => "services",
            Event::Activity(_) => "activity",
            Event::Proxmox(_) => "proxmox",
            Event::Issues(_) => "issues",
            Event::Schedules(_) => "schedules",
        };
        let data = match e {
            Event::Node(n) => serde_json::to_string(&n),
            Event::Services(s) => serde_json::to_string(&s),
            Event::Activity(a) => serde_json::to_string(&a),
            Event::Proxmox(p) => serde_json::to_string(&p),
            Event::Issues(i) => serde_json::to_string(&i),
            Event::Schedules(n) => serde_json::to_string(&n),
        }
        .ok()?;
        Some(Ok(SseEvent::default().event(name).data(data)))
    });
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}

#[derive(Deserialize)]
struct Limit {
    limit: Option<i64>,
}

async fn activity(State(app): State<Arc<App>>, headers: HeaderMap, Query(q): Query<Limit>) -> Response {
    if let Err(code) = require_view(&app, &headers) {
        return code.into_response();
    }
    Json(app.db.recent_activity(q.limit.unwrap_or(100).clamp(1, 1000)).unwrap_or_default()).into_response()
}

#[derive(Deserialize)]
struct Hours {
    hours: Option<i64>,
}

async fn history(State(app): State<Arc<App>>, headers: HeaderMap, Path(node): Path<String>, Query(q): Query<Hours>) -> Response {
    if let Err(code) = require_view(&app, &headers) {
        return code.into_response();
    }
    let hours = q.hours.unwrap_or(24).clamp(1, 24 * 30);
    // ~120 pontos por gráfico, seja qual for o período.
    let bucket = (hours * 3600 / 120).max(30);
    let since = crate::state::now() - hours * 3600;
    match app.db.history(&node, since, bucket) {
        Ok(points) => Json(json!({ "node": node, "bucket": bucket, "points": points })).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

/// Envia um pedido ao agente do nó e espera pela resposta.
async fn ask_agent(app: &App, node: &str, make: impl FnOnce(String) -> HubMsg, timeout: Duration) -> Result<AgentMsg, ApiError> {
    let tx = {
        let nodes = app.nodes.read().await;
        let n = nodes.get(node).ok_or_else(|| err(StatusCode::NOT_FOUND, "unknown node"))?;
        n.tx.clone().ok_or_else(|| err(StatusCode::SERVICE_UNAVAILABLE, "node is offline"))?
    };
    let request_id = hex::encode(rand::random::<[u8; 8]>());
    let (wait_tx, wait_rx) = tokio::sync::oneshot::channel();
    app.pending.lock().unwrap_or_else(|e| e.into_inner()).insert(request_id.clone(), wait_tx);
    if tx.send(make(request_id.clone())).await.is_err() {
        app.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&request_id);
        return Err(err(StatusCode::SERVICE_UNAVAILABLE, "node is offline"));
    }
    let result = tokio::time::timeout(timeout, wait_rx).await;
    app.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&request_id);
    match result {
        Ok(Ok(msg)) => Ok(msg),
        _ => Err(err(StatusCode::GATEWAY_TIMEOUT, "the agent did not answer in time")),
    }
}

async fn container_action(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path((node, id, action)): Path<(String, String, String)>,
) -> Response {
    let user = match require_admin(&app, &headers) {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };
    let Some(action) = ContainerAction::parse(&action) else {
        return (StatusCode::BAD_REQUEST, "unknown action").into_response();
    };
    let name = {
        let nodes = app.nodes.read().await;
        let Some(n) = nodes.get(&node) else { return (StatusCode::NOT_FOUND, "unknown node").into_response() };
        let Some(c) = n.containers.iter().find(|c| c.id == id || c.name == id) else {
            return (StatusCode::NOT_FOUND, "unknown container").into_response();
        };
        c.name.clone()
    };
    let verb = action.as_str();
    let reply = ask_agent(&app, &node, |request_id| HubMsg::ContainerAction { request_id, container_id: id, action }, Duration::from_secs(60)).await;
    match reply {
        Ok(AgentMsg::ActionResult { ok: true, .. }) => {
            app.log(Some(&node), "action", &format!("{} ran {verb} on {name}", user.username), Some(&user.username));
            Json(json!({ "ok": true })).into_response()
        }
        Ok(AgentMsg::ActionResult { message, .. }) => {
            app.log(Some(&node), "error", &format!("{verb} {name} failed: {message}"), Some(&user.username));
            (StatusCode::BAD_GATEWAY, message).into_response()
        }
        Ok(_) => (StatusCode::BAD_GATEWAY, "unexpected reply from agent").into_response(),
        Err(e) => e.into_response(),
    }
}

// ---------- ficheiros ----------

pub(crate) async fn file_op(app: &App, node: &str, op: FileOp) -> Result<FileReply, ApiError> {
    match ask_agent(app, node, |request_id| HubMsg::File { request_id, op }, Duration::from_secs(120)).await? {
        AgentMsg::FileResult { result: Ok(r), .. } => Ok(r),
        AgentMsg::FileResult { result: Err(e), .. } => Err(err(StatusCode::BAD_REQUEST, e)),
        _ => Err(err(StatusCode::BAD_GATEWAY, "unexpected reply from agent")),
    }
}

#[derive(Deserialize)]
struct PathQuery {
    path: Option<String>,
    download: Option<u8>,
    create: Option<u8>,
}

async fn list_files(State(app): State<Arc<App>>, headers: HeaderMap, Path(node): Path<String>, Query(q): Query<PathQuery>) -> Response {
    if let Err(e) = require_user(&app, &headers) {
        return e.into_response();
    }
    // Sem caminho: devolve as pastas permitidas do nó.
    let Some(path) = q.path.filter(|p| !p.is_empty()) else {
        let roots = app.nodes.read().await.get(&node).and_then(|n| n.info.as_ref().map(|i| i.file_roots.clone())).unwrap_or_default();
        return Json(json!({ "reply": "roots", "roots": roots })).into_response();
    };
    match file_op(&app, &node, FileOp::List { path }).await {
        Ok(r) => Json(r).into_response(),
        Err(e) => e.into_response(),
    }
}

async fn read_file(State(app): State<Arc<App>>, headers: HeaderMap, Path(node): Path<String>, Query(q): Query<PathQuery>) -> Response {
    if let Err(e) = require_user(&app, &headers) {
        return e.into_response();
    }
    let Some(path) = q.path else { return (StatusCode::BAD_REQUEST, "path is required").into_response() };
    match file_op(&app, &node, FileOp::Read { path: path.clone() }).await {
        Ok(FileReply::Content { data, .. }) => {
            let Ok(bytes) = STANDARD.decode(data) else { return (StatusCode::BAD_GATEWAY, "invalid data from agent").into_response() };
            let name = path.rsplit('/').next().unwrap_or("file").replace('"', "");
            let disposition = if q.download == Some(1) { format!("attachment; filename=\"{name}\"") } else { "inline".into() };
            (
                [
                    (header::CONTENT_TYPE, "application/octet-stream".to_string()),
                    (header::CONTENT_DISPOSITION, disposition),
                    (header::CACHE_CONTROL, "no-store".to_string()),
                ],
                bytes,
            )
                .into_response()
        }
        Ok(_) => (StatusCode::BAD_GATEWAY, "unexpected reply from agent").into_response(),
        Err(e) => e.into_response(),
    }
}

fn logged(app: &App, node: &str, user: &Session, text: String) {
    app.log(Some(node), "action", &text, Some(&user.username));
}

async fn write_file(State(app): State<Arc<App>>, headers: HeaderMap, Path(node): Path<String>, Query(q): Query<PathQuery>, body: Bytes) -> Response {
    let user = match require_admin(&app, &headers) {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };
    let Some(path) = q.path else { return (StatusCode::BAD_REQUEST, "path is required").into_response() };
    let create_only = q.create == Some(1);
    match file_op(&app, &node, FileOp::Write { path: path.clone(), data: STANDARD.encode(&body), create_only }).await {
        Ok(_) => {
            logged(&app, &node, &user, format!("{} {} {path}", user.username, if create_only { "uploaded" } else { "saved" }));
            Json(json!({ "ok": true })).into_response()
        }
        Err(e) => e.into_response(),
    }
}

#[derive(Deserialize)]
struct PathBody {
    path: String,
}

#[derive(Deserialize)]
struct RenameBody {
    from: String,
    to: String,
}

async fn mkdir(State(app): State<Arc<App>>, headers: HeaderMap, Path(node): Path<String>, Json(b): Json<PathBody>) -> Response {
    let user = match require_admin(&app, &headers) {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };
    match file_op(&app, &node, FileOp::Mkdir { path: b.path.clone() }).await {
        Ok(_) => {
            logged(&app, &node, &user, format!("{} created folder {}", user.username, b.path));
            Json(json!({ "ok": true })).into_response()
        }
        Err(e) => e.into_response(),
    }
}

async fn rename(State(app): State<Arc<App>>, headers: HeaderMap, Path(node): Path<String>, Json(b): Json<RenameBody>) -> Response {
    let user = match require_admin(&app, &headers) {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };
    match file_op(&app, &node, FileOp::Rename { from: b.from.clone(), to: b.to.clone() }).await {
        Ok(_) => {
            logged(&app, &node, &user, format!("{} renamed {} to {}", user.username, b.from, b.to));
            Json(json!({ "ok": true })).into_response()
        }
        Err(e) => e.into_response(),
    }
}

async fn delete(State(app): State<Arc<App>>, headers: HeaderMap, Path(node): Path<String>, Json(b): Json<PathBody>) -> Response {
    let user = match require_admin(&app, &headers) {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };
    match file_op(&app, &node, FileOp::Delete { path: b.path.clone() }).await {
        Ok(_) => {
            app.log(Some(&node), "warn", &format!("{} deleted {}", user.username, b.path), Some(&user.username));
            Json(json!({ "ok": true })).into_response()
        }
        Err(e) => e.into_response(),
    }
}

// ---------- terminal ----------

#[derive(Deserialize)]
struct TermQuery {
    container: Option<String>,
    cols: Option<u16>,
    rows: Option<u16>,
}

/// O browser envia cookies também em WebSockets de outros sites: só aceitamos a nossa origem.
fn same_origin(headers: &HeaderMap) -> bool {
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    headers
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .and_then(|o| url::Url::parse(o).ok())
        .is_some_and(|o| o.host_str().map(|h| match o.port() { Some(p) => format!("{h}:{p}"), None => h.to_string() }).as_deref() == Some(host))
}

#[derive(Deserialize)]
struct LogsQuery {
    container: String,
    tail: Option<u32>,
}

/// Logs de um contentor em direto, pelo mesmo túnel dos terminais (só leitura).
async fn logs(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(node): Path<String>,
    Query(q): Query<LogsQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    if let Err(e) = require_user(&app, &headers) {
        return e.into_response();
    }
    if !same_origin(&headers) {
        return (StatusCode::FORBIDDEN, "logs must be opened from Cronos itself").into_response();
    }
    let (tx, id) = {
        let nodes = app.nodes.read().await;
        let Some(n) = nodes.get(&node) else { return (StatusCode::NOT_FOUND, "unknown node").into_response() };
        let Some(tx) = n.tx.clone() else { return (StatusCode::SERVICE_UNAVAILABLE, "node is offline").into_response() };
        let Some(c) = n.containers.iter().find(|c| c.id == q.container || c.name == q.container) else {
            return (StatusCode::NOT_FOUND, "unknown container").into_response();
        };
        (tx, c.id.clone())
    };
    let tail = q.tail.unwrap_or(300);
    ws.on_upgrade(move |socket| async move {
        let session = hex::encode(rand::random::<[u8; 8]>());
        let (out_tx, out_rx) = mpsc::channel::<TermEvent>(512);
        app.terms.lock().unwrap_or_else(|e| e.into_inner()).insert(session.clone(), (node.clone(), out_tx));
        if tx.send(HubMsg::LogsOpen { session: session.clone(), container_id: id, tail }).await.is_err() {
            app.terms.lock().unwrap_or_else(|e| e.into_inner()).remove(&session);
            return;
        }
        relay(socket, session.clone(), tx.clone(), out_rx).await;
        app.terms.lock().unwrap_or_else(|e| e.into_inner()).remove(&session);
        let _ = tx.send(HubMsg::TermClose { session }).await;
    })
}

async fn stack_op(app: &App, node: &str, op: StackOp) -> Result<StackReply, ApiError> {
    match ask_agent(app, node, |request_id| HubMsg::Stack { request_id, op }, Duration::from_secs(30)).await? {
        AgentMsg::StackResult { result: Ok(r), .. } => Ok(r),
        AgentMsg::StackResult { result: Err(e), .. } => Err(err(StatusCode::BAD_REQUEST, e)),
        _ => Err(err(StatusCode::BAD_GATEWAY, "unexpected reply from agent (update the agent?)")),
    }
}

async fn node_does_stacks(app: &App, node: &str) -> Result<(), ApiError> {
    let nodes = app.nodes.read().await;
    let n = nodes.get(node).ok_or_else(|| err(StatusCode::NOT_FOUND, "unknown node"))?;
    if !n.info.as_ref().is_some_and(|i| i.stacks) {
        return Err(err(StatusCode::CONFLICT, "this node's agent is too old for stacks: update it"));
    }
    Ok(())
}

async fn stack_read(State(app): State<Arc<App>>, headers: HeaderMap, Path((node, project)): Path<(String, String)>) -> Response {
    if let Err(e) = require_user(&app, &headers) {
        return e.into_response();
    }
    if let Err(e) = node_does_stacks(&app, &node).await {
        return e.into_response();
    }
    match stack_op(&app, &node, StackOp::Read { project }).await {
        Ok(r) => Json(r).into_response(),
        Err(e) => e.into_response(),
    }
}

#[derive(Deserialize)]
struct StackWrite {
    file: String,
    data: String,
}

async fn stack_write(State(app): State<Arc<App>>, headers: HeaderMap, Path((node, project)): Path<(String, String)>, Json(body): Json<StackWrite>) -> Response {
    let user = match require_admin(&app, &headers) {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };
    if let Err(e) = node_does_stacks(&app, &node).await {
        return e.into_response();
    }
    let file = body.file.clone();
    match stack_op(&app, &node, StackOp::Write { project: project.clone(), file: body.file, data: body.data }).await {
        Ok(r) => {
            app.log(Some(&node), "action", &format!("{} saved {} of {project}", user.username, file.rsplit('/').next().unwrap_or(&file)), Some(&user.username));
            Json(r).into_response()
        }
        Err(e) => e.into_response(),
    }
}

#[derive(Deserialize)]
struct RunQuery {
    action: String,
}

/// WebSocket com a saída de `docker compose <action>` (só leitura).
async fn stack_run(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path((node, project)): Path<(String, String)>,
    Query(q): Query<RunQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    let user = match require_user(&app, &headers) {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };
    if !same_origin(&headers) {
        return (StatusCode::FORBIDDEN, "stacks must be run from Cronos itself").into_response();
    }
    let Some(action) = StackAction::parse(&q.action) else { return (StatusCode::BAD_REQUEST, "unknown action").into_response() };
    if let Err(e) = node_does_stacks(&app, &node).await {
        return e.into_response();
    }
    let tx = {
        let nodes = app.nodes.read().await;
        let Some(tx) = nodes.get(&node).and_then(|n| n.tx.clone()) else { return (StatusCode::SERVICE_UNAVAILABLE, "node is offline").into_response() };
        tx
    };
    app.log(Some(&node), "action", &format!("{} ran {} on {project}", user.username, action.as_str()), Some(&user.username));
    ws.on_upgrade(move |socket| async move {
        let session = hex::encode(rand::random::<[u8; 8]>());
        let (out_tx, out_rx) = mpsc::channel::<TermEvent>(512);
        app.terms.lock().unwrap_or_else(|e| e.into_inner()).insert(session.clone(), (node.clone(), out_tx));
        if tx.send(HubMsg::StackRun { session: session.clone(), project, action }).await.is_err() {
            app.terms.lock().unwrap_or_else(|e| e.into_inner()).remove(&session);
            return;
        }
        relay(socket, session.clone(), tx.clone(), out_rx).await;
        app.terms.lock().unwrap_or_else(|e| e.into_inner()).remove(&session);
        let _ = tx.send(HubMsg::TermClose { session }).await;
    })
}

/// Tarefas agendadas de todos os nós, mais os jobs de backup do Proxmox.
async fn schedules(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    if let Err(code) = require_view(&app, &headers) {
        return code.into_response();
    }
    let nodes: Vec<_> = app
        .nodes
        .read()
        .await
        .iter()
        .map(|(name, n)| {
            json!({
                "node": name,
                "connected": n.connected,
                // Agentes antigos (protocolo < 4) não leem tarefas agendadas.
                "supported": n.info.as_ref().is_none_or(|i| i.protocol >= 4),
                "schedules": n.schedules,
            })
        })
        .collect();
    let px = app.proxmox.read().await;
    Json(json!({
        "nodes": nodes,
        "proxmox": { "configured": px.configured, "ok": px.ok, "error": px.error, "jobs": px.backup_jobs },
    }))
    .into_response()
}

async fn schedules_refresh(State(app): State<Arc<App>>, headers: HeaderMap, Path(node): Path<String>) -> Response {
    if let Err(e) = require_admin(&app, &headers) {
        return e.into_response();
    }
    let tx = {
        let nodes = app.nodes.read().await;
        match nodes.get(&node) {
            None => return (StatusCode::NOT_FOUND, "unknown node").into_response(),
            Some(n) if n.info.as_ref().is_some_and(|i| i.protocol < 4) => {
                return (StatusCode::CONFLICT, "this node's agent is too old: update it").into_response()
            }
            Some(n) => n.tx.clone(),
        }
    };
    app.proxmox_changed.notify_one();
    match tx {
        Some(tx) if tx.send(HubMsg::RefreshSchedules).await.is_ok() => Json(json!({ "ok": true })).into_response(),
        _ => (StatusCode::SERVICE_UNAVAILABLE, "node is offline").into_response(),
    }
}

async fn health_refresh(State(app): State<Arc<App>>, headers: HeaderMap, Path(node): Path<String>) -> Response {
    if let Err(e) = require_admin(&app, &headers) {
        return e.into_response();
    }
    let tx = app.nodes.read().await.get(&node).and_then(|n| n.tx.clone());
    match tx {
        Some(tx) if tx.send(HubMsg::RefreshHealth).await.is_ok() => Json(json!({ "ok": true })).into_response(),
        _ => (StatusCode::SERVICE_UNAVAILABLE, "node is offline").into_response(),
    }
}

/// Mensagens do browser: {"t":"i","d":"<texto>"} (teclas) ou {"t":"r","c":80,"r":24} (tamanho).
#[derive(Deserialize)]
struct BrowserMsg {
    t: String,
    d: Option<String>,
    c: Option<u16>,
    r: Option<u16>,
}

async fn terminal(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(node): Path<String>,
    Query(q): Query<TermQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    let user = match require_user(&app, &headers) {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };
    if !same_origin(&headers) {
        return (StatusCode::FORBIDDEN, "terminal must be opened from Cronos itself").into_response();
    }
    let tx = {
        let nodes = app.nodes.read().await;
        let Some(n) = nodes.get(&node) else { return (StatusCode::NOT_FOUND, "unknown node").into_response() };
        let Some(tx) = n.tx.clone() else { return (StatusCode::SERVICE_UNAVAILABLE, "node is offline").into_response() };
        tx
    };
    let (target, what) = match q.container.filter(|c| !c.is_empty()) {
        Some(id) => {
            let name = app
                .nodes
                .read()
                .await
                .get(&node)
                .and_then(|n| n.containers.iter().find(|c| c.id == id || c.name == id).map(|c| c.name.clone()))
                .unwrap_or_else(|| id.clone());
            (TermTarget::Container { id }, format!("a console in {name}"))
        }
        None => (TermTarget::Host, "a shell".to_string()),
    };
    let cols = q.cols.unwrap_or(120).clamp(20, 500);
    let rows = q.rows.unwrap_or(32).clamp(5, 200);
    ws.on_upgrade(move |socket| async move {
        let session = hex::encode(rand::random::<[u8; 8]>());
        let (out_tx, out_rx) = mpsc::channel::<TermEvent>(256);
        app.terms.lock().unwrap_or_else(|e| e.into_inner()).insert(session.clone(), (node.clone(), out_tx));
        if tx.send(HubMsg::TermOpen { session: session.clone(), target, cols, rows }).await.is_err() {
            app.terms.lock().unwrap_or_else(|e| e.into_inner()).remove(&session);
            return;
        }
        app.log(Some(&node), "action", &format!("{} opened {what} on {node}", user.username), Some(&user.username));
        relay(socket, session.clone(), tx.clone(), out_rx).await;
        app.terms.lock().unwrap_or_else(|e| e.into_inner()).remove(&session);
        let _ = tx.send(HubMsg::TermClose { session }).await;
    })
}

async fn relay(mut socket: WebSocket, session: String, agent: mpsc::Sender<HubMsg>, mut out: mpsc::Receiver<TermEvent>) {
    loop {
        tokio::select! {
            ev = out.recv() => match ev {
                Some(TermEvent::Output(bytes)) => {
                    if socket.send(Message::Binary(bytes.into())).await.is_err() { break; }
                }
                Some(TermEvent::Exit(message)) => {
                    let _ = socket.send(Message::Text(json!({ "exit": message }).to_string().into())).await;
                    let _ = socket.send(Message::Close(None)).await;
                    break;
                }
                None => break,
            },
            msg = socket.recv() => match msg {
                Some(Ok(Message::Text(t))) => {
                    let Ok(m) = serde_json::from_str::<BrowserMsg>(&t) else { continue };
                    let hub_msg = match m.t.as_str() {
                        "i" => HubMsg::TermInput { session: session.clone(), data: STANDARD.encode(m.d.unwrap_or_default()) },
                        "r" => HubMsg::TermResize { session: session.clone(), cols: m.c.unwrap_or(80).clamp(20, 500), rows: m.r.unwrap_or(24).clamp(5, 200) },
                        _ => continue,
                    };
                    if agent.send(hub_msg).await.is_err() { break; }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                _ => {}
            },
        }
    }
}
