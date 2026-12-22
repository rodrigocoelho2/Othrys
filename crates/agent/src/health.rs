//! Saúde dos discos (smartctl, no próprio contentor, que é privileged e vê /dev) e
//! backups vigiados: a idade do ficheiro mais recente numa pasta (OTHRYS_BACKUP_CHECKS).

use std::{path::Path, time::UNIX_EPOCH};

use othrys_protocol::{BackupCheck, DiskHealth, Health};
use serde_json::Value;

/// `nome=caminho=horas;…`, ex.: `Docker data=/volume2/backup/docker=26`.
#[derive(Clone, Debug)]
pub struct Check {
    pub name: String,
    pub path: String,
    pub max_hours: u32,
}

pub fn parse_checks(raw: &str) -> Vec<Check> {
    raw.split(';')
        .filter_map(|part| {
            let mut it = part.split('=').map(str::trim);
            let name = it.next().filter(|s| !s.is_empty())?.to_string();
            let path = it.next().filter(|s| s.starts_with('/'))?.to_string();
            let max_hours = it.next().and_then(|h| h.parse().ok()).unwrap_or(26);
            Some(Check { name, path, max_hours })
        })
        .collect()
}

fn smartctl(args: &[&str]) -> Result<Value, String> {
    let out = std::process::Command::new("smartctl").args(args).output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "smartctl is not installed in the agent image".to_string()
        } else {
            e.to_string()
        }
    })?;
    // smartctl devolve um código com bits de aviso mesmo quando lê tudo: conta o JSON.
    serde_json::from_slice(&out.stdout).map_err(|e| format!("smartctl gave no JSON: {e}"))
}

fn attr(v: &Value, id: u64) -> Option<u64> {
    v["ata_smart_attributes"]["table"].as_array()?.iter().find(|a| a["id"].as_u64() == Some(id))?["raw"]["value"].as_u64()
}

fn asleep(v: &Value) -> bool {
    v["smartctl"]["messages"].as_array().is_some_and(|m| m.iter().any(|x| x["string"].as_str().is_some_and(|s| s.contains("STANDBY") || s.contains("SLEEP"))))
}

fn disk(name: &str, dtype: &str) -> DiskHealth {
    // -n standby: um disco do NAS que esteja parado não é acordado só para ler o SMART.
    let first = smartctl(&["-a", "-j", "-n", "standby", "-d", dtype, name]);
    if let Ok(v) = &first {
        if asleep(v) {
            return DiskHealth { device: name.trim_start_matches("/dev/").to_string(), error: Some("asleep: not woken up just to read SMART".into()), ..Default::default() };
        }
    }
    // Um disco SATA visto como "scsi" só responde a comandos SCSI: sem modelo, sem atributos SMART
    // e sem PASSED. Nesse caso tenta-se outra vez como SATA (SAT), que é o que os NAS e PCs têm.
    if dtype == "scsi" {
        let weak = first.as_ref().map_or(true, |v| v["smart_status"]["passed"].is_null() && v["ata_smart_attributes"].is_null());
        if weak {
            if let Ok(v) = smartctl(&["-a", "-j", "-n", "standby", "-d", "sat", name]) {
                if !v["model_name"].is_null() || !v["smart_status"]["passed"].is_null() {
                    return parse(&v, name, "sat");
                }
            }
        }
    }
    match first {
        Ok(v) => parse(&v, name, dtype),
        Err(e) => DiskHealth { device: name.trim_start_matches("/dev/").to_string(), error: Some(e), ..Default::default() },
    }
}

/// Disco virtual de uma VM (QEMU/VirtIO, VMware, Hyper-V): não tem SMART.
fn is_virtual(v: &Value, model: &str) -> bool {
    let m = format!("{} {} {}", model, v["scsi_vendor"].as_str().unwrap_or(""), v["scsi_product"].as_str().unwrap_or("")).to_lowercase();
    ["qemu", "virtio", "vmware", "virtual disk", "msft", "vbox"].iter().any(|x| m.contains(x))
}

