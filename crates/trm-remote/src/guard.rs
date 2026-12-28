use crate::protocol::{ApiError, ErrorCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Viewer,
    Moderator,
    Admin,
    Owner,
}

/// Mindestrolle je Befehl, erzeugt aus `packages/core/src/commands.ts` (`node scripts/gen-command-roles.mjs`).
fn roles() -> &'static BTreeMap<String, Role> {
    static R: OnceLock<BTreeMap<String, Role>> = OnceLock::new();
    R.get_or_init(|| serde_json::from_str(include_str!("../command-roles.json")).unwrap_or_default())
}

pub fn known_command(c: &str) -> bool {
    roles().contains_key(c)
}
pub fn command_count() -> usize {
    roles().len()
}

/// Befehle, die NIE aus der Ferne laufen dürfen: Sie betreffen den lokalen PC (Fenster, Dialoge, Geheimnisse, Updates, Kopplung)
/// oder nehmen lokale Dateipfade entgegen, die ein Angreifer sonst frei wählen könnte.
const LOCAL_ONLY_PREFIX: [&str; 6] = ["window.", "shell.", "dialog.", "secrets.", "remote.", "setup."];
const LOCAL_ONLY: [&str; 12] = [
    "updater.installNow",
    "updater.skipCountdown",
    "mods.addFiles",
    "files.upload",
    "worlds.import",
    "worlds.export",
    "net.firewall.add",
    "net.firewall.remove",
    "servers.import",
    "offsite.key",
    "offsite.connect",
    "friends.export",
];

pub fn is_remote_allowed(command: &str) -> bool {
    !LOCAL_ONLY.contains(&command) && !LOCAL_ONLY_PREFIX.iter().any(|p| command.starts_with(p))
}

/// Mindestrolle, um ein Ereignis zu abonnieren. Passend zu den Befehlen, die dieselben Daten liefern: Was nicht als harmlos
/// bekannt ist (SFTP-Benutzer, Tunnel, Probleme, Messungen), bekommt nur ein Admin.
pub fn event_role(event: &str) -> Role {
    if event.starts_with("servers.") || event.starts_with("system.") || ["remote.upload", "updater.state"].contains(&event) {
        Role::Viewer
    } else {
        Role::Admin
    }
}

#[derive(Debug, Clone, Copy)]
pub struct GuardConfig {
    pub enabled: bool,
    pub max_role: Role,
}

fn err(code: ErrorCode, msg: &str) -> ApiError {
    ApiError::new(code, msg)
}

