//! Prozesse samt Unterprozessen beenden (Linux: ganze Prozessgruppe, Windows: `taskkill /T`).

/// Beendet den Prozess und alle seine Kinder hart. Fehler (Prozess schon weg) sind kein Problem und werden ignoriert.
pub fn kill_process_tree(pid: u32) {
    #[cfg(unix)]
    {
        let Ok(p) = i32::try_from(pid) else { return };
        if p <= 1 {
            return;
        }
        // SAFETY: `kill` mit negativer PID adressiert die Prozessgruppe, die wir selbst beim Start mit `process_group(0)` angelegt haben.
        // Es werden keine Zeiger übergeben; ein ungültiges Ziel liefert nur einen Fehlercode.
        #[allow(unsafe_code)]
        unsafe {
            libc::kill(-p, libc::SIGKILL);
            libc::kill(p, libc::SIGKILL);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(0x0800_0000)
            .output();
    }
}

/// Setzt die Priorität eines Prozesses (höherer Wert = niedriger). Erhöhen darf nur root; das wird still ignoriert.
#[cfg(unix)]
pub fn set_nice(pid: u32, nice: i32) {
    // SAFETY: reiner Systemaufruf mit Zahlen, keine Zeiger; ein ungültiges Ziel liefert nur einen Fehlercode.
    #[allow(unsafe_code)]
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, pid, nice);
    }
}
