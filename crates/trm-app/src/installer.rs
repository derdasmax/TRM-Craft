//! Startet Installationsprogramme (Forge, Quilt, BuildTools) und reicht ihre Ausgabe zeilenweise weiter.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

fn feed(src: impl Read + Send + 'static, tx: Sender<String>) {
    std::thread::spawn(move || {
        let mut r = BufReader::new(src);
        let mut buf = Vec::new();
        // Als Bytes lesen: Unter Windows ist die Ausgabe nicht immer gültiges UTF-8.
        while matches!(r.read_until(b'\n', &mut buf), Ok(n) if n > 0) {
            let l = String::from_utf8_lossy(&buf).trim().to_string();
            buf.clear();
            if !l.is_empty() && tx.send(l).is_err() {
                return;
            }
        }
    });
}

/// Läuft bis zum Ende des Programms. Bei Zeitüberschreitung oder `cancel` wird es samt Unterprozessen beendet.
pub fn run(
    program: &Path,
    args: &[String],
    cwd: &Path,
    limit: Duration,
    cancel: &AtomicBool,
    on_line: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let mut c = Command::new(program);
    c.args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    trm_platform::background(&mut c, trm_platform::Class::Normal);
    let mut child = c
        .spawn()
        .map_err(|e| format!("Das Installationsprogramm ließ sich nicht starten: {e}"))?;
    let (tx, rx) = channel();
    if let Some(o) = child.stdout.take() {
        feed(o, tx.clone());
    }
    if let Some(e) = child.stderr.take() {
        feed(e, tx);
    }
    let deadline = Instant::now() + limit;
    let mut tail: VecDeque<String> = VecDeque::new();
    let stop = |child: &mut std::process::Child, why: &str| {
        trm_platform::kill_process_tree(child.id());
        let _ = child.wait();
        Err(why.to_string())
    };
    loop {
        if cancel.load(Ordering::SeqCst) {
            return stop(&mut child, "Die Installation wurde abgebrochen, weil TRM-Craft beendet wird.");
        }
        if Instant::now() > deadline {
            return stop(&mut child, "Die Installation hat zu lange gedauert.");
        }
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(l) => {
                on_line(&l);
                // Die Zeilen eines Java-Stacktraces verdrängen sonst die eigentliche Meldung.
                if !l.starts_with("at ") {
                    tail.push_back(l);
                    if tail.len() > 3 {
                        tail.pop_front();
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
                    if st.success() {
                        return Ok(());
                    }
                    let code = st.code().map_or_else(|| "?".into(), |c| c.to_string());
                    let last: Vec<String> = tail.into();
                    return Err(format!("Installation fehlgeschlagen (Code {code}). {}", last.join(" | ")));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}
