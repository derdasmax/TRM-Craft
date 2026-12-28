//! Linux: Das Programm liegt im Benutzerordner (`~/.local/opt/trm-craft`). So lässt es sich ohne Passwort erneuern.
//! Das `.deb` dient nur noch der ersten Installation: Beim Start von dort zieht sich die App hierher um.
//! Dazu gehören Menüeintrag, Symbole und der Befehl `trm-craft`.

use crate::{services, DirsInput};
use std::io;
use std::path::{Path, PathBuf};

/// Name des Symbols. Anders als bis 2.1, damit kein Zwischenspeicher das alte Bild zeigt.
pub const ICON: &str = "trm-craft-app";
/// Kennung des Fensters und Name des Menüeintrags. Beide müssen gleich sein, sonst zeigt KDE ein fremdes Symbol.
pub const APP_ID: &str = "TRM-Craft";
/// Damit prüft die alte Version, ob die neue auf diesem Rechner überhaupt startet. Antwort ist die Versionsnummer.
pub const SELF_TEST: &str = "--selbsttest";

const ICONS: [(&str, &[u8]); 9] = [
    ("16x16", include_bytes!("../../trm-desktop/icons/16x16.png")),
    ("24x24", include_bytes!("../../trm-desktop/icons/24x24.png")),
    ("32x32", include_bytes!("../../trm-desktop/icons/32x32.png")),
    ("48x48", include_bytes!("../../trm-desktop/icons/48x48.png")),
    ("64x64", include_bytes!("../../trm-desktop/icons/64x64.png")),
    ("128x128", include_bytes!("../../trm-desktop/icons/128x128.png")),
    ("256x256", include_bytes!("../../trm-desktop/icons/256x256.png")),
    ("512x512", include_bytes!("../../trm-desktop/icons/512x512.png")),
    ("scalable", include_bytes!("../../trm-desktop/icons/icon.svg")),
];
const TEMPLATE: &str = include_str!("../../trm-desktop/pakete/trm-craft.desktop");

/// Alles, was zur Installation im Benutzerordner gehört.
#[derive(Debug, Clone)]
pub struct UserInstall {
    root: PathBuf,
    home: PathBuf,
    data: PathBuf,
    config: PathBuf,
}

impl UserInstall {
    pub fn new(i: &DirsInput) -> Option<UserInstall> {
        let home = i.home.clone()?;
        Some(UserInstall {
            root: home.join(".local/opt/trm-craft"),
            data: i.xdg_data_home.clone().unwrap_or_else(|| home.join(".local/share")),
            config: i.xdg_config_home.clone().unwrap_or_else(|| home.join(".config")),
            home,
        })
    }

    pub fn exe(&self) -> PathBuf {
        self.root.join("trm-craft")
    }

    /// Die vorige Version. Sie bleibt liegen, bis sich die nächste bewährt hat.
    pub fn previous(&self) -> PathBuf {
        self.root.join("trm-craft.alt")
    }

    pub fn version(&self) -> Option<String> {
        let v = std::fs::read_to_string(self.root.join("version")).ok()?;
        self.exe().is_file().then(|| v.trim().to_string())
    }

    /// Setzt `new` als Programm ein. Erst wird es geprüft, dann getauscht: Bricht etwas ab, bleibt die alte Version.
    pub fn put(&self, new: &Path, version: &str) -> io::Result<()> {
        std::fs::create_dir_all(&self.root)?;
        let next = self.root.join("trm-craft.neu");
        std::fs::copy(new, &next)?;
        executable(&next)?;
        std::fs::File::open(&next)?.sync_all()?;
        if let Err(e) = self_test(&next, version) {
            let _ = std::fs::remove_file(&next);
            return Err(e);
        }
        swap(&next, &self.exe(), &self.previous())?;
        std::fs::write(self.root.join("version"), version)
    }

    /// Holt die vorige Version zurück.
    pub fn restore(&self, version: &str) -> io::Result<()> {
        std::fs::rename(self.previous(), self.exe())?;
        std::fs::write(self.root.join("version"), version)
    }

