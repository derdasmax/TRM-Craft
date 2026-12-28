# Redesign im Apple-Stil: Fortschritt

Auftrag vom 28.12.2026: Fehler beheben, Redesign, neues Logo, Startanimation, Leistung gleich oder besser. **Zeichen:** [x] gebaut und getestet · [ ] offen

## 0. Vorarbeiten
- [x] Klick-Test unter Windows grün (CI von a48ded4 und 344533c)
- [x] Alle 14 Server-Arten mit echten Downloads unter Windows und Ubuntu grün
- [x] Windows-Pakettest hing einmal (Lauf zu 344533c). Jeder Schritt hat jetzt eine Zeitgrenze und zeigt an, was noch lief
- [x] Messskript und Werte vorher (Linux; Windows misst die CI gegen v2.0.0)

## 1. Fehlerliste
| Nr. | Fehler | Behoben | Test |
|---|---|---|---|
| 1 | Wiederherstellen löschte Backups, deren Ordner im Server lag | ja | `backups_inside_the_server_survive_a_restore` |
| 2 | Smart-Start stoppte Server trotz Spielern mit Präfix („[Admin] Steve“) | ja | `smart_start_never_stops_a_server_with_players` |
| 3 | Bedrock startete unter Linux nach einer Wiederherstellung nicht | ja | `a_restored_bedrock_server_still_starts` |
| 4 | Server konnte mitten im eigenen Backup starten | ja | `a_stopped_server_can_not_start_during_its_backup` |
| 5 | Eine gesperrte Datei ließ unter Windows das ganze Backup scheitern | ja | `a_locked_file_does_not_stop_the_backup` (nur Windows) |
| 6 | `server.properties` in alter Kodierung wurde als leer gelesen und überschrieben | ja | `old_encoding_keeps_all_values` |
| 7 | Eine bekannte gefährliche JAR kam beim zweiten Mal durch | ja | `dangerous_files_are_caught_again` |
| 8 | Abgebrochenes Schreiben leerte `server.properties` | ja | `a_failed_write_can_not_empty_the_file` |
| 9 | Zwei gleichzeitig angelegte Server bekamen denselben Port | ja | `servers_created_together_get_different_ports` |
| 10 | Nach einem Absturz der App liefen Server unbemerkt weiter | ja | `orphaned_servers_are_ended_and_continued` |
| 11 | Stoppen während der Startvorbereitung wirkte nicht | ja | `stop_cancels_a_start_in_preparation` |
| 12 | Status blieb auf „Stoppt“ hängen | ja | `stop_during_start_is_not_lost` |
| 13 | Server startbar, während sein Modpack noch lädt | ja | `a_server_can_not_start_while_its_modpack_installs` |
| 14 | Abgebrochene Datenübernahme hinterließ halbe Dateien als fertig | ja | `interrupted_copy_is_finished_by_the_next_try` |
| 15 | Papierkorb nach Umzug des Datenordners oder bei Dual-Boot unbrauchbar | ja | `restores_after_the_data_folder_moved` |
| 16 | Große Downloads brachen nach 15 Minuten ab | ja | `only_a_stalled_download_is_given_up` |
| 17 | Serverstart wartete auf fremde Java-Downloads | ja | `present_java_does_not_wait_for_a_download` |
| 18 | Geplante Backups stauten sich | ja | `planned_backups_do_not_pile_up` |
| 19 | Eine Chatzeile konnte den Neustart nach einem Absturz verhindern | ja | `chat_and_plugins_do_not_explain_a_crash` |
| 20 | Schlafender Server lauschte nach Portänderung am alten Port | ja | `sleeping_server_moves_to_its_new_port` |
| 21 | `/me joined the game` erzeugte einen Phantom-Spieler | ja | Parser-Test in `logparse.rs` |
| 22 | Interner Ordner `.trm` über SFTP erreichbar | ja | `internal_folders_are_out_of_reach` |
| 23 | Nutzer mit Leserecht bekamen Admin-Ereignisse | ja | `a_viewer_gets_no_admin_events` |
| 24 | Fernzugriff startete auf demselben Port nicht neu | ja | `restarting_on_the_same_port_always_works` |
| 25 | Cloudflare-Tunnel blieb nach einem Absturz aus | ja | `claim_and_tunnel` |
| 26 | Nach Portwechsel zeigten playit, Domain und Tunnel auf den alten Port | ja | `playit_creates_each_tunnel_once_and_follows_the_port`, `domain_is_created_updated_and_removed` |
| 27 | Beenden im Update-Countdown installierte und öffnete die App wieder | ja | `quitting_during_the_countdown_does_not_reopen_the_app` |
| 28 | SFTP-Upload ohne Abschluss umging den Sicherheitscheck | ja | `an_upload_without_close_is_still_reported` |
| 29 | SFTP-Einstellung „nur Heimnetz/Tailscale“ wirkte nicht | ja | `the_kind_of_access_decides_who_gets_in` |
| 30 | Upload ließ sich beim Ablegen neu beginnen | ja | `beginning_again_while_it_is_being_placed_is_refused` |
| 31 | Befehle liefen nach dem Abmelden weiter | ja | `no_commands_after_logging_out` |
| 32 | Unbegrenzt viele wartende Befehle möglich | ja | `waiting_commands_are_limited_and_end_with_the_session` |
| 33 | Ein Browser, der nicht liest, hielt die Verbindung fest | ja | `a_browser_that_stops_reading_is_dropped` |
| 34 | Gesperrter Schlüsselbund führte zu neuem SFTP-Schlüssel | ja | `a_locked_keyring_does_not_replace_the_host_key` |
| 35 | playit legte Tunnel mehrfach an | ja | `playit_creates_each_tunnel_once_and_follows_the_port` |
| 36 | Manueller Rollback wurde sofort rückgängig gemacht | ja | `a_version_left_by_hand_does_not_come_back_on_its_own` |
| 37 | Farben und Filter der Konsole wirkten bei Paper und Bedrock nie | ja | `mccolors.test.ts` |
| 38 | Eigene Meldungen „Automatisch behoben“ erschienen als Fehler | ja | `mccolors.test.ts` |
| 39 | Schwarzer Bildschirm nach dem Erstellen (altes Problem) | ja | `ablauf.mjs`: Erstellen |
| 40 | Leere Seiten nach schnellem Wechsel (altes Problem) | ja | `ablauf.mjs`: Seitenwechsel |
| 41 | Flackern bei Live-Werten (altes Problem) | ja | `ablauf.mjs`: Flackern, `stability.test.tsx` |
| 42 | Nicht klickbare Menüs (altes Problem) | ja | `pruefen.mjs`: layout und klick |
| 43 | Spieler nicht erkannt (altes Problem) | ja | `logparse.rs`, `players_are_reconciled_over_rcon` |
| 44 | Java-Installation (altes Problem) | ja | `javamgr.rs`, echter Serverstart in der CI |
| 45 | Wächter gegen leere Seiten baute die Seite unter dem Startbild neu auf | ja | `ablauf.mjs`: Startbild |
| 46 | Gelöschte Server blieben mit Konsole und Verlauf im Speicher | ja | `ablauf.mjs`: Gelöscht |
| 47 | Konsole wurde bei tausenden Zeilen langsam | ja | `ablauf.mjs`: Konsole |
| 48 | Karte, Spielerliste und Messwerte liefen bei verstecktem Fenster weiter | ja | `ablauf.mjs`: Im Hintergrund |
| 49 | Escape schloss mehrere Dialoge auf einmal | ja | `ablauf.mjs`: Dialoge |
| 50 | Zahlenfelder sprangen beim Tippen („10“ wurde zu „1“ und löschte Backups) | ja | `ablauf.mjs`: Eingaben |
| 51 | Löschen von Mods, Backups, Zeitplänen und Bannen ohne Rückfrage | ja | `ablauf.mjs`: Eingaben |
| 52 | Späte Antworten überschrieben neuere (Suche, Versionsliste, Sicherheit) | ja | `ablauf.mjs`: Späte Antworten, `load.test.tsx` |
| 53 | Unbehandelte Fehler bei ausgefallenen Diensten | ja | `ablauf.mjs`: Ausfall |
| 54 | Zahlen und Zeiten folgten dem System statt der App-Sprache | ja | `format.test.ts` |
| 55 | Zeitplan nahm 0, leere und unsinnige Angaben an | ja | `ablauf.mjs`: Eingaben |
| 56 | „Alles aktualisieren“ hörte beim Suchen zu früh auf | ja | `ablauf.mjs`: Alles aktualisieren |
| 57 | Text zu schwach lesbar oder abgeschnitten (heller Modus, Plaketten) | ja | `pruefen.mjs`: layout |
| 58 | Suche verlor die ersten Buchstaben, wenn man nach Strg+K sofort tippte | ja | `ablauf.mjs`: Suche |
| 59 | Fehlende Schrift beim ersten Zeichnen hielt den Start unter Linux um bis zu 200 ms auf | ja | `scripts/messen.mjs --grenzen` |

