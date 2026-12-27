//! Hintergrundbetrieb und Autostart: systemd-User-Dienst und KDE-/XDG-Autostart (Linux), Autostart-Eintrag (Windows).

/// `~/.config/systemd/user/trm-craft.service`: läuft weiter, wenn das Fenster zu ist.
pub fn systemd_user_unit(exe: &str) -> Result<String, String> {
    if exe.contains('\n') || exe.contains('\r') || exe.contains('"') {
        return Err("Der Programmpfad enthält unerlaubte Zeichen.".into());
    }
    Ok(format!(
        "[Unit]\nDescription=TRM-Craft (Minecraft-Server verwalten)\nAfter=graphical-session.target network-online.target\n\n[Service]\nType=simple\nExecStart=\"{exe}\" --background\nRestart=on-failure\nRestartSec=5\n# Nur der eigene Nutzer, keine zusätzlichen Rechte:\nNoNewPrivileges=true\n\n[Install]\nWantedBy=default.target\n"
    ))
}

/// `~/.config/autostart/trm-craft.desktop` (KDE Plasma und alle XDG-Desktops).
pub fn xdg_autostart_desktop(exe: &str) -> Result<String, String> {
    if exe.contains('\n') || exe.contains('\r') {
        return Err("Der Programmpfad enthält unerlaubte Zeichen.".into());
    }
    let escaped = exe.replace('\\', "\\\\").replace(' ', "\\ ");
    Ok(format!("[Desktop Entry]\nType=Application\nName=TRM-Craft\nComment=Minecraft-Server verwalten\nExec={escaped} --background\nIcon=trm-craft\nTerminal=false\nCategories=Game;Utility;\nX-GNOME-Autostart-enabled=true\n"))
}

/// Windows: Wert unter `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
pub const WINDOWS_RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

pub fn windows_run_value(exe: &str) -> Result<String, String> {
    if exe.contains('"') || exe.contains('\n') {
        return Err("Der Programmpfad enthält unerlaubte Zeichen.".into());
    }
    Ok(format!("\"{exe}\" --background"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systemd_unit_is_valid_and_hardened() {
        let u = systemd_user_unit("/usr/bin/trm-craft").unwrap();
        assert!(
            u.contains("ExecStart=\"/usr/bin/trm-craft\" --background")
                && u.contains("NoNewPrivileges=true")
                && u.contains("WantedBy=default.target")
        );
        assert!(systemd_user_unit("/x\nExecStart=/bin/evil").is_err());
        assert!(systemd_user_unit("/x\"y").is_err());
    }

    #[test]
    fn desktop_file_escapes_spaces() {
        let d = xdg_autostart_desktop("/opt/TRM Craft/trm-craft").unwrap();
        assert!(d.contains("Exec=/opt/TRM\\ Craft/trm-craft --background"));
        assert!(xdg_autostart_desktop("/x\nExec=/bin/evil").is_err());
    }

    #[test]
    fn windows_value_is_quoted() {
        assert_eq!(
            windows_run_value(r"C:\Program Files\TRM-Craft\TRM-Craft.exe").unwrap(),
            "\"C:\\Program Files\\TRM-Craft\\TRM-Craft.exe\" --background"
        );
        assert!(windows_run_value("a\"b").is_err());
    }
}
