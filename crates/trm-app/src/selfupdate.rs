//! Der Wächter: ein kleiner Helfer aus der alten Version, der eine neue einsetzt, während die App zu ist.
//! Er zeigt nie ein Fenster. Meldet sich die neue Version nicht gesund, holt er die alte zurück und startet sie.
//!
//! Unter Windows lässt sich ein laufendes Programm nicht ersetzen, deshalb läuft der Wächter als Kopie der alten App.
//! Diese Kopie ist zugleich die Sicherung.

use crate::crashguard::Guard;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};
use trm_platform::userinstall::{executable, self_test};

/// Aufruf des Wächters: `trm-craft --update-waechter <plan.json>`.
pub const ARG: &str = "--update-waechter";
/// Nennt der neuen Version die Datei, die sie anlegt, sobald ihre Oberfläche steht.
pub const HEALTH: &str = "TRM_UPDATE_GESUND";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Plan {
    /// Auf das Ende dieses Prozesses wird gewartet.
    pub pid: u32,
    /// Das Programm, das danach laufen soll, und die Sicherung der alten Version.
    pub target: PathBuf,
    pub backup: PathBuf,
    /// Das bisher laufende Programm. Nur beim Umzug aus „Programme“ ein anderes als `target`.
    pub fallback: PathBuf,
    /// Windows: der Installer, der still ausgeführt wird. Unter Linux ist das Programm schon getauscht.
    pub setup: Option<PathBuf>,
    pub version: String,
    pub old_version: String,
    /// Datei mit der Versionsnummer neben dem Programm (Linux).
    pub version_file: Option<PathBuf>,
    pub relaunch: bool,
    pub args: Vec<String>,
    /// Datenordner: Dort steht, welche Versionen nichts taugen.
    pub data: PathBuf,
    /// So lange darf die neue Version brauchen, bis ihre Oberfläche steht.
    pub patience_secs: u64,
}

impl Plan {
    fn health(&self) -> PathBuf {
        self.backup.with_extension("gesund")
    }

    pub fn save(&self, file: &Path) -> io::Result<()> {
        std::fs::write(file, serde_json::to_vec(self)?)
    }

