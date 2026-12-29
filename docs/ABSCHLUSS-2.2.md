# Abschluss: TRM-Craft 2.2

TRM-Craft 2.2 aktualisiert sich still, zeigt unter Linux überall das neue Logo und hat acht neue Funktionen. Sie startet schneller und braucht weniger Speicher als 2.1.

## Neu

- **Stille Updates.** Die App lädt im Hintergrund, prüft die Signatur und tauscht sich beim nächsten Neustart aus. Kein Installer-Fenster, keine Passwort-Abfrage. Gemessen vom Schließen bis zum neuen Fenster: rund 2,3 s unter Windows, 0,5 s unter Linux. Startet die neue Version nicht, kommt die alte von selbst zurück.
- **Neues Logo unter Linux**: Startmenü, Taskleiste, Alt+Tab, Tray mit grünem Punkt, Benachrichtigungen, Verknüpfung, AppImage. Alte Symbole werden entfernt.
- **Versionsnummern**: Kleine Updates zählen die letzte Stelle hoch. Die mittlere Stelle ändert sich nur, wenn sie in `release.toml` eingetragen ist.
- **Discord-Bot**: Status, Spieler, Adresse, Starten und Stoppen nach Rollen, Live-Status, Chat-Brücke.
- **Modpack für Freunde**: Datei, Link und QR-Code für Prism Launcher und Modrinth App. Reine Server-Mods bleiben draußen.
- **Test-Server**: Kopie samt Welt, Änderungen einzeln übernehmen, vorher automatisch ein Backup.
- **Zweites Backup-Ziel**: verschlüsselt auf USB-Stick, Netzlaufwerk, WebDAV oder S3. Übertragen wird nur, was sich geändert hat.
- **Einstellungen von Plugins und Mods als Formular** für YAML, TOML, JSON und Properties. Kommentare in den Dateien bleiben erhalten.
- **Statistik**: Spieler am Tag, Stoßzeiten, aktivste Spieler, Laufzeit, Abstürze.
- **Meldungen aufs Handy** über ntfy oder als Discord-Nachricht, mit Ruhezeiten.
- **Welt vorgenerieren** mit Chunky: sofort, nachts oder wenn niemand online ist. Fortschritt auch auf der Live-Karte.

Alle neuen Funktionen gehen auch über den Fernzugriff ([remote-api.md](remote-api.md)). Ausgenommen ist, was nur am PC sicher ist: Backup-Ziel, Zugänge und der Fernzugriff selbst.

## Behobene Fehler

In bestehenden Teilen:

1. Linux zeigte das alte Logo aus dem Zwischenspeicher von KDE, und das Fenster passte nicht zum Menüeintrag
2. Updates öffneten unter Windows ein Installer-Fenster, auch beim Sprung von 2.1
3. Der Fernzugriff ließ sich aus der Ferne umstellen
4. Nach einem Umzug der App zeigte der Autostart auf die alte Stelle
5. Unter Linux meldete die App nach einem harten Ende bis zu 90 Sekunden lang „läuft bereits“
6. Wer Strg+K und sofort Esc drückte, hatte die Suche danach trotzdem offen

In den neuen Teilen, vor der Veröffentlichung gefunden:

7. Wer vom MSI kam, hatte danach eine Verknüpfung auf die alte Version
8. Zweites Backup: Eine große Datei, die während der Sicherung schrumpfte, fehlte ohne Hinweis
9. Vorgenerieren sprang nach einer Pause durch eine späte Meldung wieder auf „läuft“
10. Test-Server erschienen im Discord-Kanal für die Freunde
11. Chunky und andere Server-Werkzeuge landeten im Modpack für Freunde
12. Interne Ablage-Dateien von Plugins standen in der Liste der Einstellungen
13. Die neuen Funktionen kosteten zuerst 5 MB mehr RAM
14. Das Gebiet des Vorgenerierens ragte aus der Karte

## Leistung vorher und nachher

