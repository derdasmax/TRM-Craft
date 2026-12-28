//! PHP für PocketMine. Es liegt wie Java bei den Programmen dieses Systems und wird von allen PocketMine-Servern geteilt.

use crate::http::Http;
use crate::install::Progress;
use crate::net::agent::fetch_asset;
use std::fs;
use std::path::{Path, PathBuf};
use trm_loaders::pocketmine::{self, Release, FILE, PHP_REPO};
use trm_platform::{files::make_executable, files::remove_tree, Os};

fn find(dir: &Path, depth: u8, hit: &dyn Fn(&str, bool) -> bool) -> Option<PathBuf> {
    let mut dirs = vec![];
    for e in fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if hit(&e.file_name().to_string_lossy(), p.is_dir()) {
            return Some(p);
        }
        if p.is_dir() {
            dirs.push(p);
        }
    }
    dirs.iter().filter(|_| depth > 0).find_map(|d| find(d, depth - 1, hit))
}

fn binary(home: &Path, os: Os) -> Option<PathBuf> {
    let name = format!("php{}", os.exe_suffix());
    find(home, 5, &|n, dir| !dir && n == name)
}

/// PHP, wenn es schon da ist.
pub fn present(dir: &Path, os: Os, r: &Release) -> Option<PathBuf> {
    binary(&dir.join(&r.php), os)
}

/// Das PHP zu dieser PocketMine-Version, bei Bedarf geladen. Gibt den Pfad des Programms zurück.
pub fn ensure(dir: &Path, os: Os, r: &Release, http: &dyn Http, p: Progress) -> Result<PathBuf, String> {
    let home = dir.join(&r.php);
    if let Some(b) = binary(&home, os) {
        return Ok(b);
    }
    p("PHP für PocketMine wird geladen …", None);
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let (archive, part) = (dir.join("php.download"), dir.join(".php-neu"));
    let made = (|| {
        let tag = format!("tags/{}", pocketmine::php_tag(r));
        let pick = |n: &str| pocketmine::is_php_archive(os == Os::Windows, n).then_some(0);
        fetch_asset(http, PHP_REPO, &tag, &pick, &archive, "PHP")?;
        p("PHP wird entpackt …", None);
        remove_tree(&part)
            .and_then(|()| fs::create_dir_all(&part))
            .map_err(|e| e.to_string())?;
        let bad = |e: trm_java::archive::ArchiveError| e.to_string();
        if os == Os::Windows {
            trm_java::archive::extract_zip_file(&archive, &part).map_err(bad)?;
        } else {
            let b = fs::read(&archive).map_err(|e| e.to_string())?;
            trm_java::archive::extract_tar_gz(&b, &part).map_err(bad)?;
        }
        let b = binary(&part, os).ok_or("Im Archiv von PHP fehlt das Programm.")?;
        make_executable(&b).map_err(|e| e.to_string())?;
        remove_tree(&home).map_err(|e| e.to_string())?;
        fs::rename(&part, &home).map_err(|e| e.to_string())
    })();
    let _ = fs::remove_file(&archive);
    let _ = remove_tree(&part);
    made?;
    binary(&home, os).ok_or_else(|| "PHP wurde nach dem Entpacken nicht gefunden.".into())
}

/// Startargumente. Der Ordner der PHP-Erweiterungen steht im Paket als fester Pfad des Build-Rechners und muss deshalb genannt werden.
pub fn args(php: &Path) -> Vec<String> {
    let bin = php.parent().unwrap_or(Path::new("."));
    let ext = Some(bin.join("ext"))
        .filter(|d| d.is_dir())
        .or_else(|| find(bin.parent()?, 5, &|n, dir| dir && n.starts_with("no-debug-zts-")));
    let mut a = vec![];
    // In Anführungszeichen: Ohne sie bricht PHP den Pfad bei Zeichen wie `~`, `(` oder `&` ab.
    if let Some(d) = ext {
        a.extend(["-d".to_string(), format!("extension_dir=\"{}\"", d.display())]);
    }
    a.extend([FILE, "--no-wizard", "--disable-ansi"].map(String::from));
    a
}

/// PHP braucht unter Windows die Laufzeit von Visual C++. Ohne sie endet es wortlos.
pub fn missing_runtime(os: Os) -> Option<&'static str> {
    let root = std::env::var_os("SystemRoot").map(PathBuf::from)?;
    (os == Os::Windows && !root.join("System32/vcruntime140_1.dll").is_file()).then_some(
        "PocketMine braucht die „Visual C++ Redistributable“ von Microsoft (x64). Installiere sie von https://aka.ms/vs/17/release/vc_redist.x64.exe und starte den Server erneut.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::testing::MockHttp;
    use sha2::{Digest, Sha256};
    use std::io::Write;

    #[test]
    fn unpacks_php_once_and_names_its_extensions() {
        let d = tempfile::tempdir().unwrap();
        let r = Release {
            build: "5.21.0".into(),
            mc: "1.21.40".into(),
            php: "8.2".into(),
        };
        let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast());
        {
            let mut t = tar::Builder::new(&mut gz);
            for f in ["bin/php7/bin/php", "bin/php7/lib/php/extensions/no-debug-zts-20220829/opcache.so"] {
                let mut h = tar::Header::new_gnu();
                h.set_size(1);
                h.set_mode(0o644);
                t.append_data(&mut h, f, &b"x"[..]).unwrap();
            }
            t.finish().unwrap();
        }
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
        for f in ["bin/php/php.exe", "bin/php/ext/php_x.dll"] {
            z.start_file(f, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(b"x").unwrap();
        }
        for (os, file, body, ext) in [
            (
                Os::Linux,
                "PHP-8.2-Linux-x86_64-PM5.tar.gz",
                gz.finish().unwrap(),
                "no-debug-zts-20220829",
            ),
            (Os::Windows, "PHP-8.2-Windows-x64-PM5.zip", z.finish().unwrap().into_inner(), "ext"),
        ] {
            let mut m = MockHttp::default();
            let sum = hex::encode(Sha256::digest(&body));
            m.texts.insert(
                "https://api.github.com/repos/pmmp/PHP-Binaries/releases/tags/pm5-php-8.2-latest".into(),
                format!(r#"{{"assets":[{{"name":"{file}","digest":"sha256:{sum}","browser_download_url":"https://h/php"}}]}}"#),
            );
            m.files.insert("https://h/php".into(), body);
            let home = d.path().join(file);
            let php = ensure(&home, os, &r, &m, &|_, _| {}).unwrap();
            assert!(args(&php)[1].ends_with(&format!("{ext}\"")), "{:?}", args(&php));
            // Das zweite Mal ohne Netz; Reste bleiben nicht liegen.
            assert_eq!(ensure(&home, os, &r, &MockHttp::default(), &|_, _| {}).unwrap(), php);
            assert_eq!(fs::read_dir(&home).unwrap().count(), 1);
        }
    }
}
