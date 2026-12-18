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
    if let Some(n) = r.strip_prefix("mdi:") {
        return if valid_name(n) { vec![format!("https://cdn.jsdelivr.net/npm/@mdi/svg@latest/svg/{n}.svg")] } else { vec![] };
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

/// Pasta com ícones próprios (ex.: os SVG dos teus apps copiados do Glance). `kardia.svg` é usado
/// automaticamente para o app "kardia"; também se pode pedir com `custom:kardia.svg`.
fn custom_dir(app: &App) -> PathBuf {
    PathBuf::from(&app.cfg.data_dir).join("icons-custom")
}

async fn custom_icon(app: &App, r: &str) -> Option<Vec<u8>> {
    let dir = custom_dir(app);
    let names: Vec<String> = if let Some(file) = r.strip_prefix("custom:") {
        vec![file.split('?').next().unwrap_or("").to_string()]
    } else if let Some(path) = r.strip_prefix("/assets/") {
        // Ícone próprio do Glance (copiado por copy_glance_icons).
        vec![path.rsplit('/').next().unwrap_or("").to_string()]
    } else if let Some(list) = r.strip_prefix("auto:") {
        list.split(',').flat_map(|n| ["svg", "png", "webp"].map(|e| format!("{n}.{e}"))).collect()
    } else {
        return None;
    };
    for n in names {
        if !valid_name(&n) {
            continue;
        }
        if let Ok(bytes) = tokio::fs::read(dir.join(&n)).await {
            if kind_of(&bytes).is_some() {
                return Some(bytes);
            }
        }
    }
    None
}

/// Carrega um ícone próprio (da UI). Fica em data/icons-custom/<nome>.<svg|png|…>.
pub async fn upload(State(app): State<Arc<App>>, headers: HeaderMap, axum::extract::Path(name): axum::extract::Path<String>, body: axum::body::Bytes) -> Response {
    if let Err(e) = crate::auth::require_admin(&app, &headers) {
        return e.into_response();
    }
    let stem: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' }).collect();
    let stem = stem.trim_matches('-').to_string();
    if stem.is_empty() || stem.len() > 60 {
        return (StatusCode::BAD_REQUEST, "invalid icon name").into_response();
    }
    let ext = match kind_of(&body) {
        Some("image/svg+xml") => "svg",
        Some("image/png") => "png",
        Some("image/jpeg") => "jpg",
        Some("image/webp") => "webp",
        _ => return (StatusCode::BAD_REQUEST, "use an SVG, PNG, JPEG or WebP image").into_response(),
    };
    if body.len() > MAX_BYTES {
        return (StatusCode::BAD_REQUEST, "icon is bigger than 512 KB").into_response();
    }
    let dir = custom_dir(&app);
    let _ = tokio::fs::create_dir_all(&dir).await;
    for e in ["svg", "png", "jpg", "webp"] {
        let _ = tokio::fs::remove_file(dir.join(format!("{stem}.{e}"))).await;
    }
    let file = format!("{stem}.{ext}");
    if let Err(e) = tokio::fs::write(dir.join(&file), &body).await {
        return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
    }
    axum::Json(serde_json::json!({ "ok": true, "icon": format!("custom:{file}") })).into_response()
}

pub async fn handler(State(app): State<Arc<App>>, headers: HeaderMap, Query(q): Query<IconQuery>) -> Response {
    if let Err(code) = require_view(&app, &headers) {
        return code.into_response();
    }
    if let Some(bytes) = custom_icon(&app, &q.r#ref).await {
        return serve(bytes);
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
            (header::CACHE_CONTROL, "public, max-age=3600"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            // Um SVG aberto diretamente não pode correr scripts.
            (header::CONTENT_SECURITY_POLICY, "default-src 'none'; style-src 'unsafe-inline'; sandbox"),
        ],
        bytes,
    )
        .into_response()
}

/// Copia os ícones próprios que o glance.yml usa (`/assets/...`) do Glance para data/icons-custom,
/// para o Othrys os ter mesmo depois de o Glance ir abaixo. Só copia os que ainda não existem.
pub async fn copy_glance_icons(app: Arc<App>) {
    let (Some(base), Some(file)) = (app.cfg.glance_url.clone(), app.cfg.glance_file.clone()) else { return };
    let dir = std::path::Path::new(&file).parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let mut text = String::new();
    if let Ok(mut rd) = tokio::fs::read_dir(&dir).await {
        while let Ok(Some(e)) = rd.next_entry().await {
            let p = e.path();
            if matches!(p.extension().and_then(|x| x.to_str()), Some("yml" | "yaml")) {
                text.push_str(&tokio::fs::read_to_string(&p).await.unwrap_or_default());
                text.push('\n');
            }
        }
    }
    let mut paths: Vec<String> = Vec::new();
    for (i, _) in text.match_indices("/assets/") {
        let rest = &text[i..];
        let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || "/._-".contains(c))).unwrap_or(rest.len());
        let p = &rest[..end];
        if [".svg", ".png", ".webp", ".jpg"].iter().any(|x| p.ends_with(x)) && !p.contains("..") && !paths.iter().any(|q| q == p) {
            paths.push(p.to_string());
        }
    }
    if paths.is_empty() {
        return;
    }
    let out = custom_dir(&app);
    let _ = tokio::fs::create_dir_all(&out).await;
    let http = reqwest::Client::builder().timeout(Duration::from_secs(5)).build().expect("http client");
    let mut copied = 0;
    for p in paths {
        let name = p.rsplit('/').next().unwrap_or("").to_string();
        if !valid_name(&name) || tokio::fs::metadata(out.join(&name)).await.is_ok() {
            continue;
        }
        let Ok(r) = http.get(format!("{base}{p}")).send().await else { continue };
        if !r.status().is_success() {
            continue;
        }
        let Ok(bytes) = r.bytes().await else { continue };
        if bytes.len() <= MAX_BYTES && kind_of(&bytes).is_some() && tokio::fs::write(out.join(&name), &bytes).await.is_ok() {
            copied += 1;
        }
    }
    if copied > 0 {
        tracing::info!(copied, "copied custom icons from Glance");
    }
}
