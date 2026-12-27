#!/usr/bin/env bash
# Macht aus dem Ordner mit den Release-Dateien ein signiertes APT-Repository.
# Die Dateien liegen danach einfach mit im GitHub-Release; apt liest sie unter releases/latest/download/.
# Aufruf: apt-repo.sh <ordner> <schlüssel-id>
set -euo pipefail
cd "$1"; key=$2
dpkg-scanpackages --multiversion . /dev/null 2>/dev/null | sed 's#^Filename: \./#Filename: #' > Packages
gzip -9nk Packages
{
  echo "Origin: TRM-Craft"; echo "Label: TRM-Craft"; echo "Suite: stable"; echo "Architectures: amd64"
  echo "Date: $(LC_ALL=C date -Ru)"
  echo "SHA256:"
  for f in Packages Packages.gz; do echo " $(sha256sum "$f" | cut -d' ' -f1) $(stat -c %s "$f") $f"; done
} > Release
gpg --batch --yes --local-user "$key" --clearsign --digest-algo SHA256 -o InRelease Release
gpg --batch --yes --local-user "$key" --detach-sign --armor --digest-algo SHA256 -o Release.gpg Release
gpg --batch --yes --export "$key" > trm-craft-archive-keyring.gpg
