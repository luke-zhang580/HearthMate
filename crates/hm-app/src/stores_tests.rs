use super::{
    test_load_cards, test_stores, ArenaOfferInput, ConstructedInput, FirestoneRefreshOutcome,
    StorePaths, Stores,
};
use crate::stores::SettingsSnapshot;
use indexmap::IndexMap;

#[test]
fn invalid_manual_proxy_reports_failure_and_keeps_system_fallback() {
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    let mut settings = SettingsSnapshot {
        proxy_mode: "manual".to_string(),
        proxy_url: "http://".to_string(),
        ..SettingsSnapshot::default()
    };
    assert!(matches!(
        stores.apply_proxy(&settings),
        Err(super::ProxyApplyError::InvalidManualUrl)
    ));
    assert!(stores.http.read().system_sig.is_some());
    settings.proxy_url = "http://127.0.0.1:8080".to_string();
    assert!(stores.apply_proxy(&settings).is_ok());
    assert!(stores.http.read().system_sig.is_none());
}
use serde_json::json;
use std::sync::Arc;

fn open(dir: &std::path::Path) -> std::sync::Arc<Stores> {
    test_stores(dir)
}

fn record(ts: i64) -> serde_json::Value {
    json!({
        "ts": ts,
        "result": "WON",
        "gameType": "GT_RANKED",
        "myClass": "MAGE",
        "oppClass": "DRUID",
        "formatType": "FT_STANDARD",
        "sourceKey": format!("test:{ts}"),
    })
}

/// 写一份衍生关系文件（带必填的构筑事实）并把 mtime 钉到 `mtime_s`（epoch 秒）。
/// `entries` 条母卡各带一张衍生卡。
fn write_related(path: &std::path::Path, entries: usize, mtime_s: u64) {
    let mut children = serde_json::Map::new();
    let mut parents = serde_json::Map::new();
    let mut covered = Vec::new();
    for i in 0..entries {
        let parent = 1000 + i as i64;
        let kid = 2000 + i as i64;
        children.insert(parent.to_string(), json!([kid]));
        parents.insert(kid.to_string(), json!(parent));
        covered.extend([parent, kid]);
    }
    covered.sort_unstable();
    let construction = json!({
        "v": 1, "source": "test", "revision": "test", "covered": covered, "cards": {}
    });
    std::fs::create_dir_all(path.parent().expect("父目录")).expect("建目录");
    std::fs::write(
        path,
        serde_json::to_string(
            &json!({ "children": children, "parents": parents, "construction": construction }),
        )
        .expect("序列化"),
    )
    .expect("写关系");
    let when = std::time::UNIX_EPOCH + std::time::Duration::from_secs(mtime_s);
    std::fs::File::options()
        .write(true)
        .open(path)
        .and_then(|f| f.set_modified(when))
        .expect("设 mtime");
}

/// 衍生关系在全部合法候选里按 mtime 择优。旧实现「用户目录优先」：
/// 老用户缓存会永久遮蔽新版安装包里更新的内置快照。userData 根下的同名文件不是候选，再新也不读。
#[test]
fn related_picks_newest_candidate_over_stale_user_cache() {
    let dir = tempfile::tempdir().expect("临时目录");
    let user = dir.path().join("user");
    let bundled = dir.path().join("bundled");
    // 较旧的用户缓存（1 组，2020 年）vs 新装包的内置快照（3 组，2026 年）
    write_related(
        &user.join("cards").join("related-cards.json"),
        1,
        1_600_000_000,
    );
    write_related(&bundled.join("related-cards.json"), 3, 1_780_000_000);
    write_related(&user.join("related-cards.json"), 5, 1_790_000_000);
    let db = super::new_cards_db(
        &StorePaths::new(&user, &bundled),
        &Default::default(),
        &Default::default(),
    );
    assert_eq!(
        db.related_entry_count(),
        6,
        "更新的内置快照胜出，userData 根下的文件不读"
    );
}

/// 用户侧缓存路径为 `<userData>/cards/related-cards.json`；
/// 比内置新时照样胜出，刷新也写到这里。
#[test]
fn related_reads_ts_path_under_cards_and_saves_there() {
    let dir = tempfile::tempdir().expect("临时目录");
    let user = dir.path().join("user");
    let bundled = dir.path().join("bundled");
    write_related(&bundled.join("related-cards.json"), 3, 1_600_000_000);
    write_related(
        &user.join("cards").join("related-cards.json"),
        2,
        1_700_000_000,
    );
    let paths = StorePaths::new(&user, &bundled);
    let db = super::new_cards_db(&paths, &Default::default(), &Default::default());
    assert_eq!(db.related_entry_count(), 4, "较新的用户缓存胜出");
    assert_eq!(
        super::user_related_file(&paths),
        user.join("cards").join("related-cards.json")
    );
}

/// 运行期契约：生产的 `cardsDb`（每个来源都有值、正在下载）键集必须等于
/// 契约类型 `CardsDbVM` 的字段表（Rust 真源 `test_support::contract_fields`）——`downloadedBytes` /
/// `totalBytes` 就是这样漏掉的。
#[test]
fn cards_db_vm_covers_every_ts_field() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    s.with_cards_mut(|db| {
        db.status = hm_data::cards::db::CardsDbStatus::Downloading;
        db.error = Some(hm_contract::types::HostErrorVM {
            kind: hm_contract::types::ErrKind::Net,
            detail: "boom".to_string(),
        });
        db.source = Some(hm_data::cards::db::CardsDbSource::Bundled);
        db.build = Some(1);
        db.last_related_error = Some(hm_data::cards::db::RelatedErrorInfo {
            message: "x".to_string(),
            page: Some(1),
            attempts: Some(2),
        });
        db.firestone_version = Some("v1".to_string());
        db.latest_build = Some(1);
    });
    s.cards.with_db_for_test(Some((1024, Some(4096))), |_| ());
    // 游戏 build 高于卡库 build：gameBuild 也要在；试过一次追版本后给下次重试时刻
    s.note_game_build(Some(2));
    assert!(s.claim_cards_catchup(1_800_000_000_000));
    let vm = serde_json::to_value(s.cards_db_vm()).expect("序列化");
    let got: std::collections::BTreeSet<String> =
        vm.as_object().expect("对象").keys().cloned().collect();
    let want = crate::test_support::contract_fields::<hm_contract::types::CardsDbVM>();
    assert_eq!(
        got, want,
        "生产 cardsDb 与契约类型 CardsDbVM 的字段表不一致"
    );
    assert_eq!(vm["downloadedBytes"], json!(1024));
    assert_eq!(vm["totalBytes"], json!(4096));
}

/// 首启下载 20 MB 卡库时状态页要看得到字节进度——下载在途时 `cardsDb` 带
/// `downloadedBytes`（有总长再带 `totalBytes`），下载结束即撤掉；旧实现传空进度闭包，
/// `cards.downloadingBytes` / `cards.downloadingProgress` 两个文案永远不可达。
/// 强制刷新时闸门先拦下的是下载前补探 build 的那次请求，
/// 这时也必须已进入下载。
#[test]
fn card_download_progress_reaches_the_frame() {
    use crate::test_support::GatedHttp;
    use std::time::Duration;
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = open(dir.path());
    let (http, entered) = GatedHttp::failing();
    let loader = {
        let stores = std::sync::Arc::clone(&stores);
        let http = std::sync::Arc::clone(&http);
        std::thread::spawn(move || stores.load_cards(http.as_ref(), "enUS", true))
    };
    entered
        .recv_timeout(Duration::from_secs(10))
        .expect("下载请求没发出去");
    let vm = stores.cards_db_vm();
    assert_eq!(vm.status, hm_contract::types::CardsDbStatus::Downloading);
    assert_eq!(vm.downloaded_bytes, Some(0), "下载一开始就报 0 字节");
    assert_eq!(vm.total_bytes, None, "总长未知时不编一个");
    http.open();
    loader.join().expect("加载线程");
    let vm = stores.cards_db_vm();
    assert_eq!(vm.downloaded_bytes, None, "下载结束撤掉进度");
    assert_eq!(vm.total_bytes, None);
}

/// 闸门放行前被锁挡住的线程永远拿不到结果，所以门限只需吸收多路构建同跑时的调度延迟。
const UNBLOCKED_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);

/// 卡库下载期间（HTTP 桩卡在闸门上）另一线程不等闸门放行就读得到卡库状态，
/// 且看到的是 `downloading`。以前整段 `load` 在 `RwLock` 写锁里，读者要等满 8 s + 3×15 s。
/// 闸门先拦下的是下载前补探 build 的请求，这段出网同样算下载中。
#[test]
fn card_download_does_not_block_readers() {
    use crate::test_support::{within, GatedHttp};
    use std::time::Duration;
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = open(dir.path());
    let (http, entered) = GatedHttp::failing();
    let loader = {
        let stores = std::sync::Arc::clone(&stores);
        let http = std::sync::Arc::clone(&http);
        std::thread::spawn(move || stores.load_cards(http.as_ref(), "enUS", true))
    };
    entered
        .recv_timeout(Duration::from_secs(10))
        .expect("下载请求没发出去");
    let reader = std::sync::Arc::clone(&stores);
    let read = within(UNBLOCKED_WITHIN, move || reader.cards_db_vm().status);
    let busy = within(UNBLOCKED_WITHIN, {
        let reader = std::sync::Arc::clone(&stores);
        move || reader.with_cards(|db| db.count())
    });
    http.open();
    loader.join().expect("加载线程");
    let (status, _) = read.expect("下载期间读卡库状态被写锁挡住");
    assert_eq!(status, hm_contract::types::CardsDbStatus::Downloading);
    assert!(busy.is_some(), "下载期间查卡被挡住");
    // 下载失败且无缓存：落到 Error，读者随后看得到
    assert_ne!(
        stores.cards_db_vm().status,
        hm_contract::types::CardsDbStatus::Downloading
    );
}

/// 云刷新一轮在出网（HTTP 桩卡在闸门上）时，改云设置不等这一轮就返回；
/// 那一轮随后因代际变化整体作废，不把旧设置下的结果（这里是退避计数）写进新状态。
/// 以前 `sync_cloud_stats` 要在调用线程上 `with_cloud`，等满整轮（单端点 15 s × 8）。
#[test]
fn cloud_settings_change_does_not_wait_for_refresh_round() {
    use crate::test_support::{within, GatedHttp};
    use std::time::Duration;
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = open(dir.path());
    let (http, entered) = GatedHttp::failing();
    stores.set_http_for_test(http.clone());
    let on = SettingsSnapshot {
        cloud_stats_enabled: true,
        ..SettingsSnapshot::default()
    };
    stores.apply_cloud_settings(&on);
    let round = {
        let stores = std::sync::Arc::clone(&stores);
        std::thread::spawn(move || super::refresh_cloud_stats_blocking(&stores))
    };
    entered
        .recv_timeout(Duration::from_secs(10))
        .expect("云刷新没出网");
    let off = SettingsSnapshot::default();
    let applied = within(UNBLOCKED_WITHIN, {
        let stores = std::sync::Arc::clone(&stores);
        move || stores.apply_cloud_settings(&off)
    });
    http.open();
    let broadcast = round.join().expect("刷新线程");
    assert!(applied.is_some(), "云刷新出网期间改云设置被服务锁挡住");
    assert!(!broadcast, "代际已变的一轮不该提交");
    assert_eq!(
        stores.with_cloud_state(|s| s.retry.fail_count()),
        0,
        "作废的一轮把退避写进了新状态"
    );
    // 刷新按开工时生效的云设置取切片。
    let latest = SettingsSnapshot {
        cloud_stats_enabled: true,
        constructed_rank: "legend".into(),
        ..SettingsSnapshot::default()
    };
    stores.apply_cloud_settings(&latest);
    let keys = stores
        .cloud()
        .current_slice_cache_keys(hm_data::clock::Clock::System.now_ms());
    std::fs::create_dir_all(&stores.paths.cloud_cache).expect("缓存目录");
    std::fs::write(stores.paths.cloud_cache.join(format!("{}.json", keys[10])),
        json!({ "fetchedAt": hm_data::clock::system_now_ms(), "data": { "stats": { "QUEUED_CARD": { "wr": 60.0, "wrN": 500, "wrReliable": true } } } }).to_string())
        .expect("写当前切片缓存");
    assert!(super::refresh_cloud_stats_blocking(&stores));
    assert!(
        stores.with_cloud_state(|state| state.constructed_loaded),
        "当前代际抓的是当前切片"
    );
    assert!(stores
        .cloud()
        .current_slice_cache_keys(hm_data::clock::Clock::System.now_ms())[10]
        .contains("legend"));
}

/// 换卡组不取消其它云表，但旧局的构筑结果不能顶回新输入或补进 meta。
#[test]
fn cloud_round_keeps_global_tables_but_discards_replaced_deck_result() {
    use crate::test_support::GatedHttp;
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    let on = SettingsSnapshot {
        cloud_stats_enabled: true,
        ..SettingsSnapshot::default()
    };
    s.apply_cloud_settings(&on);
    let input = |id: &str| ConstructedInput {
        preferred_card_ids: vec![id.into()],
        format: "standard".into(),
        hero_class: "MAGE".into(),
        ..ConstructedInput::default()
    };
    s.schedule_constructed_refresh(input("OLD_CARD"), 1_000);
    let keys = s
        .cloud()
        .current_slice_cache_keys(hm_data::clock::Clock::System.now_ms());
    let fetched = hm_data::clock::system_now_ms() as f64 - 1_000.0;
    std::fs::create_dir_all(&s.paths.cloud_cache).expect("建缓存目录");
    for (name, data) in [
        (
            &keys[1],
            json!({ "heroStats": [{ "heroCardId": "BG_HERO_A", "averagePosition": 3.42, "dataPoints": 1000 }] }),
        ),
        (
            &keys[2],
            json!({ "stats": [{ "cardId": "ARENA_CARD", "stats": { "drawn": 1000, "drawnThenWin": 600 } }] }),
        ),
        (
            &keys[10],
            json!({ "stats": { "OLD_CARD": { "wr": 61.0, "wrN": 500, "wrReliable": true } }, "sourceUpdatedAt": 999.0 }),
        ),
    ] {
        std::fs::write(
            s.paths.cloud_cache.join(format!("{name}.json")),
            json!({ "fetchedAt": fetched, "data": data }).to_string(),
        )
        .expect("写缓存");
    }
    let old_class = s.claim_arena_class_fetch("MAGE").expect("旧职业补拉");
    let (http, entered) = GatedHttp::failing();
    s.set_http_for_test(http.clone());
    let round = {
        let s = Arc::clone(&s);
        std::thread::spawn(move || super::refresh_cloud_stats_blocking(&s))
    };
    entered
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("旧请求已出网");
    s.schedule_constructed_refresh(input("NEW_CARD"), 2_000);
    http.open();
    assert!(round.join().expect("刷新线程"), "全局战棋数据仍可提交");
    s.with_cloud_state(|state| {
        assert!(state.bg_heroes.is_some());
        assert!(!state.constructed_loaded);
        assert_eq!(state.constructed_deck_key, input("NEW_CARD").key());
    });
    let new_class = s
        .claim_arena_class_fetch("MAGE")
        .expect("全局表发布后可重新补拉同键");
    let table = || IndexMap::from([("ARENA_CARD".into(), super::ArenaCardCloudStat::default())]);
    assert!(!s.finish_arena_class_fetch(old_class, (Some(table()), Some(table())), 3_000));
    assert!(s.with_cloud_state(
        |st| st.arena_by_class_normal.is_empty() && st.arena_by_class_ug.is_empty()
    ));
    assert!(s.finish_arena_class_fetch(new_class, (Some(table()), Some(table())), 3_000));
    assert!(!s.with_meta(hm_data::meta::MetaStatsDb::has_external));
    assert!(s.constructed_refresh_due(2_500), "新输入的补刷仍在");
    assert!(super::refresh_cloud_stats_blocking(&s));
    assert!(
        s.with_cloud_state(|state| state.constructed_loaded),
        "当前请求的回落结果仍可用"
    );
}

/// 本地 meta 重载：关掉云统计时已合并的云端 meta 要退回纯本地。
#[test]
fn turning_cloud_off_restores_local_meta() {
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = open(dir.path());
    let mut map = indexmap::IndexMap::new();
    map.insert(
        "CS2_029".to_string(),
        hm_data::meta::MetaCardStats {
            wr: Some(55.0),
            wr_n: Some(1000.0),
            ..hm_data::meta::MetaCardStats::default()
        },
    );
    stores.cloud().test_merge_meta(&map);
    assert!(stores.with_meta(hm_data::meta::MetaStatsDb::has_external));
    let before = stores.meta_revision();
    stores.apply_cloud_settings(&SettingsSnapshot::default());
    assert!(
        !stores.with_meta(hm_data::meta::MetaStatsDb::has_external),
        "关云统计后云端 meta 还挂着"
    );
    assert!(
        stores.meta_revision() > before,
        "meta 版本号没抬，界面不会重算"
    );
    // 开关保持开着、只切段位也必须清掉上一切片，失败时不能继续展示旧切片统计。
    stores.cloud().test_merge_meta(&map);
    stores.apply_cloud_settings(&SettingsSnapshot {
        cloud_stats_enabled: true,
        constructed_rank: "legend".into(),
        ..SettingsSnapshot::default()
    });
    assert!(!stores.with_meta(hm_data::meta::MetaStatsDb::has_external));
}

/// 时钟回拨边界：陈旧回落所用缓存的 `fetchedAt` 在未来（时钟回拨）时，
/// 界面用的 `stats_stale_at` 夹到不晚于 now。
#[test]
fn stale_cache_time_shown_in_ui_is_not_in_the_future() {
    use crate::test_support::GatedHttp;
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = open(dir.path());
    let (http, _entered) = GatedHttp::failing();
    http.open();
    stores.set_http_for_test(http);
    let on = SettingsSnapshot {
        cloud_stats_enabled: true,
        ..SettingsSnapshot::default()
    };
    stores.apply_cloud_settings(&on);
    let name = stores
        .cloud()
        .current_slice_cache_keys(hm_data::clock::Clock::System.now_ms())[1]
        .clone();
    assert!(name.starts_with("bg-hero-stats-"), "{name}");
    let future = hm_data::clock::system_now_ms() as f64 + 24.0 * 3600.0 * 1000.0;
    std::fs::create_dir_all(&stores.paths().cloud_cache).expect("建目录");
    std::fs::write(
        stores.paths().cloud_cache.join(format!("{name}.json")),
        json!({
            "fetchedAt": future,
            "data": { "lastUpdated": 1_700_000_000, "heroStats": [
                { "heroCardId": "BG_HERO_A", "averagePosition": 3.42, "dataPoints": 1000 }
            ] }
        })
        .to_string(),
    )
    .expect("写缓存");
    assert!(super::refresh_cloud_stats_blocking(&stores));
    let now = hm_data::clock::system_now_ms() as f64;
    let stale = stores
        .with_cloud_state(|s| s.stats_stale_at)
        .expect("陈旧回落应记 stale_at");
    assert!(stale <= now, "stale_at 在未来：{stale} > {now}");
    assert!(
        stores.with_cloud_state(|s| s.bg_heroes.is_some()),
        "陈旧数据要回落上屏"
    );
}

#[test]
fn fresh_cloud_cache_is_loaded_before_startup_waits_for_ttl() {
    use crate::test_support::GatedHttp;
    use hm_data::cloud::orchestrate::startup_delay_ms;
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = open(dir.path());
    let (http, _entered) = GatedHttp::failing();
    http.open();
    stores.set_http_for_test(http);
    let on = SettingsSnapshot {
        cloud_stats_enabled: true,
        ..SettingsSnapshot::default()
    };
    stores.apply_cloud_settings(&on);
    let now = hm_data::clock::system_now_ms();
    let fetched_at = now - 60_000;
    let name = stores.cloud().current_slice_cache_keys(now)[1].clone();
    assert!(name.starts_with("bg-hero-stats-"));
    std::fs::create_dir_all(&stores.paths().cloud_cache).expect("缓存目录");
    std::fs::write(
        stores.paths().cloud_cache.join(format!("{name}.json")),
        json!({
            "fetchedAt": fetched_at,
            "data": { "heroStats": [
                { "heroCardId": "BG_HERO_A", "averagePosition": 3.42, "dataPoints": 1000 }
            ] }
        })
        .to_string(),
    )
    .expect("写新鲜磁盘缓存");
    assert!(stores.cloud_snapshot().state.bg_heroes.is_none());
    assert_eq!(
        startup_delay_ms(stores.cloud().prepare_cache(now)),
        0,
        "内存没有数据时，不能因为磁盘缓存还有约 12 小时有效期就推迟首次装载"
    );
    assert!(super::refresh_cloud_stats_blocking(&stores));
    let loaded = stores.cloud_snapshot();
    assert!(loaded
        .state
        .bg_heroes
        .as_ref()
        .is_some_and(|m| m.contains_key("BG_HERO_A")));
    assert_eq!(
        loaded.state.stats_fetched_at,
        Some(fetched_at as f64),
        "界面使用缓存的真实抓取时间，而不是伪报刚更新"
    );
    assert!(
        startup_delay_ms(stores.cloud().prepare_cache(now)) > 0,
        "数据已发布后继续尊重有效缓存，不重复出网刷新"
    );
    stores.apply_cloud_settings(&SettingsSnapshot::default());
    stores.apply_cloud_settings(&on);
    assert!(stores.cloud_snapshot().state.bg_heroes.is_none());
    assert_eq!(
        startup_delay_ms(stores.cloud().prepare_cache(now)),
        0,
        "重新启用云统计清空了内存，也必须立即恢复缓存"
    );
}

