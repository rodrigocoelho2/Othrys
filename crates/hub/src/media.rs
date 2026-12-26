//! Página Media: junta o que o Seerr, o Sonarr, o Radarr, o Lidarr, o Prowlarr, o Bazarr e o
//! Jellyfin sabem de cada título, do pedido até poder ser visto.
//!
//! As chaves de API são lidas dos ficheiros de configuração de cada app, pelo agente do nó onde
//! ela corre. Ficam só em memória: nunca vão para a base de dados, para os logs nem para o browser.
//! Só se pergunta às apps quando alguém tem a página aberta.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
    time::Duration,
};

use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use othrys_protocol::{FileOp, FileReply};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tracing::{info, warn};

use crate::{
    api::file_op,
    auth::{require_admin, require_view},
    state::{now, App},
};

const MAX_AGE: i64 = 25;
/// Depois de não encontrar uma chave, quanto tempo esperar até voltar a procurar.
const LOOK_AGAIN: i64 = 600;
const READY_DAYS: i64 = 7;

/// (app, nomes possíveis do contentor)
const APPS: [(&str, &[&str]); 9] = [
    ("seerr", &["seerr", "jellyseerr", "overseerr"]),
    ("radarr", &["radarr"]),
    ("sonarr", &["sonarr"]),
    ("lidarr", &["lidarr"]),
    ("prowlarr", &["prowlarr"]),
    ("bazarr", &["bazarr"]),
    ("qbittorrent", &["qbittorrent"]),
    ("flaresolverr", &["flaresolverr"]),
    ("jellyfin", &["jellyfin"]),
];
const WITH_KEY: [&str; 6] = ["seerr", "radarr", "sonarr", "lidarr", "prowlarr", "bazarr"];

#[derive(Clone)]
struct Creds {
    key: String,
    base: String,
}

#[derive(Default)]
pub struct Media {
    creds: HashMap<&'static str, Creds>,
    looked_at: i64,
    view: MediaView,
}

#[derive(Serialize, Clone, Default)]
pub struct MediaView {
    pub updated: i64,
    pub apps: HashMap<&'static str, AppView>,
    pub items: Vec<Item>,
    pub library: HashMap<&'static str, Library>,
    pub storage: Option<Storage>,
    /// Pedidos do Seerr por satisfazer.
    pub requests: Option<u64>,
}

#[derive(Serialize, Clone, Default)]
pub struct AppView {
    pub name: String,
    pub icon: String,
    pub url: String,
    pub node: Option<String>,
    /// ok, down, key (falta a chave), error
    pub status: &'static str,
    pub error: Option<String>,
    /// Números próprios da app (queue, working/total, missing, watching).
    pub n: Option<u64>,
    pub total: Option<u64>,
}

#[derive(Serialize, Clone, Default)]
pub struct Library {
    pub count: u64,
    pub total: u64,
    pub size: u64,
}

#[derive(Serialize, Clone)]
pub struct Storage {
    pub name: String,
    pub free: u64,
    pub pct: Option<f64>,
}

#[derive(Serialize, Clone, Default, Debug, PartialEq)]
pub struct Item {
    pub id: String,
    /// movie, tv, music
    pub kind: &'static str,
    pub app: &'static str,
    pub title: String,
    pub year: Option<i64>,
    /// "S02E04", "Season 2, 10 episodes"…
    pub part: Option<String>,
    /// stuck, downloading, waiting, unreleased, ready
    pub state: &'static str,
    /// Onde está: request, search, download, import, library
    pub stage: &'static str,
    /// Porque parou, em poucas palavras (para o diagrama).
    pub short: Option<String>,
    pub reason: Option<String>,
    pub pct: Option<u8>,
    pub eta: Option<i64>,
    pub since: Option<i64>,
    pub by: Option<String>,
    pub url: String,
    pub queue_id: Option<i64>,
    pub target: Option<i64>,
}

// ---------- datas e textos ----------

/// Segundos Unix de uma data ISO ("2026-12-20T10:00:00Z", com ou sem frações).
fn ts(v: &Value) -> Option<i64> {
    let s = v.as_str()?;
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let (h, mi, se) = (n(11, 13).unwrap_or(0), n(14, 16).unwrap_or(0), n(17, 19).unwrap_or(0));
    // Dias desde 1970 (algoritmo de Howard Hinnant).
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    (y > 1900).then_some(days * 86_400 + h * 3600 + mi * 60 + se)
}

/// "1.02:03:04" ou "02:03:04" (TimeSpan do .NET) em segundos.
fn span(v: &Value) -> Option<i64> {
    let s = v.as_str()?;
    let (days, rest) = match s.split_once('.') {
        Some((d, r)) if r.contains(':') => (d.parse::<i64>().ok()?, r),
        _ => (0, s.split('.').next()?),
    };
    let p: Vec<i64> = rest.split(':').map(|x| x.split('.').next().unwrap_or("0").parse().unwrap_or(0)).collect();
    (p.len() == 3).then(|| days * 86_400 + p[0] * 3600 + p[1] * 60 + p[2])
}

fn u(v: &Value) -> u64 {
    v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.0) as u64)).unwrap_or(0)
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