    fn entry(&self) -> PathBuf {
        self.data.join("applications").join(format!("{APP_ID}.desktop"))
    }

    /// Menüeintrag, Symbole und Befehl für `exe`. Räumt Einträge und Symbole früherer Versionen weg.
    pub fn integrate(&self, exe: &Path) -> Result<(), String> {
        let text = desktop_entry(exe)?;
        let e = |e: io::Error| e.to_string();
        let theme = self.data.join("icons/hicolor");
        for (size, bytes) in ICONS {
            let end = if size == "scalable" { "svg" } else { "png" };
            write(&theme.join(size).join("apps").join(format!("{ICON}.{end}")), bytes).map_err(e)?;
        }
        self.clean(exe);
        write(&self.entry(), text.as_bytes()).map_err(e)?;
        #[cfg(unix)]
        if exe == self.exe() {
            let link = self.home.join(".local/bin/trm-craft");
            // Nur der eigene Verweis wird ersetzt, nie ein fremdes Programm.
            if link.is_symlink() || !link.exists() {
                let _ = std::fs::create_dir_all(self.home.join(".local/bin"));
                let _ = std::fs::remove_file(&link);
                let _ = std::os::unix::fs::symlink(exe, &link);
            }
        }
        Ok(())
    }

    /// Entfernt Menüeinträge und Symbole früherer Versionen im Benutzerordner und stellt Verknüpfungen auf dem Desktop um.
    fn clean(&self, exe: &Path) {
        let ours = |f: &Path| {
            let t = std::fs::read_to_string(f).unwrap_or_default();
            t.lines().any(|l| l.trim() == "Name=TRM-Craft") && t.to_lowercase().contains("trm-craft")
        };
        let list = |d: PathBuf| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path());
        let desktop = |f: &PathBuf| f.extension().is_some_and(|e| e == "desktop");
        for f in list(self.data.join("applications")).filter(desktop) {
            if f != self.entry() && ours(&f) {
                let _ = std::fs::remove_file(f);
            }
        }
        for size in list(self.data.join("icons/hicolor")) {
            for name in ["trm-craft.png", "trm-craft.svg", "TRM-Craft.png", "net.trm.craft.png"] {
                let _ = std::fs::remove_file(size.join("apps").join(name));
            }
        }
        for dir in ["Desktop", "Schreibtisch", "Arbeitsfläche"] {
            for f in list(self.home.join(dir)).filter(desktop) {
                // Ein Verweis auf den Menüeintrag zeigt von selbst das Neue.
                if ours(&f) && !f.is_symlink() {
                    if let Ok(t) = desktop_entry(exe) {
                        let _ = std::fs::write(&f, t);
                        let _ = executable(&f);
                    }
                }
            }
        }
    }

    /// Stellt Autostart und Dienst auf das Programm im Benutzerordner um, falls sie eingerichtet sind.
    pub fn move_autostart(&self) -> Result<bool, String> {
        let exe = self.exe();
        let exe = exe.to_string_lossy();
        let auto = self.config.join("autostart/trm-craft.desktop");
        if auto.is_file() {
            std::fs::write(&auto, services::xdg_autostart_desktop(&exe)?).map_err(|e| e.to_string())?;
        }
        let unit = self.config.join("systemd/user/trm-craft.service");
        if !unit.is_file() {
            return Ok(false);
        }
        std::fs::write(&unit, services::systemd_user_unit(&exe)?).map_err(|e| e.to_string())?;
        Ok(true)
    }

    /// Sagt dem Desktop, dass sich Menü und Symbole geändert haben. Was es auf dem Rechner nicht gibt, wird übersprungen.
    pub fn refresh(&self) {
        let apps = self.data.join("applications");
        let theme = self.data.join("icons/hicolor");
        // Ohne neue Zeit am Ordner hält KDE seinen Zwischenspeicher für aktuell.
        if let Ok(d) = std::fs::File::open(&theme) {
            let _ = d.set_modified(std::time::SystemTime::now());
        }
        let (apps, theme) = (apps.to_string_lossy(), theme.to_string_lossy());
        let all: [(&str, &[&str]); 5] = [
            ("update-desktop-database", &["-q", &apps]),
            ("gtk-update-icon-cache", &["-q", "-t", "-f", &theme]),
            ("kbuildsycoca6", &[]),
            ("kbuildsycoca5", &[]),
            (
                "dbus-send",
                &[
                    "--session",
                    "--type=signal",
                    "/KIconLoader",
                    "org.kde.KIconLoader.iconChanged",
                    "int32:0",
                ],
            ),
        ];
        for (tool, args) in all {
            let mut c = crate::quiet_command(tool);
            c.args(args);
            let _ = crate::output_within(c, std::time::Duration::from_secs(20));
        }
    }

    /// Läuft das Programm aus dem Paket des Systems, zieht es hierher um. Liefert das Programm, das weiterlaufen soll.
    pub fn move_in(&self, running: &Path, version: &str) -> Result<PathBuf, String> {
        let newer = |have: &str| numbers(have) >= numbers(version);
        if !self.version().is_some_and(|v| newer(&v)) {
            self.put(running, version).map_err(|e| e.to_string())?;
        }
        self.integrate(&self.exe())?;
        if self.move_autostart()? {
            let mut c = crate::quiet_command("systemctl");
            c.args(["--user", "daemon-reload"]);
            let _ = crate::output_within(c, std::time::Duration::from_secs(20));
        }
        Ok(self.exe())
    }
}

