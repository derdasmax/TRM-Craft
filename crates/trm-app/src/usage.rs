//! Auslastung des ganzen PCs für die Anzeige in der Titelleiste.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Instant;
use sysinfo::{Components, Disks, Networks, System};

/// Prozessoren heißen je nach Hersteller anders: Intel „coretemp“, AMD „k10temp“, ältere Geräte „acpitz“.
const CPU_SENSORS: [&str; 6] = ["tctl", "package", "k10temp", "coretemp", "cpu", "acpitz"];

pub(crate) struct Meter {
    sys: System,
    net: Networks,
    parts: Components,
    disks: Disks,
    dir: PathBuf,
    last: Option<Instant>,
    n: u32,
    slow: Slow,
}

/// Werte, die sich nur langsam ändern: Sie werden seltener gelesen.
#[derive(Default)]
struct Slow {
    disk_free_gb: Option<u64>,
    battery: Option<trm_platform::power::Battery>,
    temperature: Option<u32>,
}

fn cpu_temperature(list: &[(String, f32)]) -> Option<u32> {
    let ok = |t: f32| (1.0..150.0).contains(&t).then(|| t.round() as u32);
    CPU_SENSORS
        .iter()
        .find_map(|s| list.iter().find(|(l, t)| l.to_lowercase().contains(s) && ok(*t).is_some()))
        .and_then(|(_, t)| ok(*t))
}

/// Freier Platz auf dem Laufwerk, auf dem `dir` liegt: das mit dem längsten passenden Pfad.
fn free_on(disks: &[(PathBuf, u64)], dir: &Path) -> Option<u64> {
    disks
        .iter()
        .filter(|(m, _)| dir.starts_with(m))
        .max_by_key(|(m, _)| m.as_os_str().len())
        .map(|d| d.1)
}

/// Gesendete Bytes in einer Zeitspanne als Mbit/s mit einer Nachkommastelle.
fn mbit(bytes: u64, secs: f64) -> f64 {
    if secs <= 0.0 {
        return 0.0;
    }
    (bytes as f64 * 8.0 / 1e6 / secs * 10.0).round() / 10.0
}

impl Meter {
    pub fn new(dir: &Path) -> Self {
        Self {
            sys: System::new(),
            net: Networks::new(),
            parts: Components::new(),
            disks: Disks::new(),
            dir: dir.to_path_buf(),
            last: None,
            n: 0,
            slow: Slow::default(),
        }
    }

    /// `detail`: auch Netzwerk, Laufwerk, Akku und Temperatur. Unter Windows kostet das mehr als alles andere im Leerlauf,
    /// deshalb nur, solange jemand diese Werte sieht.
    pub fn read(&mut self, detail: bool) -> Value {
        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        let mb = |b: u64| b / 1_048_576;
        let total = self.sys.total_memory();
        let mut v = json!({
            "cpu": self.sys.global_cpu_usage().round() as u32,
            "ramUsedMb": mb(total.saturating_sub(self.sys.available_memory())),
            "ramTotalMb": mb(total),
        });
        if !detail {
            // Beim nächsten Öffnen beginnt die Upload-Messung neu und alles wird sofort gelesen.
            self.last = None;
            self.n = 0;
            return v;
        }
        self.net.refresh(true);
        let secs = self.last.replace(Instant::now()).map(|t| t.elapsed().as_secs_f64());
        let sent: u64 = self
            .net
            .iter()
            .filter(|(n, _)| *n != "lo" && !n.to_lowercase().contains("loopback"))
            .map(|(_, d)| d.transmitted())
            .sum();
        // Alle 10 Messungen (20 s), beim ersten Mal sofort.
        if self.n.is_multiple_of(10) {
            self.disks.refresh(true);
            let disks: Vec<_> = self
                .disks
                .iter()
                .map(|d| (d.mount_point().to_path_buf(), d.available_space()))
                .collect();
            self.parts.refresh(true);
            let parts: Vec<_> = self
                .parts
                .iter()
                .filter_map(|c| c.temperature().map(|t| (c.label().to_string(), t)))
                .collect();
            self.slow = Slow {
                disk_free_gb: free_on(&disks, &self.dir).map(|b| b / 1_073_741_824),
                battery: trm_platform::power::battery(),
                temperature: cpu_temperature(&parts),
            };
        }
        self.n = self.n.wrapping_add(1);
        if let Some(s) = secs {
            v["uploadMbit"] = json!(mbit(sent, s));
        }
        if let Some(d) = self.slow.disk_free_gb {
            v["diskFreeGb"] = json!(d);
        }
        if let Some(b) = self.slow.battery {
            v["battery"] = json!({ "percent": b.percent, "plugged": b.plugged });
        }
        if let Some(t) = self.slow.temperature {
            v["temperature"] = json!(t);
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_cpu_sensor_over_disk() {
        let l = |v: &[(&str, f32)]| v.iter().map(|(a, b)| ((*a).to_string(), *b)).collect::<Vec<_>>();
        assert_eq!(
            cpu_temperature(&l(&[("nvme Composite", 41.0), ("k10temp Tctl", 61.6), ("acpitz temp1", 30.0)])),
            Some(62)
        );
        assert_eq!(
            cpu_temperature(&l(&[("coretemp Package id 0", 0.0), ("coretemp Core 0", 55.0)])),
            Some(55)
        );
        assert_eq!(cpu_temperature(&l(&[("nvme Composite", 41.0)])), None);
        assert_eq!(cpu_temperature(&[]), None);
    }

    #[test]
    fn finds_the_right_drive() {
        let d = [(PathBuf::from("/"), 1), (PathBuf::from("/home"), 2), (PathBuf::from("/home2"), 3)];
        assert_eq!(free_on(&d, Path::new("/home/max/trm")), Some(2));
        assert_eq!(free_on(&d, Path::new("/srv")), Some(1));
        assert_eq!(free_on(&[], Path::new("/srv")), None);
    }

    #[test]
    fn converts_upload() {
        assert!((mbit(1_250_000, 2.0) - 5.0).abs() < f64::EPSILON);
        assert!(mbit(1, 0.0).abs() < f64::EPSILON);
    }

    #[test]
    fn reads_the_real_machine() {
        let mut m = Meter::new(&std::env::temp_dir());
        assert!(m.read(true).get("uploadMbit").is_none());
        let v = m.read(true);
        assert!(v["ramTotalMb"].as_u64().unwrap() > 0 && v["uploadMbit"].as_f64().is_some(), "{v}");
        // Geschlossen: nur, was in der Titelleiste steht. Danach beginnt die Upload-Messung neu.
        let v = m.read(false);
        assert_eq!(v.as_object().unwrap().len(), 3, "{v}");
        assert!(m.read(true).get("uploadMbit").is_none());
    }
}
