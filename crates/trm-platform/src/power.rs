//! Akku und Netzteil.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    pub plugged: bool,
}

/// Mittelwert aller Akkus; `None` ohne Akku (z. B. Standrechner).
#[cfg(not(windows))]
pub fn battery() -> Option<Battery> {
    battery_in(std::path::Path::new("/sys/class/power_supply"))
}

#[cfg_attr(windows, allow(dead_code))]
fn battery_in(dir: &std::path::Path) -> Option<Battery> {
    let read = |d: &std::path::Path, f: &str| std::fs::read_to_string(d.join(f)).map(|s| s.trim().to_string()).unwrap_or_default();
    let (mut sum, mut n, mut discharging) = (0u32, 0u32, false);
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let d = e.path();
        // „Device“ sind Maus, Tastatur oder Kopfhörer mit eigenem Akku.
        if read(&d, "type") != "Battery" || read(&d, "scope") == "Device" {
            continue;
        }
        let Ok(p) = read(&d, "capacity").parse::<u32>() else { continue };
        sum += p.min(100);
        n += 1;
        discharging |= read(&d, "status") == "Discharging";
    }
    let percent = u8::try_from(sum.checked_div(n)?).ok()?;
    Some(Battery {
        percent,
        plugged: !discharging,
    })
}

#[cfg(windows)]
pub fn battery() -> Option<Battery> {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    // SAFETY: Die Struktur besteht nur aus Zahlen, null ist ein gültiger Anfangswert; Windows füllt sie.
    let mut s: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    // SAFETY: gültiger Zeiger auf eine lebende Struktur.
    if unsafe { GetSystemPowerStatus(&mut s) } == 0 {
        return None;
    }
    // 128: kein Akku, 255: unbekannt.
    if s.BatteryFlag == 255 || s.BatteryFlag & 128 != 0 || s.BatteryLifePercent > 100 {
        return None;
    }
    Some(Battery {
        percent: s.BatteryLifePercent,
        plugged: s.ACLineStatus == 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_batteries_and_ignores_mice() {
        let t = tempfile::tempdir().unwrap();
        let put = |name: &str, files: &[(&str, &str)]| {
            let d = t.path().join(name);
            std::fs::create_dir(&d).unwrap();
            for (f, v) in files {
                std::fs::write(d.join(f), format!("{v}\n")).unwrap();
            }
        };
        assert_eq!(battery_in(t.path()), None);
        put("AC", &[("type", "Mains"), ("online", "1")]);
        put(
            "hidpp_0",
            &[
                ("type", "Battery"),
                ("scope", "Device"),
                ("capacity", "5"),
                ("status", "Discharging"),
            ],
        );
        assert_eq!(battery_in(t.path()), None);
        put("BAT0", &[("type", "Battery"), ("capacity", "80"), ("status", "Not charging")]);
        put("BAT1", &[("type", "Battery"), ("capacity", "60"), ("status", "Charging")]);
        assert_eq!(
            battery_in(t.path()),
            Some(Battery {
                percent: 70,
                plugged: true
            })
        );
        std::fs::write(t.path().join("BAT1/status"), "Discharging\n").unwrap();
        assert_eq!(
            battery_in(t.path()),
            Some(Battery {
                percent: 70,
                plugged: false
            })
        );
    }
}
