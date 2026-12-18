//! Página Feed: mercados (Yahoo Finance), RSS (ex.: selfh.st), Reddit e Hacker News.
//! O hub vai buscar tudo e guarda em cache 10 min, por isso o browser não fala com esses sites.

use std::{sync::Arc, time::{Duration, Instant}};

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{auth::{require_admin, require_view}, state::App};

const TTL: Duration = Duration::from_secs(600);
const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) othrys-homelab/0.5";

#[derive(Serialize, Deserialize, Clone)]
pub struct Market {
    pub symbol: String,
    pub name: String,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Rss {
    pub title: String,
    pub url: String,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct FeedConfig {
    #[serde(default)]
    pub markets: Vec<Market>,
    #[serde(default)]
    pub rss: Vec<Rss>,
    #[serde(default)]
    pub reddit: Vec<String>,
    #[serde(default = "yes")]
    pub hackernews: bool,
}

fn yes() -> bool {
    true
}

impl Default for FeedConfig {
    fn default() -> Self {
        let m = |s: &str, n: &str| Market { symbol: s.into(), name: n.into() };
        Self {
            markets: vec![m("^GSPC", "S&P 500"), m("IWDA.AS", "MSCI World"), m("^NDX", "Nasdaq 100"), m("BTC-EUR", "Bitcoin"), m("EURUSD=X", "EUR / USD")],
            rss: vec![Rss { title: "selfh.st".into(), url: "https://selfh.st/rss/".into() }],
            reddit: vec!["selfhosted".into(), "homelab".into()],
            hackernews: true,
        }
    }
}

#[derive(Serialize, Clone)]
struct Quote {
    symbol: String,
    name: String,
    price: Option<f64>,
    change_pct: Option<f64>,
    currency: Option<String>,
    spark: Vec<f64>,
    error: Option<String>,
}

#[derive(Serialize, Clone, Default)]
struct Item {
    title: String,
    url: String,
    ts: Option<i64>,
    /// "230 points", "45 comments"…
    meta: Option<String>,
    domain: Option<String>,
    comments_url: Option<String>,
}

#[derive(Serialize, Clone)]
struct Source {
    id: String,
    kind: &'static str,
    title: String,
    url: String,
    items: Vec<Item>,
    error: Option<String>,
}

fn config(app: &App) -> FeedConfig {
    app.db.setting("feed_config").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn domain(url: &str) -> Option<String> {
    url::Url::parse(url).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string()))
}

async fn quote(http: &reqwest::Client, m: Market) -> Quote {
    let url = format!("https://query1.finance.yahoo.com/v8/finance/chart/{}?range=1d&interval=15m", urlencode(&m.symbol));
    let res: Result<Value, String> = async {
        let r = http.get(&url).send().await.map_err(|e| e.to_string())?;
        if !r.status().is_success() {
            return Err(format!("HTTP {}", r.status()));
        }
        r.json::<Value>().await.map_err(|e| e.to_string())
    }
    .await;
    let mut q = Quote { symbol: m.symbol, name: m.name, price: None, change_pct: None, currency: None, spark: vec![], error: None };
    match res {
        Ok(v) => {
            let r = &v["chart"]["result"][0];
            let meta = &r["meta"];
            let price = meta["regularMarketPrice"].as_f64();
            let prev = meta["chartPreviousClose"].as_f64().or(meta["previousClose"].as_f64());
            q.price = price;
            q.currency = meta["currency"].as_str().map(str::to_string);
            q.change_pct = match (price, prev) {
                (Some(p), Some(b)) if b != 0.0 => Some((p - b) / b * 100.0),
                _ => None,
            };
            q.spark = r["indicators"]["quote"][0]["close"].as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
            if price.is_none() {
                q.error = Some("no price".into());
            }
        }
        Err(e) => q.error = Some(e),
    }
    q
}

fn urlencode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

async fn rss(http: &reqwest::Client, id: String, title: String, url: String) -> Source {
    let mut src = Source { id, kind: "rss", title, url: url.clone(), items: vec![], error: None };
    match async {
        let bytes = http.get(&url).send().await.map_err(|e| e.to_string())?.error_for_status().map_err(|e| e.to_string())?.bytes().await.map_err(|e| e.to_string())?;
        feed_rs::parser::parse(&bytes[..]).map_err(|e| e.to_string())
    }
    .await
    {
        Ok(feed) => {
            src.items = feed
                .entries
                .into_iter()
                .take(20)
                .map(|e| {
                    let link = e.links.first().map(|l| l.href.clone()).unwrap_or_default();
                    Item {
                        title: e.title.map(|t| t.content).unwrap_or_default(),
                        domain: domain(&link),
                        url: link,
                        ts: e.published.or(e.updated).map(|d| d.timestamp()),
                        meta: None,
                        comments_url: None,
                    }
                })
                .collect();
        }
        Err(e) => src.error = Some(e),
    }
    src
}

async fn reddit(http: &reqwest::Client, sub: String) -> Source {
    let url = format!("https://www.reddit.com/r/{sub}/");
    let mut src = Source { id: format!("reddit-{sub}"), kind: "reddit", title: format!("r/{sub}"), url: url.clone(), items: vec![], error: None };
    let json = async {
        let r = http.get(format!("https://www.reddit.com/r/{sub}/hot.json?limit=20&raw_json=1")).send().await.map_err(|e| e.to_string())?;
        if !r.status().is_success() {
            return Err(format!("HTTP {}", r.status()));
        }
        r.json::<Value>().await.map_err(|e| e.to_string())
    }
    .await;
    match json {
        Ok(v) => {
            src.items = v["data"]["children"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|c| &c["data"])
                        .filter(|d| !d["stickied"].as_bool().unwrap_or(false))
                        .map(|d| {
                            let permalink = format!("https://www.reddit.com{}", d["permalink"].as_str().unwrap_or(""));
                            let external = d["url"].as_str().filter(|u| !u.contains("reddit.com")).map(str::to_string);
                            Item {
                                title: d["title"].as_str().unwrap_or("").to_string(),
                                domain: external.as_deref().and_then(domain),
                                url: external.unwrap_or_else(|| permalink.clone()),
                                ts: d["created_utc"].as_f64().map(|t| t as i64),
                                meta: Some(format!("{} points · {} comments", d["score"].as_i64().unwrap_or(0), d["num_comments"].as_i64().unwrap_or(0))),
                                comments_url: Some(permalink),
                            }
                        })
                        .take(15)
                        .collect()
                })
                .unwrap_or_default();
        }
        // O Reddit às vezes recusa o JSON (403); o RSS costuma passar.
        Err(e) => {
            let fallback = rss(http, src.id.clone(), src.title.clone(), format!("https://www.reddit.com/r/{sub}/.rss")).await;
            if fallback.error.is_none() && !fallback.items.is_empty() {
                src.items = fallback.items;
            } else {
                src.error = Some(e);
            }
        }
    }
    src
}

