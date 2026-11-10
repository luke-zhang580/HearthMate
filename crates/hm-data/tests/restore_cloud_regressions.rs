use hm_core::cards_db::AssembleMode;
use hm_data::cards::assemble_pools::{AssemblePools, POOL_FILES};
use hm_data::clock::Clock;
use hm_data::cloud::service::{CloudStatsOptions, CloudStatsService};
use hm_data::decklib::{DeckLibrary, DeckPatch};
use hm_data::fs::backup::{backup_copy_user_data_files, publish_backup, BACKUP_USER_DATA_FILES};
use hm_data::fs::restore::{apply_pending_restore, prepare_restore, stage_restore, RestoreOutcome};
use hm_data::matches::pending::PendingMatchSpill;
use hm_data::matches::sanitize_match_record;
use hm_data::matches::store::{MatchStore, MatchStoreOptions};
use hm_data::net::http_client::HttpResponse;
use hm_data::net::{HttpClient, HttpError, HttpRequest, StubHttpClient};
use hm_data::restore_checks::body_checkers;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const TS: i64 = 1_794_009_600_000;
const CLOCK: Clock = Clock::Fixed(TS);

fn package(root: &Path, from: &Path, names: &[&str]) -> PathBuf {
    publish_backup(
        root,
        from,
        "0.10.0",
        "2026-11-06T12:00:00.000Z",
        TS,
        "",
        &[],
        |stage| backup_copy_user_data_files(names, from, stage),
    )
    .expect("publish fixture backup")
    .0
}

fn restore(pack: &Path, target: &Path) -> Value {
    let pending = prepare_restore(&BACKUP_USER_DATA_FILES, pack, target, &body_checkers())
        .expect("verify fixture backup")
        .expect("fixture backup has restorable files");
    let preview = serde_json::to_value(pending.preview()).expect("serialize restore preview");
    stage_restore(pending).expect("stage fixture restore");
    let RestoreOutcome::Applied {
        files,
        displaced,
        previous_dir,
    } = apply_pending_restore(target).expect("apply staged fixture restore")
    else {
        panic!("restore did not apply");
    };
    json!({"preview": preview, "files": files, "displaced": displaced, "previous_dir": previous_dir})
}

fn match_record(i: i64) -> Value {
    json!({
        "ts": TS + i * 60_000,
        "result": "WON",
        "gameType": "GT_RANKED",
        "myClass": "MAGE",
        "oppClass": "DRUID",
        "formatType": "FT_STANDARD",
        "sourceKey": format!("audit:{i}"),
    })
}

#[test]
fn early_match_backup_restored_after_snapshot_is_created() {
    let root = tempfile::tempdir().unwrap();
    let user = root.path().join("user");
    let control = root.path().join("fresh-user");
    let backups = root.path().join("backups");
    std::fs::create_dir(&user).unwrap();
    std::fs::create_dir(&control).unwrap();
    let file = user.join("matches.json");
    let mut store = MatchStore::open(&file, MatchStoreOptions::default());
    assert!(store.append_unique(&match_record(0)).unwrap());
    assert!(!file.exists());
    assert!(user.join("matches.json.wal").is_file());
    let backup = package(&backups, &user, &["matches.json", "matches.json.wal"]);
    assert!(!backup.join("matches.json").exists());
    for i in 1..105 {
        assert!(store.append_unique(&match_record(i)).unwrap());
    }
    assert!(
        file.exists(),
        "production checkpoint has created a snapshot"
    );
    assert_eq!(store.len(), 105);
    drop(store);
    restore(&backup, &control);
    assert_eq!(
        MatchStore::open(&control.join("matches.json"), MatchStoreOptions::default()).len(),
        1
    );
    let receipt = restore(&backup, &user);
    let after = MatchStore::open(&file, MatchStoreOptions::default()).len();
    println!(
        "MATCH_WAL_ONLY {}",
        json!({"expected": 1, "actual": after, "receipt": receipt})
    );
    assert_eq!(receipt["preview"]["displaced"], json!(["matches.json"]));
    let previous = Path::new(receipt["previous_dir"].as_str().unwrap());
    assert_eq!(
        MatchStore::open(&previous.join("matches.json"), MatchStoreOptions::default()).len(),
        105
    );
    assert_eq!(
        after, 1,
        "the selected backup predates the current snapshot"
    );
}