fn parse(v: &Value, name: &str, dtype: &str) -> DiskHealth {
    let mut d = DiskHealth { device: name.trim_start_matches("/dev/").to_string(), ..Default::default() };
    if let Some(msgs) = v["smartctl"]["messages"].as_array() {
        if let Some(err) = msgs.iter().find(|m| m["severity"] == "error") {
            d.error = err["string"].as_str().map(str::to_string);
        }
    }
    d.model = v["model_name"]
        .as_str()
        .or(v["scsi_model_name"].as_str())
        .or(v["model_family"].as_str())
        .map(str::to_string)
        .or_else(|| {
            let vendor = v["scsi_vendor"].as_str().unwrap_or("").trim();
            let product = v["scsi_product"].as_str().unwrap_or("").trim();
            (!product.is_empty()).then(|| format!("{vendor} {product}").trim().to_string())
        })
        .unwrap_or_default()
        .trim()
        .to_string();
    d.serial = v["serial_number"].as_str().map(str::to_string);
    d.size_bytes = v["user_capacity"]["bytes"].as_u64().or(v["nvme_total_capacity"].as_u64()).unwrap_or(0);
    d.virtual_disk = is_virtual(v, &d.model);
    let nvme = v["device"]["type"] == "nvme" || dtype == "nvme";
    d.kind = if nvme {
        "nvme".into()
    } else if v["rotation_rate"].as_u64() == Some(0) {
        "ssd".into()
    } else {
        "hdd".into()
    };
    d.passed = v["smart_status"]["passed"].as_bool();
    // 0 °C quer dizer "não há sensor", não um disco gelado.
    d.temp_c = v["temperature"]["current"].as_f64().filter(|t| *t > 0.0).map(|t| t as f32);
    d.power_on_hours = v["power_on_time"]["hours"].as_u64();
    if nvme {
        let log = &v["nvme_smart_health_information_log"];
        d.percent_used = log["percentage_used"].as_u64().map(|p| p.min(255) as u8);
        d.media_errors = log["media_errors"].as_u64();
    } else {
        d.reallocated = attr(v, 5);
        d.pending = attr(v, 197);
        d.uncorrectable = attr(v, 198);
        // SSDs SATA: 231/233 "SSD life left" varia; 177 Wear_Leveling (Samsung) dá o que resta.
        if d.kind == "ssd" {
            if let Some(left) = v["ata_smart_attributes"]["table"].as_array().and_then(|t| {
                t.iter().find(|a| matches!(a["id"].as_u64(), Some(177 | 231 | 233))).and_then(|a| a["value"].as_u64())
            }) {
                d.percent_used = Some(100u64.saturating_sub(left).min(100) as u8);
            }
        }
    }
    d
}

pub fn smart() -> (Vec<DiskHealth>, Option<String>) {
    // --scan-open abre cada disco e diz o tipo certo (sat, nvme…); o --scan simples dá "scsi" a
    // todos os /dev/sd*, e aí os discos SATA não mostram nada.
    let scan = match smartctl(&["--scan-open", "-j"]).or_else(|_| smartctl(&["--scan", "-j"])) {
        Ok(v) => v,
        Err(e) => return (vec![], Some(e)),
    };
    let devices = scan["devices"].as_array().cloned().unwrap_or_default();
    let disks: Vec<DiskHealth> = devices
        .iter()
        .filter_map(|d| Some((d["name"].as_str()?.to_string(), d["type"].as_str().unwrap_or("auto").to_string())))
        .map(|(n, t)| disk(&n, &t))
        // Discos virtuais (VM) não têm SMART: ficam de fora em vez de aparecerem como "unknown".
        .filter(|d| !(d.passed.is_none() && d.power_on_hours.is_none() && d.virtual_disk))
        .collect();
    let note = if disks.is_empty() { Some("No disks with SMART here (a VM's virtual disks have none).".into()) } else { None };
    (disks, note)
}

