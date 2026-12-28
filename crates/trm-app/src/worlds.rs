//! Welten eines Servers: auflisten, wechseln, exportieren, importieren, zurücksetzen (Java und Bedrock).

use crate::ziputil::{self, Pack};
use crate::{install::remove_tree, properties};
use flate2::read::GzDecoder;
use serde_json::{json, Value};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub fn valid_name(n: &str) -> bool {
    !n.trim().is_empty() && n.chars().count() <= 60 && !n.contains("..") && n.chars().all(|c| c.is_alphanumeric() || "_- .()".contains(c))
}

/// Wo die Welten liegen: bei Java direkt im Server-Ordner, bei Bedrock in `worlds`.
pub fn root(dir: &Path, bedrock: bool) -> PathBuf {
    if bedrock {
        dir.join("worlds")
    } else {
        dir.to_path_buf()
    }
}

pub fn active(dir: &Path, bedrock: bool) -> String {
    let t = properties::read(&dir.join("server.properties")).unwrap_or_default();
    properties::parse(&t)
        .remove("level-name")
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| if bedrock { "Bedrock level" } else { "world" }.into())
}

pub fn dir_size(p: &Path) -> u64 {
    let Ok(m) = fs::symlink_metadata(p) else { return 0 };
    if !m.is_dir() {
        return m.len();
    }
    fs::read_dir(p).map_or(0, |d| d.flatten().map(|e| dir_size(&e.path())).sum())
}

/// Sehr kleiner NBT-Leser: sucht genau eine Zahl (`long`) unter einem Pfad und überspringt alles andere.
struct Nbt<'a> {
    b: &'a [u8],
    le: bool,
}
impl Nbt<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let (a, rest) = self.b.split_at_checked(n)?;
        self.b = rest;
        Some(a)
    }
    fn num(&mut self, n: usize) -> Option<u64> {
        let le = self.le;
        let a = self.take(n)?;
        let add = |v: u64, x: &u8| v << 8 | u64::from(*x);
        Some(if le { a.iter().rev().fold(0, add) } else { a.iter().fold(0, add) })
    }
    fn len(&mut self) -> Option<usize> {
        usize::try_from(self.num(4)? as u32 as i32).ok()
    }
    fn name(&mut self) -> Option<String> {
        let n = self.num(2)? as usize;
        Some(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
    fn skip(&mut self, tag: u8, depth: u8) -> Option<()> {
        if depth > 100 {
            return None;
        }
        match tag {
            1 => drop(self.take(1)?),
            2 => drop(self.take(2)?),
            3 | 5 => drop(self.take(4)?),
            4 | 6 => drop(self.take(8)?),
            7 | 11 | 12 => {
                let n = self.len()?;
                let size = [1, 4, 8][usize::from(tag == 11) + 2 * usize::from(tag == 12)];
                self.take(n.checked_mul(size)?)?;
            }
            8 => {
                let n = self.num(2)? as usize;
                self.take(n)?;
            }
            9 => {
                let t = self.num(1)? as u8;
                for _ in 0..self.len()? {
                    self.skip(t, depth + 1)?;
                }
            }
            10 => loop {
                let t = self.num(1)? as u8;
                if t == 0 {
                    break;
                }
                self.name()?;
                self.skip(t, depth + 1)?;
            },
            // „Ende“ kommt nur als Typ leerer Listen vor.
            0 => {}
            _ => return None,
        }
        Some(())
    }
    /// Steht am Anfang eines Compounds. Liefert die gesuchte Zahl, falls vorhanden.
    fn find(&mut self, path: &[&str]) -> Option<i64> {
        let (want, rest) = path.split_first()?;
        loop {
            let t = self.num(1)? as u8;
            if t == 0 {
                return None;
            }
            if self.name()? == *want {
                return match (t, rest.is_empty()) {
                    (4, true) => self.num(8).map(|v| v as i64),
                    (10, false) => self.find(rest),
                    _ => None,
                };
            }
            self.skip(t, 0)?;
        }
    }
}

fn long_at(bytes: &[u8], le: bool, path: &[&str]) -> Option<i64> {
    let mut n = Nbt { b: bytes, le };
    if n.num(1)? != 10 {
        return None;
    }
    n.name()?;
    n.find(path)
}

fn gunzip(p: &Path) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    GzDecoder::new(fs::File::open(p).ok()?)
        .take(64 * 1024 * 1024)
        .read_to_end(&mut out)
        .ok()?;
    Some(out)
}

