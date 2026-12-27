//! Jeder Befehl, den die Oberfläche kennt, ist auch wirklich umgesetzt.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use serde_json::{json, Value};
use std::sync::Arc;
use trm_app::host::QuietHost;
use trm_app::App;
use trm_platform::{AppDirs, DirsInput, Os};

#[test]
fn every_command_is_implemented() {
    let d = tempfile::tempdir().unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let i = DirsInput {
        home: Some(d.path().join("home")),
        ..DirsInput::default()
    };
    let dirs = AppDirs::compute(Os::current(), &i).unwrap();
    let host = Arc::new(QuietHost::default());
    let app = App::new(dirs, "2.0.0", false, options(&Arc::default(), &rt, http(true)), services(&host)).unwrap();
    let roles: Value = serde_json::from_str(include_str!("../../trm-remote/command-roles.json")).unwrap();
    let names: Vec<&String> = roles.as_object().unwrap().keys().collect();
    assert!(names.len() > 150, "{}", names.len());
    let mut missing = vec![];
    for n in names {
        // Diese drei Gruppen brauchen ein Fenster (`trm-desktop`).
        if ["window.", "popup.", "tray."].iter().any(|p| n.starts_with(p)) {
            continue;
        }
        for a in [Value::Null, json!("gibt-es-nicht"), json!({ "id": "gibt-es-nicht" })] {
            if app
                .handle(n, a)
                .is_err_and(|e| e.error.contains("nur im Programmfenster") || e.error.contains("Unbekannter Befehl"))
            {
                missing.push(n);
                break;
            }
        }
    }
    assert!(missing.is_empty(), "fehlt: {missing:?}");
    app.shutdown(false);
}