fn walk(p: &Path, depth: u32, c: &mut BackupCheck, seen: &mut u64) {
    let Ok(rd) = std::fs::read_dir(p) else { return };
    for e in rd.flatten() {
        *seen += 1;
        if *seen > 200_000 {
            return;
        }
        let Ok(m) = e.metadata() else { continue };
        if m.is_dir() {
            if depth > 0 {
                walk(&e.path(), depth - 1, c, seen);
            }
        } else if m.is_file() {
            c.files += 1;
            c.bytes += m.len();
            if let Some(t) = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()) {
                let t = t.as_secs() as i64;
                if c.newest.is_none_or(|n| t > n) {
                    c.newest = Some(t);
                }
            }
        }
    }
}

pub fn backups(checks: &[Check]) -> Vec<BackupCheck> {
    checks
        .iter()
        .map(|k| {
            let mut c = BackupCheck { name: k.name.clone(), path: k.path.clone(), max_hours: k.max_hours, ..Default::default() };
            let real = crate::stacks::host_path(&k.path);
            if !real.is_dir() {
                c.error = Some("folder not found".into());
            } else {
                let mut seen = 0;
                walk(&real, 4, &mut c, &mut seen);
                if c.files == 0 {
                    c.error = Some("no files in the folder".into());
                }
            }
            c
        })
        .collect()
}

pub fn collect(checks: &[Check], disks: &(Vec<DiskHealth>, Option<String>)) -> Health {
    Health {
        ts: std::time::SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0),
        disks: disks.0.clone(),
        backups: backups(checks),
        note: disks.1.clone(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_ata_and_nvme() {
        let hdd: serde_json::Value = serde_json::from_str(r#"{"device":{"type":"sat"},"model_name":"WDC WD10EFRX","serial_number":"WD-1","user_capacity":{"bytes":1000204886016},"rotation_rate":5400,
            "smart_status":{"passed":true},"temperature":{"current":36},"power_on_time":{"hours":21480},
            "ata_smart_attributes":{"table":[{"id":5,"value":200,"raw":{"value":8}},{"id":197,"value":200,"raw":{"value":0}}]}}"#).unwrap();
        let d = super::parse(&hdd, "/dev/sda", "sat");
        assert_eq!((d.device.as_str(), d.kind.as_str(), d.passed, d.reallocated, d.pending, d.power_on_hours), ("sda", "hdd", Some(true), Some(8), Some(0), Some(21480)));
        let nvme: serde_json::Value = serde_json::from_str(r#"{"device":{"type":"nvme"},"model_name":"KINGSTON","smart_status":{"passed":true},"temperature":{"current":44},
            "nvme_smart_health_information_log":{"percentage_used":2,"media_errors":0}}"#).unwrap();
        let n = super::parse(&nvme, "/dev/nvme0", "nvme");
        assert_eq!((n.kind.as_str(), n.percent_used, n.media_errors, n.temp_c), ("nvme", Some(2), Some(0), Some(44.0)));
    }

    #[test]
    fn reads_scsi_and_spots_virtual_disks() {
        use super::parse;
        use serde_json::Value;
        let qemu: Value = serde_json::json!({"device": {"type": "scsi"}, "scsi_vendor": "QEMU", "scsi_product": "QEMU HARDDISK", "user_capacity": {"bytes": 137438953472u64}, "temperature": {"current": 0}});
        let d = parse(&qemu, "/dev/sda", "scsi");
        assert_eq!(d.model, "QEMU QEMU HARDDISK");
        assert!(d.virtual_disk);
        assert_eq!(d.temp_c, None);
        let real: Value = serde_json::json!({"device": {"type": "sat"}, "model_name": "WDC WD10EFRX-68FYTN0", "rotation_rate": 5400, "smart_status": {"passed": true}, "temperature": {"current": 34}, "power_on_time": {"hours": 1200}});
        let d = parse(&real, "/dev/sda", "sat");
        assert_eq!(d.model, "WDC WD10EFRX-68FYTN0");
        assert!(!d.virtual_disk);
        assert_eq!(d.kind, "hdd");
        assert_eq!(d.passed, Some(true));
    }

    #[test]
    fn parses_checks() {
        let c = super::parse_checks("Docker data=/volume2/backup/docker=26; bad ; Gitea=/volume1/gitea");
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].max_hours, 26);
        assert_eq!(c[1].path, "/volume1/gitea");
    }
}
