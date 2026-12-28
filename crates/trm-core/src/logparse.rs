//! Erkennt Join/Leave/Start in den Logzeilen aller Server-Software (Vanilla, Paper, Fabric, Forge, Velocity/BungeeCord, Bedrock).
//! Port von `parseLogLine`/`parseListOutput` der Electron-Version, mit denselben Testfällen.

use regex::Regex;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogEvent {
    Done,
    Join(String),
    Leave(String),
}

struct Rx {
    ansi: Regex,
    section: Regex,
    bracket_colon: Regex,
    bracket_paren: Regex,
    bungee: Regex,
    bracket_plain: Regex,
    valid_name: Regex,
    done: Regex,
    join: Regex,
    leave: Regex,
    b_join: Regex,
    b_leave: Regex,
    list: Regex,
    groups: Regex,
    chat: Regex,
    said: Regex,
}

fn rx() -> &'static Rx {
    static R: OnceLock<Rx> = OnceLock::new();
    R.get_or_init(|| {
        let c = |p: &str| match Regex::new(p) {
            Ok(r) => r,
            // Die Muster sind fest eingebaut und werden in den Tests geprüft; ein Fehler hier ist ein Programmierfehler.
            Err(e) => panic!("ungültiges eingebautes Muster {p}: {e}"),
        };
        Rx {
            ansi: c(r"\x1b\[[0-9;?]*[ -/]*[@-~]"),
            section: c(r"(?i)§[0-9a-fk-orx]"),
            bracket_colon: c(r"^\[[^\]]*\](?:\s*\[[^\]]*\])*:\s?(.*)$"),
            bracket_paren: c(r"^\[[^\]]*\](?:\s*\[[^\]]*\])*\s*\([^)]*\)\s*:?\s*(.*)$"),
            bungee: c(r"^\d{1,2}:\d{2}:\d{2}\s+\[[^\]]+\]\s*(.*)$"),
            bracket_plain: c(r"^\[[^\]]*\]\s+(.*)$"),
            valid_name: c(r#"^[^<>:\[\]()/\\"'`]{1,32}$"#),
            done: c(r"^(?:Done \([\d.,]+s\)!|Listening on /|Server started\.?$)"),
            join: c(r"^(.+?) joined the game\.?$"),
            leave: c(r"^(.+?) left the game\.?$"),
            b_join: c(r"^Player (?:connected|Spawned): (.+?),? xuid:"),
            b_leave: c(r"^Player disconnected: (.+?),? xuid:"),
            list: c(r"(?is)There are (\d+)(?: of a max(?: of)? |/)(\d+) players online:?\s*(.*)$"),
            groups: c(r"\[[^\]]*\]|\([^)]*\)|<[^>]*>|\{[^}]*\}"),
            chat: c(r"^(?:\[Not Secure\]\s*)?(?:<[^>]+>|\[Server\]|\*)\s"),
            said: c(r"^(?:\[Not Secure\]\s*)?<([^>]{1,64})>\s(.+)$"),
        }
    })
}

/// Entfernt Farb- und Steuercodes („ESC[31m“ der Konsole, „§e“ aus Spielernachrichten) und NUL-Zeichen.
pub fn clean_line(s: &str) -> String {
    let r = rx();
    let s = r.ansi.replace_all(s, "");
    let s = r.section.replace_all(&s, "");
    s.replace('\0', "").trim().to_string()
}

/// Schneidet das Zeitstempel-/Thread-Präfix ab und liefert nur die Meldung.
pub fn message_of(line: &str) -> String {
    let r = rx();
    for re in [&r.bracket_colon, &r.bracket_paren, &r.bungee] {
        if let Some(m) = re.captures(line).and_then(|c| c.get(1)) {
            return m.as_str().trim().to_string();
        }
    }
    match r.bracket_plain.captures(line).and_then(|c| c.get(1)) {
        Some(m) => m.as_str().trim().to_string(),
        None => line.trim().to_string(),
    }
}

fn ok_name(n: &str) -> Option<String> {
    let n = n.trim();
    // „* Steve joined the game“ schreibt `/me joined the game`.
    (rx().valid_name.is_match(n) && !n.starts_with("* ")).then(|| n.to_string())
}