/// 竞技场发现样本从离线缓存进入新引擎，并保留原始卡号和统计补丁。
#[test]
fn arena_discover_pool_reaches_engine_tracker() {
    use crate::test_support::GatedHttp;
    use hm_core::events::{DiscoverChoice, PowerEvent};
    use hm_core::log::power::PowerLogParser;
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = open(dir.path());
    let (http, _entered) = GatedHttp::failing();
    http.open();
    stores.set_http_for_test(http);
    let on = SettingsSnapshot {
        cloud_stats_enabled: true,
        ..SettingsSnapshot::default()
    };
    stores.apply_cloud_settings(&on);
    std::fs::create_dir_all(&stores.paths().cloud_cache).expect("建目录");
    std::fs::write(
        stores
            .paths()
            .cloud_cache
            .join("arena-discover-latest.json"),
        json!({
            "fetchedAt": hm_data::clock::system_now_ms() as f64 - 1000.0,
            "data": { "patch": 255130, "cards": [{ "cardId": "TIME_054" }, { "cardId": "CORE_EDR_001" }, { "cardId": "CORE_CS1_112" }] }
        })
        .to_string(),
    )
    .expect("写缓存");
    let _ = super::refresh_cloud_stats_blocking(&stores);
    let mut engine = crate::engine::Engine::new(
        stores.cards_snapshot(),
        "zhCN",
        &stores.paths().bundled_data.join("rules"),
    );
    assert_eq!(engine.tracker().arena_discover_pool_size(), 0);
    crate::store_tasks::sync_engine_arena_discover(&stores, &mut engine);
    assert_eq!(engine.tracker().arena_discover_pool_size(), 3);

    let log =
        include_str!("../../../fixtures/golden/power/real-arena-underground-2026-09-10/input.log");
    let mut parser = PowerLogParser::new();
    let mut events = Vec::new();
    let mut seen = None;
    let tracker = engine.tracker_mut();
    for line in log.lines().take(2647) {
        parser.handle_line_into(line, &mut events);
        for event in events.drain(..) {
            tracker.on_power(&event);
            if matches!(&event, PowerEvent::Discover { choice_id: 4, cards, .. } if cards.len() == 3)
            {
                seen = tracker.discover_vm();
            }
        }
    }
    let seen = seen.expect("三张旧地下竞技场实际选项");
    assert_eq!(
        seen.cards
            .iter()
            .map(|card| card.card_id.as_str())
            .collect::<Vec<_>>(),
        ["CAP_104", "CAP_107", "TIME_054"]
    );
    assert_eq!(seen.cards[2].arena_discover_sample_patch, Some(255130));
    assert_eq!(seen.cards[0].in_arena_pool, None);

    tracker.on_power(&PowerEvent::Discover {
        choice_id: 5,
        player_id: tracker.local_player_id(),
        source_card_id: None,
        source_entity_id: None,
        originating_card_id: None,
        originating_entity_id: None,
        cards: ["CORE_EDR_001", "EDR_001", "CORE_CS1_112", "VAN_CS1_112"]
            .into_iter()
            .enumerate()
            .map(|(i, card_id)| DiscoverChoice {
                card_id: card_id.into(),
                entity_id: 100 + i as i64,
                ..Default::default()
            })
            .collect(),
    });
    let prints = tracker.discover_vm().expect("分别核对核心版和其他版本");
    assert_eq!(prints.cards[0].arena_discover_sample_patch, Some(255130));
    assert_eq!(prints.cards[1].in_arena_pool, None);
    assert_eq!(prints.cards[2].arena_discover_sample_patch, Some(255130));
    assert_eq!(prints.cards[3].in_arena_pool, None);
    stores.apply_cloud_settings(&SettingsSnapshot::default());
    assert_eq!(
        stores
            .arena_discover_samples()
            .and_then(|samples| samples.patch),
        Some(255130)
    );
}

/// 手动填 socks5 代理时，出网真的走 SOCKS5 握手（而不是把它当 HTTP 代理）。
#[test]
fn manual_socks5_proxy_speaks_socks() {
    use std::io::Read as _;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("监听");
    let port = listener.local_addr().expect("端口").port();
    listener.set_nonblocking(true).expect("非阻塞");
    let server = std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            if let Ok((mut conn, _)) = listener.accept() {
                let _ = conn.set_nonblocking(false);
                let _ = conn.set_read_timeout(Some(std::time::Duration::from_secs(3)));
                let mut first = [0u8; 1];
                return conn.read_exact(&mut first).ok().map(|()| first[0]);
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        None
    });
    let settings = SettingsSnapshot {
        proxy_mode: "manual".to_string(),
        proxy_url: format!("socks5://127.0.0.1:{port}"),
        ..SettingsSnapshot::default()
    };
    let http = super::build_http_client(&settings);
    let req = hm_data::net::http_client::HttpRequest::new(
        "https://example.invalid/",
        1024,
        std::time::Duration::from_secs(3),
    );
    let _ = http.fetch_bytes_limited(&req);
    assert_eq!(
        server.join().expect("线程"),
        Some(0x05),
        "首字节应是 SOCKS5 版本号"
    );
}

/// 无响应代理场景：代理收下连接却一直不应答（死代理 / 连接被阻断）时，到建连超时
/// [`super::HTTP_CONNECT_TIMEOUT`] 即失败、不等满请求的总超时；错误按「连不上」归类（状态行 / toast 的短因是
/// 「网络不可达」，不是「请求超时」）。
#[test]
fn dead_proxy_fails_at_the_connect_timeout() {
    use std::time::{Duration, Instant};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("监听");
    let port = listener.local_addr().expect("端口").port();
    listener.set_nonblocking(true).expect("非阻塞");
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    // 收下连接、不读不回，一直握到测试取完结果
    let server = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut held = None;
        while held.is_none() && Instant::now() < deadline {
            match listener.accept() {
                Ok((conn, _)) => held = Some(conn),
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        let _ = done_rx.recv_timeout(Duration::from_secs(30));
        held.is_some()
    });
    let settings = SettingsSnapshot {
        proxy_mode: "manual".to_string(),
        proxy_url: format!("http://127.0.0.1:{port}"),
        ..SettingsSnapshot::default()
    };
    let http = super::build_http_client(&settings);
    let req = hm_data::net::http_client::HttpRequest::new(
        "https://example.invalid/",
        1024,
        Duration::from_secs(30),
    );
    let started = Instant::now();
    let result = http.fetch_bytes_limited(&req);
    let elapsed = started.elapsed();
    let _ = done_tx.send(());
    assert!(server.join().expect("线程"), "请求应先连到代理");
    assert!(
        matches!(
            result,
            Err(hm_data::net::http_client::HttpError::Network(_))
        ),
        "{result:?}"
    );
    assert!(
        elapsed >= super::HTTP_CONNECT_TIMEOUT - Duration::from_secs(1)
            && elapsed < Duration::from_secs(20),
        "应在建连超时到点时失败：{elapsed:?}"
    );
}

#[test]
fn cloud_loop_survives_refresh_generation_bumps() {
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = open(dir.path());
    let settings = SettingsSnapshot {
        cloud_stats_enabled: true,
        ..Default::default()
    };
    stores.apply_cloud_settings(&settings);
    let epoch = stores.revisions.begin_cloud_loop();
    let before = stores.cloud_snapshot().revision;
    let (http, _requests) = crate::test_support::GatedHttp::failing();
    http.open();
    stores.set_http_for_test(http);
    assert!(super::refresh_cloud_stats_blocking(&stores));
    assert!(stores.cloud_snapshot().revision > before);
    assert!(
        stores.revisions.cloud_loop_current(epoch),
        "真实刷新发布不终止重试循环"
    );
    let next = stores.revisions.begin_cloud_loop();
    assert!(!stores.revisions.cloud_loop_current(epoch));
    assert!(stores.revisions.cloud_loop_current(next));
}

#[test]
fn opens_every_store_and_reports_no_issue_on_fresh_dir() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    assert!(s.store_issues().is_empty(), "全新目录不该有存档问题");
    assert_eq!(s.matches_revision(), 0);
    assert_eq!(s.with_matches(|m| m.len()), 0);
    assert!(s.pending_match_writes_vm().is_none());
}

#[test]
fn synthetic_firestone_install_persists_and_hot_swaps_both_card_dbs() {
    let tmp = tempfile::tempdir().expect("临时目录");
    let user = tmp.path().join("user");
    let bundled = tmp.path().join("bundled");
    std::fs::create_dir_all(&bundled).expect("bundled");
    let stores = Stores::open(
        StorePaths::new(&user, &bundled),
        &SettingsSnapshot::default(),
    );
    let root = tmp.path().join("firestone-extension");
    let files = root.join("999.1.0").join("Files");
    std::fs::create_dir_all(&files).expect("files");
    std::fs::write(
        files.join("64.fixture.js"),
        r#"
CardIds["Parent"] = "PARENT_1";
CardIds["Child"] = "CHILD_1";
CardIds["Gift"] = "GIFT_1";
const DARK_GIFTS = [cards.CardIds.Gift];
exports.RELATED_CARDS_DATA = {
  [cards.CardIds.Parent]: [cards.CardIds.Child],
};
"#,
    )
    .expect("related fixture");
    std::fs::write(
        files.join("main.fixture.js"),
        r#"const endpoint = "https://static.zerotoheroes.com/api/arena/stats/cards/%modeFilter%";"#,
    )
    .expect("main fixture");

    let outcome = stores.refresh_firestone_pack_from_roots(std::slice::from_ref(&root));
    assert!(
        matches!(
            outcome,
            FirestoneRefreshOutcome::Updated {
                ref version,
                related_sources: 1,
                groups: 1
            } if version == "999.1.0"
        ),
        "{outcome:?}"
    );
    let persisted = user.join("cards").join("firestone-pack.json");
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&persisted).expect("persisted pack"))
            .expect("pack json");
    assert_eq!(json["version"], "999.1.0");
    assert!(json["endpoints"]["arenaCards"].is_string());
    assert_eq!(
        stores
            .with_cards(|db| db.firestone_version.clone())
            .as_deref(),
        Some("999.1.0")
    );
    assert_eq!(
        stores.cards_snapshot().firestone_version.as_deref(),
        Some("999.1.0")
    );

    let second = stores.refresh_firestone_pack_from_roots(std::slice::from_ref(&root));
    assert!(matches!(second, FirestoneRefreshOutcome::Skipped(_)));
}

