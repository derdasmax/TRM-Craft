//! Erster Start, Dual-Boot und Datenübernahme: Systemauswahl, gemeinsamer Datenordner, Schnellstart von Windows,
//! Einbinden der Partition unter Linux, Start mit dem Computer.

use crate::servers::{bad, err, internal, lock};
use crate::sys::Run;
use crate::{lock_data, now_ms, App};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;
use trm_core::migrate::{backup_metadata, find_legacy, import_legacy, import_size, MigrationReport};
use trm_core::records::ServerFile;
use trm_platform::boot::{self, Boot, Visit};
use trm_platform::dirs::DirsError;
use trm_platform::dualboot::{self as dual, FastStartup, Partition};
use trm_platform::firewall::{elevate_linux, elevate_windows, Cmd};
use trm_platform::{check_choice, parse_os_release, services, user_ids, AppDirs, DirsInput, Os};
use trm_remote::protocol::{ApiError, ErrorCode};

type Res = Result<Value, ApiError>;

const SHARED_NAME: &str = "TRM-Craft";
const REPORT: &str = "migration.json";
const PARKED: &str = "vor-dualboot-";
const UNIT: &str = "trm-craft.service";

fn stamp() -> String {
    chrono::Local::now().format("%Y%m%d-%H%M%S").to_string()
}

fn has_data(dir: &Path) -> bool {
    dir.join("servers.json").is_file() || dir.join("settings.json").is_file()
}

/// Bestimmt die Ordner für diesen Start und erledigt, was davor passieren muss. Läuft, bevor irgendetwas geöffnet ist.
pub fn prepare(os: Os, input: &DirsInput, version: &str) -> Result<AppDirs, DirsError> {
    let dirs = boot::resolve(os, input)?;
    if input.shared_data_dir.is_some() {
        return Ok(dirs);
    }
    let own = AppDirs::compute(os, input)?;
    let mut b = Boot::load(&dirs.config);
    if dirs.data != own.data {
        let v = Visit {
            host: sysinfo::System::host_name().unwrap_or_default(),
            version: version.into(),
            last_ms: now_ms(),
        };
        let _ = boot::visit(&dirs.data, os, v);
        park(&own.data);
    } else if b.choice.is_none() && has_data(&own.data) {
        // Es gibt schon Daten, aber noch keine Auswahl: Das ist der erste Start nach der Electron-Version.
        if let Ok((dir, _)) = backup_metadata(&own.data, &own.config.join("migration"), &stamp()) {
            let servers = ServerFile::read(&own.data.join("servers.json")).map_or(0, |f| f.servers.len());
            let r = json!({ "servers": servers, "backup": dir.to_string_lossy(), "keys": 0, "lostKeys": [] });
            let _ = std::fs::write(own.config.join(REPORT), r.to_string());
        }
        adopt_java(&own);
        b.choice = Some(os);
        let _ = b.save(&own.config);
    }
    Ok(dirs)
}

/// Übernimmt das von der Electron-Version geladene Java (`runtimes/java-21` neben den Programmen) samt Aufräumen des alten Ordners.
/// Was sich nicht verschieben lässt, wird beim nächsten Serverstart einfach neu geladen.
fn adopt_java(own: &AppDirs) {
    let Some(old) = own.tools.parent().map(|p| p.join("runtimes")).filter(|p| p.is_dir()) else {
        return;
    };
    let to = own.java();
    let _ = std::fs::create_dir_all(&to);
    for d in subdirs(&old) {
        let Some(name) = d.file_name().filter(|n| n.to_string_lossy().starts_with("java-")) else {
            continue;
        };
        if !to.join(name).exists() {
            let _ = std::fs::rename(&d, to.join(name));
        }
    }
    // Nur ein leerer Ordner verschwindet; Unbekanntes bleibt unangetastet.
    let _ = std::fs::remove_dir(&old);
}

/// Legt die eigenen Server beiseite, sobald der gemeinsame Ordner gilt. Sonst würden sie, wenn die Partition einmal fehlt,
/// mit einem alten Stand der Welten weiterlaufen. Gelöscht wird nichts.
fn park(own: &Path) {
    if !own.join("servers.json").is_file() {
        return;
    }
    let to = own.join(format!("{PARKED}{}", stamp()));
    let _ = std::fs::create_dir_all(&to);
    for n in ["servers", "servers.json"] {
        let _ = std::fs::rename(own.join(n), to.join(n));
    }
}

