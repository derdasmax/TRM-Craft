//! Hintergrundbetrieb und Autostart: systemd-User-Dienst und KDE-/XDG-Autostart (Linux), Autostart-Eintrag (Windows).

/// `~/.config/systemd/user/trm-craft.service`: Server laufen auch ohne Anmeldung am Desktop.
pub fn systemd_user_unit(exe: &str) -> Result<String, String> {
    if exe.contains('\n') || exe.contains('\r') || exe.contains('"') {
        return Err("Der Programmpfad enthält unerlaubte Zeichen.".into());
    }
    // `%` leitet in Unit-Dateien Platzhalter ein. Ist die App deinstalliert, startet der Dienst einfach nicht mehr.
    let exe = exe.replace('%', "%%");
    Ok(format!(
        "[Unit]\nDescription=TRM-Craft (Minecraft-Server ohne Fenster)\nAfter=network-online.target\nConditionPathExists={exe}\n\n[Service]\nType=simple\nExecStart=\"{exe}\" --headless\nRestart=on-failure\nRestartSec=5\n# Zuerst nur der App Bescheid geben: Sie speichert die Welten und beendet dann die Server selbst.\nKillMode=mixed\nTimeoutStopSec=120\n# Nur der eigene Nutzer, keine zusätzlichen Rechte:\nNoNewPrivileges=true\n\n[Install]\nWantedBy=default.target\n"
    ))
}

/// `~/.config/autostart/trm-craft.desktop` (KDE Plasma und alle XDG-Desktops).
pub fn xdg_autostart_desktop(exe: &str) -> Result<String, String> {
    if exe.contains('\n') || exe.contains('\r') {
        return Err("Der Programmpfad enthält unerlaubte Zeichen.".into());
    }
    let escaped = exe.replace('\\', "\\\\").replace(' ', "\\ ");
    Ok(format!("[Desktop Entry]\nType=Application\nName=TRM-Craft\nComment=Minecraft-Server verwalten\nTryExec={exe}\nExec={escaped} --hidden\nIcon=trm-craft-app\nTerminal=false\nCategories=Game;Utility;\nX-GNOME-Autostart-enabled=true\n"))
}

/// Windows: Wert unter `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
pub const WINDOWS_RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

pub fn windows_run_value(exe: &str) -> Result<String, String> {
    if exe.contains('"') || exe.contains('\n') {
        return Err("Der Programmpfad enthält unerlaubte Zeichen.".into());
    }
    Ok(format!("\"{exe}\" --hidden"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systemd_unit_is_valid_and_hardened() {
        let u = systemd_user_unit("/usr/bin/trm-craft").unwrap();
        assert!(
            u.contains("ExecStart=\"/usr/bin/trm-craft\" --headless")
                && u.contains("NoNewPrivileges=true")
                && u.contains("WantedBy=default.target")
        );
        assert!(u.contains("\nConditionPathExists=/usr/bin/trm-craft\n"));
        assert!(systemd_user_unit("/a%b").unwrap().contains("\"/a%%b\""));
        assert!(systemd_user_unit("/x\nExecStart=/bin/evil").is_err());
        assert!(systemd_user_unit("/x\"y").is_err());
    }

    #[test]
    fn desktop_file_escapes_spaces() {
        let d = xdg_autostart_desktop("/opt/TRM Craft/trm-craft").unwrap();
        assert!(d.contains("Exec=/opt/TRM\\ Craft/trm-craft --hidden"));
        assert!(xdg_autostart_desktop("/x\nExec=/bin/evil").is_err());
    }

    #[test]
    fn windows_value_is_quoted() {
        assert_eq!(
            windows_run_value(r"C:\Program Files\TRM-Craft\TRM-Craft.exe").unwrap(),
            "\"C:\\Program Files\\TRM-Craft\\TRM-Craft.exe\" --hidden"
        );
        assert!(windows_run_value("a\"b").is_err());
    }
}
