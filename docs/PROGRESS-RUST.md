# Umbau auf Rust (Tauri 2) für Windows und Linux

**Zeichen:** ✅ gebaut und auf **beiden** Systemen automatisch getestet · 🟡 gebaut und getestet, aber nur auf einem System oder nur mit nachgebauten Gegenstellen · 👤 braucht echte Hardware oder Konten, steht in [TESTPLAN-MAX.md](TESTPLAN-MAX.md)

„Beide Systeme“ heißt: GitHub-Rechner mit Windows und Ubuntu, dazu Debian 13 (die Grundlage von WildOS). Kein Test lief auf WildOS selbst, unter KDE oder auf einem echten Dual-Boot-PC.

## Stand

Die App ist vollständig in Rust. Electron und Node.js sind nicht mehr enthalten (Node baut nur noch die Oberfläche). Alle 174 Befehle sind umgesetzt.
**Version 2.0.0 ist veröffentlicht.** Mit den veröffentlichten Dateien geprüft: Beide Linux-Pakete aktualisierten sich in der App von der Beta auf 2.0.0, alle Signaturen passen.

## Leistung alt gegen neu

| | Electron 1.1.0 | Rust 2.0.0 |
|---|---|---|
| **Windows** (GitHub-Rechner, 3 Läufe): Start bis zum Fenster ab dem 2. Start | 1,66–1,89 s | 0,61–1,25 s |
| Windows: erster Start nach der Installation | 3,16–3,75 s | 0,62–3,49 s |
| Windows: Arbeitsspeicher (privat) | 145 MB | 100–103 MB |
| Windows: CPU im Leerlauf, ein Kern | 0,5–1,1 % | 0,1–0,4 % |
| **Linux** (ohne Grafikkarte): Start | 1,74–1,82 s | 0,53–0,58 s |
| Linux: Arbeitsspeicher | 335 MB in 8 Prozessen | 252 MB in 3 Prozessen |
| Linux: CPU im Leerlauf, ein Kern | 1,0–1,1 % | 0,8–1,1 % |
| Installer | 85 MB | 9–15 MB |

Ziele: Start unter 1,5 s erreicht (außer beim allerersten Start nach der Installation), Leerlauf unter 3 % erreicht.
Der Speicher ist rund ein Drittel (Windows) bzw. ein Viertel (Linux) kleiner. Mehr geht mit dieser Oberfläche kaum: Den größten Teil belegt der Web-Baustein des Systems (WebView2, WebKit), nicht TRM-Craft.
60 Bilder pro Sekunde konnte ich ohne Grafikkarte nicht messen. 👤

## Funktionen

### Auswahl des Systems und Dual-Boot
- ✅ Einrichtung mit zwei Karten, Erkennung von Windows, Linux und WildOS, verständliche Meldung bei falscher Wahl
- ✅ Gemeinsamer Datenordner, Programme getrennt pro System, Sperre gegen gleichzeitige Nutzung, Rückkehr zum eigenen Ordner
- ✅ Bedrock-Programm für das andere System wird nachgeladen, Welt bleibt
- 🟡 Partition in `/etc/fstab` eintragen: Skript mit einem echten Laufwerk (ext4) durchgespielt, auch der Fehlschlag. NTFS und exFAT nicht 👤
- 🟡 Windows-Schnellstart erkennen und ausschalten 👤

