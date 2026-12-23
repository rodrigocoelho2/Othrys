//! Proxmox VE pela API, com um token só de leitura + ligar/desligar guests:
//! estado do host, VMs e LXC, discos (SMART que o Proxmox já lê) e o último backup de cada guest.

use std::{sync::Arc, time::Duration};

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Serialize;
use serde_json::Value;
use tracing::warn;

use crate::{
    auth::{require_admin, require_view},
    state::{now, App, Event},
};

#[derive(Serialize, Clone, Default)]
pub struct ProxmoxView {
    pub configured: bool,
    pub url: String,
    pub ok: bool,
    pub error: Option<String>,
    pub updated: i64,
    pub version: Option<String>,
    pub nodes: Vec<PxNode>,
    /// Jobs de backup agendados (Datacenter → Backup), com a última execução.
    pub backup_jobs: Vec<PxBackupJob>,
    /// Porque não há jobs (ex.: o token não tem Sys.Audit em /).
    pub backup_jobs_error: Option<String>,
}

#[derive(Serialize, Clone, Default)]
pub struct PxBackupJob {
    pub id: String,
    pub schedule: String,
    pub enabled: bool,
    pub storage: String,
    /// "all" ou a lista de VMIDs
    pub guests: String,
    pub node: Option<String>,
    pub mode: Option<String>,
    pub comment: Option<String>,
    pub next_run: Option<i64>,
    pub last_run: Option<i64>,
    pub last_end: Option<i64>,
    /// ok, failed, running, never
    pub status: String,
    pub detail: Option<String>,
}

#[derive(Serialize, Clone, Default)]
pub struct PxNode {
    pub name: String,
    pub online: bool,
    pub cpu: f64,
    pub maxcpu: u64,
    pub mem: u64,
    pub maxmem: u64,
    pub uptime: u64,
    /// Temperatura do CPU, lida do node-exporter do anfitrião (a API do Proxmox não a dá).
    pub temp_c: Option<f32>,
    pub storages: Vec<PxStorage>,
    pub guests: Vec<PxGuest>,
    pub disks: Vec<PxDisk>,
    /// Últimas tarefas de backup (vzdump): ok ou o erro.
    pub backup_tasks: Vec<PxTask>,
}

#[derive(Serialize, Clone, Default)]
pub struct PxStorage {
    pub name: String,
    pub kind: String,
    pub used: u64,
    pub total: u64,
    pub active: bool,
    pub backups: bool,
}

#[derive(Serialize, Clone, Default)]
pub struct PxGuest {
    pub vmid: u64,
    pub name: String,
    /// qemu ou lxc
    pub kind: String,
    pub status: String,
    pub cpus: f64,
    pub cpu: f64,
    pub mem: u64,
    pub maxmem: u64,
    pub uptime: u64,
    pub template: bool,
    pub last_backup: Option<PxBackup>,
    pub backups: usize,
    /// Os backups correm mas os ficheiros não aparecem (falta uma permissão ao token).
    pub backup_hint: Option<String>,
}

#[derive(Serialize, Clone, Default)]
pub struct PxBackup {
    pub ts: i64,
    pub size: u64,
    pub storage: String,
}

#[derive(Serialize, Clone, Default)]
pub struct PxDisk {
    pub device: String,
    pub model: String,
    pub kind: String,
    pub size: u64,
    pub health: String,
    /// % de vida que resta (SSD), como o Proxmox o dá.
    pub wearout: Option<u64>,
}

#[derive(Serialize, Clone, Default)]
pub struct PxTask {
    pub vmid: Option<String>,
    pub start: i64,
    pub end: Option<i64>,
    pub status: String,
}

fn client(insecure: bool) -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .danger_accept_invalid_certs(insecure)
        .build()
        .expect("http client")
}

async fn get(app: &App, http: &reqwest::Client, path: &str) -> Result<Value, String> {
    let px = app.cfg.proxmox.as_ref().ok_or("Proxmox is not configured")?;
    let r = http
        .get(format!("{}/api2/json{path}", px.url))
        .header("Authorization", format!("PVEAPIToken={}", px.token))
        .send()
        .await
        .map_err(|e| format!("{e}"))?;
    let status = r.status();
    if status == StatusCode::UNAUTHORIZED {
        return Err("the API token was refused (401): check OTHRYS_PROXMOX_TOKEN".into());
    }
    if !status.is_success() {
        return Err(format!("HTTP {status} for {path}"));
    }
    let v: Value = r.json().await.map_err(|e| e.to_string())?;
    Ok(v["data"].clone())
}