#[test]
fn early_deck_backup_restored_after_snapshot_is_created() {
    let root = tempfile::tempdir().unwrap();
    let user = root.path().join("user");
    let control = root.path().join("fresh-user");
    std::fs::create_dir(&user).unwrap();
    std::fs::create_dir(&control).unwrap();
    let file = user.join("decks.json");
    let patch = |name: &str| DeckPatch {
        name: Some(name.to_owned()),
        code: Some("AAEB".to_owned()),
        ..DeckPatch::default()
    };
    let mut store = DeckLibrary::open(&file, CLOCK);
    store.save(&patch("Early deck")).unwrap();
    assert!(!file.exists());
    let backup = package(
        &root.path().join("backups"),
        &user,
        &["decks.json", "decks.json.wal"],
    );
    assert!(!backup.join("decks.json").exists());
    store.save(&patch("Newer deck")).unwrap();
    store.compact();
    assert!(file.exists());
    drop(store);
    restore(&backup, &control);
    assert_eq!(
        DeckLibrary::open(&control.join("decks.json"), CLOCK).len(),
        1
    );
    let receipt = restore(&backup, &user);
    let names: Vec<_> = DeckLibrary::open(&file, CLOCK)
        .list()
        .into_iter()
        .map(|d| d.name)
        .collect();
    println!(
        "DECK_WAL_ONLY {}",
        json!({"expected": ["Early deck"], "actual": names, "receipt": receipt})
    );
    assert_eq!(receipt["preview"]["displaced"], json!(["decks.json"]));
    let previous = Path::new(receipt["previous_dir"].as_str().unwrap());
    assert_eq!(
        DeckLibrary::open(&previous.join("decks.json"), CLOCK).len(),
        2
    );
    assert_eq!(names, ["Early deck"]);
}

#[test]
fn impossible_cloud_cutoff_does_not_pin_out_later_valid_updates() {
    let mut pools = AssemblePools::default();
    let mode = AssembleMode::Constructed;
    let update = |through: &str, id: &str| {
        json!({
            "countedThrough": through, "cards": {"BE_004": {"bases": {(id): 1}}}
        })
    };
    assert!(pools.apply_cloud_file("constructed", &update("2026-11-07 00:50:30", "ORIGINAL")));
    for cutoff in [
        "2026-19-99 27:99:99",
        "2026-11-31 03:00:00",
        "2026-02-29 03:00:00",
        "2026-11-09 24:00:00",
        "2026-11-09 03:60:00",
        "2026-11-09 03:00:60",
    ] {
        assert!(
            !pools.apply_cloud_file("constructed", &update(cutoff, "INVALID")),
            "{cutoff}"
        );
    }
    assert!(hm_data::cards::assemble_pools::is_counted_through(
        "2024-02-29 23:59:59"
    ));
    let valid_applied =
        pools.apply_cloud_file("constructed", &update("2026-11-09 00:50:30", "CORRECTED"));
    let pool = pools.pool("BE_004", mode, None).unwrap();
    println!(
        "IMPOSSIBLE_CUTOFF {}",
        json!({
            "valid_applied": valid_applied,
            "members": pool.bases
        })
    );
    assert!(valid_applied);
}

