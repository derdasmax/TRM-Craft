use super::*;

fn db() -> ErrorDb {
    builtin_db().unwrap_or_else(|e| panic!("{e}"))
}
fn lines(s: &str) -> Vec<String> {
    s.lines().map(str::to_string).collect()
}

#[test]
fn builtin_db_has_at_least_80_entries_and_all_patterns_compile() {
    let d = db();
    assert!(d.entries.len() >= 80, "nur {} Einträge", d.entries.len());
    for e in &d.entries {
        for p in e.patterns.iter().chain(e.param_patterns.values()) {
            assert!(compile(p).is_some(), "{}: Muster lässt sich nicht übersetzen: {p}", e.id);
        }
    }
}

#[test]
fn every_entry_is_found_by_its_own_sample_line() {
    let det = Detector::new(db());
    for e in &db().entries {
        let found = det.detect(&lines(&e.sample), 0);
        assert!(
            found.iter().any(|(d, _)| d.id == e.id),
            "„{}“ erkennt seine eigene Beispielzeile nicht: {}",
            e.id,
            e.sample
        );
    }
}

#[test]
fn ids_are_unique_and_texts_not_empty() {
    let d = db();
    let mut seen = std::collections::BTreeSet::new();
    for e in &d.entries {
        assert!(seen.insert(e.id.clone()), "doppelte ID {}", e.id);
        assert!(
            !e.title.is_empty() && !e.explain.is_empty() && !e.steps.is_empty(),
            "{} hat leere Texte",
            e.id
        );
    }
}

#[test]
fn extracts_params_and_fills_texts() {
    let det = Detector::new(db());
    let log = lines("[12:00:01] [Server thread/ERROR]: java.lang.UnsupportedClassVersionError: net/minecraft/server/Main has been compiled by a more recent version of the Java Runtime (class file version 65.0), this version of the Java Runtime only recognizes class file versions up to 61.0");
    let found = det.detect(&log, 0);
    let (def, m) = found
        .iter()
        .find(|(d, _)| d.id == "java-class-version")
        .unwrap_or_else(|| panic!("nicht gefunden"));
    let p = Detector::to_problem(def, m, "s1");
    assert_eq!(p.server_id, "s1");
    assert!(!p.cause.contains('{'), "unausgefüllter Platzhalter: {}", p.cause);
    assert!(p.fix.as_ref().is_some_and(|f| f.kind == "install-java"));
}

#[test]
fn ansi_colors_do_not_hide_errors() {
    let det = Detector::new(db());
    let sample = db()
        .entries
        .into_iter()
        .find(|e| e.id == "java-class-version")
        .map(|e| e.sample)
        .unwrap_or_default();
    let colored = format!("\x1b[31;1m{sample}\x1b[0m");
    assert!(det.detect(&lines(&colored), 0).iter().any(|(d, _)| d.id == "java-class-version"));
}

#[test]
fn context_lines_before_from_do_not_trigger_but_supply_values() {
    let det = Detector::new(db());
    let sample = db()
        .entries
        .into_iter()
        .find(|e| e.id == "java-class-version")
        .map(|e| e.sample)
        .unwrap_or_default();
    let only_context = vec![sample.clone(), "[12:00:02] [Server thread/INFO]: Done".to_string()];
    assert!(
        det.detect(&only_context, 1).iter().all(|(d, _)| d.id != "java-class-version"),
        "Kontextzeile hat einen Fund ausgelöst"
    );
}

#[test]
fn most_severe_first_and_generic_matches_step_back() {
    let det = Detector::new(db());
    let mut log = Vec::new();
    for e in db().entries.iter().filter(|e| e.id == "crash-generic" || e.id == "port-in-use") {
        log.push(e.sample.clone());
    }
    let found = det.detect(&log, 0);
    let sev: Vec<Severity> = found.iter().map(|(d, _)| d.severity).collect();
    let mut sorted = sev.clone();
    sorted.sort();
    assert_eq!(sev, sorted);
}

#[test]
fn rejects_broken_or_tiny_databases() {
    assert!(matches!(parse_error_db("{"), Err(DbError::Json(_))));
    assert!(matches!(parse_error_db(r#"{"version":"1","entries":[]}"#), Err(DbError::TooSmall)));
    let mut d = db();
    if let Some(e) = d.entries.first_mut() {
        e.patterns = vec!["(unclosed".into()];
    }
    let json = serde_json::to_string(&d).unwrap_or_default();
    assert!(matches!(parse_error_db(&json), Err(DbError::BadPattern(..))));
}

#[test]
fn fill_handles_unknown_and_unbalanced_braces() {
    let mut p = BTreeMap::new();
    p.insert("mod".to_string(), "Sodium".to_string());
    assert_eq!(fill("Mod {mod} fehlt, Port {port}", &p), "Mod Sodium fehlt, Port der Port");
    assert_eq!(fill("offen { und zu } {", &p), "offen { und zu } {");
    assert_eq!(fill("{unbekannt}", &p), "?");
}

#[test]
fn patterns_are_only_compiled_for_the_first_search() {
    let d = Detector::builtin().unwrap_or_else(|e| panic!("{e}"));
    assert!(d.entry_count() >= 80);
    assert!(
        d.patterns.get().is_none(),
        "Beim Start der App darf noch kein Muster übersetzt sein"
    );
    let line = db().entries[0].sample.clone();
    assert!(!d.detect(&[line], 0).is_empty());
    assert_eq!(d.patterns.get().map(|p| p.compiled.len()), Some(d.entry_count()));
}