/// Name aus einer `list`-Antwort. Minecraft nennt dort den Anzeigenamen, bei Teams also „[Admin] Steve“.
fn listed_name(n: &str) -> Option<String> {
    ok_name(n).or_else(|| {
        let plain = rx().groups.replace_all(n, " ");
        plain.split_whitespace().rev().find_map(ok_name)
    })
}

/// Von Spielern oder der Konsole geschriebener Text (Chat, `/me`, `/say`), keine Meldung des Servers.
pub fn is_chat(line: &str) -> bool {
    rx().chat.is_match(&message_of(&clean_line(line)))
}

/// Name und Text einer Chatnachricht.
pub fn chat(line: &str) -> Option<(String, String)> {
    let msg = message_of(&clean_line(line));
    let c = rx().said.captures(&msg)?;
    Some((c.get(1)?.as_str().trim().to_string(), c.get(2)?.as_str().trim().to_string()))
}

/// Erkennt wichtige Ereignisse in einer Minecraft-Logzeile.
pub fn parse_log_line(raw: &str) -> Option<LogEvent> {
    let r = rx();
    let msg = message_of(&clean_line(raw));
    if r.done.is_match(&msg) {
        return Some(LogEvent::Done);
    }
    let name = |re: &Regex| re.captures(&msg).and_then(|c| c.get(1)).and_then(|m| ok_name(m.as_str()));
    if let Some(n) = name(&r.join) {
        return Some(LogEvent::Join(n));
    }
    if let Some(n) = name(&r.leave) {
        return Some(LogEvent::Leave(n));
    }
    if let Some(n) = name(&r.b_join) {
        return Some(LogEvent::Join(n));
    }
    name(&r.b_leave).map(LogEvent::Leave)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListOutput {
    pub online: u32,
    pub names: Vec<String>,
}

/// Wertet die Antwort auf `list` aus (Java über RCON, Bedrock über die Konsole):
/// „There are 2 of a max of 20 players online: A, B“ und „There are 2/20 players online:“ mit Namen in der nächsten Zeile.
pub fn parse_list_output(text: &str) -> Option<ListOutput> {
    let r = rx();
    let t = clean_line(text);
    let c = r.list.captures(&t)?;
    let online = c.get(1)?.as_str().parse().ok()?;
    let rest = c.get(3).map(|m| m.as_str()).unwrap_or("");
    let names = rest.split([',', '\n', '\r']).filter_map(listed_name).collect();
    Some(ListOutput { online, names })
}

/// Befehle dürfen keine Zeilenumbrüche enthalten, sonst ließen sich mehrere Befehle einschleusen.
pub fn is_safe_command(c: &str) -> bool {
    !c.contains('\r') && !c.contains('\n')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn j(n: &str) -> Option<LogEvent> {
        Some(LogEvent::Join(n.into()))
    }
    fn l(n: &str) -> Option<LogEvent> {
        Some(LogEvent::Leave(n.into()))
    }

    #[test]
    fn done_join_leave_in_all_formats() {
        assert_eq!(
            parse_log_line("[12:00:00] [Server thread/INFO]: Done (3.214s)! For help, type \"help\""),
            Some(LogEvent::Done)
        );
        assert_eq!(parse_log_line("[12:00:01] [Server thread/INFO]: Steve joined the game"), j("Steve"));
        assert_eq!(
            parse_log_line("[12:00:02] [Server thread/INFO]: .BedrockSam left the game"),
            l(".BedrockSam")
        );
        assert_eq!(parse_log_line("[19:02:11 INFO]: Done (3.11s)!"), Some(LogEvent::Done));
        assert_eq!(parse_log_line("12:00:00 [INFO] Listening on /0.0.0.0:25577"), Some(LogEvent::Done));
        assert_eq!(
            parse_log_line("[2025-01-01 12:00:00:000 INFO] Server started."),
            Some(LogEvent::Done)
        );
        assert_eq!(
            parse_log_line("[2025-01-01 12:00:01:000 INFO] Player connected: Steve Smith, xuid: 2535"),
            j("Steve Smith")
        );
        assert_eq!(
            parse_log_line("[2025-01-01 12:00:02:000 INFO] Player disconnected: Steve Smith, xuid: 2535"),
            l("Steve Smith")
        );
        assert_eq!(
            parse_log_line("[2025-01-01 12:00:03:000 INFO] Player Spawned: Alex xuid: 99, pfid: 1"),
            j("Alex")
        );
    }

    #[test]
    fn chat_lines_never_count_as_joins() {
        assert_eq!(
            parse_log_line("[12:00:03] [Server thread/INFO]: <Steve> Steve joined the game"),
            None
        );
        assert_eq!(parse_log_line("[12:00:03] [Server thread/INFO]: [Steve] joined the game"), None);
        // `/me joined the game`
        assert_eq!(parse_log_line("[12:00:03] [Server thread/INFO]: * Steve joined the game"), None);
        assert_eq!(parse_log_line("[12:00:03] [Server thread/INFO]: * Steve left the game"), None);
    }

    #[test]
    fn fabric_and_forge_prefixes_and_colors() {
        assert_eq!(
            parse_log_line("[12:00:01] [Server thread/INFO] (Minecraft) Alex joined the game"),
            j("Alex")
        );
        assert_eq!(
            parse_log_line("[12:00:01] [Server thread/INFO] [net.minecraft.server.MinecraftServer/]: Alex joined the game"),
            j("Alex")
        );
        assert_eq!(
            parse_log_line("\x1b[33m[12:00:01 INFO]\x1b[m: Alex joined the game\x1b[m"),
            j("Alex")
        );
        assert_eq!(parse_log_line("[12:00:01 INFO]: §eAlex joined the game"), j("Alex"));
        assert_eq!(parse_log_line("12:00:01 [INFO] [Steve] -> hi"), None);
    }

    #[test]
    fn floodgate_prefix_names_and_too_long_names() {
        assert_eq!(
            parse_log_line("[12:00:01 INFO]: .Bedrock Gamer joined the game"),
            j(".Bedrock Gamer")
        );
        let long = format!("[12:00:01 INFO]: {} joined the game", "x".repeat(40));
        assert_eq!(parse_log_line(&long), None);
    }

    #[test]
    fn utf8_names_and_garbage_do_not_panic() {
        assert_eq!(parse_log_line("[12:00:01 INFO]: Jürgen joined the game"), j("Jürgen"));
        assert_eq!(parse_log_line(""), None);
        assert_eq!(parse_log_line("\0\0\0"), None);
        assert_eq!(parse_log_line("]]]]][[[["), None);
    }

    #[test]
    fn list_output_variants() {
        let a = parse_list_output("There are 2 of a max of 20 players online: Alice, Bob").unwrap_or_else(|| panic!("a"));
        assert_eq!((a.online, a.names), (2, vec!["Alice".to_string(), "Bob".to_string()]));
        let b = parse_list_output("[12:00:00 INFO] There are 2/30 players online:\nAlice\nBob Smith").unwrap_or_else(|| panic!("b"));
        assert_eq!((b.online, b.names), (2, vec!["Alice".to_string(), "Bob Smith".to_string()]));
        let c = parse_list_output("There are 0 of a max of 20 players online: ").unwrap_or_else(|| panic!("c"));
        assert_eq!((c.online, c.names.len()), (0, 0));
        // Teams mit Vor- und Nachsilbe: Gezählt und gefunden wird der Spieler trotzdem.
        let d = parse_list_output("There are 4 of a max of 20 players online: §c[Admin] Steve, [VIP]Alex, Bob [AFK], [??]")
            .unwrap_or_else(|| panic!("d"));
        assert_eq!(
            (d.online, d.names),
            (4, vec!["Steve".to_string(), "Alex".to_string(), "Bob".to_string()])
        );
        assert!(parse_list_output("Unknown command").is_none());
        assert!(parse_list_output("There are many players").is_none());
    }

    #[test]
    fn commands_with_newlines_are_rejected() {
        assert!(is_safe_command("say hi"));
        assert!(!is_safe_command("say a\nop evil"));
        assert!(!is_safe_command("say a\rop evil"));
    }

    #[test]
    fn built_in_patterns_compile() {
        // Zwingt die Übersetzung aller festen Muster; schlägt fehl, falls eines kaputt ist.
        let _ = rx();
        assert_eq!(clean_line("\x1b[31mrot\x1b[0m §ctext\0"), "rot text");
    }
}
