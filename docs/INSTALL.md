# TRM-Craft installieren

Welches System benutzt du?

<table>
<tr>
<td width="50%" align="center" valign="top">

### 🪟 Windows

Windows 10 oder 11, 64 Bit

**[⬇ Installer herunterladen](https://github.com/derdasmax/TRM-Craft/releases/latest)**<br>
Datei: `TRM-Craft-Setup-<Version>.exe`

[Zur Anleitung](#windows)

</td>
<td width="50%" align="center" valign="top">

### 🐧 Linux – WildOS

WildOS, Debian 13 und Verwandte, 64 Bit

**[⬇ Paket herunterladen](https://github.com/derdasmax/TRM-Craft/releases/latest)**<br>
Datei: `trm-craft_<Version>_amd64.deb`

[Zur Anleitung](#linux--wildos)

</td>
</tr>
</table>

Beides auf einem PC? Installiere TRM-Craft auf jedem System einzeln und lies danach [DUALBOOT.md](DUALBOOT.md).

Beim ersten Start fragt TRM-Craft nach dem System. Wählst du das falsche, sagt es dir das und zeigt den Link zur richtigen Datei.

---

## Windows

1. Lade `TRM-Craft-Setup-<Version>.exe` von der [Release-Seite](https://github.com/derdasmax/TRM-Craft/releases/latest).
2. Starte die Datei. Windows zeigt eine blaue Warnung, weil das Programm kein gekauftes Zertifikat hat: **Weitere Informationen → Trotzdem ausführen**.
3. Fertig. Administratorrechte sind nicht nötig, TRM-Craft wird nur für dein Benutzerkonto installiert.

**Fehlt „WebView2“?** Windows 11 bringt es mit. Unter Windows 10 lädt der Installer es bei Bedarf selbst nach.

**Für Admins:** Es gibt zusätzlich ein MSI-Paket (`TRM-Craft-<Version>.msi`). Es installiert für alle Benutzer.

### Du hast schon TRM-Craft 1.x

Du musst nichts herunterladen. Die alte App findet Version 2 wie jedes andere Update. Dabei passiert Folgendes:

- Laufende Server bekommen eine Chat-Warnung, werden gestoppt und danach wieder gestartet.
- Die alte Version wird entfernt. Server, Welten, Backups und Einstellungen bleiben genau dort, wo sie sind.
- Vor der ersten Änderung legt TRM-Craft eine Sicherung der Einstellungen und Listen an (`%APPDATA%\TRM-Craft\migration`).
- Danach zeigt die App einen Bericht: welche Server da sind, welche gespeicherten Schlüssel übernommen wurden und welche du neu eintragen musst.

### Wo liegen meine Daten?

| Was | Wo |
|---|---|
| Server, Welten, Backups, Einstellungen | `%APPDATA%\TRM-Craft` |
| Java und andere geladene Programme | `%LOCALAPPDATA%\TRM-Craft\tools` |
| Passwörter und Schlüssel | Windows-Anmeldeinformationen |

Beim Deinstallieren wirst du gefragt, ob die Server gelöscht werden sollen. Ohne ausdrückliches Ja bleiben sie.

---

## Linux – WildOS

### Der einfache Weg: das Paket

1. Lade `trm-craft_<Version>_amd64.deb` von der [Release-Seite](https://github.com/derdasmax/TRM-Craft/releases/latest).
2. Installiere es mit einem Doppelklick oder im Terminal:

   ```bash
   sudo apt install ./Downloads/trm-craft_*_amd64.deb
   ```

3. Starte **TRM-Craft** über das Startmenü.

### Updates zusammen mit dem System

Mit dieser Paketquelle kommt TRM-Craft über die normale Systemaktualisierung. Sie ist signiert.

> Die Paketquelle gibt es, sobald in einem Release die Datei `InRelease` liegt. Fehlt sie, aktualisiert sich TRM-Craft trotzdem selbst, siehe unten.

```bash
sudo curl -fsSL -o /usr/share/keyrings/trm-craft.gpg https://github.com/derdasmax/TRM-Craft/releases/latest/download/trm-craft-archive-keyring.gpg
```

```bash
sudo tee /etc/apt/sources.list.d/trm-craft.sources > /dev/null <<'QUELLE'
Types: deb
URIs: https://github.com/derdasmax/TRM-Craft/releases/latest/download/
Suites: ./
Signed-By: /usr/share/keyrings/trm-craft.gpg
QUELLE
```

```bash
sudo apt update && sudo apt install trm-craft
```

Ohne Paketquelle lädt die App ihre Updates selbst, prüft die Signatur und fragt beim Installieren nach deinem Passwort.

### Ohne Installation: AppImage

```bash
chmod +x TRM-Craft-*-x86_64.AppImage && ./TRM-Craft-*-x86_64.AppImage
```

Auf gehärteten Systemen kann das AppImage scheitern. Nimm dann das `.deb`:

| Meldung | Grund | Lösung |
|---|---|---|
| `Permission denied`, obwohl die Datei ausführbar ist | Der Ordner ist mit `noexec` eingebunden | Datei in einen anderen Ordner legen oder das `.deb` benutzen |
| `fuse: …` oder `Cannot mount AppImage` | FUSE fehlt oder ist gesperrt | Mit `APPIMAGE_EXTRACT_AND_RUN=1 ./TRM-Craft-….AppImage` starten oder das `.deb` benutzen |

### TRM-Craft auf gehärteten Systemen

- **`noexec`:** TRM-Craft führt nichts aus `/tmp` aus. Java, PHP und `cloudflared` liegen unter `~/.local/share/trm-craft/tools`. Ist auch dein persönlicher Ordner mit `noexec` eingebunden, können Server nicht starten. Der Error-Assistent erkennt das und sagt, welcher Ordner betroffen ist.
- **AppArmor:** Es liegt kein eigenes Profil bei. Debian beschränkt nur Programme, für die ein Profil existiert, und für TRM-Craft, Java, den Bedrock-Server und playit gibt es keines. Ein eigenes Profil würde also nichts freischalten. Blockiert deine Installation doch etwas, steht es hier:

  ```bash
  sudo journalctl -k --since "1 hour ago" | grep -i apparmor
  ```

- **Firewall:** Für `ufw` und `firewalld` legt TRM-Craft Regeln an, aber nur auf Knopfdruck und mit deinem Passwort. Eigene `nftables`-Regeln ändert es nicht, sondern sagt dir, welchen Port du dort erlauben musst.
- **Kein `sudo`:** Starte TRM-Craft nie als root. Wenn es Rechte braucht, fragt es über das normale Passwort-Fenster.

### Server ohne Anmeldung laufen lassen

*Einstellungen → System & Dual-Boot → Autostart → Als Dienst*. TRM-Craft läuft dann als `systemd`-Dienst deines Benutzers, auch wenn niemand angemeldet ist.

### Wo liegen meine Daten?

| Was | Wo |
|---|---|
| Server, Welten, Backups | `~/.local/share/trm-craft` |
| Einstellungen | `~/.config/trm-craft` |
| Java und andere geladene Programme | `~/.local/share/trm-craft/tools` |
| Passwörter und Schlüssel | KWallet bzw. GNOME-Schlüsselbund |

### Entfernen

```bash
sudo apt remove trm-craft
```

Server, Welten und Einstellungen bleiben dabei erhalten.