/// (frase, versão curta) para o que as apps dizem de um download que não avança.
fn explain(msg: &str, state: &str, status: &str) -> (String, &'static str) {
    let m = msg.to_lowercase();
    let is = |s: &str| m.contains(s);
    if is("stalled") {
        return ("Nobody is sharing it".into(), "stalled");
    }
    if is("downloading metadata") {
        return ("Still waiting for the first peer".into(), "stalled");
    }
    if is("missing files") {
        return ("Its files are gone from the download folder".into(), "no files");
    }
    if is("not enough") && is("space") || is("disk space") {
        return ("Not enough disk space".into(), "disk full");
    }
    if status == "downloadClientUnavailable" {
        return ("The download client is not answering".into(), "no client");
    }
    if is("no files found are eligible") {
        return ("The download has no usable video file".into(), "no video");
    }
    if is("not an upgrade") {
        return ("You already have it in the same quality or better".into(), "not better");
    }
    if is("dangerous") || is("potentially") || is("executable") {
        return ("It contains a suspicious file".into(), "suspicious");
    }
    let short = match state {
        "importPending" | "importBlocked" | "importFailed" => "not moved",
        "failed" | "failedPending" | "downloadFailed" | "downloadFailedPending" => "failed",
        _ => "stuck",
    };
    let long = if msg.is_empty() {
        match short {
            "not moved" => "Downloaded, but not moved to the library".to_string(),
            "failed" => "The download failed".to_string(),
            _ => "The download is not moving".to_string(),
        }
    } else {
        msg.trim().trim_end_matches('.').to_string()
    };
    (long, short)
}

// ---------- fila do Sonarr / Radarr / Lidarr ----------

struct Names {
    title: String,
    year: Option<i64>,
    part: Option<String>,
    target: Option<i64>,
    path: String,
}

fn names(app: &str, r: &Value) -> Names {
    let fallback = || text(&r["title"]);
    match app {
        "radarr" => {
            let m = &r["movie"];
            let t = m["title"].as_str().map(str::to_string);
            Names { path: if t.is_some() { format!("/movie/{}", u(&m["tmdbId"])) } else { "/activity/queue".into() }, title: t.unwrap_or_else(fallback), year: m["year"].as_i64().filter(|y| *y > 0), part: None, target: r["movieId"].as_i64() }
        }
        "sonarr" => {
            let s = &r["series"];
            let t = s["title"].as_str().map(str::to_string);
            let e = &r["episode"];
            let part = match (e["seasonNumber"].as_i64().or(r["seasonNumber"].as_i64()), e["episodeNumber"].as_i64()) {
                (Some(a), Some(b)) => Some(format!("S{a:02}E{b:02}")),
                (Some(a), None) => Some(format!("Season {a}")),
                _ => None,
            };
            Names { path: s["titleSlug"].as_str().map(|x| format!("/series/{x}")).unwrap_or_else(|| "/activity/queue".into()), title: t.unwrap_or_else(fallback), year: None, part, target: r["seriesId"].as_i64() }
        }
        _ => {
            let a = r["artist"]["artistName"].as_str().map(str::to_string);
            Names { path: r["artist"]["foreignArtistId"].as_str().map(|x| format!("/artist/{x}")).unwrap_or_else(|| "/activity/queue".into()), title: a.unwrap_or_else(fallback), year: None, part: r["album"]["title"].as_str().map(str::to_string), target: r["albumId"].as_i64() }
        }
    }
}

fn kind(app: &str) -> &'static str {
    match app {
        "radarr" => "movie",
        "sonarr" => "tv",
        _ => "music",
    }
}

/// Uma linha por download: um pacote de uma temporada vem repetido, uma vez por episódio.
fn queue(app: &'static str, base: &str, records: &[Value]) -> Vec<Item> {
    let mut groups: Vec<(String, Vec<&Value>)> = Vec::new();
    for r in records {
        let key = r["downloadId"].as_str().filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| r["id"].to_string());
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1.push(r),
            None => groups.push((key, vec![r])),
        }
    }
    groups
        .into_iter()
        .filter_map(|(_, rs)| {
            let r = rs[0];
            let mut n = names(app, r);
            if app == "sonarr" && rs.len() > 1 {
                let seasons: HashSet<i64> = rs.iter().filter_map(|x| x["episode"]["seasonNumber"].as_i64().or(x["seasonNumber"].as_i64())).collect();
                n.part = Some(match seasons.iter().next() {
                    Some(s) if seasons.len() == 1 => format!("Season {s}, {} episodes", rs.len()),
                    _ => format!("{} episodes", rs.len()),
                });
            }
            let (status, state, tracked) = (text(&r["status"]), text(&r["trackedDownloadState"]), text(&r["trackedDownloadStatus"]));
            if matches!(state.as_str(), "imported" | "ignored") {
                return None;
            }
            let (size, left) = (r["size"].as_f64().unwrap_or(0.0), r["sizeleft"].as_f64().unwrap_or(0.0));
            let pct = (size > 0.0).then(|| (((size - left) / size) * 100.0).clamp(0.0, 100.0) as u8);
            // A 1.ª mensagem útil: a do título repete-se, as de baixo dizem porquê.
            let msg = rs
                .iter()
                .find_map(|x| x["errorMessage"].as_str().filter(|s| !s.is_empty()).map(str::to_string))
                .or_else(|| rs.iter().flat_map(|x| x["statusMessages"].as_array().into_iter().flatten()).flat_map(|m| m["messages"].as_array().into_iter().flatten()).find_map(|m| m.as_str().map(str::to_string)))
                .or_else(|| rs.iter().flat_map(|x| x["statusMessages"].as_array().into_iter().flatten()).find_map(|m| m["title"].as_str().filter(|t| Some(*t) != r["title"].as_str()).map(str::to_string)))
                .unwrap_or_default();
            let importing = state.starts_with("import");
            let failed = state.to_lowercase().contains("failed") || status == "failed";
            let trouble = tracked == "warning" || tracked == "error" || matches!(status.as_str(), "warning" | "downloadClientUnavailable") || !text(&r["errorMessage"]).is_empty();
            let stuck = failed || state == "importBlocked" || (trouble && status != "delay");
            let (reason, short) = if stuck {
                let (a, b) = explain(&msg, &state, &status);
                (Some(a), Some(b.to_string()))
            } else {
                let s = match (importing, status.as_str()) {
                    (true, _) => Some("Moving to the library"),
                    (_, "paused") => Some("Paused"),
                    (_, "queued") => Some("In line"),
                    (_, "delay") => Some("Waiting for a better release"),
                    _ => None,
                };
                (s.map(str::to_string), if importing { Some("moving".into()) } else { None })
            };
            Some(Item {
                id: format!("{app}:q:{}", r["id"]),
                kind: kind(app),
                app,
                title: n.title,
                year: n.year,
                part: n.part,
                state: if stuck { "stuck" } else { "downloading" },
                stage: if importing { "import" } else { "download" },
                short,
                reason,
                pct,
                eta: if stuck { None } else { span(&r["timeleft"]).filter(|s| *s > 0) },
                since: ts(&r["added"]),
                by: None,
                url: format!("{base}{}", if stuck && importing { "/activity/queue" } else { &n.path }),
                queue_id: r["id"].as_i64(),
                target: n.target,
            })
        })
        .collect()
}