/// 用户覆盖文件（原型库 / 本地 meta / 云端点）被记事本另存成 ANSI 时照样读——
/// 旧实现 `read_to_string` 整份失败，覆盖静默失效、回落内置。
#[test]
fn user_override_json_with_non_utf8_bytes_is_read_lossily() {
    let dir = tempfile::tempdir().expect("临时目录");
    let user = dir.path().join("user");
    let bundled = dir.path().join("bundled");
    std::fs::create_dir_all(&user).expect("mkdir");
    std::fs::create_dir_all(&bundled).expect("mkdir");
    let mut body = br#"{"archetypes":[{"name":""#.to_vec();
    body.extend_from_slice(&[0xd5, 0xc5, 0xc8, 0xfd]); // GBK「张三」
    body.extend_from_slice(br#""}]}"#);
    std::fs::write(user.join("archetypes.json"), &body).expect("写用户文件");
    std::fs::write(bundled.join("archetypes.json"), r#"{"archetypes":[]}"#).expect("写内置");
    let got = hm_data::data_files::user_then_bundled(&user, &bundled, "archetypes.json");
    assert_eq!(
        got.rows.len(),
        2,
        "用户文件不能因为一个非 UTF-8 字节整份被忽略"
    );
    assert!(got.rows[0].0.contains("user"));
    assert!(got.user_lossy, "用户文件有损读要报出来（IR-C-06）");
}

/// 用户可编辑的配置文件（这里是 GBK 另存的 `archetypes.json`）有损读入后进存档问题，
/// 标明文件；旧实现只写一行 warn，状态页的存档问题一栏空白。改回 UTF-8 后重开即消失。
#[test]
fn lossy_user_config_file_is_reported_as_a_store_issue() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut body = br#"{"archetypes":[{"name":""#.to_vec();
    body.extend_from_slice(&[0xd5, 0xc5, 0xc8, 0xfd]); // GBK「张三」
    body.extend_from_slice(br#""}]}"#);
    std::fs::write(dir.path().join("archetypes.json"), &body).expect("写用户文件");
    let s = open(dir.path());
    let issues = s.store_issues();
    let issue = issues
        .iter()
        .find(|i| i.store == hm_contract::types::StoreKind::Config)
        .unwrap_or_else(|| panic!("要挂一条配置文件问题：{issues:?}"));
    assert_eq!(
        issue.detail.as_deref(),
        Some("invalid-utf8: archetypes.json")
    );
    assert_eq!(issue.kind, hm_contract::types::StoreIssueKind::Corrupt);
    drop(s);
    std::fs::write(
        dir.path().join("archetypes.json"),
        r#"{"archetypes":[{"name":"张三"}]}"#,
    )
    .expect("改回 UTF-8");
    let s = open(dir.path());
    assert!(
        s.store_issues()
            .iter()
            .all(|i| i.store != hm_contract::types::StoreKind::Config),
        "改回 UTF-8 后不再报"
    );
}

/// 用户目录的配置文件在、却读不了（这里用同名目录造读失败：Windows 上是拒绝访问）时不能当成没有这个文件：
/// 照常改用随包数据或缺省值，同时挂一条读失败的存档问题。
#[test]
fn unreadable_user_config_file_is_reported_as_a_store_issue() {
    use hm_contract::types::{StoreIssueKind, StoreKind};
    use hm_data::cloud::endpoints::CLOUD_ENDPOINTS_FILE;
    let files = ["meta-stats.json", CLOUD_ENDPOINTS_FILE, "archetypes.json"];
    let dir = tempfile::tempdir().expect("临时目录");
    for file in files {
        std::fs::create_dir(dir.path().join(file)).expect("占位目录");
    }
    let s = open(dir.path());
    let issues = s.store_issues();
    for file in files {
        let issue = issues
            .iter()
            .find(|i| i.store == StoreKind::Config && i.detail.as_deref() == Some(file))
            .unwrap_or_else(|| panic!("{file} 读不了要挂一条：{issues:?}"));
        assert_eq!(issue.kind, StoreIssueKind::ReadError, "{file}");
        assert!(issue.error.is_some(), "读失败本身进 error：{issue:?}");
    }
    drop(s);
    for file in files {
        std::fs::remove_dir(dir.path().join(file)).expect("移除占位");
    }
    let s = open(dir.path());
    assert!(
        s.store_issues()
            .iter()
            .all(|i| i.store != StoreKind::Config),
        "文件不存在不是问题"
    );
}

/// 用户目录的配置文件读到了却不是合法 JSON（手改写坏）：照常改用随包数据或缺省值，同时挂一条存档问题，
/// 解析错误原文留在 `detail` 里。同时又不是 UTF-8 的只挂这一条。改好后重开即消失。
#[test]
fn invalid_json_user_config_file_is_reported_as_a_store_issue() {
    use hm_contract::types::{StoreIssueKind, StoreKind};
    use hm_data::cloud::endpoints::CLOUD_ENDPOINTS_FILE;
    let dir = tempfile::tempdir().expect("临时目录");
    std::fs::write(dir.path().join("meta-stats.json"), "{\"decks\":[").expect("写坏");
    std::fs::write(
        dir.path().join(CLOUD_ENDPOINTS_FILE),
        b"{\"n\":\"\xd5\xc5\"",
    )
    .expect("写坏");
    std::fs::write(dir.path().join("archetypes.json"), "{\"archetypes\":[").expect("写坏");
    let s = open(dir.path());
    let issues = s.store_issues();
    for file in ["meta-stats.json", CLOUD_ENDPOINTS_FILE, "archetypes.json"] {
        let mine: Vec<_> = issues
            .iter()
            .filter(|i| {
                i.store == StoreKind::Config
                    && i.detail.as_deref().is_some_and(|d| d.contains(file))
            })
            .collect();
        assert_eq!(mine.len(), 1, "{file} 只挂一条：{issues:?}");
        let detail = mine[0].detail.as_deref().unwrap_or_default();
        assert!(
            detail.starts_with(&format!("invalid-json: {file}: ")) && detail.contains("line 1"),
            "{detail}"
        );
        assert_eq!(mine[0].kind, StoreIssueKind::Corrupt, "{file}");
    }
    drop(s);
    std::fs::write(dir.path().join("meta-stats.json"), "{}").expect("改好");
    std::fs::write(dir.path().join(CLOUD_ENDPOINTS_FILE), "{}").expect("改好");
    std::fs::write(dir.path().join("archetypes.json"), "{}").expect("改好");
    let s = open(dir.path());
    assert!(
        s.store_issues()
            .iter()
            .all(|i| i.store != StoreKind::Config),
        "改好后不再报"
    );
}

/// 游戏 build 高于卡库 build 时要自动刷新卡库并在 `cardsDb` 上带落后标记；
/// 同一个游戏 build 30 min 内只试一次。旧实现卡库只在启动时探 build，状态页一直是绿的。
#[test]
fn game_build_ahead_of_cards_claims_a_catchup_and_flags_the_vm() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    s.load_cards(&hm_data::net::http_client::OfflineHttpClient, "zhCN", false);
    let cards_build = s.with_cards(|db| db.build).expect("随包快照有 build");
    let t0 = 1_800_000_000_000_i64;
    s.note_game_build(Some(cards_build));
    assert!(!s.claim_cards_catchup(t0), "不落后不刷");
    assert!(s.cards_db_vm().game_build.is_none());
    s.note_game_build(Some(cards_build + 1));
    assert_eq!(s.cards_db_vm().game_build, Some(cards_build + 1));
    assert!(s.claim_cards_catchup(t0), "落后就刷");
    assert!(!s.claim_cards_catchup(t0 + 60_000), "节流期内不重复");
    assert!(s.claim_cards_catchup(t0 + super::CARDS_CATCHUP_INTERVAL_MS + 1));
    // 游戏又出了新 build：立即再试
    s.note_game_build(Some(cards_build + 2));
    assert!(s.claim_cards_catchup(t0 + super::CARDS_CATCHUP_INTERVAL_MS + 2));
}

/// 为同一个游戏 build 等数据源超过 12 h 后改成每 3 h 探一次（前 12 h 仍是 30 min），
/// 下次自动检查时刻随之进帧；游戏换了 build 立即重试、重新计时。旧实现无限期每 30 min 一次——
/// 数据源不单独发布的客户端 build 要一直探到下一个补丁（平均约 12 天）。
#[test]
fn catchup_backs_off_after_waiting_long_for_the_same_game_build() {
    use super::{
        CARDS_CATCHUP_INTERVAL_MS as FAST, CARDS_CATCHUP_PATIENCE_MS as PATIENCE,
        CARDS_CATCHUP_SLOW_INTERVAL_MS as SLOW,
    };
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    s.load_cards(&hm_data::net::http_client::OfflineHttpClient, "zhCN", false);
    let cards_build = s.with_cards(|db| db.build).expect("随包快照有 build");
    s.note_game_build(Some(cards_build + 1));
    let t0 = 1_800_000_000_000_i64;
    assert!(s.claim_cards_catchup(t0));
    // 前 12 h：每 30 min 一次
    let mut t = t0;
    while t - t0 < PATIENCE {
        assert!(!s.claim_cards_catchup(t + FAST - 1), "30 min 内不重复");
        t += FAST;
        assert!(s.claim_cards_catchup(t), "等了 {} min", (t - t0) / 60_000);
    }
    // 等满 12 h：改成 3 h 一次
    assert_eq!(s.cards_db_vm().catchup_next_at, Some(t + SLOW));
    assert!(
        !s.claim_cards_catchup(t + FAST),
        "等满 12 h 后不再每 30 min 探"
    );
    assert!(!s.claim_cards_catchup(t + SLOW - 1));
    assert!(s.claim_cards_catchup(t + SLOW));
    // 游戏换了 build：立即重试，重新按 30 min
    s.note_game_build(Some(cards_build + 2));
    let t1 = t + SLOW + 1;
    assert!(s.claim_cards_catchup(t1));
    assert_eq!(s.cards_db_vm().catchup_next_at, Some(t1 + FAST));
}

/// 追版本刷新先探 build——线上仍是当前 build 时不重读缓存、不重建索引、不换只读快照
/// （旧实现每 30 min 整份重读约 10 MB、重建索引、换快照，引擎池缓存全作废）。
#[test]
fn catchup_reload_skips_rebuild_when_latest_build_is_unchanged() {
    use hm_data::net::http_client::StubHttpClient;
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    s.load_cards(&hm_data::net::http_client::OfflineHttpClient, "zhCN", false);
    let old = s.refresh_cards_snapshot();
    let revision = s.cards_snapshot_with_revision().0;
    let build = old.build.expect("随包快照有 build");
    s.note_game_build(Some(build + 1));
    assert!(
        s.claim_cards_catchup(1_800_000_000_000),
        "游戏 build 更新：该追版本"
    );
    let stub = StubHttpClient::new();
    stub.route_bytes(
        hm_data::cards::snapshot::HSJSON_LATEST_INDEX_URL,
        format!("<a href=\"/v1/{build}/\">").into_bytes(),
    );
    s.load_cards(&stub, "zhCN", false);
    let new = s.refresh_cards_snapshot();
    assert!(
        new.shares_index_with(&old),
        "线上 build 没变：索引与快照不换"
    );
    assert!(Arc::ptr_eq(&old, &new), "状态更新不重建发布快照");
    assert_eq!(s.cards_snapshot_with_revision().0, revision);
    assert_eq!(s.with_cards_mut(|db| db.latest_build), Some(build));
}

/// 追版本时线上暂时连不上 / 新卡表因校验失败被拒收——卡表原样（不重读约 10 MB 缓存、
/// 不重建索引），`load_cards` 报「没换」，追版本任务据此不换只读快照、不重推引擎；拒收原因留在
/// `cardsDb.error`，线上 build 与下次自动重试时刻进帧（状态页区分「等待数据源」与「更新失败」）。
/// 旧实现两种情况都整份重读缓存、重建索引、换快照（引擎池缓存全作废），每 30 min 一次。
#[test]
fn catchup_reload_keeps_the_index_when_offline_or_rejected() {
    use hm_data::net::http_client::{OfflineHttpClient, StubHttpClient};
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    assert!(
        s.load_cards(&OfflineHttpClient, "zhCN", false),
        "冷启动装上随包卡表"
    );
    let old = s.refresh_cards_snapshot();
    let build = old.build.expect("随包快照有 build");
    s.note_game_build(Some(build + 1));
    let t0 = 1_800_000_000_000;
    assert!(s.claim_cards_catchup(t0), "游戏 build 更新：该追版本");

    // 离线：探测失败
    assert!(
        !s.load_cards(&OfflineHttpClient, "zhCN", false),
        "离线：卡表没换"
    );
    assert!(
        s.with_cards(|db| db.shares_index_with(&old)),
        "离线不重读缓存、不重建索引"
    );
    let vm = s.cards_db_vm();
    assert_eq!(vm.latest_build, None, "探测失败：线上 build 未知");
    assert_eq!(
        vm.catchup_next_at,
        Some(t0 + super::CARDS_CATCHUP_INTERVAL_MS),
        "下次自动重试时刻进帧"
    );

    // 线上有新 build，但发布残缺（完整性校验拒收）
    let stub = StubHttpClient::new();
    stub.route_bytes(
        hm_data::cards::snapshot::HSJSON_LATEST_INDEX_URL,
        format!("<a href=\"/v1/{}/\">", build + 1).into_bytes(),
    );
    stub.route_json(
        hm_data::cards::snapshot::hsjson_cards_url("zhCN"),
        &json!([{ "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4 }]),
    );
    assert!(!s.load_cards(&stub, "zhCN", false), "拒收：卡表没换");
    assert!(
        s.with_cards(|db| db.shares_index_with(&old)),
        "拒收前不再先整份重读缓存"
    );
    let vm = s.cards_db_vm();
    assert_eq!(
        vm.status,
        hm_contract::types::CardsDbStatus::Ready,
        "保留旧库"
    );
    assert!(
        vm.error
            .as_ref()
            .is_some_and(|e| e.detail.contains("card table")),
        "拒收原因留在 cardsDb.error：{:?}",
        vm.error
    );
    assert_eq!(vm.latest_build, Some(build + 1));
    assert_eq!(vm.game_build, Some(build + 1));

    // 同 build 也重新校验正文：服务器仍返回残缺卡表，不能清掉这次拒收原因。
    stub.route_bytes(
        hm_data::cards::snapshot::HSJSON_LATEST_INDEX_URL,
        format!("<a href=\"/v1/{build}/\">").into_bytes(),
    );
    assert!(!s.load_cards(&stub, "zhCN", false));
    let vm = s.cards_db_vm();
    assert!(vm
        .error
        .as_ref()
        .is_some_and(|e| e.detail.contains("card table")));
    assert!(s.with_cards(|db| db.shares_index_with(&old)));
    assert_eq!(vm.latest_build, Some(build), "等待数据源：线上不比卡库新");
}

/// 只读快照从工作库派生、共享卡表——下载成功但缓存落盘失败时，快照照样是新库
/// （旧口径从磁盘缓存重建：缓存写不进去就回到随包 / 旧缓存，Tracker 看不到新卡）。
#[test]
fn snapshot_follows_working_db_even_when_cache_persist_fails() {
    use hm_data::net::http_client::StubHttpClient;
    let dir = tempfile::tempdir().expect("临时目录");
    let s = Stores::open(
        StorePaths::new(dir.path(), &dir.path().join("bundled")),
        &SettingsSnapshot::default(),
    );
    // 缓存文件的位置被一个同名目录占住：落盘必失败
    std::fs::create_dir_all(dir.path().join("cards").join("cards-zhCN-v7.json")).expect("占位目录");
    let stub = StubHttpClient::new();
    stub.route_bytes(
        hm_data::cards::snapshot::HSJSON_LATEST_INDEX_URL,
        b"<a href=\"/v1/999999/\">".to_vec(),
    );
    let mut rows: Vec<serde_json::Value> = (1..=10)
        .map(|i| json!({ "id": format!("GEN_{i}"), "dbfId": 10_000_000 + i, "name": format!("卡{i}"), "cost": 1 }))
        .collect();
    rows.push(json!({ "id": "BRAND_NEW_001", "dbfId": 999_001, "name": "新卡", "cost": 3 }));
    stub.route_json(
        hm_data::cards::snapshot::hsjson_build_cards_url(999_999, "zhCN"),
        &serde_json::Value::Array(rows),
    );
    assert!(s.load_cards(&stub, "zhCN", true));
    assert!(
        s.with_cards_mut(|db| db.persist_error.is_some()),
        "夹具：落盘失败"
    );
    let snap = s.refresh_cards_snapshot();
    assert!(
        snap.get("BRAND_NEW_001").is_some(),
        "快照要看得见刚下载的新卡"
    );
    assert!(
        s.with_cards(|db| db.shares_index_with(&snap)),
        "快照与工作库共用卡表，不常驻两份"
    );
}

/// 快照发布与加载者串行、恒等于工作库当下的语言——旧口径按调用方给的语言读盘，
/// 快速连切语言（或刷新与切语言重叠）时先开始的可能最后发布，引擎卡名停在另一种语言。
/// 加载者取得闸门之后按**当时的设置语言**加载——设置已是英文，排队前定死中文的旧请求
/// （补丁日追版本刷新）后到，也不能把工作库与只读快照拉回中文。
#[test]
fn stale_queued_card_load_follows_the_current_language_setting() {
    let dir = tempfile::tempdir().expect("临时目录");
    let bundled = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let s = Stores::open(
        StorePaths::new(dir.path(), &bundled),
        &SettingsSnapshot {
            lang: "en-US".to_string(),
            ..SettingsSnapshot::default()
        },
    );
    let offline = hm_data::net::http_client::OfflineHttpClient;
    s.load_cards(&offline, "enUS", false);
    s.refresh_cards_snapshot();
    // 排队更早、语言在排队前就定成中文的请求现在才轮到
    s.load_cards(&offline, "zhCN", false);
    assert_eq!(s.refresh_cards_snapshot().locale, "enUS");
    assert_eq!(s.cards_snapshot().locale, "enUS");
    // 切语言（set_cards_locale 先于重载）：同样以新设置为准
    s.set_cards_locale("zhCN");
    s.load_cards(&offline, "enUS", false);
    assert_eq!(s.refresh_cards_snapshot().locale, "zhCN");
}

/// 后台卡库加载的「加载中」标记：在跑时不叠任务；持有凭证的任务 panic 时随展开复位，之后照常领得到。
#[test]
fn cards_load_claim_is_released_when_its_holder_panics() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    let claim = s.claim_cards_load().expect("空闲时领得到");
    assert!(s.claim_cards_load().is_none(), "在跑时不叠任务");
    let joined = std::thread::spawn(move || {
        let _claim = claim;
        panic!("注入：加载任务 panic");
    })
    .join();
    assert!(joined.is_err(), "夹具：持有凭证的线程 panic 了");
    let again = s.claim_cards_load();
    assert!(again.is_some(), "panic 展开时复位");
    drop(again);
    assert!(s.claim_cards_load().is_some(), "正常放掉也复位");
}

/// 「跟随系统代理」时出网前比对系统代理签名，变了就重建客户端——旧实现只在建客户端
/// 那一刻读一次注册表，先于 Clash / v2rayN 起来就整个会话直连，直到改一次代理设置或重启。
#[test]
fn system_proxy_change_rebuilds_the_http_client() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    let version = Arc::new(AtomicUsize::new(0));
    let probe_version = Arc::clone(&version);
    s.set_system_proxy_probe_for_test(Arc::new(move || {
        format!(
            "enable=1|server=127.0.0.1:{}",
            7890 + probe_version.load(Ordering::SeqCst)
        )
    }));
    let a = s.http();
    s.recheck_system_proxy();
    let same = s.http();
    assert!(Arc::ptr_eq(&a, &same), "签名没变不重建");
    version.store(1, Ordering::SeqCst);
    s.recheck_system_proxy();
    let b = s.http();
    assert!(!Arc::ptr_eq(&a, &b), "系统代理变了要重建客户端");
    // 手动代理不比对系统签名
    s.apply_proxy(&SettingsSnapshot {
        proxy_mode: "manual".to_string(),
        proxy_url: "http://127.0.0.1:8080".to_string(),
        ..SettingsSnapshot::default()
    })
    .expect("手动代理有效");
    let manual = s.http();
    version.store(2, Ordering::SeqCst);
    s.recheck_system_proxy();
    assert!(Arc::ptr_eq(&manual, &s.http()));
}

/// `cloud-endpoints.json` 里的卡库 / 卡图镜像启动即生效——卡库下载走镜像、
/// 卡图缓存拿同一份基址，非法项回落缺省；老文件没有这些键时沿用缺省。
#[test]
fn data_source_mirrors_come_from_the_endpoint_override_file() {
    let dir = tempfile::tempdir().expect("临时目录");
    std::fs::write(
        dir.path().join("cloud-endpoints.json"),
        r#"{"base":"https://cloud.mirror.cn/api","cardsApiBase":"https://hsjson.mirror.cn/v1/","cardArtBase":"http://insecure.mirror.cn/v1"}"#,
    )
    .expect("写覆盖文件");
    let s = Stores::open(
        StorePaths::new(dir.path(), &dir.path().join("bundled")),
        &SettingsSnapshot::default(),
    );
    assert_eq!(s.data_sources().cards_api, "https://hsjson.mirror.cn/v1");
    assert_eq!(
        s.data_sources().card_art,
        hm_data::net::sources::DEFAULT_CARD_ART_BASE,
        "非 https 回落缺省"
    );
    assert_eq!(s.with_art(|a| a.bases().clone()), *s.data_sources());
    let stub = hm_data::net::http_client::StubHttpClient::new();
    stub.route_bytes(
        "https://hsjson.mirror.cn/v1/latest/",
        b"<a href=\"/v1/251952/\">".to_vec(),
    );
    stub.route_json(
        "https://hsjson.mirror.cn/v1/251952/zhCN/cards.json",
        &json!([{ "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4, "collectible": true }]),
    );
    assert!(s.load_cards(&stub, "zhCN", true));
    assert_eq!(s.with_cards(|db| db.count()), 1);
    assert_eq!(
        stub.call_count("https://api.hearthstonejson.com/v1/latest/zhCN/cards.json"),
        0,
        "配了镜像就不打缺省地址"
    );
    // 卡表先按 build 目录取，同样走镜像，缺省地址一次都不访问。
    assert_eq!(
        stub.call_count("https://hsjson.mirror.cn/v1/251952/zhCN/cards.json"),
        1,
        "build 目录走镜像"
    );
    assert_eq!(
        stub.call_count("https://api.hearthstonejson.com/v1/251952/zhCN/cards.json"),
        0,
        "build 目录也不打缺省地址"
    );

    // 老文件 / 没有覆盖文件：四项全缺省
    let plain = tempfile::tempdir().expect("临时目录");
    let s = open(plain.path());
    assert_eq!(
        *s.data_sources(),
        hm_data::net::sources::DataSourceBases::default()
    );
}

/// 离线快照模式进帧、翻转要广播；换代理（`apply_proxy`）重新判定；
/// 国服兜底只有开着且失败过才进帧。
#[test]
fn net_health_vm_reports_offline_snapshot_mode_and_resets_on_proxy_change() {
    use hm_data::net::health::NetSample;
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    assert!(s.net_health_vm().is_none(), "一切正常时缺省");
    assert!(!s.take_net_health_dirty());
    for _ in 0..3 {
        s.net_health().record(NetSample::Timeout);
    }
    let vm = s.net_health_vm().expect("离线快照模式进帧");
    assert!(vm.slow);
    assert!(vm.slow_since.is_some());
    assert!(vm.cn_fallback_error.is_none());
    assert!(s.take_net_health_dirty(), "翻转要广播");
    assert_eq!(
        s.art_wait_budget(std::time::Duration::from_secs(10)),
        std::time::Duration::from_secs(4),
        "卡图协议请求只等快超时"
    );
    s.apply_proxy(&SettingsSnapshot {
        cn_cards_fallback: true,
        ..SettingsSnapshot::default()
    })
    .expect("系统代理有效");
    assert!(s.net_health_vm().is_none(), "换代理后重新判定");
    assert!(s.cn_fallback_enabled(), "国服兜底开关随网络组设置同步");
    assert!(s.take_net_health_dirty());
    s.apply_proxy(&SettingsSnapshot::default())
        .expect("系统代理有效");
    assert!(!s.cn_fallback_enabled());
}

/// 签名里带 PAC / 自动检测时，日志点明按 WinHTTP 逐地址解析（不再说「不解析 PAC」），
/// PAC 地址去掉查询串；两样都没有时原样。
#[test]
fn describe_system_proxy_names_pac() {
    let text = super::describe_system_proxy(
        "enable=0|server=|bypass=|pac=http://x/p.pac?token=secret|auto=0",
    );
    assert!(text.contains("PAC（http://x/p.pac）"), "{text}");
    assert!(text.contains("pac=http://x/p.pac|"), "{text}");
    assert!(text.contains("WinHTTP"), "{text}");
    assert!(!text.contains("不解析"), "{text}");
    assert!(!text.contains("WPAD"), "{text}");
    assert!(!text.contains("secret"), "PAC 地址不带查询串：{text}");
    let auto = super::describe_system_proxy("enable=1|server=127.0.0.1:7890|bypass=|pac=|auto=1");
    assert!(auto.contains("自动检测（WPAD）"), "{auto}");
    assert_eq!(
        super::describe_system_proxy("enable=0|server=|bypass=|pac=|auto=0"),
        "enable=0|server=|bypass=|pac=|auto=0"
    );
    assert_eq!(
        super::describe_system_proxy("enable=0|server=|bypass=|pac="),
        "enable=0|server=|bypass=|pac=",
        "非 Windows / 老签名没有 auto= 字段"
    );
}

/// 职业分表 404 / 网络失败要冷却——旧实现失败即清在途键，进行中的竞技场轮次存在时
/// 每个广播帧都重打 CDN（审阅复现：5 次调用出网 10 次）。普通 / 地下各冷各的。
#[test]
fn arena_class_table_failures_cool_down_per_mode() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    s.apply_cloud_settings(&SettingsSnapshot {
        cloud_stats_enabled: true,
        ..SettingsSnapshot::default()
    });
    let t0 = 1_800_000_000_000_i64;
    let first = s.claim_arena_class_fetch_at("MAGE", t0).expect("认领");
    assert_eq!(first.requested(), (true, true));
    assert!(!s.finish_arena_class_fetch(first, (None, None), t0));
    assert!(
        s.claim_arena_class_fetch_at("MAGE", t0 + 80).is_none(),
        "下一帧不应再出网"
    );
    let after = t0 + super::ARENA_CLASS_FETCH_COOLDOWN_MS + 1;
    let retry = s
        .claim_arena_class_fetch_at("MAGE", after)
        .expect("冷却后重试");
    assert_eq!(retry.requested(), (true, true));
    let table = || {
        indexmap::IndexMap::from([(
            "CORE_CS2_029".to_string(),
            hm_data::cloud::parse::ArenaCardCloudStat::default(),
        )])
    };
    assert!(s.finish_arena_class_fetch(retry, (Some(table()), None), after));
    assert!(s.claim_arena_class_fetch_at("MAGE", after + 80).is_none());
    let retry = s
        .claim_arena_class_fetch_at("MAGE", after + super::ARENA_CLASS_FETCH_COOLDOWN_MS + 1)
        .expect("补地下表");
    assert_eq!(retry.requested(), (false, true), "冷却过后只补地下那一档");

    assert!(s.finish_arena_class_fetch(retry, (None, Some(table())), after));

    // 自动竞技场时间窗与全局表一致；补丁龄变化后旧职业表不再挡住重拉。
    s.with_cloud_state_mut_for_test(|state| state.arena_patch_start_ms = Some(t0));
    let fresh = s
        .claim_arena_class_fetch_at("MAGE", t0 + 1_000)
        .expect("新补丁时间窗");
    assert_eq!(fresh.key(), "MAGE@past-3");
    assert!(fresh.cache_keys().iter().any(|key| key.contains("past-3")));
    assert!(s.finish_arena_class_fetch(fresh, (Some(table()), Some(table())), t0 + 1_000));
    // 补丁缓存缺失且本轮取数失败，整轮与职业补拉仍共用已知补丁窗口。
    let (http, requests) = crate::test_support::GatedHttp::failing();
    http.open();
    let _ = s.cloud().refresh(http.as_ref(), t0 + 2_000);
    let urls: Vec<_> = requests
        .try_iter()
        .filter(|url| {
            url.contains("/arena/stats/")
                && !url.contains("/discover/")
                && !url.contains("/legendary-buckets/")
        })
        .collect();
    assert!(!urls.is_empty());
    assert!(urls.iter().all(|url| url.contains("/past-3/")), "{urls:?}");
    assert_eq!(s.cloud_snapshot().state.arena_patch_start_ms, Some(t0));
    let older = s
        .claim_arena_class_fetch_at("MAGE", t0 + 4 * 24 * 60 * 60 * 1_000)
        .expect("补丁龄变化后重拉");
    assert_eq!(older.key(), "MAGE@last-patch");
    assert_eq!(older.requested(), (true, true));
}

#[test]
fn arena_class_request_uses_the_live_mode_and_hero_without_a_matching_draft() {
    use crate::engine_host::EngineFacts;
    use crate::store_tasks::claim_arena_class_stats;
    use hm_contract::types::ArenaMode;
    use hm_data::net::http_client::StubHttpClient;

    let dir = tempfile::tempdir().expect("临时目录");
    let stores = open(dir.path());
    stores.apply_cloud_settings(&SettingsSnapshot {
        cloud_stats_enabled: true,
        ..SettingsSnapshot::default()
    });
    let patch_at = 1_796_173_200_000;
    let now = patch_at + 1_000;
    stores.with_cloud_state_mut_for_test(|state| state.arena_patch_start_ms = Some(patch_at));
    let http = StubHttpClient::new();
    for (path, offered) in [("arena", 20), ("arena-underground", 40)] {
        http.route_json(
            format!("https://static.zerotoheroes.com/api/arena/stats/draft/{path}/past-3/druid.gz.json?v=6"),
            &json!({"context": "druid", "stats": [{
                "cardId": "BE_EVENT_106", "statsByWins": {"0": {"offered": offered, "picked": 2}}
            }]}),
        );
    }
    let facts = |mode, hero: Option<&str>| EngineFacts {
        in_game: true,
        arena_meta_keys: Some((mode, hero.map(str::to_owned))),
        ..EngineFacts::default()
    };
    let normal = facts(ArenaMode::Normal, Some("DRUID"));
    assert!(stores.arena.current().is_none());
    let request =
        claim_arena_class_stats(&stores, &normal, now).expect("普通场没有本地轮次也要补表");
    assert_eq!(request.key(), "druid@past-3");
    assert_eq!(request.requested(), (true, false));
    assert!(claim_arena_class_stats(&stores, &normal, now).is_none());

    stores.with_arena(|arena| arena.set_hero("HERO_08", false, Some(now)));
    let mode_pending = EngineFacts {
        in_game: true,
        ..EngineFacts::default()
    };
    assert!(claim_arena_class_stats(&stores, &mode_pending, now).is_none());
    let underground = facts(ArenaMode::Underground, Some("DRUID"));
    let underground_request = claim_arena_class_stats(&stores, &underground, now)
        .expect("同职业普通场请求仍在途时，地下场可以补自己的表");
    assert_eq!(underground_request.key(), "druid@past-3");
    assert_eq!(underground_request.requested(), (false, true));
    assert!(claim_arena_class_stats(&stores, &underground, now).is_none());
    assert!(stores
        .cloud()
        .refresh_arena_class(underground_request, &http, now));
    assert!(stores.cloud().refresh_arena_class(request, &http, now));

    let cloud = stores.cloud_snapshot();
    for (mode, expected) in [(ArenaMode::Normal, 20.0), (ArenaMode::Underground, 40.0)] {
        let input = super::ArenaMetaInput {
            mode,
            hero_class: Some("DRUID".into()),
            power_context: None,
            cloud_enabled: true,
        };
        let (class, _) = Stores::arena_stat_tables(&cloud.state, &input);
        assert_eq!(class.unwrap()["BE_EVENT_106"].offered_n, Some(expected));
    }
    assert!(claim_arena_class_stats(&stores, &facts(ArenaMode::Normal, None), now).is_none());
    let lobby = EngineFacts {
        in_game: false,
        ..underground
    };
    let request = claim_arena_class_stats(&stores, &lobby, now).expect("局外预取当前轮次");
    assert_eq!(request.key(), "mage@past-3");
    assert_eq!(request.requested(), (true, true));
}

/// 清空中断后的还原没做完时落的局进重试队列而不是写进待还原的 WAL
/// （旧实现照常写 WAL，下次启动重试还原把它整份覆盖、这一局消失）；故障一消失，
/// 重投即落库，重开后仍在。
#[cfg(unix)]
#[test]
fn match_landing_while_clear_recovery_is_pending_is_queued_then_lands() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("临时目录");
    let ud = dir.path();
    let snap_backup = ud.join("matches.json.clear-restore-1");
    let wal_backup = ud.join("matches.json.wal.clear-restore-1");
    std::fs::write(&snap_backup, json!([record(1)]).to_string()).expect("写");
    std::fs::write(
        &wal_backup,
        format!("{}\n", json!({ "op": "append", "rec": record(2) })),
    )
    .expect("写");
    std::fs::write(ud.join("matches.json"), "[]").expect("写");
    std::fs::write(ud.join("matches.json.wal"), "").expect("写");
    std::fs::write(
        ud.join("matches.clear-journal.json"),
        json!({ "v": 1, "phase": "mutating", "snapshotBackup": snap_backup, "walBackup": wal_backup })
            .to_string(),
    )
    .expect("写 journal");
    std::fs::set_permissions(&wal_backup, std::fs::Permissions::from_mode(0o000)).expect("chmod");
    if std::fs::read(&wal_backup).is_ok() {
        return; // root：权限挡不住读
    }
    let keys = |s: &Stores| -> Vec<String> {
        let mut k: Vec<String> = s.with_matches(|m| {
            m.list()
                .iter()
                .filter_map(|r| r.source_key.clone())
                .collect()
        });
        k.sort();
        k
    };
    {
        let s = open(ud);
        let landed = s.on_match(&record(3), false);
        assert!(landed.queued && !landed.appended, "{landed:?}");
        assert_eq!(
            std::fs::read_to_string(ud.join("matches.json.wal")).expect("读"),
            "",
            "待还原的 WAL 没被写"
        );
        std::fs::set_permissions(&wal_backup, std::fs::Permissions::from_mode(0o644))
            .expect("chmod");
        std::thread::sleep(std::time::Duration::from_millis(1_100)); // 还原重试节流 1 s
        assert_eq!(s.retry_pending_matches(), 1);
        assert_eq!(keys(&s), vec!["test:1", "test:2", "test:3"]);
        s.shutdown();
    }
    let s = open(ud);
    assert_eq!(keys(&s), vec!["test:1", "test:2", "test:3"]);
}

/// 读回 `pending-matches.json`。
fn read_spill(ud: &std::path::Path) -> serde_json::Value {
    serde_json::from_str(
        &std::fs::read_to_string(ud.join("pending-matches.json")).expect("读 spill"),
    )
    .expect("spill 是 JSON")
}

/// `matches.json.wal` 的位置被同名非空目录占住：`append_wal` 必失败（`Fs`，可重试）。
fn block_match_wal(ud: &std::path::Path) -> std::path::PathBuf {
    let wal = ud.join("matches.json.wal");
    let _ = std::fs::remove_file(&wal);
    std::fs::create_dir_all(wal.join("blocker")).expect("占位目录");
    wal
}

/// 退出检查点每一项都可能单独失败。其它项仍写到盘上，解除故障后再试，
/// 重开并重投只得到一条战绩；不能把“函数返回了”当作三项都成功。
#[test]
fn shutdown_reports_each_write_failure_and_continues_other_checkpoints() {
    for fault in [
        None,
        Some("arena.json"),
        Some("quality.json"),
        Some("pending-matches.json"),
    ] {
        let dir = tempfile::tempdir().expect("临时目录");
        let ud = dir.path();
        let s = open(ud);
        let run = s.with_arena(|a| a.begin_run(Some("draft:shutdown"), Some(100), false));
        assert!(!run.is_empty());
        assert!(s.with_quality(|q| q.set(7, 2)));
        let wal = block_match_wal(ud);
        assert!(s.on_match(&record(9), false).queued);
        // 此前已保存的 spill 不作本次检查点的证据，必须重新写出。
        std::fs::remove_file(ud.join("pending-matches.json")).expect("移除旧 spill");
        if let Some(name) = fault {
            std::fs::create_dir(ud.join(name)).expect("注入写入失败");
        }
        assert_eq!(s.shutdown(), fault.is_none(), "故障项：{fault:?}");
        if fault != Some("arena.json") {
            let saved: serde_json::Value = serde_json::from_slice(
                &std::fs::read(ud.join("arena.json")).expect("竞技场仍落盘"),
            )
            .expect("竞技场 JSON");
            assert_eq!(saved["runs"][0]["id"], run);
        }
        if fault != Some("quality.json") {
            let saved: serde_json::Value = serde_json::from_slice(
                &std::fs::read(ud.join("quality.json")).expect("品质仍落盘"),
            )
            .expect("品质 JSON");
            assert_eq!(saved["global"]["7"], 2);
        }
        if fault != Some("pending-matches.json") {
            assert_eq!(
                read_spill(ud)["pending"][0]["record"]["sourceKey"],
                "test:9"
            );
        }
        if let Some(name) = fault {
            std::fs::remove_dir(ud.join(name)).expect("解除写入故障");
        }
        assert!(s.shutdown(), "恢复后的检查点：{fault:?}");
        drop(s);
        std::fs::remove_dir_all(wal).expect("解除临时 WAL 故障");
        let reopened = open(ud);
        assert_eq!(reopened.replay_pending_matches(), 1);
        assert_eq!(reopened.replay_pending_matches(), 0);
        assert_eq!(reopened.with_matches(|m| m.len()), 1);
        assert_eq!(reopened.with_arena(|a| a.list()[0].id.clone()), run);
        assert_eq!(reopened.with_quality(|q| q.get().unwrap()["7"]), 2);
    }
}

#[test]
fn shutdown_preserves_protected_quality_file_and_reports_unwritten_changes() {
    let dir = tempfile::tempdir().expect("临时目录");
    let ud = dir.path();
    let future = r#"{"version":99,"global":{"1":2}}"#;
    std::fs::write(ud.join("quality.json"), future).expect("未来版本文件");
    let s = open(ud);
    assert!(s.with_quality(|q| q.set(7, 2)));
    assert!(!s.shutdown(), "保护性拒写不能算新数据已保存");
    assert_eq!(
        std::fs::read_to_string(ud.join("quality.json")).unwrap(),
        future
    );
    assert_eq!(read_spill(ud)["pending"], json!([]), "其它检查点仍执行");
}

/// 可重试故障一直持续，直到这一局的累计重试次数耗尽（生产节拍约 30 s 一次，这里连投）。
fn exhaust_match_write(s: &Stores, rec: &serde_json::Value) {
    let landed = s.on_match(rec, false);
    assert!(landed.queued && !landed.appended, "{landed:?}");
    for _ in 0..hm_data::matches::pending::MAX_MATCH_WRITE_ATTEMPTS {
        s.retry_pending_matches();
    }
}

/// 重投期间有另一局失败并写 spill，尚未处理的批次必须仍在盘上（含启动重放）。
#[test]
fn retry_batch_remains_durable_when_another_match_is_queued() {
    for replay in [false, true] {
        let dir = tempfile::tempdir().expect("临时目录");
        let ud = dir.path();
        let s = open(ud);
        let wal = block_match_wal(ud);
        assert!(s.on_match(&record(1), false).queued);
        assert!(s.on_match(&record(2), false).queued);
        let s = if replay {
            drop(s);
            open(ud)
        } else {
            s
        };
        let inner = Arc::clone(&s);
        super::retry_batch_probe::set(Some(Box::new(move || {
            assert!(inner.on_match(&record(3), false).queued);
            let spill = read_spill(&inner.paths.user_data);
            let mut keys: Vec<_> = spill["pending"]
                .as_array()
                .expect("pending")
                .iter()
                .map(|p| p["record"]["sourceKey"].as_str().expect("key"))
                .collect();
            keys.sort_unstable();
            assert_eq!(keys, ["test:1", "test:2", "test:3"], "{spill}");
        })));
        assert_eq!(
            if replay {
                s.replay_pending_matches()
            } else {
                s.retry_pending_matches()
            },
            0,
        );
        super::retry_batch_probe::set(None);
        assert_eq!(
            read_spill(ud)["pending"].as_array().expect("pending").len(),
            3
        );
        std::fs::remove_dir_all(&wal).expect("解除占位");
        assert_eq!(s.retry_pending_matches(), 3);
        assert!(s.pending_match_writes_vm().is_none());
    }
}

/// 可重试故障（磁盘满 / 杀软独占 WAL）累计 40 次后，旧实现把这一局转进
/// `failed`（exhausted）就再也不投——下次启动 `replay_pending_matches` 只重投 `pending`，
/// 腾出空间、重启之后这一局仍不在战绩里。现在：启动时把 exhausted 的条目重新入队、重投即落库。
#[test]
fn exhausted_match_write_is_redelivered_on_next_start() {
    let dir = tempfile::tempdir().expect("临时目录");
    let ud = dir.path();
    {
        let s = open(ud);
        let wal = block_match_wal(ud);
        exhaust_match_write(&s, &record(1));
        let spill = read_spill(ud);
        assert_eq!(spill["pending"], json!([]), "{spill}");
        assert_eq!(
            spill["failed"][0]["reason"],
            json!("exhausted"),
            "夹具：重试次数已耗尽：{spill}"
        );
        // 故障消失（腾出空间 / 杀软放手），本会话之后没有再打新的一局
        std::fs::remove_dir_all(&wal).expect("解除占位");
        s.retry_pending_matches();
        s.shutdown();
    }
    let s = open(ud);
    s.replay_pending_matches();
    assert_eq!(s.with_matches(|m| m.len()), 1, "耗尽的那一局下次启动要落库");
    assert!(
        s.pending_match_writes_vm().is_none(),
        "{:?}",
        s.pending_match_writes_vm()
    );
}

/// 写路径恢复（本会话任一次落库成功）后自动重投 exhausted 的条目，不必等重启。
#[test]
fn exhausted_match_writes_are_redelivered_once_a_write_succeeds() {
    let dir = tempfile::tempdir().expect("临时目录");
    let ud = dir.path();
    let s = open(ud);
    let wal = block_match_wal(ud);
    exhaust_match_write(&s, &record(1));
    std::fs::remove_dir_all(&wal).expect("解除占位");
    assert!(s.on_match(&record(2), false).appended, "写盘已恢复");
    s.retry_pending_matches();
    let mut ts: Vec<i64> = s.with_matches(|m| m.list().iter().map(|r| r.ts).collect());
    ts.sort_unstable();
    assert_eq!(ts, vec![1, 2], "耗尽的那一局随后补进战绩");
    assert!(
        s.pending_match_writes_vm().is_none(),
        "{:?}",
        s.pending_match_writes_vm()
    );
}

/// 清空中断后的还原未完成（`RecoveryPending` 拒写）不计入重试次数——旧实现每次拒写 +1，
/// 还原在会话内持续失败约 20 min 后这一局就转成永久失败，还原成功了也不再落库。
#[cfg(unix)]
#[test]
fn recovery_pending_rejections_do_not_exhaust_the_match_write() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("临时目录");
    let ud = dir.path();
    let snap_backup = ud.join("matches.json.clear-restore-1");
    let wal_backup = ud.join("matches.json.wal.clear-restore-1");
    std::fs::write(&snap_backup, json!([record(1)]).to_string()).expect("写");
    std::fs::write(
        &wal_backup,
        format!("{}\n", json!({ "op": "append", "rec": record(2) })),
    )
    .expect("写");
    std::fs::write(ud.join("matches.json"), "[]").expect("写");
    std::fs::write(ud.join("matches.json.wal"), "").expect("写");
    std::fs::write(
        ud.join("matches.clear-journal.json"),
        json!({ "v": 1, "phase": "mutating", "snapshotBackup": snap_backup, "walBackup": wal_backup })
            .to_string(),
    )
    .expect("写 journal");
    std::fs::set_permissions(&wal_backup, std::fs::Permissions::from_mode(0o000)).expect("chmod");
    if std::fs::read(&wal_backup).is_ok() {
        return; // root：权限挡不住读
    }
    let s = open(ud);
    assert!(s.on_match(&record(3), false).queued);
    // 还原重试按 1 s 节流：这一串重投全部直接被拒写
    for _ in 0..hm_data::matches::pending::MAX_MATCH_WRITE_ATTEMPTS + 5 {
        s.retry_pending_matches();
    }
    let vm = s.pending_match_writes_vm().expect("有挂起");
    assert_eq!((vm.retrying, vm.failed), (1, 0), "拒写不耗尽重试：{vm:?}");
    assert!(vm.spill_error.is_some(), "回滚未完成时应报告 spill 拒写");
    assert!(
        !ud.join("pending-matches.json").exists(),
        "回滚未完成时不能写出新 spill 覆盖待还原的队列"
    );
    std::fs::set_permissions(&wal_backup, std::fs::Permissions::from_mode(0o644)).expect("chmod");
    std::thread::sleep(std::time::Duration::from_millis(1_100)); // 还原重试节流 1 s
    assert_eq!(s.retry_pending_matches(), 1);
    let keys = |stores: &Stores| -> Vec<String> {
        let mut keys: Vec<String> = stores.with_matches(|m| {
            m.list()
                .iter()
                .filter_map(|r| r.source_key.clone())
                .collect()
        });
        keys.sort();
        keys
    };
    assert_eq!(keys(&s), vec!["test:1", "test:2", "test:3"]);
    drop(s);
    let reopened = open(ud);
    assert_eq!(reopened.replay_pending_matches(), 0);
    assert_eq!(
        keys(&reopened),
        vec!["test:1", "test:2", "test:3"],
        "恢复后成功补写的记录重开仍在，且不会重复投递"
    );
}

/// 换入没成功要常驻一条存档问题，并经 `hs.restoreNotice` 首帧提示（成功也提示一次）。
#[test]
fn restore_notice_surfaces_as_store_issue_and_vm() {
    use super::{RestoreNotice, RestoreNoticeKind};
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    assert!(s.restore_notice_vm().is_none());
    s.set_restore_notice(RestoreNotice::new(
        RestoreNoticeKind::Deferred,
        0,
        1,
        Some(hm_contract::types::HostErrorVM {
            kind: hm_contract::types::ErrKind::Busy,
            detail: "rename matches.json: busy".to_string(),
        }),
        42,
    ));
    let issues = s.store_issues();
    let issue = issues
        .iter()
        .find(|i| i.store == hm_contract::types::StoreKind::Restore)
        .expect("挂一条恢复问题");
    assert_eq!(issue.detail.as_deref(), Some("deferred"));
    assert_eq!(
        issue.error.as_ref().map(|e| e.kind),
        Some(hm_contract::types::ErrKind::Busy)
    );
    let vm = serde_json::to_value(s.restore_notice_vm().expect("vm")).expect("序列化");
    assert_eq!(vm["kind"], json!("deferred"));
    assert_eq!(vm["error"]["kind"], json!("busy"));
    assert_eq!(vm["attempts"], json!(1));
    assert_eq!(vm["ts"], json!(42));
    s.set_restore_notice(RestoreNotice::new(
        RestoreNoticeKind::Applied,
        3,
        0,
        None,
        43,
    ));
    assert!(
        s.store_issues()
            .iter()
            .all(|i| i.store != hm_contract::types::StoreKind::Restore),
        "成功不挂存档问题"
    );
    assert_eq!(s.restore_notice_vm().expect("vm").files, 3);
}

/// 一次清除只留一份整库归档副本（标准 pre-clear 包里那份，不再另存
/// `matches.archive.pre-clear-*`），回滚用的 `.clear-restore-*` 清掉；pre-clear 包只留最近 3 份。
/// 旧实现每次清除永久多出两份归档（1 万条约 120 MB），从不修剪。
#[test]
fn clearing_keeps_one_archive_copy_and_prunes_old_pre_clear_packages() {
    fn files_under(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("readdir").flatten() {
            let path = entry.path();
            if path.is_dir() {
                files_under(&path, out);
            } else {
                out.push(path);
            }
        }
    }
    let dir = tempfile::tempdir().expect("临时目录");
    let ud = dir.path();
    let s = open(ud);
    assert!(s.on_match(&record(2), false).appended);
    let archived = hm_data::matches::record::sanitize_match_record(&record(1)).expect("合法");
    let archive_body = format!("{}\n", serde_json::to_string(&archived).expect("json"));
    std::fs::write(ud.join("matches.archive.jsonl"), &archive_body).expect("写归档");
    assert!(s.clear_matches().ok);
    let mut files = Vec::new();
    files_under(ud, &mut files);
    let archive_copies: Vec<&std::path::PathBuf> = files
        .iter()
        .filter(|p| std::fs::read_to_string(p).ok().as_deref() == Some(archive_body.as_str()))
        .collect();
    assert_eq!(
        archive_copies.len(),
        1,
        "只留标准包里那一份：{archive_copies:?}"
    );
    assert!(
        files
            .iter()
            .all(|p| !p.to_string_lossy().contains(".clear-restore-")),
        "恢复副本清掉：{files:?}"
    );
    for _ in 0..3 {
        std::thread::sleep(std::time::Duration::from_millis(5)); // 备份包目录名到毫秒
        assert!(s.clear_matches().ok);
    }
    let packages: Vec<std::path::PathBuf> = hm_data::fs::backup::discover_backup_dirs(ud)
        .into_iter()
        .filter(|d| d.to_string_lossy().ends_with("-pre-clear"))
        .collect();
    assert_eq!(
        packages.len(),
        hm_data::fs::backup::PRE_CLEAR_BACKUP_KEEP,
        "{packages:?}"
    );
}

/// 品质档案是未来版本（回退到旧构建）时拒写是保护——变脏后「备份」照常成功，
/// 盘上原文件原样进包、也不被覆盖；旧实现把拒写当写失败，恒回 `{ok:false,error:"write"}`。
#[test]
fn backup_succeeds_while_quality_store_refuses_writes() {
    let dir = tempfile::tempdir().expect("临时目录");
    let ud = dir.path();
    let future = r#"{"version":99,"global":{"1":2}}"#;
    std::fs::write(ud.join("quality.json"), future).expect("写");
    let s = open(ud);
    assert!(s.with_quality(|q| q.set(7, 2)), "夹具：品质变脏");
    assert!(s.with_quality(|q| q.write_blocked()), "夹具：未来版本拒写");
    let parent = tempfile::tempdir().expect("备份目录");
    let out = crate::ipc::data::backup_stores_into(&s, parent.path(), "t");
    assert_eq!(out["ok"], json!(true), "{out}");
    let pkg = std::path::PathBuf::from(out["path"].as_str().expect("path"));
    assert_eq!(
        std::fs::read_to_string(pkg.join("quality.json")).expect("原文件进包"),
        future
    );
    assert_eq!(
        std::fs::read_to_string(ud.join("quality.json")).expect("原文件"),
        future,
        "未来版本文件不被覆盖"
    );
}

/// `arena.json` 启动时读失败（杀软独占）后打过一局竞技场——拒写态不算写失败；
/// 对照：真实写失败（品质档案位置被目录占住）仍中止备份。
#[test]
fn backup_flush_skips_refusing_arena_but_fails_on_real_write_errors() {
    let dir = tempfile::tempdir().expect("临时目录");
    let ud = dir.path();
    std::fs::create_dir_all(ud.join("arena.json").join("x")).expect("占位：读 arena.json 必失败");
    let s = open(ud);
    let now = hm_data::clock::system_now_ms();
    let run_id = s.with_arena(|a| a.begin_run(Some("draft:1"), Some(now), false));
    assert!(!run_id.is_empty());
    assert!(
        s.with_arena(|a| a.is_dirty() && a.write_blocked()),
        "夹具：竞技场拒写且变脏"
    );
    assert!(s.flush_for_backup().is_ok());
    std::fs::create_dir(ud.join("quality.json")).expect("占位目录");
    assert!(s.with_quality(|q| q.set(7, 2)));
    assert!(
        matches!(s.flush_for_backup(), Err(super::BackupFlushError::Quality)),
        "真实写失败仍中止"
    );
}

/// 品质写盘失败后不再每拍（250 ms）重试——旧实现磁盘满 / 只读时每秒 4 次
/// 「建临时文件 + fsync + rename 失败」直到退出。现在 250 ms × 2ⁿ 退避、连败 3 次后停到下一次学习。
#[test]
fn quality_flush_failures_back_off_and_give_up_until_next_set() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    assert!(s.with_quality(|q| q.set(1, 2)));
    // quality.json 被一个同名目录占住：原子写的 rename 必失败
    std::fs::create_dir(dir.path().join("quality.json")).expect("占位目录");
    for _ in 0..10 {
        s.flush_dirty();
    }
    assert_eq!(
        s.with_quality(|q| q.persist_retries()),
        1,
        "退避期内不应再试"
    );
    let t0 = hm_data::clock::Clock::System.now_ms();
    s.flush_dirty_at(t0 + 300); // 第 1 次失败后等 250 ms
    assert_eq!(s.with_quality(|q| q.persist_retries()), 2);
    s.flush_dirty_at(t0 + 400); // 第 2 次失败后等 500 ms，还没到
    assert_eq!(s.with_quality(|q| q.persist_retries()), 2);
    s.flush_dirty_at(t0 + 900);
    assert_eq!(s.with_quality(|q| q.persist_retries()), 3);
    assert!(s.with_quality(|q| q.persist_gave_up()), "连败 3 次放弃");
    s.flush_dirty_at(t0 + 3_600_000);
    assert_eq!(s.with_quality(|q| q.persist_retries()), 3, "放弃后不再试");
    // 新的学习重置预算
    assert!(s.with_quality(|q| q.set(1, 3)));
    s.flush_dirty_at(t0 + 3_600_001);
    assert_eq!(s.with_quality(|q| q.persist_retries()), 1);
    std::fs::remove_dir(dir.path().join("quality.json")).expect("移除占位");
}

/// 退避从写完起算：失败的写本身比首档退避（250 ms）还慢时（Windows 上 rename 撞目录是 ERROR_ACCESS_DENIED，
/// 原子写自带 10 / 40 / 160 ms 重试），紧接着的下一拍不得再试。按写前时刻起算时这里会立刻第 2 次写，
/// 上面那条用例在 Windows runner 上就是这样红的（10 拍里试了 2 次）。
///
/// 第二拍若走墙钟 `flush_dirty()`，赌「写完到下一拍不到 250 ms」，
/// 慢机调度停顿即假红。250 ms 是生产常量（[`super::FLUSH_RETRY_BASE_MS`]），`HM_TEST_TIME_SCALE`
/// 放大测试侧等待撑不宽它，于是改走注入时刻：读回退避点，墙钟只用来夹「写前 / 写后」，
/// `sleep` 只保证「至少睡够」——机器越慢夹得越松，不会假红。
#[test]
fn quality_flush_backoff_starts_when_the_failed_write_finishes() {
    use std::sync::atomic::Ordering;
    /// 探针让失败的写至少慢这么久：须明显大于首档退避，按写前时刻起算的旧实现才分得出来。
    const SLOW_WRITE_MS: i64 = 300;
    let base = super::flush_retry_delay_ms(1);
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    assert!(s.with_quality(|q| q.set(1, 2)));
    std::fs::create_dir(dir.path().join("quality.json")).expect("占位目录");
    super::quality_io_probe::set(Some(Box::new(|| {
        std::thread::sleep(std::time::Duration::from_millis(SLOW_WRITE_MS as u64));
    })));
    let before = hm_data::clock::Clock::System.now_ms();
    s.flush_dirty();
    let after = hm_data::clock::Clock::System.now_ms();
    super::quality_io_probe::set(None);
    assert_eq!(s.with_quality(|q| q.persist_retries()), 1, "夹具：首写失败");
    let next_at = s.flush_backoff.quality_next_at.load(Ordering::Relaxed);
    // 下界：从写完起算 ≥ before + 慢写 + 250；按写前起算只有 ≈ before + 250。
    // 取两者正中（各留慢写一半的余量），时钟取整 / 微调不会把对的实现判红。
    assert!(
        next_at > before + base + SLOW_WRITE_MS / 2,
        "退避要从慢失败写完的时刻起算：next_at={next_at} before={before}"
    );
    // 上界：起算点不晚于 flush_dirty 返回
    assert!(
        next_at <= after + base,
        "退避起算点不应晚于写完返回：next_at={next_at} after={after}"
    );
    // 行为面（注入时刻，不受调度停顿影响）：写完之后、到期之前的一拍不再试，到期那一拍照常重试
    s.flush_dirty_at(next_at - 1);
    assert_eq!(
        s.with_quality(|q| q.persist_retries()),
        1,
        "慢失败写完后的下一拍仍在退避期内"
    );
    s.flush_dirty_at(next_at);
    assert_eq!(
        s.with_quality(|q| q.persist_retries()),
        2,
        "退避到期照常重试"
    );
    std::fs::remove_dir(dir.path().join("quality.json")).expect("移除占位");
}

/// 品质档案写盘（durable，含 fsync）在 `quality` 锁外——Tracker 在 `Ctx` 锁内经桥学品质
/// 不必等一把正在 fsync 的锁。三条落盘路径（防抖写盘 / 备份前冲刷 / 退出检查点）走同一条三段式。
#[test]
fn quality_flush_writes_outside_the_quality_lock() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    let hits = Arc::new(AtomicUsize::new(0));
    let held = Arc::new(AtomicUsize::new(0));
    {
        let (hits, held) = (Arc::clone(&hits), Arc::clone(&held));
        super::quality_io_probe::set(Some(Box::new(move || {
            hits.fetch_add(1, Ordering::SeqCst);
            if crate::lock_order::held_ranks().contains(&crate::lock_order::LockRank::Quality) {
                held.fetch_add(1, Ordering::SeqCst);
            }
        })));
    }
    assert!(s.with_quality(|q| q.set(1, 2)));
    s.flush_dirty_at(hm_data::clock::Clock::System.now_ms());
    assert!(s.with_quality(|q| q.set(2, 2)));
    s.flush_for_backup().expect("备份前冲刷");
    assert!(s.with_quality(|q| q.set(3, 2)));
    s.shutdown();
    super::quality_io_probe::set(None);
    assert_eq!(hits.load(Ordering::SeqCst), 3, "三次写盘都走了落盘作业");
    assert_eq!(held.load(Ordering::SeqCst), 0, "写盘时不得持 quality 锁");
    assert!(!s.with_quality(|q| q.is_dirty()));
}

