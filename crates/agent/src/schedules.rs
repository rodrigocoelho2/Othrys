//! Tarefas agendadas do nó: cron (/etc/crontab, /etc/cron.d, crontabs dos utilizadores), timers
//! do systemd e contentores com agenda própria (Watchtower, crond dentro do contentor, label
//! `othrys.schedule`). Para cada uma: próxima e última execução, estado e o fim do log.
//! Também lê o estado de serviços do sistema escolhidos (OTHRYS_HOST_SERVICES, ex.: tailscaled),
//! para o quadro de serviços seguir apps que não correm em contentores.

use std::{
    collections::HashMap,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};

use futures_util::{future::join_all, StreamExt};
use jiff::{civil::Date, tz::TimeZone, Timestamp};
use othrys_protocol::{HostService, ScheduledJob, Schedules};
use serde_json::Value;

use crate::{docker::Docker, stacks::host_path};

// ---------------------------------------------------------------- expressões cron

/// Uma expressão cron de 5 campos (minuto hora dia mês dia-da-semana).
#[derive(Debug, Clone)]
pub struct Cron {
    min: [bool; 60],
    hour: [bool; 24],
    dom: [bool; 32],
    mon: [bool; 13],
    dow: [bool; 7],
    dom_any: bool,
    dow_any: bool,
    fields: [String; 5],
}

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const DAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

fn field(spec: &str, lo: u32, hi: u32, names: &[&str], base: u32, out: &mut [bool]) -> Option<()> {
    for part in spec.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((r, s)) => (r, s.parse::<u32>().ok().filter(|s| *s > 0)?),
            None => (part, 1),
        };
        let num = |t: &str| -> Option<u32> {
            t.parse().ok().or_else(|| names.iter().position(|n| t.eq_ignore_ascii_case(n)).map(|i| i as u32 + base))
        };
        let (a, b) = if range == "*" {
            (lo, hi)
        } else if let Some((x, y)) = range.split_once('-') {
            (num(x)?, num(y)?)
        } else {
            let x = num(range)?;
            (x, if part.contains('/') { hi } else { x })
        };
        if a < lo || b > hi || a > b {
            return None;
        }
        let mut v = a;
        while v <= b {
            out[v as usize] = true;
            v += step;
        }
    }
    Some(())
}

impl Cron {
    /// `@daily` e afins, ou exatamente 5 campos.
    pub fn parse(expr: &str) -> Option<Cron> {
        let expr = match expr.trim() {
            "@yearly" | "@annually" => "0 0 1 1 *",
            "@monthly" => "0 0 1 * *",
            "@weekly" => "0 0 * * 0",
            "@daily" | "@midnight" => "0 0 * * *",
            "@hourly" => "0 * * * *",
            e => e,
        };
        let f: Vec<&str> = expr.split_whitespace().collect();
        if f.len() != 5 {
            return None;
        }
        let mut c = Cron {
            min: [false; 60],
            hour: [false; 24],
            dom: [false; 32],
            mon: [false; 13],
            dow: [false; 7],
            dom_any: f[2].starts_with('*'),
            dow_any: f[4].starts_with('*'),
            fields: [f[0], f[1], f[2], f[3], f[4]].map(str::to_string),
        };
        field(f[0], 0, 59, &[], 0, &mut c.min)?;
        field(f[1], 0, 23, &[], 0, &mut c.hour)?;
        field(f[2], 1, 31, &[], 0, &mut c.dom)?;
        field(f[3], 1, 12, &MONTHS, 1, &mut c.mon)?;
        let mut dow = [false; 8];
        field(f[4], 0, 7, &DAYS, 0, &mut dow)?;
        for (i, on) in dow.iter().enumerate() {
            if *on {
                c.dow[i % 7] = true;
            }
        }
        Some(c)
    }

    fn day_ok(&self, d: Date) -> bool {
        if !self.mon[d.month() as usize] {
            return false;
        }
        let dom = self.dom[d.day() as usize];
        let dow = self.dow[d.weekday().to_sunday_zero_offset() as usize];
        match (self.dom_any, self.dow_any) {
            (true, true) => true,
            (true, false) => dow,
            (false, true) => dom,
            // Como no cron clássico: com os dois campos restritos basta um.
            (false, false) => dom || dow,
        }
    }

    /// Primeira execução depois de `t`, no fuso `tz`.
    pub fn next_after(&self, t: Timestamp, tz: &TimeZone) -> Option<Timestamp> {
        let mut d = t.to_zoned(tz.clone()).date();
        for _ in 0..(366 * 5) {
            if self.day_ok(d) {
                for h in (0..24).filter(|h| self.hour[*h]) {
                    for m in (0..60).filter(|m| self.min[*m]) {
                        if let Ok(z) = d.at(h as i8, m as i8, 0, 0).to_zoned(tz.clone()) {
                            if z.timestamp() > t {
                                return Some(z.timestamp());
                            }
                        }
                    }
                }
            }
            d = d.tomorrow().ok()?;
        }
        None
    }

    /// Última execução prevista até `t` (inclusive), no máximo um ano para trás.
    pub fn prev_at_or_before(&self, t: Timestamp, tz: &TimeZone) -> Option<Timestamp> {
        let mut d = t.to_zoned(tz.clone()).date();
        for _ in 0..367 {
            if self.day_ok(d) {
                for h in (0..24).rev().filter(|h| self.hour[*h]) {
                    for m in (0..60).rev().filter(|m| self.min[*m]) {
                        if let Ok(z) = d.at(h as i8, m as i8, 0, 0).to_zoned(tz.clone()) {
                            if z.timestamp() <= t {
                                return Some(z.timestamp());
                            }
                        }
                    }
                }
            }
            d = d.yesterday().ok()?;
        }
        None
    }

