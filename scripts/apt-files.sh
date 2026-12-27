#!/usr/bin/env bash
# Legt Schlüssel und Quelle für apt so ab, dass das .deb sie mitbringt: Danach kommen neue Versionen mit der normalen
# Systemaktualisierung. Gibt die Tauri-Konfiguration dafür aus. Aufruf: apt-files.sh <zielordner> <schlüssel-id>
set -euo pipefail
mkdir -p "$1"; dir=$(cd "$1" && pwd)
gpg --batch --yes --export "$2" > "$dir/trm-craft-archive-keyring.gpg"
test -s "$dir/trm-craft-archive-keyring.gpg"
cat > "$dir/trm-craft.sources" <<'EOF'
Types: deb
URIs: https://github.com/derdasmax/TRM-Craft/releases/latest/download/
Suites: ./
Architectures: amd64
Signed-By: /usr/share/keyrings/trm-craft-archive-keyring.gpg
EOF
printf '{"bundle":{"linux":{"deb":{"files":{"/usr/share/keyrings/trm-craft-archive-keyring.gpg":"%s","/etc/apt/sources.list.d/trm-craft.sources":"%s"}}}}}\n' "$dir/trm-craft-archive-keyring.gpg" "$dir/trm-craft.sources"
