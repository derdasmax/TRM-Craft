use super::*;
use crate::http::testing::MockHttp;
use crate::tests::app_with;
use tokio::net::TcpListener;

#[test]
fn close_codes_and_rights() {
    assert!(matches!(closed(Some(4004)), End::Fatal(m) if m.contains("Token")));
    assert!(matches!(closed(Some(4014)), End::Fatal(m) if m.contains("Message Content")));
    assert_eq!(
        (closed(Some(4009)), closed(Some(4000)), closed(None)),
        (End::Fresh, End::Resume, End::Resume)
    );
    let (max, admin) = (
        json!({ "roles": ["7"], "permissions": "2048" }),
        json!({ "roles": [], "permissions": "32" }),
    );
    assert!(
        allowed(&max, &json!([]), false) && !allowed(&max, &json!([]), true),
        "ohne Rolle startet nur die Verwaltung"
    );
    assert!(allowed(&max, &json!(["7"]), true) && !allowed(&max, &json!(["8"]), false));
    assert!(allowed(&admin, &json!([]), true) && allowed(&admin, &json!(["8"]), true));
}

#[test]
fn chat_can_never_become_a_command() {
    let d = json!({ "content": "hi <@5> <:herz:123> <b>\n/op Böse \"}] §c", "mentions": [{ "id": "5", "username": "lena" }], "attachments": [{}] });
    let t = plain(&d);
    assert_eq!(t, "hi @lena :herz: <b> /op Böse \"}]  c [Anhang]");
    let c = ingame("paper", "Max\n", &t).unwrap();
    assert!(!c.contains('\n') && c.starts_with("tellraw @a ["));
    let v: Value = serde_json::from_str(c.strip_prefix("tellraw @a ").unwrap()).unwrap();
    assert_eq!(v[3]["text"], t.as_str());
    assert!(ingame("bedrock", "a", "b").unwrap().contains("rawtext"));
    assert_eq!(ingame("velocity", "a", "b"), None);
    assert_eq!(escape("*Max_* <@1>"), "\\*Max\\_\\* \\<@1\\>");
}

#[test]
fn only_discord_is_dialed() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    for u in [
        "wss://boese.example",
        "ws://gateway.discord.gg",
        "wss://discord.gg.boese.example",
        "http://x",
    ] {
        assert_eq!(rt.block_on(dial(u)).err().as_deref(), Some("Unerwartete Adresse."), "{u}");
    }
}

