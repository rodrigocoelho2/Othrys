#!/bin/sh
# Reuse the Discord application of one of your other apps (Kardia, Obol, ...) for Othrys.
# Copies DISCORD_CLIENT_ID and DISCORD_CLIENT_SECRET from that app's .env into Othrys' .env,
# creates OTHRYS_SESSION_SECRET if it is missing, and optionally sets who may sign in.
#
# Usage (from the Othrys folder):
#   sh scripts/discord-from-app.sh                       # uses ../Kardia/.env
#   sh scripts/discord-from-app.sh ../Obol/.env rodas    # another app, and your Discord username
set -e

if [ -n "$1" ]; then
  SRC="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
fi
cd "$(dirname "$0")/.."
SRC="${SRC:-$(cd .. && pwd)/Kardia/.env}"

[ -f "$SRC" ] || { echo "Not found: $SRC (pass the path to another app's .env)"; exit 1; }
[ -f .env ] || cp .env.example .env

val() { grep -E "^$1=" "$SRC" | tail -n 1 | cut -d= -f2- | tr -d '"\r'; }
set_var() {
  if grep -qE "^$1=" .env; then sed -i "s|^$1=.*|$1=$2|" .env; else echo "$1=$2" >> .env; fi
}

ID=$(val DISCORD_CLIENT_ID)
SECRET=$(val DISCORD_CLIENT_SECRET)
if [ -z "$ID" ] || [ -z "$SECRET" ]; then
  echo "DISCORD_CLIENT_ID / DISCORD_CLIENT_SECRET are empty in $SRC"
  exit 1
fi

set_var DISCORD_CLIENT_ID "$ID"
set_var DISCORD_CLIENT_SECRET "$SECRET"
grep -qE '^OTHRYS_SESSION_SECRET=.{32,}' .env || set_var OTHRYS_SESSION_SECRET "$(head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n')"
[ -n "$2" ] && set_var OTHRYS_DISCORD_ALLOWED_IDS "$2"

URL=$(grep -E '^OTHRYS_PUBLIC_URL=' .env | cut -d= -f2-)
URL=${URL:-http://192.168.1.179:7780}
echo "Copied the Discord app from $SRC."
echo "Now add this redirect to that application (Discord Developer Portal -> OAuth2 -> Redirects):"
echo "  $URL/auth/callback"
grep -qE '^OTHRYS_DISCORD_ALLOWED_IDS=.+' .env || echo "Then set OTHRYS_DISCORD_ALLOWED_IDS in .env to your Discord username or user ID."
echo "Finally: docker compose up -d"
