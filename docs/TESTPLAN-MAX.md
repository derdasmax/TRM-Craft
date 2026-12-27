# Testplan für Max

Alles hier konnte **nicht** automatisch geprüft werden, weil es echte Hardware, echte Konten oder echte Spieler braucht.
Geh der Reihe nach durch. Die Punkte in Teil 1 zuerst, sie schützen deine Daten.

Klappt etwas nicht: *Probleme → Bericht kopieren* und schreib dazu, bei welcher Nummer es war.

**Vorher:** Kopiere `%APPDATA%\TRM-Craft` einmal komplett auf ein anderes Laufwerk.

## Teil 1: Umstieg unter Windows (ca. 20 Minuten)

1. **Update aus der alten App.** Starte in TRM-Craft 1.1.0 einen Server. Dann *Updates → Nach Updates suchen → installieren*.
   Erwartet: Chat-Warnung im Spiel, Server stoppt, die neue App öffnet sich von selbst, der Server läuft wieder.
2. **Bericht.** Oben steht ein Hinweis mit der Zahl der übernommenen Server. Stimmt die Zahl? Wird ein Schlüssel als nicht übernommen genannt, trag ihn neu ein.
3. **Alte Version weg.** In *Windows-Einstellungen → Apps* gibt es genau einen Eintrag „TRM-Craft“.
4. **Deine echte Welt.** Starte deinen wichtigsten Server und tritt bei. Bauwerke, Inventar und Plugins wie vorher?
5. **Tray.** Fenster schließen: Der Server läuft weiter. Linksklick auf das Symbol neben der Uhr öffnet die Schnellansicht, Rechtsklick das Menü. Klick jeden Eintrag einmal an.
6. **`Strg+Alt+M`** öffnet die Schnellansicht auch, wenn du gerade im Spiel bist.
7. **Zwei Bildschirme** (falls vorhanden): Menü und Schnellansicht erscheinen auf dem richtigen Bildschirm, nichts ist abgeschnitten.
8. **Autostart.** *Einstellungen → System & Dual-Boot → Bei der Anmeldung*, PC neu starten. TRM-Craft startet im Tray.
9. **Firewall.** *Server → Netzwerk → Regeln anlegen*. Windows fragt einmal nach. Danach steht dort „erlaubt“.
10. **Energie.** Beim Laptop das Netzteil ziehen: Der Laptop-Modus meldet sich.

## Teil 2: Mit Freunden spielen (ca. 20 Minuten)

11. **Java von außen.** Ein Freund tritt über playit.gg oder Tailscale bei. Er erscheint in der Spielerliste, nach dem Verlassen verschwindet er.
12. **Bedrock.** Server mit „Bedrock“ anlegen, mit dem Handy im gleichen WLAN beitreten.
13. **PocketMine.** Server mit „PocketMine“ anlegen, mit dem Handy beitreten. Dieser Teil ist ganz neu.
14. **Crossplay.** Paper-Server mit Crossplay anlegen, mit PC und Handy gleichzeitig beitreten.
15. **Smart-Start.** Einschalten, warten bis der Server schläft, dann beitreten. Er wacht auf, beim zweiten Versuch bist du drin.
16. **Zeitplan.** Neustart in 6 Minuten planen und im Spiel bleiben: Kommt die Vorwarnung im Chat?
17. **Webseite.** TRM-Seite öffnen, PC koppeln, Server von dort starten und stoppen, einen Befehl senden, eine Datei hochladen.
18. **Cloudflare-Tunnel und Domain** (falls du sie nutzt): Assistent einmal durchgehen, von außen beitreten.
19. **SFTP.** Mit WinSCP oder FileZilla verbinden, eine Datei hoch- und herunterladen.

## Teil 3: WildOS (ca. 30 Minuten)

20. **Installieren** mit dem `.deb` nach [INSTALL.md](INSTALL.md#linux--wildos). Eintrag im Startmenü vorhanden?
21. **Erster Start.** Zwei Karten erscheinen, „Linux – WildOS“ ist vorgeschlagen. Wähl absichtlich „Windows“: Es kommt eine verständliche Meldung.
22. **Server.** Paper-Server anlegen, starten, beitreten. Danach dasselbe mit Bedrock.
23. **Härtung.** Danach im Terminal prüfen, ob etwas blockiert wurde. Erwartet: keine Zeile zu `trm-craft`, `java` oder `bedrock_server`.

    ```bash
    sudo journalctl -k --since "1 hour ago" | grep -iE "apparmor.*denied"
    ```

    ```bash
    findmnt -O noexec
    ```

24. **AppImage.** Herunterladen, ausführbar machen, starten. Notier, ob es ohne Zusatz läuft oder nur mit `APPIMAGE_EXTRACT_AND_RUN=1`.
25. **Symbol in der KDE-Leiste.** Links- und Rechtsklick. Unter Wayland darf das Menü an einer anderen Stelle aufgehen als unter Windows, aber es muss vollständig sichtbar sein.
26. **Tastenkürzel** `Strg+Alt+M` unter Wayland. KDE darf einmal nach Erlaubnis fragen.
27. **Als Dienst.** *System & Dual-Boot → Als Dienst*, PC neu starten, **nicht** anmelden. Kann ein Freund beitreten?
28. **KWallet.** Einen CurseForge-Schlüssel speichern, App neu starten: Er ist noch da.
29. **Paketquelle** (sobald eingerichtet): `sudo apt update` läuft ohne Warnung zu TRM-Craft.
30. **Aussehen.** Schrift scharf, nichts abgeschnitten, Verschieben und Größe ändern des Fensters geht. Auch bei 125 % und 150 % Skalierung.

## Teil 4: Dual-Boot (ca. 30 Minuten)

Nach [DUALBOOT.md](DUALBOOT.md) einrichten. **Vorher eine Sicherung der Server machen.**

31. Unter Windows die gemeinsame Partition einrichten. Alle Server sind noch da.
32. Windows ganz herunterfahren, Linux starten, dieselbe Partition wählen. Dieselben Server erscheinen.
33. Unter Linux einen Server starten, etwas bauen, stoppen, herunterfahren.
34. Unter Windows denselben Server starten: Das Bauwerk ist da.
35. Bedrock-Server auf beiden Systemen starten. Beim ersten Mal lädt TRM-Craft das passende Programm nach.
36. **Schnellstart-Probe.** Schnellstart wieder einschalten, Windows herunterfahren, Linux starten: TRM-Craft warnt oder meldet die Partition als nicht erreichbar und beschädigt nichts. Danach Schnellstart wieder aus.
37. **Partition fehlt.** Partition in der Datenträgerverwaltung den Buchstaben wegnehmen, TRM-Craft starten: Hinweis oben, kein Absturz. Buchstabe zurückgeben, neu starten: alles wieder da.

## Teil 5: Nächstes Update

38. Beim ersten Update nach 2.0.0: *Updates → installieren* unter Windows und unter Linux. Unter Linux fragt das System nach dem Passwort. Danach zeigt *Über* die neue Version und die Server laufen wieder.
