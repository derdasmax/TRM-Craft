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

## Braucht Max

