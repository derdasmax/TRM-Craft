#!/usr/bin/env bash
# Prüft auf Debian 13 (Grundlage von WildOS), dass Updates still ankommen: 2.1.0 als .deb -> A -> B, danach ein kaputtes Update.
# Aufruf als root: update-linux.sh <ordner-A> <version-A> <ordner-B> <version-B>     (Pakete mit TRM_UPDATE_PROBE gebaut)
set -uo pipefail
A=$(realpath "$1"); VA=$2; B=$(realpath "$3"); VB=$4; here=$(realpath "$(dirname "$0")"); failed=0; W=/tmp/upd; mkdir -p $W; chmod 777 $W
check() { if [ "$2" = 0 ]; then echo "OK   $1 ${3:-}"; else echo "FEHLER $1 ${3:-}"; failed=1; fi; }
export DEBIAN_FRONTEND=noninteractive
[ -n "${TRM_ALT_DEB:-}" ] || { apt-get update -qq; apt-get install -y -qq --no-install-recommends ca-certificates curl > /dev/null 2>&1; curl -fsSL --retry 5 -o $W/alt.deb https://github.com/derdasmax/TRM-Craft/releases/download/v2.1.0/trm-craft_2.1.0_amd64.deb; TRM_ALT_DEB=$W/alt.deb; }
apt-get install -y -qq --no-install-recommends "$TRM_ALT_DEB" nodejs xvfb xauth openbox xdotool x11-utils dbus-x11 procps desktop-file-utils libgtk-3-bin hicolor-icon-theme > $W/apt.log 2>&1; check 'veröffentlichte 2.1.0 (.deb) installiert' $? "$(tail -1 $W/apt.log)"
id max >/dev/null 2>&1 || useradd -m max
H=/home/max; X=$H/.local/opt/trm-craft/trm-craft; D=$H/.local/share/trm-craft
# Zertifikate und Proxys von root darf „max“ oft nicht lesen; hier geht alles an 127.0.0.1.
unset SSL_CERT_FILE SSL_CERT_DIR
as() { su max -c "cd; unset HTTPS_PROXY HTTP_PROXY ALL_PROXY https_proxy http_proxy all_proxy; export DISPLAY=:77 $ENVS; $*"; }
ENVS=''
Xvfb :77 -screen 0 1400x900x24 > /dev/null 2>&1 & xv=$!; sleep 1
as 'openbox >/dev/null 2>&1 &'; dbus=$(su max -c 'dbus-launch --sh-syntax' | sed -n "s/^DBUS_SESSION_BUS_ADDRESS='\(.*\)';/\1/p"); BASE="DBUS_SESSION_BUS_ADDRESS='$dbus' TRM_UPDATE_URL=http://127.0.0.1:8899/latest.json"; ENVS=$BASE
# Merkt sich jedes Fenster, das irgendwann zu sehen war: „Programmklasse | Titel“.
cat > $W/fenster.sh <<'S'
while [ -e /tmp/upd/an ]; do for w in $(xdotool search --onlyvisible --name '.' 2>/dev/null); do echo "$(xprop -id "$w" WM_CLASS 2>/dev/null | cut -d= -f2) | $(xdotool getwindowname "$w" 2>/dev/null)"; done >> /tmp/upd/fenster; sleep .04; done
S
watch() { : > $W/fenster; touch $W/an; chmod 666 $W/fenster; as "bash $W/fenster.sh" & }
unwatch() { rm -f $W/an; sleep .5; sort $W/fenster | uniq -c; }
# Fremd ist alles außer dem Fenster der App selbst (und dem unsichtbaren Rahmen von openbox).
foreign() { grep -v '"TRM-Craft"' $W/fenster | grep -viE '^((WM_CLASS)? \| ?|.*openbox.*| not found\..*)$' | sort -u; }
pids() { pgrep -u max -f "^$1( |$)" ; }
# Als „max“ gefragt, weil root in Docker fremde Prozesse nicht lesen darf. Beendete Prozesse, die niemand abholt, haben kein Programm mehr.
running() { as 'for p in $(pgrep -u max -x trm-craft); do readlink /proc/$p/exe; done' 2>/dev/null | sort -u; }
gone() { [ -z "$(as "readlink /proc/$1/exe" 2>/dev/null)" ]; }
says() { as "$1 --selbsttest" 2>/dev/null; }
wait_for() { for _ in $(seq $((10 * $1))); do eval "$2" && return 0; sleep .1; done; return 1; }
stop() { pkill -u max -x trm-craft; pkill -u max -f trm-craft.alt; pkill -u max -f 'TRM.AppImage'; sleep 2; }
window() { as 'xdotool search --onlyvisible --class "^TRM-Craft$"' 2>/dev/null | head -1; }

# 1. Die alte Version einmal benutzen, mit Server, Autostart und einem Menüeintrag der Electron-Zeit.
as 'mkdir -p .config/autostart .local/share/applications .local/share/trm-craft/servers/altserver/world .local/share/icons/hicolor/48x48/apps
printf "[Desktop Entry]\nType=Application\nName=TRM-Craft\nExec=\"/usr/bin/trm-craft\" --hidden\nIcon=trm-craft\n" > .config/autostart/trm-craft.desktop
printf "[Desktop Entry]\nType=Application\nName=TRM-Craft\nExec=/home/max/TRM-Craft.AppImage\nIcon=trm-craft\n" > .local/share/applications/trm-craft-alt.desktop
echo alt > .local/share/icons/hicolor/48x48/apps/trm-craft.png
echo "meine welt" > .local/share/trm-craft/servers/altserver/world/level.dat'
cat > $D/servers.json <<'J'
{"servers":[{"id":"altserver","name":"Überlebt","loader":"paper","mcVersion":"1.21.4","port":25565,"ramMb":2048,"eulaAcceptedAt":"2026-01-01T00:00:00Z","createdAt":"2026-01-01T00:00:00Z","launch":{"type":"jar","jar":"server.jar"}}]}
J
echo '{"updates":{"installMode":"manual"}}' > $D/settings.json; chown -R max $H
as '/usr/bin/trm-craft >/dev/null 2>&1 &'; wait_for 30 '[ -f '$D'/guard.json ]'; sleep 4; stop

# 2. Das letzte Update als Paket. Beim nächsten Start zieht die App in den Benutzerordner um.
apt-get install -y -qq --no-install-recommends "$(find "$A" -name '*.deb')" > $W/apt.log 2>&1; check "Update von 2.1.0 auf $VA" $? "$(tail -1 $W/apt.log)"
as '/usr/bin/trm-craft > /tmp/upd/app.log 2>&1 &'
wait_for 30 '[ -n "$(window)" ]'; check 'Fenster meldet sich mit der Kennung des Menüeintrags (TRM-Craft)' $? "$(as 'xdotool search --onlyvisible --name TRM-Craft' | head -1 | xargs -I{} su max -c 'DISPLAY=:77 xprop -id {} WM_CLASS')"
[ "$(running)" = "$X" ]; check 'läuft aus dem Benutzerordner' $? "$(running)"
as "xprop -id $(window) _NET_WM_ICON" | grep -q 'Icon ('; check 'Fenster bringt sein Symbol mit' $?
wait_for 20 '[ -f '$H'/.local/share/applications/TRM-Craft.desktop ]'; desktop-file-validate $H/.local/share/applications/TRM-Craft.desktop; check 'Menüeintrag im Benutzerordner ist gültig' $?
[ "$(ls $H/.local/share/applications/*.desktop | wc -l)" = 1 ]; check 'keine doppelten Menüeinträge' $? "$(ls $H/.local/share/applications)"
n=0; for s in 16 24 32 48 64 128 256 512; do cmp -s "$here/../crates/trm-desktop/icons/${s}x$s.png" $H/.local/share/icons/hicolor/${s}x$s/apps/trm-craft-app.png && cmp -s "$here/../crates/trm-desktop/icons/${s}x$s.png" /usr/share/icons/hicolor/${s}x$s/apps/trm-craft-app.png && n=$((n+1)); done
[ $n = 8 ] && [ -s $H/.local/share/icons/hicolor/scalable/apps/trm-craft-app.svg ] && [ ! -e $H/.local/share/icons/hicolor/48x48/apps/trm-craft.png ]; check 'neues Logo in allen Größen, altes entfernt' $? "$n von 8"
grep -q "$X" $H/.config/autostart/trm-craft.desktop; check 'Autostart zeigt auf die neue Stelle' $?
grep -q 'Überlebt' $D/servers.json && [ "$(cat $D/servers/altserver/world/level.dat)" = 'meine welt' ]; check 'Server und Welt sind noch da' $?
stop

# 3. A findet B, lädt es und setzt es von selbst ein.
node "$here/update-server.mjs" 8899 "$VB" "$B" > $W/server.log 2>&1 & srv=$!; sleep 1
echo '{"updates":{"installMode":"idle"}}' > $D/settings.json; chown max $D/settings.json
watch; as "$X > /tmp/upd/app.log 2>&1 &"; wait_for 20 '[ -n "$(window)" ]'; old=$(as "xdotool getwindowpid $(window)")
[ -n "$old" ] && wait_for 100 "gone $old"; t0=$(date +%s%N); check "$VA beendet sich für das Update" $?
wait_for 30 '[ -n "$(window)" ]'; r=$?; t1=$(date +%s%N); check 'neue Version zeigt ihr Fenster' $r "$(( (t1 - t0) / 1000000 )) ms nach dem Schließen"
sleep 5; [ "$(says $X)" = "$VB" ] && [ "$(running)" = "$X" ]; check "läuft jetzt als $VB" $? "$(says $X)"
unwatch; f=$(foreign); [ -z "$f" ]; check 'kein fremdes Fenster während des Updates' $? "$f"
[ "$(cat $D/servers/altserver/world/level.dat)" = 'meine welt' ] && grep -q 'Überlebt' $D/servers.json; check 'Daten unverändert' $?
grep -q "Exec=\"$X\"" $H/.local/share/applications/TRM-Craft.desktop && [ -s $H/.local/share/icons/hicolor/256x256/apps/trm-craft-app.png ]; check 'Menüeintrag und Logo sind da' $?
stop

# 4. Kaputtes Update: B stürzt beim Start ab. Die App kommt von selbst als A wieder.
apt-get install -y -qq --reinstall --no-install-recommends "$(find "$A" -name '*.deb')" > /dev/null 2>&1; rm -rf $H/.local/opt/trm-craft $D/guard.json
ENVS="$BASE TRM_TEST_ABSTURZ=$VB"; watch; as '/usr/bin/trm-craft > /tmp/upd/app.log 2>&1 &'; wait_for 20 '[ -n "$(window)" ]'
wait_for 110 "grep -q 'badVersions\":\[\"$VB' $D/guard.json"; check 'das kaputte Update wird erkannt' $? "$(cat $D/guard.json)"
wait_for 30 '[ -n "$(window)" ]' && [ "$(ENVS=$BASE says $X)" = "$VA" ] && [ "$(cat $H/.local/opt/trm-craft/version)" = "$VA" ]; check "läuft wieder als $VA" $? "$(ENVS=$BASE says $X)"
sleep 45; [ "$(ENVS=$BASE says $X)" = "$VA" ]; check 'versucht das kaputte Update nicht noch einmal' $?
unwatch; f=$(foreign); [ -z "$f" ]; check 'auch dabei kein fremdes Fenster' $? "$f"
grep -q 'Überlebt' $D/servers.json; check 'Daten auch danach unverändert' $?
stop; ENVS=$BASE

# 5. AppImage: erneuert sich an Ort und Stelle.
apt-get remove -y -qq trm-craft > /dev/null 2>&1; rm -rf $H/.local/opt/trm-craft $D/guard.json $H/.cache/trm-craft; img=$H/TRM.AppImage
cp "$(find "$A" -name '*.AppImage')" $img; chown max $img; chmod +x $img; ENVS="$BASE APPIMAGE_EXTRACT_AND_RUN=1"
watch; as "$img > /tmp/upd/app.log 2>&1 &"; wait_for 40 '[ -n "$(window)" ]'; check 'AppImage startet' $?
wait_for 130 "cmp -s $img '$(find "$B" -name '*.AppImage')'"; check 'AppImage ist erneuert' $?
sleep 8; wait_for 40 '[ -n "$(window)" ]' && [ "$(says $img)" = "$VB" ]; check "AppImage läuft als $VB" $? "$(says $img)"
grep -q "Exec=\"$img\"" $H/.local/share/applications/TRM-Craft.desktop; check 'AppImage steht im Menü' $?
unwatch; f=$(foreign); [ -z "$f" ]; check 'kein fremdes Fenster beim AppImage' $? "$f"
stop; kill $srv $xv 2>/dev/null
[ $failed = 0 ] && echo 'Alle Update-Prüfungen bestanden' || { echo '--- App'; tail -20 $W/app.log; echo '--- Server'; tail $W/server.log; }
exit $failed