/// Filmes que o Radarr procura e ainda não tem.
fn waiting_movies(base: &str, movies: &[Value], busy: &HashSet<i64>) -> Vec<Item> {
    movies
        .iter()
        .filter(|m| m["monitored"] == true && m["hasFile"] != true && m["id"].as_i64().is_some_and(|i| !busy.contains(&i)))
        .map(|m| {
            let out = m["isAvailable"] == true;
            Item {
                id: format!("radarr:w:{}", m["id"]),
                kind: "movie",
                app: "radarr",
                title: text(&m["title"]),
                year: m["year"].as_i64().filter(|y| *y > 0),
                state: if out { "waiting" } else { "unreleased" },
                stage: "search",
                short: Some(if out { "not found" } else { "not out yet" }.into()),
                reason: Some(if out { "Nothing found yet" } else { "Not released yet" }.into()),
                since: ts(&m["added"]),
                url: format!("{base}/movie/{}", u(&m["tmdbId"])),
                target: m["id"].as_i64(),
                ..Default::default()
            }
        })
        .collect()
}

/// Séries com episódios já emitidos que faltam.
fn waiting_series(base: &str, series: &[Value], busy: &HashSet<i64>) -> Vec<Item> {
    series
        .iter()
        .filter(|s| s["monitored"] == true && s["id"].as_i64().is_some_and(|i| !busy.contains(&i)))
        .filter_map(|s| {
            let (have, aired) = (u(&s["statistics"]["episodeFileCount"]), u(&s["statistics"]["episodeCount"]));
            (aired > have).then(|| Item {
                id: format!("sonarr:w:{}", s["id"]),
                kind: "tv",
                app: "sonarr",
                title: text(&s["title"]),
                part: Some(format!("{} episode{} missing", aired - have, if aired - have == 1 { "" } else { "s" })),
                state: "waiting",
                stage: "search",
                short: Some("not found".into()),
                reason: Some(format!("{have} of {aired} aired episodes here")),
                since: ts(&s["added"]),
                url: format!("{base}/series/{}", text(&s["titleSlug"])),
                target: s["id"].as_i64(),
                ..Default::default()
            })
        })
        .collect()
}

/// O que entrou na biblioteca nos últimos dias, uma linha por filme, temporada ou álbum.
fn ready(app: &'static str, base: &str, records: &[Value], since: i64) -> Vec<Item> {
    let mut out: Vec<(String, Item, HashSet<String>)> = Vec::new();
    for r in records {
        let ev = text(&r["eventType"]);
        if !matches!(ev.as_str(), "downloadFolderImported" | "trackFileImported" | "downloadImported") {
            continue;
        }
        let Some(at) = ts(&r["date"]).filter(|t| *t >= since) else { continue };
        let n = names(app, r);
        let season = r["episode"]["seasonNumber"].as_i64();
        let key = format!("{}:{}", n.target.unwrap_or(0), season.unwrap_or(-1));
        let ep = n.part.clone().unwrap_or_default();
        match out.iter_mut().find(|(k, _, _)| *k == key) {
            Some((_, i, eps)) => {
                eps.insert(ep);
                if let (Some(s), true) = (season, eps.len() > 1) {
                    i.part = Some(format!("Season {s}, {} episodes", eps.len()));
                }
                i.since = i.since.max(Some(at));
            }
            None => out.push((
                key.clone(),
                Item { id: format!("{app}:r:{key}"), kind: kind(app), app, title: n.title, year: n.year, part: n.part, state: "ready", stage: "library", since: Some(at), url: format!("{base}{}", n.path), target: n.target, ..Default::default() },
                HashSet::from([ep]),
            )),
        }
    }
    out.into_iter().map(|(_, i, _)| i).collect()
}

// ---------- chaves ----------

fn xml(s: &str, tag: &str) -> Option<String> {
    let a = s.find(&format!("<{tag}>"))? + tag.len() + 2;
    let b = s[a..].find("</")? + a;
    Some(s[a..b].trim().to_string()).filter(|v| !v.is_empty())
}

fn base_path(v: Option<String>) -> String {
    let v = v.unwrap_or_default();
    let v = v.trim_matches('/');
    if v.is_empty() { String::new() } else { format!("/{v}") }
}

fn parse_creds(app: &str, body: &str) -> Option<Creds> {
    match app {
        "seerr" => {
            let v: Value = serde_json::from_str(body).ok()?;
            Some(Creds { key: v["main"]["apiKey"].as_str().filter(|k| !k.is_empty())?.to_string(), base: String::new() })
        }
        "bazarr" => {
            let v: serde_yaml::Value = serde_yaml::from_str(body).ok()?;
            let key = match &v["auth"]["apikey"] {
                serde_yaml::Value::String(s) => s.clone(),
                serde_yaml::Value::Number(n) => n.to_string(),
                _ => return None,
            };
            Some(Creds { key, base: base_path(v["general"]["base_url"].as_str().map(str::to_string)) }).filter(|c| !c.key.is_empty())
        }
        _ => Some(Creds { key: xml(body, "ApiKey")?, base: base_path(xml(body, "UrlBase")) }),
    }
}