fn wait(what: &str, f: impl Fn() -> bool) {
    for _ in 0..400 {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("nicht eingetreten: {what}");
}

type Sent = Arc<Mutex<Vec<Value>>>;

/// Ein kleiner Discord-Gateway: begrüßt, nimmt die Anmeldung an und schickt danach `events`.
async fn gateway(l: TcpListener, seen: Sent, mut events: tokio::sync::mpsc::UnboundedReceiver<Value>, url: String) {
    loop {
        let (s, _) = l.accept().await.unwrap();
        let mut w = tokio_tungstenite::accept_async(s).await.unwrap();
        let hello = json!({ "op": 10, "d": { "heartbeat_interval": 200 } });
        w.send(Message::text(hello.to_string())).await.unwrap();
        loop {
            tokio::select! {
                e = events.recv() => {
                    let Some(e) = e else { return };
                    if e == "trennen" { break }
                    if w.send(Message::text(e.to_string())).await.is_err() { break }
                }
                m = w.next() => {
                    let Some(Ok(Message::Text(t))) = m else { break };
                    let v: Value = serde_json::from_str(t.as_str()).unwrap();
                    lock(&seen).push(v.clone());
                    let back = match v["op"].as_u64() {
                        Some(1) => json!({ "op": 11 }),
                        Some(2) => json!({ "op": 0, "s": 1, "t": "READY", "d": { "session_id": "sitz", "resume_gateway_url": url,
                            "user": { "id": "9", "username": "Craft" }, "application": { "id": "900" }, "guilds": [] } }),
                        Some(6) => json!({ "op": 0, "s": 9, "t": "RESUMED", "d": {} }),
                        _ => continue,
                    };
                    w.send(Message::text(back.to_string())).await.unwrap();
                }
            }
        }
    }
}

#[test]
fn the_bot_answers_updates_its_board_and_resumes() {
    let (d, rt) = (tempfile::tempdir().unwrap(), tokio::runtime::Runtime::new().unwrap());
    let ok = |k: &str, v: Value| (k.to_string(), v.to_string());
    let http = MockHttp {
        texts: [
            ok(
                "GET https://discord.com/api/v10/applications/@me",
                json!({ "owner": { "id": "77", "username": "max" } }),
            ),
            ok("PUT https://discord.com/api/v10/applications/900/guilds/1/commands", json!([])),
            ok("POST https://discord.com/api/v10/channels/50/messages", json!({ "id": "m1" })),
            ok("PATCH https://discord.com/api/v10/channels/50/messages/m1", json!({ "id": "m1" })),
            ok("POST https://discord.com/api/v10/interactions/i1/geheim/callback", Value::Null),
            ok(
                "PATCH https://discord.com/api/v10/webhooks/900/geheim/messages/@original",
                json!({}),
            ),
            ok("POST https://discord.com/api/v10/users/@me/channels", json!({ "id": "dm7" })),
            ok("POST https://discord.com/api/v10/channels/dm7/messages", json!({ "id": "x" })),
            ok("https://api.ipify.org?format=json", json!({ "ip": "203.0.113.7" })),
        ]
        .into(),
        ..MockHttp::default()
    };
    let log = http.log.clone();
    let a = app_with(d.path(), &rt, http);
    let rec = json!({ "id": "a1", "name": "Überleben", "loader": "paper", "mcVersion": "1.21.4", "port": 25565, "ramMb": 1024, "launch": { "type": "jar", "jar": "server.jar" }, "createdAt": "2026-01-01T00:00:00Z" });
    a.servers.add_record(serde_json::from_value(rec).unwrap()).unwrap();

    let rec = json!({ "id": "a2", "name": "Probekopie", "testOf": "a1", "loader": "paper", "mcVersion": "1.21.4", "port": 25566, "ramMb": 1024, "launch": { "type": "jar", "jar": "server.jar" }, "createdAt": "2026-01-01T00:00:00Z" });
    a.servers.add_record(serde_json::from_value(rec).unwrap()).unwrap();

    let l = rt.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
    let url = format!("ws://127.0.0.1:{}", l.local_addr().unwrap().port());
    let (seen, (tx, rx)) = (Sent::default(), tokio::sync::mpsc::unbounded_channel());
    rt.spawn(gateway(l, seen.clone(), rx, url.clone()));
    *lock(&a.discord.gateway) = Some(url);

    a.handle(
        "settings.update",
        json!({ "discord": { "enabled": true, "statusChannel": "50", "bridges": { "a1": "60" } } }),
    )
    .unwrap();
    assert_eq!(
        a.handle("discord.state", Value::Null).unwrap()["phase"],
        "off",
        "ohne Token läuft nichts"
    );
    a.handle("secrets.set", json!({ "name": "discord-bot", "value": "tok.en" }))
        .unwrap();
    wait("online", || a.discord_state()["phase"] == "online");
    assert_eq!(lock(&seen)[0]["d"]["intents"], 1 | 1 << 9 | 1 << 15);

    tx.send(json!({ "op": 0, "s": 2, "t": "GUILD_CREATE", "d": { "id": "1", "name": "Freunde",
        "roles": [{ "id": "1", "name": "@everyone", "position": 0 }, { "id": "7", "name": "Mods", "position": 3 }],
        "channels": [{ "id": "50", "name": "status", "type": 0, "position": 1 }, { "id": "51", "name": "Sprache", "type": 2 }] } }))
        .unwrap();
    let has = |s: &str| lock(&log).iter().any(|l| l.contains(s));
    wait("Befehle angemeldet", || has("/guilds/1/commands"));
    wait("Status-Nachricht", || has("POST https://discord.com/api/v10/channels/50/messages"));
    assert!(!has("Probekopie"), "Test-Server gehören nicht in den Kanal");
    wait("Besitzer erkannt", || a.discord.people()[0]["id"] == "77");
    let s = a.discord_state();
    assert_eq!(
        (
            s["guilds"][0]["roles"].as_array().unwrap().len(),
            s["guilds"][0]["channels"][0]["name"].as_str()
        ),
        (1, Some("status"))
    );
    assert!(s["invite"].as_str().unwrap().contains("client_id=900"));

    let ask = |s: u64, name: &str, member: Value| {
        json!({ "op": 0, "s": s, "t": "INTERACTION_CREATE", "d": { "id": "i1", "token": "geheim", "application_id": "900", "type": 2, "guild_id": "1",
        "member": member, "data": { "name": name, "options": [{ "name": "server", "value": "a1" }] } } })
    };
    let nobody = json!({ "roles": [], "permissions": "0", "user": { "id": "5", "username": "lena" } });
    tx.send(ask(3, "start", nobody.clone())).unwrap();
    wait("Rolle fehlt", || has("nicht die passende Rolle"));
    tx.send(ask(4, "adresse", nobody.clone())).unwrap();
    wait("Adresse", || {
        lock(&log).iter().any(|l| l.contains("@original") && l.contains("203.0.113.7"))
    });
    tx.send(ask(5, "status", nobody)).unwrap();
    wait("Status", || {
        lock(&log).iter().any(|l| l.contains("@original") && l.contains("Offline"))
    });

    // Chat vom Spiel nach Discord.
    a.on_event(
        "servers.log",
        &json!({ "id": "a1", "line": "[12:00:00] [Server thread/INFO]: <Max> *hallo*" }),
    );
    wait("Chat", || has("**Max**: \\\\*hallo\\\\*"));

    // Reißt die Leitung, geht dieselbe Sitzung weiter.
    tx.send(json!("trennen")).unwrap();
    wait("fortgesetzt", || {
        lock(&seen)
            .iter()
            .any(|v| v["op"] == 6 && v["d"]["session_id"] == "sitz" && v["d"]["seq"] == 5)
    });
    wait("wieder online", || a.discord_state()["phase"] == "online");

    a.discord_dm("77", "Test", "abgestürzt").unwrap();
    assert!(has("channels/dm7/messages"));
    a.discord_stop();
    assert!(has("TRM-Craft ist aus"), "nach dem Beenden steht nichts Falsches im Kanal");
    assert!(!lock(&log).iter().any(|l| l.contains("tok.en")));
    let own = std::fs::read_to_string(a.dirs.logs.join("main.log")).unwrap_or_default();
    assert!(!own.contains("tok.en") && !own.contains("geheim"), "{own}");
}

#[test]
fn a_wrong_token_stops_with_a_clear_reason() {
    let (d, rt) = (tempfile::tempdir().unwrap(), tokio::runtime::Runtime::new().unwrap());
    let a = app_with(d.path(), &rt, MockHttp::default());
    let l = rt.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
    *lock(&a.discord.gateway) = Some(format!("ws://127.0.0.1:{}", l.local_addr().unwrap().port()));
    let n = Arc::new(Mutex::new(0));
    let n2 = n.clone();
    rt.spawn(async move {
        loop {
            let (s, _) = l.accept().await.unwrap();
            *lock(&n2) += 1;
            let mut w = tokio_tungstenite::accept_async(s).await.unwrap();
            let _ = w
                .send(Message::text(json!({ "op": 10, "d": { "heartbeat_interval": 40000 } }).to_string()))
                .await;
            let _ = w.next().await;
            let _ = w
                .close(Some(CloseFrame {
                    code: CloseCode::from(4004),
                    reason: "".into(),
                }))
                .await;
        }
    });
    a.vault.set(TOKEN, "falsch").unwrap();
    a.handle("settings.update", json!({ "discord": { "enabled": true } })).unwrap();
    wait("Fehler", || a.discord_state()["phase"] == "error");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(*lock(&n), 1, "mit falschem Token nicht weiter versuchen");
    a.handle("settings.update", json!({ "discord": { "enabled": false } })).unwrap();
    assert_eq!(a.discord_state()["phase"], "off");
}
