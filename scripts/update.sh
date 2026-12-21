#!/usr/bin/env bash
# Atualiza o Othrys nos dois nós. Corre no Atlas, na pasta do repositório:
#   ./scripts/update.sh              # Atlas e NAS
#   ./scripts/update.sh --atlas-only
#   ./scripts/update.sh --nas-only
#
# O que faz: git pull, constrói as imagens no Atlas, envia a imagem do agente para o NAS
# por SSH (sem scp/SFTP, que o UGOS não tem), recria o agente lá e por fim recria o hub e o
# agente do Atlas. Este último passo corre à parte (setsid), por isso também funciona a partir
# do terminal do próprio Othrys, que cai quando o hub reinicia.
#
# Pede a password do NAS uma vez (SSH) e a do sudo no NAS. Com uma chave SSH
# (ssh-copy-id Rodas@192.168.1.179) só pede a do sudo.
set -euo pipefail
cd "$(dirname "$0")/.."

NAS="${OTHRYS_NAS_SSH:-Rodas@192.168.1.179}"
NAS_DIR="${OTHRYS_NAS_DIR:-/volume1/docker/stacks/othrys-agent}"
COMPOSE=(docker compose -f deploy/atlas/docker-compose.yml --env-file .env)
SSH=(ssh -o ControlMaster=auto -o "ControlPath=/tmp/othrys-ssh-%r@%h:%p" -o ControlPersist=120)
MODE="${1:-all}"

step() { printf '\n\033[1;36m==> %s\033[0m\n' "$*"; }

[[ -f .env ]] || { echo "No .env here: run this in the Othrys folder on Atlas (/opt/docker/apps/Othrys)." >&2; exit 1; }

step "Get the new version (git pull)"
git pull --ff-only

step "Build the images"
"${COMPOSE[@]}" build

if [[ "$MODE" != "--atlas-only" ]]; then
  step "Send the agent to the NAS ($NAS)"
  docker save othrys-agent:local | gzip | "${SSH[@]}" "$NAS" "cat > '$NAS_DIR/othrys-agent.tar.gz'"
  "${SSH[@]}" "$NAS" "cat > '$NAS_DIR/docker-compose.yml.new'" < deploy/prometheus-agent/stack/docker-compose.yml
  "${SSH[@]}" "$NAS" "cat > '$NAS_DIR/.othrys-update.sh'" <<'REMOTE'
set -e
cd "$(dirname "$0")"
touch stack.env
# Ficheiros antigos tinham o token no docker-compose.yml: passa-o para o stack.env.
if ! grep -q '^PROMETHEUS_AGENT_TOKEN=' stack.env; then
  tok=$(sed -n 's/^ *OTHRYS_AGENT_TOKEN: *//p' docker-compose.yml | tr -d "\"' " | head -n 1)
  case "$tok" in
    ''|'${'*) echo "PROMETHEUS_AGENT_TOKEN is missing in $(pwd)/stack.env" >&2; exit 1 ;;
  esac
  printf 'PROMETHEUS_AGENT_TOKEN=%s\n' "$tok" >> stack.env
fi
grep -q '^PROMETHEUS_DISKS=' stack.env || echo 'PROMETHEUS_DISKS=/volume1,/volume2' >> stack.env
old=$(sudo docker image inspect -f '{{.Id}}' othrys-agent:local 2>/dev/null || true)
sudo docker load -i othrys-agent.tar.gz
cp docker-compose.yml docker-compose.yml.bak 2>/dev/null || true
mv docker-compose.yml.new docker-compose.yml
sudo docker compose -p othrys-agent --env-file stack.env up -d
new=$(sudo docker image inspect -f '{{.Id}}' othrys-agent:local)
if [ -n "$old" ] && [ "$old" != "$new" ]; then sudo docker rmi "$old" >/dev/null 2>&1 || true; fi
rm -f othrys-agent.tar.gz .othrys-update.sh
echo "NAS agent updated."
REMOTE
  step "Restart the agent on the NAS (sudo asks for the NAS password)"
  "${SSH[@]}" -t "$NAS" "sh '$NAS_DIR/.othrys-update.sh'"
fi

if [[ "$MODE" != "--nas-only" ]]; then
  step "Restart Othrys on Atlas"
  log=/tmp/othrys-update.log
  setsid nohup "${COMPOSE[@]}" up -d > "$log" 2>&1 < /dev/null &
  pid=$!
  # Se correres isto no terminal do Othrys, a ligação cai aqui: o passo continua sozinho.
  while kill -0 "$pid" 2>/dev/null; do sleep 1; done
  cat "$log"
fi

step "Done"