fn subdirs(p: &Path) -> Vec<PathBuf> {
    let l = std::fs::read_dir(p).into_iter().flatten().flatten();
    l.map(|e| e.path()).filter(|p| p.is_dir()).collect()
}

/// Daten der Electron-Version auf eingebundenen Windows-Laufwerken.
fn windows_profiles(mounts: &[PathBuf]) -> Vec<PathBuf> {
    let users = mounts.iter().flat_map(|m| subdirs(&m.join("Users")));
    users.map(|u| u.join("AppData/Roaming/TRM-Craft")).filter(|p| has_data(p)).collect()
}

impl App {
    /// Übernimmt Schlüssel der Electron-Version in den Schlüsselbund. Nur beim ersten Start nach dem Umstieg.
    pub fn adopt_secrets(&self, unprotect: &dyn Fn(&[u8]) -> Option<Vec<u8>>) {
        let file = self.dirs.config.join(REPORT);
        let Some(mut report) = read_json(&file).filter(|r| r["keysDone"] != true) else {
            return;
        };
        let (found, mut lost) = crate::legacy::secrets(&self.dirs.data, unprotect);
        let mut n = 0;
        for (name, v) in found {
            match self.vault.set(&name, &v) {
                Ok(()) => n += 1,
                Err(_) => lost.push(name),
            }
        }
        report["keys"] = n.into();
        report["lostKeys"] = lost.into();
        report["keysDone"] = true.into();
        let _ = std::fs::write(file, report.to_string());
    }

    pub(crate) fn setup_cmd(&self, c: &str, a: &Value) -> Option<Res> {
        Some(match c.strip_prefix("setup.")? {
            "state" => Ok(self.setup_state()),
            "choose" => self.setup_choose(a),
            "partitions" => self.setup_partitions(),
            "mount" => self.setup_mount(a),
            "fastStartupOff" => self.fast_startup_off(),
            "share" => self.setup_share(a),
            "unshare" => self.setup_unshare(a["copy"] != false),
            "legacy" => Ok(self.legacy_list()),
            "import" => self.legacy_import(a),
            "migrationSeen" => {
                let _ = std::fs::remove_file(self.dirs.config.join(REPORT));
                Ok(Value::Null)
            }
            "autostart" => self.set_autostart(a),
            "removeOldInstall" => self.remove_old_install(),
            _ => return None,
        })
    }

    fn boot(&self) -> Boot {
        Boot::load(&self.dirs.config)
    }
    fn save_boot(&self, b: &Boot) -> Result<(), ApiError> {
        b.save(&self.dirs.config).map_err(internal)
    }
    /// Läuft die App gerade mit dem gemeinsamen Ordner?
    fn on_shared(&self) -> bool {
        self.boot().shared.is_some_and(|p| p == self.dirs.data)
    }

    fn setup_state(&self) -> Value {
        let b = self.boot();
        let linux = self.dirs.os == Os::Linux;
        let distro = linux.then(|| parse_os_release(&std::fs::read_to_string("/etc/os-release").unwrap_or_default()));
        let shared = b.shared.as_ref().map(|p| {
            json!({ "path": p.to_string_lossy(), "mounted": p.join(boot::MARK).is_file(), "active": *p == self.dirs.data,
                "visits": boot::visits(p) })
        });
        let fast = if linux { FastStartup::Unknown } else { self.fast_startup() };
        json!({
            "os": self.dirs.os, "distro": distro, "choice": b.choice, "dual": b.dual, "shared": shared,
            "dataDir": self.dirs.data.to_string_lossy(), "configDir": self.dirs.config.to_string_lossy(),
            "toolsDir": self.dirs.tools.to_string_lossy(),
            "fastStartup": fast, "fastStartupAdvice": (fast == FastStartup::On).then_some(dual::FAST_STARTUP_ADVICE),
            "migration": read_json(&self.dirs.config.join(REPORT)), "autostart": self.autostart(),
            "oldInstall": self.old_install().map(|o| o.kind()),
        })
    }

