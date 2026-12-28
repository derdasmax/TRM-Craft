# Veröffentlichen und Updates

## Ablauf

1. Push auf `main` (stabil) oder `beta` (Vorabversion).
2. `.github/workflows/release.yml` zählt die Version weiter (siehe [Versionsnummern](#versionsnummern)). Commits nur mit `chore:`, `docs:`, `test:`, `ci:`, `style:` oder `build:` lösen keine Veröffentlichung aus.
3. Alle Tests laufen unter Windows, Ubuntu und Debian 13, dazu der Klick-Test der echten App.
4. Die Pakete werden gebaut und ausprobiert: Installation, Brücken-Update von 1.1.0, Deinstallation unter Windows; `.deb` und AppImage unter Debian 13.
   Zusätzlich entstehen zwei Probe-Fassungen mit einem Wegwerf-Schlüssel: Die erste muss sich selbst still auf die zweite aktualisieren, und ein kaputtes Update muss von selbst zurückgenommen werden (`e2e/update-windows.ps1`, `e2e/update-linux.sh`).
5. Erst wenn alles grün ist, entsteht das GitHub-Release. Ist etwas rot, wird **nichts** veröffentlicht.

Liegt `docs/releases/<Version>.md` im Repository, steht dieser Text über der Liste der Änderungen.

## Versionsnummern

| Stelle | Wann | Beispiel |
|---|---|---|
| letzte | bei jedem normalen Release: Fehlerbehebungen, kleine Verbesserungen, kleine Funktionen | 2.2 → 2.2.1 → 2.2.2 |
| mittlere | nur bei einem größeren Update (neues Aussehen, viele neue Funktionen, Umbau); die letzte Stelle beginnt wieder bei 0 | 2.2.7 → 2.3 |
| erste | nur auf ausdrücklichen Wunsch | 2.9 → 3.0 |

Die Pipeline rät nicht: Ob in den Commits `feat:` oder `fix:` steht, ist egal, es zählt immer nur die letzte Stelle hoch.
Für ein größeres Update trägst du die Nummer in `release.toml` ein:

```toml
groesser = "2.3"
```

Nach der Veröffentlichung wirkt der Eintrag nicht mehr und darf stehen bleiben. Intern heißt die Version `2.3.0`, in der App steht `2.3`.

## Schlüssel

Einmal anlegen, danach nie wieder anfassen. Nur du darfst sie haben. Ohne den ersten bricht die Veröffentlichung mit einer klaren Meldung ab.

### 1. Update-Schlüssel (Pflicht)

Damit prüft jede installierte App, dass ein Update wirklich von dir kommt.

1. Auf deinem PC im Projektordner:

   ```bash
   pnpm tauri signer generate -w trm-update.key
   ```

   Denk dir ein Passwort aus. Es entstehen `trm-update.key` (geheim) und `trm-update.key.pub`.

2. In GitHub: **Settings → Secrets and variables → Actions**.

   | Reiter | Name | Inhalt |
   |---|---|---|
   | Secrets | `TAURI_SIGNING_PRIVATE_KEY` | Inhalt von `trm-update.key` |
   | Secrets | `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | dein Passwort |
   | **Variables** | `TRM_UPDATE_PUBKEY` | Inhalt von `trm-update.key.pub` |

3. Sichere `trm-update.key` und das Passwort an einem zweiten Ort, z. B. im Passwort-Manager.
   **Geht der Schlüssel verloren, kann keine installierte App mehr automatisch aktualisiert werden.**
4. Lösche die Datei danach aus dem Projektordner und lade sie nie zu GitHub hoch.

### 2. Paket-Schlüssel für Linux (empfohlen)

Damit kommt TRM-Craft unter WildOS/Debian über die normale Systemaktualisierung. Ohne ihn gibt es keine Paketquelle, die App aktualisiert sich dann selbst.

```bash
gpg --batch --passphrase '' --quick-generate-key 'TRM-Craft Pakete' ed25519 sign never
```

```bash
gpg --armor --export-secret-keys 'TRM-Craft Pakete'
```

Die ganze Ausgabe kommt als Secret `APT_GPG_PRIVATE_KEY` in GitHub. Auch diesen Schlüssel sichern.

## Was im Release liegt

| Datei | Wofür |
|---|---|
| `TRM-Craft-Setup-<v>.exe` | Windows-Installer |
| `trm-craft_<v>_amd64.deb`, `TRM-Craft-<v>-x86_64.AppImage` | Linux, erste Installation |
| `TRM-Craft-<v>-linux-x86_64.tar.gz` | nur für die App selbst: Update der Installation im Benutzerordner |
| `latest.json` | Update-Liste der Rust-Version, mit Signaturen |
| `latest.yml`, `beta.yml` | Update-Liste der alten Electron-Version (Brücken-Update). Nicht entfernen, solange noch jemand 1.x benutzt |
| `InRelease`, `Release`, `Release.gpg`, `Packages`, `Packages.gz`, `trm-craft-archive-keyring.gpg` | Paketquelle für `apt` |

Das Repository muss **öffentlich** bleiben, sonst können installierte Apps nichts laden.

## So läuft ein Update auf dem PC

1. Die App sucht, lädt und prüft die Signatur im Hintergrund. Zu sehen ist das nur im Update-Center und im Hinweis am Tray-Symbol.
2. Eingesetzt wird beim Beenden, zum gewählten Zeitpunkt oder mit „Jetzt neu starten“. Laufende Server bekommen eine Ansage im Chat, werden sauber gestoppt und danach wieder gestartet.
3. Den Tausch macht ein **Wächter**: die alte Version ohne Fenster (`crates/trm-app/src/selfupdate.rs`).
   - Windows: Der Installer läuft mit `/S /UPDATE`. Unsere NSIS-Vorlage (`crates/trm-desktop/pakete/installer.nsi`) schaltet bei `/UPDATE` immer auf still, auch wenn eine App bis 2.1 ihn mit Fortschrittsfenster startet.
   - Linux: Das Programm liegt in `~/.local/opt/trm-craft` und wird dort ausgetauscht. Kein Passwort, kein root.
4. Der Wächter prüft die neue Version (`--selbsttest`), startet sie und wartet, bis ihre Oberfläche steht. Bleibt das aus oder stürzt sie ab, setzt er die alte wieder ein, startet sie und sperrt die kaputte Version.
5. Startet eine Version später dreimal hintereinander nicht stabil, geht die App ebenfalls zurück, zuerst mit der aufgehobenen Kopie, sonst mit einem Download.

**Umzug von früher:** Wer 2.1 als MSI oder `.deb` hat, zieht einmal in den Benutzerordner um. Die App bietet danach an, die alte Installation zu entfernen. Nur dafür fragt das System einmal nach Admin-Rechten.

## Windows-Warnung beim Installieren

Ohne gekauftes Code-Signing-Zertifikat zeigt Windows SmartScreen beim ersten Installieren eine Warnung. Das ändert sich nur mit einem Zertifikat.
