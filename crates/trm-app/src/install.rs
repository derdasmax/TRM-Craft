//! Installation jeder Server-Software: Versionen, benötigtes Java, Download mit Prüfsumme, Installationsprogramme.

use crate::http::{verify_file, Algo, Http, HttpFetch};
use crate::installer;
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use trm_core::records::Launch;
use trm_loaders::pocketmine::{self, Release};
use trm_loaders::{bedrock, fabric, forge, geyser, mojang, paper, purpur, LoaderError, VersionInfo, VersionKind};
use trm_platform::Os;
use trm_remote::protocol::{ApiError, ErrorCode};

const BUILDTOOLS: &str = "https://hub.spigotmc.org/jenkins/job/BuildTools/lastSuccessfulBuild/artifact/target/BuildTools.jar";
const BUNGEE: &str = "https://ci.md-5.net/job/BungeeCord/lastSuccessfulBuild/artifact/bootstrap/target/BungeeCord.jar";

pub type Progress<'a> = &'a dyn Fn(&str, Option<f64>);

pub struct Ctx<'a> {
    pub dir: &'a Path,
    pub version: &'a str,
    pub loader_version: Option<&'a str>,
    pub java: &'a Path,
    pub os: Os,
    pub http: &'a dyn Http,
    pub cancel: &'a AtomicBool,
    pub progress: Progress<'a>,
}

pub struct Installed {
    pub build: Option<String>,
    pub launch: Launch,
    /// PocketMine gibt es nur in der neuesten Version: Sie bestimmt auch Bedrock-Version und PHP.
    pub pocketmine: Option<Release>,
}

fn net(e: impl std::fmt::Display) -> ApiError {
    ApiError::new(ErrorCode::Network, e.to_string())
}
fn failed(e: impl std::fmt::Display) -> ApiError {
    ApiError::new(ErrorCode::Internal, e.to_string())
}

/// Lädt eine Datei mit Fortschritt und prüft sie, wenn der Anbieter eine Prüfsumme nennt.
pub fn fetch_file(http: &dyn Http, url: &str, dest: &Path, sum: Option<(Algo, &str)>, label: &str, p: Progress) -> Result<(), ApiError> {
    p(label, Some(0.0));
    let mut last = 0i64;
    http.download(url, dest, &mut |d, t| {
        if let Some(t) = t.filter(|t| *t > 0) {
            let pc = (d as f64 / t as f64 * 100.0).floor() as i64;
            if pc != last {
                last = pc;
                p(label, Some(pc as f64));
            }
        }
    })
    .map_err(net)?;
    if let Some((algo, expected)) = sum {
        verify_file(dest, algo, expected).map_err(|e| ApiError::new(ErrorCode::ChecksumMismatch, e))?;
    }
    Ok(())
}

pub fn versions(loader: &str, os: Os, http: &dyn Http) -> Result<Vec<VersionInfo>, ApiError> {
    let f = HttpFetch(http);
    let mojang_list = |snapshots: bool| {
        let m = mojang::parse_manifest(&http.get_text(mojang::MANIFEST_URL).map_err(net)?).map_err(net)?;
        Ok::<_, ApiError>(mojang::list_from_manifest(&m, snapshots))
    };
    let single = |id: String| {
        vec![VersionInfo {
            id,
            kind: VersionKind::Release,
        }]
    };
    match loader {
        "vanilla" => mojang_list(true),
        "spigot" => mojang_list(false),
        "paper" | "folia" | "velocity" | "waterfall" => paper::list_versions(loader, &f).map_err(net),
        "purpur" => purpur::list_versions(&f).map_err(net),
        "fabric" => fabric::list_fabric(&f).map_err(net),
        "quilt" => fabric::list_quilt(&f).map_err(net),
        "forge" => forge::list_forge(&f).map_err(net),
        "neoforge" => forge::list_neoforge(&f).map_err(net),
        "bedrock" => Ok(single(bedrock::resolve(os == Os::Windows, &f).map_err(net)?.version)),
        "pocketmine" => Ok(single(pocketmine::resolve(&f).map_err(net)?.mc)),
        "bungeecord" => Ok(single("latest".into())),
        other => Err(ApiError::new(
            ErrorCode::InvalidArgs,
            format!("Unbekannte Server-Software: {other}"),
        )),
    }
}

