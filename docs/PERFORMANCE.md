# Leistung: vorher und nachher

„Vorher“ ist TRM-Craft 2.0.0 (Stand vor dem Redesign), „nachher“ das Redesign. Beide liefen abwechselnd auf demselben Rechner.

## Linux

Testrechner ohne Grafikkarte (4 Kerne, Xvfb, Bild wird vom Prozessor gezeichnet). Auf echten PCs sind die Werte niedriger, das Verhältnis zählt.
Median aus 21 Starts, RAM und CPU aus je 3 Messungen.

| Wert | vorher | nachher |
|---|---|---|
| Start bis zum ersten Bild | 550 ms | 505 ms |
| Start bis bedienbar | 536 ms | 502 ms |
| RAM (alle Prozesse, PSS) | 244–246 MB | 239–246 MB |
| CPU im Leerlauf (eines Kerns) | 0,4–1,8 % | 0,4–0,6 % |
| Programmdatei | @V@ MB | @N@ MB |

## Windows

@WIN@

## Was den Unterschied macht

- **Schrift wird vorgeladen.** Fehlte sie beim ersten Zeichnen, suchte das System erst nach Ersatzschriften. Das kostete unter Linux bis zu 200 ms.
- **Kurzes Startbild kostet keine Zeit.** Erst baut sich die Oberfläche auf, dann erscheint das Fenster mit dem Logo darüber. Klicks gehen sofort durch.
- **Leistungsanzeige zeichnet nur, wenn sich eine sichtbare Zahl ändert.** Ein animierter Ring in der Titelleiste hatte zwischendurch 5 % eines Kerns gekostet.
- **Seiten laden erst, wenn die Maus oder der Fokus auf ihrem Eintrag steht**, nicht alle auf Vorrat.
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
- Windows (`pakete.yml`, `e2e/paket-windows.ps1`): 2.0.0 und die neue Version laufen nacheinander auf demselben Rechner. Ist die neue langsamer oder braucht sie mehr RAM oder CPU (mit etwas Spielraum für Schwankungen), wird nichts veröffentlicht.