| | 2.1 | 2.2 |
|---|---|---|
| **Windows** | | |
| Start bis zum Fenster | 0,46 s | 0,37 s |
| Start bis zum Inhalt | 0,67 s | 0,59 s |
| RAM (alle Prozesse, privat) | 97,5 MB | 87,5 MB |
| CPU im Leerlauf (eines Kerns) | 0,38 % | 0,22 % |
| **Linux** | | |
| Start bis bedienbar | 466–643 ms | 381–415 ms |
| RAM (alle Prozesse, PSS) | 239–240 MB | 229–230 MB |
| CPU im Leerlauf (eines Kerns) | 0,30–0,45 % | 0,20–0,35 % |
| CPU im Tray (eines Kerns) | 0,1–0,25 % | 0,1–0,25 % |
| Programmdatei | 30,1 MB | 22,9 MB |

Beide Versionen liefen abwechselnd auf demselben Rechner. Der schnellere Start kommt daher, dass die App die Suchmuster ihrer Fehlerdatenbank erst vorbereitet, wenn ein Server läuft. Einzelheiten: [PERFORMANCE.md](PERFORMANCE.md).

## Geprüft

- 384 Rust-Tests, 76 Tests der Oberfläche und Skripte, `clippy` und ESLint ohne Warnung.
- 975 Layout-Prüfungen, 80 Klick-Prüfungen über alle Seiten (groß und kompakt), 148 Abläufe.
- Das echte Programm mit echtem Minecraft-Server auf Windows und Linux (GitHub-Rechner).
- 14 Server-Arten mit echten Downloads erstellt, gestartet und gestoppt, auf beiden Systemen.
- Vorgenerieren, Test-Server, Modpack und Einstellungen auf echten Paper- und Fabric-Servern, auf beiden Systemen.
- Zweites Backup-Ziel gegen einen echten S3- und WebDAV-Speicher.
- Update von Version zu Version samt kaputtem Update auf Windows und in Debian 13. Dabei sucht der Test alle paar Millisekunden nach fremden Fenstern.

Nach der Veröffentlichung mit den echten Dateien geprüft (Linux): Die veröffentlichte 2.1.0 findet 2.2.0 von selbst, lädt sie und bietet den Neustart an. Alle Signaturen passen zum Schlüssel in 2.1.0. Das `.deb` zieht beim ersten Start in den Benutzerordner um, Menüeintrag und Symbole zeigen das neue Logo, „Neu in 2.2“ steht im Update-Center.

**Ungeklärt:** Den Update-Test für Windows habe ich rund 50-mal laufen lassen. Zweimal blieb dabei der ganze GitHub-Rechner stehen; selbst das Zeitlimit von GitHub griff nicht mehr, und es gibt kein Protokoll. In den letzten 32 Läufen kam das nicht mehr vor. Ob es am Testrechner oder an der App lag, ist offen. Der Test läuft jetzt in vier Schritten, damit beim nächsten Mal die Stelle bekannt ist. Bleibt er bei einem Release hängen, wird nichts veröffentlicht.

**Nicht geprüft**, weil es hier nicht geht: echtes WildOS mit KDE und Wayland am Bildschirm, ein echter Discord-Server, ein echtes Handy, ein echter Minecraft-Client mit Prism Launcher.

## Braucht Max

Alles in [TESTPLAN-MAX.md](TESTPLAN-MAX.md), Teil 5 und 6. Die Kurzfassung:

1. **WildOS**: Das Update auf 2.2 fragt ein letztes Mal nach dem Passwort. Danach nachsehen, ob das neue Logo überall steht.
2. **Discord-Bot**: Bot bei Discord anlegen und das Token eintragen. Die App führt durch die Schritte.
3. **Handy**: ntfy installieren und den QR-Code scannen.
4. **Zweites Backup-Ziel**: Ziel wählen und den Schlüssel aufschreiben. Ohne ihn lässt sich nichts wiederherstellen.
5. **Modpack**: Einmal mit einem Freund im Prism Launcher ausprobieren.