/// 选秀期（`SetDraftMode` DRAFTING）`arena.json` 合并写——30 抓、每抓之后一拍（250 ms），
/// 写盘 ≤ 3 次（旧实现每拍整档 durable 重写一次 = 30 次）；离开选秀态的下一拍立即落盘；
/// 写盘那一刻不持 `arena` 锁（锁内只取快照）。
#[test]
fn arena_writes_coalesce_while_drafting_and_run_outside_the_lock() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    let hits = Arc::new(AtomicUsize::new(0));
    let held = Arc::new(AtomicUsize::new(0));
    {
        let (hits, held) = (Arc::clone(&hits), Arc::clone(&held));
        hm_data::arena::service::io_probe::set(Some(Box::new(move |state_unlocked| {
            hits.fetch_add(1, Ordering::SeqCst);
            if !state_unlocked {
                held.fetch_add(1, Ordering::SeqCst);
            }
        })));
    }
    let t0 = hm_data::clock::Clock::System.now_ms();
    s.with_arena(|a| {
        a.begin_run(Some("draft:1"), Some(t0), false);
        a.set_draft_mode(Some("DRAFTING"));
    });
    for k in 0..30_i64 {
        s.with_arena(|a| a.add_pick(&format!("PICK_{k}"), "x", None));
        s.flush_dirty_at(t0 + 250 * (k + 1));
    }
    let during = hits.load(Ordering::SeqCst);
    assert!(during <= 3, "选秀 30 抓内写盘 {during} 次（应 ≤ 3）");
    assert!(s.with_arena(|a| a.is_dirty()), "合并窗内还没落盘");
    // 选完：离开选秀态，下一拍立即落盘
    s.with_arena(|a| a.set_draft_mode(Some("ACTIVE_DRAFT_DECK")));
    s.flush_dirty_at(t0 + 250 * 31);
    assert!(!s.with_arena(|a| a.is_dirty()), "出了选秀立即落盘");
    assert_eq!(hits.load(Ordering::SeqCst), during + 1);
    let text = std::fs::read_to_string(dir.path().join("arena.json")).expect("读回");
    assert!(text.contains("PICK_29"), "30 抓都在盘上");
    // 选秀中超过合并窗照样写（崩溃最多丢一个窗口，冷启动追赶从 Arena.log 补回）
    s.with_arena(|a| {
        a.set_draft_mode(Some("DRAFTING"));
        a.add_pick("LATE", "x", None);
    });
    s.flush_dirty_at(t0 + 250 * 32);
    s.flush_dirty_at(t0 + 250 * 32 + super::ARENA_DRAFT_FLUSH_COALESCE_MS);
    assert!(!s.with_arena(|a| a.is_dirty()), "合并窗到了就写");
    hm_data::arena::service::io_probe::set(None);
    assert_eq!(held.load(Ordering::SeqCst), 0, "写盘时不得持 arena 锁");
}

