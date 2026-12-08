#!/bin/sh
# scripts/site.sh <dir> <site>: the Web IDE of the release archive in <dir>,
# checked against its SHA256SUMS, as a static site in <site>.
set -eu
site=$2
test ! -e "$site"
cd "$1"
zip=$(ls kaitai-rs-*-web.zip)
test -f "$zip" # exactly one
grep -F "  $zip" SHA256SUMS | sha256sum -c -
cd "$OLDPWD"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
unzip -q "$1/$zip" -d "$tmp"
mv "$tmp/${zip%.zip}" "$site"
for f in index.html app.js agents.js worker.js sw.js manifest.webmanifest img/icon.svg img/icon-192.png img/icon-512.png kaitai_wasm.wasm kaitai_wasm.wasm.gz LICENSE-MIT LICENSE-APACHE THIRD-PARTY.txt fonts/OFL.txt img/landscape.png \
  fonts/jetbrains-mono-latin-400-normal.woff2 fonts/jetbrains-mono-latin-700-normal.woff2; do
  test -s "$site/$f" || { echo "$f is missing" >&2; exit 1; }
done
