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

/// Benutzer- und Gruppennummer des angemeldeten Nutzers.
#[cfg(unix)]
pub fn user_ids() -> (u32, u32) {
    // SAFETY: Beide Aufrufe haben keine Argumente und können nicht fehlschlagen.
    #[allow(unsafe_code)]
    unsafe {
        (libc::getuid(), libc::getgid())
    }
}
#[cfg(not(unix))]
pub fn user_ids() -> (u32, u32) {
    (0, 0)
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

/// Programm im Hintergrund, unter Windows ohne aufblitzendes Konsolenfenster.
pub fn quiet_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[allow(unused_mut)]
    let mut c = std::process::Command::new(program);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
    c
}

/// Ausgabe eines Programms, höchstens `limit` lang. Danach wird es samt Unterprozessen beendet.
pub fn output_within(mut c: std::process::Command, limit: std::time::Duration) -> std::io::Result<std::process::Output> {
    use std::process::Stdio;
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut c, 0);
    let child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let pid = child.id();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || tx.send(child.wait_with_output()));
    rx.recv_timeout(limit).unwrap_or_else(|_| {
        kill_process_tree(pid);
        Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "Das Programm hat zu lange gebraucht.",
        ))
    })
}
