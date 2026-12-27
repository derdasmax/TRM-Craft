# Fortschritt: Umbau auf Rust (Tauri 2) und Windows + Linux (WildOS)

Legende: **[x]** gebaut, getestet **auf beiden Systemen** (Linux lokal, Windows in der CI) · **[~]** gebaut und auf Linux getestet, Windows-Lauf der CI steht noch aus · **[ ]** offen

## Ehrlicher Stand (27.12.2026): CI grün auf Windows, Ubuntu und Debian 13

Der Umbau ist ein Projekt von mehreren Wochen. In dieser Sitzung ist das **Fundament** entstanden: ein Cargo-Workspace mit den Crates, die die
Plattformunterschiede, die Datenübernahme, den Fernzugriff-Vertrag und den Error-Assistenten tragen, jeweils mit Tests. Die Electron-App bleibt bis
zum Brücken-Update unverändert die ausgelieferte Version. **Es gibt noch keine lauffähige Rust-App** (keine Oberfläche, kein Prozess-Manager,
keine Downloads). Alles Unfertige steht unten als offen, nichts ist als erledigt markiert, was nicht getestet ist.

Vorgehen: Wo möglich wird Logik 1:1 aus der Electron-Version portiert und mit denselben Testfällen abgesichert (so bleibt das Verhalten gleich,
und der Vertrag mit der TRM-Seite bleibt erhalten).

## Befunde aus echten Antworten (27.12.2026)
- Mojang nennt neue Versionen jetzt **26.x** (z. B. 26.4.1) und verlangt dafür **Java 25**. Die eingebaute Java-Tabelle deckt das ab; maßgeblich bleibt das Manifest.
- PaperMC: Die alte API `api.papermc.io/v2` antwortet **410 Gone**. Nur die v3-API (`fill.papermc.io`) funktioniert; der Rückfall auf v2 ist wirkungslos und kann später entfallen.
- Beim Test mit echten Daten fiel ein Sortierfehler auf (Release-Candidate vor dem Release); behoben und mit Test abgesichert.

## Bibliotheken und Entscheidungen (geprüft am 27.12.2026)
- `fancy-regex` statt `regex` für den Error-Assistenten: Die Datenbank (94 Einträge) nutzt JavaScript-Muster mit Vorausschau (`(?!…)`), die `regex` nicht kann. Befund beim Testen, nicht geraten.
- `zip`, `flate2`, `tar` für Java-Archive; eigener Pfad-Schutz gegen „Zip-Slip“ und Verknüpfungen nach draußen.
- `sha2` für Prüfsummen. Tauri/axum/russh/reqwest/rusqlite sind noch nicht eingebunden (siehe offene Punkte).
- Tauri unter Linux braucht `libwebkit2gtk-4.1-dev` und GTK3. In der Entwicklungsumgebung dieser Sitzung waren sie nicht installiert; die CI installiert sie.

## 1. Bestandsaufnahme der Electron-Version
- [x] Befehlsliste: 163 Befehle mit Mindestrolle automatisch aus `packages/core/src/commands.ts` erzeugt (`crates/trm-remote/command-roles.json`, CI prüft Aktualität)
- [ ] Vollständige Funktions-/Seitenliste als Mindest-Checkliste (siehe Abschnitte 4 bis 9, wird beim Abarbeiten abgehakt)
- [x] Bekannte Fehler der alten Version, die nicht wiederkehren dürfen: schwarzer Bildschirm nach „Speichern“, Spieler nicht erkannt, leere Seiten, nicht klickbare Menüs, Java-Installation, `window.prompt` (gibt es in Webviews nicht), Kopieren ohne Fokus. Jeder bekommt einen Test, sobald die Oberfläche in Rust läuft.