/// 品质连败到放弃之前的三档退避；没有失败记账（拒写）时按第一档等。
#[test]
fn flush_retry_delay_doubles() {
    assert_eq!(super::flush_retry_delay_ms(0), 250);
    assert_eq!(super::flush_retry_delay_ms(1), 250);
    assert_eq!(super::flush_retry_delay_ms(2), 500);
    assert_eq!(
        super::flush_retry_delay_ms(hm_data::quality::QUALITY_PERSIST_MAX_RETRIES),
        1_000
    );
}

/// 落库抬战绩版本号；只有竞技场局才抬 `arenaRevision`（旧实现任何模式都抬，
/// 竞技场轮次视图因此每局都整份重建、竞技场页每局都白重拉）。
#[test]
fn on_match_appends_and_bumps_revisions() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    let landed = s.on_match(&record(1_700_000_000_000), false);
    assert!(landed.appended);
    assert_eq!(s.matches_revision(), 1);
    assert_eq!(s.arena_revision(), 0, "天梯局不抬 arenaRevision");
    assert_eq!(s.with_matches(|m| m.len()), 1);
    let mut arena = record(1_700_000_060_000);
    arena["gameType"] = json!("GT_ARENA");
    assert!(s.on_match(&arena, false).appended);
    assert_eq!(s.matches_revision(), 2);
    assert!(s.arena_revision() >= 1, "竞技场局抬 arenaRevision");
}

/// catchup 整文件重放：同一条 `sourceKey` 只进一次活动集。
#[test]
fn on_match_is_idempotent_for_catchup_replay() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    let rec = record(1_700_000_001_000);
    assert!(s.on_match(&rec, true).appended);
    let revision = s.matches_revision();
    let again = s.on_match(&rec, true);
    assert!(!again.appended, "同一 sourceKey 重放不得再追加");
    assert_eq!(s.with_matches(|m| m.len()), 1);
    assert_eq!(s.matches_revision(), revision, "无内容变化不触发列表刷新");
}

#[test]
fn invalid_record_is_permanently_failed_not_queued() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    let landed = s.on_match(&json!({ "nope": true }), false);
    assert!(landed.failed);
    assert!(!landed.queued);
    assert_eq!(s.matches_revision(), 0, "非法记录不抬版本号");
}

/// 竞技场对局里 `metaStats` 叠上当前模式 + 职业的竞技场卡牌胜率；
/// 旧实现只以 meta 版本号为键、从不合并——卡组行 tooltip 显示的是构筑 meta 或空白。
#[test]
fn arena_game_meta_merges_arena_card_winrates() {
    use hm_contract::types::ArenaMode;
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    let stat = |wr: f64| hm_data::cloud::parse::ArenaCardCloudStat {
        deck_wr: Some(wr),
        deck_n: Some(5000.0),
        ..Default::default()
    };
    s.with_cloud_state_mut_for_test(|st| {
        st.arena_ug_cards = Some(Arc::new(IndexMap::from([(
            "CS2_029".to_string(),
            stat(61.5),
        )])));
        st.arena_by_class_ug = IndexMap::from([(
            "mage".to_string(),
            IndexMap::from([("CS2_029".to_string(), stat(63.0))]).into(),
        )]);
    });
    let plain = s.meta_shard(None);
    let ug_mage = super::ArenaMetaInput {
        mode: ArenaMode::Underground,
        hero_class: Some("MAGE".to_string()),
        power_context: None,
        cloud_enabled: true,
    };
    let merged = s.meta_shard(Some(&ug_mage));
    assert_ne!(merged.rev, plain.rev, "竞技场对局换键");
    assert_eq!(merged.value["CS2_029"]["wr"], json!(63.0), "职业分表优先");
    assert_eq!(merged.value["CS2_029"]["wrN"], json!(5000));
    let ug_priest = super::ArenaMetaInput {
        hero_class: Some("PRIEST".to_string()),
        ..ug_mage.clone()
    };
    assert_eq!(
        s.meta_shard(Some(&ug_priest)).value["CS2_029"]["wr"],
        json!(61.5),
        "职业分表缺 → 全职业表"
    );
    let normal = super::ArenaMetaInput {
        mode: ArenaMode::Normal,
        ..ug_mage.clone()
    };
    assert!(
        s.meta_shard(Some(&normal)).value.get("CS2_029").is_none(),
        "普通模式不得拿地下表顶上"
    );
    let off = super::ArenaMetaInput {
        cloud_enabled: false,
        ..ug_mage.clone()
    };
    assert!(s.meta_shard(Some(&off)).value.get("CS2_029").is_none());
    assert_eq!(
        s.meta_sources_shard(Some(&ug_mage)).value["CS2_029"]["wr"],
        json!("local"),
        "叠上的那些不再挂构筑云端注记"
    );
    let before = s.meta_shard(Some(&ug_mage)).rev;
    s.bump_arena_revision();
    assert_ne!(
        s.meta_shard(Some(&ug_mage)).rev,
        before,
        "竞技场数据变了换键"
    );
}

/// 竞技场对局里 `wr` 一列只留竞技场口径——竞技场表外 / 样本不足
/// （< `ARENA_MIN_WR_SAMPLE`）的牌不再给构筑 `wr`（`wrReliable = false`，界面「—」+「竞技场样本不足」），
/// 也不再挂 Firestone 构筑注记（来源撤掉）。旧实现保留构筑值与 `cloud` 来源。
#[test]
fn arena_game_meta_drops_constructed_wr_outside_the_arena_table() {
    use hm_contract::types::ArenaMode;
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    let constructed = |wr: f64| hm_data::meta::MetaCardStats {
        wr: Some(wr),
        wr_n: Some(800.0),
        wr_reliable: Some(true),
        ..hm_data::meta::MetaCardStats::default()
    };
    let cloud = IndexMap::from([
        // 竞技场表有、样本够
        ("CS2_029".to_string(), constructed(50.0)),
        // 竞技场表有、样本不足
        ("CS2_033".to_string(), constructed(52.0)),
        // 竞技场表没有
        ("EX1_277".to_string(), constructed(48.0)),
    ]);
    s.cloud().test_merge_meta(&cloud);

    let stat = |wr: f64, n: f64| hm_data::cloud::parse::ArenaCardCloudStat {
        deck_wr: Some(wr),
        deck_n: Some(n),
        ..Default::default()
    };
    s.with_cloud_state_mut_for_test(|st| {
        st.arena_cards = Some(Arc::new(IndexMap::from([
            ("CS2_029".to_string(), stat(58.0, 5000.0)),
            ("CS2_033".to_string(), stat(70.0, 40.0)),
        ])));
    });
    assert_eq!(
        s.meta_shard(None).value["EX1_277"]["wr"],
        json!(48.0),
        "构筑对局照旧"
    );
    let normal = super::ArenaMetaInput {
        mode: ArenaMode::Normal,
        hero_class: Some("MAGE".to_string()),
        power_context: None,
        cloud_enabled: true,
    };
    let merged = s.meta_shard(Some(&normal));
    assert_eq!(
        merged.value["CS2_029"]["wr"],
        json!(58.0),
        "表内换竞技场胜率"
    );
    for id in ["CS2_033", "EX1_277"] {
        assert!(
            merged.value[id].get("wr").is_none(),
            "{id}：表外 / 样本不足不再给构筑 wr：{}",
            merged.value[id]
        );
        assert_eq!(
            merged.value[id]["wrReliable"],
            json!(false),
            "{id}：标样本不足"
        );
    }
    assert_eq!(
        merged.value["CS2_033"]["wrN"],
        json!(40),
        "样本数记竞技场的"
    );
    assert!(merged.value["EX1_277"].get("wrN").is_none());

    let sources = s.meta_sources_shard(Some(&normal));
    assert_eq!(sources.value["CS2_029"]["wr"], json!("local"));
    for id in ["CS2_033", "EX1_277"] {
        assert!(
            sources.value[id].get("wr").is_none(),
            "{id}：不再挂 Firestone 构筑注记：{}",
            sources.value
        );
    }
    assert_eq!(
        s.meta_sources_shard(None).value["EX1_277"]["wr"],
        json!("cloud"),
        "构筑对局的来源不动"
    );

    // 云统计关（没有竞技场表）：构筑 wr 同样不给，但不标样本不足（没有数据 ≠ 样本不够）
    let off = super::ArenaMetaInput {
        cloud_enabled: false,
        ..normal.clone()
    };
    let merged_off = s.meta_shard(Some(&off));
    assert!(merged_off.value["EX1_277"].get("wr").is_none());
    assert!(merged_off.value["EX1_277"].get("wrReliable").is_none());
}

/// `cloud` 与 `metaStatsSources` 两片按契约类型构造——装满每个可选字段后，生产分片（含嵌套）的键集与
/// 契约类型的字段表（Rust 真源）逐层一致。手拼 `Map` 或另写同形副本时，改键名 / 大小写会让渲染层静默缺值。
#[test]
fn production_cloud_and_meta_sources_cover_every_ts_field() {
    use hm_data::cloud::parse::{
        ArenaClassCloudStat, ConstructedArchetypeCloudStat, ConstructedSelection,
    };
    use std::collections::BTreeSet;
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    s.with_cloud_state_mut_for_test(|st| {
        st.archetypes = Some(Arc::new(IndexMap::from([(
            "pure-paladin".to_string(),
            ConstructedArchetypeCloudStat {
                wr: 55.0,
                n: 1200.0,
            },
        )])));
        st.constructed_loaded = true;
        st.constructed_format = "standard".to_string();
        st.stats_updated_at = Some(1_700_000_000_000.0);
        st.stats_fetched_at = Some(1_700_000_100_000.0);
        st.constructed_selection = Some(ConstructedSelection::Archetype {
            archetype_id: 7,
            archetype_name: "pure-paladin".to_string(),
            matched_cards: 6,
            coin_play: Some("coin".to_string()),
            opponent_class: Some("mage".to_string()),
        });
        let row = |class: &str| ArenaClassCloudStat {
            player_class: class.to_string(),
            games: 100.0,
            wins: 55.0,
            wr: 55.0,
            ..ArenaClassCloudStat::default()
        };
        st.arena_class_normal = Some(Arc::new(IndexMap::from([(
            "MAGE".to_string(),
            row("MAGE"),
        )])));
        st.arena_class_ug = Some(Arc::new(IndexMap::from([(
            "ROGUE".to_string(),
            row("ROGUE"),
        )])));
        st.degraded = true;
        // 随包原型库标注 36.x：上游主版本更高即过期（archetypesStale / archetypesPatch）
        st.upstream_constructed_patch = Some("99.0".to_string());
    });
    let cloud = s.cloud_shard(&super::CloudShardInput {
        enabled: true,
        constructed_rank: "legend".to_string(),
        constructed_time: "past-seven".to_string(),
    });
    let keys = |v: &serde_json::Value| -> BTreeSet<String> {
        v.as_object()
            .unwrap_or_else(|| panic!("应是对象：{v}"))
            .keys()
            .cloned()
            .collect()
    };
    // 字段表取 Rust 真源
    use crate::test_support::contract_fields as fields;
    use hm_contract::types as contract;
    let v = &cloud.value;
    assert_eq!(keys(v), fields::<contract::CloudVM>(), "cloud：{v}");
    assert_eq!(
        keys(&v["constructed"]),
        fields::<contract::CloudConstructedVM>()
    );
    assert_eq!(
        keys(&v["arenaClasses"]),
        fields::<contract::CloudArenaClassesVM>()
    );
    assert_eq!(
        keys(&v["arenaClasses"]["normal"][0]),
        fields::<contract::CloudArenaClassRow>()
    );
    assert_eq!(
        keys(&v["archetypes"]["pure-paladin"]),
        fields::<contract::CloudArchetypeStat>()
    );
    assert_eq!(v["constructed"]["coinPlay"], json!("coin"));
    assert_eq!(v["constructed"]["source"], json!("Firestone"));
    assert_eq!(v["archetypes"]["pure-paladin"]["n"], json!(1200));
    // 梯队行的色阶随行下发（55 → 中档），渲染层不再 wrTone(row.wr)
    assert_eq!(v["arenaClasses"]["normal"][0]["wrTone"], json!("wr-mid"));
    // 反序列化回契约类型也要成立（形状由类型决定，不靠手拼对齐）
    let typed: hm_contract::types::CloudVM =
        serde_json::from_value((**v).clone()).expect("cloud 分片是 CloudVM");
    assert_eq!(typed.degraded, Some(true));

    let full = hm_data::meta::MetaCardStats {
        wr: Some(55.0),
        wr_n: Some(500.0),
        wr_reliable: Some(true),
        mull_keep: Some(40.0),
        mull_keep_n: Some(300.0),
        mull_keep_reliable: Some(true),
        mull_wr: Some(52.0),
        mull_wr_n: Some(300.0),
        mull_wr_reliable: Some(true),
        ..hm_data::meta::MetaCardStats::default()
    };
    s.cloud()
        .test_merge_meta(&IndexMap::from([("CS2_029".to_string(), full)]));

    let sources = s.meta_sources_shard(None);
    assert_eq!(
        keys(&sources.value["CS2_029"]),
        fields::<contract::MetaStatSourceEntry>(),
        "metaStatsSources：{}",
        sources.value
    );
    let typed: IndexMap<String, hm_contract::types::MetaStatSourceEntry> =
        serde_json::from_value((*sources.value).clone()).expect("是 MetaStatSourceEntry 表");
    assert_eq!(
        typed["CS2_029"].wr,
        Some(hm_contract::types::MetaStatSource::Cloud)
    );
}

#[test]
fn meta_and_cloud_shards_are_stable_across_frames() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    // 键没变 → 同一个 revision、同一个 Arc（不深拷贝）
    let (a, b) = (s.meta_shard(None), s.meta_shard(None));
    assert_eq!(a.rev, b.rev);
    assert!(std::sync::Arc::ptr_eq(&a.value, &b.value));
    let (c, d) = (s.cloud_shard_enabled(false), s.cloud_shard_enabled(false));
    assert_eq!(c.rev, d.rev);
    assert!(std::sync::Arc::ptr_eq(&c.value, &d.value));
    // 云关闭且没有原型过期信息时整块缺省
    assert!(c.value.is_null() || c.value.is_object());
    // 输入键变了（云开关）→ 新 revision
    assert_ne!(s.cloud_shard_enabled(true).rev, c.rev);
    // 本地 meta 重载 → 新 revision
    s.reload_local_meta();

    assert_ne!(s.meta_shard(None).rev, a.rev);
}

/// `MatchLite::shares_deck_list` 是 `matches_share_deck_list` 的「指纹预算好」版本，
/// 两者在同一组输入上必须给同一答案——否则把指纹搬到锁外就改了口径。
#[test]
fn shares_deck_list_matches_the_core_predicate() {
    use hm_core::deckstring::{deck_list_fingerprint, matches_share_deck_list};

    const A: &str = "AAECAa0GAewHAoYIicMCAA==";
    const A_SHARE: &str = "### 我的卡组\n# 职业：德鲁伊\nAAECAa0GAewHAoYIicMCAA==\n# 1x 蓝腮战士";
    const B: &str = "AAECAa0GAAGGCAA=";
    // 解不开的码：`deck_list_fingerprint` 返回 None，只剩逐字相等那一条路
    const JUNK: &str = "not-a-deck-code";

    let row = |code: Option<&str>| super::MatchLite {
        deck_fingerprint: deck_list_fingerprint(code),
        deck_code: code.map(str::to_owned),
        opp_name: None,
        opp_class: None,
        result: "WON".to_string(),
        game_type: None,
    };
    let cases: [(Option<&str>, &str); 8] = [
        (Some(A), A),       // 逐字相等
        (Some(A_SHARE), A), // 码不同、牌表相同（分享文本）
        (Some(A), A_SHARE), // 反向
        (Some(B), A),       // 另一套牌
        (None, A),          // 旧记录没有卡组码
        (Some(""), A),      // 空码
        (Some(JUNK), JUNK), // 两边都解不开，但逐字相等
        (Some(JUNK), A),    // 解不开且不相等
    ];
    for (stored, current) in cases {
        let expected = matches_share_deck_list(stored, Some(current));
        let actual =
            row(stored).shares_deck_list(current, deck_list_fingerprint(Some(current)).as_deref());
        assert_eq!(actual, expected, "stored={stored:?} current={current}");
    }
    // 自证扫描面：这组输入里真假两种答案都出现过，不是「全 false 也全过」
    assert!(cases
        .iter()
        .any(|(stored, current)| matches_share_deck_list(*stored, Some(current))));
    assert!(cases
        .iter()
        .any(|(stored, current)| !matches_share_deck_list(*stored, Some(current))));
}

#[test]
fn cards_db_vm_has_contract_fields() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    let vm = serde_json::to_value(s.cards_db_vm()).expect("序列化");
    assert!(vm.get("status").is_some());
    assert!(vm.get("locale").is_some());
    assert_eq!(vm["count"], json!(0));
}

