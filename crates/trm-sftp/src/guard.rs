//! Sperrt Anmelder nach zu vielen Fehlversuchen: 5 Fehler (je IP oder je Benutzername) = 15 Minuten Sperre.

use crate::lock;
use crate::proxy::is_loopback;
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const MAX_FAILS: u32 = 5;
const LOCK: Duration = Duration::from_secs(15 * 60);

struct Fails {
    n: u32,
    until: Option<Instant>,
    last: Instant,
}

#[derive(Default)]
pub struct LoginGuard(Mutex<HashMap<String, Fails>>);

/// Hinter einem Tunnel ohne PROXY-Kopf sehen alle Absender wie 127.0.0.1 aus. Dann zählt nur der Benutzername, sonst wären alle für alle gesperrt.
fn keys(ip: IpAddr, user: &str) -> Vec<String> {
    let mut k = vec![format!("user:{}", user.to_lowercase())];
    if !is_loopback(ip) {
        k.push(format!("ip:{ip}"));
    }
    k
}

impl LoginGuard {
    pub fn locked(&self, ip: IpAddr, user: &str, now: Instant) -> bool {
        let m = lock(&self.0);
        keys(ip, user)
            .iter()
            .any(|k| m.get(k).and_then(|f| f.until).is_some_and(|u| u > now))
    }

    pub fn fail(&self, ip: IpAddr, user: &str, now: Instant) {
        let mut m = lock(&self.0);
        for k in keys(ip, user) {
            let f = m.entry(k).or_insert(Fails {
                n: 0,
                until: None,
                last: now,
            });
            if f.until.is_some_and(|u| u <= now) {
                (f.n, f.until) = (0, None);
            }
            f.n += 1;
            f.last = now;
            if f.n >= MAX_FAILS {
                f.until = Some(now + LOCK);
            }
        }
        if m.len() > 2000 {
            m.retain(|_, f| now.duration_since(f.last) < LOCK);
        }
    }

    pub fn success(&self, ip: IpAddr, user: &str) {
        let mut m = lock(&self.0);
        for k in keys(ip, user) {
            m.remove(&k);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locks_after_five_and_frees_after_fifteen_minutes() {
        let (g, t) = (LoginGuard::default(), Instant::now());
        let (bad, good): (IpAddr, IpAddr) = ("203.0.113.9".parse().unwrap(), "198.51.100.4".parse().unwrap());
        for _ in 0..4 {
            g.fail(bad, "max", t);
        }
        assert!(!g.locked(bad, "max", t));
        g.fail(bad, "max", t);
        assert!(g.locked(bad, "MAX", t) && g.locked(bad, "anna", t) && !g.locked(good, "anna", t));
        assert!(!g.locked(bad, "max", t + LOCK));
        g.fail(bad, "max", t + LOCK);
        assert!(!g.locked(bad, "max", t + LOCK), "nach der Sperre beginnt die Zählung neu");
    }

    #[test]
    fn loopback_counts_only_the_user() {
        let (g, t) = (LoginGuard::default(), Instant::now());
        let ip: IpAddr = "127.0.0.1".parse().unwrap();
        (0..5).for_each(|_| g.fail(ip, "max", t));
        assert!(g.locked(ip, "max", t) && !g.locked(ip, "anna", t));
        g.success(ip, "max");
        assert!(!g.locked(ip, "max", t));
    }
}