/// CPU do anfitrião pelo node-exporter, se lá estiver. Sem ele não há temperatura, e não é um erro.
async fn host_temp(http: &reqwest::Client, url: &str) -> Option<f32> {
    let r = http.get(url).timeout(Duration::from_secs(3)).send().await.ok()?.error_for_status().ok()?;
    cpu_temp(&r.text().await.ok()?)
}

/// O máximo dos sensores do CPU no texto do node-exporter. O nome do sensor (coretemp, k10temp)
/// vem à parte, em node_hwmon_chip_names; nos AMD o chip só tem o endereço PCI.
fn cpu_temp(metrics: &str) -> Option<f32> {
    let label = |l: &str, k: &str| l.split_once(&format!("{k}=\""))?.1.split('"').next().map(str::to_string);
    let cpu: Vec<String> = metrics
        .lines()
        .filter(|l| l.starts_with("node_hwmon_chip_names{"))
        .filter(|l| label(l, "chip_name").is_some_and(|n| ["coretemp", "k10temp", "zenpower"].contains(&n.as_str())))
        .filter_map(|l| label(l, "chip"))
        .collect();
    metrics
        .lines()
        .filter(|l| l.starts_with("node_hwmon_temp_celsius{") && label(l, "chip").is_some_and(|c| cpu.contains(&c)))
        .filter_map(|l| l.rsplit(' ').next()?.parse::<f32>().ok())
        .filter(|t| t.is_finite() && *t > 0.0 && *t < 150.0)
        .fold(None, |a: Option<f32>, t| Some(a.map_or(t, |a| a.max(t))))
}

fn u(v: &Value) -> u64 {
    v.as_u64().or_else(|| v.as_f64().map(|f| f as u64)).or_else(|| v.as_str().and_then(|s| s.parse().ok())).unwrap_or(0)
}

