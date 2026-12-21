//! Problemas a mostrar no topo (e no Activity quando aparecem ou passam): nós offline, discos
//! cheios ou com SMART a piorar, backups atrasados ou falhados, tarefas agendadas falhadas.

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use serde::Serialize;

use crate::state::{now, App, Event};

#[derive(Serialize, Clone, PartialEq)]
pub struct Issue {
    pub key: String,
    /// warn ou error
    pub level: &'static str,
    pub node: Option<String>,
    pub title: String,
    pub href: String,
    pub since: i64,
}

fn hours(secs: i64) -> String {
    let h = secs / 3600;
    if h >= 48 { format!("{} days", h / 24) } else { format!("{h} h") }
}

async fn compute(app: &App) -> Vec<Issue> {
    let mut out: Vec<Issue> = Vec::new();
    let t = now();
    let mut push = |key: String, level: &'static str, node: Option<&str>, title: String, href: &str| {
        out.push(Issue { key, level, node: node.map(str::to_string), title, href: href.to_string(), since: t });
    };
    let max = app.cfg.backup_max_hours * 3600;
    {
        let nodes = app.nodes.read().await;
        for (name, n) in nodes.iter() {
            let page = format!("/nodes/{name}");
            if !n.connected && t - n.last_seen > 120 {
                push(format!("offline:{name}"), "error", Some(name), format!("{name} is offline"), &page);
                continue;
            }
            for d in n.metrics.iter().flat_map(|m| m.disks.iter()) {
                if d.total > 0 && d.used as f64 / d.total as f64 > 0.9 {
                    push(format!("full:{name}:{}", d.path), "warn", Some(name), format!("{} on {name} is {:.0}% full", d.path, d.used as f64 / d.total as f64 * 100.0), &page);
                }
            }
            // Tarefas agendadas que falharam ou não correram.
            for j in n.schedules.iter().flat_map(|s| s.jobs.iter()).filter(|j| j.enabled) {
                let what = match j.status.as_str() {
                    "failed" => format!("Scheduled job \"{}\" on {name} failed{}", j.name, j.detail.as_ref().map(|d| format!(" ({d})")).unwrap_or_default()),
                    "missed" if !j.system => format!("Scheduled job \"{}\" on {name} did not run{}", j.name, j.detail.as_ref().map(|d| format!(" ({d})")).unwrap_or_default()),
                    _ => continue,
                };
                push(format!("sched:{name}:{}", j.id), "warn", Some(name), what, "/schedules");
            }
            let Some(h) = &n.health else { continue };
            for d in &h.disks {
                let k = |what: &str| format!("disk:{name}:{}:{what}", d.device);
                if d.passed == Some(false) {
                    push(k("failed"), "error", Some(name), format!("SMART says {} on {name} is failing", d.device), "/health");
                }
                let bad: u64 = [d.reallocated, d.pending, d.uncorrectable, d.media_errors].iter().flatten().sum();
                if bad > 0 {
                    push(k("sectors"), "warn", Some(name), format!("{} on {name} has {bad} bad or reallocated sectors", d.device), "/health");
                }
                if d.percent_used.is_some_and(|p| p >= 90) {
                    push(k("wear"), "warn", Some(name), format!("{} on {name} is {}% worn", d.device, d.percent_used.unwrap_or(0)), "/health");
                }
                if d.temp_c.is_some_and(|c| c >= 55.0) {
                    push(k("hot"), "warn", Some(name), format!("{} on {name} is at {:.0} °C", d.device, d.temp_c.unwrap_or(0.0)), "/health");
                }
            }
            for b in &h.backups {
                let key = format!("backup:{name}:{}", b.name);
                if let Some(e) = &b.error {
                    push(key, "warn", Some(name), format!("Backup \"{}\" on {name}: {e}", b.name), "/health");
                } else if let Some(newest) = b.newest {
                    let limit = if b.max_hours > 0 { b.max_hours as i64 * 3600 } else { max };
                    if t - newest > limit {
                        push(key, "warn", Some(name), format!("Backup \"{}\" on {name} is {} old", b.name, hours(t - newest)), "/health");
                    }
                }
            }
        }
    }
    let px = app.proxmox.read().await;
    if px.configured && !px.ok {
        push("proxmox:api".into(), "warn", None, format!("Proxmox API: {}", px.error.clone().unwrap_or_default()), "/proxmox");
    }
    for n in &px.nodes {
        if !n.online {
            push(format!("pve:{}:offline", n.name), "error", Some(&n.name), format!("{} is offline", n.name), "/proxmox");
            continue;
        }
        for d in &n.disks {
            let h = d.health.to_uppercase();
            if !matches!(h.as_str(), "PASSED" | "OK" | "UNKNOWN" | "") {
                push(format!("pve:{}:disk:{}", n.name, d.device), "error", Some(&n.name), format!("{} on {} reports {}", d.device, n.name, d.health), "/health");
            }
            if d.wearout.is_some_and(|w| w <= 10) {
                push(format!("pve:{}:wear:{}", n.name, d.device), "warn", Some(&n.name), format!("{} on {} has {}% life left", d.device, n.name, d.wearout.unwrap_or(0)), "/health");
            }
        }
        for g in n.guests.iter().filter(|g| !g.template && g.backups > 0) {
            if let Some(b) = &g.last_backup {
                if t - b.ts > max {
                    let label = if g.name.is_empty() { g.vmid.to_string() } else { g.name.clone() };
                    push(format!("pve:{}:backup:{}", n.name, g.vmid), "warn", Some(&n.name), format!("Last backup of {label} is {} old", hours(t - b.ts)), "/proxmox");
                }
            }
        }
        // A tarefa de backup mais recente de cada guest falhou?
        let mut latest: BTreeMap<String, &crate::proxmox::PxTask> = BTreeMap::new();
        for task in &n.backup_tasks {
            let k = task.vmid.clone().unwrap_or_else(|| "job".into());
            if latest.get(&k).is_none_or(|l| task.start > l.start) {
                latest.insert(k, task);
            }
        }
        for (k, task) in latest {
            if task.end.is_some() && task.status != "OK" && !task.status.is_empty() {
                push(format!("pve:{}:task:{k}", n.name), "warn", Some(&n.name), format!("Backup task on {} ended with: {}", n.name, task.status), "/proxmox");
            }
        }
    }
    out
}

pub async fn run(app: Arc<App>) {
    // Deixa os agentes ligarem primeiro, para não dar "offline" no arranque.
    tokio::time::sleep(Duration::from_secs(45)).await;
    loop {
        let fresh = compute(&app).await;
        let mut cur = app.issues.write().await;
        let mut next = Vec::new();
        for mut i in fresh {
            match cur.iter().find(|o| o.key == i.key) {
                Some(old) => i.since = old.since,
                None => app.log(i.node.as_deref(), if i.level == "error" { "error" } else { "warn" }, &i.title, None),
            }
            next.push(i);
        }
        for old in cur.iter().filter(|o| !next.iter().any(|n| n.key == o.key)) {
            app.log(old.node.as_deref(), "ok", &format!("Resolved: {}", old.title), None);
        }
        let changed = *cur != next;
        *cur = next.clone();
        drop(cur);
        if changed {
            app.emit(Event::Issues(next));
        }
        tokio::time::sleep(Duration::from_secs(30)).await;
    }
}
