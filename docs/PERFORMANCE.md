# Leistung: vorher und nachher

## 2.2 gegen 2.1

Beide Versionen liefen abwechselnd auf demselben Rechner mit gleichen Daten. Acht neue Funktionen sind dazugekommen, trotzdem startet 2.2 schneller und braucht weniger RAM.

**Linux** (4 Kerne, Xvfb, keine Grafikkarte; je 3 Durchgänge, Median aus je 7 Starts)

| Wert | 2.1 | 2.2 |
|---|---|---|
| Start bis zum ersten Bild | 470–654 ms | 388–423 ms |
| Start bis bedienbar | 466–643 ms | 381–415 ms |
| RAM (alle Prozesse, PSS) | 239–240 MB | 229–230 MB |
| CPU im Leerlauf (eines Kerns) | 0,30–0,45 % | 0,20–0,35 % |
| CPU im Tray (eines Kerns) | 0,1–0,25 % | 0,1–0,25 % |
| Programmdatei | 30,1 MB | 22,9 MB |

Der Testrechner schwankt stark, deshalb stehen hier Spannen. In jedem der drei Durchgänge war 2.2 schneller.

**Windows** (GitHub-Rechner mit Windows Server, installierte Versionen im Wechsel)

| Wert | 2.1 | 2.2 |
|---|---|---|
| Start bis zum Fenster (Median aus 12) | 0,46 s | 0,37 s |
| Start bis zum Inhalt (Median aus 8) | 0,67 s | 0,59 s |
| RAM (privat, alle Prozesse) | 97,5 MB | 87,5 MB |
| CPU im Leerlauf (Mittel aus 4 Minuten) | 0,38 % | 0,22 % |

**Klein statt schnell gebaut.** Mit den neuen Funktionen war das Programm zuerst 32,2 MB groß und brauchte 5 MB mehr RAM. Jetzt baut der Compiler auf Größe (`opt-level = "s"`), nur Prüfsummen, Verschlüsselung, Packen und Textsuche weiter auf Tempo. Ein Backup von 240 MB dauert unverändert rund 1,6 s.

**Muster erst übersetzen, wenn sie gebraucht werden.** Bisher bereitete die App bei jedem Start alle Suchmuster der Fehlerdatenbank vor, und das zweimal. Das passiert jetzt bei der ersten Suche im Log eines Servers. Es spart rund 90 ms beim Start und, solange kein Server läuft, 10 MB RAM.

## 2.1 gegen 2.0

„Vorher“ ist TRM-Craft 2.0.0 (Stand vor dem Redesign), „nachher“ das Redesign. Beide liefen abwechselnd auf demselben Rechner.

### Linux

Testrechner ohne Grafikkarte (4 Kerne, Xvfb, Bild wird vom Prozessor gezeichnet). Auf echten PCs sind die Werte niedriger, das Verhältnis zählt.
Median aus 21 Starts, RAM und CPU aus je 3 Messungen.

| Wert | vorher | nachher |
|---|---|---|
| Start bis zum ersten Bild | 586 ms | 543 ms |
| Start bis bedienbar | 580 ms | 552 ms |
| RAM (alle Prozesse, PSS) | 242–246 MB | 242–243 MB |
| CPU im Leerlauf (eines Kerns) | 1,35–1,70 % | 0,35–0,50 % |
| CPU im Tray (eines Kerns) | 0,5 % | 0,3 % |
| Programmdatei | 33,3 MB | 30,1 MB |

Dashboard mit zwei laufenden Servern, gemessen in Chromium über alle Prozesse: 0,7 % statt 7,6 % (Ziel unter 3 %).

Dauertest (wie der Tray-Wert mit einem Stand kurz vor den letzten Feinheiten): 60 Minuten offen, alle 5 Minuten gemessen. Nach 5 Minuten 241 MB, nach 60 Minuten 239 MB, dazwischen 239–242 MB. Ein einzelner Wert lag bei 169 MB, die Ursache ist nicht geklärt.

Speicherlecks: 49 Runden durch alle Seiten und Reiter lassen gleich viele Elemente und Listener zurück (`e2e/ui/speicher.mjs`, läuft in der CI).

### Windows

Windows-Rechner von GitHub ohne Grafikkarte. 2.0.0 und die neue Version liefen abwechselnd mit gleichen Daten: Fenster als Median aus 12 Starts, Inhalt aus 8, RAM aus 4 Messungen, CPU als Mittel aus 4 Minuten.

