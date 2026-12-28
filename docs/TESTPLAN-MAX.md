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
29. **Umzug in den Benutzerordner.** Nach dem Update auf 2.2 oben auf „Alte Installation entfernen“ klicken. Linux fragt einmal nach dem Passwort. TRM-Craft startet danach weiter über das Startmenü, und es gibt dort genau einen Eintrag.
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

## Teil 5: Update auf 2.2 und das neue Logo

38. **Windows.** *Updates → Jetzt neu starten*: Die App schließt sich und kommt nach wenigen Sekunden als 2.2 wieder. Es darf kein Installer-Fenster erscheinen. Unten rechts steht „Aktualisiert auf Version 2.2“. Kam deine alte Version als `.msi`, fragt die App, ob sie die alte Installation entfernen soll. Windows will dafür einmal eine Bestätigung, danach ist auch das zweite Symbol auf dem Desktop weg.
39. **WildOS, einmalig.** Das Update von 2.1 auf 2.2 fragt ein letztes Mal nach dem Passwort. Alle weiteren laufen still.
40. **Neues Logo unter WildOS (KDE, Wayland).** Dunkle Kachel mit weißem T und grünem R. Schau an allen sieben Stellen nach:
    1. Startmenü (nach „TRM“ suchen)
    2. Taskleiste, während die App läuft
    3. `Alt+Tab`
    4. Symbol neben der Uhr, einmal ohne und einmal mit laufendem Server (dann mit grünem Punkt)
    5. Benachrichtigung (*Einstellungen → Benachrichtigungen → Testen*)
    6. Desktop-Verknüpfung, falls du eine hast
    7. *Einstellungen → Über*
41. **Falls irgendwo noch das alte Bild steht:** ab- und wieder anmelden. Hilft das nicht, leert dieser Befehl den Zwischenspeicher von KDE:

    ```bash
    rm -f ~/.cache/icon-cache.kcache ~/.cache/ksycoca6* && kbuildsycoca6 --noincremental
    ```

## Teil 6: Neue Funktionen in 2.2

42. **Handy.** *Einstellungen → Benachrichtigungen → Mit der App ntfy* einschalten, QR-Code scannen, „Testnachricht senden“. Sie kommt an.
43. **Discord-Bot.** Nach der Anleitung in *Einstellungen → Benachrichtigungen* anlegen und einladen. Dann in Discord `/status`, `/adresse` und `/start` probieren. Chat-Brücke wählen und in beide Richtungen schreiben.
44. **Modpack für Freunde.** Fabric- oder NeoForge-Server mit zwei Mods → *Mods → Modpack für Freunde → Link teilen*. Den Link auf einem anderen PC mit Prism Launcher öffnen, starten, beitreten.
45. **Zweites Backup-Ziel.** USB-Stick wählen, Schlüssel aufschreiben, „Jetzt sichern“, dann „Als neuer Server“ wiederherstellen. Wer Nextcloud oder S3 nutzt, probiert es auch dort.
46. **Welt vorgenerieren.** Paper-Server → *Mehr → Welten → Welt vorgenerieren*, kleiner Umkreis, „Sofort“. Der Fortschritt steht auch auf der Karte unter *Spieler*.
47. **Test-Server.** Kopie erstellen, ein Plugin installieren, „Ansehen“, „Übernehmen“. Der echte Server hat danach das Plugin, seine Welt ist unverändert.
