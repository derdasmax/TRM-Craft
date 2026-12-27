//! Kleine Fragen an den Desktop, die jedes System anders beantwortet.

/// Hinweis des Systems (Windows-Benachrichtigung bzw. D-Bus). `installed`: Nur eine installierte App hat eine eigene Kennung.
pub fn notify(title: &str, body: &str, installed: bool) -> Result<(), String> {
    let mut n = notify_rust::Notification::new();
    n.summary(title).body(body).appname("TRM-Craft");
    #[cfg(target_os = "linux")]
    {
        let _ = installed;
        n.icon("trm-craft").hint(notify_rust::Hint::DesktopEntry("trm-craft".into()));
    }
    #[cfg(windows)]
    if installed {
        n.app_id("store.trmcoding.trmcraft");
    }
    n.show().map(drop).map_err(|e| e.to_string())
}

/// Ist die Taskleiste dunkel? Windows trennt das von den Farben der Programme; auf anderen Systemen `None`.
pub fn dark_taskbar() -> Option<bool> {
    #[cfg(windows)]
    return {
        let k = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
            .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
        let light = k.and_then(|k| k.get_value::<u32, _>("SystemUsesLightTheme"));
        Some(light.map_or(true, |v| v == 0))
    };
    #[cfg(not(windows))]
    None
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
