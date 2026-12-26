# Cronos

> Formerly Othrys. Only the name and logo changed: the repository, containers (`othrys-hub`, `othrys-agent`), folders, labels and `OTHRYS_*` variables keep the old name.

Control centre for the homelab: the **prometheus** and **atlas** nodes (Titans; Cronos was their king) in one place — live metrics, containers, services, files, terminals and a log of what happened. It reads services from Glance for as long as Glance is around.

```
 Browser (SvelteKit) ──SSE / WebSocket──► othrys-hub ◄──WebSocket── othrys-agent (prometheus)
                                           │ SQLite   ◄──WebSocket── othrys-agent (atlas, same node as the hub)
                                           └ Discord sign-in
```

| Part | What |
|---|---|
| `crates/agent` | Rust. Runs on each node: CPU, RAM, disks, network, temperature, containers (via `docker.sock`), container actions, file browser and terminals. **The agent dials the hub**, so nodes need no new open ports. |
| `crates/hub` | Rust (axum). Receives the agents, keeps 7 days of history in SQLite, checks services every 30 s, serves the API and the frontend, relays terminals. |
| `crates/protocol` | Messages between agent and hub, shared by both. |
| `web` | SvelteKit SPA, served by the hub. |

## Features

- **Overview** — nodes with live CPU/RAM/disks/network/uptime/temperature, services with status, links, activity.
- **Node page** — 24 h charts, one bar per volume (`OTHRYS_DISKS`, read from the node itself through `/proc/1/root`, no extra mounts), a scrollable container table with icon buttons (logs, restart, stop, start, console; stop and restart ask for a second click), and at the bottom a shell panel with a tab per node and live logs of the container you pick (with a regex filter, warnings and errors highlighted).
- **Stacks** — every docker compose project on the nodes, found from the containers' labels. Open one to edit its compose file (YAML is checked before saving, the old file is kept as `.bak`) and run `pull`, `up -d`, `restart`, `stop` or `down` with the output live. The agent reads the files through `/proc/1/root` and runs the node's own `docker compose` with `nsenter`, so nothing extra is mounted. Portainer stacks (`/data/compose/N`) are found through Portainer's data mount. Cronos's own stack is refused (use the update script).
- **Proxmox** — with `OTHRYS_PROXMOX_URL` and `OTHRYS_PROXMOX_TOKEN` the hub reads the host (CPU, RAM, storages), its VMs and LXCs (start, shutdown, reboot), the newest backup of each guest and the last backup runs. Token: in Proxmox, Datacenter → Permissions → API Tokens → Add (user `root@pam`, ID `othrys`, privilege separation on), then Permissions → Add → API Token Permission: path `/`, role `PVEAuditor`, and path `/vms`, role `PVEVMUser`. The value is `root@pam!othrys=<secret>`. Proxmox's own certificate is accepted without checking (LAN only; `OTHRYS_PROXMOX_INSECURE=false` to check it).
- **Disks & backups** — SMART from `smartctl` in the agent (every 6 h; temperature, hours, reallocated/pending sectors, SSD wear), the disks the Proxmox API reports, folders to watch (`OTHRYS_BACKUP_CHECKS=name=folder=hours;…`, the newest file must be younger) and Proxmox backups older than `OTHRYS_BACKUP_MAX_HOURS` (26). Problems show at the top of the Overview and in Activity when they start and end.
- **Schedules** — every scheduled job on each node, read every 5 min: cron (`/etc/crontab`, `/etc/cron.d`, users' crontabs), systemd timers, containers with their own schedule (Watchtower, `crond` inside a container, or a `othrys.schedule` label) and Proxmox backup jobs (Datacenter → Backup; the token needs Sys.Audit on `/`). Next and last run, status (a timer's exit code; for cron, whether it ran when due and the end of the log it writes to), and the OS's own jobs folded away. A failed job, or one of yours that didn't run, shows as a problem.
- **Map** — the homelab as a [homelab-diagram](https://github.com/Goblinmine/homelab-diagram) file (`.homelab.json`), in two views. *Diagram* is that project's own editor (MIT, a pinned release fetched and checked by `scripts/diagram.sh` when the image is built, served on `/diagram/`): drag to move, wheel or pinch to zoom, click a name to open that machine or app. *Edit* shows its tools, and changes save to Cronos by themselves; two tabs can't overwrite each other. *Live* is a simpler drawing with what is up, temperature, containers and disks right now. Wi-Fi, the public path, backups and other flows have their own colour and can be turned off. The file is kept in `data/map.homelab.json` (the previous day's in `.bak`), never in this repository. Only private and Tailscale addresses are checked.
- **Media** — what was asked for, what is downloading, what is stuck and what is ready, from Seerr, Sonarr, Radarr, Lidarr, Prowlarr, qBittorrent, Bazarr and Jellyfin. The hub finds each app's address on the board and its API key in the app's own config file, through the agent (the folder has to be under `OTHRYS_FILE_ROOTS`). Keys stay in the hub's memory: they are not saved, logged or sent to the browser. The apps are only asked while the page is open. *Try another*, *Remove* and *Search now* need sign-in. `OTHRYS_JELLYFIN_KEY` is optional and adds how many people are watching.
- **System services on the board** — apps installed on the node itself rather than in a container (e.g. `tailscaled`) get a card that follows the systemd unit (`OTHRYS_HOST_SERVICES`, default `tailscaled`).
- **Phone** — below 760 px a tab bar replaces the sidebar. Cronos can be added to the home screen; to install it as a full app (service worker) it needs https, e.g. `sudo tailscale serve --bg --https=8443 http://localhost:7780` on Atlas, then add `https://atlas.<tailnet>.ts.net:8443` to `OTHRYS_PUBLIC_URL` (after the LAN one) and `https://atlas.<tailnet>.ts.net:8443/auth/callback` as a redirect in the Discord app.
- **Files** — browse the folders in `OTHRYS_FILE_ROOTS` (e.g. `/volume1/docker`), edit text files (Ctrl+S), upload, download, create, rename, delete. Paths are resolved on the agent and anything outside those folders is refused (symlinks and `..` included). Saved files keep their owner and permissions; new files get the owner of their folder.
- **Terminal** — a shell on the node (the agent enters the host with `nsenter` and runs `su - Rodas`) or a console inside any container (`docker exec`), in tabs.
- **Services board** — one card per app, grouped in sections (Websites, Apps, Media, Automation, Infrastructure, Secrets & Code, Tools, Games, System). Every container shows up on its own, and containers of the same stack with the stack's name as prefix become one app (`kardia-website` + `kardia-webapi` + `kardia-db-deploy` = Kardia). Each card shows the container state (running, stopped, not deployed) and whether its page answers. Cards are stored in Cronos and edited in the app (Overview → Services → **Edit**): name, description, section, icon, URL, or hide. Labels `othrys.name`, `othrys.url`, `othrys.icon`, `othrys.group`, `othrys.description`, `othrys.hide` (or the same `glance.*` labels) set the starting values.
- **Icons** like Glance: `di:` [dashboard-icons](https://github.com/homarr-labs/dashboard-icons), `sh:` [selfh.st](https://selfh.st/icons/), `si:` simple-icons, `mdi:` Material Design icons, or an image URL. Without one, Cronos guesses from the container image and name. Icons are downloaded once and kept in `data/icons`.
- **Your own icons** live in `data/icons-custom`. A file named after the app (`kardia.svg`) is used for it automatically; you can also upload one in the service form. With `OTHRYS_GLANCE_URL` set, the hub copies on start every `/assets/...` icon that `glance.yml` uses (only the missing ones).
- **Apps that are not deployed** — a card can follow a stack or container name even when nothing is running (the **Containers** field in the form), so it shows as *not deployed* until the container exists. Holo, Dexo, Hearthstack, VERT, Stirling-PDF, Homepage and a Proxmox link are added once on Atlas.
- **No dependency on Glance.** On first start, if `OTHRYS_GLANCE_CONFIG` points at a `glance.yml`, its bookmarks and monitor sites are imported once into Cronos. After that Glance is never read again, so you can turn it off.
- **Activity** — containers stopping, starting or being recreated by Watchtower, services going down, nodes disconnecting, and everything done in Cronos (actions, saved/deleted files, opened terminals).
- **Access** — without Discord sign-in Cronos is read-only (no files, no terminal). With it, only the Discord users in `OTHRYS_DISCORD_ALLOWED_IDS` get in. Keep port 7780 on the LAN and Tailscale only.

## Install on Prometheus

```bash
cd /volume1/docker/apps
git clone https://github.com/rodrigocoelho2/Othrys.git
cd Othrys
cp .env.example .env
TOKEN=$(head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n')
sed -i "s/^PROMETHEUS_AGENT_TOKEN=.*/PROMETHEUS_AGENT_TOKEN=$TOKEN/" .env
docker compose up -d --build
```

Check `PROMETHEUS_FILE_ROOTS` in `.env` (and `GLANCE_CONFIG_DIR` if you want your Glance bookmarks imported once), then open **http://192.168.1.179:7780**. The first build compiles Rust and takes a few minutes on the NAS; later builds use the cache.

### Discord sign-in (reusing your other apps' Discord application)

```bash
sh scripts/discord-from-app.sh ../Kardia/.env <your-discord-username>
docker compose up -d
```

The script copies `DISCORD_CLIENT_ID` / `DISCORD_CLIENT_SECRET` from that app, creates `OTHRYS_SESSION_SECRET` and prints the redirect to add to the same Discord application (`<OTHRYS_PUBLIC_URL>/auth/callback`). If the portal won't take an `http://` address, serve Cronos over HTTPS with Tailscale (`tailscale serve --bg --https=7443 http://127.0.0.1:7780`), set `OTHRYS_PUBLIC_URL=https://prometheus.tail661c42.ts.net:7443` and use that redirect instead.

If a sign-in is refused, the page shows the Discord user ID to put in `OTHRYS_DISCORD_ALLOWED_IDS`.

### Update

```bash
cd /volume1/docker/apps/Othrys && git pull && docker compose up -d --build
```

## Deployment (since 2026-12-18)

The hub runs on **Atlas** (192.168.1.191) with its own agent; **Prometheus** keeps only the agent, which dials the hub over the LAN.

**Update both nodes with one command**, on Atlas in `/opt/docker/apps/Othrys`:

```bash
./scripts/update.sh              # git pull, build, NAS agent, then Atlas
./scripts/update.sh --atlas-only # or --nas-only
```

It builds both images on Atlas, sends the agent image and `deploy/prometheus-agent/stack/docker-compose.yml` to `/volume1/docker/stacks/othrys-agent` over plain SSH (UGOS has no SFTP), recreates the agent there with `sudo docker compose -p othrys-agent --env-file stack.env up -d`, and last recreates the Atlas containers in a detached process, so it also works from Cronos's own terminal. It asks for the NAS password once (SSH) and for sudo on the NAS; with `ssh-copy-id Rodas@192.168.1.179` only for sudo. `OTHRYS_NAS_SSH` and `OTHRYS_NAS_DIR` change the target.

By hand:

- Atlas (`/opt/docker/apps/Othrys`): `docker compose -f deploy/atlas/docker-compose.yml --env-file .env up -d --build`
- Prometheus: the image `othrys-agent:local` built on Atlas, `docker save | ssh … docker load`, then `sudo docker compose -p othrys-agent --env-file stack.env up -d` in `/volume1/docker/stacks/othrys-agent`.
- `.env` holds `ATLAS_AGENT_TOKEN` and `PROMETHEUS_AGENT_TOKEN`; `OTHRYS_AGENT_TOKENS` lists both.
- The Discord redirect is `http://192.168.1.191:7780/auth/callback`.

## Finding your way

- **Cmd+K** (Ctrl+K) from any page: `restart jellyfin`, `logs kardia`, `open grafana`, a page, a stack or a link. Restart and stop ask for a second Enter.
- The **⋯** on a card restarts, stops, opens the logs or the stack, and adds the app to the **favourites** at the top. An app that runs on both nodes is one card with two dots.
- Cards only speak up when something is wrong: unhealthy, restarting, crashed (an exit code other than a normal stop) or not answering. What you turned off sits dimmed at the end of its section. Jobs that run once and finish, like `*-db-deploy`, don't count as stopped.
- **CPU temperature of a VM** comes from its Proxmox host, if node-exporter runs there (see `OTHRYS_PROXMOX_EXPORTER`).

## Settings

**Hub:** `OTHRYS_AGENT_TOKENS` (`node:token,…`, required), `OTHRYS_BIND` (`0.0.0.0:7780`), `OTHRYS_DATA` (`/data`), `OTHRYS_GLANCE_CONFIG` (one-time import), `OTHRYS_GLANCE_URL` (copies Glance's own icons), `OTHRYS_NODE_HOSTS` (`node=ip,ip;node=ip`), `OTHRYS_PUBLIC_URL` (comma separated, main first), `OTHRYS_PROXMOX_URL`, `OTHRYS_PROXMOX_TOKEN`, `OTHRYS_PROXMOX_INSECURE` (true), `OTHRYS_PROXMOX_EXPORTER` (node-exporter on the Proxmox host, for its CPU temperature; default `http://<proxmox host>:9100/metrics`, `off` to disable), `OTHRYS_BACKUP_MAX_HOURS` (26), `OTHRYS_JELLYFIN_KEY` (optional), `OTHRYS_RETENTION_DAYS` (7), `DISCORD_CLIENT_ID`, `DISCORD_CLIENT_SECRET`, `OTHRYS_DISCORD_ALLOWED_IDS` (usernames or IDs), `OTHRYS_SESSION_SECRET`.

**Agent:** `OTHRYS_NODE`, `OTHRYS_AGENT_TOKEN` (both required), `OTHRYS_HUB_URL` (`ws://127.0.0.1:7780/agent/ws`), `OTHRYS_DISKS` (`/`), `OTHRYS_FILE_ROOTS` (empty = no file browser), `OTHRYS_TERMINAL` (`true`), `OTHRYS_SHELL_USER` (empty = root), `OTHRYS_SHELL_CMD` (overrides the node shell command), `OTHRYS_STACKS` (true), `OTHRYS_SMART` (true), `OTHRYS_BACKUP_CHECKS`, `OTHRYS_SCHEDULES` (true), `OTHRYS_HOST_SERVICES` (`tailscaled`; comma-separated systemd units, `none` to turn off), `OTHRYS_NSENTER` (true; false when the agent runs on the node itself), `OTHRYS_METRICS_SECONDS` (2), `OTHRYS_CONTAINERS_SECONDS` (10).

The node terminal needs the agent container to run with `pid: host` and `privileged: true` (already in the compose files). With `docker.sock` mounted the agent is root-equivalent on the node anyway; this does not add to that, but it is why Cronos must never be exposed outside the LAN/Tailscale.

## Develop

```bash
OTHRYS_AGENT_TOKENS=dev:$(openssl rand -hex 32) OTHRYS_WEB_DIR=web/build cargo run -p othrys-hub
OTHRYS_NODE=dev OTHRYS_AGENT_TOKEN=<same token> OTHRYS_FILE_ROOTS=$PWD OTHRYS_SHELL_CMD="bash -l" cargo run -p othrys-agent
scripts/diagram.sh web/static/diagram   # once, for Map → Diagram
cd web && npm install && npm run dev   # http://localhost:5173
```

`cargo test` runs the tests (Glance import, icon guesses, file browser sandbox).