/// Seed der Welt. Ab Minecraft 26.1 steht er in einer eigenen Datei, davor in `level.dat`.
pub fn seed(world: &Path, bedrock: bool) -> Option<i64> {
    if bedrock {
        let b = fs::read(world.join("level.dat")).ok()?;
        return long_at(b.get(8..)?, true, &["RandomSeed"]);
    }
    if let Some(b) = gunzip(&world.join("data/minecraft/world_gen_settings.dat")) {
        if let Some(s) = long_at(&b, false, &["data", "seed"]).or_else(|| long_at(&b, false, &["seed"])) {
            return Some(s);
        }
    }
    let b = gunzip(&world.join("level.dat"))?;
    long_at(&b, false, &["Data", "WorldGenSettings", "seed"]).or_else(|| long_at(&b, false, &["Data", "RandomSeed"]))
}

pub fn list(dir: &Path, bedrock: bool) -> Vec<Value> {
    let act = active(dir, bedrock);
    let mut v: Vec<(bool, String, Value)> = fs::read_dir(root(dir, bedrock))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().join("level.dat").is_file())
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let is = name == act;
            let mut j = json!({ "name": name, "active": is, "sizeBytes": dir_size(&e.path()) });
            if let Some(s) = seed(&e.path(), bedrock) {
                // Als Text: Seeds sind größer als die genauen Zahlen von JavaScript.
                j["seed"] = s.to_string().into();
            }
            Some((is, name, j))
        })
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
    v.into_iter().map(|x| x.2).collect()
}

pub fn exists(dir: &Path, bedrock: bool, name: &str) -> bool {
    valid_name(name) && root(dir, bedrock).join(name).join("level.dat").is_file()
}

/// Ordner, die zu einer Welt gehören (Paper legt Nether und End als eigene Ordner an).
fn folders(name: &str) -> [String; 3] {
    [name.into(), format!("{name}_nether"), format!("{name}_the_end")]
}