## 2. Architektur (Cargo-Workspace)
- [x] `trm-platform`: Betriebssystem, WildOS-Erkennung (`/etc/os-release`), Speicherorte (Windows `%APPDATA%`/`%LOCALAPPDATA%`, Linux XDG), gemeinsamer Datenordner mit Programmen pro System, Sperre gegen gleichzeitige Nutzung (Dual-Boot) mit Lebenszeichen
- [x] `trm-errors`: Error-Assistent: 94 Fehler aus der bestehenden Datenbank, Erkennung, Parameter, deutsche Texte; jede Datenbankzeile wird mit ihrer Beispielzeile getestet
- [x] `trm-core`: Log-Auswertung (Join/Leave/Start für Vanilla, Paper, Fabric, Forge, BungeeCord/Velocity, Bedrock, Floodgate-Namen, `list`-Antworten), Server-Datensätze (`servers.json`, verlustfrei), Datenübernahme mit Backup und Bericht
- [x] `trm-java`: Java-Version aus dem Mojang-Manifest, eingebaute Tabelle ohne Netz, Adoptium-Pakete je System, Prüfsumme, sicheres Entpacken
- [x] `trm-remote`: Fehlercodes und Protokollversion exakt wie `docs/remote-api.md`, Rollen, Sperrliste der lokalen Befehle, Prüfung der Argumente
- [~] `trm-loaders`: Mojang (Vanilla) und PaperMC/Folia/Velocity (v3-API) ausgewertet, gegen echte Antworten vom 27.12.2026 getestet. Offen: Fabric, Forge/NeoForge, Purpur, Bedrock, Geyser, Downloader mit Prüfsumme
- [ ] `trm-mods`, `trm-net`, `trm-sftp`, `trm-map`
- [x] Prozess-Manager (tokio, CI grün auf Windows und Linux): Start, Stopp, Kill des ganzen Prozessbaums, Absturz-Erkennung, Spieler aus Log, RCON-Client, Server-List-Ping, Smart-Start-Listener; getestet mit einem Ersatz-Server (`fake-mc`). Offen: Windows-Job-Objects, Bedrock-`list`, Anbindung an die Oberfläche
- [~] Tauri-2-Anwendung (`crates/trm-desktop`): läuft, die bestehende React-Oberfläche ist über `window.__TAURI__` angebunden (ein Befehl `trm_invoke`, Ereignisse `trm:event`), rahmenloses Fenster mit eigener Titelleiste, Fensterknöpfe, Einstellungen (Standardwerte automatisch aus dem TypeScript-Schema), Serverliste. Echter Klick-Test per WebDriver auf Linux grün (11 Prüfungen, lokal und in der CI); die Windows-CI baut die App und führt alle Rust-Tests aus. Offen: alle übrigen ~150 Befehle (`bench.run` etc. melden ehrlich „noch nicht umgesetzt“), Tray, Windows-Klick-Test, Design v2
- [ ] axum-Server für die Remote-API (HTTPS + WebSocket, Kopplung, Sitzungen, Uploads in Teilen)
- [ ] SQLite, `tracing`-Protokolle, Schlüsselbund (Credential Manager / Secret Service)

## 3. Auswahl Windows oder Linux – WildOS, Dual-Boot
- [x] Logik: System erkennen, Wahl prüfen, verständliche Meldung bei falscher Wahl mit Link (`check_choice`)
- [ ] Ersteinrichtungs-Assistent mit den zwei Karten (braucht die Oberfläche)
- [x] Gemeinsamer Datenordner mit Programmen pro System und Sperre (Logik getestet, CI grün auf Windows, Ubuntu, Debian 13)
- [ ] Partitionen finden, Schnellstart-Prüfung unter Windows, Einbinden unter Linux (`pkexec`, fstab/systemd-Mount)
- [ ] Einstellungen und Kopplungen zwischen den Systemen synchron halten, Geheimnisse je System im eigenen Schlüsselbund

