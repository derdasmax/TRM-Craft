//! Dual-Boot: gemeinsame Partition finden, Windows-Schnellstart prüfen, Einbinden unter Linux vorbereiten.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Partition {
    pub name: String,
    pub fstype: String,
    pub label: Option<String>,
    pub uuid: String,
    pub size_bytes: u64,
    pub mountpoint: Option<String>,
}

/// Liest die Ausgabe von `lsblk -J -b -o NAME,FSTYPE,LABEL,UUID,SIZE,MOUNTPOINTS`.
pub fn parse_lsblk(json: &str) -> Vec<Partition> {
    fn walk(devs: &[Value], out: &mut Vec<Partition>) {
        for d in devs {
            let s = |k: &str| d[k].as_str().map(str::to_string);
            if let (Some(name), Some(fstype), Some(uuid)) = (s("name"), s("fstype"), s("uuid")) {
                let size = d["size"]
                    .as_u64()
                    .or_else(|| d["size"].as_str().and_then(|x| x.parse().ok()))
                    .unwrap_or(0);
                let mount = d["mountpoints"]
                    .as_array()
                    .and_then(|a| a.iter().find_map(|m| m.as_str().map(str::to_string)))
                    .or_else(|| s("mountpoint"));
                out.push(Partition {
                    name,
                    fstype,
                    label: s("label"),
                    uuid,
                    size_bytes: size,
                    mountpoint: mount,
                });
            }
            if let Some(c) = d["children"].as_array() {
                walk(c, out);
            }
        }
    }
    let mut out = Vec::new();
    if let Ok(v) = serde_json::from_str::<Value>(json) {
        if let Some(a) = v["blockdevices"].as_array() {
            walk(a, &mut out);
        }
    }
    out
}

const SYSTEM_MOUNTS: [&str; 6] = ["/", "/boot", "/boot/efi", "/home", "/usr", "/var"];

/// Partitionen, die sich als gemeinsamer Datenordner eignen: NTFS oder exFAT (lesen und schreiben unter beiden Systemen),
/// keine Systempartitionen von Linux, mindestens 2 GB.
pub fn shared_candidates(all: &[Partition]) -> Vec<Partition> {
    all.iter()
        .filter(|p| matches!(p.fstype.as_str(), "ntfs" | "exfat") && p.size_bytes >= 2 * 1024 * 1024 * 1024)
        .filter(|p| p.mountpoint.as_deref().is_none_or(|m| !SYSTEM_MOUNTS.contains(&m)))
        // Die Windows-Systempartition (meist mit Windows-Ordner) wird nicht vorgeschlagen, wenn sie klar als solche beschriftet ist.
        .filter(|p| {
            !p.label
                .as_deref()
                .is_some_and(|l| l.eq_ignore_ascii_case("system reserved") || l.eq_ignore_ascii_case("recovery"))
        })
        .cloned()
        .collect()
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum MountError {
    #[error("Ungültige Partitions-ID.")]
    BadUuid,
    #[error("Ungültiger Einhängepunkt.")]
    BadMountpoint,
    #[error("Dateisystem „{0}“ wird nicht unterstützt (nur NTFS und exFAT).")]
    BadFs(String),
}

fn check(uuid: &str, mountpoint: &str) -> Result<(), MountError> {
    if uuid.is_empty() || !uuid.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(MountError::BadUuid);
    }
    if !mountpoint.starts_with('/') || mountpoint.contains(char::is_whitespace) || mountpoint.contains("..") || mountpoint == "/" {
        return Err(MountError::BadMountpoint);
    }
    Ok(())
}