/// A que app pertence um ficheiro de configuração, pelo nome das pastas onde está.
fn owner(path: &str) -> Option<&'static str> {
    let p = path.to_lowercase();
    let (dir, file) = p.rsplit_once('/')?;
    let app = APPS.iter().find(|(a, names)| WITH_KEY.contains(a) && dir.split('/').any(|seg| names.iter().any(|n| seg == *n || seg.starts_with(&format!("{n}-")) || seg.ends_with(&format!("-{n}")))))?.0;
    match (app, file) {
        ("seerr", "settings.json") | ("bazarr", "config.yaml") => Some(app),
        ("radarr" | "sonarr" | "lidarr" | "prowlarr", "config.xml") => Some(app),
        _ => None,
    }
}

const SKIP: [&str; 14] = ["backup", "backups", "cache", "log", "logs", "mediacover", "metadata", "node_modules", "transcodes", "data_old", "definitions", "asp", "sentry", "restore"];

/// Procura os ficheiros de configuração nas pastas que o agente pode ler (as mesmas da página Files).
async fn find_keys(app: &App, node: &str, wanted: &mut HashSet<&'static str>, found: &mut HashMap<&'static str, Creds>) {
    let roots = app.nodes.read().await.get(node).filter(|n| n.connected).and_then(|n| n.info.as_ref().map(|i| i.file_roots.clone())).unwrap_or_default();
    let mut todo: VecDeque<(String, u8)> = roots.into_iter().map(|r| (r, 0)).collect();
    let mut asked = 0;
    while let Some((dir, depth)) = todo.pop_front() {
        if wanted.is_empty() || asked >= 300 {
            break;
        }
        asked += 1;
        let Ok(Ok(FileReply::Listing { entries, .. })) = tokio::time::timeout(Duration::from_secs(10), file_op(app, node, FileOp::List { path: dir.clone() })).await else { continue };
        for e in entries {
            let path = format!("{}/{}", dir.trim_end_matches('/'), e.name);
            if e.kind == "dir" {
                let low = e.name.to_lowercase();
                if depth < 5 && !low.starts_with('.') && !low.starts_with('@') && !low.starts_with('#') && !SKIP.contains(&low.as_str()) {
                    // As pastas com o nome de uma das apps primeiro.
                    if APPS.iter().any(|(_, ns)| ns.iter().any(|n| low.contains(n))) || low == "config" || low == "media" || low.contains("arr") {
                        todo.push_front((path, depth + 1));
                    } else {
                        todo.push_back((path, depth + 1));
                    }
                }
                continue;
            }
            let Some(a) = owner(&path).filter(|a| wanted.contains(a) && e.size < 2_000_000) else { continue };
            if let Ok(Ok(FileReply::Content { data, .. })) = tokio::time::timeout(Duration::from_secs(10), file_op(app, node, FileOp::Read { path: path.clone() })).await {
                let body = STANDARD.decode(data).ok().and_then(|b| String::from_utf8(b).ok()).unwrap_or_default();
                match parse_creds(a, &body) {
                    Some(c) => {
                        info!(app = a, %path, "media: API key found");
                        found.insert(a, c);
                        wanted.remove(a);
                    }
                    None => warn!(app = a, %path, "media: no API key in this file"),
                }
            }
        }
    }
}

// ---------- respostas grandes ----------

/// Os campos que esta página usa. As apps mandam muito mais (sinopses, imagens, temporadas…): com uma
/// biblioteca grande são dezenas de MB, e em memória várias vezes isso.
const FIELDS: &[&str] = &[
    "NowPlayingItem", "added", "album", "albumId", "artist", "artistName", "createdAt", "date", "disabledTill", "displayName", "downloadId", "enable", "episode",
    "episodeCount", "episodeFileCount", "episodeNumber", "episodes", "errorMessage", "eventType", "firstAirDate", "foreignArtistId", "freeSpace", "hasFile", "id",
    "indexerId", "isAvailable", "media", "messages", "monitored", "movie", "movieId", "movies", "name", "path", "records", "releaseDate", "requestedBy", "results",
    "seasonNumber", "series", "seriesId", "size", "sizeOnDisk", "sizeleft", "statistics", "status", "statusMessages", "timeleft", "title", "titleSlug", "tmdbId",
    "trackedDownloadState", "trackedDownloadStatus", "trackFileCount", "tvdbId", "type", "username", "year",
];

struct Slim;

impl<'de> serde::de::DeserializeSeed<'de> for Slim {
    type Value = Value;
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> serde::de::Visitor<'de> for Slim {
    type Value = Value;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("JSON")
    }
    fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_str<E>(self, v: &str) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
        let mut v = Vec::new();
        while let Some(x) = a.next_element_seed(Slim)? {
            v.push(x);
        }
        Ok(Value::Array(v))
    }
    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
        let mut m = serde_json::Map::new();
        while let Some(k) = a.next_key::<String>()? {
            if FIELDS.contains(&k.as_str()) {
                m.insert(k, a.next_value_seed(Slim)?);
            } else {
                a.next_value::<serde::de::IgnoredAny>()?;
            }
        }
        Ok(Value::Object(m))
    }
}

fn slim(b: &[u8]) -> Option<Value> {
    use serde::de::DeserializeSeed;
    let mut d = serde_json::Deserializer::from_slice(b);
    Slim.deserialize(&mut d).ok()
}

// ---------- recolha ----------

#[derive(Clone)]
struct Api {
    http: reqwest::Client,
    url: String,
    key: String,
    /// Poucas respostas em memória ao mesmo tempo.
    turn: Arc<tokio::sync::Semaphore>,
}

impl Api {
    async fn get(&self, path: &str) -> Result<Value, String> {
        let _turn = self.turn.acquire().await.map_err(|e| e.to_string())?;
        let r = self.http.get(format!("{}{path}", self.url)).header("X-Api-Key", &self.key).send().await.map_err(net)?;
        body(r).await
    }
}

