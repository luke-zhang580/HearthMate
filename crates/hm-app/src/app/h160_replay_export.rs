// Included only inside app::tests. No production API or behavior changes.
#[test]
#[ignore = "explicit H160 host export; writes only its export directory"]
fn h160_export_host_windows() {
    use std::io::Write;
    let out =
        std::path::PathBuf::from(std::env::var_os("HM_H160_EXPORT_DIR").expect("export path"));
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let capture: serde_json::Value = serde_json::from_slice(
        &std::fs::read(root.join("crates/hm-ui/fixtures/overlay-replay.capture.json")).unwrap(),
    )
    .unwrap();
    let receipt: serde_json::Value = serde_json::from_slice(
        &std::fs::read(
            std::env::var_os("HM_H160_INPUT_RECEIPT").expect("run verified input wrapper"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(receipt["captureInput"], capture);
    let cards: serde_json::Value =
        serde_json::from_slice(&std::fs::read(out.join("cards-snapshot.json")).unwrap()).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let mut db = hm_data::cards::CardsDb::new(
        tmp.path().join("cards"),
        hm_data::cards::db::CardsDbOptions::default(),
    );
    db.load_from_array_with_build(
        serde_json::from_value(cards["cards"].clone()).unwrap(),
        cards["build"].as_i64(),
    );
    let db = std::sync::Arc::new(db);
    for config in capture["cases"].as_array().unwrap() {
        let case = config["case"].as_str().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut c = ctx(dir.path());
        c.hs_process_running = true;
        let mut accepted = serde_json::Map::new();
        let mut omitted = Vec::new();
        for (k, v) in config["settings"].as_object().unwrap() {
            if c.settings.get(k).is_some() {
                accepted.insert(k.clone(), v.clone());
            } else {
                omitted.push(k.clone());
            }
        }
        c.settings.set(&accepted).unwrap();
        c.i18n.load(
            &root.join("locales"),
            capture["host"]["language"].as_str().unwrap(),
        );
        assert_eq!(c.i18n.lang(), "zh-CN");
        let data = DataPlane::default();
        let text = std::fs::read_to_string(out.join(format!("{case}-tracker.ndjson"))).unwrap();
        let mut file = std::fs::File::create(out.join(format!("{case}-host.ndjson"))).unwrap();
        for line in text.lines() {
            let mut capture: serde_json::Value = serde_json::from_str(line).unwrap();
            let snapshot = serde_json::from_value(capture["state"].take()).unwrap();
            let gap = if capture["historyGap"].is_object() {
                Some(hm_core::counters::badges::HistoryGap {
                    turn: capture["historyGap"]["turn"].as_i64(),
                })
            } else {
                None
            };
            let engine = super::EngineFrameInput {
                snapshot,
                cards: Some(std::sync::Arc::clone(&db)),
                hs: super::EngineHsInput {
                    scene: Some("GAMEPLAY".into()),
                    ..Default::default()
                },
                spell_results_lost: serde_json::from_value(capture["spellResultsLost"].clone())
                    .unwrap(),
                history_gap: gap,
                unknown_counters: serde_json::from_value(capture["unknownCounters"].clone())
                    .unwrap(),
                ..Default::default()
            };
            let seq = 100 + capture["window"].as_i64().unwrap();
            let frame = build_frame_with(&mut c, engine, seq, &data).to_state_map();
            capture["state"] = serde_json::Value::Object(frame);
            capture["settingsOmittedRetiredKeys"] = serde_json::to_value(&omitted).unwrap();
            writeln!(file, "{capture}").unwrap();
        }
        println!(
            "H160 host {case}: {} real compose_frame captures; retired setting keys {omitted:?}",
            text.lines().count()
        );
    }
}
