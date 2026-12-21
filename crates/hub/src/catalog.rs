//! Apps conhecidos: nome bonito, descrição e categoria por omissão para o quadro de serviços.
//! Tudo isto é só o ponto de partida: o que se editar na UI ganha.

pub struct Known {
    pub name: &'static str,
    pub desc: Option<&'static str>,
    pub category: &'static str,
    /// Porta interna preferida para abrir (ex.: o painel do NPM é a 81, não a 80).
    pub port: Option<u16>,
}

const fn k(name: &'static str, desc: &'static str, category: &'static str) -> Known {
    Known { name, desc: Some(desc), category, port: None }
}

/// Contentores auxiliares que não merecem um cartão (só os proxies do docker.sock).
/// Tudo o resto aparece; para esconder um contentor usa a label `othrys.hide: "true"`.
pub const NOISE: &[&str] = &["docker-proxy", "docker-socket-proxy", "socket-proxy"];

/// Contentores que correm uma vez e saem (não contam para o estado do app).
pub fn one_shot(name: &str) -> bool {
    ["-db-deploy", "-migrate", "-migrations", "-init", "-setup"].iter().any(|s| name.ends_with(s))
}

pub fn lookup(key: &str) -> Option<Known> {
    let key = key.to_lowercase();
    Some(match key.as_str() {
        // Os teus apps
        "kardia" => k("Kardia", "Health & recovery", "apps"),
        "obol" => k("Obol", "Investments", "apps"),
        "ledger" => k("Ledger", "Personal finance", "apps"),
        "ludex" => k("Ludex", "Game library", "apps"),
        "collectbl" => k("Collectbl", "Collection & prices", "apps"),
        "tabula" => k("Tabula", "Board games", "apps"),
        "milo" => k("Milo", "Diet & training", "apps"),
        "portfolio" => k("Portfolio", "rodrigocoelho.dev", "apps"),
        "holo" => k("Holo", "TCG stock", "apps"),
        "dexo" | "livingdex" | "living-dex" => k("Dexo", "Living Dex", "apps"),
        "hearthstack" => k("Hearthstack", "Hearthstack site", "apps"),
        "othrys" => k("Othrys", "Homelab control", "apps"),
        // Media
        "jellyfin" => k("Jellyfin", "Movies & shows", "media"),
        "seerr" | "jellyseerr" | "overseerr" => k("Seerr", "Requests", "media"),
        "plex" => k("Plex", "Movies & shows", "media"),
        "navidrome" => k("Navidrome", "Music", "media"),
        "immich" => k("Immich", "Photos", "media"),
        // Automation
        "sonarr" => k("Sonarr", "TV shows", "automation"),
        "radarr" => k("Radarr", "Movies", "automation"),
        "lidarr" => k("Lidarr", "Music", "automation"),
        "readarr" => k("Readarr", "Books", "automation"),
        "bazarr" => k("Bazarr", "Subtitles", "automation"),
        "prowlarr" => k("Prowlarr", "Indexers", "automation"),
        "qbittorrent" | "qbittorrent-nox" => k("qBittorrent", "Downloads", "automation"),
        "flaresolverr" => k("Flaresolverr", "Cloudflare solver", "automation"),
        // Infrastructure
        "nginx-proxy-manager" => Known { name: "Nginx Proxy Manager", desc: Some("Reverse proxy"), category: "infrastructure", port: Some(81) },
        "cloudflared" => k("Cloudflared", "Public tunnel", "infrastructure"),
        "crowdsec" => k("CrowdSec", "Intrusion detection", "infrastructure"),
        "portainer_agent" | "portainer-agent" => Known { name: "Portainer Agent", desc: Some("Linked to the main Portainer"), category: "infrastructure", port: None },
        "portainer" | "portainer-ce" => Known { name: "Portainer", desc: Some("Containers"), category: "infrastructure", port: Some(9000) },
        "shared-sql" | "mssql" | "sql-server" => Known { name: "SQL Server", desc: None, category: "infrastructure", port: None },
        "watchtower" => k("Watchtower", "Auto updates", "infrastructure"),
        "portainer_agent" | "portainer-agent" => k("Portainer agent", "Agent for Portainer", "infrastructure"),
        "othrys-agent" => k("Othrys agent", "Node agent", "infrastructure"),
        "docker-state" => k("docker-state", "Container states for Glance", "infrastructure"),
        "pihole" | "pi-hole" => k("Pi-hole", "DNS filter", "infrastructure"),
        // Secrets & code
        "vaultwarden" => k("Vaultwarden", "Passwords", "secrets & code"),
        "gitea" => k("Gitea", "Git", "secrets & code"),
        "gitea-mirror" => k("Gitea mirror", "Mirrors at 05:00", "secrets & code"),
        // Tools
        "termix" => k("Termix", "Web terminal", "tools"),
        "guacd" => k("guacd", "Remote desktop for Termix", "tools"),
        "glance" => k("Glance", "Dashboard", "tools"),
        // Monitoring (LGTM)
        "grafana" => k("Grafana", "Dashboards", "monitoring"),
        "loki" => k("Loki", "Logs", "monitoring"),
        "mimir" => k("Mimir", "Metrics", "monitoring"),
        "tempo" => k("Tempo", "Traces", "monitoring"),
        "alloy" => k("Alloy", "Collector (logs + metrics)", "monitoring"),
        "node-exporter" => k("Node exporter", "Host metrics", "monitoring"),
        "cadvisor" => k("cAdvisor", "Container metrics", "monitoring"),
        "promtail" => k("Promtail", "Log shipper", "monitoring"),
        "otel-collector" => k("OTel Collector", "Telemetry", "monitoring"),
        "vert" => k("VERT", "File converter", "tools"),
        "stirling-pdf" => k("Stirling-PDF", "PDF toolbox", "tools"),
        "homepage" => k("Homepage", "Old dashboard", "tools"),
        "homarr" => k("Homarr", "Dashboard", "tools"),
        "it-tools" => k("IT Tools", "Dev utilities", "tools"),
        "home-assistant" | "homeassistant" => k("Home Assistant", "Smart home", "tools"),
        "go2rtc" => k("go2rtc", "Cameras", "tools"),
        // Games
        "minecraft" | "minecraft-server" => k("Minecraft", "Survival", "games"),
        "romm" => k("RomM", "ROM library", "games"),
        "playit" => k("Playit", "Minecraft tunnel", "games"),
        // System
        "tailscale" => k("Tailscale", "Private access", "system"),
        _ => return None,
    })
}
