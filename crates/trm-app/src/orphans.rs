//! Server, die ein hartes Ende von TRM-Craft (Absturz, Taskmanager) überlebt haben: beim nächsten Öffnen wiedererkennen
//! und sauber beenden. Sonst wäre ihre Welt doppelt offen, und der Port bliebe belegt.

use crate::files::write_atomic;
use crate::properties;
use crate::servers::{lock, Servers};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use trm_core::rcon;

const FILE: &str = ".trm/process.json";

/// Ein Prozess. Die Nummer allein reicht nicht: Das System vergibt sie nach dem Ende neu.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Seen {
    pid: u32,
    /// Startzeit in Sekunden seit 1970.
    started: u64,
    exe: PathBuf,
}

#[derive(Debug, Serialize, Deserialize)]
struct Saved {
    server: Seen,
    /// Das TRM-Craft, dem der Server gehört. Lebt es noch (z. B. als Hintergrunddienst), ist er nicht verwaist.
    app: Seen,
    /// Ordner des Servers. In einer Kopie (Import) gilt die Datei damit nicht.
    dir: PathBuf,
}

fn seen(pid: u32) -> Option<Seen> {
    let p = Pid::from_u32(pid);
    let mut s = System::new();
    let what = ProcessRefreshKind::nothing().with_exe(UpdateKind::Always);
    s.refresh_processes_specifics(ProcessesToUpdate::Some(&[p]), true, what);
    let p = s.process(p)?;
    Some(Seen {
        pid,
        started: p.start_time(),
        exe: p.exe().map(Path::to_path_buf).unwrap_or_default(),
    })
}

impl Seen {
    /// Läuft unter dieser Nummer noch derselbe Prozess? Die Startzeit darf durch das Stellen der Uhr minimal abweichen.
    fn same(&self) -> Option<Seen> {
        seen(self.pid).filter(|s| s.started.abs_diff(self.started) <= 2)
    }

    /// Strenger, bevor etwas beendet wird: Auch das Programm muss bekannt und dasselbe sein.
    fn is_ours(&self) -> bool {
        !self.exe.as_os_str().is_empty() && self.same().is_some_and(|s| s.exe == self.exe)
    }
}

fn read(dir: &Path) -> Option<Saved> {
    serde_json::from_str(&fs::read_to_string(dir.join(FILE)).ok()?).ok()
}

/// Merkt sich den Prozess eines eben gestarteten Servers.
pub(crate) fn remember(dir: &Path, pid: u32) {
    let (Some(server), Some(app)) = (seen(pid), seen(std::process::id())) else {
        return;
    };
    let s = json!(Saved {
        server,
        app,
        dir: dir.into()
    });
    let made = fs::create_dir_all(dir.join(".trm")).and_then(|()| write_atomic(&dir.join(FILE), s.to_string().as_bytes()));
    if let Err(e) = made {
        eprintln!("TRM-Craft: Prozess des Servers nicht vermerkt: {e}");
    }
}

/// Räumt den Vermerk weg, aber nie den eines inzwischen neu gestarteten Servers.
pub(crate) fn forget(dir: &Path) {
    if read(dir).is_none_or(|s| s.server.same().is_none()) {
        let _ = fs::remove_file(dir.join(FILE));
    }
}

/// Der verwaiste Prozess dieses Servers, wenn es einen gibt.
fn left(dir: &Path) -> Option<Seen> {
    let s = read(dir)?;
    (s.dir == dir && s.app.same().is_none() && s.server.is_ours()).then_some(s.server)
}

impl Servers {
    /// Server, die noch vom letzten Mal laufen.
    pub(crate) fn orphans(&self) -> Vec<String> {
        let ids: Vec<String> = lock(&self.file).servers.iter().map(|r| r.id.clone()).collect();
        ids.into_iter().filter(|i| left(&self.server_dir(i)).is_some()).collect()
    }

    /// Beendet einen verwaisten Server: erst über RCON, sonst per Signal, nach einer Minute hart. `true`, wenn er weg ist.
    pub(crate) fn end_orphan(self: &Arc<Self>, id: &str) -> bool {
        let dir = self.server_dir(id);
        let Some(p) = left(&dir) else { return true };
        self.note(
            id,
            "[TRM-Craft] Der Server lief nach einem unerwarteten Ende von TRM-Craft weiter und wird jetzt sauber beendet.",
        );
        let wait = |limit: Duration| {
            let end = Instant::now() + limit;
            while p.is_ours() {
                if Instant::now() >= end {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            true
        };
        let props = properties::parse(&properties::read(&dir.join("server.properties")).unwrap_or_default());
        let access = props.get("rcon.port").and_then(|p| p.parse().ok()).zip(props.get("rcon.password"));
        let asked = access.is_some_and(|(port, pw)| self.o.rt.block_on(rcon::command(port, pw, "stop", Duration::from_secs(5))).is_ok());
        // Manche Server trennen die Verbindung beim Stoppen ohne Antwort. Das Signal schadet dann nicht.
        if !asked && !wait(Duration::from_millis(300)) {
            trm_platform::terminate(p.pid);
        }
        let gone = wait(self.o.second * 60) || {
            trm_platform::kill_process_tree(p.pid);
            wait(Duration::from_secs(10))
        };
        if gone {
            forget(&dir);
        } else {
            self.note(
                id,
                "[TRM-Craft] Der alte Prozess des Servers ließ sich nicht beenden. Starte den PC neu.",
            );
        }
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(dir: &Path, server: Seen, app: Seen, of: &Path) {
        fs::create_dir_all(dir.join(".trm")).unwrap();
        let s = json!(Saved {
            server,
            app,
            dir: of.into()
        });
        fs::write(dir.join(FILE), s.to_string()).unwrap();
    }

    /// Nur der eigene, wirklich verwaiste Prozess zählt.
    #[test]
    fn foreign_processes_are_never_taken_for_orphans() {
        let d = tempfile::tempdir().unwrap();
        let d = d.path();
        let me = seen(std::process::id()).unwrap();
        let dead = Seen { started: 1, ..me.clone() };
        put(d, me.clone(), dead.clone(), d);
        assert!(left(d).is_some());
        // Nummer neu vergeben: andere Startzeit oder anderes Programm.
        put(
            d,
            Seen {
                started: me.started - 60,
                ..me.clone()
            },
            dead.clone(),
            d,
        );
        assert!(left(d).is_none());
        put(
            d,
            Seen {
                exe: "/anderes/programm".into(),
                ..me.clone()
            },
            dead.clone(),
            d,
        );
        assert!(left(d).is_none());
        put(
            d,
            Seen {
                exe: PathBuf::new(),
                ..me.clone()
            },
            dead.clone(),
            d,
        );
        assert!(left(d).is_none());
        // Gehört einem laufenden TRM-Craft (Hintergrunddienst) oder stammt aus einer Kopie des Ordners.
        put(d, me.clone(), me.clone(), d);
        assert!(left(d).is_none());
        put(d, me.clone(), dead, &d.join("original"));
        assert!(left(d).is_none());
        // Der Vermerk eines laufenden Servers bleibt.
        forget(d);
        assert!(d.join(FILE).exists());
    }
}