#[test]
fn settings_snapshot_maps_to_cloud_slice() {
    let snap = SettingsSnapshot {
        constructed_rank: "legend".to_string(),
        constructed_time: "past-seven".to_string(),
        bg_mmr_slice: "mmr-100".to_string(),
        bg_time_slice: "past-three".to_string(),
        // 竞技场的拼写与构筑不同：`past-7` 而不是 `past-seven`（后者 403）
        arena_time_slice: "past-7".to_string(),
        ..SettingsSnapshot::default()
    };
    let slice = snap.cloud_slice();
    assert_eq!(slice.constructed_rank, "legend");
    assert_eq!(slice.constructed_time, "past-seven");
    assert_eq!(slice.bg_time_slice, "past-three");
    assert_eq!(slice.arena_time_slice.as_deref(), Some("past-7"));
    // 非法值回落默认
    let bad = SettingsSnapshot {
        constructed_rank: "nope".to_string(),
        ..SettingsSnapshot::default()
    };
    assert_eq!(bad.cloud_slice().constructed_rank, "legend-diamond");
}

/// 构筑刷新键：切片段变化只重拉，牌表 / 环境 / 职业变化才作废旧云数据。
#[test]
fn constructed_refresh_debounces_and_invalidates_by_identity() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    s.apply_cloud_settings(&SettingsSnapshot {
        cloud_stats_enabled: true,
        ..Default::default()
    });
    let input = |cards: &[&str], coin: Option<&str>, format: &str| ConstructedInput {
        preferred_card_ids: cards.iter().map(|c| (*c).to_string()).collect(),
        mulligan: hm_data::cloud::parse::constructed_mulligan_slice_from(coin, None),
        format: format.to_string(),
        hero_class: "MAGE".to_string(),
        ..ConstructedInput::default()
    };
    // 装一份「已经刷过」的云状态，好看出作废
    s.with_cloud_state_mut_for_test(|st| {
        st.constructed_loaded = true;
        st.stats_fetched_at = Some(1.0);
    });

    assert!(
        s.schedule_constructed_refresh(input(&["A"], None, "standard"), 1_000),
        "首次必排"
    );
    assert!(
        !s.schedule_constructed_refresh(input(&["A"], None, "standard"), 1_000),
        "键没变不重排"
    );
    // 合并窗：500 ms 之前不到期
    assert!(!s.constructed_refresh_due(1_400));
    assert!(s.constructed_refresh_due(1_500));
    assert!(!s.constructed_refresh_due(9_999), "到期只消费一次");

    // 切片变更保留通用胜率，但上一先后手的留牌指标必须在请求前撤下。
    let loaded = input(&["A"], None, "standard");
    s.with_cloud_state_mut_for_test(|st| {
        st.constructed_loaded = true;
        st.constructed_meta_input = Some(loaded.clone());
    });
    s.cloud().test_merge_meta(&IndexMap::from([(
        "A".into(),
        hm_data::meta::MetaCardStats {
            wr: Some(55.0),
            mull_keep: Some(70.0),
            mull_keep_n: Some(800.0),
            mull_keep_reliable: Some(true),
            ..Default::default()
        },
    )]));
    let before = s.cloud_snapshot();
    assert!(before.constructed_context_matches(&loaded));
    let next = input(&["A"], Some("coin"), "standard");
    assert!(s.schedule_constructed_refresh(next.clone(), 2_000));
    let after = s.cloud_snapshot();
    assert!(after.meta_revision > before.meta_revision);
    assert_eq!(
        after.arena_revision, before.arena_revision,
        "构筑切片不作废竞技场评分缓存"
    );
    assert_eq!(after.meta.get("A").and_then(|m| m.wr), Some(55.0));
    assert_eq!(after.meta.get("A").and_then(|m| m.mull_keep), None);
    assert!(!after.constructed_context_matches(&next));
    assert_eq!(before.meta.get("A").and_then(|m| m.mull_keep), Some(70.0));
    assert!(
        s.with_cloud_state(|st| st.constructed_loaded),
        "先后手变化不该丢旧云数据"
    );

    // 牌表变化：作废
    assert!(s.schedule_constructed_refresh(input(&["B"], Some("coin"), "standard"), 3_000));
    assert!(
        s.with_cloud_state(|st| !st.constructed_loaded && st.stats_fetched_at.is_none()),
        "牌表变化要作废旧云数据"
    );
    s.cloud().test_set_refreshing(true);
    assert!(
        !s.constructed_refresh_due(4_000),
        "已有刷新时不能消费补刷请求"
    );
    let _ = s.cloud().refresh(s.http().as_ref(), 5_000);
    s.cloud().test_set_refreshing(false);
    assert!(!s.constructed_refresh_due(5_400));
    assert!(s.constructed_refresh_due(5_500), "旧轮结束后补刷最新请求");
}

/// 落库前按此刻的 meta 给起手逐张写调度建议（悬浮层留牌徽章同口径）。
/// 云端构筑没匹配到原型（跨原型聚合）时，云端来源的留牌率不当建议；匹配到原型后 ≥55 留、
/// ≤45 换；没数据的牌不给；换入的牌不写。
#[test]
fn mulligan_advice_snapshot_follows_meta_trust() {
    use hm_contract::mulligan::{MatchMulligan, MatchMulliganCard, MulliganAdvice};
    use hm_contract::types::MatchRecord;
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    test_load_cards(
        &s,
        &json!([
            { "id": "CS2_029", "dbfId": 315, "name": "Fireball", "cost": 4, "rarity": "FREE" },
            { "id": "EX1_066", "dbfId": 906, "name": "Ooze", "cost": 2, "rarity": "COMMON" }
        ]),
    );
    let input = ConstructedInput {
        preferred_card_ids: vec!["CS2_029".into(), "EX1_066".into()],
        format: "standard".into(),
        hero_class: "MAGE".into(),
        deck_fingerprint: hm_core::deckstring::deck_list_fingerprint(Some(&deck_code(vec![
            (315, 2),
            (906, 2),
        ]))),
        mulligan: hm_data::cloud::parse::constructed_mulligan_slice_from(
            Some("play"),
            Some("ROGUE"),
        ),
    };
    let stat = |keep: f64| hm_data::meta::MetaCardStats {
        mull_keep: Some(keep),
        mull_keep_n: Some(800.0),
        mull_keep_reliable: Some(true),
        ..hm_data::meta::MetaCardStats::default()
    };
    let mut cloud = IndexMap::new();
    cloud.insert("CS2_029".to_string(), stat(70.0));
    cloud.insert("EX1_066".to_string(), stat(30.0));
    s.cloud().test_merge_meta(&cloud);
    let card = |id: &str| MatchMulliganCard {
        card_id: id.to_string(),
        name: id.to_string(),
        advice: None,
    };
    let rec = || MatchRecord {
        ts: 1,
        result: "WON".to_string(),
        game_type: Some("GT_RANKED".into()),
        deck_code: Some(deck_code(vec![(315, 2), (906, 2)])),
        my_class: Some("MAGE".into()),
        opp_class: Some("ROGUE".into()),
        coin_play: Some(hm_contract::types::CoinPlay::Play),
        mulligan: Some(MatchMulligan {
            initial: vec![card("CS2_029"), card("EX1_066"), card("NO_DATA_1")],
            replaced: vec![card("EX1_066")],
            final_hand: vec![card("CS2_029"), card("NO_DATA_1"), card("CS2_029")],
            coin: false,
        }),
        ..MatchRecord::default()
    };
    let advice_of = |r: &MatchRecord| -> Vec<Option<MulliganAdvice>> {
        r.mulligan
            .as_ref()
            .map(|m| m.initial.iter().map(|c| c.advice).collect())
            .unwrap_or_default()
    };

    let mut aggregate = rec();
    s.attach_mulligan_advice(&mut aggregate);
    assert_eq!(
        advice_of(&aggregate),
        vec![None, None, None],
        "跨原型聚合不给建议"
    );

    s.with_cloud_state_mut_for_test(|state| {
        state.constructed_meta_input = Some(input.clone());
        state.constructed_input = input.clone();
        state.constructed_selection = Some(hm_data::cloud::parse::ConstructedSelection::Archetype {
            archetype_id: 7,
            archetype_name: "test".to_string(),
            matched_cards: 12,
            coin_play: None,
            opponent_class: None,
        })
    });
    let mut matched = rec();
    s.attach_mulligan_advice(&mut matched);
    assert_eq!(
        advice_of(&matched),
        vec![Some(MulliganAdvice::Keep), Some(MulliganAdvice::Swap), None]
    );
    let m = matched.mulligan.as_ref().expect("有调度记录");
    assert!(
        m.final_hand.iter().all(|c| c.advice.is_none()),
        "建议只写起手"
    );

    for changed in [
        "deck",
        "opponent",
        "coin",
        "unknown-coin",
        "class",
        "format",
        "missing-code",
    ] {
        let mut stale = rec();
        match changed {
            "deck" => stale.deck_code = Some(deck_code(vec![(315, 2)])),
            "opponent" => stale.opp_class = Some("DRUID".into()),
            "coin" => stale.coin_play = Some(hm_contract::types::CoinPlay::Coin),
            "unknown-coin" => stale.coin_play = None,
            "class" => stale.my_class = Some("DRUID".into()),
            "format" => stale.format_type = Some("FT_WILD".into()),
            _ => stale.deck_code = None,
        }
        s.attach_mulligan_advice(&mut stale);
        assert_eq!(
            advice_of(&stale),
            vec![None, None, None],
            "迟到记录不能借当前云统计：{changed}"
        );
    }
    // 下一请求不是已加载来源：只更新 scheduled input 也不能冒充本局已加载统计。
    s.with_cloud_state_mut_for_test(|state| {
        let mut old = input.clone();
        old.mulligan.opponent_class = Some("DRUID".into());
        state.constructed_meta_input = Some(old);
    });
    let mut pending = rec();
    s.attach_mulligan_advice(&mut pending);
    assert_eq!(advice_of(&pending), vec![None, None, None]);

    // 没有调度记录的战绩原样返回
    let mut plain = MatchRecord {
        ts: 2,
        result: "LOST".to_string(),
        ..MatchRecord::default()
    };
    s.attach_mulligan_advice(&mut plain);
    assert!(plain.mulligan.is_none());
}

/// 刷新卡库（同路径重载本地 meta）保留已合并的云 meta；换牌表作废时才退回纯本地。
#[test]
fn reload_local_meta_keeps_cloud_until_deck_invalidates() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    s.reload_local_meta();
    let mut cloud = indexmap::IndexMap::new();
    cloud.insert(
        "CLOUD_ONLY_1".to_string(),
        hm_data::meta::MetaCardStats {
            wr: Some(61.0),
            wr_n: Some(500.0),
            wr_reliable: Some(true),
            ..hm_data::meta::MetaCardStats::default()
        },
    );
    s.cloud().test_merge_meta(&cloud);
    let wr = |s: &Stores| s.with_meta(|m| m.get("CLOUD_ONLY_1").and_then(|st| st.wr));
    assert_eq!(wr(&s), Some(61.0));
    s.reload_local_meta(); // refresh-cards
    assert_eq!(wr(&s), Some(61.0), "刷新卡库不丢云 meta");
    assert!(s.set_meta_demo_mode(true));
    assert_eq!(wr(&s), Some(61.0), "切演示模式不丢云 meta");
    let input = |card: &str| ConstructedInput {
        preferred_card_ids: vec![card.to_string()],
        mulligan: hm_data::cloud::parse::constructed_mulligan_slice_from(None, None),
        format: "standard".to_string(),
        hero_class: "MAGE".to_string(),
        ..ConstructedInput::default()
    };
    assert!(s.schedule_constructed_refresh(input("A"), 1_000));
    assert!(s.schedule_constructed_refresh(input("B"), 2_000));
    assert_eq!(wr(&s), None, "牌表变化作废云 meta");
}

/// 没有本帧候选、也没有可回放的上一帧：三选一直接缺省，不打分。
#[test]
fn arena_offer_is_absent_without_memory_candidates() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    assert!(s
        .build_arena_offer(&super::ArenaOfferInput::default(), true)
        .is_none());
    let only_scene = super::ArenaOfferInput {
        scene: Some("DRAFT".to_string()),
        ..super::ArenaOfferInput::default()
    };
    assert!(s.build_arena_offer(&only_scene, true).is_none());
}

/// 选秀帧识别到赛制后，按本帧赛制评分。启动时尚无赛制信号则沿用普通表优先。
#[test]
fn arena_offer_uses_the_selected_mode_when_the_log_lags() {
    use hm_contract::types::{ArenaMode, ArenaStatsMode};

    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    test_load_cards(
        &s,
        &json!([
            { "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4 },
            { "id": "CS2_033", "dbfId": 395, "name": "水元素", "cost": 4 },
            { "id": "CS2_024", "dbfId": 662, "name": "寒冰箭", "cost": 2 }
        ]),
    );
    let stat = |wr: f64| hm_data::cloud::parse::ArenaCardCloudStat {
        deck_wr: Some(wr),
        deck_n: Some(5000.0),
        ..Default::default()
    };
    s.with_cloud_state_mut_for_test(|st| {
        st.arena_cards = Some(Arc::new(IndexMap::from([(
            "CS2_029".to_string(),
            stat(52.0),
        )])));
        st.arena_ug_cards = Some(Arc::new(IndexMap::from([(
            "CS2_029".to_string(),
            stat(66.0),
        )])));
    });
    s.with_arena(|a| {
        a.begin_run(Some("draft:9"), Some(1), false);
    });
    let offer = s
        .build_arena_offer(
            &ArenaOfferInput {
                choices: Some(vec!["CS2_029".into(), "CS2_033".into(), "CS2_024".into()]),
                scene: Some("DRAFT".into()),
                ..ArenaOfferInput::default()
            },
            true,
        )
        .expect("有候选");
    assert_eq!(
        offer.stats_mode,
        Some(ArenaStatsMode::Normal),
        "模式未知：普通表优先"
    );
    assert_eq!(offer.cards[0].wr, Some(52.0));

    let score_frame = |underground_active, with_choices: bool| {
        let reader_frame = hm_memory::Frame {
            attached: true,
            arena_draft: Some(hm_memory::protocol::ArenaDraft {
                underground_active,
                choices: with_choices
                    .then(|| vec!["CS2_029".into(), "CS2_033".into(), "CS2_024".into()]),
                ..Default::default()
            }),
            ..Default::default()
        };
        let hs = crate::app::EngineHsInput {
            scene: Some("DRAFT".into()),
            mem_reader: Some(crate::engine::frame_to_mem_reader(&reader_frame)),
            ..Default::default()
        };
        s.build_arena_offer(&crate::app::arena_offer_input(&hs), true)
    };
    s.with_arena(|arena| arena.add_pick("CS2_029", "火球术", Some(2)));
    assert!(
        score_frame(Some(false), true).is_none(),
        "首次确认普通赛制时保留上一抓的去重记录"
    );
    let underground = score_frame(Some(true), true).expect("地下场有候选");
    assert_eq!(underground.stats_mode, Some(ArenaStatsMode::Underground));
    assert_eq!(underground.cards[0].wr, Some(66.0));
    let missed_mode = score_frame(None, true).expect("短暂漏读赛制，仍有候选");
    assert_eq!(missed_mode.stats_mode, Some(ArenaStatsMode::Underground));
    assert_eq!(missed_mode.cards[0].wr, Some(66.0));
    assert!(
        score_frame(Some(false), false).is_none(),
        "切换赛制时不能回放地下候选"
    );
    let normal = score_frame(Some(false), true).expect("普通场有候选");
    assert_eq!(normal.stats_mode, Some(ArenaStatsMode::Normal));
    assert_eq!(normal.cards[0].wr, Some(52.0));
    assert!(s.with_arena(|a| a.set_current_mode(ArenaMode::Underground, None)));
    let normal = score_frame(Some(false), true).expect("日志仍停在另一种赛制");
    assert_eq!(normal.stats_mode, Some(ArenaStatsMode::Normal));
    assert_eq!(normal.cards[0].wr, Some(52.0));
    assert_eq!(
        s.with_arena(|a| a.current().and_then(|run| run.mode)),
        Some(ArenaMode::Underground),
        "当前选秀帧不能改写另一种赛制的存档"
    );

    let begin = |key: &str, ts| {
        s.on_arena_event(
            &hm_core::log::arena::ArenaEvent::Begin {
                run_key: Some(key.to_owned()),
                ts: Some(ts),
            },
            false,
        )
    };
    assert!(begin("draft:10", 3));
    assert!(s.with_arena(|a| a.set_current_mode(ArenaMode::Normal, None)));
    let normal = score_frame(Some(false), true).expect("另一轮为普通竞技场");
    assert_eq!(normal.cards[0].wr, Some(52.0));

    assert!(begin("draft:9", 4));
    assert!(
        score_frame(None, false).is_none(),
        "切回已有轮次时不能回放上一轮的候选"
    );
    let resumed = score_frame(None, true).expect("旧轮恢复后仍可从存档确定赛制");
    assert_eq!(resumed.stats_mode, Some(ArenaStatsMode::Underground));
    assert_eq!(resumed.cards[0].wr, Some(66.0));

    s.with_arena(|arena| arena.add_pick("CS2_029", "火球术", Some(5)));
    begin("draft:9", 6);
    assert!(
        score_frame(None, true).is_none(),
        "同轮重复开始信号仍保留已选候选的去重状态"
    );

    s.with_cloud_state_mut_for_test(|state| state.arena_cards = None);
    let normal = score_frame(Some(false), true).expect("普通表无样本时仍保留选项");
    assert_eq!(normal.stats_mode, Some(ArenaStatsMode::Normal));
    assert!(normal.cards[0].wr.is_none());
}

/// 选英雄时，皮肤按卡库职业或英雄编号查职业胜率。三名候选都达到样本门槛后才比较推荐。
#[test]
fn hero_choice_offer_uses_class_winrates() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    test_load_cards(
        &s,
        &json!([
            { "id": "HERO_01q", "dbfId": 1, "name": "冬天爷爷麦格尼", "cost": 0,
              "type": "HERO", "cardClass": "WARRIOR" },
            { "id": "HERO_09aa", "dbfId": 2, "name": "勇士泰兰德", "cost": 0,
              "type": "HERO", "cardClass": "PRIEST" }
        ]),
    );
    let row = |class: &str, wr: f64| hm_data::cloud::parse::ArenaClassCloudStat {
        player_class: class.to_string(),
        games: 2000.0,
        wins: wr * 20.0,
        wr,
        ..hm_data::cloud::parse::ArenaClassCloudStat::default()
    };
    s.with_cloud_state_mut_for_test(|st| {
        st.arena_class_normal = Some(Arc::new(IndexMap::from([
            ("warrior".to_string(), row("warrior", 49.5)),
            ("priest".to_string(), row("priest", 53.1)),
        ])));
    });
    s.with_arena(|a| {
        a.begin_run(Some("draft:9536685330"), Some(1), false);
    });
    let offer = s
        .build_arena_offer(
            &ArenaOfferInput {
                // HERO_04bs 不在卡库：按编号归到圣骑士，职业表里没有 → 不给胜率
                choices: Some(vec![
                    "HERO_01q".into(),
                    "HERO_09aa".into(),
                    "HERO_04bs".into(),
                ]),
                scene: Some("DRAFT".into()),
                ..ArenaOfferInput::default()
            },
            true,
        )
        .expect("英雄三选一也给候选");
    let wr: Vec<Option<f64>> = offer.cards.iter().map(|c| c.wr).collect();
    assert_eq!(wr, vec![Some(49.5), Some(53.1), None]);
    assert_eq!(offer.cards[1].n, Some(2000));
    assert_eq!(offer.cards[1].name, "勇士泰兰德");
    let best: Vec<bool> = offer
        .cards
        .iter()
        .map(|c| c.recommended == Some(true))
        .collect();
    assert_eq!(best, vec![false, true, false]);
}

/// 三名候选英雄全部达到样本门槛时，推荐标记落在职业胜率最高的一张。
#[test]
fn hero_choice_offer_recommends_best_when_all_three_meet_sample() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    test_load_cards(
        &s,
        &json!([
            { "id": "HERO_01q", "dbfId": 1, "name": "冬天爷爷麦格尼", "cost": 0,
              "type": "HERO", "cardClass": "WARRIOR" },
            { "id": "HERO_09aa", "dbfId": 2, "name": "勇士泰兰德", "cost": 0,
              "type": "HERO", "cardClass": "PRIEST" },
            { "id": "HERO_04bs", "dbfId": 3, "name": "圣光乌瑟尔", "cost": 0,
              "type": "HERO", "cardClass": "PALADIN" }
        ]),
    );
    let row = |class: &str, wr: f64| hm_data::cloud::parse::ArenaClassCloudStat {
        player_class: class.to_string(),
        games: 2000.0,
        wins: wr * 20.0,
        wr,
        ..hm_data::cloud::parse::ArenaClassCloudStat::default()
    };
    s.with_cloud_state_mut_for_test(|st| {
        st.arena_class_normal = Some(Arc::new(IndexMap::from([
            ("warrior".to_string(), row("warrior", 49.5)),
            ("priest".to_string(), row("priest", 53.1)),
            ("paladin".to_string(), row("paladin", 51.2)),
        ])));
    });
    s.with_arena(|a| {
        a.begin_run(Some("draft:9536685331"), Some(1), false);
    });
    let offer = s
        .build_arena_offer(
            &ArenaOfferInput {
                choices: Some(vec![
                    "HERO_01q".into(),
                    "HERO_09aa".into(),
                    "HERO_04bs".into(),
                ]),
                scene: Some("DRAFT".into()),
                ..ArenaOfferInput::default()
            },
            true,
        )
        .expect("三名英雄都有样本时给推荐");
    let best: Vec<bool> = offer
        .cards
        .iter()
        .map(|c| c.recommended == Some(true))
        .collect();
    assert_eq!(best, vec![false, true, false]);
}