    /// Em palavras, para os casos mais comuns.
    pub fn describe(&self) -> Option<String> {
        let [mi, ho, dm, mo, dw] = &self.fields;
        let num = |s: &str| s.parse::<u32>().ok();
        let step = |s: &str| s.strip_prefix("*/").and_then(|n| n.parse::<u32>().ok());
        if mo != "*" {
            return None;
        }
        let times = || -> Option<String> {
            let m = num(mi)?;
            let hours: Option<Vec<u32>> = ho.split(',').map(num).collect();
            Some(hours?.iter().map(|h| format!("{h:02}:{m:02}")).collect::<Vec<_>>().join(", "))
        };
        if dm == "*" && dw == "*" {
            if mi == "*" && ho == "*" {
                return Some("every minute".into());
            }
            if let (Some(n), "*") = (step(mi), ho.as_str()) {
                return Some(format!("every {n} min"));
            }
            if let (Some(m), "*") = (num(mi), ho.as_str()) {
                return Some(format!("hourly at :{m:02}"));
            }
            if let (Some(m), Some(n)) = (num(mi), step(ho)) {
                return Some(format!("every {n} h at :{m:02}"));
            }
            return times().map(|t| format!("daily at {t}"));
        }
        if dm == "*" {
            let t = times()?;
            let day = |s: &str| -> Option<String> {
                let i = num(s).or_else(|| DAYS.iter().position(|d| s.eq_ignore_ascii_case(d)).map(|i| i as u32))? % 7;
                let names = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
                Some(names[i as usize].to_string())
            };
            let days = if let Some((a, b)) = dw.split_once('-') {
                format!("{}–{}", day(a)?, day(b)?)
            } else {
                dw.split(',').map(day).collect::<Option<Vec<_>>>()?.join(", ")
            };
            return Some(format!("{days} at {t}"));
        }
        if dw == "*" {
            let d = num(dm)?;
            return times().map(|t| format!("monthly on day {d} at {t}"));
        }
        None
    }
}

// ---------------------------------------------------------------- comandos e ficheiros do nó

/// Corre um script no próprio nó (nsenter para os namespaces do PID 1), com limite de tempo.
async fn host_sh(script: &str) -> Result<String, String> {
    let direct = std::env::var("OTHRYS_NSENTER").is_ok_and(|v| v == "false" || v == "0");
    let mut cmd = if direct { tokio::process::Command::new("/bin/sh") } else { tokio::process::Command::new("nsenter") };
    if !direct {
        cmd.args(["-t", "1", "-m", "-u", "-i", "-n", "-p", "--", "/bin/sh"]);
    }
    cmd.args(["-c", script])
        .env("SYSTEMD_COLORS", "0")
        .env("SYSTEMD_PAGER", "")
        .env("LC_ALL", "C")
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    match tokio::time::timeout(Duration::from_secs(20), cmd.output()).await {
        Err(_) => Err("timed out".into()),
        Ok(Err(e)) => Err(e.to_string()),
        Ok(Ok(o)) => Ok(String::from_utf8_lossy(&o.stdout).into_owned()),
    }
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Segue um link simbólico do nó dentro do próprio nó (um link absoluto lido por /proc/1/root
/// apontaria para o contentor do agente).
fn host_resolve(p: &str) -> PathBuf {
    let mut path = p.to_string();
    for _ in 0..8 {
        let Ok(target) = std::fs::read_link(host_path(&path)) else { break };
        let t = target.to_string_lossy().to_string();
        path = if t.starts_with('/') {
            t
        } else {
            let dir = Path::new(&path).parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
            normalize(&format!("{dir}/{t}"))
        };
    }
    host_path(&path)
}

fn normalize(p: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for part in p.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            x => out.push(x),
        }
    }
    format!("/{}", out.join("/"))
}

/// Fuso horário do nó (nome e dados do /etc/localtime).
fn host_timezone() -> (Option<String>, TimeZone) {
    let mut name = std::fs::read_to_string(host_path("/etc/timezone")).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    if let Ok(t) = std::fs::read_link(host_path("/etc/localtime")) {
        let t = t.to_string_lossy().to_string();
        if let Some((_, n)) = t.split_once("zoneinfo/") {
            name = Some(n.to_string());
        }
    }
    let tz = std::fs::read(host_resolve("/etc/localtime"))
        .ok()
        .and_then(|b| TimeZone::tzif(name.as_deref().unwrap_or("localtime"), &b).ok())
        .unwrap_or(TimeZone::UTC);
    (name, tz)
}

/// Fuso pelo nome (ex.: TZ de um contentor), lido do zoneinfo do nó.
fn named_timezone(name: &str) -> Option<TimeZone> {
    let ok = !name.is_empty() && !name.contains("..") && name.chars().all(|c| c.is_ascii_alphanumeric() || "/_+-".contains(c));
    if !ok {
        return None;
    }
    let data = std::fs::read(host_resolve(&format!("/usr/share/zoneinfo/{name}"))).ok()?;
    TimeZone::tzif(name, &data).ok()
}

fn mtime(p: &Path) -> Option<i64> {
    let m = std::fs::metadata(p).ok()?.modified().ok()?;
    Some(m.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64)
}