/// O erro sem o endereço completo (pode ter parâmetros).
fn net(e: reqwest::Error) -> String {
    if e.is_timeout() { "no answer in time".into() } else if e.is_connect() { "could not connect".into() } else { e.without_url().to_string() }
}

async fn body(r: reqwest::Response) -> Result<Value, String> {
    let s = r.status();
    if s == StatusCode::UNAUTHORIZED || s == StatusCode::FORBIDDEN {
        return Err("the API key was refused".into());
    }
    if !s.is_success() {
        return Err(format!("answered HTTP {}", s.as_u16()));
    }
    let b = r.bytes().await.map_err(net)?;
    slim(&b).ok_or_else(|| "sent an answer Cronos can't read".into())
}

fn records(v: &Value) -> Vec<Value> {
    v["records"].as_array().or(v.as_array()).cloned().unwrap_or_default()
}

fn client() -> reqwest::Client {
    reqwest::Client::builder().timeout(Duration::from_secs(12)).danger_accept_invalid_certs(true).build().expect("http client")
}

async fn refresh(app: &App, m: &mut Media) {
    let mut v = MediaView { updated: now(), ..Default::default() };
    for (a, names) in APPS {
        let services = app.services.read().await;
        let Some(s) = services.iter().find(|s| s.container.as_deref().is_some_and(|c| names.contains(&c))) else { continue };
        let on = s.state == Some("running") && s.status != "down";
        v.apps.insert(a, AppView { name: s.name.clone(), icon: s.icon.clone(), url: s.url.trim_end_matches('/').to_string(), node: s.node.clone(), status: if on { "ok" } else { "down" }, ..Default::default() });
    }

    // Chaves que faltam, nos nós onde essas apps correm.
    let mut wanted: HashSet<&'static str> = WITH_KEY.iter().copied().filter(|a| v.apps.contains_key(a) && !m.creds.contains_key(a)).collect();
    if !wanted.is_empty() && now() - m.looked_at > LOOK_AGAIN {
        m.looked_at = now();
        let nodes: HashSet<String> = wanted.iter().filter_map(|a| v.apps[a].node.clone()).collect();
        for n in nodes {
            find_keys(app, &n, &mut wanted, &mut m.creds).await;
        }
    }

    let http = client();
    let turn = Arc::new(tokio::sync::Semaphore::new(2));
    let api = |a: &str| -> Option<Api> {
        let (view, c) = (v.apps.get(a)?, m.creds.get(a)?);
        (view.status == "ok" && !view.url.is_empty()).then(|| Api { http: http.clone(), url: format!("{}{}", view.url, c.base), key: c.key.clone(), turn: turn.clone() })
    };
    let (se, ra, so, li, pr, ba) = (api("seerr"), api("radarr"), api("sonarr"), api("lidarr"), api("prowlarr"), api("bazarr"));
    let ask = |a: &Option<Api>, p: String| {
        let a = a.clone();
        async move {
            match a {
                Some(a) => Some(a.get(&p).await),
                None => None,
            }
        }
    };
    let since = now() - READY_DAYS * 86_400;
    let (rq, movies, rh, rr, sq, series, sh, sr, lq, artists, lh) = tokio::join!(
        ask(&ra, "/api/v3/queue?pageSize=500&includeMovie=true".into()),
        ask(&ra, "/api/v3/movie".into()),
        ask(&ra, "/api/v3/history?pageSize=100&sortKey=date&sortDirection=descending&includeMovie=true".into()),
        ask(&ra, "/api/v3/rootfolder".into()),
        ask(&so, "/api/v3/queue?pageSize=500&includeSeries=true&includeEpisode=true".into()),
        ask(&so, "/api/v3/series".into()),
        ask(&so, "/api/v3/history?pageSize=200&sortKey=date&sortDirection=descending&includeSeries=true&includeEpisode=true".into()),
        ask(&so, "/api/v3/rootfolder".into()),
        ask(&li, "/api/v1/queue?pageSize=200&includeArtist=true&includeAlbum=true".into()),
        ask(&li, "/api/v1/artist".into()),
        ask(&li, "/api/v1/history?pageSize=100&sortKey=date&sortDirection=descending&includeArtist=true&includeAlbum=true".into()),
    );
    let (indexers, blocked, badges, reqs) = tokio::join!(
        ask(&pr, "/api/v1/indexer".into()),
        ask(&pr, "/api/v1/indexerstatus".into()),
        ask(&ba, "/api/badges".into()),
        ask(&se, "/api/v1/request?take=100&skip=0&sort=added".into()),
    );

    let base = |a: &Option<Api>| a.as_ref().map(|a| a.url.clone()).unwrap_or_default();
    let (rb, sb, lb, seb) = (base(&ra), base(&so), base(&li), base(&se));
    let list = |r: &Option<Result<Value, String>>| r.as_ref().and_then(|r| r.as_ref().ok()).map(records).unwrap_or_default();
    let mut errors: HashMap<&'static str, String> = HashMap::new();
    for (a, r) in [("radarr", &rq), ("radarr", &movies), ("sonarr", &sq), ("sonarr", &series), ("lidarr", &lq), ("lidarr", &artists), ("prowlarr", &indexers), ("bazarr", &badges), ("seerr", &reqs)] {
        if let Some(Err(e)) = r {
            errors.entry(a).or_insert_with(|| e.clone());
        }
    }

    let mut items = Vec::new();
    let busy = |q: &[Item]| q.iter().filter_map(|i| i.target).collect::<HashSet<i64>>();
    let (movies, series, artists) = (list(&movies), list(&series), list(&artists));
    let q = queue("radarr", &rb, &list(&rq));
    set(&mut v, "radarr", q.len() as u64, None);
    items.extend(waiting_movies(&rb, &movies, &busy(&q)));
    items.extend(q);
    let q = queue("sonarr", &sb, &list(&sq));
    set(&mut v, "sonarr", q.len() as u64, None);
    items.extend(waiting_series(&sb, &series, &busy(&q)));
    items.extend(q);
    let q = queue("lidarr", &lb, &list(&lq));
    set(&mut v, "lidarr", q.len() as u64, None);
    items.extend(q);
    items.extend(ready("radarr", &rb, &list(&rh), since));
    items.extend(ready("sonarr", &sb, &list(&sh), since));
    items.extend(ready("lidarr", &lb, &list(&lh), since));

    if ra.is_some() {
        v.library.insert("movie", Library { count: movies.iter().filter(|m| m["hasFile"] == true).count() as u64, total: movies.len() as u64, size: movies.iter().map(|m| u(&m["sizeOnDisk"])).sum() });
    }
    let sum = |l: &[Value], k: &str| l.iter().map(|x| u(&x["statistics"][k])).sum::<u64>();
    if so.is_some() {
        v.library.insert("tv", Library { count: sum(&series, "episodeFileCount"), total: series.len() as u64, size: sum(&series, "sizeOnDisk") });
    }
    if li.is_some() {
        v.library.insert("music", Library { count: sum(&artists, "trackFileCount"), total: artists.len() as u64, size: sum(&artists, "sizeOnDisk") });
    }

    // Downloads em curso, sem contar os que já só esperam ser movidos.
    let active = items.iter().filter(|i| i.stage == "download" && i.state == "downloading").count() as u64;
    set(&mut v, "qbittorrent", active, None);

    if let Some(Ok(ix)) = &indexers {
        let on: HashSet<i64> = records(ix).iter().filter(|i| i["enable"] == true).filter_map(|i| i["id"].as_i64()).collect();
        let bad = list(&blocked).iter().filter(|s| ts(&s["disabledTill"]).is_some_and(|t| t > now())).filter(|s| s["indexerId"].as_i64().is_some_and(|i| on.contains(&i))).count();
        set(&mut v, "prowlarr", (on.len() - bad.min(on.len())) as u64, Some(on.len() as u64));
    }
    if let Some(Ok(b)) = &badges {
        set(&mut v, "bazarr", u(&b["episodes"]) + u(&b["movies"]), None);
    }

    if let Some(Ok(r)) = &reqs {
        requests(&mut v, &mut items, &movies, &series, r, se.as_ref().expect("asked"), &seb).await;
    }

    if let Some(k) = &app.cfg.jellyfin_key {
        if let Some(j) = v.apps.get("jellyfin").filter(|j| j.status == "ok" && !j.url.is_empty()) {
            let r = match http.get(format!("{}/Sessions", j.url)).header("X-Emby-Token", k).send().await {
                Ok(r) => body(r).await,
                Err(e) => Err(net(e)),
            };
            match r {
                Ok(s) => set(&mut v, "jellyfin", s.as_array().map_or(0, |l| l.iter().filter(|x| x["NowPlayingItem"].is_object()).count()) as u64, None),
                Err(e) => {
                    errors.insert("jellyfin", e);
                }
            }
        }
    }

    // O disco da biblioteca: o do nó com o mesmo espaço livre que a pasta raiz diz ter.
    let free = list(&rr).iter().chain(list(&sr).iter()).map(|f| u(&f["freeSpace"])).filter(|f| *f > 0).min();
    if let (Some(free), Some(node)) = (free, v.apps.get("sonarr").or(v.apps.get("radarr")).and_then(|a| a.node.clone())) {
        let nodes = app.nodes.read().await;
        let disks = nodes.get(&node).and_then(|n| n.metrics.as_ref()).map(|m| m.disks.clone()).unwrap_or_default();
        let near = disks.iter().min_by_key(|d| d.total.saturating_sub(d.used).abs_diff(free)).filter(|d| d.total.saturating_sub(d.used).abs_diff(free) < d.total / 20);
        v.storage = Some(match near {
            Some(d) => Storage { name: d.path.trim_start_matches('/').to_string(), free, pct: Some(d.used as f64 / d.total.max(1) as f64 * 100.0) },
            None => Storage { name: "The library disk".into(), free, pct: None },
        });
    }

    for a in WITH_KEY {
        let Some(view) = v.apps.get_mut(a).filter(|x| x.status == "ok") else { continue };
        if !m.creds.contains_key(a) {
            view.status = "key";
            view.error = Some("no API key found in its config file".into());
        } else if view.url.is_empty() {
            view.status = "error";
            view.error = Some("its card has no address".into());
        }
    }
    for (a, e) in errors {
        if e.contains("key was refused") && m.creds.remove(a).is_some() {
            m.looked_at = 0; // a chave mudou: volta a lê-la na próxima vez
        }
        if let Some(view) = v.apps.get_mut(a) {
            view.status = "error";
            view.error = Some(e);
        }
    }

    let rank = |s: &str| ["stuck", "downloading", "waiting", "unreleased", "ready"].iter().position(|x| *x == s).unwrap_or(9);
    items.sort_by(|a, b| {
        rank(a.state).cmp(&rank(b.state)).then(match a.state {
            "stuck" => a.since.cmp(&b.since),
            "downloading" => b.pct.cmp(&a.pct),
            _ => b.since.cmp(&a.since),
        })
    });
    v.items = items;
    m.view = v;
}

