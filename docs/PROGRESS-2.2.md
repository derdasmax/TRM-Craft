# Fortschritt TRM-Craft 2.2

Auftrag: neues Logo unter Linux, stille Updates, acht neue Funktionen. Abgehakt wird erst, wenn es gebaut und getestet ist (Windows und Linux).

## 0. Versionsnummern
- [ ] Standard ist die letzte Stelle, die mittlere nur mit Eintrag in `release.toml`
- [ ] Anzeige „2.2“ statt „2.2.0“, README

## 1. Logo unter Linux
- [ ] Neuer Symbolname, alle Größen und SVG, Menüeintrag passt zur App-ID
- [ ] Caches, alte Reste, Tray, AppImage

## 2. Stille Updates
- [ ] Wächter: tauschen, starten, bei Fehler zurück
- [ ] Windows: kein Installer-Fenster, auch beim Sprung von 2.1
- [ ] Linux: Benutzer-Installation, Umzug vom `.deb`
- [ ] Alte System-Installation (MSI, `.deb`) entfernen
- [ ] CI-Test A → B und kaputtes Update

## 3. Fehlersuche
- [ ] Vorher
- [ ] Nachher

## 4. Neue Funktionen
- [ ] Discord-Bot
- [ ] Modpack für Freunde
- [ ] Test-Server
- [ ] Zweites Backup-Ziel
- [ ] Einstellungen als Formular
- [ ] Statistik
- [ ] Benachrichtigungen aufs Handy
- [ ] Welt vorgenerieren

## 5. Abschluss
- [ ] Leistung vorher/nachher
- [ ] Veröffentlicht
- [ ] ABSCHLUSS-2.2.md

## Entscheidungen

- **Symbol heißt jetzt `trm-craft-app`** statt `trm-craft`. KDE merkt sich Symbole nach ihrem Namen; ein neuer Name kann nicht aus einem alten Zwischenspeicher kommen.
- **Menüeintrag heißt weiter `TRM-Craft.desktop`.** Wer die App an die Taskleiste geheftet hat, behält sie dort. Das Fenster meldet sich jetzt mit derselben Kennung (`TRM-Craft`), vorher als `trm-craft`.
- **Linux: Programm in `~/.local/opt/trm-craft`** statt AppImage. Es braucht kein FUSE und ist mit 14 MB statt 90 MB geladen. Wer das AppImage benutzt, bekommt weiter AppImages, ebenso still.
- **Das `.deb` bleibt der Weg für die erste Installation**, weil es die nötigen Bibliotheken mitbringt. Beim ersten Start zieht sich die App selbst in den Benutzerordner um.
- **Windows: nur noch der eine Installer (`.exe`)**, kein MSI mehr. Das MSI installiert für alle Benutzer und braucht bei jedem Update Admin-Rechte. Wer es hat, bekommt mit dem nächsten Update die Benutzer-Installation.

- **Programm auf Größe statt Tempo gebaut** (`opt-level = "s"`), außer bei Prüfsummen, Verschlüsselung, Packen und Textsuche. Die acht Funktionen hätten sonst rund 5 MB mehr RAM gekostet.
- **Modpack für Freunde lässt reine Server-Werkzeuge weg** (Chunky, LuckPerms …), auch wenn Modrinth sie als „im Spiel möglich“ führt. Jede Mod lässt sich von Hand dazunehmen.
- **Kein Google Drive als Backup-Ziel.** Dafür müsste Max bei Google eine App anmelden und freigeben lassen. WebDAV, S3, USB-Stick und Netzlaufwerk gehen ohne das.
- **Backups werden vor dem Hochladen verschlüsselt**, mit einem zufälligen Schlüssel, den die App einmal zeigt. Übertragen wird nur, was sich geändert hat.
- **Der Server hält das Speichern der Welt nur kurz an.** Erst entsteht eine lokale Kopie, hochgeladen wird daraus.
- **Das Backup-Ziel lässt sich nicht aus der Ferne ändern.** Sonst könnte jemand mit einer gestohlenen Sitzung alle Welten zu sich schicken lassen.
- **Handy-Meldungen über ntfy statt eigener App.** Kostenlos, ohne Konto. Das Thema ist lang und zufällig, weil jeder mitliest, der es kennt.
- **Test-Server schlägt nur Mods, Plugins und Einstellungen vor.** Daten-Dateien von Plugins sind abgewählt, die Welt wird nie übernommen.
- **Modpack-Link mit 32 zufälligen Zeichen** und eigenem kleinen Dienst, der nur diese Seite ausliefert. Von außen geht er über den vorhandenen Tunnel.
- **Vorgenerieren mit Chunky** statt eigener Lösung: verbreitet, gepflegt, für alle Mod- und Plugin-Server.
- **Die Statistik zählt ab jetzt mit.** Die Spielzeiten von früher übernimmt sie aus dem Spielerverlauf, Laufzeit und Abstürze gibt es erst ab 2.2.

## Braucht Max

- Tests an echter Hardware und mit echten Konten: [TESTPLAN-MAX.md](TESTPLAN-MAX.md), Teil 5 und 6.
