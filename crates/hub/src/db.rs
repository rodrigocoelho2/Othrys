use std::sync::Mutex;

use anyhow::{Context, Result};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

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

/// Um serviço ou link guardado no Othrys (criado na UI, importado, ou uma correção a um serviço descoberto).
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct StoredService {
    #[serde(default)]
    pub id: i64,
    /// "service" ou "link"
    #[serde(default = "default_kind")]
    pub kind: String,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub node: Option<String>,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub check_url: Option<String>,
    /// Esconde também um serviço descoberto com o mesmo URL.
    #[serde(default)]
    pub hidden: bool,
    /// App (stack ou contentor) que este cartão segue, para o estado running/stopped.
    #[serde(default)]
    pub container: Option<String>,
    /// Lugar nos favoritos do topo (0 = não é favorito). Muda-se só em set_favourite: gravar o
    /// cartão não lhe toca.
    #[serde(default, skip_deserializing)]
    pub favourite: i64,
}

fn default_kind() -> String {
    "service".into()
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
             CREATE INDEX IF NOT EXISTS activity_ts ON activity(ts);
             CREATE TABLE IF NOT EXISTS services (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               kind TEXT NOT NULL DEFAULT 'service',
               name TEXT NOT NULL, url TEXT NOT NULL,
               node TEXT, grp TEXT, icon TEXT, description TEXT, check_url TEXT,
               hidden INTEGER NOT NULL DEFAULT 0,
               sort INTEGER NOT NULL DEFAULT 0,
               created INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);",
        )?;
        // v0.4: cada serviço pode seguir um app (grupo de contentores) para mostrar o estado.
        let _ = conn.execute("ALTER TABLE services ADD COLUMN container TEXT", []);
        // v0.8: favoritos no topo da Overview.
        let _ = conn.execute("ALTER TABLE services ADD COLUMN fav INTEGER NOT NULL DEFAULT 0", []);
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

    pub fn services(&self) -> Result<Vec<StoredService>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, kind, name, url, node, grp, icon, description, check_url, hidden, container, fav FROM services ORDER BY sort, id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(StoredService {
                id: r.get(0)?,
                kind: r.get(1)?,
                name: r.get(2)?,
                url: r.get(3)?,
                node: r.get(4)?,
                group: r.get(5)?,
                icon: r.get(6)?,
                description: r.get(7)?,
                check_url: r.get(8)?,
                hidden: r.get::<_, i64>(9)? != 0,
                container: r.get(10)?,
                favourite: r.get(11)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn insert_service(&self, s: &StoredService) -> Result<i64> {
        let conn = self.conn();
        conn.execute(
            "INSERT INTO services (kind, name, url, node, grp, icon, description, check_url, hidden, created, container)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![s.kind, s.name, s.url, s.node, s.group, s.icon, s.description, s.check_url, s.hidden as i64, crate::state::now(), s.container],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn update_service(&self, id: i64, s: &StoredService) -> Result<bool> {
        let n = self.conn().execute(
            "UPDATE services SET kind=?2, name=?3, url=?4, node=?5, grp=?6, icon=?7, description=?8, check_url=?9, hidden=?10,
             container=COALESCE(?11, container) WHERE id=?1",
            params![id, s.kind, s.name, s.url, s.node, s.group, s.icon, s.description, s.check_url, s.hidden as i64, s.container],
        )?;
        Ok(n > 0)
    }

    pub fn set_hidden(&self, id: i64, hidden: bool) -> Result<()> {
        self.conn().execute("UPDATE services SET hidden=?2 WHERE id=?1", params![id, hidden as i64])?;
        Ok(())
    }

    pub fn set_favourite(&self, id: i64, on: bool) -> Result<bool> {
        // Um favorito novo vai para o fim; voltar a marcar um que já o é não o muda de lugar.
        let sql = if on {
            "UPDATE services SET fav = CASE WHEN fav > 0 THEN fav ELSE (SELECT COALESCE(MAX(fav), 0) + 1 FROM services) END WHERE id=?1"
        } else {
            "UPDATE services SET fav = 0 WHERE id=?1"
        };
        Ok(self.conn().execute(sql, params![id])? > 0)
    }

    pub fn set_container(&self, id: i64, container: &str) -> Result<()> {
        self.conn().execute("UPDATE services SET container=?2 WHERE id=?1", params![id, container])?;
        Ok(())
    }

    pub fn set_url(&self, id: i64, url: &str) -> Result<()> {
        self.conn().execute("UPDATE services SET url=?2 WHERE id=?1", params![id, url])?;
        Ok(())
    }

    pub fn delete_service(&self, id: i64) -> Result<Option<StoredService>> {
        let found = self.services()?.into_iter().find(|s| s.id == id);
        self.conn().execute("DELETE FROM services WHERE id=?1", params![id])?;
        Ok(found)
    }

    pub fn setting(&self, key: &str) -> Option<String> {
        self.conn().query_row("SELECT value FROM settings WHERE key=?1", params![key], |r| r.get(0)).ok()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn().execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn prune(&self, before: i64) -> Result<()> {
        let conn = self.conn();
        conn.execute("DELETE FROM metrics WHERE ts < ?1", params![before])?;
        // A atividade (inclui o registo de ações) guarda-se 4x mais tempo.
        conn.execute("DELETE FROM activity WHERE ts < ?1", params![before - 3 * (crate::state::now() - before)])?;
        Ok(())
    }
}