fn set(v: &mut MediaView, a: &str, n: u64, total: Option<u64>) {
    if let Some(x) = v.apps.get_mut(a) {
        x.n = Some(n);
        x.total = total;
    }
}

/// Quem pediu o quê, e os pedidos à espera de aprovação.
async fn requests(v: &mut MediaView, items: &mut Vec<Item>, movies: &[Value], series: &[Value], r: &Value, api: &Api, base: &str) {
    let list = r["results"].as_array().cloned().unwrap_or_default();
    let open: Vec<&Value> = list.iter().filter(|x| matches!(x["status"].as_i64(), Some(1 | 2)) && !matches!(x["media"]["status"].as_i64(), Some(5 | 6))).collect();
    v.requests = Some(open.len() as u64);
    let who = |x: &Value| x["requestedBy"]["displayName"].as_str().or(x["requestedBy"]["username"].as_str()).map(str::to_string);
    for x in &list {
        let (tmdb, tvdb) = (x["media"]["tmdbId"].as_i64(), x["media"]["tvdbId"].as_i64());
        let (kind, id) = if x["type"] == "movie" {
            ("movie", movies.iter().find(|m| tmdb.is_some() && m["tmdbId"].as_i64() == tmdb).and_then(|m| m["id"].as_i64()))
        } else {
            ("tv", series.iter().find(|s| (tvdb.is_some() && s["tvdbId"].as_i64() == tvdb) || (tmdb.is_some() && s["tmdbId"].as_i64() == tmdb)).and_then(|s| s["id"].as_i64()))
        };
        let Some(id) = id else { continue };
        for i in items.iter_mut().filter(|i| i.kind == kind && i.target == Some(id)) {
            i.by = i.by.take().or_else(|| who(x));
            if matches!(i.state, "waiting" | "unreleased") {
                i.since = ts(&x["createdAt"]).or(i.since);
            }
        }
    }
    for x in open.iter().filter(|x| x["status"].as_i64() == Some(1)).take(10) {
        let Some(tmdb) = x["media"]["tmdbId"].as_i64() else { continue };
        let movie = x["type"] == "movie";
        let d = api.get(&format!("/api/v1/{}/{tmdb}", if movie { "movie" } else { "tv" })).await.unwrap_or(Value::Null);
        items.push(Item {
            id: format!("seerr:p:{}", x["id"]),
            kind: if movie { "movie" } else { "tv" },
            app: "seerr",
            title: d["title"].as_str().or(d["name"].as_str()).unwrap_or("A new request").to_string(),
            year: d["releaseDate"].as_str().or(d["firstAirDate"].as_str()).and_then(|s| s.get(..4)).and_then(|y| y.parse().ok()),
            state: "stuck",
            stage: "request",
            short: Some("approve?".into()),
            reason: Some("Waiting for your approval".into()),
            since: ts(&x["createdAt"]),
            by: who(x),
            url: format!("{base}/requests"),
            ..Default::default()
        });
    }
}