    fn setup_choose(&self, a: &Value) -> Res {
        let os: Os = serde_json::from_value(a["os"].clone()).map_err(|_| bad("Erwartet „windows“ oder „linux“."))?;
        let r = check_choice(os, self.dirs.os);
        // Eine falsche Wahl wird nicht gemerkt, sonst käme die Frage nie wieder.
        if r.mismatch.is_none() {
            let mut b = self.boot();
            b.choice = Some(os);
            b.dual = a["dual"].as_bool().unwrap_or(b.dual);
            self.save_boot(&b)?;
        }
        serde_json::to_value(r).map_err(internal)
    }

    // ---------- Partitionen ----------

    fn all_partitions(&self) -> Vec<Partition> {
        let limit = Duration::from_secs(20);
        if self.dirs.os == Os::Windows {
            let script = "Get-Volume | Select-Object @{n='DriveLetter';e={[string]$_.DriveLetter}},@{n='FileSystem';e={[string]$_.FileSystemType}},FileSystemLabel,Size | ConvertTo-Json -Compress";
            let r = self
                .sys
                .run("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", script], limit);
            dual::parse_volumes(&r.stdout, &std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()))
        } else {
            let r = self
                .sys
                .run("lsblk", &["-J", "-b", "-o", "NAME,FSTYPE,LABEL,UUID,SIZE,MOUNTPOINTS"], limit);
            dual::parse_lsblk(&r.stdout)
        }
    }

    fn setup_partitions(&self) -> Res {
        let fstab = std::fs::read_to_string("/etc/fstab").unwrap_or_default();
        let l = dual::shared_candidates(&self.all_partitions());
        let one = |p: &Partition| {
            let at = p.mountpoint.as_ref().map(PathBuf::from);
            // Windows bindet Laufwerke immer selbst ein. Unter Linux zählt nur ein Eintrag in fstab: Was der Dateimanager
            // geöffnet hat, ist nach dem Neustart weg.
            let fixed = at.is_some() && (self.dirs.os == Os::Windows || fstab.lines().any(|l| l.starts_with(&format!("UUID={}", p.uuid))));
            let mut v = json!(p);
            v["ready"] = fixed.into();
            v["system"] = at.as_ref().is_some_and(|m| m.join("Windows/System32").is_dir()).into();
            v["inUse"] = at.is_some_and(|m| m.join(SHARED_NAME).join(boot::MARK).is_file()).into();
            v
        };
        Ok(l.iter().map(one).collect())
    }

    fn elevated(&self, c: &Cmd) -> Run {
        let a: Vec<&str> = c.args.iter().map(String::as_str).collect();
        self.sys.run(&c.program, &a, Duration::from_secs(300))
    }

    fn setup_mount(&self, a: &Value) -> Res {
        if self.dirs.os != Os::Linux {
            return Err(bad("Unter Windows sind Laufwerke immer eingebunden."));
        }
        let uuid = a["uuid"].as_str().unwrap_or("");
        let l = dual::shared_candidates(&self.all_partitions());
        let p = l
            .iter()
            .find(|p| p.uuid == uuid)
            .ok_or_else(|| bad("Diese Partition gibt es nicht."))?;
        let (uid, gid) = user_ids();
        let c = dual::mount_command(p, uid, gid).map_err(|e| bad(e.to_string()))?;
        let r = self.elevated(&c);
        if r.code == 0 {
            return Ok(json!({ "path": dual::MOUNTPOINT }));
        }
        Err(internal(if r.missing {
            "Die Passwort-Abfrage (pkexec) ist nicht installiert. Installiere das Paket „pkexec“.".to_string()
        } else if matches!(r.code, 126 | 127) {
            "Die Passwort-Abfrage wurde abgebrochen.".into()
        } else if r.stderr.contains("busy") {
            "Die Partition wird gerade benutzt. Schließe alle Programme und Fenster, die Dateien darauf geöffnet haben.".into()
        } else {
            let why = r.stderr.trim();
            format!("Die Partition ließ sich nicht einbinden. Meist liegt das am Schnellstart von Windows: Starte Windows, schalte dort in TRM-Craft unter „System & Dual-Boot“ den Schnellstart aus und fahre es einmal ganz herunter. Meldung des Systems: {why}")
        }))
    }

    fn fast_startup(&self) -> FastStartup {
        let key = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Power";
        let r = self
            .sys
            .run("reg", &["query", key, "/v", "HiberbootEnabled"], Duration::from_secs(10));
        dual::fast_startup(dual::parse_hiberboot(&r.stdout))
    }

    fn fast_startup_off(&self) -> Res {
        if self.dirs.os != Os::Windows {
            return Err(bad("Den Schnellstart gibt es nur unter Windows."));
        }
        // Beides: Der Ruhezustand schaltet den Schnellstart mit ab, setzt aber den angezeigten Wert nicht zurück.
        let line = format!(
            "{} & reg add \"HKLM\\SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Power\" /v HiberbootEnabled /t REG_DWORD /d 0 /f",
            dual::DISABLE_FAST_STARTUP_CMD.join(" ")
        );
        self.elevated(&elevate_windows("cmd.exe", &["/c", &line]));
        if self.fast_startup() == FastStartup::On {
            return Err(internal(
                "Der Schnellstart ist noch an. Bestätige die Windows-Abfrage oder schalte ihn in den Energieoptionen aus.",
            ));
        }
        Ok(Value::Null)
    }

    // ---------- Gemeinsamer Ordner ----------

    fn all_stopped(&self) -> Result<(), ApiError> {
        if self.servers.active_count() > 0 {
            return Err(err(ErrorCode::Conflict, "Stoppe zuerst alle Server."));
        }
        Ok(())
    }

    /// Kopiert Server und Einstellungen in einen anderen Datenordner und prüft vorher den freien Platz.
    fn copy_data(&self, from: &Path, to: &Path) -> Result<MigrationReport, ApiError> {
        let total = import_size(from);
        let free = fs4::available_space(to).ok().unwrap_or(u64::MAX);
        if free < total + total / 20 {
            let gb = |b: u64| b as f64 / 1_073_741_824.0;
            return Err(err(
                ErrorCode::Conflict,
                format!(
                    "Zu wenig Platz: {:.1} GB werden gebraucht, {:.1} GB sind frei.",
                    gb(total),
                    gb(free)
                ),
            ));
        }
        let mut last = 101;
        let mut step = |done: u64| {
            let p = (done * 100).checked_div(total).unwrap_or(100).min(100);
            if p != last {
                last = p;
                self.servers.progress("setup", "Daten werden kopiert …", Some(p as f64));
            }
        };
        import_legacy(from, to, &self.dirs.config.join("migration"), &stamp(), &mut step).map_err(internal)
    }

    /// Richtet den gemeinsamen Ordner auf einem Laufwerk ein oder benutzt den, den das andere System dort angelegt hat.
    fn setup_share(&self, a: &Value) -> Res {
        self.all_stopped()?;
        let root = PathBuf::from(a["path"].as_str().unwrap_or(""));
        if !root.is_absolute() || !root.is_dir() {
            return Err(bad("Dieses Laufwerk ist nicht da."));
        }
        if self.on_shared() {
            return Err(err(ErrorCode::Conflict, "Der gemeinsame Ordner ist schon eingerichtet."));
        }
        let dest = if root.file_name().is_some_and(|n| n == SHARED_NAME) {
            root
        } else {
            root.join(SHARED_NAME)
        };
        if dest.starts_with(&self.dirs.data) || self.dirs.data.starts_with(&dest) {
            return Err(bad("Der gemeinsame Ordner muss außerhalb der eigenen Daten liegen."));
        }
        // Beschreibbar? Nach einem Schnellstart von Windows ist die Partition unter Linux nur lesbar.
        std::fs::create_dir_all(&dest)
            .and_then(|()| std::fs::write(dest.join(".write-test"), "1"))
            .and_then(|()| std::fs::remove_file(dest.join(".write-test")))
            .map_err(|e| internal(format!("Auf dieses Laufwerk lässt sich nicht schreiben ({e}). Fahre Windows ganz herunter (Schnellstart aus) und versuche es noch einmal.")))?;
        let held = lock_data(&dest, self.dirs.os)?;
        let done = (|| {
            let r = if a["copy"] != false && self.dirs.data.join("servers.json").is_file() {
                self.copy_data(&self.dirs.data, &dest)?
            } else {
                MigrationReport::default()
            };
            let v = Visit {
                host: sysinfo::System::host_name().unwrap_or_default(),
                version: self.version.clone(),
                last_ms: now_ms(),
            };
            boot::visit(&dest, self.dirs.os, v).map_err(internal)?;
            let mut b = self.boot();
            b.dual = true;
            b.shared = Some(dest.clone());
            self.save_boot(&b)?;
            serde_json::to_value(r).map_err(internal)
        })();
        let _ = held.release();
        done
    }

    /// Zurück zu eigenen Daten auf diesem System. Der gemeinsame Ordner bleibt für das andere System unverändert.
    fn setup_unshare(&self, copy: bool) -> Res {
        self.all_stopped()?;
        let mut b = self.boot();
        let Some(from) = b.shared.take() else {
            return Err(bad("Es ist kein gemeinsamer Ordner eingerichtet."));
        };
        let r = if copy && self.on_shared() {
            let own = AppDirs::compute(self.dirs.os, &self.home()).map_err(internal)?;
            std::fs::create_dir_all(&own.data).map_err(internal)?;
            self.copy_data(&from, &own.data)?
        } else {
            MigrationReport::default()
        };
        b.dual = false;
        self.save_boot(&b)?;
        serde_json::to_value(r).map_err(internal)
    }

    /// Umgebung, aus der die eigenen Ordner folgen, abgeleitet aus dem schon bekannten Einstellungsordner.
    fn home(&self) -> DirsInput {
        let up = self.dirs.config.parent().map(Path::to_path_buf);
        let tools = self.dirs.tools.parent().and_then(Path::parent).map(Path::to_path_buf);
        DirsInput {
            home: up.clone(),
            appdata: up.clone(),
            localappdata: tools.clone(),
            xdg_config_home: up,
            xdg_data_home: tools,
            ..DirsInput::default()
        }
    }

    // ---------- Übernahme ----------

    fn legacy_dirs(&self) -> Vec<PathBuf> {
        let mounts: Vec<PathBuf> = if self.dirs.os == Os::Linux {
            self.all_partitions()
                .into_iter()
                .filter_map(|p| p.mountpoint)
                .map(PathBuf::from)
                .collect()
        } else {
            vec![]
        };
        let mut l = windows_profiles(&mounts);
        if let Ok(own) = AppDirs::compute(self.dirs.os, &self.home()) {
            let mut parked = subdirs(&own.data);
            parked.retain(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(PARKED)));
            l.extend(parked);
        }
        l
    }

    fn new_in(&self, dir: &Path) -> Vec<String> {
        let have: Vec<String> = lock(&self.servers.file).servers.iter().map(|s| s.id.clone()).collect();
        let f = ServerFile::read(&dir.join("servers.json")).unwrap_or_default();
        f.servers.into_iter().filter(|s| !have.contains(&s.id)).map(|s| s.name).collect()
    }

    fn legacy_list(&self) -> Value {
        find_legacy(&self.legacy_dirs())
            .iter()
            .map(|c| (c, self.new_in(&c.path)))
            .filter(|(_, n)| !n.is_empty())
            .map(|(c, n)| json!({ "path": c.path.to_string_lossy(), "servers": n }))
            .collect()
    }

    fn legacy_import(&self, a: &Value) -> Res {
        self.all_stopped()?;
        let src = PathBuf::from(a["path"].as_str().unwrap_or(""));
        if !src.is_absolute() || !src.join("servers.json").is_file() {
            return Err(bad("In diesem Ordner liegen keine Daten von TRM-Craft (servers.json fehlt)."));
        }
        if self.new_in(&src).is_empty() {
            return Err(err(ErrorCode::Conflict, "Alle Server aus diesem Ordner sind schon da."));
        }
        let r = self.copy_data(&src, &self.dirs.data)?;
        // Das Kopieren kann Minuten dauern. Was währenddessen in der App geändert wurde, bleibt; neu dazu kommen nur neue Server.
        let new = ServerFile::read(&self.dirs.data.join("servers.json")).map_err(internal)?;
        let mut file = lock(&self.servers.file);
        for s in new.servers {
            if !file.servers.iter().any(|x| x.id == s.id) {
                file.servers.push(s);
            }
        }
        self.servers.save(&file)?;
        drop(file);
        self.servers.emit("servers.changed", Value::Null);
        serde_json::to_value(r).map_err(internal)
    }

    // ---------- Frühere Installation für alle Benutzer ----------

    /// Bis 2.1 gab es Installationen, die dem ganzen Computer gehören. Läuft die App schon im Benutzerordner, ist die alte überflüssig.
    fn old_install(&self) -> Option<OldInstall> {
        let exe = own_exe().ok()?;
        let quick = Duration::from_secs(10);
        if self.dirs.os == Os::Linux {
            if trm_platform::userinstall::from_system(&exe) || !self.packaged {
                return None;
            }
            let r = self.sys.run("dpkg-query", &["-W", "-f=${db:Status-Status}", "trm-craft"], quick);
            return (r.code == 0 && r.stdout.trim() == "installed").then_some(OldInstall::Deb);
        }
        let key = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
        let r = self.sys.run("reg", &["query", key, "/s", "/f", "TRM-Craft", "/d", "/e"], quick);
        msi_code(&r.stdout).map(OldInstall::Msi)
    }

    /// Fragt genau einmal nach Admin-Rechten. Server, Welten und Einstellungen gehören nicht zur Installation und bleiben.
    fn remove_old_install(&self) -> Res {
        let old = self.old_install().ok_or_else(|| bad("Es gibt keine alte Installation mehr."))?;
        let limit = Duration::from_secs(300);
        let exe = own_exe().map_err(internal)?;
        // Das MSI kann im selben Ordner liegen. Dann nähme es das laufende Programm mit.
        let keep = self.dirs.cache.join("programm.sicher");
        let r = match &old {
            OldInstall::Deb => {
                // Die Bibliotheken kamen mit dem Paket. Ohne diese Zeile räumt `apt autoremove` sie später weg.
                let script = "for p in $(dpkg-query -W -f='${Depends}' trm-craft | tr ',|' '\\n\\n' | sed 's/(.*//'); do apt-mark manual \"$p\" >/dev/null 2>&1; done; exec dpkg -r trm-craft";
                let c = elevate_linux("/bin/sh", &["-c", script]);
                self.sys
                    .run(&c.program, &c.args.iter().map(String::as_str).collect::<Vec<_>>(), limit)
            }
            OldInstall::Msi(code) => {
                std::fs::copy(&exe, &keep).map_err(internal)?;
                let c = elevate_windows("msiexec.exe", &["/x", code, "/qn", "/norestart"]);
                self.sys
                    .run(&c.program, &c.args.iter().map(String::as_str).collect::<Vec<_>>(), limit)
            }
        };
        if matches!(old, OldInstall::Msi(_)) {
            if !exe.is_file() {
                std::fs::copy(&keep, &exe).map_err(internal)?;
            }
            let _ = std::fs::remove_file(keep);
        }
        if r.missing {
            return Err(internal(
                "Die Passwort-Abfrage (pkexec) ist nicht installiert. Installiere das Paket „pkexec“.",
            ));
        }
        if self.old_install().is_some() {
            return Err(internal(
                "Die alte Installation ist noch da. Bestätige die Abfrage des Systems, dann klappt es.",
            ));
        }
        Ok(Value::Null)
    }

    // ---------- Start mit dem Computer ----------

    fn config_home(&self) -> PathBuf {
        self.dirs.config.parent().map(Path::to_path_buf).unwrap_or_default()
    }

    fn autostart(&self) -> &'static str {
        if self.dirs.os == Os::Windows {
            let key = format!("HKCU\\{}", services::WINDOWS_RUN_KEY);
            let r = self.sys.run("reg", &["query", &key, "/v", "TRM-Craft"], Duration::from_secs(10));
            return if r.code == 0 { "login" } else { "off" };
        }
        if self.config_home().join("systemd/user").join(UNIT).is_file() {
            "service"
        } else if self.config_home().join("autostart/trm-craft.desktop").is_file() {
            "login"
        } else {
            "off"
        }
    }

    /// Zeigt der Autostart noch auf eine frühere Installation (Umzug, verschobenes AppImage), bekommt er das laufende Programm.
    pub fn repair_autostart(&self) -> Result<bool, ApiError> {
        if self.autostart() != "login" {
            return Ok(false);
        }
        let exe = own_exe().map_err(internal)?;
        let now = if self.dirs.os == Os::Windows {
            let key = format!("HKCU\\{}", services::WINDOWS_RUN_KEY);
            self.sys
                .run("reg", &["query", &key, "/v", "TRM-Craft"], Duration::from_secs(10))
                .stdout
        } else {
            std::fs::read_to_string(self.config_home().join("autostart/trm-craft.desktop")).unwrap_or_default()
        };
        if now.contains(&*exe.to_string_lossy()) && !now.contains("Icon=trm-craft\n") {
            return Ok(false);
        }
        self.set_autostart(&json!({ "mode": "login" })).map(|_| true)
    }

    fn set_autostart(&self, a: &Value) -> Res {
        let mode = a["mode"].as_str().unwrap_or("");
        let known = ["off", "login"].contains(&mode) || (mode == "service" && self.dirs.os == Os::Linux);
        if !known {
            return Err(bad("Unbekannte Startart."));
        }
        let exe = own_exe().map_err(internal)?;
        let exe = exe.to_string_lossy();
        let quick = Duration::from_secs(20);
        if self.dirs.os == Os::Windows {
            let key = format!("HKCU\\{}", services::WINDOWS_RUN_KEY);
            let r = if mode == "login" {
                let v = services::windows_run_value(&exe).map_err(bad)?;
                self.sys
                    .run("reg", &["add", &key, "/v", "TRM-Craft", "/t", "REG_SZ", "/d", &v, "/f"], quick)
            } else if self.autostart() == "off" {
                return Ok("off".into());
            } else {
                self.sys.run("reg", &["delete", &key, "/v", "TRM-Craft", "/f"], quick)
            };
            return if r.code == 0 {
                Ok(mode.into())
            } else {
                Err(internal("Windows hat den Autostart-Eintrag nicht angenommen."))
            };
        }
        let unit = self.config_home().join("systemd/user").join(UNIT);
        let entry = self.config_home().join("autostart/trm-craft.desktop");
        let put = |f: &Path, text: String| {
            f.parent().map_or(Ok(()), std::fs::create_dir_all)?;
            std::fs::write(f, text)
        };
        let ctl = |args: &[&str]| self.sys.run("systemctl", &[&["--user"], args].concat(), quick * 3);
        if unit.is_file() && mode != "service" {
            // `disable` ohne `--now`: Der Dienst läuft gerade nicht, solange dieses Fenster die Server führt.
            ctl(&["disable", UNIT]);
            std::fs::remove_file(&unit).map_err(internal)?;
            ctl(&["daemon-reload"]);
        }
        if entry.is_file() && mode != "login" {
            std::fs::remove_file(&entry).map_err(internal)?;
        }
        if mode == "login" {
            put(&entry, services::xdg_autostart_desktop(&exe).map_err(bad)?).map_err(internal)?;
        } else if mode == "service" {
            put(&unit, services::systemd_user_unit(&exe).map_err(bad)?).map_err(internal)?;
            ctl(&["daemon-reload"]);
            let r = ctl(&["enable", UNIT]);
            if r.code != 0 {
                let _ = std::fs::remove_file(&unit);
                return Err(internal(format!("Der Dienst ließ sich nicht einrichten: {}", r.stderr.trim())));
            }
            // Ohne „linger“ startet der Dienst erst mit der Anmeldung. Schlägt das fehl, läuft er trotzdem ab der Anmeldung.
            let l = self.sys.run("loginctl", &["enable-linger"], quick * 3);
            if l.code != 0 {
                self.warn("Der Dienst startet erst mit der Anmeldung: loginctl enable-linger wurde abgelehnt.");
            }
        }
        Ok(mode.into())
    }
}

/// Installation für alle Benutzer aus einer früheren Version.
enum OldInstall {
    Deb,
    /// Kennung des Pakets, zum Beispiel `{1234…}`.
    Msi(String),
}

impl OldInstall {
    fn kind(&self) -> &'static str {
        match self {
            OldInstall::Deb => "deb",
            OldInstall::Msi(_) => "msi",
        }
    }
}

/// Sucht in der Ausgabe von `reg query … /s` nach einem Windows-Installer-Paket (Schlüssel in geschweiften Klammern).
fn msi_code(out: &str) -> Option<String> {
    let hit = |l: &&str| l.starts_with("HKEY_LOCAL_MACHINE") && l.trim_end().ends_with('}');
    let line = out.lines().find(hit)?.trim_end();
    let code = &line[line.rfind('{')?..];
    let ok = code.len() == 38 && code[1..37].chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    ok.then(|| code.to_string())
}

/// Als AppImage läuft das Programm aus einem flüchtigen Ordner; `APPIMAGE` nennt die Datei selbst.
fn own_exe() -> std::io::Result<PathBuf> {
    std::env::var("APPIMAGE").map_or_else(|_| std::env::current_exe(), |p| Ok(p.into()))
}

fn read_json(p: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(p).ok()?).ok()
}