| Normaler Start (ein Server in der Liste) | vorher (2.0.0) | nachher |
|---|---|---|
| Fenster sichtbar | 0,79 s | 0,73 s |
| Inhalt gezeichnet | 0,91 s | 0,86 s |
| RAM (privat, alle Prozesse) | 111,9 MB | 97,2 MB |
| CPU im Leerlauf (eines Kerns) | 0,53 % | 0,51 % |
| Installer | 8,0 MB | 7,7 MB |
| Installiert | 28,1 MB | 26,7 MB |

Mit offenem Willkommen-Dialog: Fenster 0,47 statt 0,52 s, Inhalt 0,77 statt 0,93 s, RAM 99,5 statt 108,7 MB, CPU 0,36 statt 0,47 %.

Der RAM von 2.0.0 schwankt zwischen den Läufen (rund 100 bis 130 MB), der neue liegt bei 97 bis 104 MB. Der CPU-Unterschied ist kleiner als die Schwankung, das gilt als gleich gut. „Inhalt gezeichnet“ heißt: Die App steht, das kurze Logo fliegt noch gut eine halbe Sekunde darüber. Klicks gehen dabei schon durch.

Ziele: bedienbar unter 1,2 s und RAM unter 100 MB erreicht. Nicht erreicht sind das erste Bild unter 0,3 s und 0,4 % CPU im Leerlauf, beides gemessen auf diesem Rechner ohne Grafikkarte. Minimiert wurde unter Windows nicht gemessen, unter Linux sind es im Tray 0,3 %.

### Was den Unterschied macht

- **Schrift wird vorgeladen.** Fehlte sie beim ersten Zeichnen, suchte das System erst nach Ersatzschriften. Das kostete unter Linux bis zu 200 ms.
- **Kurzes Startbild kostet keine Zeit.** Erst baut sich die Oberfläche auf, dann erscheint das Fenster mit dem Logo darüber. Klicks gehen sofort durch.
- **Leistungsanzeige zeichnet nur, wenn sich eine sichtbare Zahl ändert.** Ein animierter Ring in der Titelleiste hatte zwischendurch 5 % eines Kerns gekostet.
- **Dialoge haben eine deckende Fläche.** Die Unschärfe dahinter wurde bei jeder neuen CPU-Zahl neu gerechnet und kostete unter Windows rund 0,5 % eines Kerns.
- **Der grüne Punkt pulsiert nicht mehr.** Die Daueranimation war mit laufenden Servern fast die ganze Ruhelast.
- **Upload, Speicherplatz, Akku und Temperatur** misst die App nur, solange die Leistungsanzeige offen ist.
- **Der Hauptteil der Oberfläche lädt zusammen mit der Seite**, nicht erst eine Runde später.
- **WebView2 läuft ohne Hintergrunddienste**, die die App nicht braucht.
- **Seiten laden erst, wenn die Maus oder der Fokus auf ihrem Eintrag steht**, nicht alle auf Vorrat.
- **Das Programm wird beim Bauen als Ganzes optimiert** (`lto = "fat"`) und ist dadurch 3 MB kleiner.
- **Verdeckt oder minimiert misst die App nichts** und sendet keine Werte an die Oberfläche.

## Selbst messen

```bash
node scripts/messen.mjs <programm> --name nachher --laeufe 7
```

Unter Linux ohne Bildschirm:

```bash
dbus-run-session -- xvfb-run -a -s "-screen 0 1400x900x24" node scripts/messen.mjs target/release/trm-desktop --grenzen
```

## Grenzen in der CI

- Linux (`rust.yml`, Schritt „leistung“): bedienbar unter 2,5 s, RAM unter 290 MB, CPU im Leerlauf unter 2 %. Die Grenzen sind weit, weil die Rechner von GitHub schwanken.
- Windows (`pakete.yml`, `e2e/vergleich-windows.ps1`): die veröffentlichte 2.1.0 und die neue Version laufen abwechselnd auf demselben Rechner, vier Runden mit gleichen Daten. Erlaubt sind beim Start 5 % + 0,02 s, beim RAM 3 % und bei der CPU 0,2 Prozentpunkte mehr, das gleicht Schwankungen aus. Darüber wird nichts veröffentlicht.
