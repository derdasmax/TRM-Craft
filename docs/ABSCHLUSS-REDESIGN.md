# Abschluss: Redesign, Fehlersuche, Logo, Startanimation

TRM-Craft 2.1.0 hat ein neues Design auf allen Seiten, ein neues Logo und eine Startanimation. 59 Fehler sind behoben. Start, Speicher und Ruhelast sind nicht schlechter als bei 2.0.0.

## Leistung vorher und nachher

| | vorher (2.0.0) | nachher |
|---|---|---|
| **Windows** | | |
| Fenster sichtbar | 0,79 s | 0,73 s |
| Inhalt gezeichnet | 0,91 s | 0,86 s |
| RAM | 111,9 MB | 97,2 MB |
| CPU im Leerlauf | 0,53 % | 0,51 % |
| Installer / installiert | 8,0 / 28,1 MB | 7,7 / 26,7 MB |
| **Linux** | | |
| Start bis zum ersten Bild | 586 ms | 543 ms |
| Start bis bedienbar | 580 ms | 552 ms |
| RAM (alle Prozesse, PSS) | 242–246 MB | 242–243 MB |
| CPU im Leerlauf (eines Kerns) | 1,35–1,70 % | 0,35–0,50 % |
| Programmdatei | 33,3 MB | 30,1 MB |

Einzelheiten und Messweg: [PERFORMANCE.md](PERFORMANCE.md).

## Was am Design neu ist

- **Seitenleiste** groß mit Namen oder kompakt mit Symbolen. Sie passt sich dem Fenster an, Strg+B wechselt.
- **Titelleiste** mit CPU und RAM. Ein Klick zeigt Speicherplatz, Upload, Akku, Temperatur und jeden Server.
- **Dashboard** mit verschiebbaren Kacheln: Live-Karte, Adresse zum Joinen, Probleme, Server.
- **Serverseite** mit Konsole, Spielern und Werten auf einen Blick, weitere Reiter unter „Mehr“.
- **Netzwerk und Mods** als eigene Seiten für alle Server.
- **Hell und dunkel** mit geprüftem Kontrast, Skalierung von 100 bis 200 %.
- **Logo** überall: Programm, Installer, Taskleiste, Tray, App.
- **Startanimation** voll (2,1 s) nach Installation und Update, sonst kurz (0,6 s). Abschaltbar, Klick oder Taste überspringt sie.

Bilder: [vorher](screenshots/vorher), [nachher](screenshots/nachher). Videos: [voll](screenshots/startanimation-voll.mp4), [kurz](screenshots/startanimation-kurz.mp4).

**Benutzte Skills:** apple-design, frontend-design, emil-design-eng, animate, review-animations.

## Geprüft

- 337 Rust-Tests, 69 Tests der Oberfläche und Skripte, `clippy` und ESLint ohne Warnung, Lizenzen und bekannte Lücken mit `cargo deny`.
- 794 Layout-Prüfungen: jede Seite in 23 Größen, Farben und Skalierungen.
- 107 Abläufe und ein Klick auf jeden Knopf, groß und kompakt.
- Das echte Programm mit echtem Minecraft-Server auf Windows und Linux (GitHub-Rechner).
- Vergleich mit 2.0.0 auf demselben Windows-Rechner bei jedem Bau. Ist die neue Version langsamer oder hungriger, wird nichts veröffentlicht.
- Update von 1.1.0 und von 2.0.0 unter Windows, Installation in einem frischen Debian 13.

## Behobene Fehler