/// Zeile für `/etc/fstab`: wird beim Start eingebunden, ohne den Systemstart zu blockieren (`nofail`), Besitzer ist der Nutzer.
pub fn fstab_line(uuid: &str, mountpoint: &str, fstype: &str, uid: u32, gid: u32) -> Result<String, MountError> {
    check(uuid, mountpoint)?;
    let opts = match fstype {
        "ntfs" => format!("rw,uid={uid},gid={gid},umask=022,windows_names,nofail,x-systemd.automount,x-systemd.device-timeout=5"),
        "exfat" => format!("rw,uid={uid},gid={gid},umask=022,nofail,x-systemd.automount,x-systemd.device-timeout=5"),
        other => return Err(MountError::BadFs(other.to_string())),
    };
    // Der Treiber `ntfs3` ist im Debian-Kernel enthalten und schneller als ntfs-3g.
    let fs = if fstype == "ntfs" { "ntfs3" } else { "exfat" };
    Ok(format!("UUID={uuid} {mountpoint} {fs} {opts} 0 0"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FastStartup {
    On,
    Off,
    Unknown,
}

/// `HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Power\HiberbootEnabled` (1 = Schnellstart an).
pub fn fast_startup(hiberboot: Option<u32>) -> FastStartup {
    match hiberboot {
        Some(0) => FastStartup::Off,
        Some(_) => FastStartup::On,
        None => FastStartup::Unknown,
    }
}

pub const FAST_STARTUP_ADVICE: &str = "Der Windows-Schnellstart ist an. Dann ist die gemeinsame Partition unter Linux nur lesbar oder kann beschädigt werden. Schalte ihn aus: Systemsteuerung → Energieoptionen → „Auswählen, was beim Drücken des Netzschalters geschehen soll“ → „Schnellstart aktivieren“ abwählen. TRM-Craft kann das auch mit Administrator-Bestätigung für dich erledigen (powercfg /h off).";

/// Windows-Befehl, der den Schnellstart abschaltet (Ruhezustand aus). Braucht Administratorrechte.
pub const DISABLE_FAST_STARTUP_CMD: [&str; 3] = ["powercfg", "/h", "off"];

#[cfg(test)]
mod tests {
    use super::*;

    const LSBLK: &str = r#"{"blockdevices":[
      {"name":"sda","fstype":null,"size":500107862016,"children":[
        {"name":"sda1","fstype":"vfat","label":"EFI","uuid":"ABCD-1234","size":536870912,"mountpoints":["/boot/efi"]},
        {"name":"sda2","fstype":"ext4","uuid":"e1","size":100000000000,"mountpoints":["/"]},
        {"name":"sda3","fstype":"ntfs","label":"Windows","uuid":"01D8A","size":250000000000,"mountpoints":[null]},
        {"name":"sda4","fstype":"ntfs","label":"Spiele","uuid":"01D8B","size":150000000000,"mountpoints":[null]},
        {"name":"sda5","fstype":"exfat","label":"Klein","uuid":"1111-2222","size":1000000,"mountpoints":[null]}]},
      {"name":"sdb","fstype":"exfat","label":"USB","uuid":"2222-3333","size":64000000000,"mountpoints":["/run/media/max/USB"]}]}"#;

    #[test]
    fn parses_lsblk_tree() {
        let p = parse_lsblk(LSBLK);
        assert_eq!(p.len(), 6);
        assert_eq!(p[0].mountpoint.as_deref(), Some("/boot/efi"));
        assert!(parse_lsblk("kaputt").is_empty());
    }

    #[test]
    fn candidates_are_data_partitions_only() {
        let c = shared_candidates(&parse_lsblk(LSBLK));
        let names: Vec<&str> = c.iter().map(|p| p.name.as_str()).collect();
        // ntfs „Windows“ und „Spiele“ sowie der USB-Stick sind möglich; zu kleine, Linux- und EFI-Partitionen nicht.
        assert_eq!(names, vec!["sda3", "sda4", "sdb"]);
    }

    #[test]
    fn fstab_lines() {
        let l = fstab_line("01D8B", "/mnt/trm-shared", "ntfs", 1000, 1000).unwrap();
        assert_eq!(l, "UUID=01D8B /mnt/trm-shared ntfs3 rw,uid=1000,gid=1000,umask=022,windows_names,nofail,x-systemd.automount,x-systemd.device-timeout=5 0 0");
        assert!(fstab_line("1111-2222", "/mnt/x", "exfat", 1000, 1000).unwrap().contains(" exfat "));
        assert_eq!(fstab_line("x y", "/mnt/x", "ntfs", 1, 1), Err(MountError::BadUuid));
        assert_eq!(fstab_line("ABC", "/mnt/a b", "ntfs", 1, 1), Err(MountError::BadMountpoint));
        assert_eq!(fstab_line("ABC", "/", "ntfs", 1, 1), Err(MountError::BadMountpoint));
        assert_eq!(fstab_line("ABC", "/mnt/../etc", "ntfs", 1, 1), Err(MountError::BadMountpoint));
        assert_eq!(fstab_line("ABC", "/mnt/x", "ext4", 1, 1), Err(MountError::BadFs("ext4".into())));
        assert!(fstab_line("ABC\n/evil", "/mnt/x", "ntfs", 1, 1).is_err());
    }

    #[test]
    fn fast_startup_states() {
        assert_eq!(fast_startup(Some(1)), FastStartup::On);
        assert_eq!(fast_startup(Some(0)), FastStartup::Off);
        assert_eq!(fast_startup(None), FastStartup::Unknown);
        assert!(FAST_STARTUP_ADVICE.contains("Schnellstart"));
    }
}