/// 传说组三选一（带礼包子卡）接上整组分——父卡挂整组均分 / 最低分，
/// 推荐按整组分走（父卡 A 逐张最强、配套弱，推荐落在整组更好的 B）。
#[test]
fn legendary_group_offer_carries_group_scores() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    test_load_cards(
        &s,
        &json!([
            { "id": "LEG_A", "dbfId": 1, "name": "传说 A", "cost": 5 },
            { "id": "LEG_B", "dbfId": 2, "name": "传说 B", "cost": 5 },
            { "id": "LEG_C", "dbfId": 3, "name": "传说 C", "cost": 5 },
            { "id": "A_1", "dbfId": 4, "name": "A1", "cost": 1 },
            { "id": "B_1", "dbfId": 5, "name": "B1", "cost": 1 },
            { "id": "C_1", "dbfId": 6, "name": "C1", "cost": 1 }
        ]),
    );
    let stat = |wr: f64| hm_data::cloud::parse::ArenaCardCloudStat {
        deck_wr: Some(wr),
        deck_n: Some(5000.0),
        in_starting_deck: Some(5000.0),
        ..Default::default()
    };
    s.with_cloud_state_mut_for_test(|st| {
        st.arena_cards = Some(Arc::new(IndexMap::from([
            ("LEG_A".to_string(), stat(62.0)),
            ("A_1".to_string(), stat(44.0)),
            ("LEG_B".to_string(), stat(58.0)),
            ("B_1".to_string(), stat(57.0)),
            ("LEG_C".to_string(), stat(55.0)),
            ("C_1".to_string(), stat(50.0)),
        ])));
    });
    s.with_arena(|a| {
        a.begin_run(Some("draft:4"), Some(1), false);
    });
    let offer = s
        .build_arena_offer(
            &ArenaOfferInput {
                choices: Some(vec!["LEG_A".into(), "LEG_B".into(), "LEG_C".into()]),
                packages: Some(vec![
                    vec!["A_1".into()],
                    vec!["B_1".into()],
                    vec!["C_1".into()],
                ]),
                scene: Some("DRAFT".into()),
                ..ArenaOfferInput::default()
            },
            true,
        )
        .expect("有候选");
    let card = |id: &str| {
        offer
            .cards
            .iter()
            .find(|c| c.card_id == id)
            .expect(id)
            .clone()
    };
    assert_eq!(card("LEG_A").package_avg, Some(53.0));
    assert_eq!(card("LEG_A").package_min, Some(44.0));
    assert_eq!(card("LEG_B").package_avg, Some(57.5));
    assert_eq!(card("LEG_B").package_size, Some(2));
    assert_eq!(card("LEG_B").recommended, Some(true), "推荐按整组分");
    assert!(card("LEG_A").recommended.is_none());
    assert!(card("A_1").package_avg.is_none(), "子卡不挂整组分");
}

/// 地下竞技场重抽中，`hs.arenaRedraft` 给当前牌组按云端分从低到高的整副排序，
/// 最低的 5 张标「可考虑替换」；不在重抽中时缺省。
#[test]
fn redraft_ranks_the_current_deck_while_redrafting() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    let stat = |wr: f64| hm_data::cloud::parse::ArenaCardCloudStat {
        deck_wr: Some(wr),
        deck_n: Some(5000.0),
        in_starting_deck: Some(5000.0),
        ..Default::default()
    };
    s.with_cloud_state_mut_for_test(|st| {
        st.arena_ug_cards = Some(Arc::new(IndexMap::from([
            ("W1".to_string(), stat(41.0)),
            ("W2".to_string(), stat(42.0)),
            ("W3".to_string(), stat(43.0)),
            ("W4".to_string(), stat(44.0)),
            ("M1".to_string(), stat(50.0)),
            ("S1".to_string(), stat(60.0)),
        ])));
    });
    s.with_arena(|a| {
        a.begin_run(Some("draft:5"), Some(1), false);
        for id in ["S1", "W3", "M1", "W1", "W1", "W4", "W2", "NODATA"] {
            a.add_pick(id, id, None);
        }
    });
    s.bump_arena_revision();
    assert!(s.arena_redraft(true).is_none(), "不在重抽中时缺省");

    s.with_arena(|a| a.begin_redraft(Some(2)));
    s.bump_arena_revision();
    let vm = s.arena_redraft(true).expect("重抽中给整副排序");
    let run_id = s
        .with_arena(|a| a.current().map(|r| r.id.clone()))
        .expect("进行中");
    assert_eq!(vm.run_id, run_id);
    assert_eq!(vm.replace_n, 5);
    assert_eq!(
        vm.stats_mode,
        Some(hm_contract::types::ArenaStatsMode::Underground)
    );
    let rows: Vec<(&str, i64, Option<i64>)> = vm
        .cards
        .iter()
        .map(|c| (c.card_id.as_str(), c.count, c.replace_count))
        .collect();
    assert_eq!(
        rows,
        vec![
            ("W1", 2, Some(2)),
            ("W2", 1, Some(1)),
            ("W3", 1, Some(1)),
            ("W4", 1, Some(1)),
            ("M1", 1, None),
            ("S1", 1, None),
            ("NODATA", 1, None),
        ]
    );
    assert!(s.arena_redraft(false).is_none(), "云统计关着没有分可排");
}

/// Decks.log 排队开局码「解码 → 权威牌集整表替换」（规格 D3 / N03 优先级 2）。
/// 卡库未就绪时只记码、挂起；卡库就绪（`retry_pending_arena_decks`）后重投，轮次牌组换成
/// 开局码的牌表——内存侧车关着时，这是漏抓 / 礼包子卡 / 重抽后牌组得到纠正的唯一来源。
/// 旧实现只把码记到轮次上，`apply_queued_arena_deck` 生产不可达。
#[test]
fn queued_arena_deckstring_becomes_the_authoritative_deck() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    s.with_arena(|a| {
        a.begin_run(Some("draft:42"), Some(100), false);
        a.add_pick("CS2_029", "火球术", Some(110));
    });
    let code = deck_code(vec![(315, 2), (395, 3)]);
    assert!(s.bind_arena_queue_deck("42", &code), "码先记到轮次上");
    let run = s.with_arena(|a| a.current().cloned()).expect("轮次");
    assert_eq!(run.deck_codes, Some(vec![code.clone()]));
    assert!(run.deck.is_none(), "卡库没就绪：解不全，不许拿残缺牌表覆盖");
    test_load_cards(
        &s,
        &json!([
            { "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4, "rarity": "FREE" },
            { "id": "CS2_033", "dbfId": 395, "name": "水元素", "cost": 4, "rarity": "FREE" }
        ]),
    );
    let rev = s.arena_revision();
    assert!(s.retry_pending_arena_decks(), "卡库就绪后重投");
    assert!(s.arena_revision() > rev, "抬 arenaRevision");
    let run = s.with_arena(|a| a.current().cloned()).expect("轮次");
    let deck: Vec<(String, i64)> = run
        .deck
        .unwrap_or_default()
        .into_iter()
        .map(|e| (e.card_id, e.count))
        .collect();
    assert_eq!(
        deck,
        vec![("CS2_029".to_string(), 2), ("CS2_033".to_string(), 3)],
        "竞技场不限张数：3 张水元素照记"
    );
    assert_eq!(run.picks.len(), 5, "选牌流水按权威牌集对齐");
    // 卡库已就绪时直接落：新一轮的码一到就替换
    s.with_arena(|a| {
        a.begin_run(Some("draft:43"), Some(200), false);
    });
    assert!(s.bind_arena_queue_deck("43", &deck_code(vec![(315, 1)])));
    let run = s.with_arena(|a| a.current().cloned()).expect("轮次");
    assert_eq!(run.deck.map(|d| d.len()), Some(1));
}

/// 竞技场开局码的备牌区（E.T.C. 的乐队、贝阿特丽克丝的并入随从）落到轮次上，
/// 按随包 deckModel.json 标出并入份数；`ArenaRun.deck` 存并入前的主牌区。用户裁决：并入类按份数并进
/// 轮次行的牌表（逐抓评分 / 套分同口径），不进牌库的乐队单列；轮次行给竞技场页补好卡名 / 主人名。
/// 牌表必须包含备牌区，不能只解析主牌区或将备牌区单列后遗漏合并。
#[test]
fn arena_opening_code_sideboards_reach_the_run_and_the_row() {
    use hm_core::deckstring::{encode_deckstring, DeckDefinition, SideboardCard};
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    test_load_cards(
        &s,
        &json!([
            { "id": "ETC_080", "dbfId": 90749, "name": "乐队经理", "cost": 3, "rarity": "LEGENDARY" },
            { "id": "JAIL_397", "dbfId": 126621, "name": "贝阿特丽克丝", "cost": 5, "rarity": "LEGENDARY" },
            { "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4, "rarity": "FREE" },
            { "id": "SB_DRUM", "dbfId": 900001, "name": "鼓手", "cost": 2, "rarity": "FREE" },
            { "id": "SB_GUITAR", "dbfId": 900002, "name": "吉他手", "cost": 3, "rarity": "FREE" },
            { "id": "SB_MINI", "dbfId": 900003, "name": "小随从", "cost": 2, "rarity": "FREE" }
        ]),
    );
    s.with_arena(|a| {
        a.begin_run(Some("draft:9"), Some(100), false);
    });
    let code = encode_deckstring(&DeckDefinition {
        format: 2,
        heroes: vec![637],
        cards: vec![(90749, 1), (126621, 1), (315, 2)],
        sideboards: vec![
            SideboardCard {
                card: 900001,
                owner: 90749,
                count: 1,
            },
            SideboardCard {
                card: 900002,
                owner: 90749,
                count: 1,
            },
            SideboardCard {
                card: 900003,
                owner: 126621,
                count: 1,
            },
        ],
    })
    .expect("编码带备牌区的码");
    assert!(s.bind_arena_queue_deck("9", &code));
    let run = s.with_arena(|a| a.current().cloned()).expect("轮次");
    let mut deck: Vec<String> = run
        .deck
        .clone()
        .unwrap_or_default()
        .into_iter()
        .map(|e| e.card_id)
        .collect();
    deck.sort();
    assert_eq!(
        deck,
        ["CS2_029", "ETC_080", "JAIL_397"],
        "主牌区不混进备牌区的牌"
    );
    let sideboards = run.sideboards.clone().expect("备牌区落到轮次上");
    let merge_of = |card: &str| {
        sideboards
            .iter()
            .find(|e| e.card_id == card)
            .map(|e| (e.owner_card_id.clone(), e.merge_copies))
    };
    assert_eq!(merge_of("SB_DRUM"), Some(("ETC_080".to_string(), None)));
    assert_eq!(merge_of("SB_GUITAR"), Some(("ETC_080".to_string(), None)));
    assert_eq!(
        merge_of("SB_MINI"),
        Some(("JAIL_397".to_string(), Some(10))),
        "贝阿特丽克丝按 deckModel.json 并入 ×10"
    );
    let rows = s.arena_runs_view(false).rows.clone();
    let picks: Vec<(String, String)> = rows[0]
        .picks
        .iter()
        .map(|p| (p.card_id.clone(), p.name.clone()))
        .collect();
    assert_eq!(
        picks.len(),
        1 + 1 + 2 + 10,
        "两张主人 + 两张火球 + 并入的 10 张：{picks:?}"
    );
    assert_eq!(
        picks
            .iter()
            .filter(|(id, name)| id == "SB_MINI" && name == "小随从")
            .count(),
        10,
        "贝阿特丽克丝按份数并进牌表（卡名取卡库）"
    );
    assert!(
        picks
            .iter()
            .all(|(id, _)| id != "SB_DRUM" && id != "SB_GUITAR"),
        "E.T.C. 的乐队不进牌库：{picks:?}"
    );
    assert_eq!(
        rows[0].deck.as_ref().map(Vec::len),
        Some(3),
        "行上的 deck 仍是并入前的主牌区"
    );
    // 标题张数 = 牌表行数（含并入的 10 张），不是 deck 合计 4；
    // 曲线按同一份牌表分桶（乐队经理 3、贝阿特丽克丝 5、火球 4 ×2、小随从 2 ×10）；进行中 0 胜不上色
    assert_eq!(rows[0].display_count, 14, "{:?}", rows[0]);
    assert_eq!(rows[0].curve, [0, 0, 10, 1, 2, 1, 0, 0]);
    assert!(rows[0].tone.is_none());
    let row_sideboards = rows[0].sideboards.as_ref().expect("行上带备牌区");
    assert_eq!(row_sideboards.len(), 3);
    let mini = row_sideboards
        .iter()
        .find(|e| e.card_id == "SB_MINI")
        .expect("并入随从");
    assert_eq!(mini.name, "小随从");
    assert_eq!(mini.owner_name, "贝阿特丽克丝");
    assert_eq!(mini.merge_copies, Some(10));
    assert_eq!(mini.cost, 2);
}

/// 冷启动追赶（`catchup = true`）赶在卡库就绪之前时，读不到稀有度的传说团队预览
/// 先照记、登记该轮，卡库就绪后补折叠成最后确认的那一张。
#[test]
fn cards_ready_renormalizes_rarity_blind_catchup_runs() {
    use hm_core::log::arena::ArenaEvent;
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    s.on_arena_event(
        &ArenaEvent::Begin {
            run_key: Some("draft:8".into()),
            ts: Some(1),
        },
        true,
    );
    for (i, id) in ["LEG_A", "LEG_B", "LEG_C", "COM_A"].into_iter().enumerate() {
        s.on_arena_event(
            &ArenaEvent::Pick {
                card_id: id.to_string(),
                name: String::new(),
                ts: Some(2 + i as i64),
            },
            true,
        );
    }
    assert_eq!(
        s.with_arena(|a| a.current().map(|r| r.picks.len())),
        Some(4),
        "卡库没就绪：认不出传说，照记"
    );
    test_load_cards(
        &s,
        &json!([
            { "id": "LEG_A", "dbfId": 9001, "name": "A", "cost": 5, "rarity": "LEGENDARY" },
            { "id": "LEG_B", "dbfId": 9002, "name": "B", "cost": 5, "rarity": "LEGENDARY" },
            { "id": "LEG_C", "dbfId": 9003, "name": "C", "cost": 5, "rarity": "LEGENDARY" },
            { "id": "COM_A", "dbfId": 9004, "name": "D", "cost": 1, "rarity": "COMMON" }
        ]),
    );
    assert!(s.retry_pending_arena_decks(), "追赶期登记过的轮次要补折叠");
    let picks: Vec<String> = s
        .with_arena(|a| a.current().map(|r| r.picks.clone()))
        .unwrap_or_default()
        .into_iter()
        .map(|p| p.card_id)
        .collect();
    assert_eq!(picks, vec!["LEG_C".to_string(), "COM_A".to_string()]);
}

fn deck_code(cards: Vec<(i64, i64)>) -> String {
    hm_core::deckstring::encode_deckstring(&hm_core::deckstring::DeckDefinition {
        format: 2,
        heroes: vec![637],
        cards,
        sideboards: vec![],
    })
    .expect("编码卡组码")
}

/// 同一牌表的另一种写法：无备牌区时省掉尾部 `0x00`（兼容省略结尾标记的旧码，
/// 老用户战绩 / 竞技场存档里还留着这种码），两串码文本不同、牌表相同。
fn legacy_variant(code: &str) -> String {
    use base64::Engine as _;
    let mut bytes = base64::engine::general_purpose::STANDARD
        .decode(code)
        .expect("解 base64");
    assert_eq!(bytes.pop(), Some(0), "编码器应以备牌区标志 0 收尾");
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// 同一牌表的两串不同卡组码，卡组战绩要并成一桶（生产注入真实牌表指纹）。
#[test]
fn deck_stats_merge_different_codes_of_the_same_list() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    let a = deck_code(vec![(315, 2), (1007, 2)]);
    let b = legacy_variant(&a);
    assert_ne!(a, b, "前提：两串码文本不同");
    for (ts, code) in [(1_000, &a), (2_000, &b)] {
        let mut rec = record(ts);
        rec["deckCode"] = json!(code);
        assert!(s.on_match(&rec, false).appended);
    }
    let stats = s.with_matches(|m| m.deck_stats(&a, None));
    assert_eq!(stats.total, 2, "同牌表两串码应并成一桶：{stats:?}");
}

/// 竞技场 W/L 归轮按开局码指纹优先（D3），时间窗只兜底。
#[test]
fn arena_match_groups_by_opening_code_fingerprint_first() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    let now = hm_data::clock::system_now_ms();
    let code_a = deck_code(vec![(315, 2), (1007, 2)]);
    let code_b = deck_code(vec![(315, 1), (1007, 1)]);
    s.with_arena(|a| {
        a.begin_run(Some("draft:1"), Some(now - 3 * 3_600_000), false);
        a.note_queued_arena_deck_code("1", &code_a);
        a.begin_run(Some("draft:2"), Some(now - 2 * 3_600_000), false);
        a.note_queued_arena_deck_code("2", &code_b);
    });
    // 时间上落在第 2 轮的窗口里，但开局码（旧写法，文本不同）属于第 1 轮
    let mut rec = record(now - 3_600_000);
    rec["gameType"] = json!("GT_ARENA");
    rec["deckCode"] = json!(legacy_variant(&code_a));
    assert!(s.on_match(&rec, false).appended);
    let rows = s.arena_runs_view(false).rows.clone();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].wins, 1, "第 1 轮该记这场胜：{rows:?}");
    assert_eq!(rows[1].wins, 0, "第 2 轮不该记");
}

/// 落库的竞技场局按与 W/L 同一口径（开局码指纹优先）回写轮次模式。
/// 普通 / 地下两轮交替打：普通轮那一局时间上落在后开的地下轮窗口里，旧实现把「普通」写进地下轮、
/// 普通轮的模式一直空着（旧轮被污染、新轮缺模式）。
#[test]
fn arena_mode_follows_the_deck_fingerprint_not_the_time_window() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    let now = hm_data::clock::system_now_ms();
    let hour = 3_600_000;
    let normal_code = deck_code(vec![(315, 2), (1007, 2)]);
    let underground_code = deck_code(vec![(315, 1), (1007, 1)]);
    s.with_arena(|a| {
        a.begin_run(Some("draft:1"), Some(now - 30 * hour), false);
        a.note_queued_arena_deck_code("1", &normal_code);
        a.begin_run(Some("draft:2"), Some(now - 20 * hour), false);
        a.note_queued_arena_deck_code("2", &underground_code);
    });
    for (ts, game_type, code) in [
        (now - 5 * hour, "GT_ARENA", &normal_code),
        (now - 4 * hour, "GT_UNDERGROUND_ARENA", &underground_code),
    ] {
        let mut rec = record(ts);
        rec["gameType"] = json!(game_type);
        rec["deckCode"] = json!(code);
        assert!(s.on_match(&rec, false).appended);
    }
    let mode_of = |key: &str| {
        s.with_arena(|a| {
            a.list()
                .iter()
                .find(|r| r.run_key.as_deref() == Some(key))
                .and_then(|r| r.mode)
        })
    };
    assert_eq!(
        mode_of("draft:1"),
        Some(hm_contract::types::ArenaMode::Normal),
        "普通轮按指纹写上模式"
    );
    assert_eq!(
        mode_of("draft:2"),
        Some(hm_contract::types::ArenaMode::Underground),
        "地下轮不被普通局改写"
    );
}

/// 冷启动追赶里战绩先落库、Decks.log 的开局码随后才绑上（同一份 drain 的投递顺序）。
/// 落库那一刻既没有指纹可认、时间窗也对不上这一轮（两路日志锚定差了日期），模式没写；开局码绑上后补写。
#[test]
fn arena_mode_backfills_when_the_deck_code_binds_after_the_match() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    let now = hm_data::clock::system_now_ms();
    let hour = 3_600_000;
    let code = deck_code(vec![(315, 2), (1007, 2)]);
    s.with_arena(|a| {
        a.begin_run(Some("draft:1000000003"), Some(now - 10 * hour), false);
    });
    let mut rec = record(now - 20 * hour);
    rec["gameType"] = json!("GT_UNDERGROUND_ARENA");
    rec["deckCode"] = json!(code);
    assert!(s.on_match(&rec, true).appended);
    let mode = || s.with_arena(|a| a.list().first().and_then(|r| r.mode));
    assert_eq!(mode(), None, "落库时认不出是哪一轮");
    assert!(s.bind_arena_queue_deck("1000000003", &code));
    assert_eq!(
        mode(),
        Some(hm_contract::types::ArenaMode::Underground),
        "开局码绑上后按指纹补写模式"
    );
    // 已有模式（界面选过）不被补写覆盖
    s.with_arena(|a| {
        let id = a.list()[0].id.clone();
        a.set_run_mode(&id, hm_contract::types::ArenaMode::Normal);
    });
    s.bind_arena_queue_deck("1000000003", &code);
    assert_eq!(mode(), Some(hm_contract::types::ArenaMode::Normal));
}

