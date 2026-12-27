use crate::Os;
use std::path::{Path, PathBuf};

/// Umgebung, aus der die Ordner berechnet werden. Als Eingabe statt `std::env`, damit alles testbar bleibt.
#[derive(Debug, Clone, Default)]
pub struct DirsInput {
    pub home: Option<PathBuf>,
    pub appdata: Option<PathBuf>,
    pub localappdata: Option<PathBuf>,
    pub xdg_config_home: Option<PathBuf>,
    pub xdg_data_home: Option<PathBuf>,
    pub xdg_cache_home: Option<PathBuf>,
    /// Gemeinsamer Datenordner (Dual-Boot) oder `TRM_DATA_DIR`: überschreibt den Ort der Server-Daten.
    pub shared_data_dir: Option<PathBuf>,
}

impl DirsInput {
    /// Liest die echte Umgebung des laufenden Programms.
    pub fn from_env() -> DirsInput {
        let p = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        DirsInput {
            home: p("HOME").or_else(|| p("USERPROFILE")),
            appdata: p("APPDATA"),
            localappdata: p("LOCALAPPDATA"),
            xdg_config_home: p("XDG_CONFIG_HOME"),
            xdg_data_home: p("XDG_DATA_HOME"),
            xdg_cache_home: p("XDG_CACHE_HOME"),
            shared_data_dir: p("TRM_DATA_DIR"),
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DirsError {
    #[error("Der persönliche Ordner des Benutzers konnte nicht ermittelt werden.")]
    NoHome,
}

/// Speicherorte von TRM-Craft für ein System.
///
/// * Windows: `%APPDATA%\TRM-Craft` (Einstellungen, Daten), `%LOCALAPPDATA%\TRM-Craft` (Java, Tools, Cache)
/// * Linux (XDG): `~/.config/trm-craft`, `~/.local/share/trm-craft`, `~/.cache/trm-craft`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppDirs {
    pub os: Os,
    pub config: PathBuf,
    /// Server, Welten, Mods, Backups (kann im Dual-Boot-Modus auf einer gemeinsamen Partition liegen).
    pub data: PathBuf,
    pub cache: PathBuf,
    pub logs: PathBuf,
    /// Nur für dieses System: Java-Laufzeiten, Bedrock-Programm, playit, cloudflared.
    pub tools: PathBuf,
}

impl AppDirs {
    pub fn compute(os: Os, i: &DirsInput) -> Result<AppDirs, DirsError> {
        let home = i.home.clone();
        let (config, mut data, cache, local) = match os {
            Os::Windows => {
                let appdata = i
                    .appdata
                    .clone()
                    .or_else(|| home.as_ref().map(|h| h.join("AppData").join("Roaming")))
                    .ok_or(DirsError::NoHome)?;
                let local = i
                    .localappdata
                    .clone()
                    .or_else(|| home.as_ref().map(|h| h.join("AppData").join("Local")))
                    .ok_or(DirsError::NoHome)?;
                (
                    appdata.join("TRM-Craft"),
                    appdata.join("TRM-Craft"),
                    local.join("TRM-Craft").join("cache"),
                    local.join("TRM-Craft"),
                )
            }
            Os::Linux => {
                let home = home.ok_or(DirsError::NoHome)?;
                let cfg = i.xdg_config_home.clone().unwrap_or_else(|| home.join(".config"));
                let dat = i.xdg_data_home.clone().unwrap_or_else(|| home.join(".local").join("share"));
                let cac = i.xdg_cache_home.clone().unwrap_or_else(|| home.join(".cache"));
                (
                    cfg.join("trm-craft"),
                    dat.join("trm-craft"),
                    cac.join("trm-craft"),
                    dat.join("trm-craft"),
                )
            }
        };
        let tools_root = local;
        if let Some(shared) = &i.shared_data_dir {
            data = shared.clone();
        }
        // Server-Daten dürfen geteilt sein, Programme nie: Sie liegen pro System getrennt.
        let tools = if i.shared_data_dir.is_some() {
            data.join("platform").join(os.folder())
        } else {
            tools_root.join("tools")
        };
        Ok(AppDirs {
            os,
            logs: config.join("logs"),
            config,
            data,
            cache,
            tools,
        })
    }

    pub fn servers(&self) -> PathBuf {
        self.data.join("servers")
    }
    pub fn java(&self) -> PathBuf {
        self.tools.join("java")
    }
    pub fn trash(&self) -> PathBuf {
        self.data.join("trash")
    }
    pub fn lock_file(&self) -> PathBuf {
        self.data.join(".trm-lock.json")
    }

    /// Alle Ordner anlegen.
    pub fn create_all(&self) -> std::io::Result<()> {
        for d in [&self.config, &self.data, &self.cache, &self.logs, &self.tools] {
            std::fs::create_dir_all(Path::new(d))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Option<PathBuf> {
        Some(PathBuf::from(s))
    }

    #[test]
    fn windows_uses_appdata_and_localappdata() {
        let d = AppDirs::compute(
            Os::Windows,
            &DirsInput {
                appdata: p("C:/Users/Max/AppData/Roaming"),
                localappdata: p("C:/Users/Max/AppData/Local"),
                ..Default::default()
            },
        )
        .unwrap_or_else(|e| panic!("{e}"));
        assert!(d.config.ends_with("Roaming/TRM-Craft"));
        assert!(d.tools.ends_with("Local/TRM-Craft/tools"));
        assert!(d.cache.ends_with("Local/TRM-Craft/cache"));
        assert!(d.java().ends_with("tools/java"));
    }

    #[test]
    fn linux_follows_xdg_with_fallbacks() {
        let d = AppDirs::compute(
            Os::Linux,
            &DirsInput {
                home: p("/home/max"),
                ..Default::default()
            },
        )
        .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(d.config, PathBuf::from("/home/max/.config/trm-craft"));
        assert_eq!(d.data, PathBuf::from("/home/max/.local/share/trm-craft"));
        assert_eq!(d.cache, PathBuf::from("/home/max/.cache/trm-craft"));
        let x = AppDirs::compute(
            Os::Linux,
            &DirsInput {
                home: p("/home/max"),
                xdg_data_home: p("/mnt/d"),
                ..Default::default()
            },
        )
        .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(x.data, PathBuf::from("/mnt/d/trm-craft"));
    }

    #[test]
    fn shared_data_dir_moves_data_but_keeps_tools_per_system() {
        let i = DirsInput {
            home: p("/home/max"),
            shared_data_dir: p("/mnt/shared/TRM-Craft"),
            ..Default::default()
        };
        let l = AppDirs::compute(Os::Linux, &i).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(l.servers(), PathBuf::from("/mnt/shared/TRM-Craft/servers"));
        assert_eq!(l.tools, PathBuf::from("/mnt/shared/TRM-Craft/platform/linux"));
        let w = AppDirs::compute(
            Os::Windows,
            &DirsInput {
                appdata: p("C:/A"),
                localappdata: p("C:/L"),
                shared_data_dir: p("E:/TRM-Craft"),
                ..Default::default()
            },
        )
        .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(w.tools, PathBuf::from("E:/TRM-Craft/platform/windows"));
        assert_ne!(l.tools, w.tools);
    }

    #[test]
    fn missing_home_is_an_error() {
        assert_eq!(AppDirs::compute(Os::Linux, &DirsInput::default()), Err(DirsError::NoHome));
    }
}