#[test]
fn stale_valid_cloud_response_does_not_roll_back_data_after_restart() {
    let root = tempfile::tempdir().unwrap();
    let options = |now| CloudStatsOptions {
        enabled: true,
        clock: Clock::Fixed(now),
        ..CloudStatsOptions::default()
    };
    let mode = AssembleMode::Constructed;
    let url = POOL_FILES[0].1;
    let http = StubHttpClient::new();
    let newer =
        json!({"countedThrough": "2026-11-09 03:00:00", "cards": {"BE_004":{"bases":{"NEWER":1}}}});
    let older =
        json!({"countedThrough": "2026-11-08 03:00:00", "cards": {"BE_004":{"bases":{"OLDER":1}}}});
    let mut running = AssemblePools::default();
    http.route_json(url, &newer);
    let mut svc = CloudStatsService::new(root.path(), options(TS));
    assert!(running.apply_cloud_file(
        "constructed",
        &svc.assemble_card_pools(&http, "constructed").unwrap()
    ));
    let cache = root.path().join("assemble-card-pools-constructed.json");
    let before = std::fs::read(&cache).unwrap();
    let later = TS + 24 * 60 * 60 * 1000;
    http.route_json(url, &older);
    let mut refresh = CloudStatsService::new(root.path(), options(later));
    let incoming = refresh.assemble_card_pools(&http, "constructed").unwrap();
    assert!(!running.apply_cloud_file("constructed", &incoming));
    assert!(running
        .pool("BE_004", mode, None)
        .unwrap()
        .bases
        .contains_key("NEWER"));
    let cache_changed = before != std::fs::read(&cache).unwrap();
    assert!(
        !cache_changed,
        "older observations must not replace the envelope"
    );
    http.route_json(url, &json!({"countedThrough":"2026-11-09 03:00:00","cards":{"BE_004":{"bases":{"SAME_CUTOFF":1}}}}));
    assert_eq!(
        refresh.assemble_card_pools(&http, "constructed"),
        Some(newer.clone())
    );
    assert_eq!(std::fs::read(&cache).unwrap(), before);
    http.route_json(
        url,
        &json!({"countedThrough":"2026-19-99 27:99:99","cards":{"BE_004":{"bases":{"INVALID":1}}}}),
    );
    assert_eq!(
        refresh.assemble_card_pools(&http, "constructed"),
        Some(newer.clone())
    );
    assert_eq!(std::fs::read(&cache).unwrap(), before);
    http.route_status(url, 503);
    let mut restarted = CloudStatsService::new(root.path(), options(later + 1));
    let cached = restarted.assemble_card_pools(&http, "constructed").unwrap();
    let mut cold = AssemblePools::from_snapshot(&json!({"version":1,"modes":{
        "constructed":{"countedThrough":"2026-11-07 03:00:00","cards":{"BE_004":{"bases":{"BUNDLED":1}}}}
    }}));
    assert!(cold.apply_cloud_file("constructed", &cached));
    let after_restart = &cold.pool("BE_004", mode, None).unwrap().bases;
    println!(
        "STALE_CLOUD_DISK {}",
        json!({
            "cache_changed": cache_changed, "restarted_cutoff": cached["countedThrough"],
            "network_calls": http.call_count(url), "candidates_after_restart": after_restart
        })
    );
    assert!(
        after_restart.contains_key("NEWER"),
        "restart must preserve the newest good observations"
    );
    let newest =
        json!({"countedThrough":"2026-11-10 03:00:00","cards":{"BE_004":{"bases":{"NEWEST":1}}}});
    http.route_json(url, &newest);
    assert_eq!(
        restarted.assemble_card_pools(&http, "constructed"),
        Some(newest)
    );
    assert_ne!(std::fs::read(&cache).unwrap(), before);
}

#[test]
fn unchanged_cloud_body_refreshes_ttl_without_replacing_observations() {
    let root = tempfile::tempdir().unwrap();
    let options = |now| CloudStatsOptions {
        enabled: true,
        clock: Clock::Fixed(now),
        ..CloudStatsOptions::default()
    };
    let url = POOL_FILES[0].1;
    let http = StubHttpClient::new();
    let body =
        json!({"countedThrough":"2026-11-09 03:00:00","cards":{"BE_004":{"bases":{"NEWER":1}}}});
    http.route_json(url, &body);
    let fetch = |now| {
        CloudStatsService::new(root.path(), options(now)).assemble_card_pools(&http, "constructed")
    };
    assert_eq!(fetch(TS), Some(body.clone()));
    let cache = root.path().join("assemble-card-pools-constructed.json");
    let before: Value = serde_json::from_slice(&std::fs::read(&cache).unwrap()).unwrap();
    let later = TS + 24 * 60 * 60 * 1000;
    assert_eq!(fetch(later), Some(body.clone()));
    let after: Value = serde_json::from_slice(&std::fs::read(&cache).unwrap()).unwrap();
    assert_eq!(after["data"], before["data"]);
    assert_eq!(after["fetchedAt"].as_f64(), Some(later as f64));
    http.route_status(url, 503);
    assert_eq!(fetch(later + 1), Some(body));
    assert_eq!(http.call_count(url), 2, "still within the refreshed TTL");
}

