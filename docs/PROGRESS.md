# Fortschritt

Legende: [x] gebaut UND getestet · [ ] offen

## Neue Aufgabe: Tray-Menü + Schnellansicht
- [x] T1 Positionierung (reine Funktion + Unit-Tests: alle Taskleisten-Seiten, Skalierung, mehrere Monitore)
- [x] T2 Popup-Fenster (rahmenlos, Mica/Acrylic, Fallback), Events an Popups, Fokusverlust/Esc schließt
- [x] T3 Tray-Menü (Einträge, Server-Liste mit Start/Stopp, Trennlinien, Tastatur, Hell/Dunkel, Animation)
- [x] T4 Schnellansicht (Server, Join-Adresse, Probleme, Update, Mini-Karte, Befehlsfeld, App öffnen)
- [x] T5 Tray-Icon (hell/dunkel, Status-Punkt, Tooltip), Links-/Doppelklick, globales Tastenkürzel (einstellbar)
- [x] T6 E2E-Test Tray/Schnellansicht

## Roadmap v1.0
- [x] R1 Bug A, Bug B
- [x] R2 Error-Assistent
- [x] R3 Smart-Start
- [x] R5 Live-Karte (Positionen)
- [x] R6 Speicher-Aufräumer
- [x] R7 Mod-Sicherheitscheck
- [x] R8 Benchmark
- [x] R9 Einstellungen neu
- [x] R4a Befehle in normaler Sprache, Absturzmelder, Erststart-Assistent, Discord, Einladungskarte/QR, Diagnose, Gesundheitsampel, Laptop-Modus
- [x] R4b Zeitmaschine (eigene Ansicht)
- [x] R4c Spielerprofile (Statistik-Seite)
- [x] R4d Saubere Deinstallation (Rückfrage)
- [x] R4e Leistungs-Assistent
- [x] R5b Live-Karte auf dem Dashboard + Geländekacheln
- [x] R10 Redesign (Design-System v2, Dashboard, Seitenleiste, Hell-Modus), Logo-Entwürfe in docs/design
- [x] R11 Änderungsansicht, README
- [x] Platzhalter-Suche (nur legitime `.catch(() => {})` und HTML-`placeholder`-Attribute), Klick-Test aller Menüpunkte (`e2e/clickall.e2e.mjs`, 355 Klicks)
- [x] Release (Branch nach main, Version aus den Commits)

## Braucht Max
- **Tray unter echtem Windows 11 ansehen:** Position über dem Symbol bei verschiedenen Taskleisten-Seiten, Monitoren und 100–200 % Skalierung, Mica/Acrylic-Optik und das Verhalten beim Klick auf das Symbol konnten hier nicht gesehen werden (Linux, ohne Fenstermanager). Die Positionsrechnung ist mit Unit-Tests für alle Taskleisten-Seiten abgedeckt; die Tray-Bounds von Electron unter Windows (DIP/physisch) sind unbestätigt.
- **Deinstaller:** Die Rückfrage (`apps/desktop/build/installer.nsh`) wird erst im Windows-Build kompiliert. Bitte einmal deinstallieren und prüfen.
- **Icon-Cache von Windows:** Nach dem Update kann Explorer/Startmenü das alte Icon zeigen (Neustart hilft).
- **Echtes Beitreten (Paper/Fabric/NeoForge/Bedrock)**, echtes playit.gg-Konto, Modrinth/CurseForge mit eigenen Schlüsseln: nur mit deinem Konto/Spiel prüfbar.
- **Logo-Wahl:** Entwurf A (Würfel) gewählt und eingebaut; falls du B oder C willst, sag Bescheid (`docs/design/`).

## Webseite (Stand v1.1)
Die TRM-Seite nutzt seit 1.1 Fehler-Assistent, Aufräumer, Sicherheitscheck, Diagnose, Benchmark und SFTP-Verwaltung per Fernzugriff (Rolle `admin`). Siehe `docs/remote-api.md`, Abschnitt „Welche Befehle aus der Ferne gehen“.
