# TRM-Craft

Minecraft-Server auf dem eigenen PC: erstellen, starten, verwalten, mit Freunden teilen. Java und Bedrock, unter **Windows** und **Linux (WildOS)**, auf Wunsch mit denselben Servern auf beiden Systemen.

<table>
<tr>
<td width="50%" align="center" valign="top">

### 🪟 Windows

**[Installieren](docs/INSTALL.md#windows)**<br>
Windows 10 oder 11

</td>
<td width="50%" align="center" valign="top">

### 🐧 Linux – WildOS

**[Installieren](docs/INSTALL.md#linux--wildos)**<br>
WildOS, Debian 13 und Verwandte

</td>
</tr>
</table>

Beide Systeme auf einem PC? → [Dual-Boot einrichten](docs/DUALBOOT.md)

## Was es kann

| Bereich | Umfang |
|---|---|
| **Server** | Java: Vanilla, Paper, Purpur, Folia, Spigot, Fabric, Quilt, Forge, NeoForge. Proxys: Velocity, Waterfall, BungeeCord. Bedrock: offizieller Server und PocketMine. Crossplay mit Geyser und Floodgate |
| **Erstellen** | Assistent für Software, Version, Name, RAM und Welt (neu, Seed, ZIP). Java und PHP lädt TRM-Craft selbst. Die Minecraft-EULA bestätigst immer du |
| **Betrieb** | Start, Stopp, Neustart mit Chat-Warnung, Neustart nach Absturz, Live-Konsole, Zeitpläne, Smart-Start (schläft bei leerem Server, wacht beim Beitreten auf), Kerne und Priorität begrenzen |
| **Fehler-Assistent** | 102 bekannte Minecraft-, Java-, Mod- und Linux-Fehler, auf Deutsch erklärt, viele mit Knopf zum Beheben. Mod-Doktor findet die Mod, die den Start verhindert |
| **Mods & Plugins** | Modrinth, CurseForge (eigener Schlüssel), Hangar. Abhängigkeiten, Updates, Modpacks, Sicherheitscheck mit Quarantäne |
| **Spieler** | Live-Liste, Verlauf, Spielzeit, Profile, Kick, Bann, OP, Whitelist, Spielmodus, Teleport, Karte mit Spielerpositionen |
| **Dateien & Welten** | Dateimanager mit Editor, SFTP-Server, mehrere Welten, Export und Import |
| **Backups** | Von Hand und nach Plan, Zeitleiste zum Zurückreisen, verschlüsselte Kopie auf USB-Stick, Netzlaufwerk, WebDAV oder S3, Papierkorb, Speicher-Aufräumer |
| **Ausprobieren** | Test-Server als Kopie mit Welt, Änderungen mit einem Klick übernehmen. Plugin-Einstellungen als Formular. Welt nachts vorgenerieren |
| **Freunde** | Modpack mit den passenden Mods per Link oder QR-Code, Discord-Bot mit Chat-Brücke, Meldungen aufs Handy |
| **Statistik** | Spieler am Tag, Stoßzeiten, aktivste Spieler, Laufzeit und Abstürze. Alles bleibt auf dem PC |
| **Netzwerk** | Prüfung von außen, UPnP, Firewall-Regeln, Cloudflare-Domain, dynamisches DNS, playit.gg, Tailscale, Einladung mit QR-Code |
| **Fernzugriff** | Steuern über die TRM-Webseite mit Kopplung, Rollen und Verlauf |
| **Leistung** | CPU, RAM, TPS und Spieler als Verlauf, Gesundheitsampel, Diagnose, Empfehlungen zum Anklicken |
| **App** | Tray-Menü und Schnellansicht, Befehlspalette (`Strg+K`, auch „starte Survival“), Hell/Dunkel, Autostart oder Dienst, stille, signierte Updates ohne Installer-Fenster und mit Rückkehr zur letzten guten Version |

Die Oberfläche ist deutsch. Englisch lässt sich einstellen, ein Teil der Texte bleibt dabei deutsch.

| Kürzel | Aktion |
|---|---|
| `Strg+K` | Befehlspalette |
| `Strg+N` | Neuer Server |
| `Strg+,` | Einstellungen |
| `Strg+Alt+M` | Schnellansicht (einstellbar) |

## Mit eigener Domain joinen (z. B. `play.meinname.net`)

Im Server-Tab **Netzwerk**:

1. **Erreichbarkeit:** Server starten, "Von außen prüfen". (Dabei werden IP und Port an mcsrvstat.us gesendet.)
2. **Portfreigabe:** "Ports freigeben" (UPnP). Klappt das nicht, "Manuelle Anleitung" öffnen und die Regel im Router anlegen.
   Java nutzt **TCP 25565**, Bedrock **UDP 19132**.
3. **Firewall:** "Regeln anlegen". Das System fragt nach Administratorrechten.
4. **Domain (Cloudflare):**
   1. Domain bei Cloudflare verwalten lassen.
   2. In Cloudflare ein API-Token erstellen mit Berechtigung **Zone → DNS → Bearbeiten** für diese Domain.
   3. Token in TRM-Craft einfügen (kommt in den Schlüsselbund des Systems), Domain und Subdomain eintragen, "Einrichten".
   4. TRM-Craft legt `A play.meinname.net` an (ohne Cloudflare-Proxy) und für Java `_minecraft._tcp.play` (SRV), damit man **ohne Port** joinen kann.
   5. Ändert sich deine öffentliche IP, wird der Eintrag automatisch aktualisiert.
5. **Bedrock:** unterstützt keine SRV-Einträge. Bedrock-Spieler brauchen Adresse **und** Port 19132.
6. **Geht keine Portfreigabe (CGNAT)?** Tunnel (playit.gg) starten, Link zum Verbinden öffnen und im playit.gg-Konto einen Tunnel auf den Server-Port anlegen.
7. Die **Join-Karte** oben zeigt die Adressen zum Kopieren und als QR-Code.

## Fernzugriff und Webseite

Alles läuft auf deinem PC, es gibt **keinen externen Server**. Die App bringt eine eigene Remote-API mit (HTTPS-REST + WebSocket), die nur
auf `127.0.0.1` lauscht. Deine TRM-Webseite spricht über einen **Cloudflare Tunnel** (`cloudflared`, kostenlos) mit ihr.

1. *Einstellungen → Fernzugriff → Cloudflare-Tunnel:* Cloudflare-API-Token speichern (Rechte: Konto → Cloudflare Tunnel: Bearbeiten, Zone → DNS: Bearbeiten, Konto: Lesen).
2. *Einstellungen → Fernzugriff:* einschalten, bei **Erlaubte Webseiten** deine TRM-Adresse eintragen (z. B. `https://trm.<deine-domain>`, nur diese Origin darf die API im Browser aufrufen).
3. **Tunnel einrichten:** Domain und Name eingeben (z. B. `craft` + `<deine-domain>`). Der Assistent legt Tunnel, Weiterleitung und DNS-Eintrag an, lädt `cloudflared`
   und startet ihn. Optional als **Dienst** (Windows-Dienst bzw. systemd), damit er auch ohne die App läuft.
4. **Koppeln:** Entweder zeigt die App einen Code (die Webseite sendet ihn an die API), oder die Webseite zeigt einen Code, den du in der App eingibst.
   Gekoppelte Geräte siehst du in der App und kannst sie jederzeit widerrufen. Der Fernzugriff lässt sich komplett ausschalten.

Alternative ohne Tunnel: Modus **Portfreigabe + eigenes Zertifikat** (Port am Router weiterleiten, PEM-Zertifikat z. B. von Let's Encrypt selbst erstellen).
Die App stellt **keine** Zertifikate automatisch aus.

- Der vollständige Vertrag (Kopplung, Sitzungen, REST, WebSocket, Ereignisse, Uploads, Fehlercodes, CORS, Versionierung) steht in
  [docs/remote-api.md](docs/remote-api.md), maschinenlesbar in [docs/remote-api.schema.json](docs/remote-api.schema.json)
  (ein Test vergleicht jede Antwort der App damit).
- `scripts/demo-site.mjs` spielt den Ablauf einer Webseite nach (Kopplung, Sitzung, Befehle, WebSocket, Upload).
- Der Fernzugriff ist **standardmäßig aus**.

## Sicherheit

- Passwörter, Schlüssel und Webhooks liegen im Schlüsselbund des Systems (Windows-Anmeldeinformationen, KWallet, GNOME-Schlüsselbund), nie im Klartext in einer Datei.
- Updates sind signiert. Die App installiert nichts, dessen Signatur nicht zum eingebauten Schlüssel passt.
- Downloads kommen nur von den offiziellen Adressen und nur über HTTPS. Nennt der Anbieter eine Prüfsumme, wird sie geprüft.
- Dateimanager, Mods, Uploads, Archive und SFTP bleiben im Ordner des Servers.
- Konsolen- und Spielerbefehle können keine weiteren Befehle einschleusen.
- Fernzugriff: standardmäßig aus, nur auf `127.0.0.1`, nur für die eingetragene Webseite, einmalige Kopplungscodes, Geräte-Token nur als Prüfwert gespeichert. Lokale Befehle (Fenster, Schlüssel, Pfade) sind aus der Ferne gesperrt.
- Administratorrechte braucht TRM-Craft nur für einzelne Schritte (Firewall, Dienst, Partition einbinden, alte System-Installation entfernen) und fragt dann jedes Mal.

**Wen ruft die App auf?** Die Anbieter der Server-Software (Mojang, PaperMC, Purpur, Fabric, Quilt, Forge, NeoForge, SpigotMC, GeyserMC, PocketMine), Adoptium (Java), Modrinth, Hangar, CurseForge (mit deinem Schlüssel), GitHub (Updates, playit, `cloudflared`), ipify.org (öffentliche IP), mc-heads.net (Spielerköpfe) und auf Knopfdruck mcsrvstat.us. Cloudflare, Discord und die KI-Erklärung nur, wenn du sie einrichtest.

## Grenzen

- **Kein gekauftes Zertifikat:** Windows warnt beim ersten Installieren.
- **Smart-Start** gibt es nur für Java-Server ohne Proxy.
- **Karte:** zeigt Spieler, kein Gelände. Gelände zeigt Dynmap als Plugin.
- **Bedrock unter Linux** und PocketMine gibt es nur für 64-Bit-Prozessoren von Intel und AMD.
- **Beenden der App** stoppt die Server sauber. Sollen sie weiterlaufen: Fenster schließen (Tray) oder unter Linux den Dienst einschalten.
- Was noch niemand auf echter Hardware geprüft hat, steht in [docs/TESTPLAN-MAX.md](docs/TESTPLAN-MAX.md).

## Versionsnummern

**Letzte Stelle** (2.2 → 2.2.1): jedes normale Update. **Mittlere Stelle** (2.2 → 2.3): nur größere Updates, dafür steht die Nummer in `release.toml`. **Erste Stelle:** nur auf ausdrücklichen Wunsch.
Die Pipeline rät nichts aus den Commits. Einzelheiten: [docs/release.md](docs/release.md#versionsnummern).

## Entwicklung

Rust (stabil), Node.js 22 und pnpm 10. Node braucht nur der Bau der Oberfläche, nicht die fertige App. Unter Debian/Ubuntu zusätzlich:

```bash
sudo apt install build-essential libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev libsoup-3.0-dev
```

```bash
pnpm install && pnpm dev
```

```bash
pnpm test && pnpm typecheck
```

```bash
pnpm package
```

```
crates/
  trm-app/       Alle Funktionen hinter einer Befehlsschnittstelle
  trm-desktop/   Fensterhülle (Tauri 2), Tray, Installer
  trm-platform/  Alles, was sich zwischen Windows und Linux unterscheidet
  trm-core/      Prozesse, Log-Auswertung, RCON, Smart-Start, Datenübernahme
  trm-java/      Java finden und laden
  trm-loaders/   Versionen und Downloads der Server-Software
  trm-errors/    Fehler-Assistent
  trm-sftp/      SFTP-Server
  trm-remote/    Protokoll, Rollen, Sperrliste des Fernzugriffs
apps/ui/         Oberfläche (React, Vite, Tailwind)
packages/core/   Typen und Befehlsliste, gemeinsam für Oberfläche und Rust
packages/servers/ Fehler-Datenbank und Prüfregeln (auch installierte Apps laden sie von hier nach)
e2e/             Klick-Test der echten App, Pakettests
```

Oberfläche und Webseite rufen dieselben Befehle auf (`packages/core/src/commands.ts`), jeder mit einer Mindestrolle.

Veröffentlicht wird durch einen Push auf `main`: [docs/release.md](docs/release.md). Stand des Umbaus auf Rust: [docs/PROGRESS-RUST.md](docs/PROGRESS-RUST.md).
