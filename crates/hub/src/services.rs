//! Lista de serviços: vem do services.yaml do Othrys e, enquanto o Glance existir,
//! também do glance.yml (lido de novo a cada ciclo, por isso o que mudares no Glance aparece aqui).

use std::{collections::HashMap, path::Path, sync::Arc, time::{Duration, Instant}};

use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use serde_yaml::Value;
use tracing::warn;

use crate::state::{now, App, Event};

#[derive(Deserialize, Clone, Debug)]
pub struct ServiceDef {
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub node: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    /// URL a usar só para a verificação, se for diferente da que abre.
    #[serde(default, alias = "check-url")]
    pub check_url: Option<String>,
    #[serde(skip)]
    pub source: &'static str,
}

#[derive(Deserialize)]
struct ServicesFile {
    #[serde(default)]
    services: Vec<ServiceDef>,
}

#[derive(Serialize, Clone, Debug)]
pub struct ServiceView {
    pub name: String,
    pub url: String,
    pub node: Option<String>,
    pub group: Option<String>,
    pub icon: Option<String>,
    pub source: &'static str,
    /// up, down, unknown
    pub status: &'static str,
    pub http_status: Option<u16>,
    pub latency_ms: Option<u64>,
    pub checked_at: i64,
}

pub fn load_defs(app: &App) -> Vec<ServiceDef> {
    let mut defs: Vec<ServiceDef> = Vec::new();
    if let Some(path) = &app.cfg.services_file {
        match std::fs::read_to_string(path) {
            Ok(text) => match serde_yaml::from_str::<ServicesFile>(&text) {
                Ok(f) => defs.extend(f.services.into_iter().map(|mut d| {
                    d.source = "othrys";
                    d
                })),
                Err(e) => warn!("{path}: YAML inválido: {e}"),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => warn!("ler {path}: {e}"),
        }
    }
    if let Some(path) = &app.cfg.glance_file {
        let mut found = Vec::new();
        read_glance(Path::new(path), None, &mut found, 0);
        for d in found {
            // O que está no services.yaml do Othrys ganha ao Glance.
            if !defs.iter().any(|x| same_url(&x.url, &d.url)) {
                defs.push(d);
            }
        }
    }
    for d in defs.iter_mut() {
        if d.node.is_none() {
            d.node = url::Url::parse(&d.url).ok().and_then(|u| u.host_str().and_then(|h| app.cfg.node_for_host(h)));
        }
    }
    defs
}

fn same_url(a: &str, b: &str) -> bool {
    a.trim_end_matches('/').eq_ignore_ascii_case(b.trim_end_matches('/'))
}

/// Percorre o glance.yml (e os ficheiros `$include`) à procura de tudo o que tem `title` + `url`:
/// sites dos widgets `monitor`, links dos `bookmarks`, etc.
fn read_glance(path: &Path, group: Option<String>, out: &mut Vec<ServiceDef>, depth: usize) {
    if depth > 8 {
        return;
    }
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        // Sem glance.yml montado não é um erro: o Othrys usa só o services.yaml.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && depth == 0 => return,
        Err(e) => {
            warn!("ler config do Glance {}: {e}", path.display());
            return;
        }
    };
    match serde_yaml::from_str::<Value>(&text) {
        Ok(v) => walk(&v, path.parent().unwrap_or(Path::new(".")), group, out, depth),
        Err(e) => warn!("{}: YAML inválido: {e}", path.display()),
    }
}

fn walk(v: &Value, dir: &Path, group: Option<String>, out: &mut Vec<ServiceDef>, depth: usize) {
    match v {
        Value::Sequence(items) => items.iter().for_each(|i| walk(i, dir, group.clone(), out, depth)),
        Value::Mapping(m) => {
            let s = |k: &str| m.get(Value::from(k)).and_then(Value::as_str).map(str::to_string);
            for key in ["$include", "!include"] {
                if let Some(inc) = s(key) {
                    read_glance(&dir.join(inc), group.clone(), out, depth + 1);
                }
            }
            if let (Some(title), Some(url)) = (s("title"), s("url")) {
                if url.starts_with("http") && !url.contains("${") {
                    out.push(ServiceDef {
                        name: title,
                        url,
                        node: None,
                        group: group.clone(),
                        icon: s("icon"),
                        check_url: s("check-url"),
                        source: "glance",
                    });
                    return;
                }
            }
            // O título de um widget/grupo passa a ser o grupo dos serviços dentro dele.
            let group = s("title").or(group);
            for (_, child) in m {
                walk(child, dir, group.clone(), out, depth);
            }
        }
        _ => {}
    }
}

pub async fn run(app: Arc<App>) {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        // Serviços internos com certificados próprios: só verificamos se respondem.
        .danger_accept_invalid_certs(true)
        .redirect(reqwest::redirect::Policy::limited(3))
        .build()
        .expect("cliente http");
    let mut previous: HashMap<String, &'static str> = HashMap::new();
    let mut tick = tokio::time::interval(Duration::from_secs(30));
    loop {
        tick.tick().await;
        let defs = load_defs(&app);
        let views: Vec<ServiceView> = join_all(defs.into_iter().map(|d| check(&client, d))).await;

        for v in &views {
            let before = previous.insert(v.url.clone(), v.status);
            match (before, v.status) {
                (Some("up"), "down") => app.log(v.node.as_deref(), "error", &format!("{} deixou de responder", v.name), None),
                (Some("down"), "up") => app.log(v.node.as_deref(), "ok", &format!("{} voltou a responder", v.name), None),
                _ => {}
            }
        }
        *app.services.write().await = views.clone();
        app.emit(Event::Services(views));
    }
}

async fn check(client: &reqwest::Client, d: ServiceDef) -> ServiceView {
    let target = d.check_url.clone().unwrap_or_else(|| d.url.clone());
    let start = Instant::now();
    let res = client.get(&target).send().await;
    let latency = start.elapsed().as_millis() as u64;
    let (status, http_status, latency_ms) = match res {
        Ok(r) => {
            let code = r.status().as_u16();
            (if code < 500 { "up" } else { "down" }, Some(code), Some(latency))
        }
        Err(_) => ("down", None, None),
    };
    ServiceView {
        name: d.name,
        url: d.url,
        node: d.node,
        group: d.group,
        icon: d.icon,
        source: d.source,
        status,
        http_status,
        latency_ms,
        checked_at: now(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_glance_monitor_and_bookmarks() {
        let yaml = r#"
pages:
  - name: Home
    columns:
      - size: full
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
                  - title: Portainer
                    url: https://192.168.1.179:9443
"#;
        let v: Value = serde_yaml::from_str(yaml).unwrap();
        let mut out = Vec::new();
        walk(&v, Path::new("."), None, &mut out, 0);
        let names: Vec<_> = out.iter().map(|d| (d.name.as_str(), d.group.as_deref())).collect();
        assert_eq!(names, vec![("Jellyfin", Some("Media")), ("Portainer", Some("Admin"))]);
    }
}
