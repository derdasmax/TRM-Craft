# Windows und Linux auf einem PC: dieselben Server auf beiden Systemen

TRM-Craft kann Server, Welten, Backups und App-Einstellungen in einem Ordner ablegen, den Windows **und** Linux benutzen.
Du startest den PC mit dem einen oder dem anderen System und machst dort weiter, wo du aufgehört hast.

**Kurz:** Eigene NTFS-Partition anlegen → Windows-Schnellstart ausschalten → in TRM-Craft auf beiden Systemen dieselbe Partition wählen.

## Was gemeinsam ist und was nicht

| Gemeinsam | Getrennt pro System |
|---|---|
| Server, Welten, Mods, Plugins, Backups | Java, PHP, `cloudflared`, playit (jedes System braucht seine eigenen Programme) |
| App-Einstellungen, Zeitpläne, Spielerverlauf | Passwörter, API-Schlüssel, Webhooks (liegen im Schlüsselbund des Systems) |
| | Autostart und Firewall-Regeln |

Einen Bedrock-Server gibt es für jedes System als anderes Programm. TRM-Craft lädt das passende beim ersten Start unter dem anderen System nach. Welt und Einstellungen bleiben.

## 1. Partition anlegen (einmal, unter Windows)

Du brauchst eine Partition mit **NTFS** oder **exFAT** und mindestens 2 GB. NTFS ist besser: Es übersteht einen Stromausfall eher.
Nimm **nicht** das Laufwerk `C:`, auf dem Windows liegt.

1. Sichere wichtige Dateien. Beim Verkleinern einer Partition geht selten etwas schief, aber wenn, dann richtig.
2. Rechtsklick auf das Startmenü → **Datenträgerverwaltung**.
3. Rechtsklick auf eine Partition mit viel freiem Platz → **Volume verkleinern** → Größe eingeben, z. B. `51200` für 50 GB.
4. Rechtsklick auf den neuen freien Bereich → **Neues einfaches Volume** → Laufwerksbuchstabe z. B. `T:`, Dateisystem **NTFS**, Name z. B. `Minecraft`.

Ist die Partition mit BitLocker verschlüsselt, kann Linux sie nicht ohne Weiteres öffnen. Lass BitLocker für diese Partition aus.

## 2. Schnellstart ausschalten (wichtig)

Windows fährt mit eingeschaltetem Schnellstart nicht richtig herunter. Es merkt sich den Stand der Laufwerke. Schreibt Linux dann auf die Partition,
können Dateien kaputtgehen. Linux bindet sie deshalb nur lesbar oder gar nicht ein.

- **In TRM-Craft:** *Einstellungen → System & Dual-Boot → Schnellstart ausschalten*. Windows fragt nach Administratorrechten.
- **Von Hand:** Eingabeaufforderung als Administrator, dann:

  ```bat
  powercfg /h off
  ```

Das schaltet auch den Ruhezustand aus. „Energie sparen“ geht weiter. Fahre Windows danach **einmal ganz herunter**, bevor du Linux startest.

## 3. TRM-Craft unter Windows einrichten

1. *Einstellungen → System & Dual-Boot* öffnen. (Beim allerersten Start geht es auch direkt im Einrichtungs-Assistenten.)
2. Die neue Partition auswählen.
3. **Vorhandene Server von diesem System mitnehmen** anlassen und **Gemeinsamen Ordner einrichten** klicken.
4. TRM-Craft kopiert die Server, zeigt was übernommen wurde, und startet neu.

Deine bisherigen Server werden nicht gelöscht. Sie liegen danach im alten Datenordner unter `vor-dualboot-<Datum>`. Wenn alles läuft, kannst du diesen Ordner löschen.

## 4. TRM-Craft unter Linux einrichten

1. PC mit Linux starten und TRM-Craft [installieren](INSTALL.md#linux--wildos).
2. Im Einrichtungs-Assistenten oder unter *Einstellungen → System & Dual-Boot* dieselbe Partition wählen. Sie trägt den Hinweis **Schon eingerichtet**.
3. Linux fragt einmal nach deinem Passwort. TRM-Craft trägt die Partition in `/etc/fstab` ein, damit sie nach jedem Start unter `/mnt/trm-shared` da ist.

Vorher wird `/etc/fstab` gesichert (`/etc/fstab.trm-craft.bak`). Lässt sich die Partition nicht einbinden, nimmt TRM-Craft den Eintrag sofort wieder heraus.
Der Eintrag enthält `nofail`: Fehlt die Platte, startet Linux trotzdem normal.

## Wenn etwas nicht klappt

| Was du siehst | Was dahintersteckt | Was hilft |
|---|---|---|
| „Der gemeinsame Ordner ist gerade nicht erreichbar“ | Partition nicht eingebunden, Platte nicht angeschlossen | Platte anschließen, TRM-Craft neu starten. Bis dahin arbeitet es mit einem leeren eigenen Ordner, damit keine alte Welt weiterläuft |
| Partition unter Linux nur lesbar | Windows wurde nicht ganz heruntergefahren | Windows starten, Schnellstart ausschalten, ganz herunterfahren |
| Weiterhin nur lesbar | Das Dateisystem ist als fehlerhaft markiert | Unter Windows als Administrator `chkdsk T: /f` (mit deinem Buchstaben) |
| „Die Server-Daten werden gerade unter … benutzt“ | TRM-Craft hat dort erst vor Kurzem noch geschrieben (z. B. direkt nach einem Absturz) | Zwei Minuten warten und neu versuchen |
| Schlüssel (CurseForge, Cloudflare …) fehlen auf dem anderen System | Absicht: Passwörter werden nicht auf die gemeinsame Partition geschrieben | Dort einmal neu eintragen |

## Rückgängig machen

*Einstellungen → System & Dual-Boot → Gemeinsamen Ordner nicht mehr benutzen.* TRM-Craft kopiert alle Server auf dieses System. Der gemeinsame Ordner bleibt stehen, du kannst ihn danach selbst löschen.

Unter Linux bleibt der Eintrag in `/etc/fstab`. Er stört nicht. Willst du ihn loswerden, lösche die Zeile mit `/mnt/trm-shared` und den Kommentar darüber.