pub fn reset(dir: &Path, bedrock: bool, name: &str) -> Result<(), String> {
    if !valid_name(name) {
        return Err("Ungültiger Weltname.".into());
    }
    for f in folders(name) {
        remove_tree(&root(dir, bedrock).join(f)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn export(dir: &Path, bedrock: bool, name: &str, dest: &Path) -> Result<(), String> {
    if !dest
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip") || e.eq_ignore_ascii_case("mcworld"))
    {
        return Err("Das Ziel muss eine .zip-Datei sein.".into());
    }
    if !exists(dir, bedrock, name) {
        return Err("Welt nicht gefunden.".into());
    }
    let only = folders(name);
    let p = Pack {
        exclude_top: &[],
        only: Some(&only),
        skip: None,
    };
    let missing = ziputil::pack(&root(dir, bedrock), dest, &p).map_err(|e| format!("Die Welt konnte nicht exportiert werden: {e}"))?;
    if !missing.is_empty() {
        let _ = fs::remove_file(dest);
        return Err(format!(
            "Die Welt konnte nicht exportiert werden, gesperrt sind: {}",
            missing.join(", ")
        ));
    }
    Ok(())
}

fn find_world(d: &Path, depth: u8) -> Option<PathBuf> {
    if d.join("level.dat").is_file() {
        return Some(d.to_path_buf());
    }
    let next = depth.checked_sub(1)?;
    let mut subs: Vec<PathBuf> = fs::read_dir(d).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    subs.sort();
    subs.into_iter().find_map(|p| find_world(&p, next))
}

/// Entpackt eine Welt-ZIP und legt den Ordner mit `level.dat` unter einem freien Namen ab. Liefert den Namen.
/// Liegen `<Welt>_nether` und `<Welt>_the_end` daneben (Export eines Paper-Servers), kommen sie mit.
pub fn import(zip: &Path, root: &Path, preferred: &str, overwrite: bool) -> Result<String, String> {
    let tmp = root.join(".world-import");
    let io = |e: std::io::Error| e.to_string();
    remove_tree(&tmp).map_err(io)?;
    let r = (|| {
        trm_java::archive::extract_zip_file(zip, &tmp).map_err(|e| format!("Die Welt-ZIP lässt sich nicht lesen: {e}"))?;
        let src = find_world(&tmp, 2).ok_or("Die ZIP enthält keine Minecraft-Welt (level.dat fehlt).")?;
        let mut name = preferred.to_string();
        if overwrite {
            for f in folders(&name) {
                remove_tree(&root.join(f)).map_err(io)?;
            }
        } else {
            let mut i = 2;
            while folders(&name).iter().any(|f| root.join(f).exists()) {
                name = format!("{preferred}-{i}");
                i += 1;
            }
        }
        if src != tmp {
            let base = src.file_name().unwrap_or_default().to_string_lossy().into_owned();
            for (from, to) in folders(&base).iter().zip(folders(&name)).skip(1) {
                let side = src.with_file_name(from);
                if side.is_dir() {
                    fs::rename(side, root.join(to)).map_err(io)?;
                }
            }
        }
        fs::rename(&src, root.join(&name)).map_err(io)?;
        Ok(name)
    })();
    let _ = remove_tree(&tmp);
    r
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    fn tag(t: u8, name: &str, body: &[u8]) -> Vec<u8> {
        let mut v = vec![t];
        v.extend((name.len() as u16).to_be_bytes());
        v.extend(name.as_bytes());
        v.extend(body);
        v
    }
    /// level.dat mit einer Liste und einem Text vor dem gesuchten Wert (muss übersprungen werden).
    pub fn level_dat(seed: i64) -> Vec<u8> {
        let mut list = vec![8, 0, 0, 0, 1];
        list.extend([0, 1, b'x']);
        let mut gen = tag(4, "seed", &seed.to_be_bytes());
        gen.push(0);
        let mut data = tag(9, "Bosse", &list);
        data.extend(tag(8, "LevelName", &[0, 2, b'o', b'k']));
        data.extend(tag(11, "Zahlen", &[0, 0, 0, 1, 0, 0, 0, 9]));
        data.extend(tag(10, "WorldGenSettings", &gen));
        data.push(0);
        let mut top = tag(10, "Data", &data);
        top.push(0);
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&tag(10, "", &top)).unwrap();
        gz.finish().unwrap()
    }

    #[test]
    fn reads_large_negative_seeds_exactly() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("level.dat"), level_dat(-8_123_456_789_012_345_678)).unwrap();
        assert_eq!(seed(d.path(), false), Some(-8_123_456_789_012_345_678));
        fs::write(d.path().join("level.dat"), b"kaputt").unwrap();
        assert_eq!(seed(d.path(), false), None);
    }

    #[test]
    fn broken_nbt_never_panics() {
        for b in [
            &[10u8, 0, 0, 7, 0, 0, 0xff, 0xff, 0xff, 0xff][..],
            &[10, 0],
            &[],
            &[10, 0, 0, 12, 0, 0, 0x7f, 0xff, 0xff, 0xff],
        ] {
            assert_eq!(long_at(b, false, &["x"]), None);
        }
    }

    #[test]
    fn export_and_import_keep_all_dimensions() {
        let d = tempfile::tempdir().unwrap();
        let s = d.path().join("s");
        for w in ["world", "world_nether", "world_the_end", "plugins"] {
            fs::create_dir_all(s.join(w)).unwrap();
            fs::write(s.join(w).join("f"), w).unwrap();
        }
        fs::write(s.join("world/level.dat"), level_dat(5)).unwrap();
        fs::write(s.join("world/session.lock"), "x").unwrap();
        let zip = d.path().join("w.zip");
        export(&s, false, "world", &zip).unwrap();
        assert_eq!(import(&zip, &s, "world", false).unwrap(), "world-2");
        assert_eq!(fs::read_to_string(s.join("world-2_nether/f")).unwrap(), "world_nether");
        assert!(!s.join("world-2/session.lock").exists() && !s.join(".world-import").exists());
        let l = list(&s, false);
        assert_eq!(l.len(), 2);
        assert_eq!((l[0]["name"].as_str(), l[0]["active"].as_bool()), (Some("world"), Some(true)));
        assert_eq!(l[1]["seed"], "5");
        reset(&s, false, "world").unwrap();
        assert!(!s.join("world_nether").exists() && s.join("plugins").exists());
        assert!(reset(&s, false, "../x").is_err());
        assert!(export(&s, false, "world-2", &d.path().join("x.txt")).is_err());
    }

    #[test]
    fn zip_without_world_leaves_everything_alone() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("a.txt"), "x").unwrap();
        let zip = d.path().join("a.zip");
        ziputil::pack(
            &src,
            &zip,
            &Pack {
                exclude_top: &[],
                only: None,
                skip: None,
            },
        )
        .unwrap();
        let s = d.path().join("s");
        fs::create_dir_all(s.join("world")).unwrap();
        assert!(import(&zip, &s, "world", true).unwrap_err().contains("level.dat"));
        assert!(s.join("world").exists() && !s.join(".world-import").exists());
    }
}
