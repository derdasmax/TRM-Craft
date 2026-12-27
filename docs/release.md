# Veröffentlichen und Updates

## Ablauf

1. Push auf `main` (stabil) oder `beta` (Vorabversion).
2. `.github/workflows/release.yml` berechnet die Version aus den Commit-Nachrichten:
   - `fix:`, `perf:`, `refactor:` → Patch (`2.1.0` → `2.1.1`)
   - `feat:` → Minor (`2.1.0` → `2.2.0`)
   - `chore:`, `docs:`, `test:`, `ci:`, `style:`, `build:` → keine Veröffentlichung
   - Die Version in `Cargo.toml` ist das Mindestmaß. So wird der Umbau auf Rust zur 2.0.0.
3. Alle Tests laufen unter Windows, Ubuntu und Debian 13, dazu der Klick-Test der echten App.
4. Die Pakete werden gebaut und ausprobiert: Installation, Brücken-Update von 1.1.0, Deinstallation unter Windows; `.deb` und AppImage unter Debian 13.
5. Erst wenn alles grün ist, entsteht das GitHub-Release. Ist etwas rot, wird **nichts** veröffentlicht.

Liegt `docs/releases/<Version>.md` im Repository, steht dieser Text über der Liste der Änderungen.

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
| `TRM-Craft-<v>.msi` | Windows für Admins (nicht bei Betas) |
| `trm-craft_<v>_amd64.deb`, `TRM-Craft-<v>-x86_64.AppImage` | Linux |
| `latest.json` | Update-Liste der Rust-Version, mit Signaturen |
| `latest.yml`, `beta.yml` | Update-Liste der alten Electron-Version (Brücken-Update). Nicht entfernen, solange noch jemand 1.x benutzt |
| `InRelease`, `Release`, `Release.gpg`, `Packages`, `Packages.gz`, `trm-craft-archive-keyring.gpg` | Paketquelle für `apt` |

Das Repository muss **öffentlich** bleiben, sonst können installierte Apps nichts laden.

## Rückkehr zur letzten guten Version

Startet eine neue Version dreimal hintereinander nicht stabil, holt die App die letzte gute Version zurück und merkt sich die schlechte.
Auf Versionen vor 2.0.0 geht das nicht mehr automatisch: Sie gehören zur alten Electron-App.

## Windows-Warnung beim Installieren

Ohne gekauftes Code-Signing-Zertifikat zeigt Windows SmartScreen beim ersten Installieren eine Warnung. Das ändert sich nur mit einem Zertifikat.