// ---------- rotas ----------

#[derive(Deserialize)]
pub struct Fresh {
    fresh: Option<u8>,
}

pub async fn view(State(app): State<Arc<App>>, headers: HeaderMap, Query(q): Query<Fresh>) -> Response {
    if let Err(c) = require_view(&app, &headers) {
        return c.into_response();
    }
    // O próprio trinco evita dois pedidos ao mesmo tempo às apps.
    let mut m = app.media.lock().await;
    let age = now() - m.view.updated;
    if age >= MAX_AGE || (q.fresh == Some(1) && age >= 2) {
        refresh(&app, &mut m).await;
    }
    Json(m.view.clone()).into_response()
}

/// POST /api/media/{what}/{id}: retry (outra versão), remove (tirar da fila) ou search (procurar já).
/// O id é o de um item que a página mostrou; nada mais é aceite.
pub async fn action(State(app): State<Arc<App>>, headers: HeaderMap, Path((what, id)): Path<(String, String)>) -> Response {
    let user = match require_admin(&app, &headers) {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };
    let bad = |c: StatusCode, t: &str| (c, t.to_string()).into_response();
    let mut m = app.media.lock().await;
    let Some(item) = m.view.items.iter().find(|i| i.id == id).cloned() else { return bad(StatusCode::NOT_FOUND, "that title is no longer in the list") };
    let (Some(view), Some(c)) = (m.view.apps.get(item.app), m.creds.get(item.app)) else { return bad(StatusCode::CONFLICT, "that app is not connected") };
    let v = if item.app == "lidarr" { "v1" } else { "v3" };
    let root = format!("{}{}/api/{v}", view.url, c.base);
    let http = client();
    let req = match (what.as_str(), item.queue_id, item.target) {
        ("retry", Some(q), _) => http.delete(format!("{root}/queue/{q}?removeFromClient=true&blocklist=true&skipRedownload=false")),
        ("remove", Some(q), _) => http.delete(format!("{root}/queue/{q}?removeFromClient=true&blocklist=false&skipRedownload=true")),
        ("search", None, Some(t)) if item.state == "waiting" => http.post(format!("{root}/command")).json(&match item.app {
            "radarr" => json!({ "name": "MoviesSearch", "movieIds": [t] }),
            "sonarr" => json!({ "name": "SeriesSearch", "seriesId": t }),
            _ => return bad(StatusCode::BAD_REQUEST, "nothing to search"),
        }),
        _ => return bad(StatusCode::BAD_REQUEST, "that can't be done with this title"),
    };
    let r = req.header("X-Api-Key", &c.key).send().await;
    let name = format!("{}{}", item.title, item.part.as_deref().filter(|_| item.queue_id.is_some()).map(|p| format!(", {p}")).unwrap_or_default());
    let node = view.node.clone();
    let failed = match r {
        Ok(r) if r.status().is_success() => None,
        Ok(r) => Some(format!("{} answered HTTP {}", view.name, r.status().as_u16())),
        Err(e) => Some(format!("{}: {}", view.name, net(e))),
    };
    if let Some(e) = failed {
        return (StatusCode::BAD_GATEWAY, e).into_response();
    }
    m.view.updated = 0;
    let text = match what.as_str() {
        "retry" => format!("{} asked for another release of {name}", user.username),
        "remove" => format!("{} removed the download of {name}", user.username),
        _ => format!("{} searched for {name}", user.username),
    };
    app.log(node.as_deref(), "action", &text, Some(&user.username));
    Json(json!({ "ok": true })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_spans() {
        assert_eq!(ts(&json!("2026-12-26T11:17:00Z")), Some(1_798_283_820));
        assert_eq!(ts(&json!("1970-01-01T00:00:10.123Z")), Some(10));
        assert_eq!(ts(&json!("0001-01-01T00:00:00Z")), None);
        assert_eq!(span(&json!("00:18:05")), Some(1085));
        assert_eq!(span(&json!("1.02:00:00")), Some(93_600));
        assert_eq!(span(&json!("00:00:07.5")), Some(7));
    }

    #[test]
    fn keys_come_only_from_the_apps_own_files() {
        assert_eq!(owner("/volume1/docker/media/sonarr/config.xml"), Some("sonarr"));
        assert_eq!(owner("/volume1/docker/arr/config/bazarr/config/config.yaml"), Some("bazarr"));
        assert_eq!(owner("/volume1/docker/jellyseerr/settings.json"), Some("seerr"));
        assert_eq!(owner("/volume1/docker/jellyfin/config/config.xml"), None);
        assert_eq!(owner("/volume1/docker/sonarr/.env"), None);
        let c = parse_creds("sonarr", "<Config>\n  <UrlBase>/tv/</UrlBase>\n  <ApiKey>abc</ApiKey></Config>").unwrap();
        assert_eq!((c.key.as_str(), c.base.as_str()), ("abc", "/tv"));
        assert_eq!(parse_creds("bazarr", "auth:\n  apikey: xyz\ngeneral:\n  base_url: ''\n").unwrap().key, "xyz");
        assert_eq!(parse_creds("seerr", r#"{"main":{"apiKey":"k"}}"#).unwrap().key, "k");
        assert!(parse_creds("radarr", "<Config><ApiKey></ApiKey></Config>").is_none());
    }

    #[test]
    fn a_season_pack_is_one_line() {
        let ep = |id: i64, n: i64| json!({"id": id, "downloadId": "X", "seriesId": 4, "series": {"title": "Show", "titleSlug": "show"}, "episode": {"seasonNumber": 2, "episodeNumber": n}, "size": 100, "sizeleft": 25, "status": "downloading", "trackedDownloadStatus": "ok", "trackedDownloadState": "downloading", "timeleft": "00:10:00"});
        let q = queue("sonarr", "http://s", &[ep(1, 1), ep(2, 2)]);
        assert_eq!(q.len(), 1);
        assert_eq!((q[0].part.as_deref(), q[0].pct, q[0].state, q[0].eta), (Some("Season 2, 2 episodes"), Some(75), "downloading", Some(600)));
    }

    #[test]
    fn stuck_downloads_say_why() {
        let r = |st: &str, state: &str, tr: &str, err: Value, msgs: Value| json!({"id": 9, "movieId": 1, "movie": {"title": "Film", "tmdbId": 5, "year": 2022}, "size": 100, "sizeleft": 29, "status": st, "trackedDownloadStatus": tr, "trackedDownloadState": state, "errorMessage": err, "statusMessages": msgs});
        let q = queue("radarr", "", &[r("warning", "downloading", "warning", json!("The download is stalled with no connections"), json!([]))]);
        assert_eq!((q[0].state, q[0].short.as_deref(), q[0].reason.as_deref()), ("stuck", Some("stalled"), Some("Nobody is sharing it")));
        let q = queue("radarr", "", &[r("completed", "importPending", "warning", Value::Null, json!([{"title": "Film.mkv", "messages": ["Movie title mismatch."]}]))]);
        assert_eq!((q[0].state, q[0].stage, q[0].short.as_deref(), q[0].reason.as_deref()), ("stuck", "import", Some("not moved"), Some("Movie title mismatch")));
        let q = queue("radarr", "", &[r("completed", "importPending", "ok", Value::Null, json!([]))]);
        assert_eq!((q[0].state, q[0].short.as_deref()), ("downloading", Some("moving")));
        assert!(queue("radarr", "", &[r("completed", "imported", "ok", Value::Null, json!([]))]).is_empty());
    }

    #[test]
    fn slim_keeps_only_what_is_used() {
        let v = slim(br#"{"records":[{"id":1,"movie":{"title":"A","year":2020,"overview":"long","images":[{"url":"x"}]},"seasons":[{"seasonNumber":1}]}]}"#).unwrap();
        assert_eq!(v, serde_json::json!({"records":[{"id":1,"movie":{"title":"A","year":2020}}]}));
        assert!(slim(b"<html>").is_none());
    }

    #[test]
    fn waiting_and_ready() {
        let m = [json!({"id": 1, "title": "A", "monitored": true, "hasFile": false, "isAvailable": false, "tmdbId": 2}), json!({"id": 2, "title": "B", "monitored": true, "hasFile": true}), json!({"id": 3, "title": "C", "monitored": true, "hasFile": false, "isAvailable": true})];
        let w = waiting_movies("", &m, &HashSet::from([3]));
        assert_eq!((w.len(), w[0].state), (1, "unreleased"));
        let s = [json!({"id": 1, "title": "S", "titleSlug": "s", "monitored": true, "statistics": {"episodeFileCount": 8, "episodeCount": 10}})];
        assert_eq!(waiting_series("", &s, &HashSet::new())[0].part.as_deref(), Some("2 episodes missing"));
        let h = |e: i64| json!({"eventType": "downloadFolderImported", "date": "2026-12-26T10:00:00Z", "seriesId": 1, "series": {"title": "S", "titleSlug": "s"}, "episode": {"seasonNumber": 1, "episodeNumber": e}});
        let r = ready("sonarr", "", &[h(1), h(2), h(2)], 0);
        assert_eq!((r.len(), r[0].part.as_deref()), (1, Some("Season 1, 2 episodes")));
    }
}
