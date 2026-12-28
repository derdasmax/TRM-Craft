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

/// Bittet einen Prozess, sich sauber zu beenden (Java speichert dabei die Welt). Unter Windows gibt es das für Programme ohne Fenster nicht.
pub fn terminate(pid: u32) {
    #[cfg(unix)]
    if let Some(p) = i32::try_from(pid).ok().filter(|p| *p > 1) {
        // SAFETY: reiner Systemaufruf mit Zahlen, keine Zeiger; ein ungültiges Ziel liefert nur einen Fehlercode.
        #[allow(unsafe_code)]
        unsafe {
            libc::kill(p, libc::SIGTERM);
        }
    }
    #[cfg(not(unix))]
    let _ = pid;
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
pub fn set_nice(pid: u32, class: Class) {
    #[cfg(unix)]
    {
        let nice = match class {
            Class::Low => 10,
            Class::Normal => return,
            Class::High => -7,
        };
        // SAFETY: reiner Systemaufruf mit Zahlen, keine Zeiger; ein ungültiges Ziel liefert nur einen Fehlercode.
        #[allow(unsafe_code)]
        unsafe {
            libc::setpriority(libc::PRIO_PROCESS, pid, nice);
        }
    }
    #[cfg(not(unix))]
    let _ = (pid, class);
}

/// Wie viel Rechenzeit ein Programm bekommen soll. „Hoch“ ist nur leicht erhöht, damit der PC bedienbar bleibt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Class {
    Low,
    #[default]
    Normal,
    High,
}

/// Bereitet ein Programm so vor, dass es sich samt Unterprozessen beenden lässt und kein Konsolenfenster zeigt.
/// Unter Linux setzt [`set_nice`] die Priorität erst nach dem Start.
pub fn background(c: &mut std::process::Command, class: Class) {
    #[cfg(unix)]
    {
        let _ = class;
        std::os::unix::process::CommandExt::process_group(c, 0);
    }
    #[cfg(windows)]
    {
        let class = match class {
            Class::Low => 0x4000,
            Class::Normal => 0,
            Class::High => 0x8000,
        };
        std::os::windows::process::CommandExt::creation_flags(c, 0x0800_0000 | class);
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
    background(&mut c, Class::Normal);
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
