#!/usr/bin/env bash
# Prüft .deb und AppImage in einem frischen Debian 13 (Grundlage von WildOS). Aufruf als root: paket-linux.sh <deb> <AppImage>
set -uo pipefail
deb=$(realpath "$1"); img=$(realpath "$2"); failed=0
check() { if [ "$2" = 0 ]; then echo "OK   $1 ${3:-}"; else echo "FEHLER $1 ${3:-}"; failed=1; fi; }
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq && apt-get install -y -qq --no-install-recommends "$deb" xvfb xauth openbox xdotool dbus-x11 desktop-file-utils ca-certificates > /tmp/apt.log 2>&1
check '.deb lässt sich mit apt installieren' $? "$(tail -1 /tmp/apt.log)"
desktop-file-validate /usr/share/applications/TRM-Craft.desktop; check 'Menüeintrag ist gültig' $?
useradd -m max 2>/dev/null
cat > /tmp/start.sh <<'S'
openbox >/dev/null 2>&1 & sleep 1
"$@" >/tmp/app.log 2>&1 & p=$!
for i in $(seq 150); do
  for w in $(xdotool search --onlyvisible --name TRM-Craft 2>/dev/null); do
    eval "$(xdotool getwindowgeometry --shell "$w")"; [ "${WIDTH:-0}" -ge 700 ] && { sleep 4; kill -0 $p && ok=1; break 2; }
  done; sleep .2
done
kill $p 2>/dev/null; sleep 2; pkill -u max trm-craft; [ "${ok:-0}" = 1 ]
S
run() { chmod 755 /tmp/start.sh; su max -c "cd; dbus-run-session -- xvfb-run -a -s '-screen 0 1400x900x24' bash /tmp/start.sh $*" 2>/dev/null; }
run trm-craft; check 'installierte App zeigt ihr Fenster (ohne root)' $? "$(grep -v libEGL /tmp/app.log | tail -2)"
cp "$img" /home/max/trm.AppImage; chown max /home/max/trm.AppImage; chmod +x /home/max/trm.AppImage
run env APPIMAGE_EXTRACT_AND_RUN=1 /home/max/trm.AppImage; check 'AppImage zeigt ihr Fenster (ohne FUSE)' $? "$(grep -v libEGL /tmp/app.log | tail -2)"
test -f /home/max/.config/trm-craft/boot.json -o -d /home/max/.local/share/trm-craft; check 'Daten liegen nach XDG im Benutzerordner' $?
apt-get remove -y -qq trm-craft >/dev/null 2>&1; test ! -e /usr/bin/trm-craft -a -d /home/max/.local/share/trm-craft; check 'Entfernen lässt die Daten stehen' $?
[ $failed = 0 ] && echo 'Alle Paket-Prüfungen bestanden'; exit $failed
