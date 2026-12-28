//! Integrationstests des Prozess-Managers mit dem Ersatz-Server `fake-mc` (laufen auf Windows und Linux).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;
use trm_core::process::{Event, LaunchSpec, ProcessError, ServerProcess, Status};
use trm_core::{ping, rcon};

fn spec(env: &[(&str, &str)]) -> LaunchSpec {
    LaunchSpec {
        command: env!("CARGO_BIN_EXE_fake-mc").into(),
        args: vec![],
        cwd: std::env::temp_dir(),
        env: env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        ..LaunchSpec::default()
    }
}
const T: Duration = Duration::from_secs(15);

async fn free_port() -> u16 {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    l.local_addr().unwrap().port()
}

#[tokio::test]
async fn starts_tracks_players_and_stops_cleanly() {
    let p = ServerProcess::new();
    let mut ev = p.subscribe();
    p.start(spec(&[])).await.unwrap();
    assert_eq!(p.status(), Status::Starting);
    assert!(p.wait_for(Status::Running, T).await, "wird nie „läuft“");
    p.send("join Steve").await.unwrap();
    p.send("join .BedrockSam").await.unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(p.players(), vec![".BedrockSam".to_string(), "Steve".to_string()]);
    p.send("leave Steve").await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(p.players(), vec![".BedrockSam".to_string()]);
    p.stop(T).await;
    assert_eq!(p.status(), Status::Stopped);
    let mut saw_stopping_line = false;
    while let Ok(e) = ev.try_recv() {
        if let Event::Line(l) = e {
            saw_stopping_line |= l.contains("Stopping the server");
        }
    }
    assert!(saw_stopping_line);
    assert!(p.players().is_empty());
}

#[tokio::test]
async fn crash_is_detected_and_kill_is_not_a_crash() {
    let p = ServerProcess::new();
    p.start(spec(&[])).await.unwrap();
    assert!(p.wait_for(Status::Running, T).await);
    p.send("crash 3").await.unwrap();
    assert!(p.wait_for(Status::Crashed, T).await);

    p.start(spec(&[])).await.unwrap();
    assert!(p.wait_for(Status::Running, T).await);
    p.kill().await;
    assert_eq!(p.status(), Status::Stopped);
    assert!(p.pid().is_none());
}

#[tokio::test]
async fn rejects_double_start_bad_commands_and_sending_when_stopped() {
    let p = ServerProcess::new();
    assert!(matches!(p.send("say hi").await, Err(ProcessError::NotRunning)));
    p.start(spec(&[])).await.unwrap();
    assert!(matches!(p.start(spec(&[])).await, Err(ProcessError::AlreadyRunning)));
    assert!(matches!(p.send("say a\nop evil").await, Err(ProcessError::InvalidCommand)));
    p.kill().await;
}

#[tokio::test]
async fn missing_program_fails_with_a_clear_error_and_ends_stopped() {
    let p = ServerProcess::new();
    let mut s = spec(&[]);
    s.command = "dieses-programm-gibt-es-nicht".into();
    assert!(matches!(p.start(s).await, Err(ProcessError::Spawn(_))));
    assert_eq!(p.status(), Status::Stopped);
}

#[tokio::test]
async fn unicode_and_long_lines_do_not_break_the_reader() {
    let p = ServerProcess::new();
    let mut ev = p.subscribe();
    p.start(spec(&[])).await.unwrap();
    assert!(p.wait_for(Status::Running, T).await);
    let long = "ä".repeat(20_000);
    p.send(&format!("raw {long}")).await.unwrap();
    p.send("join Jürgen").await.unwrap();
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(p.players(), vec!["Jürgen".to_string()]);
    let mut got_long = false;
    while let Ok(e) = ev.try_recv() {
        if let Event::Line(l) = e {
            got_long |= l.chars().filter(|c| *c == 'ä').count() == 20_000;
        }
    }
    assert!(got_long, "lange Zeile mit Umlauten kam nicht heil an");
    p.kill().await;
}