async fn node(app: &App, http: &reqwest::Client, n: &Value) -> PxNode {
    let name = n["node"].as_str().unwrap_or("").to_string();
    let mut node = PxNode {
        online: n["status"] == "online",
        cpu: n["cpu"].as_f64().unwrap_or(0.0),
        maxcpu: u(&n["maxcpu"]),
        mem: u(&n["mem"]),
        maxmem: u(&n["maxmem"]),
        uptime: u(&n["uptime"]),
        name: name.clone(),
        ..Default::default()
    };
    if !node.online {
        return node;
    }
    let paths = ["qemu", "lxc", "storage", "disks/list", "tasks?typefilter=vzdump&limit=20"].map(|p| format!("/nodes/{name}/{p}"));
    let (qemu, lxc, storage, disks, tasks) = tokio::join!(
        get(app, http, &paths[0]),
        get(app, http, &paths[1]),
        get(app, http, &paths[2]),
        get(app, http, &paths[3]),
        get(app, http, &paths[4]),
    );
    for (kind, list) in [("qemu", qemu), ("lxc", lxc)] {
        for g in list.ok().and_then(|v| v.as_array().cloned()).unwrap_or_default() {
            node.guests.push(PxGuest {
                vmid: u(&g["vmid"]),
                name: g["name"].as_str().unwrap_or("").to_string(),
                kind: kind.into(),
                status: g["status"].as_str().unwrap_or("").to_string(),
                cpus: g["cpus"].as_f64().unwrap_or(0.0),
                cpu: g["cpu"].as_f64().unwrap_or(0.0),
                mem: u(&g["mem"]),
                maxmem: u(&g["maxmem"]),
                uptime: u(&g["uptime"]),
                template: u(&g["template"]) == 1,
                ..Default::default()
            });
        }
    }
    node.guests.sort_by_key(|g| g.vmid);
    for s in storage.ok().and_then(|v| v.as_array().cloned()).unwrap_or_default() {
        node.storages.push(PxStorage {
            name: s["storage"].as_str().unwrap_or("").to_string(),
            kind: s["type"].as_str().unwrap_or("").to_string(),
            used: u(&s["used"]),
            total: u(&s["total"]),
            active: u(&s["active"]) == 1,
            backups: s["content"].as_str().is_some_and(|c| c.split(',').any(|x| x == "backup")),
        });
    }
    // O backup mais recente de cada guest, em todos os storages com backups. Ler um storage de
    // rede (CIFS/NFS no NAS) é lento e pesa ao NAS: guarda-se a lista 10 minutos.
    for s in node.storages.clone().iter().filter(|s| s.backups && s.active) {
        let Some(list) = backup_content(app, &name, &s.name) else { continue };
        for b in list.as_array().cloned().unwrap_or_default() {
            let vmid = u(&b["vmid"]);
            let ts = u(&b["ctime"]) as i64;
            if let Some(g) = node.guests.iter_mut().find(|g| g.vmid == vmid) {
                g.backups += 1;
                if g.last_backup.as_ref().is_none_or(|l| ts > l.ts) {
                    g.last_backup = Some(PxBackup { ts, size: u(&b["size"]), storage: s.name.clone() });
                }
            }
        }
    }
    let tasks: Vec<Value> = tasks.ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
    // Sem ficheiros listados mas com tarefas vzdump OK: o Proxmox esconde os ficheiros de backup a
    // quem não tem Datastore.AllocateSpace no storage e VM.Backup no guest. Usa-se a última tarefa e explica-se o que falta.
    let any_listed = node.guests.iter().any(|g| g.backups > 0);
    for g in node.guests.iter_mut().filter(|g| g.backups == 0) {
        let ok = tasks
            .iter()
            .filter(|t| t["status"] == "OK")
            .filter(|t| t["id"].as_str().is_none_or(|id| id.is_empty() || u(&Value::String(id.to_string())) == g.vmid))
            .max_by_key(|t| u(&t["starttime"]));
        if let Some(t) = ok {
            let ts = t["endtime"].as_i64().unwrap_or(u(&t["starttime"]) as i64);
            g.last_backup = Some(PxBackup { ts, size: 0, storage: String::new() });
            if !any_listed {
                g.backup_hint = Some("backups run, but the API token can't list the files: it needs Datastore.AllocateSpace on the backup storage (role PVEDatastoreUser on /storage/<name>) and VM.Backup on /vms (role PVEVMUser)".into());
            }
        }
    }
    for d in disks.ok().and_then(|v| v.as_array().cloned()).unwrap_or_default() {
        node.disks.push(PxDisk {
            device: d["devpath"].as_str().unwrap_or("").trim_start_matches("/dev/").to_string(),
            model: d["model"].as_str().unwrap_or("").to_string(),
            kind: d["type"].as_str().unwrap_or("").to_string(),
            size: u(&d["size"]),
            health: d["health"].as_str().unwrap_or("UNKNOWN").to_string(),
            wearout: d["wearout"].as_u64().or_else(|| d["wearout"].as_str().and_then(|s| s.parse().ok())),
        });
    }
    for t in tasks {
        node.backup_tasks.push(PxTask {
            vmid: t["id"].as_str().filter(|s| !s.is_empty()).map(str::to_string),
            start: u(&t["starttime"]) as i64,
            end: t["endtime"].as_i64(),
            status: t["status"].as_str().unwrap_or("running").to_string(),
        });
    }
    node
}

/// Por storage: (quando se leu, a lista) e se há uma leitura a decorrer.
#[derive(Default)]
struct ContentCache {
    lists: std::collections::HashMap<String, (std::time::Instant, Value)>,
    busy: std::collections::HashSet<String>,
}