#[test]
fn slower_older_cloud_response_cannot_overwrite_a_faster_newer_one() {
    use std::sync::{mpsc, Mutex};
    use std::time::Duration;

    #[derive(Debug)]
    struct Delayed {
        entered: mpsc::Sender<()>,
        release: Mutex<mpsc::Receiver<()>>,
        payload: Value,
    }

    impl HttpClient for Delayed {
        fn fetch_response_limited_with_progress(
            &self,
            _: &HttpRequest,
            _: &mut dyn FnMut(u64, Option<u64>),
        ) -> Result<HttpResponse, HttpError> {
            self.entered.send(()).expect("signal the older request");
            self.release
                .lock()
                .expect("lock the response gate")
                .recv_timeout(Duration::from_secs(10))
                .expect("release the response after the newer cache write");
            Ok(HttpResponse::ok(
                serde_json::to_vec(&self.payload).expect("serialize the fixture response"),
            ))
        }
    }

    let root = tempfile::tempdir().unwrap();
    let options = CloudStatsOptions {
        enabled: true,
        clock: CLOCK,
        ..CloudStatsOptions::default()
    };
    let (entered, wait_for_request) = mpsc::channel();
    let (release, wait_for_release) = mpsc::channel();
    let slow = Delayed {
        entered,
        release: Mutex::new(wait_for_release),
        payload: json!({"countedThrough":"2026-11-08 03:00:00","cards":{"BE_004":{"bases":{"OLD":1}}}}),
    };
    let newer =
        json!({"countedThrough":"2026-11-09 03:00:00","cards":{"BE_004":{"bases":{"NEW":1}}}});
    let fast = StubHttpClient::new();
    fast.route_json(POOL_FILES[0].1, &newer);
    let mut first = CloudStatsService::new(root.path(), options.clone());
    let mut second = CloudStatsService::new(root.path(), options);
    let cache = root.path().join("assemble-card-pools-constructed.json");
    let (fast_result, slow_result, fast_bytes) = std::thread::scope(|scope| {
        let pending = scope.spawn(|| first.assemble_card_pools(&slow, "constructed"));
        wait_for_request
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        let fast_result = second.assemble_card_pools(&fast, "constructed");
        let fast_bytes = std::fs::read(&cache);
        release.send(()).unwrap();
        (fast_result, pending.join().unwrap(), fast_bytes)
    });
    assert_eq!(fast_result, Some(newer.clone()));
    assert_eq!(slow_result, Some(newer));
    assert_eq!(std::fs::read(&cache).unwrap(), fast_bytes.unwrap());
}

#[test]
fn pending_with_unreadable_rows_is_rejected_before_swap_and_existing_bytes_survive() {
    let root = tempfile::tempdir().unwrap();
    let from = root.path().join("source");
    let user = root.path().join("user");
    std::fs::create_dir(&from).unwrap();
    std::fs::create_dir(&user).unwrap();
    let good = sanitize_match_record(&match_record(0)).unwrap();
    let mut bad = serde_json::to_value(&good).unwrap();
    bad["durationSec"] = json!("invalid");
    let live = user.join("pending-matches.json");
    for (raw, loaded) in [
        (
            json!({"v":1,"pending":[{"record":good},{"record":bad}],"failed":[]}),
            1,
        ),
        (json!({"v":1,"pending":[{"record":bad}],"failed":[]}), 0),
        (json!({"v":1,"pending":[{"record":good}],"failed":{}}), 1),
    ] {
        let bytes = serde_json::to_vec(&raw).unwrap();
        std::fs::write(from.join("pending-matches.json"), &bytes).unwrap();
        std::fs::write(&live, &bytes).unwrap();
        let backup_root = tempfile::tempdir().unwrap();
        let backup = package(backup_root.path(), &from, &["pending-matches.json"]);
        assert!(matches!(
            prepare_restore(&BACKUP_USER_DATA_FILES, &backup, &user, &body_checkers()),
            Err(hm_data::fs::FsError::BackupInvalid(_))
        ));
        let mut spill = PendingMatchSpill::new(&live, CLOCK);
        let read = spill.read();
        assert_eq!(read.pending.len(), loaded);
        assert!(read.error.is_some() && spill.write_blocked());
        assert!(spill.write(&[], &[]).is_some());
        assert_eq!(std::fs::read(&live).unwrap(), bytes);
    }
}

