use std::{convert::Infallible, sync::Arc, time::Duration};

use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{sse::{Event as SseEvent, KeepAlive, Sse}, IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use futures_util::{Stream, StreamExt};
use othrys_protocol::{ContainerAction, HubMsg};
use serde::Deserialize;
use serde_json::json;
use tokio_stream::wrappers::BroadcastStream;

use crate::{
    auth::{current_user, require_admin, require_view},
    state::{App, Event},
};

pub fn router() -> Router<Arc<App>> {
    Router::new()
        .route("/me", get(me))
        .route("/state", get(state))
        .route("/events", get(events))
        .route("/activity", get(activity))
        .route("/nodes/{node}/history", get(history))
        .route("/nodes/{node}/containers/{id}/{action}", post(container_action))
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
        "activity": app.db.recent_activity(30).unwrap_or_default(),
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
        };
        let data = match e {
            Event::Node(n) => serde_json::to_string(&n),
            Event::Services(s) => serde_json::to_string(&s),
            Event::Activity(a) => serde_json::to_string(&a),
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
        return (StatusCode::BAD_REQUEST, "ação desconhecida").into_response();
    };

    let (tx, name) = {
        let nodes = app.nodes.read().await;
        let Some(n) = nodes.get(&node) else { return (StatusCode::NOT_FOUND, "nó desconhecido").into_response() };
        let Some(c) = n.containers.iter().find(|c| c.id == id || c.name == id) else {
            return (StatusCode::NOT_FOUND, "contentor desconhecido").into_response();
        };
        let Some(tx) = n.tx.clone() else { return (StatusCode::SERVICE_UNAVAILABLE, "nó desligado").into_response() };
        (tx, c.name.clone())
    };

    let request_id = hex::encode(rand::random::<[u8; 8]>());
    let (wait_tx, wait_rx) = tokio::sync::oneshot::channel();
    app.pending.lock().unwrap_or_else(|e| e.into_inner()).insert(request_id.clone(), wait_tx);

    let verb = match action {
        ContainerAction::Start => "iniciar",
        ContainerAction::Stop => "parar",
        ContainerAction::Restart => "reiniciar",
    };
    if tx.send(HubMsg::ContainerAction { request_id: request_id.clone(), container_id: id, action }).await.is_err() {
        app.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&request_id);
        return (StatusCode::SERVICE_UNAVAILABLE, "nó desligado").into_response();
    }

    let result = tokio::time::timeout(Duration::from_secs(60), wait_rx).await;
    app.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&request_id);
    match result {
        Ok(Ok((true, _))) => {
            app.log(Some(&node), "action", &format!("{} pediu para {verb} {name}", user.username), Some(&user.username));
            Json(json!({ "ok": true })).into_response()
        }
        Ok(Ok((false, msg))) => {
            app.log(Some(&node), "error", &format!("falhou {verb} {name}: {msg}"), Some(&user.username));
            (StatusCode::BAD_GATEWAY, msg).into_response()
        }
        _ => (StatusCode::GATEWAY_TIMEOUT, "o agente não respondeu a tempo").into_response(),
    }
}
