use std::time::Instant;

use othrys_protocol::{Disk, Metrics, NodeInfo, PROTOCOL_VERSION};
use sysinfo::{Components, Networks, System};

pub fn node_info(node: &str, file_roots: Vec<String>, terminal: bool) -> NodeInfo {
    let mut sys = System::new().ok();
    if let Some(s) = sys.as_mut() {
        s.refresh_cpu_all();
    }
    let cpus = sys.as_ref().map(|s| s.cpus()).unwrap_or(&[]);
    NodeInfo {
        node: node.to_string(),
        protocol: PROTOCOL_VERSION,
        agent_version: env!("CARGO_PKG_VERSION").to_string(),
        hostname: System::host_name().unwrap_or_default(),
        os: System::long_os_version().unwrap_or_default(),
        kernel: System::kernel_version().unwrap_or_default(),
        cpu_model: cpus.first().map(|c| c.brand().trim().to_string()).unwrap_or_default(),
        cpu_cores: cpus.len(),
        file_roots,
        terminal,
        stacks: false,
    }
}

pub struct Collector {
    sys: System,
    networks: Networks,
    components: Components,
    disks: Vec<String>,
    last_net: Instant,
}

/// Interfaces virtuais que não contam para o tráfego do nó.
fn is_virtual(name: &str) -> bool {
    ["lo", "veth", "docker", "br-", "tailscale", "virbr", "cni", "flannel"]
        .iter()
        .any(|p| name.starts_with(p))
}

impl Collector {
    pub fn new(disks: Vec<String>) -> anyhow::Result<Self> {
        let mut sys = System::new()?;
        sys.refresh_cpu_usage();
        Ok(Self {
            sys,
            networks: Networks::new_with_refreshed_list()?,
            // Sem sensores (ex.: dentro de algumas VMs) não é erro: fica sem temperatura.
            components: Components::new_with_refreshed_list().or_else(|_| Components::new())?,
            disks,
            last_net: Instant::now(),
        })
    }

    pub fn sample(&mut self) -> Metrics {
        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();

        self.networks.refresh(true);
        let secs = self.last_net.elapsed().as_secs_f64().max(0.001);
        self.last_net = Instant::now();
        let (mut rx, mut tx) = (0u64, 0u64);
        for (name, data) in self.networks.iter() {
            if !is_virtual(&name.to_string_lossy()) {
                rx += data.received();
                tx += data.transmitted();
            }
        }

        self.components.refresh(true);
        let temp_c = cpu_temp(&self.components);

        let load = System::load_average().unwrap_or_default();
        Metrics {
            ts: unix_now(),
            cpu_pct: self.sys.global_cpu_usage(),
            mem_used: self.sys.used_memory(),
            mem_total: self.sys.total_memory(),
            swap_used: self.sys.used_swap(),
            swap_total: self.sys.total_swap(),
            load: [load.one, load.five, load.fifteen],
            uptime_s: System::uptime().unwrap_or(0),
            temp_c,
            net_rx_bps: (rx as f64 / secs) as u64,
            net_tx_bps: (tx as f64 / secs) as u64,
            disks: self.disks.iter().filter_map(|p| disk_usage(p)).collect(),
        }
    }
}

/// Temperatura do CPU: prefere sensores de pacote/CPU; senão o máximo de todos.
fn cpu_temp(components: &Components) -> Option<f32> {
    let temps: Vec<(String, f32)> = components
        .iter()
        .filter_map(|c| c.temperature().filter(|t| t.is_finite() && *t > 0.0).map(|t| (c.label().to_lowercase(), t)))
        .collect();
    let preferred = temps
        .iter()
        .filter(|(l, _)| ["package", "coretemp", "k10temp", "tctl", "cpu", "x86_pkg"].iter().any(|k| l.contains(k)))
        .map(|(_, t)| *t)
        .fold(None, |a: Option<f32>, t| Some(a.map_or(t, |a| a.max(t))));
    preferred.or_else(|| temps.iter().map(|(_, t)| *t).fold(None, |a: Option<f32>, t| Some(a.map_or(t, |a| a.max(t)))))
}

/// Ocupação de um caminho montado (statvfs), ex.: /volume1. Com `pid: host` o agente vê o disco
/// do próprio nó por /proc/1/root, por isso não é preciso montar cada volume no contentor.
fn disk_usage(path: &str) -> Option<Disk> {
    let host = format!("/proc/1/root{}", if path.starts_with('/') { path.to_string() } else { format!("/{path}") });
    let real = if std::path::Path::new(&host).is_dir() { host } else { path.to_string() };
    let c = std::ffi::CString::new(real).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    let frsize = s.f_frsize as u64;
    let total = s.f_blocks as u64 * frsize;
    let free = s.f_bfree as u64 * frsize;
    Some(Disk { path: path.to_string(), used: total.saturating_sub(free), total })
}

pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