/// Benötigte Java-Hauptversion; `None` für Bedrock (natives Programm).
pub fn java_major(loader: &str, version: &str, http: &dyn Http) -> Result<Option<u32>, ApiError> {
    match loader {
        "bedrock" | "pocketmine" => Ok(None),
        "velocity" => Ok(Some(paper::java_minimum(loader, version, &HttpFetch(http)).unwrap_or(21).max(21))),
        "waterfall" | "bungeecord" => Ok(Some(21)),
        _ => match mojang::resolve_vanilla(version, &HttpFetch(http)) {
            Ok(v) => Ok(Some(v.java_major)),
            Err(e @ LoaderError::UnknownVersion(_)) => Err(net(e)),
            Err(e) if loader == "vanilla" => Err(net(e)),
            // Mojang gerade nicht erreichbar oder ohne Server-Download: eingebaute Tabelle.
            Err(_) => Ok(Some(trm_java::fallback_major(version))),
        },
    }
}

/// Neuester Build für diese Version. `None`: Diese Software lässt sich nicht durch Austauschen einer Datei aktualisieren.
pub fn latest(loader: &str, version: &str, http: &dyn Http) -> Result<Option<String>, ApiError> {
    let f = HttpFetch(http);
    Ok(Some(match loader {
        "paper" | "folia" | "velocity" | "waterfall" => paper::resolve_build(loader, version, &f).map_err(net)?.build,
        "purpur" => purpur::resolve(version, &f).map_err(net)?.build,
        "fabric" => fabric::resolve_fabric(version, None, &f).map_err(net)?.loader,
        "pocketmine" => pocketmine::resolve(&f).map_err(net)?.build,
        _ => return Ok(None),
    }))
}

/// Spigot wird aus dem Quellcode gebaut und braucht dafür ein Java mit Compiler.
pub fn needs_jdk(loader: &str) -> bool {
    loader == "spigot"
}

fn find_jar(dir: &Path, pick: impl Fn(&str) -> bool) -> Option<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".jar") && pick(n))
        .collect();
    v.sort();
    v.into_iter().next()
}

fn args_launch(dir: &Path, group: &str, version: &str) -> Option<Launch> {
    let rel = format!("libraries/{group}/{version}");
    let lib = dir.join(&rel);
    (lib.join("win_args.txt").is_file() || lib.join("unix_args.txt").is_file()).then(|| Launch::Args {
        args_file: format!("{rel}/{{platform}}_args.txt"),
    })
}

const FORGE: &str = "net/minecraftforge/forge";
const NEOFORGE: &str = "net/neoforged/neoforge";

/// Findet nach einem Forge/NeoForge-Installer, wie der Server gestartet wird.
fn forge_launch(dir: &Path, group: &str, version: &str) -> Result<Launch, ApiError> {
    args_launch(dir, group, version)
        .or_else(|| find_jar(dir, |n| n.starts_with("forge-") && !n.contains("installer")).map(|jar| Launch::Jar { jar }))
        .ok_or_else(|| failed("Nach der Installation wurde keine Startdatei gefunden."))
}

/// Erkennt bei einem vorhandenen Ordner, wie der Server gestartet wird.
pub fn detect_launch(dir: &Path, loader: &str, os: Os) -> Option<Launch> {
    if loader == "bedrock" {
        let exe = bedrock_exe(os);
        return dir.join(&exe).is_file().then_some(Launch::Exe { exe });
    }
    if loader == "pocketmine" {
        let exe = pocketmine::FILE.to_string();
        return dir.join(&exe).is_file().then_some(Launch::Exe { exe });
    }
    for group in [FORGE, NEOFORGE] {
        let Ok(rd) = fs::read_dir(dir.join("libraries").join(group)) else {
            continue;
        };
        let mut v: Vec<String> = rd.flatten().filter_map(|e| e.file_name().into_string().ok()).collect();
        // Nach einem Update liegen mehrere Versionen dort: Die neueste gilt.
        v.sort_by(|a, b| trm_loaders::compare_versions_desc(a, b));
        if let Some(l) = v.iter().find_map(|v| args_launch(dir, group, v)) {
            return Some(l);
        }
    }
    let fixed = match loader {
        "quilt" => vec!["quilt-server-launch.jar", "server.jar"],
        "fabric" => vec!["fabric-server-launch.jar", "server.jar"],
        _ => vec!["server.jar"],
    };
    if let Some(j) = fixed.into_iter().find(|j| dir.join(j).is_file()) {
        return Some(Launch::Jar { jar: j.into() });
    }
    let jars: Vec<String> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".jar") && !n.to_lowercase().contains("installer"))
        .collect();
    match jars.as_slice() {
        [one] => Some(Launch::Jar { jar: one.clone() }),
        _ => None,
    }
}