#[test]
fn checkpoint_and_legacy_delta_without_snapshot_leave_the_live_base_in_place() {
    let root = tempfile::tempdir().unwrap();
    let from = root.path().join("source");
    let user = root.path().join("user");
    std::fs::create_dir(&from).unwrap();
    std::fs::create_dir(&user).unwrap();
    let live = user.join("matches.json");
    std::fs::write(&live, "[]").unwrap();
    let wal = from.join("matches.json.wal");
    std::fs::write(
        &wal,
        json!({"op":"checkpoint","snapshotHash":"0".repeat(64)}).to_string(),
    )
    .unwrap();
    let pack = package(
        &root.path().join("checkpoint"),
        &from,
        &["matches.json.wal"],
    );
    let check = |pack: &Path| {
        assert!(matches!(
            prepare_restore(&BACKUP_USER_DATA_FILES, pack, &user, &body_checkers()),
            Err(hm_data::fs::FsError::BackupInvalid(_))
        ));
        assert_eq!(std::fs::read_to_string(&live).unwrap(), "[]");
    };
    check(&pack);
    std::fs::write(
        &wal,
        json!({"op":"append","rec":match_record(1)}).to_string(),
    )
    .unwrap();
    let plain = package(&root.path().join("legacy"), &from, &["matches.json.wal"]);
    let legacy = plain.with_file_name(format!(
        "{}-pre-restore",
        plain.file_name().unwrap().to_str().unwrap()
    ));
    std::fs::rename(&plain, &legacy).unwrap();
    check(&legacy);
}

#[test]
fn pre_restore_wal_only_backup_remains_restorable_after_a_full_swap() {
    let root = tempfile::tempdir().unwrap();
    let user = root.path().join("user");
    let source = root.path().join("source");
    std::fs::create_dir(&user).unwrap();
    std::fs::create_dir(&source).unwrap();
    let live = user.join("matches.json");
    let mut store = MatchStore::open(&live, MatchStoreOptions::default());
    assert!(store.append_unique(&match_record(0)).unwrap());
    assert!(!live.exists());
    drop(store);
    std::fs::write(source.join("matches.json"), "[]").unwrap();
    let empty = package(&root.path().join("initial"), &source, &["matches.json"]);
    let receipt = restore(&empty, &user);
    let previous = Path::new(receipt["previous_dir"].as_str().unwrap());
    assert!(!previous.join("matches.json").exists());
    assert!(previous.join("matches.json.wal").is_file());
    restore(previous, &user);
    assert_eq!(
        MatchStore::open(&live, MatchStoreOptions::default()).len(),
        1
    );
}

#[test]
fn old_unverified_wal_marker_does_not_displace_an_existing_snapshot() {
    use hm_data::fs::restore::{RESTORE_MARKER_FILE, RESTORE_MARKER_VERSION, RESTORE_STAGING_DIR};
    let user = tempfile::tempdir().unwrap();
    let staging = user.path().join(RESTORE_STAGING_DIR);
    let live = user.path().join("matches.json");
    std::fs::create_dir(&staging).unwrap();
    std::fs::write(&live, "[]").unwrap();
    let wal = staging.join("matches.json.wal");
    std::fs::write(
        &wal,
        json!({"op":"append","rec":match_record(1)}).to_string(),
    )
    .unwrap();
    let marker = json!({"v":RESTORE_MARKER_VERSION,"phase":"staged","files":["matches.json.wal"],"displaced":[]});
    std::fs::write(user.path().join(RESTORE_MARKER_FILE), marker.to_string()).unwrap();
    assert!(matches!(
        apply_pending_restore(user.path()).unwrap(),
        RestoreOutcome::Deferred { .. }
    ));
    assert_eq!(std::fs::read_to_string(&live).unwrap(), "[]");
    assert!(wal.is_file());
    assert!(!user.path().join("matches.json.wal").exists());
}
