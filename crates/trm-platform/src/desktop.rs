//! Kleine Fragen an den Desktop, die jedes System anders beantwortet.

/// Hinweis des Systems (Windows-Benachrichtigung bzw. D-Bus). `installed`: Nur eine installierte App hat eine eigene Kennung.
pub fn notify(title: &str, body: &str, installed: bool) -> Result<(), String> {
    let mut n = notify_rust::Notification::new();
    n.summary(title).body(body).appname("TRM-Craft");
    #[cfg(target_os = "linux")]
    {
        let _ = installed;
        use crate::userinstall::{APP_ID, ICON};
        n.icon(ICON).hint(notify_rust::Hint::DesktopEntry(APP_ID.into()));
    }
    #[cfg(windows)]
    if installed {
        n.app_id("store.trmcoding.trmcraft");
    }
    n.show().map(drop).map_err(|e| e.to_string())
}

/// Zeichnet das System selbst einen durchscheinenden Hintergrund (Acrylic)? Das kann Windows 11 ab Build 22621.
pub fn acrylic() -> bool {
    #[cfg(windows)]
    return {
        let k = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE).open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
        let build = k.and_then(|k| k.get_value::<String, _>("CurrentBuildNumber"));
        build.is_ok_and(|b| b.parse::<u32>().is_ok_and(|n| n >= 22621))
    };
    #[cfg(not(windows))]
    false
}

/// Windows zeigt in „Installierte Apps“ die Version aus der Registry. Nach einem Rückfall muss sie wieder stimmen.
pub fn set_installed_version(version: &str) {
    #[cfg(windows)]
    {
        let key = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\TRM-Craft";
        let k = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).open_subkey_with_flags(key, winreg::enums::KEY_SET_VALUE);
        let _ = k.and_then(|k| k.set_value("DisplayVersion", &version));
    }
    #[cfg(not(windows))]
    let _ = version;
}

/// Wartet, bis das System das Programm beenden will (systemd, Strg+C).
pub async fn stop_signal() -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let (mut term, mut int) = (signal(SignalKind::terminate())?, signal(SignalKind::interrupt())?);
        tokio::select! { _ = term.recv() => {}, _ = int.recv() => {} }
        Ok(())
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c().await
}