fn clean_line(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // Sequências ANSI (cores).
            if chars.peek() == Some(&'[') {
                chars.next();
                while let Some(x) = chars.next() {
                    if x.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        if c == '\r' || (c.is_control() && c != '\t') {
            continue;
        }
        out.push(c);
    }
    let out = out.trim_end().to_string();
    if out.chars().count() > 300 {
        out.chars().take(300).collect::<String>() + "…"
    } else {
        out
    }
}

/// As últimas linhas de um ficheiro de log (lê só os últimos 32 KB).
fn tail_file(p: &Path, lines: usize) -> Vec<String> {
    let Ok(mut f) = std::fs::File::open(p) else { return vec![] };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let start = len.saturating_sub(32 * 1024);
    if f.seek(SeekFrom::Start(start)).is_err() {
        return vec![];
    }
    let mut buf = Vec::new();
    let _ = f.read_to_end(&mut buf);
    let text = String::from_utf8_lossy(&buf);
    let mut all: Vec<String> = text.lines().skip(if start > 0 { 1 } else { 0 }).map(clean_line).filter(|l| !l.trim().is_empty()).collect();
    let n = all.len();
    all.drain(..n.saturating_sub(lines));
    all
}

/// Linha que parece um erro ("0 errors" e afins não contam).
pub fn looks_failed(line: &str) -> bool {
    let l = line.to_lowercase();
    // "Update session completed failed=0" e afins.
    if let Some(i) = l.find("failed=") {
        if l[i + 7..].chars().next().is_some_and(|c| c.is_ascii_digit() && c != '0') {
            return true;
        }
    }
    // Logs com nível (logfmt `level=warn`, JSON `"level":"info"`): só contam erros a sério.
    for key in ["level=", "\"level\":\"", "lvl="] {
        if let Some(i) = l.find(key) {
            let lvl: String = l[i + key.len()..].trim_start_matches('"').chars().take_while(|c| c.is_ascii_alphabetic()).collect();
            return matches!(lvl.as_str(), "error" | "err" | "fatal" | "panic" | "crit" | "critical");
        }
    }
    if ["0 errors", "no errors", "errors: 0", "0 failed", "failed: 0", "error=0", "without error"].iter().any(|x| l.contains(x)) {
        return false;
    }
    let words = ["error", "errors", "failed", "failure", "fatal", "erro", "falhou", "traceback", "exception", "panic", "level=error"];
    l.split(|c: char| !c.is_alphanumeric() && c != '=')
        .any(|w| words.contains(&w))
}

fn fnv(s: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{:08x}", h as u32)
}

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ---------------------------------------------------------------- cron

struct CronEntry {
    file: String,
    user: String,
    expr: String,
    command: String,
    system: bool,
}

/// Os primeiros `n` campos separados por espaços e o resto da linha tal como está.
fn split_fields(line: &str, n: usize) -> Option<(Vec<&str>, &str)> {
    let mut fields = Vec::with_capacity(n);
    let mut rest = line.trim_start();
    for _ in 0..n {
        let end = rest.find(char::is_whitespace)?;
        fields.push(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    if rest.is_empty() {
        return None;
    }
    Some((fields, rest))
}

fn is_env_line(line: &str) -> bool {
    let Some((k, _)) = line.split_once('=') else { return false };
    let k = k.trim();
    !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !k.chars().next().unwrap_or('0').is_ascii_digit()
}

/// Linhas de um crontab. `with_user`: formato do sistema (/etc/crontab, /etc/cron.d), com o utilizador.
pub fn parse_crontab(text: &str, file: &str, with_user: Option<&str>, system: bool) -> Vec<(String, String, String, bool)> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || is_env_line(line) {
            continue;
        }
        let special = line.starts_with('@');
        let n = if special { 1 } else { 5 };
        let n_user = if with_user.is_none() { n + 1 } else { n };
        let Some((fields, rest)) = split_fields(line, n_user) else { continue };
        let expr = fields[..n].join(" ");
        if expr == "@reboot" {
            continue;
        }
        let user = if with_user.is_none() { fields[n].to_string() } else { with_user.unwrap_or("root").to_string() };
        let sys = system || rest.contains("run-parts") || rest.contains("debian-sa1") || rest.contains("e2scrub");
        let _ = file;
        out.push((expr, user, rest.to_string(), sys));
    }
    out
}

/// Nome curto de uma tarefa a partir do comando: o script que corre, ou a primeira palavra.
/// Salta as verificações (`test -x …`, `[ … ]`), os `cd`, as variáveis e os shells.
fn command_name(cmd: &str) -> String {
    if let Some(i) = cmd.find("run-parts") {
        if let Some(dir) = cmd[i..].split_whitespace().find(|t| t.starts_with("/etc/cron.")) {
            return format!("{} (run-parts)", dir.trim_end_matches(';').trim_start_matches("/etc/"));
        }
    }
    let shells = ["bash", "sh", "/bin/bash", "/bin/sh", "/usr/bin/bash", "/usr/bin/env", "env", "python3", "/usr/bin/python3", "sudo", "nice", "ionice", "exec", "flock", "timeout"];
    let mut segs: Vec<&str> = vec![cmd];
    for sep in ["&&", "||", ";", "|"] {
        segs = segs.iter().flat_map(|s| s.split(sep)).collect();
    }
    for seg in segs {
        let seg = seg.trim().trim_start_matches(['{', '(']).trim();
        let seg = ["then ", "do ", "else "].iter().fold(seg, |s, p| s.strip_prefix(p).unwrap_or(s)).trim();
        let first = seg.split_whitespace().next().unwrap_or("");
        if seg.is_empty() || ["test", "[", "[[", "if", "fi", "done", "cd", "}", ")", "true", "false"].contains(&first) {
            continue;
        }
        for tok in seg.split_whitespace() {
            if shells.contains(&tok) || tok.starts_with('-') || is_env_line(tok) {
                continue;
            }
            if tok.starts_with('>') || tok.starts_with("2>") || tok.starts_with('<') {
                break;
            }
            let base = tok.rsplit('/').next().unwrap_or(tok).trim_matches(|c| c == '\'' || c == '"');
            if !base.is_empty() {
                return base.to_string();
            }
        }
    }
    cmd.split_whitespace().next().unwrap_or("job").to_string()
}

/// Para onde a tarefa escreve a saída (`>> /var/log/x.log`), se for um ficheiro.
fn redirect_path(cmd: &str) -> Option<String> {
    let toks: Vec<&str> = cmd.split_whitespace().collect();
    for (i, t) in toks.iter().enumerate() {
        let cand = match *t {
            ">>" | ">" | "1>" | "1>>" => toks.get(i + 1).copied(),
            t if t.starts_with(">>/") => Some(&t[2..]),
            t if t.starts_with(">/") => Some(&t[1..]),
            t if t.starts_with("1>>/") => Some(&t[3..]),
            t if t.starts_with("1>/") => Some(&t[2..]),
            _ => None,
        };
        if let Some(p) = cand.map(|p| p.trim_matches(|c| c == '\'' || c == '"' || c == ';')) {
            if p.starts_with('/') && !p.starts_with("/dev/") && !p.starts_with("/proc/") {
                return Some(p.to_string());
            }
        }
    }
    None
}

/// Quando cada comando do cron correu pela última vez (journal; se não houver, o syslog).
/// Devolve também a hora da linha CRON mais antiga que se leu: antes disso não se sabe nada
/// (o journal do UGOS, por exemplo, guarda poucas horas).
async fn cron_runs() -> (HashMap<String, i64>, Option<i64>) {
    let mut runs: HashMap<String, i64> = HashMap::new();
    let mut seen = false;
    let mut oldest: Option<i64> = None;
    let script = "journalctl --since '8 days ago' -t CRON -t cron -t crond -o json --output-fields=MESSAGE --no-pager -q 2>/dev/null";
    if let Ok(out) = host_sh(script).await {
        for line in out.lines() {
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            let msg = match &v["MESSAGE"] {
                Value::String(s) => s.clone(),
                Value::Array(bytes) => String::from_utf8_lossy(&bytes.iter().filter_map(|b| b.as_u64().map(|b| b as u8)).collect::<Vec<_>>()).into_owned(),
                _ => continue,
            };
            let ts = v["__REALTIME_TIMESTAMP"].as_str().and_then(|s| s.parse::<i64>().ok()).map(|us| us / 1_000_000);
            if let Some(ts) = ts.filter(|_| msg.contains("CMD (") || msg.contains("pam_unix") || msg.contains("session")) {
                oldest = Some(oldest.map_or(ts, |o: i64| o.min(ts)));
            }
            if let (Some(cmd), Some(ts)) = (cron_cmd(&msg), ts) {
                seen = true;
                let e = runs.entry(squash(cmd)).or_insert(ts);
                *e = (*e).max(ts);
            }
        }
    }
    if !seen {
        // Sem journal (ou sem acesso): o syslog clássico.
        for f in ["/var/log/syslog", "/var/log/cron.log", "/var/log/cron"] {
            for line in tail_file(&host_path(f), 20000) {
                let Some(i) = line.find("CRON[") else { continue };
                let Some(cmd) = cron_cmd(&line[i..]) else { continue };
                let Some(ts) = syslog_time(&line) else { continue };
                seen = true;
                oldest = Some(oldest.map_or(ts, |o: i64| o.min(ts)));
                let e = runs.entry(squash(cmd)).or_insert(ts);
                *e = (*e).max(ts);
            }
        }
    }
    (runs, if seen { oldest } else { None })
}

/// O comando de uma linha `(root) CMD (comando)`.
fn cron_cmd(msg: &str) -> Option<&str> {
    let i = msg.find(") CMD (")?;
    let rest = &msg[i + 7..];
    Some(rest.strip_suffix(')').unwrap_or(rest))
}

/// Hora de uma linha do syslog: ISO (`2026-12-21T14:40:01.123+00:00`) ou clássica (`Dec 21 14:40:01`).
fn syslog_time(line: &str) -> Option<i64> {
    let first = line.split_whitespace().next()?;
    if let Ok(ts) = first.parse::<Timestamp>() {
        return Some(ts.as_second());
    }
    let mut it = line.split_whitespace();
    let (mon, day, time) = (it.next()?, it.next()?, it.next()?);
    let m = MONTHS.iter().position(|x| mon.eq_ignore_ascii_case(x))? as i8 + 1;
    let d: i8 = day.parse().ok()?;
    let mut hms = time.split(':').map(|x| x.parse::<i8>().ok());
    let (h, mi, s) = (hms.next()??, hms.next()??, hms.next()??);
    let (_, tz) = host_timezone();
    let now = Timestamp::now().to_zoned(tz.clone());
    let mut year = now.year();
    let mut dt = Date::new(year, m, d).ok()?.at(h, mi, s, 0).to_zoned(tz.clone()).ok()?;
    if dt.timestamp() > Timestamp::now() + jiff::SignedDuration::from_hours(24) {
        year -= 1;
        dt = Date::new(year, m, d).ok()?.at(h, mi, s, 0).to_zoned(tz).ok()?;
    }
    Some(dt.timestamp().as_second())
}

async fn cron_jobs(tz: &TimeZone, now: Timestamp, notes: &mut Vec<String>) -> Vec<ScheduledJob> {
    let mut entries: Vec<CronEntry> = Vec::new();
    let mut add = |text: &str, file: &str, user: Option<&str>, system: bool| {
        for (expr, user, command, sys) in parse_crontab(text, file, user, system) {
            entries.push(CronEntry { file: file.to_string(), user, expr, command, system: sys });
        }
    };
    if let Ok(t) = std::fs::read_to_string(host_path("/etc/crontab")) {
        add(&t, "/etc/crontab", None, false);
    }
    // /etc/cron.d: o cron ignora ficheiros com pontos no nome.
    let mut crond: Vec<String> = std::fs::read_dir(host_path("/etc/cron.d"))
        .map(|d| d.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| !n.contains('.') && !n.ends_with('~')).collect())
        .unwrap_or_default();
    crond.sort();
    // Ficheiros que vieram de um pacote (sysstat, e2fsprogs…) são do sistema.
    let packaged: Vec<String> = if crond.is_empty() {
        vec![]
    } else {
        let args: Vec<String> = crond.iter().map(|n| sh_quote(&format!("/etc/cron.d/{n}"))).collect();
        host_sh(&format!("dpkg -S {} 2>/dev/null", args.join(" ")))
            .await
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.split_once(": ").map(|(_, p)| p.trim().to_string()))
            .collect()
    };
    let known_system = ["e2scrub_all", "sysstat", "anacron", "php", "popularity-contest", "mdadm", "zfsutils-linux", "john", "ntpsec"];
    for n in &crond {
        let path = format!("/etc/cron.d/{n}");
        if let Ok(t) = std::fs::read_to_string(host_path(&path)) {
            let system = packaged.contains(&path) || known_system.contains(&n.as_str());
            add(&t, &path, None, system);
        }
    }
    for dir in ["/var/spool/cron/crontabs", "/var/spool/cron"] {
        let Ok(rd) = std::fs::read_dir(host_path(dir)) else { continue };
        for e in rd.filter_map(|e| e.ok()) {
            if !e.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            let user = e.file_name().to_string_lossy().to_string();
            if user.starts_with('.') || user.starts_with("tmp.") {
                continue;
            }
            let path = format!("{dir}/{user}");
            if let Ok(t) = std::fs::read_to_string(e.path()) {
                add(&t, &path, Some(&user), false);
            }
        }
    }
    if entries.is_empty() {
        return vec![];
    }
    let (runs, history_from) = cron_runs().await;
    if history_from.is_none() {
        notes.push("cron: no run history (journal and syslog have no CRON lines), so the last run is unknown".into());
    }
    let per_file: HashMap<String, usize> = entries.iter().fold(HashMap::new(), |mut m, e| {
        *m.entry(e.file.clone()).or_default() += 1;
        m
    });
    let mut out = Vec::new();
    for e in entries {
        let cron = Cron::parse(&e.expr);
        let next = cron.as_ref().and_then(|c| c.next_after(now, tz)).map(|t| t.as_second());
        let prev = cron.as_ref().and_then(|c| c.prev_at_or_before(now, tz)).map(|t| t.as_second());
        let last = runs.get(&squash(&e.command)).copied();
        let log_path = redirect_path(&e.command);
        let (log_tail, last_output) = match &log_path {
            Some(p) => {
                let hp = host_path(p);
                (tail_file(&hp, 15), mtime(&hp))
            }
            None => (vec![], None),
        };
        let file_name = e.file.rsplit('/').next().unwrap_or(&e.file).to_string();
        let name = if e.file.starts_with("/etc/cron.d/") && per_file.get(&e.file) == Some(&1) { file_name } else { command_name(&e.command) };
        let now_s = now.as_second();
        // O log que a tarefa escreve foi mexido depois da hora prevista: correu.
        let wrote_since_prev = prev.is_some_and(|p| last_output.is_some_and(|o| o >= p - 60));
        // Só é "missed" se o histórico do cron cobre essa hora e não há sinal de ter corrido.
        let covered = |p: i64| history_from.is_some_and(|from| from <= p - 60);
        let missed = !wrote_since_prev
            && prev.is_some_and(|p| p <= now_s - 600 && p >= now_s - 7 * 86400 && covered(p) && last.is_none_or(|l| l < p - 120));
        let (status, detail) = if cron.is_none() {
            ("unknown", Some("could not read the schedule".to_string()))
        } else if missed {
            ("missed", prev.map(|p| format!("was due at {}", Timestamp::from_second(p).map(|t| t.to_zoned(tz.clone()).strftime("%a %d %b %H:%M").to_string()).unwrap_or_default())))
        } else if log_tail.iter().any(|l| looks_failed(l)) {
            ("warning", Some("the log mentions an error".to_string()))
        } else if last.is_some() || wrote_since_prev {
            ("ran", None)
        } else {
            ("unknown", None)
        };
        out.push(ScheduledJob {
            id: format!("cron:{}", fnv(&format!("{}|{}|{}|{}", e.file, e.user, e.expr, e.command))),
            kind: "cron".into(),
            name,
            human: cron.as_ref().and_then(Cron::describe),
            schedule: e.expr,
            command: Some(e.command),
            user: Some(e.user),
            source: e.file,
            system: e.system,
            enabled: true,
            last_run: last,
            next_run: next,
            status: status.into(),
            detail,
            last_output,
            log_path,
            log_tail,
        });
    }
    out
}

