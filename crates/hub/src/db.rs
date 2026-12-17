use std::sync::Mutex;

use anyhow::{Context, Result};
use rusqlite::{params, Connection};
use serde::Serialize;

pub struct Db(Mutex<Connection>);

#[derive(Serialize, Clone)]
pub struct Point {
    pub ts: i64,
    pub cpu: f64,
    pub mem_used: f64,
    pub mem_total: f64,
    pub rx: f64,
    pub tx: f64,
    pub temp: Option<f64>,
}

#[derive(Serialize, Clone)]
pub struct Activity {
    pub id: i64,
    pub ts: i64,
    pub node: Option<String>,
    /// info, ok, warn, error, action
    pub kind: String,
    pub text: String,
    pub actor: Option<String>,
}

impl Db {
    pub fn open(dir: &str) -> Result<Self> {
        std::fs::create_dir_all(dir).with_context(|| format!("criar {dir}"))?;
        let conn = Connection::open(format!("{dir}/othrys.db"))?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA temp_store=MEMORY;
             CREATE TABLE IF NOT EXISTS metrics (
               node TEXT NOT NULL, ts INTEGER NOT NULL, cpu REAL NOT NULL,
               mem_used INTEGER NOT NULL, mem_total INTEGER NOT NULL,
               rx INTEGER NOT NULL, tx INTEGER NOT NULL, temp REAL
             );
             CREATE INDEX IF NOT EXISTS metrics_node_ts ON metrics(node, ts);
             CREATE TABLE IF NOT EXISTS activity (
               id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL,
               node TEXT, kind TEXT NOT NULL, text TEXT NOT NULL, actor TEXT
             );
             CREATE INDEX IF NOT EXISTS activity_ts ON activity(ts);",
        )?;
        Ok(Self(Mutex::new(conn)))
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn insert_metrics(&self, node: &str, m: &othrys_protocol::Metrics) -> Result<()> {
        self.conn().execute(
            "INSERT INTO metrics (node, ts, cpu, mem_used, mem_total, rx, tx, temp) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![node, m.ts, m.cpu_pct as f64, m.mem_used as i64, m.mem_total as i64, m.net_rx_bps as i64, m.net_tx_bps as i64, m.temp_c.map(|t| t as f64)],
        )?;
        Ok(())
    }

    /// Médias por intervalo (bucket em segundos) desde `since`.
    pub fn history(&self, node: &str, since: i64, bucket: i64) -> Result<Vec<Point>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT (ts / ?3) * ?3 AS b, AVG(cpu), AVG(mem_used), AVG(mem_total), AVG(rx), AVG(tx), AVG(temp)
             FROM metrics WHERE node = ?1 AND ts >= ?2 GROUP BY b ORDER BY b",
        )?;
        let rows = stmt.query_map(params![node, since, bucket.max(1)], |r| {
            Ok(Point { ts: r.get(0)?, cpu: r.get(1)?, mem_used: r.get(2)?, mem_total: r.get(3)?, rx: r.get(4)?, tx: r.get(5)?, temp: r.get(6)? })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn add_activity(&self, ts: i64, node: Option<&str>, kind: &str, text: &str, actor: Option<&str>) -> Result<Activity> {
        let conn = self.conn();
        conn.execute(
            "INSERT INTO activity (ts, node, kind, text, actor) VALUES (?1,?2,?3,?4,?5)",
            params![ts, node, kind, text, actor],
        )?;
        Ok(Activity {
            id: conn.last_insert_rowid(),
            ts,
            node: node.map(str::to_string),
            kind: kind.to_string(),
            text: text.to_string(),
            actor: actor.map(str::to_string),
        })
    }

    pub fn recent_activity(&self, limit: i64) -> Result<Vec<Activity>> {
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT id, ts, node, kind, text, actor FROM activity ORDER BY id DESC LIMIT ?1")?;
        let rows = stmt.query_map(params![limit], |r| {
            Ok(Activity { id: r.get(0)?, ts: r.get(1)?, node: r.get(2)?, kind: r.get(3)?, text: r.get(4)?, actor: r.get(5)? })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn prune(&self, before: i64) -> Result<()> {
        let conn = self.conn();
        conn.execute("DELETE FROM metrics WHERE ts < ?1", params![before])?;
        // A atividade (inclui o registo de ações) guarda-se 4x mais tempo.
        conn.execute("DELETE FROM activity WHERE ts < ?1", params![before - 3 * (crate::state::now() - before)])?;
        Ok(())
    }
}
