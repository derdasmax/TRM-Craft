#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]
//! Alles, was sich zwischen Windows und Linux (WildOS) unterscheidet, steht hinter diesen Typen.
//! Der Rest von TRM-Craft fragt nur hier nach und enthält kein verstreutes `cfg(windows)`.

pub mod boot;
pub mod desktop;
pub mod dirs;
mod distro;
pub mod dualboot;
pub mod files;
pub mod firewall;
mod lock;
mod mounts;
pub mod power;
mod proc;
mod secret;
pub mod services;
pub mod userinstall;

pub use dirs::{AppDirs, DirsInput};
pub use distro::{parse_os_release, Distro, DistroKind};
pub use lock::{DataLock, LockError, LockInfo};
pub use mounts::noexec;
pub use proc::{background, kill_process_tree, output_within, quiet_command, set_nice, terminate, user_ids, Class};
pub use secret::{dpapi, dpapi_protect};

use serde::{Deserialize, Serialize};

/// Betriebssystem, für das TRM-Craft eingerichtet wird.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Os {
    Windows,
    Linux,
}

/// Läuft das Programm unter Windows? Für Stellen, an denen sich nur ein Name oder Text unterscheidet.
pub const WINDOWS: bool = cfg!(windows);

impl Os {
    /// Das System, auf dem das Programm gerade läuft.
    pub const fn current() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else {
            Os::Linux
        }
    }

    /// Ordnername der plattformabhängigen Teile (Java, Bedrock-Programm, playit …) im gemeinsamen Datenordner.
    pub const fn folder(self) -> &'static str {
        match self {
            Os::Windows => "windows",
            Os::Linux => "linux",
        }
    }

    /// Adoptium nennt die Systeme anders als wir.
    pub const fn adoptium_name(self) -> &'static str {
        match self {
            Os::Windows => "windows",
            Os::Linux => "linux",
        }
    }

    pub const fn archive_ext(self) -> &'static str {
        match self {
            Os::Windows => "zip",
            Os::Linux => "tar.gz",
        }
    }

    pub const fn exe_suffix(self) -> &'static str {
        match self {
            Os::Windows => ".exe",
            Os::Linux => "",
        }
    }
}

/// Ergebnis der Auswahl „Windows oder Linux – WildOS“ beim ersten Start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SystemChoice {
    pub chosen: Os,
    pub detected: Os,
    /// Gewähltes System passt nicht zum laufenden: Die App erklärt das und zeigt, wo es die richtige Version gibt.
    pub mismatch: Option<String>,
}

pub const DOWNLOAD_URL: &str = "https://github.com/derdasmax/TRM-Craft/releases/latest";

/// Prüft die Wahl des Nutzers gegen das laufende System.
pub fn check_choice(chosen: Os, detected: Os) -> SystemChoice {
    let mismatch = (chosen != detected).then(|| {
        let (has, wants) = match detected {
            Os::Windows => ("Windows", "Linux – WildOS"),
            Os::Linux => ("Linux", "Windows"),
        };
        format!(
            "Du hast „{wants}“ gewählt, diese Version läuft aber unter {has}. Die Version für {wants} bekommst du unter {DOWNLOAD_URL} (siehe docs/INSTALL.md)."
        )
    });
    SystemChoice {
        chosen,
        detected,
        mismatch,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_matches_cfg() {
        assert_eq!(Os::current() == Os::Windows, cfg!(windows));
    }

    #[test]
    fn matching_choice_has_no_message() {
        assert!(check_choice(Os::Linux, Os::Linux).mismatch.is_none());
    }

    #[test]
    fn mismatch_explains_where_to_get_the_other_version() {
        let c = check_choice(Os::Windows, Os::Linux);
        let m = c.mismatch.unwrap_or_default();
        assert!(m.contains("Windows") && m.contains("Linux") && m.contains("github.com"), "{m}");
    }

    #[test]
    fn os_names() {
        assert_eq!(Os::Linux.archive_ext(), "tar.gz");
        assert_eq!(Os::Windows.exe_suffix(), ".exe");
        assert_eq!(Os::Windows.folder(), "windows");
    }
}