    pub fn load(file: &Path) -> io::Result<Plan> {
        Ok(serde_json::from_slice(&std::fs::read(file)?)?)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Eingesetzt, aber nicht gestartet (Update beim Beenden).
    Installed,
    Healthy,
    /// Die alte Version ist wieder da.
    RolledBack(String),
}

fn alive(pid: u32) -> bool {
    use sysinfo::{Pid, ProcessStatus, ProcessesToUpdate, System};
    let id = Pid::from_u32(pid);
    let mut s = System::new();
    s.refresh_processes(ProcessesToUpdate::Some(&[id]), true);
    s.process(id).is_some_and(|p| p.status() != ProcessStatus::Zombie)
}

/// Ersetzt `target` durch die Sicherung. Klappt auch, wenn `target` gerade läuft: Umbenennen darf man es überall.
pub fn put_back(backup: &Path, target: &Path) -> io::Result<()> {
    let (next, gone) = (target.with_extension("neu"), target.with_extension("weg"));
    std::fs::copy(backup, &next)?;
    executable(&next)?;
    let _ = std::fs::remove_file(&gone);
    if target.exists() {
        std::fs::rename(target, &gone)?;
    }
    if let Err(e) = std::fs::rename(&next, target) {
        let _ = std::fs::rename(&gone, target);
        return Err(e);
    }
    let _ = std::fs::remove_file(gone);
    Ok(())
}

fn launch(exe: &Path, args: &[String], health: Option<&Path>) -> io::Result<Child> {
    let mut c = trm_platform::quiet_command(exe);
    c.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c.env_remove(HEALTH);
    if let Some(h) = health {
        c.env(HEALTH, h);
    }
    c.spawn()
}

/// Führt den Plan aus. Alles, was schiefgeht, endet mit der alten Version.
pub fn run(p: &Plan) -> io::Result<Outcome> {
    let end = Instant::now() + Duration::from_secs(180);
    while p.pid != 0 && alive(p.pid) {
        if Instant::now() > end {
            return Err(io::Error::other("Die App hat sich nicht beendet."));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = std::fs::remove_file(p.health());
    if let Err(e) = install(p) {
        return back(p, &e.to_string());
    }
    if !p.relaunch {
        return Ok(Outcome::Installed);
    }
    let mut child = match launch(&p.target, &p.args, Some(&p.health())) {
        Ok(c) => c,
        Err(e) => return back(p, &e.to_string()),
    };
    let end = Instant::now() + Duration::from_secs(p.patience_secs);
    while Instant::now() < end {
        if p.health().is_file() {
            let _ = std::fs::remove_file(p.health());
            return Ok(Outcome::Healthy);
        }
        // Ist sie zu, ohne sich gemeldet zu haben, ist sie abgestürzt.
        if let Ok(Some(code)) = child.try_wait() {
            return back(p, &format!("beendet mit {code}"));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // Sie läuft, nur sehr langsam. Startet sie wirklich nicht durch, greift der Rückfall-Schutz beim nächsten Start.
    Ok(Outcome::Healthy)
}

fn install(p: &Plan) -> io::Result<()> {
    if let Some(setup) = &p.setup {
        // `/S`: ohne jedes Fenster. `/UPDATE`: Verknüpfungen und Autostart bleiben.
        let mut c = trm_platform::quiet_command(setup);
        c.args(["/S", "/UPDATE"]);
        let out = trm_platform::output_within(c, Duration::from_secs(300))?;
        if !out.status.success() {
            return Err(io::Error::other(format!("Installer: {}", out.status)));
        }
        let _ = std::fs::remove_file(setup);
    }
    // Direkt nach dem Schreiben hält der Virenscanner die Datei manchmal noch fest.
    let mut tries = 0;
    while let Err(e) = self_test(&p.target, &p.version) {
        tries += 1;
        if tries >= 5 {
            return Err(e);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Ok(())
}

fn back(p: &Plan, why: &str) -> io::Result<Outcome> {
    let g = Guard::new(&p.data, &p.old_version);
    g.reject(&p.version);
    if p.target.exists() || p.target == p.fallback {
        // Hat der Installer nichts verändert, ist die alte Version noch da.
        if self_test(&p.target, &p.old_version).is_err() {
            put_back(&p.backup, &p.target)?;
        }
        if let Some(f) = &p.version_file {
            std::fs::write(f, &p.old_version)?;
        }
        trm_platform::desktop::set_installed_version(&p.old_version);
    }
    if p.relaunch {
        launch(&p.fallback, &p.args, None)?;
    }
    Ok(Outcome::RolledBack(why.into()))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    struct T {
        dir: tempfile::TempDir,
        plan: Plan,
    }

    /// `body` läuft beim normalen Start, auf den Selbsttest antwortet jedes „Programm“ mit seiner Version.
    fn program(f: &Path, version: &str, body: &str) {
        let text = format!(
            "#!/bin/sh\n[ \"$1\" = --selbsttest ] && {{ echo {version}; exit 0; }}\necho \"{version} $*\" >> {}\n{body}\n",
            log(f).display()
        );
        std::fs::write(f, text).unwrap();
        executable(f).unwrap();
    }

    fn log(f: &Path) -> PathBuf {
        f.parent().unwrap().join("log")
    }

    fn setup(new_body: &str) -> T {
        let dir = tempfile::tempdir().unwrap();
        let (target, backup) = (dir.path().join("app"), dir.path().join("app.alt"));
        program(&target, "2.2.1", new_body);
        program(&backup, "2.2.0", "sleep 1");
        std::fs::write(dir.path().join("version"), "2.2.1").unwrap();
        let plan = Plan {
            target: target.clone(),
            fallback: target,
            backup,
            version: "2.2.1".into(),
            old_version: "2.2.0".into(),
            version_file: Some(dir.path().join("version")),
            relaunch: true,
            args: vec!["--hidden".into()],
            data: dir.path().into(),
            patience_secs: 10,
            ..Plan::default()
        };
        T { dir, plan }
    }

    impl T {
        fn started(&self) -> String {
            std::thread::sleep(Duration::from_millis(300));
            std::fs::read_to_string(self.dir.path().join("log")).unwrap_or_default()
        }
        fn version(&self) -> String {
            std::fs::read_to_string(self.dir.path().join("version")).unwrap()
        }
    }

    #[test]
    fn a_healthy_version_stays() {
        let t = setup("touch \"$TRM_UPDATE_GESUND\"; sleep 1");
        assert_eq!(run(&t.plan).unwrap(), Outcome::Healthy);
        assert_eq!((t.started().as_str(), t.version().as_str()), ("2.2.1 --hidden\n", "2.2.1"));
        assert!(!Guard::new(t.dir.path(), "2.2.0").is_bad("2.2.1"));
    }

    #[test]
    fn a_crashing_version_is_replaced_by_the_old_one() {
        let t = setup("exit 3");
        assert!(matches!(run(&t.plan).unwrap(), Outcome::RolledBack(_)));
        assert_eq!(
            (t.started().as_str(), t.version().as_str()),
            ("2.2.1 --hidden\n2.2.0 --hidden\n", "2.2.0")
        );
        self_test(&t.plan.target, "2.2.0").unwrap();
        let g = Guard::new(t.dir.path(), "2.2.0");
        assert!(g.is_bad("2.2.1") && g.take_notice().as_deref() == Some("2.2.1"));
    }

    #[test]
    fn a_broken_file_never_starts() {
        let t = setup("");
        std::fs::write(&t.plan.target, "kaputt").unwrap();
        assert!(matches!(run(&t.plan).unwrap(), Outcome::RolledBack(_)));
        assert_eq!(t.started(), "2.2.0 --hidden\n");
        // Beim Beenden: zurück, aber nichts öffnen.
        let mut t = setup("");
        std::fs::write(&t.plan.target, "kaputt").unwrap();
        t.plan.relaunch = false;
        assert!(matches!(run(&t.plan).unwrap(), Outcome::RolledBack(_)));
        assert_eq!((t.started().as_str(), t.version().as_str()), ("", "2.2.0"));
    }

    #[test]
    fn a_failing_installer_leaves_the_old_version_running() {
        let mut t = setup("sleep 1");
        program(&t.plan.target, "2.2.0", "sleep 1");
        let s = t.dir.path().join("setup");
        std::fs::write(&s, "#!/bin/sh\nexit 2\n").unwrap();
        executable(&s).unwrap();
        t.plan.setup = Some(s);
        assert!(matches!(run(&t.plan).unwrap(), Outcome::RolledBack(_)));
        assert_eq!(t.started(), "2.2.0 --hidden\n");
    }

    #[test]
    fn the_installer_runs_silently_after_the_app_is_closed() {
        let mut t = setup("");
        let (s, file) = (t.dir.path().join("setup"), t.dir.path().join("plan.json"));
        std::fs::write(&s, format!("#!/bin/sh\necho \"setup $*\" >> {}\n", log(&s).display())).unwrap();
        executable(&s).unwrap();
        let mut app = std::process::Command::new("sleep").arg("1").spawn().unwrap();
        (t.plan.setup, t.plan.relaunch, t.plan.pid) = (Some(s), false, app.id());
        t.plan.save(&file).unwrap();
        let start = Instant::now();
        assert_eq!(run(&Plan::load(&file).unwrap()).unwrap(), Outcome::Installed);
        assert!(start.elapsed() > Duration::from_millis(700));
        app.wait().unwrap();
        assert_eq!(t.started(), "setup /S /UPDATE\n");
    }
}