async fn hackernews(http: &reqwest::Client) -> Source {
    let mut src = Source { id: "hackernews".into(), kind: "hackernews", title: "Hacker News".into(), url: "https://news.ycombinator.com/".into(), items: vec![], error: None };
    match async {
        http.get("https://hn.algolia.com/api/v1/search?tags=front_page&hitsPerPage=20").send().await.map_err(|e| e.to_string())?.error_for_status().map_err(|e| e.to_string())?.json::<Value>().await.map_err(|e| e.to_string())
    }
    .await
    {
        Ok(v) => {
            let mut items: Vec<(i64, Item)> = v["hits"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|h| {
                            let id = h["objectID"].as_str().unwrap_or("");
                            let comments = format!("https://news.ycombinator.com/item?id={id}");
                            let url = h["url"].as_str().filter(|u| !u.is_empty()).map(str::to_string);
                            let points = h["points"].as_i64().unwrap_or(0);
                            (
                                points,
                                Item {
                                    title: h["title"].as_str().unwrap_or("").to_string(),
                                    domain: url.as_deref().and_then(domain),
                                    url: url.unwrap_or_else(|| comments.clone()),
                                    ts: h["created_at_i"].as_i64(),
                                    meta: Some(format!("{points} points · {} comments", h["num_comments"].as_i64().unwrap_or(0))),
                                    comments_url: Some(comments),
                                },
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            items.sort_by_key(|i| std::cmp::Reverse(i.0));
            src.items = items.into_iter().map(|(_, i)| i).collect();
        }
        Err(e) => src.error = Some(e),
    }
    src
}

async fn build(cfg: FeedConfig) -> Value {
    let http = reqwest::Client::builder().timeout(Duration::from_secs(8)).user_agent(UA).build().expect("http client");
    let quotes = join_all(cfg.markets.into_iter().map(|m| quote(&http, m)));
    let mut source_futs: Vec<std::pin::Pin<Box<dyn std::future::Future<Output = Source> + Send + '_>>> = Vec::new();
    for (i, r) in cfg.rss.into_iter().enumerate() {
        source_futs.push(Box::pin(rss(&http, format!("rss-{i}"), r.title, r.url)));
    }
    for sub in cfg.reddit {
        source_futs.push(Box::pin(reddit(&http, sub)));
    }
    if cfg.hackernews {
        source_futs.push(Box::pin(hackernews(&http)));
    }
    let (quotes, sources) = tokio::join!(quotes, join_all(source_futs));
    serde_json::json!({ "markets": quotes, "sources": sources, "updated": crate::state::now() })
}

pub async fn get_feed(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    if let Err(code) = require_view(&app, &headers) {
        return code.into_response();
    }
    let mut cache = app.feed_cache.lock().await;
    if let Some((at, v)) = cache.as_ref() {
        if at.elapsed() < TTL {
            return Json(v.clone()).into_response();
        }
    }
    let v = build(config(&app)).await;
    *cache = Some((Instant::now(), v.clone()));
    Json(v).into_response()
}

pub async fn get_config(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    if let Err(code) = require_view(&app, &headers) {
        return code.into_response();
    }
    Json(config(&app)).into_response()
}

pub async fn put_config(State(app): State<Arc<App>>, headers: HeaderMap, Json(cfg): Json<FeedConfig>) -> Response {
    let user = match require_admin(&app, &headers) {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };
    if cfg.markets.len() > 20 || cfg.rss.len() > 20 || cfg.reddit.len() > 10 || cfg.rss.iter().any(|r| !r.url.starts_with("http")) {
        return (StatusCode::BAD_REQUEST, "too many entries, or an RSS url that is not http(s)").into_response();
    }
    let _ = app.db.set_setting("feed_config", &serde_json::to_string(&cfg).unwrap_or_default());
    *app.feed_cache.lock().await = None;
    app.log(None, "action", &format!("{} changed the feed", user.username), Some(&user.username));
    Json(serde_json::json!({ "ok": true })).into_response()
}