/// 竞技场轮次胜负在落库时固化进轮次；活动集滚动归档（2000 局上限）之后，
/// 较早轮次仍是原战绩、赛制不变（修前现算只读活动集：0-0，模式未知时被重判为普通竞技场）。
#[test]
fn arena_run_record_survives_rolling_archive() {
    let dir = tempfile::tempdir().expect("临时目录");
    let now = hm_data::clock::system_now_ms();
    let hour = 3_600_000;
    let codes = [
        deck_code(vec![(315, 2), (1007, 2)]),
        deck_code(vec![(315, 1), (1007, 1)]),
        deck_code(vec![(315, 2), (1007, 1)]),
    ];
    let landed: Vec<serde_json::Value> = {
        let s = open(dir.path());
        s.with_arena(|a| {
            for (i, code) in codes.iter().enumerate() {
                let n = i as i64;
                a.begin_run(
                    Some(&format!("draft:{}", i + 1)),
                    Some(now - (30 - 10 * n) * hour),
                    false,
                );
                a.note_queued_arena_deck_code(&(i + 1).to_string(), code);
            }
        });
        // 第 1 轮地下竞技场 2-1，第 2 轮普通 1-2，第 3 轮普通 3-0
        let games: [(usize, &str, [&str; 3]); 3] = [
            (0, "GT_UNDERGROUND_ARENA", ["WON", "LOST", "WON"]),
            (1, "GT_ARENA", ["LOST", "WON", "LOST"]),
            (2, "GT_ARENA", ["WON", "WON", "WON"]),
        ];
        for (run, game_type, results) in games {
            for (k, result) in results.iter().enumerate() {
                let ts = now - (30 - 10 * run as i64) * hour + (k as i64 + 1) * 60_000;
                let mut rec = record(ts);
                rec["gameType"] = json!(game_type);
                rec["result"] = json!(result);
                rec["deckCode"] = json!(codes[run]);
                assert!(s.on_match(&rec, false).appended);
            }
        }
        let tallies: Vec<Option<hm_contract::types::ArenaRunTally>> = s.with_arena(|a| {
            hm_data::arena::runs::sort_arena_runs_chronologically(a.list())
                .into_iter()
                .map(|r| r.tally)
                .collect()
        });
        assert_eq!(
            tallies[0],
            Some(hm_contract::types::ArenaRunTally {
                normal_wins: 0,
                normal_losses: 0,
                underground_wins: 2,
                underground_losses: 1,
            }),
            "落库即固化分账"
        );
        s.flush_dirty();
        s.with_matches(|m| m.list())
            .iter()
            .map(|r| serde_json::to_value(r).expect("序列化"))
            .collect()
    };
    assert_eq!(landed.len(), 9);
    // 之后又打了 2000 局天梯：写成快照（省掉 2000 次 WAL fsync），重开时 open 的滚动归档
    // 把最旧的 9 局竞技场挪进归档——与运行期逐局滚出是同一个 trim_to_cap
    let mut all = landed;
    all.extend((0..2000).map(|i| record(now + i)));
    std::fs::write(
        dir.path().join("matches.json"),
        serde_json::to_string(&serde_json::Value::Array(all)).expect("json"),
    )
    .expect("写快照");
    let _ = std::fs::remove_file(dir.path().join("matches.json.wal"));
    let s = open(dir.path());
    assert_eq!(s.with_matches(|m| m.len()), 2000, "活动集只留最近 2000 局");
    assert_eq!(
        s.with_matches(|m| m.archived_count()),
        9,
        "竞技场 9 局已滚进归档"
    );
    let rows = s.arena_runs_view(false).rows.clone();
    assert_eq!(rows.len(), 3);
    let wl = |i: usize| (rows[i].wins, rows[i].losses);
    assert_eq!(wl(0), (2, 1), "第 1 轮仍是 2-1：{:?}", rows[0]);
    assert_eq!(wl(1), (1, 2));
    assert_eq!(wl(2), (3, 0));
    assert_eq!(
        rows[0].format,
        hm_contract::types::ArenaMode::Underground,
        "赛制不被重判为普通竞技场"
    );
}

/// 轮次行的逐抓评分带卡库稀有度（`arena_lookup_card` → `ArenaOfferCard.rarity`），竞技场页
/// 选牌行宝石据此着色；卡库里没有的牌不带这个键。修前轮次行 `picks` 无稀有度，26 张宝石全是普通灰底。
/// （传说走「传说 → 组卡」浏览缓冲、不直接落选牌流水，这里用史诗 / 基本卡。）
#[test]
fn arena_run_row_picks_carry_card_rarity() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    test_load_cards(
        &s,
        &json!([
            { "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4, "rarity": "FREE" },
            { "id": "EX1_279", "dbfId": 1004, "name": "炎爆术", "cost": 10, "rarity": "EPIC" }
        ]),
    );
    s.with_arena(|a| {
        a.begin_run(Some("draft:e19"), Some(100), false);
        a.add_pick("EX1_279", "炎爆术", Some(110));
        a.add_pick("CS2_029", "火球术", Some(120));
        a.add_pick("NOPE_404", "未知", Some(130));
    });
    let first = s.arena_runs_view(false);
    let rows = &first.rows;
    assert_eq!(rows.len(), 1);
    let rarities: Vec<Option<&str>> = rows[0].picks.iter().map(|p| p.rarity.as_deref()).collect();
    assert_eq!(rarities, vec![Some("EPIC"), Some("FREE"), None]);
    let (revision, captured) = s.cards_snapshot_with_revision();
    let before = s.cards_db_vm();
    let arena_revision = s.arena_revision();
    test_load_cards(
        &s,
        &json!([
            { "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4, "rarity": "FREE" },
            { "id": "EX1_279", "dbfId": 1004, "name": "新版炎爆术", "cost": 9, "rarity": "RARE" }
        ]),
    );
    let (next_revision, current) = s.cards_snapshot_with_revision();
    let after = s.cards_db_vm();
    assert_eq!(
        (before.locale, before.count, before.status, before.build),
        (after.locale, after.count, after.status, after.build)
    );
    assert!(
        next_revision > revision,
        "同数量 / 同 build 更新也抬快照修订号"
    );
    assert_eq!(after.revision, next_revision);
    assert!(
        s.arena_revision() > arena_revision,
        "卡库更新也通知已打开的竞技场页，不依赖牌集或稀有度重归一"
    );
    assert_eq!(
        captured.get("EX1_279").expect("旧卡").name,
        "炎爆术",
        "已捕获快照不变"
    );
    let refreshed = s.arena_runs_view(false);
    assert!(!Arc::ptr_eq(&first.rows[0], &refreshed.rows[0]));
    assert_eq!(refreshed.rows[0].picks[0].rarity.as_deref(), Some("RARE"));
    let arena_revision = s.arena_revision();
    s.arena.publish_cards(revision, captured);
    let published = s.refresh_cards_snapshot();
    assert!(Arc::ptr_eq(&published, &current));
    assert_eq!(
        s.cards_snapshot_with_revision().0,
        next_revision,
        "同一份 Arc 不虚增修订号"
    );
    assert_eq!(
        s.arena_revision(),
        arena_revision,
        "旧卡库或重复发布不能触发竞技场重拉"
    );
}

/// 「清除全部战绩」落在竞技场落库固化步骤的中间——`settle_arena_run_tallies` 已取到
/// 清除前的活动集投影（4 局 → 3-1）、还没回 `arena` 锁写入——之后，清除前的分账不得被写回轮次。
/// 修前三段取锁之间无串行：清除把快照清成 `None`，settle 随即按「只增不减」写入 3-1，战绩已空、
/// 竞技场页该轮仍是 3-1（已清零的结果被重新写回）。交错用探针在同一线程里确定地构造。
#[test]
fn clearing_matches_mid_settle_does_not_write_back_pre_clear_tallies() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    let now = hm_data::clock::system_now_ms();
    let hour = 3_600_000;
    let start = now - 3 * hour;
    s.with_arena(|a| {
        a.begin_run(Some("draft:1"), Some(start), false);
    });
    // 同一轮（时间窗兜底归轮）的第 k 局竞技场
    let arena_game = |k: i64, result: &str| {
        let mut rec = record(start + (k + 1) * 60_000);
        rec["gameType"] = json!("GT_ARENA");
        rec["result"] = json!(result);
        rec
    };
    for (k, result) in ["WON", "WON", "LOST"].into_iter().enumerate() {
        assert!(s.on_match(&arena_game(k as i64, result), false).appended);
    }
    let wl = |s: &Arc<Stores>| {
        s.with_arena(|a| {
            a.list()
                .first()
                .and_then(|r| r.tally.as_ref())
                .map(|t| (t.normal_wins, t.normal_losses))
        })
    };
    assert_eq!(wl(&s), Some((2, 1)), "前提：落库即固化 2-1");
    let stale_modes = s.match_snapshot();

    // 第 4 局落库：settle 取完清除前的投影、算出 3-1、回 arena 锁写入之前，清除全部战绩
    let fired = Arc::new(AtomicUsize::new(0));
    {
        let (inner, fired) = (Arc::clone(&s), Arc::clone(&fired));
        super::tally_settle_probe::set(Some(Box::new(move || {
            if fired.fetch_add(1, Ordering::SeqCst) == 0 {
                let out = inner.clear_matches();
                assert!(out.ok, "{out:?}");
            }
        })));
    }
    let landed = s.on_match(&arena_game(3, "WON"), false);
    super::tally_settle_probe::set(None);
    assert!(landed.appended);
    assert_eq!(
        fired.load(Ordering::SeqCst),
        2,
        "旧投影提交前清除，再按清除后的最新快照结算一次"
    );
    assert_eq!(s.with_matches(|m| m.len()), 0, "战绩已清空（含第 4 局）");
    assert_eq!(wl(&s), None, "清除前的 3-1 不得被写回轮次");
    let rows = s.arena_runs_view(false).rows.clone();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].wins, rows[0].losses),
        (0, 0),
        "竞技场页该轮 0-0：{:?}",
        rows[0]
    );

    // 代次只作废清除前取的那一批：清除之后新落库的竞技场局照常固化（不是「清过一次就不再写」）
    assert!(s.on_match(&arena_game(4, "WON"), false).appended);
    assert_eq!(wl(&s), Some((1, 0)), "清除后的新一局照常固化");
    let mut underground = arena_game(5, "WON");
    underground["gameType"] = json!("GT_UNDERGROUND_ARENA");
    assert!(s.on_match(&underground, false).appended);
    s.arena
        .apply_match_modes(stale_modes.revision, &stale_modes.arena);
    assert_eq!(
        s.arena.current().expect("轮次").mode,
        Some(hm_contract::types::ArenaMode::Underground),
        "清除前迟到的模式投影不能盖掉新局"
    );
    let current = s.match_snapshot();
    let id = s.arena.current().expect("轮次").id;
    s.arena
        .set_run_mode(&id, hm_contract::types::ArenaMode::Normal, current.revision);
    s.arena.apply_match_modes(current.revision, &current.arena);
    assert_eq!(
        s.arena.current().expect("轮次").mode,
        Some(hm_contract::types::ArenaMode::Normal),
        "同一份事实重复到达不撤销手动选择"
    );
}

/// 「清除全部战绩」夹在重投批次中间时，批次里余下的清除前战绩不得在清除之后落库。
/// 修前 `retry_pending_matches` 先把队列整批取走再逐条投递，`clear_matches` 只清得到队列，清除之后批次照样
/// 落库（「复活」）。交错用探针在同一线程里确定地构造。
#[test]
fn clearing_matches_mid_retry_batch_does_not_resurrect_pre_clear_matches() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let dir = tempfile::tempdir().expect("临时目录");
    let ud = dir.path();
    let s = open(ud);
    assert!(s.on_match(&record(1), false).appended, "前提：先有一局");
    let wal = block_match_wal(ud);
    assert!(
        s.on_match(&record(2), false).queued,
        "写盘故障：这一局进重试队列"
    );
    std::fs::remove_dir_all(&wal).expect("解除占位");

    let fired = Arc::new(AtomicUsize::new(0));
    {
        let (inner, fired) = (Arc::clone(&s), Arc::clone(&fired));
        super::retry_batch_probe::set(Some(Box::new(move || {
            if fired.fetch_add(1, Ordering::SeqCst) == 0 {
                let out = inner.clear_matches();
                assert!(out.ok, "{out:?}");
            }
        })));
    }
    let delivered = s.retry_pending_matches();
    super::retry_batch_probe::set(None);
    assert_eq!(
        fired.load(Ordering::SeqCst),
        1,
        "前提：清除确实夹在取批次与投递之间"
    );
    assert_eq!(delivered, 0, "批次随清除丢弃");
    assert_eq!(
        s.with_matches(|m| m.len()),
        0,
        "清除前的待重投战绩不得在清除之后落库"
    );
    assert!(
        s.pending_match_writes_vm().is_none(),
        "{:?}",
        s.pending_match_writes_vm()
    );

    // 代次只作废清除前取的那一批：清除之后照常落库，新的重投批次照常投递
    assert!(s.on_match(&record(3), false).appended);
    let wal = block_match_wal(ud);
    assert!(s.on_match(&record(4), false).queued);
    std::fs::remove_dir_all(&wal).expect("解除占位");
    assert_eq!(s.retry_pending_matches(), 1, "清除之后的重投照常落库");
    let mut ts: Vec<i64> = s.with_matches(|m| m.list().iter().map(|r| r.ts).collect());
    ts.sort_unstable();
    assert_eq!(ts, vec![3, 4]);
}

/// 20 轮（19 轮已结束 + 1 轮进行中）× 30 抓的竞技场存储。
fn stores_with_arena_history(dir: &std::path::Path) -> (Arc<Stores>, i64) {
    let s = open(dir);
    let base = hm_data::clock::system_now_ms() - 30 * 3_600_000;
    s.with_arena(|a| {
        for i in 0..20_i64 {
            a.begin_run(
                Some(&format!("draft:{i}")),
                Some(base + i * 3_600_000),
                false,
            );
            for k in 0..30 {
                a.add_pick(&format!("CARD_{i}_{k}"), "x", None);
            }
        }
    });
    s.bump_arena_revision();
    (s, base)
}

/// 选秀每抓一张只重算当前那一轮。计数断言：30 次选牌后重算的轮数 = 30，「整份重建」= 0。
#[test]
fn arena_picks_rescore_only_the_current_run() {
    let dir = tempfile::tempdir().expect("临时目录");
    let (s, _) = stores_with_arena_history(dir.path());
    let first = s.arena_runs_view(true);
    assert_eq!(first.rows.len(), 20);
    assert_eq!(s.arena_rows_scored(), 20, "首次构建逐轮算一遍");
    for k in 0..30 {
        s.with_arena(|a| a.add_pick(&format!("NEW_{k}"), "x", None));
        s.bump_arena_revision();
        let view = s.arena_runs_view(true);
        assert_eq!(view.rows.len(), 20);
        // 已结束的 19 轮是同一份行（Arc 复用，不重算、不深拷贝）
        assert!(Arc::ptr_eq(&view.rows[0], &first.rows[0]));
    }
    assert_eq!(s.arena_runs_builds(), 31, "每抓一次视图重建（键变了）");
    assert_eq!(
        s.arena_rows_scored(),
        20 + 30,
        "每抓只重算当前轮：{}",
        s.arena_rows_scored()
    );
    // 当前轮的行确实是新的：30 + 30 抓
    let view = s.arena_runs_view(true);
    assert_eq!(view.rows[19].picks.len(), 60, "当前轮带上了新抓的牌");
}

/// 非竞技场对局落库不作废竞技场轮次视图（键里的 `matchesRevision` 换成竞技场局版本号），
/// 也不抬 `arenaRevision`（竞技场页不白重拉）；竞技场局落库照常重建、只重算归属到的那一轮。
#[test]
fn non_arena_match_does_not_rebuild_the_arena_view() {
    let dir = tempfile::tempdir().expect("临时目录");
    let (s, base) = stores_with_arena_history(dir.path());
    let _ = s.arena_runs_view(true);
    let (builds, scored, arena_rev) = (
        s.arena_runs_builds(),
        s.arena_rows_scored(),
        s.arena_revision(),
    );
    assert!(
        s.on_match(&record(base + 5 * 3_600_000 + 60_000), false)
            .appended
    );
    let _ = s.arena_runs_view(true);
    assert_eq!(s.arena_runs_builds(), builds, "天梯局落库：轮次视图不重建");
    assert_eq!(
        s.arena_revision(),
        arena_rev,
        "天梯局落库：不抬 arenaRevision"
    );
    assert!(s.matches_revision() > 0, "战绩版本号照抬");
    // 竞技场局：落在第 5 轮的窗口里
    let mut rec = record(base + 5 * 3_600_000 + 120_000);
    rec["gameType"] = json!("GT_ARENA");
    assert!(s.on_match(&rec, false).appended);
    let view = s.arena_runs_view(true);
    assert_eq!(s.arena_runs_builds(), builds + 1, "竞技场局落库：重建一次");
    assert_eq!(view.rows[5].wins, 1);
    assert!(
        s.arena_rows_scored() - scored <= 2,
        "只重算归属那一轮（外加被回写模式的当前轮）：{}",
        s.arena_rows_scored() - scored
    );
}

/// 三选一评分按（候选、礼包、弹层、当前轮、卡库 / 云表指纹）记忆化——侧车 200 ms 一采、
/// 同一组候选连续多帧不重算；候选或当前轮一变才重算。
#[test]
fn arena_offer_is_memoized_for_identical_inputs() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    test_load_cards(
        &s,
        &json!([
            { "id": "CS2_032", "dbfId": 1004, "name": "旧名", "cost": 7 }
        ]),
    );
    s.with_arena(|a| {
        a.begin_run(
            Some("draft:1"),
            Some(hm_data::clock::system_now_ms()),
            false,
        );
        a.set_draft_mode(Some("DRAFTING"));
    });
    let input = ArenaOfferInput {
        choices: Some(vec!["CS2_029".into(), "CS2_024".into(), "CS2_023".into()]),
        scene: Some("DRAFT".into()),
        ..ArenaOfferInput::default()
    };
    for _ in 0..10 {
        let _ = s.build_arena_offer(&input, true);
    }
    assert_eq!(s.arena_offer_builds(), 1, "同输入十帧只打一次分");
    let other = ArenaOfferInput {
        choices: Some(vec!["CS2_032".into(), "CS2_024".into(), "CS2_023".into()]),
        ..input.clone()
    };
    let _ = s.build_arena_offer(&other, true);
    let _ = s.build_arena_offer(&other, true);
    assert_eq!(s.arena_offer_builds(), 2, "候选换了重算一次");
    s.with_arena(|a| a.add_pick("CS2_032", "x", None));
    assert!(
        s.build_arena_offer(&other, true).is_none(),
        "上一抓的内存帧仍在，不能再评分"
    );
    let next = ArenaOfferInput {
        choices: Some(vec!["CS2_032".into(), "CS2_029".into(), "CS2_033".into()]),
        ..input.clone()
    };
    assert!(s.build_arena_offer(&next, true).is_some());
    assert_eq!(
        s.arena_offer_builds(),
        3,
        "当前轮多了一抓（卡组修正变了）重算一次"
    );
    test_load_cards(
        &s,
        &json!([
            { "id": "CS2_032", "dbfId": 1004, "name": "新名", "cost": 6 }
        ]),
    );
    let refreshed = s.build_arena_offer(&next, true).expect("三选一");
    assert_eq!(s.arena_offer_builds(), 4, "同卡数更新也重算一次");
    assert_eq!(
        refreshed
            .cards
            .iter()
            .find(|c| c.card_id == "CS2_032")
            .expect("更新的卡")
            .name,
        "新名"
    );
}

/// 追加一局后查表面只补算新行的牌表指纹（沿用上一份里同码的那个）；
/// 旧实现每次战绩版本号变化把活动集全部卡组码重解一遍（2000 条 = 2000 次 base64 解码 + 排序 + 序列化）。
#[test]
fn lookups_reuse_deck_fingerprints_after_one_more_match() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    let base = 1_700_000_000_000_i64;
    for i in 0..50_i64 {
        let mut rec = record(base + i * 60_000);
        rec["deckCode"] = json!(format!("CODE{i}"));
        assert!(s.on_match(&rec, true).appended);
    }
    let first = s.state_lookups();
    assert_eq!(first.matches.len(), 50);
    assert_eq!(s.lookups_fingerprints_computed(), 50, "首次逐码算一遍");
    let mut rec = record(base + 51 * 60_000);
    rec["deckCode"] = json!("CODE_NEW");
    assert!(s.on_match(&rec, true).appended);
    let again = s.state_lookups();
    assert!(!Arc::ptr_eq(&first, &again), "战绩变了换一份");
    assert_eq!(again.matches.len(), 51);
    assert!(
        s.lookups_fingerprints_computed() - 50 <= 2,
        "追加一局只补算新行：{}",
        s.lookups_fingerprints_computed() - 50
    );
}

/// `DeckVM.libDeckId` 的数据源：查表面带卡组库逐套的 id / 码 / 牌表指纹（顺序同 `deck-lib-list`）；
/// 存 / 删之后下一份查表面跟着变；只读与问题查询不会让它重建。
#[test]
fn lookups_carry_the_deck_library_and_follow_its_revision() {
    use hm_data::decklib::DeckPatch;
    // 同一套德鲁伊牌的两种写法（码 / 分享整段）+ 另一套
    const DECK_A: &str = "AAECAa0GAewHAoYIicMCAA==";
    const DECK_A_SHARE: &str =
        "### 我的卡组\n# 职业：德鲁伊\nAAECAa0GAewHAoYIicMCAA==\n# 1x 蓝腮战士";
    let dir = tempfile::tempdir().expect("临时目录");
    let s = open(dir.path());
    let save = |name: &str, code: &str| {
        s.with_deck_lib_mut(|lib| {
            lib.save(&DeckPatch {
                name: Some(name.to_string()),
                code: Some(code.to_string()),
                ..DeckPatch::default()
            })
        })
        .expect("存卡组")
    };
    let empty = s.state_lookups();
    assert!(empty.deck_lib.is_empty(), "空库");
    let share = save("分享", DECK_A_SHARE);
    let plain = save("原码", DECK_A);
    let first = s.state_lookups();
    assert!(!Arc::ptr_eq(&empty, &first), "存了卡组：换一份查表面");
    let ids: Vec<&str> = first.deck_lib.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(ids, [share.id.as_str(), plain.id.as_str()], "顺序同 list()");
    assert_eq!(
        first.deck_lib[1].fingerprint,
        hm_core::deckstring::deck_list_fingerprint(Some(DECK_A))
    );
    assert_eq!(
        first.deck_lib[0].fingerprint, first.deck_lib[1].fingerprint,
        "分享整段与原码同牌表"
    );
    // 只读访问不抬版本号：查表面不重建
    let _ = s.with_deck_lib(|lib| lib.list());
    let _ = s.store_issues();
    assert!(Arc::ptr_eq(&first, &s.state_lookups()), "只读不重建");
    // 认当前那套：文本相同的先认，认不出按指纹
    let fp = hm_core::deckstring::deck_list_fingerprint(Some(DECK_A));
    assert_eq!(
        first.deck_lib_id_of(DECK_A, fp.as_deref()),
        Some(plain.id.as_str())
    );
    // 删掉原码那套：下一份查表面只剩分享整段，按指纹认它
    assert!(s
        .with_deck_lib_mut(|lib| lib.remove(&plain.id))
        .expect("删除"));
    let after = s.state_lookups();
    assert!(!Arc::ptr_eq(&first, &after), "删了卡组：换一份查表面");
    assert_eq!(after.deck_lib.len(), 1);
    assert_eq!(
        after.deck_lib_id_of(DECK_A, fp.as_deref()),
        Some(share.id.as_str())
    );
    // 写库可能正在 fsync；帧的存档问题与未命中的查表面只读发布槽，不再取写锁。
    s.with_deck_lib(|_| {
        s.memo.lock().lookups = None;
        assert_eq!(s.state_lookups().deck_lib.len(), 1);
        let _ = s.store_issues();
    });
}
