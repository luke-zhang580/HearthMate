//! Opt-in, read-only real-log capture for H160. Outputs only below HM_H160_EXPORT_DIR.
use hm_contract::types::AppState;
use hm_core::{
    log::{decks::DecksLogParser, power::PowerLogParser, time::LocalOffset},
    tracker::Tracker,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::io::Write;
use std::sync::{
    atomic::{AtomicI64, Ordering},
    Arc, Mutex,
};

fn stamp(line: &str) -> Option<i64> {
    let text = line.split_whitespace().nth(1)?;
    let mut p = text.split(':');
    let h: i64 = p.next()?.parse().ok()?;
    let m: i64 = p.next()?.parse().ok()?;
    let s = p.next()?;
    let (sec, frac) = s.split_once('.')?;
    let ms: i64 = format!("{frac:0<3}").get(..3)?.parse().ok()?;
    Some((h * 3600 + m * 60 + sec.parse::<i64>().ok()?) * 1000 + ms)
}
fn event_ids(v: &Value, out: &mut BTreeSet<i64>) {
    match v {
        Value::Object(m) => {
            for (k, v) in m {
                if k == "entityId" {
                    if let Some(n) = v.as_i64().filter(|n| *n > 0) {
                        out.insert(n);
                    }
                }
                event_ids(v, out);
            }
        }
        Value::Array(a) => {
            for v in a {
                event_ids(v, out)
            }
        }
        _ => {}
    }
}
fn target_ids(state: &AppState) -> Vec<(&'static str, i64)> {
    let mut ids = Vec::new();
    for c in &state.opp.hand {
        ids.push(("opp.hand", c.entity_id));
    }
    if let Some(b) = &state.board {
        for c in b.mine.iter().chain(&b.opp) {
            ids.push(("board", c.entity_id));
        }
    }
    if let Some(d) = &state.discover {
        for c in &d.cards {
            ids.push(("discover", c.entity_id));
        }
    }
    ids
}
#[test]
#[ignore = "explicit H160 export; no golden blessing"]
fn export_real_windows() {
    assert!(std::env::var_os("HM_GOLDEN_BLESS").is_none());
    let out =
        std::path::PathBuf::from(std::env::var_os("HM_H160_EXPORT_DIR").expect("export directory"));
    std::fs::create_dir_all(&out).unwrap();
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let capture: Value = serde_json::from_slice(
        &std::fs::read(repo.join("crates/hm-ui/fixtures/overlay-replay.capture.json")).unwrap(),
    )
    .unwrap();
    let receipt: Value = serde_json::from_slice(
        &std::fs::read(
            std::env::var_os("HM_H160_INPUT_RECEIPT").expect("run verified input wrapper"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(receipt["captureInput"], capture);
    for config in capture["cases"].as_array().unwrap() {
        let case = config["case"].as_str().unwrap();
        let limit = config["source"]["lineLimit"]
            .as_u64()
            .map_or(usize::MAX, |n| n as usize);
        let dir = hm_golden::require_golden().join("power").join(case);
        let text = hm_golden::read_case_text(&dir, "input.log").unwrap();
        let lines: Vec<&str> = hm_golden::split_log(&text)
            .into_iter()
            .take(limit)
            .collect();
        let first = lines.iter().find_map(|l| stamp(l)).unwrap();
        let last = lines.iter().rev().find_map(|l| stamp(l)).unwrap();
        assert!(last >= first, "these source slices must not cross midnight");
        // Historical capture uses absolute 400 ms log buckets and their ending clock.
        // Both source slices reproduce the old first turn/match timestamps exactly.
        let end = capture["clock"]["captureEndMs"].as_i64().unwrap();
        assert_eq!(capture["clock"]["windowMs"], 400);
        let offset = config["clock"]["localOffsetMinutes"].as_i64().unwrap() as i32;
        let first_bucket_start = (first / 400) * 400;
        let clock = Arc::new(AtomicI64::new(end - (last - first)));
        let now = Arc::clone(&clock);
        let parser = Arc::new(Mutex::new(PowerLogParser::new()));
        let reset = Arc::clone(&parser);
        let rules = hm_golden::shared_rules();
        let mut tracker = Tracker::new(Box::new(hm_golden::cards_fixture::replay_production_db()))
            .with_now(Box::new(move || now.load(Ordering::Relaxed)))
            .with_local_offset(LocalOffset::fixed(offset))
            .with_rules(Box::new(rules.as_ref().clone()))
            .with_bg(Box::new(hm_core::bg::BgOps::new()))
            .with_decks(Box::new(DecksLogParser::new()))
            .with_power_reset(Box::new(move || reset.lock().unwrap().reset()));
        if dir.join("decks.log").exists() {
            tracker.feed_decks(hm_golden::split_log(
                &hm_golden::read_case_text(&dir, "decks.log").unwrap(),
            ));
        }
        let mut frames = std::fs::File::create(out.join(format!("{case}-tracker.ndjson"))).unwrap();
        let mut events_out =
            std::fs::File::create(out.join(format!("{case}-events.ndjson"))).unwrap();
        let mut seen = BTreeSet::new();
        let mut pos = 0;
        let mut previous: Option<Value> = None;
        let mut changed = 0;
        let mut window = 0;
        let mut event_index = 0;
        while pos < lines.len() {
            let lo = pos;
            let boundary = first_bucket_start + (window + 1) * 400;
            while pos < lines.len() && stamp(lines[pos]).is_none_or(|t| t < boundary) {
                pos += 1;
            }
            window += 1;
            if pos == lo {
                continue;
            }
            let at = stamp(lines[pos - 1]).unwrap_or(boundary);
            clock.store(end - (last - boundary), Ordering::Relaxed);
            let event_start = event_index;
            let mut events = Vec::new();
            {
                let mut p = parser.lock().unwrap();
                for (i, line) in lines[lo..pos].iter().enumerate() {
                    let start = events.len();
                    p.handle_line_into(line, &mut events);
                    for event in &events[start..] {
                        let value = serde_json::to_value(event).unwrap();
                        event_ids(&value, &mut seen);
                        writeln!(events_out,"{}",json!({"index":event_index,"sourceLine":lo+i+1,"window":window-1,"event":value})).unwrap();
                        event_index += 1;
                    }
                }
            }
            tracker.feed_power_events(&events, false, true);
            let state = AppState {
                game: tracker.game_vm(),
                deck: tracker.deck_vm(),
                opp: tracker.opp_vm(),
                secrets: tracker.secrets_vm(),
                grave: tracker.grave_vm(),
                board: tracker.board_vm(),
                counters: tracker.counters_vm(),
                effects: tracker.effects_vm(),
                discover: tracker.discover_vm(),
                bg: tracker.bg_vm(),
                bg_pool: tracker.bg_pool_vm(),
                ..AppState::default()
            };
            let identities = target_ids(&state);
            for (kind, id) in &identities {
                assert!(
                    *id > 0 && seen.contains(id),
                    "{case} {kind} {id} has no observed event provenance"
                );
            }
            let value = serde_json::to_value(&state).unwrap();
            let differs = previous.as_ref() != Some(&value);
            if differs {
                changed += 1;
                previous = Some(value.clone());
            }
            let gap = tracker.history_gap().map(|g| json!({"turn":g.turn}));
            writeln!(frames,"{}",json!({"case":case,"window":window-1,"sourceLines":[lo+1,pos],"sourceEventRange":[event_start,event_index],"clockMs":clock.load(Ordering::Relaxed),"logTimeMs":at,"bucketEndLogMs":boundary,"captureEndMs":end,"localOffsetMinutes":offset,"changed":differs,"identities":identities,"spellResultsLost":[tracker.spell_results_lost(true),tracker.spell_results_lost(false)],"historyGap":gap,"unknownCounters":tracker.unknown_counters(),"state":value})).unwrap();
        }
        println!("H160 {case}: {} source lines, {window} windows, {changed} changed snapshots, {event_index} events",lines.len());
    }
}