// ---------------------------------------------------------------- timers do systemd

/// Blocos `Chave=valor` de `systemctl show` (separados por linhas vazias), por Id.
fn show_blocks(text: &str) -> HashMap<String, HashMap<String, String>> {
    let mut out = HashMap::new();
    for block in text.split("\n\n") {
        let mut m: HashMap<String, String> = HashMap::new();
        for line in block.lines() {
            if let Some((k, v)) = line.split_once('=') {
                // TimersCalendar/TimersMonotonic podem repetir-se.
                m.entry(k.to_string()).and_modify(|x| {
                    x.push_str(" | ");
                    x.push_str(v);
                }).or_insert_with(|| v.to_string());
            }
        }
        if let Some(id) = m.get("Id").cloned() {
            out.insert(id, m);
        }
    }
    out
}

fn unix_prop(v: Option<&String>) -> Option<i64> {
    v.and_then(|s| s.strip_prefix('@')).and_then(|s| s.trim().parse().ok()).filter(|t: &i64| *t > 0)
}

/// "OnCalendar=*-*-* 00:00:00" de `{ OnCalendar=… ; next_elapse=… }`.
fn timer_spec(cal: Option<&String>, mono: Option<&String>) -> String {
    let mut parts = Vec::new();
    for raw in [cal, mono].into_iter().flatten() {
        for item in raw.split(" | ") {
            let inner = item.trim().trim_start_matches('{').trim_end_matches('}');
            if let Some(first) = inner.split(" ; ").next() {
                let f = first.trim();
                if !f.is_empty() {
                    parts.push(f.replace("USec=", "Sec=").to_string());
                }
            }
        }
    }
    parts.join(", ")
}