1. Wiederherstellen löschte Backups, deren Ordner im Server lag
2. Smart-Start stoppte Server trotz Spielern mit Präfix („[Admin] Steve“)
3. Bedrock startete unter Linux nach einer Wiederherstellung nicht
4. Server konnte mitten im eigenen Backup starten
5. Eine gesperrte Datei ließ unter Windows das ganze Backup scheitern
6. `server.properties` in alter Kodierung wurde als leer gelesen und überschrieben
7. Eine bekannte gefährliche JAR kam beim zweiten Mal durch
8. Abgebrochenes Schreiben leerte `server.properties`
9. Zwei gleichzeitig angelegte Server bekamen denselben Port
10. Nach einem Absturz der App liefen Server unbemerkt weiter
11. Stoppen während der Startvorbereitung wirkte nicht
12. Status blieb auf „Stoppt“ hängen
13. Server startbar, während sein Modpack noch lädt
14. Abgebrochene Datenübernahme hinterließ halbe Dateien als fertig
15. Papierkorb nach Umzug des Datenordners oder bei Dual-Boot unbrauchbar
16. Große Downloads brachen nach 15 Minuten ab
17. Serverstart wartete auf fremde Java-Downloads
18. Geplante Backups stauten sich
19. Eine Chatzeile konnte den Neustart nach einem Absturz verhindern
20. Schlafender Server lauschte nach Portänderung am alten Port
21. `/me joined the game` erzeugte einen Phantom-Spieler
22. Interner Ordner `.trm` über SFTP erreichbar
23. Nutzer mit Leserecht bekamen Admin-Ereignisse
24. Fernzugriff startete auf demselben Port nicht neu
25. Cloudflare-Tunnel blieb nach einem Absturz aus
26. Nach Portwechsel zeigten playit, Domain und Tunnel auf den alten Port
27. Beenden im Update-Countdown installierte und öffnete die App wieder
28. SFTP-Upload ohne Abschluss umging den Sicherheitscheck
29. SFTP-Einstellung „nur Heimnetz/Tailscale“ wirkte nicht
30. Upload ließ sich beim Ablegen neu beginnen
31. Befehle liefen nach dem Abmelden weiter
32. Unbegrenzt viele wartende Befehle möglich
33. Ein Browser, der nicht liest, hielt die Verbindung fest
34. Gesperrter Schlüsselbund führte zu neuem SFTP-Schlüssel
35. playit legte Tunnel mehrfach an
36. Manueller Rollback wurde sofort rückgängig gemacht
37. Farben und Filter der Konsole wirkten bei Paper und Bedrock nie
38. Eigene Meldungen „Automatisch behoben“ erschienen als Fehler
39. Schwarzer Bildschirm nach dem Erstellen (altes Problem)
40. Leere Seiten nach schnellem Wechsel (altes Problem)
41. Flackern bei Live-Werten (altes Problem)
42. Nicht klickbare Menüs (altes Problem)
43. Spieler nicht erkannt (altes Problem)
44. Java-Installation (altes Problem)
45. Wächter gegen leere Seiten baute die Seite unter dem Startbild neu auf
46. Gelöschte Server blieben mit Konsole und Verlauf im Speicher
47. Konsole wurde bei tausenden Zeilen langsam
48. Karte, Spielerliste und Messwerte liefen bei verstecktem Fenster weiter
49. Escape schloss mehrere Dialoge auf einmal
50. Zahlenfelder sprangen beim Tippen („10“ wurde zu „1“ und löschte Backups)
51. Löschen von Mods, Backups, Zeitplänen und Bannen ohne Rückfrage
52. Späte Antworten überschrieben neuere (Suche, Versionsliste, Sicherheit)
53. Unbehandelte Fehler bei ausgefallenen Diensten
54. Zahlen und Zeiten folgten dem System statt der App-Sprache
55. Zeitplan nahm 0, leere und unsinnige Angaben an
56. „Alles aktualisieren“ hörte beim Suchen zu früh auf
57. Text zu schwach lesbar oder abgeschnitten (heller Modus, Plaketten)
58. Suche verlor die ersten Buchstaben, wenn man nach Strg+K sofort tippte
59. Fehlende Schrift beim ersten Zeichnen hielt den Start unter Linux um bis zu 200 ms auf

## Braucht Max

- Einmal auf dem eigenen Windows-PC ansehen: Startanimation, Taskleiste und Unschärfe auf einer echten Grafikkarte. Hier gab es nur Rechner ohne Grafikkarte.
- WildOS, Dual-Boot und ein Beitritt mit einem echten Minecraft-Spiel konnten hier nicht getestet werden.
- Der playit-Tunnel ist nicht mit einem echten Konto getestet.