### Server
- ✅ Paper, Purpur, Folia, Vanilla, Fabric, Quilt, Forge, NeoForge, Bedrock: mit echten Downloads angelegt, gestartet, gestoppt
- ✅ Spigot, Velocity, Waterfall, BungeeCord, PocketMine ebenso, siehe [Echte Downloads](#echte-downloads)
- ✅ Crossplay mit Geyser und Floodgate, Welt-Import, Seed, EULA nur per Häkchen
- ✅ Java automatisch passend zur Version (auch für Velocity), PHP für PocketMine, SHA-Prüfung
- ✅ Start, Stopp, Neustart mit Warnung, Kill, Klonen, Importieren, Löschen in den Papierkorb, Software-Update mit Sicherung
- ✅ Neustart nach Absturz mit Erklärung, Autostart, Ressourcenlimits, Smart-Start, Serverbild
- ✅ Konsole, RCON, Spielerliste, Profile, Kick, Bann, OP, Whitelist, Spielmodus, Teleport, Karte mit Positionen
- ✅ Dateien, Editor, Hochladen, Entpacken, Welten, Zeitpläne, Backups, Zeitmaschine
- 👤 Beitritt mit echten Minecraft-Clients

### Mods und Sicherheit
- ✅ Modrinth, CurseForge, Hangar mit Abhängigkeiten und Updates, Modpacks (`.mrpack`, CurseForge-ZIP)
- ✅ Lithium samt Abhängigkeiten von Modrinth echt installiert
- ✅ Prüfung per Hash und Muster, Quarantäne. 🟡 Windows Defender und ClamAV nur nachgebaut 👤

### Fehler-Assistent
- ✅ 102 Fehler, davon 8 typisch für Linux, jeder mit Beispielzeile getestet. Automatische Lösungen, Mod-Doktor, Bericht, Datenbank nachladen, KI-Erklärung (standardmäßig aus)

### Leistung und Pflege
- ✅ Verlauf für CPU, RAM, TPS und Spieler, Gesundheitsampel, Diagnose, Empfehlungen, Benchmark, Laptop-Modus, Speicher-Aufräumer, Papierkorb

### Netzwerk und Fernzugriff
- ✅ Fernzugriff: Jede Antwort der App wird mit `docs/remote-api.schema.json` verglichen, dazu läuft `scripts/demo-site.mjs` als nachgebaute Webseite (Kopplung, Sitzung, Befehle, Live-Kanal, Hochladen in Teilen, Widerruf)
- ✅ SFTP-Server mit Rollen, Verlauf und Sperre
- 🟡 playit.gg, Cloudflare (Domain und Tunnel), Tailscale, UPnP, dynamisches DNS, Firewall: gegen nachgebaute Gegenstellen getestet 👤
- 👤 Gegen die echte TRM-Seite

### App
- ✅ Klick-Test der echten App unter Windows und Ubuntu: jede Seite, rund 250 Knöpfe, echter Minecraft-Server
- ✅ Alle Seiten, alle 14 Bereiche der Einstellungen, Befehlspalette, Hell/Dunkel, Deutsch. 🟡 Englisch ist an vielen Stellen unvollständig, das war es schon in 1.1.0
- 🟡 Tray, Schnellansicht, Tastenkürzel, Benachrichtigungen: gebaut; Aussehen und Verhalten unter Windows 11 und KDE/Wayland 👤
- ✅ Schlüssel im Schlüsselbund. 🟡 Übernahme der alten Schlüssel (DPAPI) nur mit nachgestellten Dateien
- 🟡 Dienst unter Linux: Start ohne Bildschirm getestet, `systemd` selbst nicht 👤

### Updates und Pakete
- ✅ Windows: Installer und MSI, Brücken-Update von einer echten 1.1.0 (alte App weg, neue startet von selbst, Daten da)
- ✅ Debian 13: `.deb` und AppImage installiert und gestartet, Entfernen lässt die Daten stehen
- 🟡 Signierte Paketquelle: mit einem Wegwerf-Schlüssel gebaut und mit `apt` benutzt
- 🟡 Update-Ablauf (suchen, laden, Server stoppen, installieren, zurück zur letzten guten Version): getestet mit nachgebauten Veröffentlichungen. Unter Linux mit der echten Veröffentlichung geprüft, unter Windows das Umsteigen von 1.1.0 👤
- ✅ Veröffentlichung nur, wenn alle Tests grün sind

## Echte Downloads

`cargo test -p trm-app --test live every -- --ignored` legt jede Server-Art mit echten Dateien an, startet und stoppt sie. Läuft wöchentlich unter Windows und Ubuntu (`.github/workflows/api-check.yml`).

| Server-Art | Ubuntu | Windows |
|---|---|---|
| Bedrock, PocketMine | ✅ | ✅ |
| Paper (mit Geyser), Purpur, Folia, Spigot, Vanilla | ✅ | ✅ |
| Fabric (mit Lithium), Quilt, Forge, NeoForge | ✅ | ✅ |
| Velocity, Waterfall, BungeeCord | ✅ | ✅ |

Spigot baut BuildTools aus dem Quellcode, das dauert 3 bis 9 Minuten.

## Entscheidungen

- **Oberfläche:** Die vorhandene React-Oberfläche läuft in Tauri weiter. Sie ist nicht Teil der Laufzeit in Node, sondern wird in das Programm eingebettet.
- **Plattformunterschiede** stehen nur in `crates/trm-platform`.
- **AppArmor:** Kein eigenes Profil. Debian beschränkt nur Programme, für die ein Profil existiert; ein mitgeliefertes würde nichts freischalten. Ob WildOS eigene Regeln mitbringt, zeigt Punkt 23 im Testplan.
- **`noexec`:** TRM-Craft führt nichts aus `/tmp` aus und erkennt gesperrte Ordner. AppImage startet auch ohne FUSE, empfohlen ist das `.deb`.
- **Fensterhülle unter Debian 13:** Gebaut wird auf Ubuntu 22.04, damit das Paket auch auf älteren Systemen läuft; unter Debian 13 wird das fertige Paket geprüft.
- **PocketMine:** Nur die neueste stabile Version. Bedrock-Clients aktualisieren sich selbst, ältere Server könnten sie nicht mehr annehmen.

## Braucht Max

1. **Update-Schlüssel sichern:** Die Datei mit dem Schlüssel an einem zweiten Ort aufbewahren. Geht er verloren, nehmen installierte Apps keine Updates mehr an.
2. **Paket-Schlüssel für Linux** (freiwillig): [release.md](release.md#2-paket-schlüssel-für-linux-empfohlen). Ohne ihn aktualisiert sich die App unter Linux selbst, aber nicht über `apt`.
3. **[Testplan](TESTPLAN-MAX.md)** durchgehen, Teil 1 zuerst.