fn describe_timer(spec: &str) -> Option<String> {
    let mut out = Vec::new();
    for part in spec.split(", ") {
        let (k, v) = part.split_once('=')?;
        let d = match k {
            "OnCalendar" => match v {
                "hourly" | "*-*-* *:00:00" => "hourly".to_string(),
                "daily" | "*-*-* 00:00:00" => "daily at 00:00".to_string(),
                "weekly" | "Mon *-*-* 00:00:00" => "weekly, Mon at 00:00".to_string(),
                "monthly" | "*-*-01 00:00:00" => "monthly on day 1".to_string(),
                v => {
                    if let Some(t) = v.strip_prefix("*-*-* ") {
                        let hm: Vec<&str> = t.split(':').collect();
                        if hm.len() >= 2 && hm[0].chars().all(|c| c.is_ascii_digit()) && hm[1].chars().all(|c| c.is_ascii_digit()) {
                            format!("daily at {}:{}", hm[0], hm[1])
                        } else {
                            return None;
                        }
                    } else {
                        return None;
                    }
                }
            },
            "OnUnitActiveSec" | "OnUnitInactiveSec" => format!("every {v}"),
            "OnBootSec" => format!("{v} after boot"),
            "OnStartupSec" => format!("{v} after start"),
            "OnActiveSec" => format!("{v} after activation"),
            _ => return None,
        };
        out.push(d);
    }
    if out.is_empty() {
        None
    } else {
        Some(out.join(", "))
    }
}