## 2. Redesign
- [x] Farben, Materialien, Schrift, Bewegung
- [x] Sidebar groß/kompakt, automatisch, Strg+B
- [x] Titelleiste mit Leistungsanzeige und Popover
- [x] Dashboard, Serverseite, Mods
- [x] Alle übrigen Seiten und Dialoge
- [x] Hell-Modus, 100–200 % Skalierung

## 3. Logo und Startanimation
- [x] Logo überall: Programm, Installer, Taskleiste, Tray, App, Startbild
- [x] Startanimation voll, kurz, aus

## 4. Leistung
- [ ] Vorher/nachher in PERFORMANCE.md (Linux fertig, Windows kommt aus der CI)
- [x] Leistungstest in der CI

## 5. Abschluss
- [ ] Alle Tests grün, Screenshots, Videos
- [ ] Neue Version veröffentlicht
- [ ] ABSCHLUSS-REDESIGN.md

## Entscheidungen

**Benutzte Skills:** apple-design, frontend-design, emil-design-eng, animate, review-animations.

- **Bewegung:** framer-motion ist raus, eine kleine eigene Feder ersetzt es (`lib/spring.ts`). Bewegt werden nur `transform` und `opacity`.
- **Prüfung der Animationen (review-animations):** Ausblenden beginnt sofort (`ease-out`), Seitenwechsel dauert 180 ms, Dialoge 260 ms. Die Suche öffnet ohne Animation, weil man sie ständig per Tastatur aufruft.
- **Schriften:** nur noch Inter und JetBrains Mono, beide mitgeliefert.
- **Ohne Grafikkarte oder mit „weniger Transparenz“** sind die Flächen fast deckend statt weichgezeichnet.
- **Kein Mica-Material von Windows 11** für das Hauptfenster: Das lässt sich hier ohne echten Windows-PC nicht prüfen. Die Materialien kommen aus der App selbst.
- **Sicherheit, Diagnose und Speicher** stehen nicht in der Seitenleiste. Man erreicht sie über Mods, die Leistungsanzeige, die Einstellungen und die Suche.
- **Serverseite:** sieben Reiter, der Rest unter „Mehr“.
- **Dashboard-Kacheln** lassen sich mit der Maus ziehen oder mit den Pfeiltasten verschieben. Die Reihenfolge wird gespeichert.
- **Startbild:** voll beim ersten Start und nach einem Update, sonst kurz. Keins bei Autostart in den Tray und bei der Schnellansicht. Beim kurzen Start öffnet sich das Fenster unter Windows sofort mit dem Logo, unter Linux erst mit fertiger Oberfläche. Beides ist dort jeweils schneller.
- **Dialoge und grüner Punkt:** Dialoge haben eine deckende Fläche statt Unschärfe, der Punkt für laufende Server leuchtet ruhig statt zu pulsieren. Beides senkt die Last im Leerlauf.
- **Tray:** ein Symbolsatz für helle und dunkle Taskleiste.
- **„Alles aktualisieren“** lässt die Server-Software laufender Server in Ruhe.
- **Remote-API:** Nachrichten und Befehle sind unverändert. Neu sind nur zusätzliche Felder (`maxPlayers`, Akku, Temperatur, Upload), alte Clients stört das nicht. Die API hat keine HTML-Seiten, deshalb gibt es dort kein Favicon.
- **Abhängigkeiten:** `cargo deny` prüft Lücken, Lizenzen und Herkunft. Zwei Ausnahmen stehen mit Grund in `deny.toml` (zbus über den Schlüsselbund, chrono wird nicht weiterentwickelt).

## Braucht Max

- Einmal auf dem eigenen Windows-PC ansehen: Startanimation, Taskleiste und Unschärfe auf einer echten Grafikkarte. Hier gibt es nur Rechner ohne Grafikkarte.
- WildOS, Dual-Boot und ein Beitritt mit einem echten Minecraft-Spiel konnten hier nicht getestet werden.
- Der playit-Tunnel mit einem echten Konto ist nicht getestet.
