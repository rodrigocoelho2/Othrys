#!/bin/sh
# Puts homelab-diagram (MIT, https://github.com/Goblinmine/homelab-diagram) in a folder, ready to be
# shown by Cronos on /diagram/: the released web build plus web/diagram/cronos.{js,css}.
# Usage: scripts/diagram.sh <output folder> [folder with cronos.js and cronos.css]
set -eu
VERSION=0.6.1
SHA256=64afcabb55ea82501814c0c79bc515ee60feea856c57b03f2991be8ddaf1b46a
OUT=$1
OURS=${2:-$(dirname "$0")/../web/diagram}
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
wget -q -O "$TMP/web.zip" "https://github.com/Goblinmine/homelab-diagram/releases/download/v$VERSION/homelab-diagram-v$VERSION-web.zip"
echo "$SHA256  $TMP/web.zip" | sha256sum -c - >/dev/null
unzip -q "$TMP/web.zip" -d "$TMP"
D=$TMP/homelab-diagram
cp "$OURS/cronos.js" "$OURS/cronos.css" "$D/"

sed -i -e 's#<base href="/" />#<base href="/diagram/" />#' \
	-e 's#<link rel="stylesheet" href="css/app.css" />#&<link rel="stylesheet" href="cronos.css" /><script src="cronos.js"></script>#' "$D/index.html"
# Reading and saving go through Cronos; cronos.js also gets the drawing's position.
sed -i -e "s#^export async function idbGet(key) {#&\n  if (key === 'autosave') return window.cronos.load();#" \
	-e "s#^export async function idbSet(key, value) {#&\n  if (key === 'autosave') return window.cronos.save(value);#" "$D/js/editor.js"
echo "window.cronos.bind({ get: () => ({ ...view }), set: v => { view = v; apply(); reportView(); }, el: () => svg });" >> "$D/js/editor.js"
for want in 'base href="/diagram/"' 'src="cronos.js"'; do grep -q "$want" "$D/index.html" || { echo "index.html changed: $want" >&2; exit 1; }; done
[ "$(grep -c 'window.cronos' "$D/js/editor.js")" = 3 ] || { echo "editor.js changed" >&2; exit 1; }

# Browsers only ask for brotli over https; the compressed copies of the changed files are out of date.
find "$D" -name '*.br' -exec rm {} +
rm -f "$D/index.html.gz" "$D/js/editor.js.gz" "$D/404.html" "$D/README.txt" "$D/.nojekyll"
rm -rf "$OUT"
mkdir -p "$(dirname "$OUT")"
mv "$D" "$OUT"
