//! Ícones dos serviços e contentores, como no Glance: dashboard-icons (di:), selfh.st (sh:),
//! simple-icons (si:) ou um URL. `auto:a,b,c` tenta cada nome no dashboard-icons e no selfh.st.
//! Ficam guardados em <data>/icons, por isso só se descarregam uma vez.

use std::{path::PathBuf, sync::Arc, time::Duration};

use axum::{
    extract::{Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::{auth::require_view, state::App};

const MAX_BYTES: usize = 512 * 1024;
const MISS_TTL: Duration = Duration::from_secs(86_400);

fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 80 && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
}

/// URLs a tentar, por ordem, para uma referência de ícone.
fn candidates(r: &str) -> Vec<String> {
    let di = |n: &str| vec![
        format!("https://cdn.jsdelivr.net/gh/homarr-labs/dashboard-icons/svg/{n}.svg"),
        format!("https://cdn.jsdelivr.net/gh/homarr-labs/dashboard-icons/png/{n}.png"),
    ];
    let sh = |n: &str| vec![
        format!("https://cdn.jsdelivr.net/gh/selfhst/icons/svg/{n}.svg"),
        format!("https://cdn.jsdelivr.net/gh/selfhst/icons/png/{n}.png"),
    ];
    if let Some(n) = r.strip_prefix("di:") {
        return if valid_name(n) { di(n) } else { vec![] };
    }
    if let Some(n) = r.strip_prefix("sh:") {
        return if valid_name(n) { sh(n) } else { vec![] };
    }
    if let Some(n) = r.strip_prefix("si:") {
        return if valid_name(n) { vec![format!("https://cdn.jsdelivr.net/npm/simple-icons@latest/icons/{n}.svg")] } else { vec![] };
    }
    if let Some(list) = r.strip_prefix("auto:") {
        return list.split(',').filter(|n| valid_name(n)).take(5).flat_map(|n| [di(n), sh(n)].concat()).collect();
    }
    if r.starts_with("https://") && r.len() < 500 {
        return vec![r.to_string()];
    }
    vec![]
}

fn kind_of(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG") {
        return Some("image/png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        return Some("image/webp");
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).to_lowercase();
    (head.contains("<svg")).then_some("image/svg+xml")
}

#[derive(Deserialize)]
pub struct IconQuery {
    r#ref: String,
}

pub async fn handler(State(app): State<Arc<App>>, headers: HeaderMap, Query(q): Query<IconQuery>) -> Response {
    if let Err(code) = require_view(&app, &headers) {
        return code.into_response();
    }
    let dir = PathBuf::from(&app.cfg.data_dir).join("icons");
    let key = hex::encode(Sha256::digest(q.r#ref.as_bytes()));
    let hit = dir.join(format!("{key}.img"));
    let miss = dir.join(format!("{key}.miss"));

    if let Ok(bytes) = tokio::fs::read(&hit).await {
        return serve(bytes);
    }
    if let Ok(meta) = tokio::fs::metadata(&miss).await {
        if meta.modified().ok().and_then(|m| m.elapsed().ok()).is_some_and(|age| age < MISS_TTL) {
            return StatusCode::NOT_FOUND.into_response();
        }
    }

    let client = reqwest::Client::builder().timeout(Duration::from_secs(4)).build().expect("http client");
    let _ = tokio::fs::create_dir_all(&dir).await;
    let mut net_error = false;
    for url in candidates(&q.r#ref) {
        let Ok(r) = client.get(&url).send().await else {
            net_error = true;
            continue;
        };
        if !r.status().is_success() {
            continue;
        }
        let Ok(bytes) = r.bytes().await else { continue };
        if bytes.len() > MAX_BYTES || kind_of(&bytes).is_none() {
            continue;
        }
        let _ = tokio::fs::write(&hit, &bytes).await;
        return serve(bytes.to_vec());
    }
    // Só guarda "não existe" se o CDN respondeu; uma falha de rede tenta outra vez da próxima.
    if !net_error {
        let _ = tokio::fs::write(&miss, b"").await;
    }
    StatusCode::NOT_FOUND.into_response()
}

fn serve(bytes: Vec<u8>) -> Response {
    let Some(ct) = kind_of(&bytes) else { return StatusCode::NOT_FOUND.into_response() };
    (
        [
            (header::CONTENT_TYPE, ct),
            (header::CACHE_CONTROL, "public, max-age=86400"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            // Um SVG aberto diretamente não pode correr scripts.
            (header::CONTENT_SECURITY_POLICY, "default-src 'none'; style-src 'unsafe-inline'; sandbox"),
        ],
        bytes,
    )
        .into_response()
}
