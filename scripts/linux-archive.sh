#!/usr/bin/env bash
# Packt das gebaute Linux-Programm für Updates im Benutzerordner und signiert es. Braucht dieselben Schlüssel wie `tauri build`.
# Aufruf: scripts/linux-archive.sh <version> [target/release]
set -euo pipefail
dir=${2:-target/release}; out="$dir/bundle/archiv"; mkdir -p "$out"
f="$out/TRM-Craft_$1_linux-x86_64.tar.gz"
tar --owner=0 --group=0 -C "$dir" -czf "$f" trm-craft
npx tauri signer sign -k "$TAURI_SIGNING_PRIVATE_KEY" -p "$TAURI_SIGNING_PRIVATE_KEY_PASSWORD" "$f" > /dev/null
test -s "$f.sig"