fn content_cache() -> &'static std::sync::Mutex<ContentCache> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<ContentCache>> = std::sync::OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// Backups de um storage. Listar um CIFS/NFS pode levar dezenas de segundos e pesa ao NAS, por
/// isso lê-se em segundo plano de 10 em 10 minutos e o painel usa a última lista boa.
fn backup_content(app: &App, node: &str, storage: &str) -> Option<Value> {
    let key = format!("{node}/{storage}");
    let mut c = content_cache().lock().unwrap_or_else(|e| e.into_inner());
    let cached = c.lists.get(&key).cloned();
    let stale = cached.as_ref().is_none_or(|(at, _)| at.elapsed() > Duration::from_secs(600));
    if stale && !c.busy.contains(&key) {
        if let Some(px) = app.cfg.proxmox.as_ref() {
            c.busy.insert(key.clone());
            let url = format!("{}/api2/json/nodes/{node}/storage/{storage}/content?content=backup", px.url);
            let token = px.token.clone();
            let insecure = px.insecure;
            let (node, storage) = (node.to_string(), storage.to_string());
            tokio::spawn(async move {
                let http = reqwest::Client::builder().timeout(Duration::from_secs(90)).danger_accept_invalid_certs(insecure).build();
                let result: Result<Value, String> = async {
                    let r = http.map_err(|e| e.to_string())?.get(&url).header("Authorization", format!("PVEAPIToken={token}")).send().await.map_err(|e| e.to_string())?;
                    if !r.status().is_success() {
                        return Err(format!("HTTP {}", r.status()));
                    }
                    let v: Value = r.json().await.map_err(|e| e.to_string())?;
                    Ok(v["data"].clone())
                }
                .await;
                let mut c = content_cache().lock().unwrap_or_else(|e| e.into_inner());
                c.busy.remove(&key);
                match result {
                    Ok(v) => {
                        c.lists.insert(key, (std::time::Instant::now(), v));
                    }
                    Err(e) => warn!(%node, %storage, "could not list the backups: {e}"),
                }
            });
        }
    }
    cached.map(|(_, v)| v)
}

async fn poll(app: &App, http: &reqwest::Client) -> ProxmoxView {
    let px = app.cfg.proxmox.as_ref().expect("configured");
    let mut v = ProxmoxView { configured: true, url: px.url.clone(), updated: now(), ..Default::default() };
    match get(app, http, "/nodes").await {
        Ok(list) => {
            v.version = get(app, http, "/version").await.ok().and_then(|x| x["version"].as_str().map(str::to_string));
            for n in list.as_array().cloned().unwrap_or_default() {
                v.nodes.push(node(app, http, &n).await);
            }
            // Só há um endereço configurado, por isso só se sabe de quem é o sensor com um nó.
            if let ([only], Some(url)) = (v.nodes.as_mut_slice(), px.exporter.as_deref()) {
                only.temp_c = host_temp(http, url).await;
            }
            v.nodes.sort_by(|a, b| a.name.cmp(&b.name));
            v.ok = true;
            match get(app, http, "/cluster/backup").await {
                Ok(jobs) => v.backup_jobs = backup_jobs(&jobs, &v.nodes),
                Err(e) => v.backup_jobs_error = Some(if e.contains("403") { "the API token may not read backup jobs (it needs Sys.Audit on /)".into() } else { e }),
            }
        }
        Err(e) => v.error = Some(e),
    }
    v
}

/// Jobs de /cluster/backup; a última execução é a tarefa vzdump mais recente dos nós que o job cobre.
fn backup_jobs(list: &Value, nodes: &[PxNode]) -> Vec<PxBackupJob> {
    let mut out = Vec::new();
    for j in list.as_array().cloned().unwrap_or_default() {
        let node = j["node"].as_str().map(str::to_string);
        let guests = if u(&j["all"]) == 1 { "all".to_string() } else { j["vmid"].as_str().unwrap_or("").to_string() };
        let ids: Vec<&str> = guests.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
        let last = nodes
            .iter()
            .filter(|n| node.as_ref().is_none_or(|x| x == &n.name))
            .flat_map(|n| n.backup_tasks.iter())
            // Uma tarefa "de todos" não tem VMID; uma de um guest só conta se o job o incluir.
            .filter(|t| guests == "all" || t.vmid.as_deref().is_none_or(|v| ids.contains(&v)))
            .max_by_key(|t| t.start);
        let (status, detail) = match last {
            None => ("never", None),
            Some(t) if t.end.is_none() || t.status == "running" => ("running", None),
            Some(t) if t.status == "OK" => ("ok", None),
            Some(t) if t.status.starts_with("WARNINGS") => ("warning", Some(t.status.clone())),
            Some(t) => ("failed", Some(t.status.clone())),
        };
        out.push(PxBackupJob {
            id: j["id"].as_str().unwrap_or("").to_string(),
            schedule: j["schedule"].as_str().or(j["starttime"].as_str()).unwrap_or("").to_string(),
            enabled: j["enabled"].as_u64().or_else(|| j["enabled"].as_str().and_then(|s| s.parse().ok())).unwrap_or(1) == 1,
            storage: j["storage"].as_str().unwrap_or("").to_string(),
            guests,
            node,
            mode: j["mode"].as_str().map(str::to_string),
            comment: j["comment"].as_str().map(str::to_string).filter(|c| !c.is_empty()),
            next_run: j["next-run"].as_i64(),
            last_run: last.map(|t| t.start),
            last_end: last.and_then(|t| t.end),
            status: status.into(),
            detail,
        });
    }
    out
}