/// `2.10.1-beta.2` → `[2, 10, 1, 0, 2]`. Eine Beta kommt vor der fertigen Version.
fn numbers(v: &str) -> Vec<u64> {
    let (main, pre) = v.split_once('-').map_or((v, None), |(m, p)| (m, Some(p)));
    let mut n: Vec<u64> = main.split('.').map(|x| x.parse().unwrap_or(0)).collect();
    n.resize(3, 0);
    match pre {
        None => n.push(1),
        Some(p) => n.extend([0, p.rsplit('.').next().and_then(|x| x.parse().ok()).unwrap_or(0)]),
    }
    n
}

/// Gehört dieses Programm zu einem Paket des Systems?
pub fn from_system(exe: &Path) -> bool {
    ["/usr/", "/opt/"].iter().any(|d| exe.starts_with(d))
}

fn write(f: &Path, bytes: &[u8]) -> io::Result<()> {
    f.parent().map_or(Ok(()), std::fs::create_dir_all)?;
    if std::fs::read(f).is_ok_and(|b| b == bytes) {
        return Ok(());
    }
    let tmp = f.with_extension("neu");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(tmp, f)
}

pub fn executable(f: &Path) -> io::Result<()> {
    #[cfg(unix)]
    std::fs::set_permissions(f, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
    #[cfg(not(unix))]
    let _ = f;
    Ok(())
}

/// Startet `exe` kurz ohne Fenster. So fallen fehlende Bibliotheken und gesperrte Ordner auf, bevor etwas ersetzt wird.
pub fn self_test(exe: &Path, version: &str) -> io::Result<()> {
    let mut c = crate::quiet_command(exe);
    c.arg(SELF_TEST);
    let out = crate::output_within(c, std::time::Duration::from_secs(60))?;
    let said = String::from_utf8_lossy(&out.stdout);
    if out.status.success() && said.trim() == version {
        return Ok(());
    }
    let why = String::from_utf8_lossy(&out.stderr);
    let why = why.trim().lines().last().unwrap_or("keine Antwort");
    Err(io::Error::other(format!(
        "Die neue Version startet auf diesem Rechner nicht ({} statt {version}): {why}",
        said.trim()
    )))
}

/// Tauscht `now` gegen `next` und hebt das Bisherige als `old` auf. Zu jedem Zeitpunkt gibt es ein ganzes Programm.
pub fn swap(next: &Path, now: &Path, old: &Path) -> io::Result<()> {
    if now.is_file() {
        let _ = std::fs::remove_file(old);
        if std::fs::hard_link(now, old).is_err() {
            std::fs::copy(now, old)?;
        }
    }
    std::fs::rename(next, now)
}

/// Text des Menüeintrags für ein Programm im Benutzerordner.
fn desktop_entry(exe: &Path) -> Result<String, String> {
    let path = exe.to_string_lossy();
    if path.contains(['\n', '\r']) {
        return Err("Der Programmpfad enthält unerlaubte Zeichen.".into());
    }
    // In `Exec` stehen Pfade mit Sonderzeichen in Anführungszeichen, `%` leitet Platzhalter ein.
    let quoted: String = path
        .chars()
        .flat_map(|c| if "\"`$\\".contains(c) { vec!['\\', c] } else { vec![c] })
        .collect();
    let quoted = format!("\"{}\"", quoted.replace('%', "%%"));
    Ok(TEMPLATE
        .replace("{{name}}", "TRM-Craft")
        .replace("{{categories}}", "Game;Utility;")
        .replace("Exec={{exec}}", &format!("Exec={quoted}"))
        .replace("Type=Application\n", &format!("Type=Application\nTryExec={path}\n")))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn home() -> (tempfile::TempDir, UserInstall) {
        let d = tempfile::tempdir().unwrap();
        let i = DirsInput {
            home: Some(d.path().into()),
            ..DirsInput::default()
        };
        let u = UserInstall::new(&i).unwrap();
        (d, u)
    }

    /// Ein „Programm“, das auf `--selbsttest` seine Version nennt.
    fn program(dir: &Path, name: &str, version: &str) -> PathBuf {
        let f = dir.join(name);
        std::fs::write(&f, format!("#!/bin/sh\necho {version}\n")).unwrap();
        f
    }

    #[test]
    fn moves_in_and_brings_menu_icons_and_autostart_along() {
        let (d, u) = home();
        let cfg = d.path().join(".config");
        std::fs::create_dir_all(cfg.join("autostart")).unwrap();
        std::fs::create_dir_all(cfg.join("systemd/user")).unwrap();
        std::fs::write(cfg.join("autostart/trm-craft.desktop"), "Exec=/usr/bin/trm-craft --hidden").unwrap();
        std::fs::write(cfg.join("systemd/user/trm-craft.service"), "ExecStart=/usr/bin/trm-craft").unwrap();
        let p = program(d.path(), "paket", "2.2.0");
        let exe = u.move_in(&p, "2.2.0").unwrap();
        assert_eq!(
            (exe.clone(), u.version().as_deref()),
            (d.path().join(".local/opt/trm-craft/trm-craft"), Some("2.2.0"))
        );
        let t = std::fs::read_to_string(d.path().join(".local/share/applications/TRM-Craft.desktop")).unwrap();
        assert!(t.contains(&format!("Exec=\"{}\"\n", exe.display())), "{t}");
        assert!(
            t.contains(&format!("Exec=\"{}\" --flyout\n", exe.display())) && !t.contains("{{"),
            "{t}"
        );
        assert!(
            t.contains("\nIcon=trm-craft-app\n") && t.contains("\nStartupWMClass=TRM-Craft\n"),
            "{t}"
        );
        for s in ["16x16", "24x24", "32x32", "48x48", "64x64", "128x128", "256x256", "512x512"] {
            assert!(
                d.path()
                    .join(format!(".local/share/icons/hicolor/{s}/apps/trm-craft-app.png"))
                    .is_file(),
                "{s}"
            );
        }
        assert!(d
            .path()
            .join(".local/share/icons/hicolor/scalable/apps/trm-craft-app.svg")
            .is_file());
        assert_eq!(std::fs::read_link(d.path().join(".local/bin/trm-craft")).unwrap(), exe);
        for f in ["autostart/trm-craft.desktop", "systemd/user/trm-craft.service"] {
            let t = std::fs::read_to_string(cfg.join(f)).unwrap();
            assert!(t.contains(&*exe.to_string_lossy()) && !t.contains("/usr/bin"), "{t}");
        }
    }

    #[test]
    fn a_program_that_does_not_start_changes_nothing() {
        let (d, u) = home();
        u.put(&program(d.path(), "a", "2.2.0"), "2.2.0").unwrap();
        let bad = d.path().join("b");
        std::fs::write(&bad, "#!/bin/sh\necho 'libfehlt.so nicht gefunden' >&2; exit 127\n").unwrap();
        let e = u.put(&bad, "2.2.1").unwrap_err().to_string();
        assert!(e.contains("libfehlt.so"), "{e}");
        assert_eq!(u.version().as_deref(), Some("2.2.0"));
        assert!(self_test(&u.exe(), "2.2.0").is_ok() && !d.path().join(".local/opt/trm-craft/trm-craft.neu").exists());
        // Falsche Version in der Datei: auch nicht.
        assert!(u.put(&program(d.path(), "c", "2.2.9"), "2.2.1").is_err());
    }

    #[test]
    fn the_previous_version_comes_back() {
        let (d, u) = home();
        u.put(&program(d.path(), "a", "2.2.0"), "2.2.0").unwrap();
        u.put(&program(d.path(), "b", "2.2.1"), "2.2.1").unwrap();
        assert!(self_test(&u.exe(), "2.2.1").is_ok() && self_test(&u.previous(), "2.2.0").is_ok());
        u.restore("2.2.0").unwrap();
        assert!(self_test(&u.exe(), "2.2.0").is_ok() && u.version().as_deref() == Some("2.2.0"));
    }

    #[test]
    fn an_older_package_does_not_replace_a_newer_version() {
        let (d, u) = home();
        u.put(&program(d.path(), "a", "2.10.0"), "2.10.0").unwrap();
        u.move_in(&program(d.path(), "b", "2.9.0"), "2.9.0").unwrap();
        assert_eq!(u.version().as_deref(), Some("2.10.0"));
        u.move_in(&program(d.path(), "c", "2.11.0-beta.1"), "2.11.0-beta.1").unwrap();
        assert_eq!(u.version().as_deref(), Some("2.11.0-beta.1"));
        assert!(numbers("2.11.0") > numbers("2.11.0-beta.9"));
    }

    #[test]
    fn old_entries_and_icons_disappear_but_foreign_ones_stay() {
        let (d, u) = home();
        let apps = d.path().join(".local/share/applications");
        let icons = d.path().join(".local/share/icons/hicolor/48x48/apps");
        for p in [&apps, &icons, &d.path().join("Desktop")] {
            std::fs::create_dir_all(p).unwrap();
        }
        let old = "[Desktop Entry]\nName=TRM-Craft\nExec=/home/x/TRM-Craft.AppImage\nIcon=trm-craft\n";
        std::fs::write(apps.join("appimagekit_123-trm-craft.desktop"), old).unwrap();
        std::fs::write(d.path().join("Desktop/TRM-Craft.desktop"), old).unwrap();
        std::fs::write(
            apps.join("anderes.desktop"),
            "[Desktop Entry]\nName=Anderes\nExec=trm-craft-helfer\n",
        )
        .unwrap();
        std::fs::write(icons.join("trm-craft.png"), "alt").unwrap();
        std::fs::write(icons.join("firefox.png"), "fremd").unwrap();
        u.integrate(Path::new("/home/x/Programme/TRM Craft.AppImage")).unwrap();
        assert!(!apps.join("appimagekit_123-trm-craft.desktop").exists() && !icons.join("trm-craft.png").exists());
        assert!(apps.join("anderes.desktop").exists() && icons.join("firefox.png").exists());
        let t = std::fs::read_to_string(d.path().join("Desktop/TRM-Craft.desktop")).unwrap();
        assert!(
            t.contains("Icon=trm-craft-app") && t.contains("Exec=\"/home/x/Programme/TRM Craft.AppImage\"\n"),
            "{t}"
        );
        // Ein AppImage bekommt keinen Befehl in ~/.local/bin.
        assert!(!d.path().join(".local/bin/trm-craft").exists());
        assert!(u.integrate(Path::new("/x\nExec=böse")).is_err());
    }

    #[test]
    fn recognises_packages_of_the_system() {
        assert!(from_system(Path::new("/usr/bin/trm-craft")) && !from_system(Path::new("/home/max/.local/opt/trm-craft/trm-craft")));
    }
}
