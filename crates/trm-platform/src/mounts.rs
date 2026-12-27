//! Gehärtete Systeme (WildOS, Kicksecure) hängen `/tmp` oder andere Ordner mit `noexec` ein.
//! Java entpackt dort Programmteile und scheitert dann beim Laden.

use std::path::Path;

/// Steht der Ordner laut `/proc/self/mounts` auf einem Laufwerk mit `noexec`?
fn noexec_in(mounts: &str, path: &Path) -> bool {
    let mut best: Option<(usize, bool)> = None;
    for l in mounts.lines() {
        let mut f = l.split(' ').skip(1);
        let (Some(at), Some(_), Some(options)) = (f.next(), f.next(), f.next()) else {
            continue;
        };
        let at = at.replace("\\040", " ").replace("\\011", "\t").replace("\\134", "\\");
        // Gleich lange Einträge: Der spätere liegt obenauf.
        if path.starts_with(&at) && best.is_none_or(|(n, _)| at.len() >= n) {
            best = Some((at.len(), options.split(',').any(|o| o == "noexec")));
        }
    }
    best.is_some_and(|b| b.1)
}

/// `true`, wenn aus diesem Ordner nichts ausgeführt werden darf. Unter Windows immer `false`.
pub fn noexec(path: &Path) -> bool {
    let Ok(mounts) = std::fs::read_to_string("/proc/self/mounts") else {
        return false;
    };
    let full = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    noexec_in(&mounts, &full)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_closest_mount_decides() {
        let m = "/dev/sda1 / ext4 rw 0 0\ntmpfs /tmp tmpfs rw,nosuid,noexec 0 0\n/dev/sdb1 /mnt/Meine\\040Daten ntfs3 rw,noexec 0 0\ntmpfs /tmp/ok tmpfs rw 0 0\n";
        let no = |p: &str| noexec_in(m, Path::new(p));
        assert!(no("/tmp") && no("/tmp/x/y") && no("/mnt/Meine Daten/servers"));
        assert!(!no("/tmp/ok/z") && !no("/home/max") && !no("/tmpfile"));
        assert!(!noexec_in("", Path::new("/tmp")) && !noexec_in("kaputt", Path::new("/tmp")));
    }

    #[test]
    fn a_later_mount_on_the_same_place_wins() {
        let m = "tmpfs /tmp tmpfs rw,noexec 0 0\ntmpfs /tmp tmpfs rw 0 0\n";
        assert!(!noexec_in(m, Path::new("/tmp/a")));
    }
}
