//! Dual-Boot: gemeinsame Partition finden, Windows-Schnellstart prüfen, Einbinden unter Linux vorbereiten.

use crate::firewall::{elevate_linux, Cmd};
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

/// Fester Einhängepunkt des gemeinsamen Ordners unter Linux.
pub const MOUNTPOINT: &str = "/mnt/trm-shared";

/// Trägt die Partition in `/etc/fstab` ein und bindet sie ein. `$1` = UUID, `$2` = Einhängepunkt, `$3` = Zeile.
/// Vorher entsteht einmalig eine Sicherung der Datei. Hat der Desktop die Partition schon geöffnet, wird sie dort ausgehängt.
/// Es wird nie mit Gewalt eingebunden: Wurde Windows nur in den Schnellstart geschickt, bricht der Vorgang ab.
const MOUNT_SCRIPT: &str = r#"set -e
[ -e /etc/fstab.trm-craft.bak ] || cp -p /etc/fstab /etc/fstab.trm-craft.bak
mkdir -p "$2"
if findmnt -n "UUID=$1" "$2" > /dev/null; then exit 0; fi
if findmnt -n -S "UUID=$1" > /dev/null; then umount -A "/dev/disk/by-uuid/$1"; fi
if ! grep -q "^UUID=$1[[:space:]]" /etc/fstab; then printf '\n# TRM-Craft: gemeinsamer Datenordner\n%s\n' "$3" >> /etc/fstab; fi
systemctl daemon-reload || true
if ! mount "$2"; then
  grep -vF -e "$3" -e '# TRM-Craft: gemeinsamer Datenordner' /etc/fstab > /etc/fstab.trm-craft.new
  cat /etc/fstab.trm-craft.new > /etc/fstab
  rm -f /etc/fstab.trm-craft.new
  systemctl daemon-reload || true
  exit 32
fi
"#;

/// Aufruf mit Passwort-Abfrage, der die Partition dauerhaft einbindet.
pub fn mount_command(p: &Partition, uid: u32, gid: u32) -> Result<Cmd, MountError> {
    let line = fstab_line(&p.uuid, MOUNTPOINT, &p.fstype, uid, gid)?;
    Ok(elevate_linux(
        "/bin/sh",
        &["-c", MOUNT_SCRIPT, "trm-craft", &p.uuid, MOUNTPOINT, &line],
    ))
}

/// Laufwerke von Windows, aus `Get-Volume … | ConvertTo-Json`. Das Systemlaufwerk eignet sich nicht.
pub fn parse_volumes(json: &str, system_drive: &str) -> Vec<Partition> {
    let v: Value = serde_json::from_str(json).unwrap_or_default();
    let list = match v {
        Value::Array(a) => a,
        Value::Object(_) => vec![v],
        _ => vec![],
    };
    let one = |d: &Value| {
        let letter = d["DriveLetter"].as_str().filter(|l| l.len() == 1)?.to_uppercase();
        if system_drive.to_uppercase().starts_with(&letter) {
            return None;
        }
        Some(Partition {
            name: format!("{letter}:"),
            fstype: d["FileSystem"].as_str()?.to_lowercase(),
            label: d["FileSystemLabel"].as_str().filter(|l| !l.is_empty()).map(str::to_string),
            uuid: letter.clone(),
            size_bytes: d["Size"].as_u64().unwrap_or(0),
            mountpoint: Some(format!("{letter}:\\")),
        })
    };
    list.iter().filter_map(one).collect()
}

/// Liest den Wert `HiberbootEnabled` aus der Ausgabe von `reg query`.
pub fn parse_hiberboot(out: &str) -> Option<u32> {
    let l = out.lines().find(|l| l.contains("HiberbootEnabled"))?;
    let hex = l.split_whitespace().last()?.strip_prefix("0x")?;
    u32::from_str_radix(hex, 16).ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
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
    fn mount_script_gets_checked_parts_only() {
        let p = |uuid: &str, fstype: &str| Partition {
            name: "sda5".into(),
            fstype: fstype.into(),
            label: None,
            uuid: uuid.into(),
            size_bytes: 1,
            mountpoint: None,
        };
        let c = mount_command(&p("01D8B", "ntfs"), 1000, 1000).unwrap();
        assert_eq!((c.program.as_str(), c.args[0].as_str()), ("pkexec", "/bin/sh"));
        assert!(
            c.args[6].starts_with("UUID=01D8B /mnt/trm-shared ntfs3 rw,uid=1000"),
            "{:?}",
            c.args
        );
        assert!(mount_command(&p("x;rm", "ntfs"), 1, 1).is_err() && mount_command(&p("AB", "ext4"), 1, 1).is_err());
    }

    #[test]
    fn windows_volumes_and_registry() {
        let one = r#"{"DriveLetter":"E","FileSystem":"NTFS","FileSystemLabel":"Spiele","Size":500000000000}"#;
        let v = parse_volumes(one, "C:");
        assert_eq!((v[0].name.as_str(), v[0].mountpoint.as_deref()), ("E:", Some("E:\\")));
        assert_eq!(shared_candidates(&v).len(), 1);
        let many =
            format!(r#"[{one},{{"DriveLetter":"C","FileSystem":"NTFS","Size":9}},{{"DriveLetter":null,"FileSystem":"FAT32","Size":9}}]"#);
        assert_eq!(parse_volumes(&many, "C:").len(), 1);
        assert!(parse_volumes("kaputt", "C:").is_empty());
        assert_eq!(parse_hiberboot("\r\n    HiberbootEnabled    REG_DWORD    0x1\r\n"), Some(1));
        assert_eq!(parse_hiberboot("FEHLER"), None);
    }

    #[test]
    fn fast_startup_states() {
        assert_eq!(fast_startup(Some(1)), FastStartup::On);
        assert_eq!(fast_startup(Some(0)), FastStartup::Off);
        assert_eq!(fast_startup(None), FastStartup::Unknown);
        assert!(FAST_STARTUP_ADVICE.contains("Schnellstart"));
    }
}