#[tokio::test]
async fn rcon_list_matches_the_log_based_player_list() {
    let port = free_port().await;
    let p = ServerProcess::new();
    p.start(spec(&[
        ("FAKE_RCON_PORT", &port.to_string()),
        ("FAKE_RCON_PASSWORD", "geheim"),
        ("FAKE_STYLE", "fabric"),
    ]))
    .await
    .unwrap();
    assert!(p.wait_for(Status::Running, T).await);
    p.send("join Alice").await.unwrap();
    p.send("join Bob").await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let text = rcon::command(port, "geheim", "list", Duration::from_secs(5)).await.unwrap();
    let l = trm_core::logparse::parse_list_output(&text).unwrap();
    assert_eq!(l.names, vec!["Alice".to_string(), "Bob".to_string()]);
    // Abgleich: Die Abfrage ist die Wahrheit, auch wenn das Log etwas verpasst hätte.
    assert!(!p.set_players(&l.names), "Liste war schon gleich");
    assert!(p.set_players(&["Alice".to_string()]));
    assert_eq!(p.players(), vec!["Alice".to_string()]);
    p.kill().await;
    let _ = ping::PingResult::default();
}

/// Regression: Ohne Zuhörer am Zustandskanal kam `stop()` sofort zurück, obwohl der Server noch speicherte.
#[tokio::test]
async fn stop_waits_for_a_slow_server() {
    let p = ServerProcess::new();
    p.start(spec(&[])).await.unwrap();
    while p.status() != Status::Running {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    p.send("slowstop 1200").await.unwrap();
    let t = std::time::Instant::now();
    p.stop(T).await;
    assert_eq!(p.status(), Status::Stopped);
    assert!(t.elapsed() >= Duration::from_millis(1000), "zu früh zurück: {:?}", t.elapsed());
    p.start(spec(&[])).await.unwrap();
    p.kill().await;
    assert_eq!(p.status(), Status::Stopped);
}

/// Ein Stopp mitten im Start (Programm noch nicht ganz da) darf nicht ins Leere gehen und erst nach der Frist hart beenden.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stop_during_start_is_not_lost() {
    for _ in 0..5 {
        let p = ServerProcess::new();
        let q = p.clone();
        let stop = tokio::spawn(async move {
            while q.status() == Status::Stopped {
                std::hint::spin_loop();
            }
            let t = std::time::Instant::now();
            q.stop(Duration::from_secs(8)).await;
            t.elapsed()
        });
        p.start(spec(&[])).await.unwrap();
        assert!(stop.await.unwrap() < Duration::from_secs(5), "Stoppbefehl ging verloren");
        assert_eq!(p.status(), Status::Stopped);
    }
}

/// Endet der Server genau beim Stoppen von selbst, bleibt er nie auf „stoppt“ hängen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stop_while_the_server_ends_by_itself() {
    for i in 0..8 {
        let p = ServerProcess::new();
        p.start(spec(&[])).await.unwrap();
        assert!(p.wait_for(Status::Running, T).await);
        p.send("crash 0").await.unwrap();
        tokio::time::sleep(Duration::from_micros(300 * i)).await;
        let t = std::time::Instant::now();
        p.stop(Duration::from_secs(8)).await;
        assert!(t.elapsed() < Duration::from_secs(5));
        assert_eq!(p.status(), Status::Stopped);
    }
}

#[tokio::test]
async fn parallel_starts_create_one_process() {
    let p = ServerProcess::new();
    let (a, b) = tokio::join!(p.start(spec(&[])), p.start(spec(&[])));
    assert_eq!(usize::from(a.is_ok()) + usize::from(b.is_ok()), 1);
    p.kill().await;
}

/// Die letzten Zeilen vor dem Absturz (mit dem Grund) kommen immer vor der Meldung „beendet“.
#[tokio::test]
async fn last_lines_arrive_before_exit() {
    let p = ServerProcess::new();
    let mut ev = p.subscribe();
    p.start(spec(&[])).await.unwrap();
    assert!(p.wait_for(Status::Running, T).await);
    p.send("raw java.lang.OutOfMemoryError: Java heap space").await.unwrap();
    p.send("crash 1").await.unwrap();
    let mut seen = false;
    loop {
        match tokio::time::timeout(T, ev.recv()).await.unwrap().unwrap() {
            Event::Line(l) => seen |= l.contains("OutOfMemoryError"),
            Event::Exit(e) => {
                assert!(e.crashed);
                break;
            }
            _ => {}
        }
    }
    assert!(seen);
}

#[tokio::test]
async fn proxies_are_stopped_with_their_own_command() {
    let p = ServerProcess::new();
    let s = LaunchSpec {
        stop_command: Some("end"),
        ..spec(&[("FAKE_STOP_WORD", "end")])
    };
    p.start(s).await.unwrap();
    assert!(p.wait_for(Status::Running, T).await);
    let t = std::time::Instant::now();
    p.stop(Duration::from_secs(20)).await;
    assert_eq!(p.status(), Status::Stopped);
    assert!(t.elapsed() < Duration::from_secs(10), "wurde hart beendet");
}
