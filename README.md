# Othrys

O centro de controlo do homelab: os nós **prometheus** e **atlas** (os Titãs; o Othrys era a montanha deles) num só sítio — métricas em direto, contentores, serviços e o histórico do que aconteceu. Lê os serviços do Glance enquanto o Glance existir.

```
 Browser (SvelteKit)  ──SSE──►  othrys-hub  ◄──WebSocket── othrys-agent (prometheus)
                                  │ SQLite   ◄──WebSocket── othrys-agent (atlas, mais tarde)
                                  └─ login Discord (opcional)
```

| Peça | O quê |
|---|---|
| `crates/agent` | Rust. Corre em cada nó: CPU, RAM, discos, rede, temperatura e contentores (pelo `docker.sock`). Inicia, para e reinicia contentores quando o hub pede. **É o agente que liga ao hub**, por isso o nó não precisa de portas novas. |
| `crates/hub` | Rust (axum). Recebe os agentes, guarda o histórico em SQLite (7 dias), verifica os serviços a cada 30 s, serve a API e o frontend. |
| `crates/protocol` | As mensagens entre agente e hub, partilhadas pelos dois. |
| `web` | SvelteKit (SPA estática, servida pelo hub). |

## Fase 1 (esta versão)

- Visão geral: nós com CPU/RAM/discos/rede/uptime/temperatura em direto, serviços com estado, atividade.
- Página de cada nó: gráficos de 24 h e contentores por stack, com iniciar/parar/reiniciar.
- Serviços lidos do `glance.yml` (widgets `monitor`, `bookmarks` e outros com `title` + `url`, incluindo ficheiros `$include`) e do `config/services.yaml`.
- Atividade automática: contentores que param, arrancam ou são recriados pelo Watchtower, serviços que deixam de responder, nós que se desligam, ações feitas no Othrys.
- Sem login Discord configurado, tudo funciona em **modo só leitura**. Com login, só os IDs Discord da lista entram e podem mexer.

Fase 2: explorador de ficheiros por nó e terminal. Fase 3: paleta de comandos, backups, alertas no Discord, assistente com o LM Studio.

## Instalar no Prometheus

Tudo em `/volume1/docker/apps/Othrys`, como as outras apps.

```bash
cd /volume1/docker/apps
git clone https://github.com/rodrigocoelho2/Othrys.git
cd Othrys
cp .env.example .env
```

Gera um token para o agente (funciona no NAS sem instalar nada) e põe-no em `PROMETHEUS_AGENT_TOKEN` no `.env`:

```bash
head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n'; echo
```

No `.env`, confirma também:

- `GLANCE_CONFIG_DIR`: a pasta onde está o `glance.yml` do Glance (é montada só para leitura).
- `PROMETHEUS_DISKS`: os discos a mostrar. Cada um tem de estar montado no agente no `docker-compose.yml` (por omissão só `/volume1`).

Depois:

```bash
docker compose up -d --build
```

A primeira build compila o Rust e demora alguns minutos no NAS; as seguintes usam a cache e são bem mais rápidas. Abre **http://192.168.1.179:7780**.

Se a firewall do UGOS bloquear a porta, deixa a 7780 aberta só para a LAN (`192.168.1.0/24`) e para o Tailscale (`100.64.0.0/10`), como as outras portas de administração. Não a publiques no NPM/Cloudflare.

### Atualizar

```bash
cd /volume1/docker/apps/Othrys && git pull && docker compose up -d --build
```

### Ligar o login Discord (para as ações)

1. https://discord.com/developers/applications → New Application → OAuth2.
2. Redirect: `<OTHRYS_PUBLIC_URL>/auth/callback`. O Discord pode recusar `http://` fora de `localhost`; se recusar, serve o Othrys por HTTPS com o Tailscale (`tailscale serve --bg --https=7443 http://127.0.0.1:7780`) e usa `OTHRYS_PUBLIC_URL=https://prometheus.tail661c42.ts.net:7443`.
3. Preenche `DISCORD_CLIENT_ID`, `DISCORD_CLIENT_SECRET`, `OTHRYS_DISCORD_ALLOWED_IDS` (o teu ID de utilizador) e `OTHRYS_SESSION_SECRET` (gera como o token acima).
4. `docker compose up -d`.

Com o Discord ligado, ver também passa a exigir login.

## Quando o Atlas estiver pronto

O hub muda-se para o Atlas e o Prometheus fica só com o agente:

- no Atlas: `docker compose -f deploy/atlas/docker-compose.yml --env-file .env up -d --build`
- no Prometheus: para o stack atual e corre `deploy/prometheus-agent/docker-compose.yml` com `ATLAS_TAILSCALE_IP` no `.env`.

Copia a pasta `data/` para o Atlas para manter o histórico.

## Variáveis

**Hub:** `OTHRYS_AGENT_TOKENS` (`nó:token,…`, obrigatório), `OTHRYS_BIND` (`0.0.0.0:7780`), `OTHRYS_DATA` (`/data`), `OTHRYS_SERVICES`, `OTHRYS_GLANCE_CONFIG`, `OTHRYS_NODE_HOSTS` (`nó=ip,ip;nó=ip`), `OTHRYS_PUBLIC_URL`, `OTHRYS_RETENTION_DAYS` (7), `DISCORD_CLIENT_ID`, `DISCORD_CLIENT_SECRET`, `OTHRYS_DISCORD_ALLOWED_IDS`, `OTHRYS_SESSION_SECRET`.

**Agente:** `OTHRYS_NODE` (obrigatório), `OTHRYS_AGENT_TOKEN` (obrigatório), `OTHRYS_HUB_URL` (`ws://127.0.0.1:7780/agent/ws`), `OTHRYS_DISKS` (`/`), `OTHRYS_METRICS_SECONDS` (2), `OTHRYS_CONTAINERS_SECONDS` (10).

## Desenvolver

```bash
# hub (num terminal)
OTHRYS_AGENT_TOKENS=dev:$(openssl rand -hex 32) OTHRYS_WEB_DIR=web/build cargo run -p othrys-hub
# agente (noutro), com o mesmo token
OTHRYS_NODE=dev OTHRYS_AGENT_TOKEN=<token> cargo run -p othrys-agent
# frontend com hot reload em http://localhost:5173
cd web && npm install && npm run dev
```

`cargo test` corre os testes (incluindo o leitor do `glance.yml`).