pub async fn run(app: Arc<App>) {
    let Some(px) = app.cfg.proxmox.as_ref() else { return };
    let http = client(px.insecure);
    let mut was_ok = true;
    loop {
        let v = poll(&app, &http).await;
        if v.ok != was_ok {
            if v.ok {
                app.log(None, "info", "Proxmox API is reachable again", None);
            } else {
                warn!(error = ?v.error, "Proxmox API not reachable");
                app.log(None, "error", &format!("Proxmox API not reachable: {}", v.error.clone().unwrap_or_default()), None);
            }
            was_ok = v.ok;
        }
        *app.proxmox.write().await = v.clone();
        app.emit(Event::Proxmox(v));
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(15)) => {}
            _ = app.proxmox_changed.notified() => {}
        }
    }
}

pub async fn view(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    if let Err(c) = require_view(&app, &headers) {
        return c.into_response();
    }
    Json(app.proxmox.read().await.clone()).into_response()
}

/// POST /api/proxmox/{node}/{kind}/{vmid}/{action}: start, shutdown, reboot ou stop.
pub async fn action(State(app): State<Arc<App>>, headers: HeaderMap, Path((node, kind, vmid, action)): Path<(String, String, u64, String)>) -> Response {
    let user = match require_admin(&app, &headers) {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };
    let Some(px) = app.cfg.proxmox.as_ref() else { return (StatusCode::NOT_FOUND, "Proxmox is not configured").into_response() };
    if !matches!(kind.as_str(), "qemu" | "lxc") || !matches!(action.as_str(), "start" | "shutdown" | "reboot" | "stop") {
        return (StatusCode::BAD_REQUEST, "unknown kind or action").into_response();
    }
    let name = {
        let v = app.proxmox.read().await;
        let Some(g) = v.nodes.iter().find(|n| n.name == node).and_then(|n| n.guests.iter().find(|g| g.vmid == vmid && g.kind == kind)) else {
            return (StatusCode::NOT_FOUND, "unknown guest").into_response();
        };
        if g.name.is_empty() { format!("{vmid}") } else { g.name.clone() }
    };
    let r = client(px.insecure)
        .post(format!("{}/api2/json/nodes/{node}/{kind}/{vmid}/status/{action}", px.url))
        .header("Authorization", format!("PVEAPIToken={}", px.token))
        .send()
        .await;
    match r {
        Ok(r) if r.status().is_success() => {
            app.log(Some(&node), "action", &format!("{} ran {action} on {name}", user.username), Some(&user.username));
            app.proxmox_changed.notify_one();
            Json(serde_json::json!({ "ok": true })).into_response()
        }
        Ok(r) => {
            let code = r.status();
            let body = r.text().await.unwrap_or_default();
            let msg = if code == StatusCode::FORBIDDEN { "the API token may not do this (it needs VM.PowerMgmt on /vms)".to_string() } else { format!("Proxmox answered {code}: {body}") };
            (StatusCode::BAD_GATEWAY, msg).into_response()
        }
        Err(e) => (StatusCode::BAD_GATEWAY, e.to_string()).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_cpu_sensor_only() {
        let m = "node_hwmon_chip_names{chip=\"nvme_nvme0\",chip_name=\"nvme\"} 1\nnode_hwmon_chip_names{chip=\"platform_coretemp_0\",chip_name=\"coretemp\"} 1\nnode_hwmon_temp_celsius{chip=\"nvme_nvme0\",sensor=\"temp1\"} 70.85\nnode_hwmon_temp_celsius{chip=\"platform_coretemp_0\",sensor=\"temp1\"} 41\nnode_hwmon_temp_celsius{chip=\"platform_coretemp_0\",sensor=\"temp2\"} 38\n";
        assert_eq!(cpu_temp(m), Some(41.0));
        assert_eq!(cpu_temp("up 1\n"), None);
    }
}