## 4. Plattformunterschiede (Umsetzung hinter `trm-platform`)
- [ ] Windows: Autostart, Tray, UAC-Firewall, Credential Manager, Job-Objects, globales Tastenkürzel, Akku
- [ ] Linux: systemd-User-Dienst, StatusNotifierItem, AppArmor-Profil, nftables/ufw/firewalld, KWallet, XDG-Portal-Tastenkürzel, D-Bus-Benachrichtigungen, UPower
- [ ] Wayland-Ausweichlösungen für Tray-Menü und Schnellansicht
- [ ] Bedrock unter Linux: Bibliotheken prüfen, `apt` über `pkexec`, `LD_LIBRARY_PATH`

## 5. Funktionen (Mindestumfang aus der Electron-Version)
- [ ] Server erstellen (Wizard, Vorlagen, alle Loader, Crossplay), Start/Stopp/Neustart/Kill, Ports, Klonen, Import, EULA nur per Häkchen
- [ ] Konsole, Spieler-Erkennung live (RCON + Ping + Log; Log-Teil ist fertig, siehe `trm-core`), Profile, Kick/Ban/OP/Whitelist
- [ ] Mods/Plugins/Modpacks, Sicherheitscheck, Dateimanager, Welten, Zeitmaschine, Zeitpläne, Live-Karte
- [~] Error-Assistent: Erkennung fertig; Automatische Lösungen, Mod-Doktor, Probleme-Seite offen
- [ ] Smart-Start, Performance-Assistent, Gesundheitsampel, Diagnose, Laptop-Modus, Aufräumer, Benchmark
- [ ] Netzwerk: playit, Cloudflare, Tailscale, UPnP, Einladungs-Link; SFTP-Server
- [~] Remote-API: Vertrag (Rollen, Fehlercodes, Version) fertig; HTTP/WebSocket, Kopplung, Uploads offen
- [ ] Discord, Benachrichtigungen, Befehlspalette, Update-Center, Einstellungen (13 Bereiche), Tray und Schnellansicht, Icons

## 6. Updates
- [ ] Tauri-Updater mit Signatur, GitHub-Actions-Pipeline für beide Systeme, `beta`-Kanal
- [ ] APT-Repository für das `.deb`, AppImage-Prüfung unter der WildOS-Härtung
- [ ] Brücken-Update der Electron-Version (lädt die Rust-Version, übernimmt Daten, entfernt die alte)

## 7. Datenübernahme
- [x] Erkennen alter Daten, Sicherung der Metadaten, Import ohne Überschreiben, Verknüpfungen nie folgen, Bericht (getestet, CI grün)
- [ ] Anbindung an die Oberfläche („Übernahme-Bericht“), Übernahme von Kopplungen, SFTP-Benutzern und playit-Verbindung (Format dieser Dateien wird beim Portieren der jeweiligen Funktion geprüft)

## 8. Leistung (noch nicht messbar, es gibt noch keine App)
- [ ] Startzeit < 1,5 s, RAM-Vergleich mit Electron, UI-CPU im Leerlauf < 3 %

## 9. Tests und Nachweis
- [x] 63 Rust-Tests (platform 9, errors 9, core 17, java 11, remote 9 plus Doku-Abgleiche), `cargo fmt`, `cargo clippy -D warnings`: grün auf Ubuntu, Windows und im Debian-13-Container (CI-Lauf auf Commit des Branches `claude/rust-rewrite`)
- [ ] Oberflächen-Tests, Ende-zu-Ende-Tests, Dual-Boot-Test, Kompatibilitätstest gegen die TRM-Seite

## Braucht Max
- **Entscheidung zum Vorgehen:** Der Umbau ist sehr groß. Ich empfehle, ihn in Etappen zu veröffentlichen (jede Etappe lauffähig), statt alles auf einmal. Sag Bescheid, ob die Etappen so passen (siehe Antwort im Chat).
- Alle Tests auf echter Hardware (WildOS, echtes Dual-Boot, Tray unter Windows 11 und KDE) gehören später in `docs/TESTPLAN-MAX.md`; die Datei entsteht, sobald es etwas Lauffähiges zu testen gibt.