async fn timer_jobs(notes: &mut Vec<String>) -> Vec<ScheduledJob> {
    let Ok(raw) = host_sh("systemctl list-timers --all --output=json --no-pager 2>/dev/null").await else { return vec![] };
    let Ok(list) = serde_json::from_str::<Vec<Value>>(raw.trim()) else {
        if !raw.trim().is_empty() {
            notes.push("systemd timers: could not read `systemctl list-timers`".into());
        }
        return vec![];
    };
    let timers: Vec<(String, String, Option<i64>, Option<i64>)> = list
        .iter()
        .filter_map(|t| {
            let unit = t["unit"].as_str()?.to_string();
            let act = t["activates"].as_str().unwrap_or("").to_string();
            let us = |v: &Value| v.as_i64().filter(|x| *x > 0).map(|x| x / 1_000_000);
            Some((unit, act, us(&t["next"]), us(&t["last"])))
        })
        .collect();
    if timers.is_empty() {
        return vec![];
    }
    let names: Vec<String> = timers.iter().flat_map(|(u, a, _, _)| [u.clone(), a.clone()]).filter(|n| !n.is_empty()).map(|n| sh_quote(&n)).collect();
    let props = "Id,Description,ActiveState,UnitFileState,FragmentPath,TimersCalendar,TimersMonotonic,Result,ExecMainStatus,ExecMainStartTimestamp,ExecMainExitTimestamp";
    let shown = show_blocks(&host_sh(&format!("systemctl show --timestamp=unix --no-pager -p {props} {} 2>/dev/null", names.join(" "))).await.unwrap_or_default());
    // Unidades em /etc/systemd/system que não vieram de um pacote são do utilizador.
    let custom: Vec<String> = timers
        .iter()
        .filter_map(|(u, _, _, _)| shown.get(u)?.get("FragmentPath").filter(|p| p.starts_with("/etc/systemd/system/")).cloned())
        .collect();
    let packaged: Vec<String> = if custom.is_empty() {
        vec![]
    } else {
        let args: Vec<String> = custom.iter().map(|p| sh_quote(p)).collect();
        host_sh(&format!("dpkg -S {} 2>/dev/null", args.join(" ")))
            .await
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.split_once(": ").map(|(_, p)| p.trim().to_string()))
            .collect()
    };
    let empty = HashMap::new();
    let mut out = Vec::new();
    for (unit, act, next, last) in timers {
        let t = shown.get(&unit).unwrap_or(&empty);
        let s = shown.get(&act).unwrap_or(&empty);
        let frag = t.get("FragmentPath").cloned().unwrap_or_default();
        let system = !(frag.starts_with("/etc/systemd/system/") && !packaged.contains(&frag));
        let spec = timer_spec(t.get("TimersCalendar"), t.get("TimersMonotonic"));
        let enabled = t.get("ActiveState").is_none_or(|a| a == "active");
        let last_run = last.or_else(|| unix_prop(s.get("ExecMainStartTimestamp")));
        let result = s.get("Result").cloned().unwrap_or_default();
        let code = s.get("ExecMainStatus").and_then(|c| c.parse::<i64>().ok()).unwrap_or(0);
        let (status, detail) = if s.get("ActiveState").is_some_and(|a| a == "activating" || a == "active") && s.get("ExecMainExitTimestamp").is_none_or(|x| x.is_empty()) && last_run.is_some() {
            ("running", None)
        } else if !result.is_empty() && result != "success" {
            ("failed", Some(if code != 0 { format!("{result}, exit {code}") } else { result.clone() }))
        } else if code != 0 {
            ("failed", Some(format!("exit {code}")))
        } else if last_run.is_none() {
            ("never", None)
        } else {
            ("ok", None)
        };
        let name = unit.trim_end_matches(".timer").to_string();
        out.push(ScheduledJob {
            id: format!("timer:{unit}"),
            kind: "timer".into(),
            human: describe_timer(&spec),
            schedule: if spec.is_empty() { "timer".into() } else { spec },
            command: s.get("Description").cloned().filter(|d| !d.is_empty()).or_else(|| Some(act.clone())),
            user: None,
            source: unit,
            name,
            system,
            enabled,
            last_run,
            next_run: next,
            status: status.into(),
            detail,
            last_output: None,
            log_path: None,
            log_tail: vec![],
        });
    }
    out
}

// ---------------------------------------------------------------- contentores com agenda

/// Linhas cron escritas pelo comando do contentor: `echo '0 5 * * * script' > /etc/crontabs/root`.
pub fn crontab_in_command(cmd: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if !cmd.contains("crontab") {
        return out;
    }
    let mut rest = cmd;
    while let Some(i) = rest.find("echo ") {
        let after = rest[i + 5..].trim_start();
        let Some(q) = after.chars().next().filter(|c| *c == '\'' || *c == '"') else {
            rest = &rest[i + 5..];
            continue;
        };
        let body = &after[1..];
        let Some(end) = body.find(q) else { break };
        let content = &body[..end];
        let target = body[end + 1..].trim_start();
        if target.starts_with('>') && target.contains("crontab") {
            for line in content.split("\\n").flat_map(|l| l.split('\n')) {
                if let Some((f, command)) = split_fields(line.trim(), 5) {
                    let expr = f.join(" ");
                    if Cron::parse(&expr).is_some() {
                        out.push((expr, command.trim().to_string()));
                    }
                }
            }
        }
        rest = &body[end + 1..];
    }
    out
}

async fn container_logs(docker: &Docker, id: &str) -> Vec<(Option<i64>, String)> {
    let opts = bollard::query_parameters::LogsOptionsBuilder::default().stdout(true).stderr(true).timestamps(true).tail("80").build();
    let mut stream = docker.inner().logs(id, Some(opts));
    let mut text = String::new();
    while let Some(Ok(chunk)) = stream.next().await {
        text.push_str(&String::from_utf8_lossy(&chunk.into_bytes()));
        if text.len() > 256 * 1024 {
            break;
        }
    }
    text.lines()
        .map(|l| match l.split_once(' ') {
            Some((ts, rest)) if ts.len() > 20 && ts.as_bytes()[4] == b'-' => (ts.parse::<Timestamp>().ok().map(|t| t.as_second()), clean_line(rest)),
            _ => (None, clean_line(l)),
        })
        .filter(|(_, l)| !l.trim().is_empty())
        .collect()
}

