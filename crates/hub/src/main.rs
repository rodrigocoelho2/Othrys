//! othrys-hub: recebe os agentes, guarda histórico em SQLite e serve a API + o frontend.

mod agents;
mod api;
mod auth;
mod catalog;
mod config;
mod db;
mod icons;
mod issues;
mod map;
mod media;
mod proxmox;
mod services;
mod state;

use std::sync::Arc;

use anyhow::Result;
use axum::{
    extract::Request,
    http::{header, HeaderValue},
    middleware::Next,
    response::Response,
    routing::get,
    Router,
};
use tower_http::{
    compression::CompressionLayer,
    services::{ServeDir, ServeFile},
};
use tracing::info;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,tower_http=warn".into()),
        )
        .init();

    let cfg = config::Config::from_env()?;
    let db = db::Db::open(&cfg.data_dir)?;
    let app = Arc::new(state::App::new(cfg, db));

    tokio::spawn(services::run(app.clone()));
    tokio::spawn(icons::copy_glance_icons(app.clone()));
    tokio::spawn(proxmox::run(app.clone()));
    tokio::spawn(issues::run(app.clone()));
    tokio::spawn(state::maintenance(app.clone()));

    let web_dir = app.cfg.web_dir.clone();
    let index = format!("{web_dir}/200.html");
    let static_files = ServeDir::new(&web_dir).precompressed_gzip().fallback(ServeFile::new(index));

    let router = Router::new()
        .route("/agent/ws", get(agents::ws_handler))
        .nest("/api", api::router())
        .nest("/auth", auth::router())
        .route("/healthz", get(|| async { "ok" }))
        .fallback_service(static_files)
        .layer(axum::middleware::from_fn(cache_headers))
        .layer(CompressionLayer::new())
        .with_state(app.clone());

    let listener = tokio::net::TcpListener::bind(&app.cfg.bind).await?;
    info!(
        "othrys-hub {} listening on {} (Discord sign-in: {})",
        env!("CARGO_PKG_VERSION"),
        app.cfg.bind,
        if app.cfg.discord.is_some() { "on" } else { "off, read-only mode" }
    );
    axum::serve(listener, router).with_graceful_shutdown(shutdown()).await?;
    Ok(())
}

/// Sem isto o browser decide sozinho quanto tempo guarda a página, e depois de uma atualização
/// continua a abrir a versão antiga. Os ficheiros com hash no nome nunca mudam; o resto confirma-se.
async fn cache_headers(req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let hashed = path.starts_with("/_app/immutable/") || (path.starts_with("/diagram/_framework/") && fingerprinted(path));
    let mut res = next.run(req).await;
    // Um ficheiro com hash que já não existe devolve a página: essa não se guarda.
    let page = res.headers().get(header::CONTENT_TYPE).is_some_and(|t| t.as_bytes().starts_with(b"text/html"));
    let value = if hashed && !page && res.status().is_success() { "public, max-age=31536000, immutable" } else { "no-cache" };
    res.headers_mut().entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static(value));
    res
}

/// Os ficheiros do .NET têm o hash antes da extensão: `dotnet.runtime.ab12cd34ef.js`.
fn fingerprinted(path: &str) -> bool {
    let mut parts = path.rsplit('/').next().unwrap_or("").rsplit('.');
    parts.nth(1).is_some_and(|h| h.len() == 10 && h.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) && h.bytes().any(|b| b.is_ascii_digit()))
}

async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            s.recv().await;
        }
    };
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
}