/// Prüft Befehl, Rolle und Argumente. Liefert eine verständliche Fehlermeldung, wenn etwas nicht erlaubt ist.
pub fn authorize_remote(command: &str, args: &Value, role: Role, cfg: GuardConfig) -> Result<(), ApiError> {
    if !cfg.enabled {
        return Err(err(ErrorCode::Disabled, "Fernzugriff ist ausgeschaltet."));
    }
    let Some(min) = roles().get(command) else {
        return Err(ApiError::new(ErrorCode::UnknownCommand, format!("Unbekannter Befehl: {command}")));
    };
    if !is_remote_allowed(command) {
        return Err(err(ErrorCode::LocalOnly, "Dieser Befehl ist aus der Ferne nicht erlaubt."));
    }
    // Die Rolle wird durch die lokale Obergrenze gekappt.
    let effective = role.min(cfg.max_role);
    if effective < *min {
        return Err(err(ErrorCode::Forbidden, "Dafür fehlt die Berechtigung."));
    }
    // Lokale Pfade in Argumenten sind aus der Ferne tabu.
    let get = |path: &[&str]| path.iter().try_fold(args, |v, k| v.get(*k));
    if command == "servers.create" && get(&["input", "worldZip"]).is_some_and(|v| !v.is_null() && v != &Value::Bool(false) && v != "") {
        return Err(err(
            ErrorCode::InvalidArgs,
            "Welt-Import per lokalem Pfad ist aus der Ferne nicht erlaubt. Nutze den Upload.",
        ));
    }
    if command == "modpacks.install" && get(&["source", "type"]).is_some_and(|v| v == "file") {
        return Err(err(ErrorCode::InvalidArgs, "Modpack-Dateien lädst du über den Upload hoch."));
    }
    if command == "servers.update" && get(&["patch", "backup", "dir"]).is_some() {
        return Err(err(ErrorCode::InvalidArgs, "Der Backup-Ordner kann nur lokal geändert werden."));
    }
    // Sonst könnte sich ein Admin aus der Ferne selbst mehr Rechte geben oder den Zugang weiter öffnen.
    if command == "settings.update" && get(&["remote"]).is_some() {
        return Err(err(ErrorCode::InvalidArgs, "Der Fernzugriff kann nur am PC eingestellt werden."));
    }
    // Wer das Ziel umstellt, bekäme den Zugang dazu geschickt.
    if command == "settings.update"
        && get(&["offsite"])
            .and_then(Value::as_object)
            .is_some_and(|o| o.keys().any(|k| !["schedule", "time", "keep", "skip"].contains(&k.as_str())))
    {
        return Err(err(
            ErrorCode::InvalidArgs,
            "Das zweite Backup-Ziel kann nur am PC geändert werden.",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ON: GuardConfig = GuardConfig {
        enabled: true,
        max_role: Role::Admin,
    };
    fn code(r: Result<(), ApiError>) -> Option<ErrorCode> {
        r.err().map(|e| e.code)
    }

    #[test]
    fn has_all_commands_of_the_electron_version() {
        assert!(command_count() >= 150, "nur {} Befehle", command_count());
        for c in [
            "servers.list",
            "servers.start",
            "problems.fix",
            "players.positions",
            "storage.cleanup",
            "sftp.users.create",
            "bench.run",
            "files.write",
        ] {
            assert!(known_command(c), "{c} fehlt");
        }
    }

    #[test]
    fn local_commands_are_blocked_for_everyone() {
        for c in [
            "window.close",
            "shell.openExternal",
            "dialog.open",
            "secrets.set",
            "remote.pairStart",
            "updater.installNow",
            "mods.addFiles",
            "files.upload",
            "worlds.import",
            "worlds.export",
            "net.firewall.add",
            "servers.import",
            "offsite.key",
            "offsite.connect",
            "friends.export",
        ] {
            assert!(!is_remote_allowed(c), "{c}");
            if known_command(c) {
                assert_eq!(
                    code(authorize_remote(c, &json!({}), Role::Owner, ON)),
                    Some(ErrorCode::LocalOnly),
                    "{c}"
                );
            }
        }
    }

    #[test]
    fn remote_settings_stay_local() {
        let a = |v: Value| code(authorize_remote("settings.update", &v, Role::Admin, ON));
        assert_eq!(a(json!({ "remote": { "maxRole": "admin" } })), Some(ErrorCode::InvalidArgs));
        assert_eq!(a(json!({ "ui": { "sidebar": "compact" } })), None);
    }

    #[test]
    fn the_backup_target_stays_local() {
        let a = |v: Value| code(authorize_remote("settings.update", &v, Role::Admin, ON));
        assert_eq!(
            a(json!({ "offsite": { "url": "https://x.example" } })),
            Some(ErrorCode::InvalidArgs)
        );
        assert_eq!(a(json!({ "offsite": { "keep": 5, "schedule": "weekly" } })), None);
    }

    #[test]
    fn roles_decide() {
        let a = |c: &str, r: Role, cfg: GuardConfig| code(authorize_remote(c, &json!("s"), r, cfg));
        assert_eq!(a("servers.list", Role::Viewer, ON), None);
        assert_eq!(a("servers.start", Role::Moderator, ON), None);
        assert_eq!(a("servers.start", Role::Viewer, ON), Some(ErrorCode::Forbidden));
        assert_eq!(a("files.write", Role::Moderator, ON), Some(ErrorCode::Forbidden));
        assert_eq!(a("files.write", Role::Admin, ON), None);
    }

    #[test]
    fn max_role_caps_the_session_role() {
        let cfg = GuardConfig {
            enabled: true,
            max_role: Role::Moderator,
        };
        assert_eq!(
            code(authorize_remote("servers.kill", &json!("s"), Role::Owner, cfg)),
            Some(ErrorCode::Forbidden)
        );
        // Seit 1.1 für die Webseite freigegeben (Rolle admin), aber nie über der lokalen Obergrenze:
        assert_eq!(
            code(authorize_remote("sftp.users.create", &json!({}), Role::Owner, cfg)),
            Some(ErrorCode::Forbidden)
        );
        assert_eq!(code(authorize_remote("storage.cleanup", &json!([]), Role::Admin, ON)), None);
    }

    #[test]
    fn unknown_and_disabled() {
        assert_eq!(
            code(authorize_remote("nope.nope", &json!({}), Role::Owner, ON)),
            Some(ErrorCode::UnknownCommand)
        );
        let off = GuardConfig {
            enabled: false,
            max_role: Role::Admin,
        };
        assert_eq!(
            code(authorize_remote("servers.list", &json!(null), Role::Owner, off)),
            Some(ErrorCode::Disabled)
        );
    }

    #[test]
    fn local_paths_in_arguments_are_refused() {
        let r = |c: &str, a: Value| code(authorize_remote(c, &a, Role::Admin, ON));
        assert_eq!(
            r("servers.create", json!({"input": {"worldZip": "C:/x.zip"}})),
            Some(ErrorCode::InvalidArgs)
        );
        assert_eq!(r("servers.create", json!({"input": {"name": "x"}})), None);
        assert_eq!(
            r("modpacks.install", json!({"source": {"type": "file", "path": "x"}})),
            Some(ErrorCode::InvalidArgs)
        );
        assert_eq!(
            r("servers.update", json!({"id": "s", "patch": {"backup": {"dir": "D:/b"}}})),
            Some(ErrorCode::InvalidArgs)
        );
        assert_eq!(r("servers.update", json!({"id": "s", "patch": {"ramMb": 4096}})), None);
    }
}