pub use trm_platform::files::{make_executable, remove_tree};

pub fn bedrock_exe(os: Os) -> String {
    format!("bedrock_server{}", os.exe_suffix())
}

impl Ctx<'_> {
    fn get(&self, url: &str, file: &str, sum: Option<(Algo, &str)>, label: &str) -> Result<(), ApiError> {
        fetch_file(self.http, url, &self.dir.join(file), sum, label, self.progress)
    }

    fn run(&self, args: &[&str], cwd: &Path, minutes: u64, name: &str) -> Result<(), ApiError> {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        installer::run(self.java, &args, cwd, Duration::from_secs(minutes * 60), self.cancel, &mut |l| {
            let short: String = l.chars().take(80).collect();
            (self.progress)(&format!("{name}: {short}"), None);
        })
        .map_err(failed)
    }

    pub fn install(&self, loader: &str) -> Result<Installed, ApiError> {
        const SOFTWARE: &str = "Server-Software wird geladen …";
        let f = HttpFetch(self.http);
        let jar = |build: Option<String>| {
            Ok(Installed {
                pocketmine: None,
                build,
                launch: Launch::Jar { jar: "server.jar".into() },
            })
        };
        match loader {
            "vanilla" => {
                let v = mojang::resolve_vanilla(self.version, &f).map_err(net)?;
                self.get(&v.url, "server.jar", Some((Algo::Sha1, &v.sha1)), SOFTWARE)?;
                jar(None)
            }
            "paper" | "folia" | "velocity" | "waterfall" => {
                let b = paper::resolve_build(loader, self.version, &f).map_err(net)?;
                self.get(&b.url, "server.jar", Some((Algo::Sha256, &b.sha256)), SOFTWARE)?;
                jar(Some(b.build))
            }
            "purpur" => {
                let b = purpur::resolve(self.version, &f).map_err(net)?;
                self.get(&b.url, "server.jar", Some((Algo::Md5, &b.md5)), SOFTWARE)?;
                jar(Some(b.build))
            }
            "fabric" => {
                let r = fabric::resolve_fabric(self.version, self.loader_version, &f).map_err(net)?;
                self.get(&r.url, "server.jar", None, "Fabric wird geladen …")?;
                jar(Some(r.loader))
            }
            "bungeecord" => {
                self.get(BUNGEE, "server.jar", None, "BungeeCord wird geladen …")?;
                jar(None)
            }
            "quilt" => self.quilt(&f),
            "forge" => {
                let r = forge::resolve_forge(self.version, self.loader_version, &f).map_err(net)?;
                self.forge_like("Forge", &r, FORGE, &format!("{}-{}", self.version, r.version))
            }
            "neoforge" => {
                let r = forge::resolve_neoforge(self.version, self.loader_version, &f).map_err(net)?;
                self.forge_like("NeoForge", &r, NEOFORGE, &r.version)
            }
            "spigot" => self.spigot(),
            "bedrock" => self.bedrock(&f),
            "pocketmine" => self.pocketmine(&f),
            other => Err(ApiError::new(
                ErrorCode::InvalidArgs,
                format!("Unbekannte Server-Software: {other}"),
            )),
        }
    }

    fn quilt(&self, f: &HttpFetch) -> Result<Installed, ApiError> {
        const FILE: &str = "quilt-installer.jar";
        self.get(
            &fabric::quilt_installer_url(f).map_err(net)?,
            FILE,
            None,
            "Quilt-Installer wird geladen …",
        )?;
        (self.progress)("Quilt wird installiert …", None);
        let mut a = vec!["-jar", FILE, "install", "server", self.version];
        // Der Installer nimmt die Loader-Version als Angabe nach der Minecraft-Version.
        if let Some(v) = self.loader_version {
            a.push(v);
        }
        // Der Arbeitsordner ist schon der Server-Ordner, deshalb genügt der Punkt (keine Probleme mit Umlauten im Pfad).
        a.extend(["--download-server", "--install-dir=."]);
        self.run(&a, self.dir, 15, "Quilt")?;
        let _ = fs::remove_file(self.dir.join(FILE));
        let start = "quilt-server-launch.jar";
        if !self.dir.join(start).is_file() {
            return Err(failed("Quilt-Startdatei wurde nicht gefunden."));
        }
        Ok(Installed {
            pocketmine: None,
            build: self.loader_version.map(str::to_string),
            launch: Launch::Jar { jar: start.into() },
        })
    }

    fn forge_like(&self, name: &str, r: &forge::ResolvedInstaller, group: &str, artifact: &str) -> Result<Installed, ApiError> {
        let file = format!("{}-installer.jar", name.to_lowercase());
        self.get(&r.url, &file, None, &format!("{name}-Installer wird geladen …"))?;
        (self.progress)(&format!("{name} wird installiert (das dauert etwas) …"), None);
        self.run(&["-jar", &file, "--installServer"], self.dir, 15, name)?;
        let _ = fs::remove_file(self.dir.join(&file));
        let _ = fs::remove_file(self.dir.join(format!("{file}.log")));
        Ok(Installed {
            pocketmine: None,
            build: Some(r.version.clone()),
            launch: forge_launch(self.dir, group, artifact)?,
        })
    }

    fn spigot(&self) -> Result<Installed, ApiError> {
        // BuildTools lädt unter Windows ein eigenes Git, unter Linux muss es installiert sein.
        if self.os == Os::Linux && std::process::Command::new("git").arg("--version").output().is_err() {
            return Err(failed(
                "Spigot wird aus dem Quellcode gebaut und braucht dafür „git“. Installiere es im Terminal mit: sudo apt install git",
            ));
        }
        let work = self.dir.join(".buildtools");
        fs::create_dir_all(&work).map_err(failed)?;
        self.get(BUILDTOOLS, ".buildtools/BuildTools.jar", None, "BuildTools wird geladen …")?;
        (self.progress)("Spigot wird gebaut (das dauert einige Minuten) …", None);
        let build = || {
            let args = ["-jar", "BuildTools.jar", "--rev", self.version, "--output-dir", ".."];
            self.run(&args, &trm_platform::files::full_path(&work), 30, "Spigot wird gebaut")
        };
        // BuildTools lädt aus vielen Quellen und wiederholt nichts selbst. Schon Geladenes nutzt der zweite Versuch weiter.
        // Bei Abbruch, Zeitüberschreitung oder einem unzulässigen Pfad hilft ein zweiter Versuch nicht.
        let again = |e: &ApiError| e.error.contains("(Code ") && !e.error.contains("special characters");
        build().or_else(|e| if again(&e) { build() } else { Err(e) }).map_err(|e| match e.error.contains("special characters") {
            true => failed(format!("Spigot lässt sich in diesem Ordner nicht bauen, weil sein Pfad Sonderzeichen enthält: {}. Nimm stattdessen Paper, es ist mit Spigot-Plugins kompatibel.", self.dir.display())),
            false => e,
        })?;
        let built = find_jar(self.dir, |n| n.starts_with("spigot-")).ok_or_else(|| failed("BuildTools hat kein Spigot-JAR erzeugt."))?;
        fs::rename(self.dir.join(built), self.dir.join("server.jar")).map_err(failed)?;
        remove_tree(&work).map_err(failed)?;
        Ok(Installed {
            pocketmine: None,
            build: None,
            launch: Launch::Jar { jar: "server.jar".into() },
        })
    }

    /// Holt das Bedrock-Programm für dieses System nach, wenn der Server unter dem anderen angelegt wurde (Dual-Boot).
    /// Welt und Einstellungen bleiben unberührt; es kommen nur das Programm und seine Bibliotheken dazu.
    pub fn bedrock_program(&self, have: Option<&str>) -> Result<(), ApiError> {
        let f = HttpFetch(self.http);
        let b = bedrock::resolve(self.os == Os::Windows, &f).map_err(net)?;
        // Mojang bietet jede Version unter demselben Namensmuster an. Es muss dieselbe sein, sonst passen Daten und Programm nicht.
        let url = match have {
            Some(v) if v.chars().all(|c| c.is_ascii_digit() || c == '.') => b.url.replace(&b.version, v),
            _ => b.url,
        };
        let part = self.dir.join(".trm/bedrock-programm");
        remove_tree(&part).and_then(|()| fs::create_dir_all(&part)).map_err(failed)?;
        let made = (|| {
            let zip = part.join("bedrock.zip");
            let label = "Bedrock-Programm für dieses System wird geladen …";
            fetch_file(self.http, &url, &zip, None, label, self.progress)?;
            let files = part.join("files");
            trm_java::archive::extract_zip_file(&zip, &files).map_err(failed)?;
            let exe = bedrock_exe(self.os);
            for e in fs::read_dir(&files).map_err(failed)?.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                let lib = n.ends_with(".so") || n.contains(".so.") || n.ends_with(".dll");
                if e.path().is_file() && (n == exe || lib) {
                    fs::rename(e.path(), self.dir.join(&n)).map_err(failed)?;
                }
            }
            let path = self.dir.join(&exe);
            if !path.is_file() {
                return Err(failed(format!("{exe} fehlt im Download.")));
            }
            make_executable(&path).map_err(failed)
        })();
        let _ = remove_tree(&part);
        made
    }

    fn pocketmine(&self, f: &HttpFetch) -> Result<Installed, ApiError> {
        let r = pocketmine::resolve(f).map_err(net)?;
        (self.progress)("PocketMine wird geladen …", None);
        let rank = |n: &str| (n == pocketmine::FILE).then_some(0);
        let release = format!("tags/{}", r.build);
        crate::net::agent::fetch_asset(
            self.http,
            pocketmine::REPO,
            &release,
            &rank,
            &self.dir.join(pocketmine::FILE),
            "PocketMine",
        )
        .map_err(net)?;
        Ok(Installed {
            pocketmine: Some(r.clone()),
            build: Some(r.build),
            launch: Launch::Exe {
                exe: pocketmine::FILE.into(),
            },
        })
    }

    fn bedrock(&self, f: &HttpFetch) -> Result<Installed, ApiError> {
        const ZIP: &str = "bedrock-server.zip";
        let b = bedrock::resolve(self.os == Os::Windows, f).map_err(net)?;
        self.get(&b.url, ZIP, None, "Bedrock-Server wird geladen …")?;
        (self.progress)("Bedrock-Server wird entpackt …", None);
        let zip = self.dir.join(ZIP);
        trm_java::archive::extract_zip_file(&zip, self.dir).map_err(failed)?;
        let _ = fs::remove_file(&zip);
        let exe = bedrock_exe(self.os);
        let path = self.dir.join(&exe);
        if !path.is_file() {
            return Err(failed(format!("{exe} fehlt im Download.")));
        }
        make_executable(&path).map_err(failed)?;
        Ok(Installed {
            pocketmine: None,
            build: Some(b.version),
            launch: Launch::Exe { exe },
        })
    }
}