async fn container_jobs(docker: &Docker, now: Timestamp) -> Vec<ScheduledJob> {
    let Ok(list) = docker.containers().await else { return vec![] };
    let running: Vec<_> = list.into_iter().filter(|c| c.state == "running").collect();
    let inspected = join_all(running.iter().map(|c| docker.inner().inspect_container(&c.id, None::<bollard::query_parameters::InspectContainerOptions>))).await;
    let mut out = Vec::new();
    for (c, info) in running.iter().zip(inspected) {
        let Ok(info) = info else { continue };
        let cfg = info.config.unwrap_or_default();
        let env: HashMap<String, String> = cfg.env.unwrap_or_default().into_iter().filter_map(|e| e.split_once('=').map(|(k, v)| (k.to_string(), v.to_string()))).collect();
        let labels = cfg.labels.unwrap_or_default();
        let argv: Vec<String> = cfg.entrypoint.unwrap_or_default().into_iter().chain(cfg.cmd.unwrap_or_default()).collect();
        let cmdline = argv.join(" ");
        let image = cfg.image.unwrap_or_else(|| c.image.clone());
        // (nome, expressão cron de 5 campos ou None, texto da agenda, comando)
        let mut found: Vec<(String, Option<String>, String, Option<String>)> = Vec::new();
        if image.contains("watchtower") {
            let sched = env.get("WATCHTOWER_SCHEDULE").cloned().or_else(|| argv.iter().position(|a| a == "--schedule" || a == "-s").and_then(|i| argv.get(i + 1).cloned()));
            match sched {
                Some(s) => {
                    let f: Vec<&str> = s.split_whitespace().collect();
                    // O Watchtower usa 6 campos (com segundos).
                    let expr = if f.len() == 6 { f[1..].join(" ") } else { s.clone() };
                    found.push(("Image updates".into(), Some(expr), s, None));
                }
                None => {
                    let secs = env.get("WATCHTOWER_POLL_INTERVAL").and_then(|v| v.parse::<u64>().ok()).unwrap_or(86400);
                    found.push(("Image updates".into(), None, format!("every {}", human_secs(secs)), None));
                }
            }
        }
        if let Some(expr) = labels.get("othrys.schedule") {
            let name = labels.get("othrys.schedule.name").cloned().unwrap_or_else(|| "Scheduled job".into());
            found.push((name, Some(expr.clone()), expr.clone(), labels.get("othrys.schedule.command").cloned()));
        }
        for (expr, command) in crontab_in_command(&cmdline) {
            found.push((command_name(&command), Some(expr.clone()), expr, Some(command)));
        }
        if found.is_empty() {
            continue;
        }
        // O crond do contentor usa o fuso do contentor (TZ), não o do nó.
        let tz = env.get("TZ").and_then(|n| named_timezone(n)).unwrap_or(TimeZone::UTC);
        let logs = container_logs(docker, &c.id).await;
        let last_output = logs.iter().rev().find_map(|(t, _)| *t);
        let tail: Vec<String> = logs.iter().rev().take(15).rev().map(|(_, l)| l.clone()).collect();
        for (name, expr, schedule, command) in found {
            let cron = expr.as_deref().and_then(Cron::parse);
            let next = cron.as_ref().and_then(|cr| cr.next_after(now, &tz)).map(|t| t.as_second());
            let prev = cron.as_ref().and_then(|cr| cr.prev_at_or_before(now, &tz)).map(|t| t.as_second());
            let watchtower = image.contains("watchtower");
            // Watchtower: cada verificação acaba com "Session done".
            let last_run = if watchtower { logs.iter().rev().find(|(_, l)| l.contains("Session done")).and_then(|(t, _)| *t) } else { None };
            let ran_since_prev = prev.is_some_and(|p| last_output.is_some_and(|o| o >= p));
            let (status, detail) = if tail.iter().any(|l| looks_failed(l)) {
                ("warning", Some("the container log mentions an error".to_string()))
            } else if last_run.is_some() || ran_since_prev {
                ("ran", None)
            } else {
                ("unknown", None)
            };
            out.push(ScheduledJob {
                id: format!("container:{}:{}", c.name, fnv(&format!("{name}|{schedule}"))),
                kind: "container".into(),
                human: cron.as_ref().and_then(Cron::describe).or_else(|| (cron.is_none()).then(|| schedule.clone())),
                schedule,
                command,
                user: None,
                source: c.name.clone(),
                name,
                system: false,
                enabled: true,
                last_run,
                next_run: next,
                status: status.into(),
                detail,
                last_output,
                log_path: None,
                log_tail: tail.clone(),
            });
        }
    }
    out
}

fn human_secs(s: u64) -> String {
    if s % 86400 == 0 {
        format!("{}d", s / 86400)
    } else if s % 3600 == 0 {
        format!("{}h", s / 3600)
    } else if s % 60 == 0 {
        format!("{}m", s / 60)
    } else {
        format!("{s}s")
    }
}

// ---------------------------------------------------------------- tudo junto

pub async fn collect(docker: Option<Docker>) -> Schedules {
    let now = Timestamp::now();
    let (tz_name, tz) = host_timezone();
    let mut notes = Vec::new();
    let mut jobs = cron_jobs(&tz, now, &mut notes).await;
    jobs.extend(timer_jobs(&mut notes).await);
    if let Some(d) = docker.as_ref() {
        jobs.extend(container_jobs(d, now).await);
    }
    // Primeiro as do utilizador, pela próxima execução; as do sistema no fim.
    jobs.sort_by(|a, b| a.system.cmp(&b.system).then(a.next_run.unwrap_or(i64::MAX).cmp(&b.next_run.unwrap_or(i64::MAX))).then(a.name.cmp(&b.name)));
    Schedules { ts: now.as_second(), timezone: tz_name, jobs, notes }
}

// ---------------------------------------------------------------- serviços do sistema

/// Estado de serviços do systemd escolhidos (ex.: tailscaled), para o quadro de serviços.
pub async fn host_services(units: &[String]) -> Vec<HostService> {
    if units.is_empty() {
        return vec![];
    }
    let names: Vec<String> = units.iter().map(|u| if u.contains('.') { u.clone() } else { format!("{u}.service") }).collect();
    let args: Vec<String> = names.iter().map(|n| sh_quote(n)).collect();
    let Ok(out) = host_sh(&format!("systemctl show --timestamp=unix --no-pager -p Id,LoadState,ActiveState,SubState,Description,ActiveEnterTimestamp {} 2>/dev/null", args.join(" "))).await else {
        return vec![];
    };
    let blocks = show_blocks(&out);
    names
        .iter()
        .filter_map(|n| {
            let b = blocks.get(n)?;
            if b.get("LoadState").is_some_and(|l| l == "not-found") {
                return None;
            }
            Some(HostService {
                name: n.trim_end_matches(".service").to_string(),
                active: b.get("ActiveState").cloned().unwrap_or_default(),
                sub: b.get("SubState").cloned().unwrap_or_default(),
                description: b.get("Description").cloned().filter(|d| !d.is_empty()),
                since: unix_prop(b.get("ActiveEnterTimestamp")),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    #[test]
    fn cron_next_and_prev() {
        let tz = TimeZone::UTC;
        let c = Cron::parse("0 4 * * *").unwrap();
        assert_eq!(c.next_after(ts("2026-12-21T14:00:00Z"), &tz), Some(ts("2026-12-22T04:00:00Z")));
        assert_eq!(c.prev_at_or_before(ts("2026-12-21T14:00:00Z"), &tz), Some(ts("2026-12-21T04:00:00Z")));
        let c = Cron::parse("*/10 * * * *").unwrap();
        assert_eq!(c.next_after(ts("2026-12-21T14:41:30Z"), &tz), Some(ts("2026-12-21T14:50:00Z")));
        let c = Cron::parse("47 6 * * 7").unwrap();
        // 2026-12-21 é segunda-feira: o próximo domingo é dia 27.
        assert_eq!(c.next_after(ts("2026-12-21T14:00:00Z"), &tz), Some(ts("2026-12-27T06:47:00Z")));
        let c = Cron::parse("52 6 1 * *").unwrap();
        assert_eq!(c.next_after(ts("2026-12-21T14:00:00Z"), &tz), Some(ts("2027-01-01T06:52:00Z")));
        let c = Cron::parse("0 0 * * mon-fri").unwrap();
        assert_eq!(c.next_after(ts("2026-12-25T12:00:00Z"), &tz), Some(ts("2026-12-28T00:00:00Z")));
        assert!(Cron::parse("61 * * * *").is_none());
        assert!(Cron::parse("0 4 * *").is_none());
    }

    #[test]
    fn cron_words() {
        let d = |e: &str| Cron::parse(e).unwrap().describe();
        assert_eq!(d("0 4 * * *").as_deref(), Some("daily at 04:00"));
        assert_eq!(d("17 * * * *").as_deref(), Some("hourly at :17"));
        assert_eq!(d("*/5 * * * *").as_deref(), Some("every 5 min"));
        assert_eq!(d("47 6 * * 7").as_deref(), Some("Sun at 06:47"));
        assert_eq!(d("0 3 * * 1-5").as_deref(), Some("Mon–Fri at 03:00"));
        assert_eq!(d("52 6 1 * *").as_deref(), Some("monthly on day 1 at 06:52"));
        assert_eq!(d("@daily").as_deref(), Some("daily at 00:00"));
    }

    #[test]
    fn reads_crontabs() {
        let sys = "SHELL=/bin/sh\nPATH=/usr/bin\n# comment\n17 *\t* * *\troot\tcd / && run-parts --report /etc/cron.hourly\n0 4 * * * root /bin/bash /volume1/docker/_scripts/backup/backup.sh >> /var/log/backup-docker.log 2>&1\n@reboot root /x\n";
        let j = parse_crontab(sys, "/etc/crontab", None, false);
        assert_eq!(j.len(), 2);
        assert_eq!(j[0].0, "17 * * * *");
        assert!(j[0].3, "run-parts is a system job");
        assert_eq!(j[1].1, "root");
        assert_eq!(j[1].2, "/bin/bash /volume1/docker/_scripts/backup/backup.sh >> /var/log/backup-docker.log 2>&1");
        assert!(!j[1].3);
        assert_eq!(command_name(&j[1].2), "backup.sh");
        assert_eq!(command_name(&j[0].2), "cron.hourly (run-parts)");
        assert_eq!(command_name("test -e /run/systemd/system || SERVICE_MODE=1 /sbin/e2scrub_all -A -r"), "e2scrub_all");
        assert_eq!(command_name("[ -x /usr/lib/php/sessionclean ] && if [ ! -d /run/systemd/system ]; then /usr/lib/php/sessionclean; fi"), "sessionclean");
        assert_eq!(command_name("cd /opt/app && ./run.sh --quiet"), "run.sh");
        assert_eq!(redirect_path(&j[1].2).as_deref(), Some("/var/log/backup-docker.log"));
        let user = parse_crontab("MAILTO=\"\"\n*/15 * * * * /home/rodas/x.sh >/dev/null 2>&1\n", "/var/spool/cron/crontabs/rodas", Some("rodas"), false);
        assert_eq!(user.len(), 1);
        assert_eq!(user[0].1, "rodas");
        assert_eq!(redirect_path(&user[0].2), None);
    }

    #[test]
    fn crontab_from_container_command() {
        let cmd = "sh -c apk add --no-cache bash curl jq tzdata >/dev/null || exit 1; echo '0 5 * * * bash /scripts/gitea-mirrors.sh >/proc/1/fd/1 2>&1' >/etc/crontabs/root; exec crond -f -l 8";
        let j = crontab_in_command(cmd);
        assert_eq!(j, vec![("0 5 * * *".to_string(), "bash /scripts/gitea-mirrors.sh >/proc/1/fd/1 2>&1".to_string())]);
        assert_eq!(command_name(&j[0].1), "gitea-mirrors.sh");
        assert!(crontab_in_command("nginx -g daemon off;").is_empty());
    }

    #[test]
    fn systemd_bits() {
        let t = "Id=logrotate.timer\nTimersCalendar={ OnCalendar=*-*-* 00:00:00 ; next_elapse=@1797897600 }\nLastTriggerUSec=@1797812301\n\nId=systemd-tmpfiles-clean.timer\nTimersMonotonic={ OnUnitActiveUSec=1d ; next_elapse=4d }\nTimersMonotonic={ OnBootUSec=15min ; next_elapse=15min }\n";
        let b = show_blocks(t);
        assert_eq!(unix_prop(b["logrotate.timer"].get("LastTriggerUSec")), Some(1797812301));
        let s = timer_spec(b["logrotate.timer"].get("TimersCalendar"), None);
        assert_eq!(s, "OnCalendar=*-*-* 00:00:00");
        assert_eq!(describe_timer(&s).as_deref(), Some("daily at 00:00"));
        let s = timer_spec(None, b["systemd-tmpfiles-clean.timer"].get("TimersMonotonic"));
        assert_eq!(s, "OnUnitActiveSec=1d, OnBootSec=15min");
        assert_eq!(describe_timer(&s).as_deref(), Some("every 1d, 15min after boot"));
        assert_eq!(unix_prop(Some(&"Mon 2026-12-21 15:00:00 GMT".to_string())), None);
    }

    #[test]
    fn error_lines() {
        assert!(looks_failed("rsync error: some files could not be transferred"));
        assert!(looks_failed("level=error msg=\"x\""));
        assert!(looks_failed("Backup falhou"));
        assert!(!looks_failed("done, 0 errors"));
        assert!(!looks_failed("Session done Failed=0 Scanned=19 Updated=0"));
        assert!(!looks_failed("terror movies"));
        assert!(!looks_failed("time=2026-12-21T04:00:00Z level=warn msg=\"Failed to retrieve image info\" container=othrys-agent"));
        assert!(!looks_failed("level=info msg=\"Update session completed\" failed=0 notify=no scanned=13"));
        assert!(looks_failed("level=info msg=\"Update session completed\" failed=2 notify=no"));
        assert!(looks_failed("{\"level\":\"error\",\"msg\":\"x\"}"));
    }

    #[test]
    fn syslog_iso() {
        assert_eq!(syslog_time("2026-12-21T04:00:01.123456+00:00 nas CRON[123]: (root) CMD (x)"), Some(ts("2026-12-21T04:00:01.123456Z").as_second()));
        assert_eq!(cron_cmd("(root) CMD (/bin/bash /x.sh >> /var/log/y 2>&1)"), Some("/bin/bash /x.sh >> /var/log/y 2>&1"));
    }
}

#[cfg(test)]
mod live {
    /// `cargo test -p othrys-agent live_collect -- --ignored --nocapture` mostra o que este sistema tem.
    #[tokio::test]
    #[ignore]
    async fn live_collect() {
        std::env::set_var("OTHRYS_NSENTER", "false");
        let s = super::collect(None).await;
        println!("{}", serde_json::to_string_pretty(&s).unwrap());
        println!("{:?}", super::host_services(&["tailscaled".into(), "cron".into(), "ssh".into()]).await);
    }
}