/// Installiert Geyser und Floodgate in den Plugin-Ordner.
pub fn crossplay(dir: &Path, http: &dyn Http, java_port: u16, bedrock_port: u16, p: Progress) -> Result<(), ApiError> {
    let plugins = dir.join("plugins");
    for (project, file, label) in [
        ("geyser", "Geyser-Spigot.jar", "Geyser wird geladen …"),
        ("floodgate", "floodgate-Spigot.jar", "Floodgate wird geladen …"),
    ] {
        let r = geyser::resolve(project, &HttpFetch(http)).map_err(net)?;
        fetch_file(http, &r.url, &plugins.join(file), Some((Algo::Sha256, &r.sha256)), label, p)?;
    }
    fs::create_dir_all(plugins.join("Geyser-Spigot")).map_err(failed)?;
    fs::write(plugins.join("Geyser-Spigot/config.yml"), geyser::config(bedrock_port, java_port)).map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_how_an_existing_folder_starts() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        assert_eq!(detect_launch(p, "paper", Os::Linux), None);
        fs::write(p.join("paper-1.21.jar"), "x").unwrap();
        fs::write(p.join("forge-installer.jar"), "x").unwrap();
        assert_eq!(
            detect_launch(p, "paper", Os::Linux),
            Some(Launch::Jar {
                jar: "paper-1.21.jar".into()
            })
        );
        fs::write(p.join("zweite.jar"), "x").unwrap();
        assert_eq!(detect_launch(p, "paper", Os::Linux), None, "mehrdeutig");
        for v in ["1.20.1-47.3.0", "1.20.1-47.3.12"] {
            fs::create_dir_all(p.join("libraries").join(FORGE).join(v)).unwrap();
            fs::write(p.join("libraries").join(FORGE).join(v).join("unix_args.txt"), "x").unwrap();
        }
        let Some(Launch::Args { args_file }) = detect_launch(p, "forge", Os::Linux) else {
            panic!("Argument-Datei erwartet")
        };
        assert_eq!(args_file, "libraries/net/minecraftforge/forge/1.20.1-47.3.12/{platform}_args.txt");
        assert_eq!(detect_launch(p, "bedrock", Os::Windows), None);
        fs::write(p.join("bedrock_server.exe"), "x").unwrap();
        assert!(matches!(detect_launch(p, "bedrock", Os::Windows), Some(Launch::Exe { .. })));
    }
}
