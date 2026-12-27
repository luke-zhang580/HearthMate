use super::*;
use crate::net::http_client::StubHttpClient;
use serde_json::json;

fn card(id: &str, dbf: i64, cost: f64) -> CardDataWire {
    CardDataWire {
        id: id.into(),
        dbf_id: dbf,
        name: format!("name-{id}"),
        cost,
        collectible: Some(true),
        set: Some("CORE".into()),
        ..CardDataWire::default()
    }
}

fn db_in(dir: &Path) -> CardsDb {
    CardsDb::new(dir, CardsDbOptions::default())
}

#[test]
fn highlight_facts_follow_the_real_loader_build_proof_and_exact_identity() {
    use std::io::Write as _;
    let dir = tmp_dir("highlight-build-proof");
    let bundled = dir.join("bundled");
    std::fs::create_dir_all(&bundled).unwrap();
    let cards = json!([
        {"id":"EX1_259", "dbfId":629, "name":"Lightning Storm", "cost":3, "type":"SPELL", "set":"EXPERT1"},
        {"id":"VAN_EX1_259", "dbfId":69637, "name":"Classic Lightning Storm", "cost":3, "type":"SPELL", "set":"VANILLA"}
    ]);
    let snapshot = snapshot::CardsSnapshot {
        v: snapshot::CARDS_SNAPSHOT_VERSION,
        locale: "zhCN".into(),
        build: PAST_SETS_BUILD,
        generated_at: "2026-12-02".into(),
        cards: map_hsjson_cards(&cards).unwrap(),
    };
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(
        snapshot::encode_cards_snapshot(&snapshot)
            .unwrap()
            .as_bytes(),
    )
    .unwrap();
    std::fs::write(
        bundled.join(cards_snapshot_file_name("zhCN")),
        gz.finish().unwrap(),
    )
    .unwrap();
    let mut db = CardsDb::new(
        dir.join("exact"),
        CardsDbOptions {
            bundled_dir: Some(bundled),
            ..CardsDbOptions::default()
        },
    );
    db.load(&StubHttpClient::new(), "zhCN", false);
    assert_eq!(db.source, Some(CardsDbSource::Bundled));
    assert_eq!(
        hm_core::CardsDb::highlight_tags(&db, "EX1_259").unwrap(),
        ["DEAL_DAMAGE"]
    );
    assert_eq!(hm_core::CardsDb::highlight_tags(&db, "VAN_EX1_259"), None);
    assert_eq!(hm_core::CardsDb::highlight_tags(&db, "CORE_EX1_259"), None);
    assert_eq!(
        hm_core::CardsDb::highlight_tags(&db.snapshot_copy(), "EX1_259").unwrap(),
        ["DEAL_DAMAGE"]
    );

    let stub = StubHttpClient::new();
    stub.route_bytes(
        snapshot::HSJSON_LATEST_INDEX_URL,
        snapshot::hsjson_fixture::latest_index(PAST_SETS_BUILD),
    );
    stub.route_json(snapshot::hsjson_cards_url("zhCN"), &cards);
    let mut estimated = db_in(&dir.join("estimated"));
    estimated.load(&stub, "zhCN", true);
    assert_eq!(estimated.build, Some(PAST_SETS_BUILD));
    assert_eq!(estimated.index.exact_build, None);
    assert_eq!(
        hm_core::CardsDb::highlight_tags(&estimated, "EX1_259"),
        None
    );
    let mut changed = card("EX1_259", 630, 3.0);
    db.load_from_array_with_build(vec![changed.clone()], Some(PAST_SETS_BUILD));
    assert_eq!(hm_core::CardsDb::highlight_tags(&db, "EX1_259"), None);
    changed.dbf_id = 629;
    db.load_from_array_with_build(vec![changed.clone()], Some(PAST_SETS_BUILD + 1));
    assert_eq!(hm_core::CardsDb::highlight_tags(&db, "EX1_259"), None);
    db.load_from_array_with_build(vec![changed], None);
    assert_eq!(hm_core::CardsDb::highlight_tags(&db, "EX1_259"), None);
    std::fs::remove_dir_all(&dir).unwrap();
}

fn any_class() -> GenPoolFilter {
    GenPoolFilter {
        any_class: Some(true),
        ..GenPoolFilter::default()
    }
}

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "hm-cards-{tag}-{}-{}",
        std::process::id(),
        system_now_ms()
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    dir
}

/// `card-support-questions.md` Q3：随包目录里的拼装统计快照在建库时读入；没有随包目录或快照里没有这张牌时没有统计。
#[test]
fn bundled_assemble_pools_are_read_at_construction() {
    use std::io::Write as _;
    let dir = tmp_dir("assemble-pools");
    let bundled = dir.join("bundled");
    std::fs::create_dir_all(&bundled).expect("mkdir");
    let body = json!({"version": 1, "modes": {"constructed": {"cards": {
        "BE_004": {"bases": {"BE_204": 3}, "donors": {"BE_994": 2}}
    }}}});
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(body.to_string().as_bytes()).expect("gzip");
    std::fs::write(
        bundled.join(assemble_pools::SNAPSHOT_FILE),
        gz.finish().expect("gzip"),
    )
    .expect("write");
    let db = CardsDb::new(
        dir.join("cache"),
        CardsDbOptions {
            bundled_dir: Some(bundled),
            ..CardsDbOptions::default()
        },
    );
    let pool = |db: &CardsDb, id: &str| {
        hm_core::CardsDb::assemble_card_pool(db, id, AssembleMode::Constructed, None)
    };
    assert_eq!(
        pool(&db, "BE_004").and_then(|p| p.bases.get("BE_204").copied()),
        Some(3)
    );
    assert!(pool(&db, "BE_571").is_none());
    assert!(
        pool(&db_in(&dir.join("bare")), "BE_004").is_none(),
        "没有随包目录"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cloud_assemble_overlay_replaces_only_newer_counted_through() {
    use std::io::Write as _;
    let dir = tmp_dir("assemble-cloud");
    let bundled = dir.join("bundled");
    std::fs::create_dir_all(&bundled).expect("mkdir");
    let body = json!({"version": 1, "modes": {"constructed": {
        "countedThrough": "2026-11-06 23:35:30",
        "cards": {"BE_004": {"bases": {"OLD": 1}, "donors": {}}}
    }}});
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(body.to_string().as_bytes()).expect("gzip");
    std::fs::write(
        bundled.join(assemble_pools::SNAPSHOT_FILE),
        gz.finish().expect("gzip"),
    )
    .expect("write");
    let mut db = CardsDb::new(
        dir.join("cache"),
        CardsDbOptions {
            bundled_dir: Some(bundled),
            ..CardsDbOptions::default()
        },
    );
    let pool = |db: &CardsDb| {
        hm_core::CardsDb::assemble_card_pool(db, "BE_004", AssembleMode::Constructed, None)
            .and_then(|p| p.bases.keys().next().cloned())
    };
    let overlay = |through: &str, base: &str| {
        let mut files = IndexMap::new();
        files.insert(
            "constructed".into(),
            std::sync::Arc::new(json!({
                "countedThrough": through,
                "cards": {"BE_004": {"bases": { (base): 2 }, "donors": {}}}
            })),
        );
        files
    };
    assert!(db.apply_assemble_cloud(&overlay("2026-11-07 00:50:30", "NEW")));
    assert_eq!(pool(&db).as_deref(), Some("NEW"));
    assert!(!db.apply_assemble_cloud(&overlay("2026-11-06 12:00:00", "STALE")));
    assert_eq!(pool(&db).as_deref(), Some("NEW"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn standard_legality_requires_current_derived_facts() {
    let dir = tmp_dir("builder-legality");
    let mut db = db_in(&dir);
    assert_eq!(db.standard_legality(Some("CORE")), None);
    db.build = Some(123);
    db.standard_sets_build = Some(123);
    db.derived_standard = Some(["CORE".to_owned()].into_iter().collect());
    assert_eq!(db.standard_legality(Some("CORE")), Some(true));
    assert_eq!(db.standard_legality(Some("OLD_SET")), Some(false));
    assert_eq!(db.standard_legality(None), None);
    db.standard_sets_build = Some(122);
    assert_eq!(db.standard_legality(Some("CORE")), None);
    db.standard_sets_build = Some(123);
    db.standard_sets_state.last_error = Some("offline".into());
    assert_eq!(db.standard_legality(Some("CORE")), None);
    // 查询走发布快照：实际派生、锁外持久化盖章与错误恢复都必须发布合法性事实。
    let cards = (0..STANDARD_SETS_MIN_MATCHED)
        .map(|i| {
            let mut c = card(&format!("S_{i}"), i as i64 + 1, 1.0);
            c.set = Some(["CORE", "EXPERT1", "NEW"][i % 3].into());
            c
        })
        .collect();
    db.load_from_array(cards);
    db.build = Some(124);
    let service = super::super::service::CardsService::new(db, None);
    let stub = StubHttpClient::new();
    stub.route_json(
        sets::official_standard_page_url(crate::net::sources::DEFAULT_OFFICIAL_CARDS_API_BASE, 1),
        &json!({ "cards": (1..=STANDARD_SETS_MIN_MATCHED).map(|id| json!({ "id": id })).collect::<Vec<_>>() }),
    );
    assert!(service.refresh_standard_sets(&stub, true));
    let (revision, known) = service.snapshot();
    assert_eq!(known.standard_legality(Some("CORE")), Some(true));
    service.with_db_for_test(None, |db| db.build = Some(125));
    assert_eq!(service.snapshot().1.standard_legality(Some("CORE")), None);
    assert!(
        service.refresh_standard_sets(&stub, true),
        "集合未变但新 build 事实已确认，也必须同步给宿主"
    );
    assert_eq!(
        service.snapshot().1.standard_legality(Some("CORE")),
        Some(true)
    );
    assert!(service.snapshot().0 > revision);
    assert!(service.refresh_standard_sets(&StubHttpClient::new(), true));
    assert_eq!(service.snapshot().1.standard_legality(Some("CORE")), None);
    assert!(service.refresh_standard_sets(&stub, true));
    assert_eq!(
        service.snapshot().1.standard_legality(Some("CORE")),
        Some(true)
    );
}

#[test]
fn locale_of_maps_zh_to_zhcn() {
    assert_eq!(CardsDb::locale_of("zh-CN"), "zhCN");
    assert_eq!(CardsDb::locale_of("ZH"), "zhCN");
    assert_eq!(CardsDb::locale_of("zh_TW"), "zhCN");
    assert_eq!(CardsDb::locale_of("en-US"), "enUS");
    assert_eq!(CardsDb::locale_of("fr-FR"), "enUS");
    assert_eq!(CardsDb::locale_of(""), "zhCN");
}

#[test]
fn cache_freshness_tolerates_future_mtime() {
    assert!(is_card_cache_fresh(1_000, 1_000, 100));
    assert!(
        is_card_cache_fresh(2_000, 1_000, 100),
        "NTFS 时钟超前仍算新鲜"
    );
    assert!(!is_card_cache_fresh(0, 1_000, 100));
    assert!(!is_card_cache_fresh(0, 0, 0), "ttl=0 恒过期");
}

#[test]
fn snapshot_regression_gate() {
    assert_eq!(
        snapshot_regression("x", 0, 10, SNAPSHOT_MIN_RATIO).as_deref(),
        Some("x: empty payload (0 entries)")
    );
    assert!(snapshot_regression("x", 5, 0, SNAPSHOT_MIN_RATIO).is_none());
    assert!(snapshot_regression("x", 60, 100, SNAPSHOT_MIN_RATIO).is_none());
    let msg =
        snapshot_regression("related cards", 59, 100, SNAPSHOT_MIN_RATIO).expect("should regress");
    assert!(msg.contains("collapsed 100 -> 59"), "{msg}");
    assert!(msg.contains("< 60%"), "{msg}");
}

#[test]
fn sentinel_flags_unknown_sets_over_threshold() {
    let known = sentinel_known_sets();
    let mut cards: Vec<CardDataWire> = Vec::new();
    for i in 0..ARENA_SENTINEL_MIN_NEW_SET_CARDS {
        let mut c = card(&format!("N_{i}"), i as i64 + 1, 1.0);
        c.set = Some("BRAND_NEW".into());
        cards.push(c);
    }
    // 未达阈值的另一个新系列不上报
    let mut lone = card("L_1", 999, 1.0);
    lone.set = Some("ANOTHER_NEW".into());
    cards.push(lone);
    let core: Vec<CardData> = cards.iter().map(CardDataWire::to_core).collect();
    let out = arena_sets_sentinel(core.iter(), &known, ARENA_SENTINEL_MIN_NEW_SET_CARDS);
    assert!(out.degraded);
    assert_eq!(out.suspect_sets.len(), 1);
    assert_eq!(out.suspect_sets.get("BRAND_NEW"), Some(&20));
}

#[test]
fn sentinel_ignores_known_sets_and_non_collectible() {
    let known = sentinel_known_sets();
    let mut c = card("X_1", 1, 1.0);
    c.set = Some("TITANS".into());
    let mut nc = card("X_2", 2, 1.0);
    nc.set = Some("BRAND_NEW".into());
    nc.collectible = Some(false);
    let out = arena_sets_sentinel([&c.to_core(), &nc.to_core()], &known, 1);
    assert!(!out.degraded);
}

/// 37.0 / 「黑暗帝国的统治」（`BE`）：HSJSON 255026 有 135 张 BE 可收集卡，真机此前一直报
/// 「检测到未知新系列 BE(135)」；三张常量补上 `BE` 后不再告警。
#[test]
fn sentinel_accepts_black_empire_set_37_0() {
    let dir = tmp_dir("be-sets");
    let mut db = db_in(&dir);
    let cards: Vec<CardDataWire> = (0..135)
        .map(|i| {
            let mut c = card(&format!("BE_{i:03}"), 128_000 + i, 1.0);
            c.set = Some("BE".into());
            c
        })
        .collect();
    db.load_from_array(cards);
    let status = db.arena_sets_status();
    assert!(!status.degraded, "{:?}", status.suspect_sets);
    assert!(KNOWN_COLLECTIBLE_SETS_2026_10.contains(&"BE"));
    // 无派生来源时回落内置常量：标准含 BE（无轮换，紫罗兰监狱仍在标准）
    assert!(db.is_standard_set_opt(Some("BE")));
    assert!(db.is_standard_set_opt(Some("ESCAPEFROM_VIOLET_HOLD")));
    // 37.0 竞技场七系列：含 BE / TITANS / WILD_WEST / ISLAND_VACATION，不再含紫罗兰监狱等 36.0 系列
    for set in [
        "BE",
        "TIME_TRAVEL",
        "TITANS",
        "WILD_WEST",
        "ISLAND_VACATION",
        "CORE",
        "EVENT",
    ] {
        assert!(db.is_arena_set_opt(Some(set)), "{set}");
    }
    for set in [
        "ESCAPEFROM_VIOLET_HOLD",
        "WHIZBANGS_WORKSHOP",
        "BATTLE_OF_THE_BANDS",
        "REVENDRETH",
    ] {
        assert!(!db.is_arena_set_opt(Some(set)), "{set}");
    }
    assert_eq!(db.arena_sets().len(), ARENA_SETS_37_0.len());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 官方轮换覆盖的卡库版本仍可裁定；缺少已核实轮换且派生失败，或哨兵报出新系列时返回未知。
#[test]
fn arena_set_legality_answers_only_with_a_healthy_season_list() {
    let dir = tmp_dir("arena-legality");
    let mut db = db_in(&dir);
    db.load_from_array(vec![card("A_0", 1, 1.0)]);
    assert_eq!(
        hm_core::CardsDb::arena_set_legality(&db, "TITANS"),
        Some(true)
    );
    assert_eq!(
        hm_core::CardsDb::arena_set_legality(&db, "GANGS"),
        Some(false)
    );
    assert_eq!(
        hm_core::CardsDb::arena_set_legality(&db, ""),
        Some(false),
        "空系列名不在任何名单里"
    );
    db.arena_sets_state.last_error = Some("matched 1 < 40".into());
    assert_eq!(
        hm_core::CardsDb::arena_set_legality(&db, "TITANS"),
        None,
        "派生出错：拿不准"
    );
    db.build = Some(258_741);
    assert_eq!(
        hm_core::CardsDb::arena_set_legality(&db, "TITANS"),
        Some(true)
    );
    assert_eq!(
        hm_core::CardsDb::arena_set_legality(&db, "REVENDRETH"),
        Some(false)
    );
    assert_eq!(
        hm_core::CardsDb::arena_set_legality_at_build(&db, "EVENT", Some(258_741)),
        Some(true)
    );
    assert_eq!(
        hm_core::CardsDb::arena_set_legality_at_build(&db, "EVENT", Some(258_742)),
        None
    );
    db.build = Some(258_742);
    assert_eq!(
        hm_core::CardsDb::arena_set_legality(&db, "TITANS"),
        Some(true)
    );
    db.arena_sets_state.last_error = None;
    let suspect: Vec<CardDataWire> = (0..ARENA_SENTINEL_MIN_NEW_SET_CARDS)
        .map(|i| {
            let mut c = card(&format!("NEW_{i}"), 500 + i as i64, 1.0);
            c.set = Some("BRAND_NEW".into());
            c
        })
        .collect();
    db.load_from_array(suspect);
    assert!(db.arena_sets_status().degraded, "前置：哨兵报了未知新系列");
    assert_eq!(
        hm_core::CardsDb::arena_set_legality(&db, "TITANS"),
        None,
        "名单可能过期：拿不准"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn alias_and_dbf_lookups() {
    let dir = tmp_dir("alias");
    let mut db = db_in(&dir);
    db.load_from_array(vec![
        card("CS2_029", 315, 4.0),
        card("LOE_115", 13_335, 1.0),
        card("Core_LOE_115", 113_109, 1.0),
        card("CORE_EX1_096", 69_606, 2.0),
        card("CORE_EDR_001", 117_307, 2.0),
        card("EDR_001", 113_328, 6.0),
    ]);
    assert_eq!(db.get("CS2_029").map(|c| c.dbf_id), Some(315));
    assert_eq!(db.get_by_alias("CORE_CS2_029").map(|c| c.dbf_id), Some(315));
    assert_eq!(db.get_by_dbf(315).map(|c| c.id.as_str()), Some("CS2_029"));
    assert!(db.get("CORE_LOE_115").is_none());
    for id in ["Core_LOE_115", "CORE_LOE_115", "core_LOE_115"] {
        assert_eq!(db.get_by_alias(id).map(|c| c.dbf_id), Some(113_109));
    }
    assert_eq!(db.get_by_alias("LOE_115").map(|c| c.dbf_id), Some(13_335));
    assert_eq!(
        db.get_by_alias("Core_EX1_096").map(|c| c.dbf_id),
        Some(69_606)
    );
    assert!(db.get_by_alias("Core_EDR_001").is_none());
    assert_eq!(
        db.get_by_alias("CORE_EDR_001").map(|c| c.dbf_id),
        Some(117_307)
    );
    assert_eq!(db.get_by_alias("EDR_001").map(|c| c.dbf_id), Some(113_328));
    assert_eq!(hm_core::CardsDb::name_of(&db, "CS2_029"), "name-CS2_029");
    assert_eq!(hm_core::CardsDb::name_of(&db, "NOPE"), "NOPE");
    assert!(db.get_by_alias("").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn token_index_matches_startswith_semantics() {
    let dir = tmp_dir("token");
    let mut db = db_in(&dir);
    let mut parent = card("EDR_100", 1, 5.0);
    parent.card_type = Some("SPELL".into());
    let mut token = card("EDR_100t8", 2, 3.0);
    token.card_type = Some("MINION".into());
    let mut ench = card("EDR_100t9e", 3, 0.0);
    ench.card_type = Some("ENCHANTMENT".into());
    // `Story_` 里的 t 后面跟长尾巴，不建键
    let story = card("Story_01_Thing_Long", 4, 1.0);
    db.load_from_array(vec![parent, token, ench, story]);
    let groups = db.related_groups("EDR_100");
    let ids: Vec<&str> = groups.tokens.iter().map(|c| c.id.as_str()).collect();
    assert!(ids.contains(&"EDR_100t8"), "{ids:?}");
    assert!(!ids.contains(&"Story_01_Thing_Long"), "{ids:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn related_groups_merge_children_and_firestone() {
    let dir = tmp_dir("related");
    let mut db = db_in(&dir);
    db.load_from_array(vec![
        card("P_1", 10, 3.0),
        card("C_1", 11, 1.0),
        card("F_1", 13, 4.0),
    ]);
    db.set_related(RelatedData {
        construction: None,
        children: IndexMap::from([("10".to_string(), vec![11])]),
        parents: IndexMap::from([("11".to_string(), 10)]),
    });
    let mut pack = firestone::empty_firestone_pack();
    pack.version = "1".into();
    pack.related.insert("P_1".into(), vec!["F_1".into()]);
    db.load_firestone_pack(Some(&pack));
    let groups = db.related_groups("P_1");
    let token_ids: Vec<&str> = groups.tokens.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(token_ids, vec!["C_1", "F_1"], "按 cost→name 排序");
    // 反向：C_1 的母卡是 P_1
    let child = db.related_groups("C_1");
    assert_eq!(
        child
            .parents
            .iter()
            .map(|c| c.id.as_str())
            .collect::<Vec<_>>(),
        vec!["P_1"]
    );
    // trait 直出 { parents, tokens }（与固有方法同一份结果）
    let via_trait = hm_core::CardsDb::related_groups_of(&db, "P_1");
    assert!(via_trait.parents.is_empty());
    assert_eq!(
        via_trait
            .tokens
            .iter()
            .map(|c| c.id.as_str())
            .collect::<Vec<_>>(),
        vec!["C_1", "F_1"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 补充表：卡文点名、官网与 Firestone 都漏的衍生卡按 dbfId 生效，母卡方向同样补上；dbfId 对不上不生效。
#[test]
fn related_supplement_adds_named_tokens_both_ways() {
    let dir = tmp_dir("related-supplement");
    let mut db = db_in(&dir);
    db.load_from_array(vec![
        card("BE_259", 129851, 3.0),
        card("BE_254", 129790, 2.0),
        card("BE_258", 129999, 1.0),
        card("CATA_202", 123074, 2.0),
        card("CATA_134", 122971, 3.0),
        card("CATA_306", 122874, 3.0),
        card("CATA_479", 123139, 4.0),
        card("CATA_489", 123692, 5.0),
        card("CATA_820", 121757, 6.0),
        card("CAP_405t9", 999, 2.0),
        card("CORE_LOOT_368", 126893, 1.0),
    ]);
    db.set_related(RelatedData {
        construction: None,
        children: IndexMap::from([("129999".to_string(), vec![129790])]),
        parents: IndexMap::new(),
    });
    let ids = |cards: &[CardData]| cards.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&db.related_groups("BE_259").tokens), ["BE_254"]);
    assert_eq!(
        ids(&db.related_groups("BE_254").parents),
        ["BE_258", "BE_259"],
        "官网母卡与补充表母卡并列，按费用排"
    );
    assert_eq!(
        ids(&db.related_groups("CATA_202").tokens),
        ["CATA_134", "CATA_306", "CATA_479", "CATA_489", "CATA_820"]
    );
    assert!(
        db.related_groups("CAP_405t9").tokens.is_empty(),
        "dbfId 与补充表不符时不套用"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 真机缺陷 #15：战棋英雄阿塔尼斯（`BG31_HERO_802` / dbf 118510）的官方 childIds 7 张
/// （英雄技能 1 + 衍生随从 6，卡库 build 255026 的真实卡号 / 类型）全部留在衍生物里，
/// 不按「英雄技能 / 不可收藏 / 战棋」过滤；没列进 childIds 的金色版 `_G` 不被命名兜底带进来；
/// 列进 childIds 的魔法效果照旧剔掉。真机截图「衍生牌 ×7」与此一致（验收文字里的「×2」是误记）。
#[test]
fn battlegrounds_hero_children_are_all_kept() {
    let dir = tmp_dir("bg-related");
    let mut db = db_in(&dir);
    let mk = |id: &str, dbf: i64, ty: &str, name: &str| {
        let mut c = card(id, dbf, 0.0);
        c.card_type = Some(ty.into());
        c.name = name.into();
        c.collectible = Some(false);
        c.set = Some("BATTLEGROUNDS".into());
        c
    };
    db.load_from_array(vec![
        mk("BG31_HERO_802", 118_510, "HERO", "阿塔尼斯"),
        mk("BG31_HERO_802p", 119_196, "HERO_POWER", "折跃门"),
        mk("BG31_HERO_802pt", 119_758, "MINION", "巨像"),
        mk("BG31_HERO_802pt1", 119_760, "MINION", "航母"),
        mk("BG31_HERO_802pt1t", 119_762, "MINION", "拦截机"),
        mk("BG31_HERO_802pt4", 119_768, "MINION", "不朽者"),
        mk("BG31_HERO_802pt4_G", 119_769, "MINION", "不朽者"),
        mk("BG31_HERO_802pt5", 119_770, "MINION", "虚空辉光舰"),
        mk("BG31_HERO_802pt7", 119_960, "MINION", "母舰"),
        mk("BG31_HERO_802e", 119_999, "ENCHANTMENT", "阿塔尼斯效果"),
    ]);
    let kids = vec![
        119_196, 119_758, 119_760, 119_762, 119_768, 119_770, 119_960, 119_999,
    ];
    let parents = kids.iter().map(|k| (k.to_string(), 118_510)).collect();
    db.set_related(RelatedData {
        construction: None,
        children: IndexMap::from([("118510".to_string(), kids)]),
        parents,
    });
    let groups = db.related_groups("BG31_HERO_802");
    let mut ids: Vec<&str> = groups.tokens.iter().map(|c| c.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(
        ids,
        vec![
            "BG31_HERO_802p",
            "BG31_HERO_802pt",
            "BG31_HERO_802pt1",
            "BG31_HERO_802pt1t",
            "BG31_HERO_802pt4",
            "BG31_HERO_802pt5",
            "BG31_HERO_802pt7",
        ],
        "7 张 childIds 全留、魔法效果剔掉、金色版不进"
    );
    assert!(groups.parents.is_empty(), "{:?}", groups.parents);
    // 反向：衍生随从的来源是阿塔尼斯
    let back = db.related_groups("BG31_HERO_802pt4");
    assert_eq!(
        back.parents
            .iter()
            .map(|c| c.id.as_str())
            .collect::<Vec<_>>(),
        vec!["BG31_HERO_802"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn related_parents_filter_by_match_scope_and_resolve_core_printings() {
    let dir = tmp_dir("related-parent-scope");
    let mut db = db_in(&dir);
    let mk = |id: &str, dbf: i64, name: &str, cost: f64, set: &str, collectible: bool| {
        let mut c = card(id, dbf, cost);
        c.name = name.into();
        c.set = Some(set.into());
        c.collectible = Some(collectible);
        c
    };
    let mut raw = vec![
        mk("TIME_890", 120_060, "圣者麦迪文", 10.0, "TIME_TRAVEL", true),
        mk(
            "TIME_890t",
            120_064,
            "圣杖埃提耶什",
            10.0,
            "TIME_TRAVEL",
            false,
        ),
        mk(
            "TIME_890t2",
            120_068,
            "圣地卡拉赞",
            10.0,
            "TIME_TRAVEL",
            false,
        ),
        mk(
            "TIME_005",
            120_005,
            "时空大盗拉法姆",
            10.0,
            "TIME_TRAVEL",
            true,
        ),
        mk("TOT_332", 51_108, "姆诺兹多", 7.0, "TAVERNS_OF_TIME", false),
        mk("CORE_CS2_029", 69_500, "火球术", 4.0, "CORE", true),
        mk("EX1_559", 1_080, "大法师安东尼达斯", 7.0, "EXPERT1", true),
        mk(
            "CORE_EX1_559",
            120_559,
            "大法师安东尼达斯",
            7.0,
            "CORE",
            true,
        ),
        mk(
            "TOY_373",
            103_373,
            "益智大师卡德加",
            6.0,
            "WHIZBANGS_WORKSHOP",
            true,
        ),
        mk(
            "WORK_027t3",
            110_027,
            "紧凑之行",
            3.0,
            "ISLAND_VACATION",
            false,
        ),
        mk("GIFT_02", 103_002, "吉安娜的礼物", 1.0, "LEGACY", true),
        mk("PVPDR_DMF_Shamant1", 70_001, "雷暴之怒", 2.0, "TB", false),
        mk("VAN_PRO_001c", 68_001, "部落的力量", 4.0, "VANILLA", false),
        mk("LOE_115", 13_335, "乌鸦神像", 1.0, "LOE", true),
        mk("Core_LOE_115", 113_109, "乌鸦神像", 1.0, "CORE", true),
        mk("LOE_115a", 38_112, "冲破束缚", 1.0, "LOE", false),
        mk("RLK_705t", 80_705, "蹒跚的僵尸", 1.0, "CORE", false),
        mk("RLK_705", 80_704, "墓地夜战", 4.0, "CORE_HIDDEN", true),
        mk(
            "TB_BaconShop_HP_049",
            60_049,
            "夜鬼淘金",
            0.0,
            "BATTLEGROUNDS",
            false,
        ),
        mk("GAME_005", 1_746, "幸运币", 0.0, "CORE", false),
        mk("CATA_200", 123_200, "古神的眼线", 2.0, "CATACLYSM", true),
        mk(
            "TIME_713",
            120_713,
            "时空上将钩尾",
            3.0,
            "TIME_TRAVEL",
            true,
        ),
    ];
    let mut coin_children = IndexMap::new();
    for i in 1..=9 {
        let dbf = 900_000 + i;
        raw.push(mk(
            &format!("TOY_COIN_{i}"),
            dbf,
            &format!("狂野币源{i}"),
            f64::from(i as i32),
            "WHIZBANGS_WORKSHOP",
            true,
        ));
        coin_children.insert(dbf.to_string(), vec![1_746]);
    }
    coin_children.insert("123200".into(), vec![1_746]);
    coin_children.insert("120713".into(), vec![1_746]);
    coin_children.insert("103002".into(), vec![69_500]);
    db.load_from_array_with_build(raw, Some(258_741));
    db.set_related(RelatedData {
        construction: None,
        children: coin_children,
        parents: IndexMap::from([("38112".into(), 13_335)]),
    });
    let mut pack = firestone::empty_firestone_pack();
    pack.version = "1".into();
    pack.related.insert(
        "TOT_332".into(),
        vec![
            "TIME_890".into(),
            "TIME_890t".into(),
            "TIME_890t2".into(),
            "TIME_005".into(),
        ],
    );
    pack.related.insert(
        "TIME_890".into(),
        vec!["TIME_890t".into(), "TIME_890t2".into()],
    );
    pack.related.insert(
        "TIME_890t".into(),
        vec!["TIME_890".into(), "TIME_890t2".into()],
    );
    pack.related.insert(
        "TIME_890t2".into(),
        vec!["TIME_890".into(), "TIME_890t".into()],
    );
    pack.related
        .insert("EX1_559".into(), vec!["CORE_CS2_029".into()]);
    pack.related
        .insert("TOY_373".into(), vec!["CORE_CS2_029".into()]);
    pack.related
        .insert("WORK_027t3".into(), vec!["CORE_CS2_029".into()]);
    pack.related
        .insert("PVPDR_DMF_Shamant1".into(), vec!["CORE_CS2_029".into()]);
    pack.related
        .insert("VAN_PRO_001c".into(), vec!["CORE_CS2_029".into()]);
    pack.related
        .insert("RLK_705".into(), vec!["RLK_705t".into()]);
    pack.related
        .insert("TB_BaconShop_HP_049".into(), vec!["RLK_705t".into()]);
    db.load_firestone_pack(Some(&pack));

    let parent_ids = |id: &str, scope: Option<RelatedParentScope>| -> Vec<String> {
        hm_core::CardsDb::related_groups_in(&db, id, scope)
            .parents
            .into_iter()
            .map(|c| c.id)
            .collect()
    };

    // 标准与狂野对局：排除竞技场专属姆诺兹多 TOT_332，且自身不可收藏伙伴 TIME_890t/t2 不反向污染来源母卡
    assert!(
        parent_ids("TIME_890", Some(RelatedParentScope::Standard)).is_empty(),
        "标准对局下 TIME_890 不应把自身衍生物当作来源母卡"
    );
    assert!(
        parent_ids("TIME_890", Some(RelatedParentScope::Wild)).is_empty(),
        "狂野对局下 TIME_890 同样不应把自身衍生物当作来源母卡"
    );
    let time_890_tokens: Vec<String> =
        hm_core::CardsDb::related_groups_in(&db, "TIME_890", Some(RelatedParentScope::Standard))
            .tokens
            .into_iter()
            .map(|c| c.id)
            .collect();
    assert!(
        time_890_tokens.contains(&"TIME_890t".to_owned())
            && time_890_tokens.contains(&"TIME_890t2".to_owned()),
        "TIME_890 自身衍生物仍保留在 tokens 中：{time_890_tokens:?}"
    );
    assert_eq!(
        parent_ids(
            "TIME_890",
            Some(RelatedParentScope::Arena {
                game_build: Some(258_741),
            })
        ),
        ["TOT_332"]
    );
    assert_eq!(parent_ids("TIME_890", None), ["TOT_332"]);
    // 反向查询衍生物：主卡 TIME_890 保留为来源母卡，同辈衍生物 TIME_890t2 留在相关衍生卡而非母卡
    assert_eq!(
        parent_ids("TIME_890t", Some(RelatedParentScope::Standard)),
        ["TIME_890"]
    );
    assert_eq!(
        parent_ids("TIME_890t2", Some(RelatedParentScope::Standard)),
        ["TIME_890"]
    );
    let time_890t_arena = parent_ids(
        "TIME_890t",
        Some(RelatedParentScope::Arena {
            game_build: Some(258_741),
        }),
    );
    assert!(
        time_890t_arena.contains(&"TIME_890".to_owned())
            && time_890t_arena.contains(&"TOT_332".to_owned())
            && !time_890t_arena.contains(&"TIME_890t2".to_owned()),
        "竞技场查询 TIME_890t 保留主卡与姆诺兹多，排除同辈衍生物：{time_890t_arena:?}"
    );

    // 可收藏牌在标准/狂野过滤后为空时不回落，绝不把竞技场来源塞进来
    assert!(parent_ids("TIME_005", Some(RelatedParentScope::Standard)).is_empty());
    assert!(parent_ids("TIME_005", Some(RelatedParentScope::Wild)).is_empty());
    assert_eq!(
        parent_ids(
            "TIME_005",
            Some(RelatedParentScope::Arena {
                game_build: Some(258_741),
            })
        ),
        ["TOT_332"]
    );

    // 火球术：标准把 EX1_559 对齐到 CORE_EX1_559 并剔除狂野/对决/经典；竞技场 37.0 保留核心与度假胜地；乱斗保留 TB；经典只留 VANILLA
    assert_eq!(
        parent_ids("CORE_CS2_029", Some(RelatedParentScope::Standard)),
        ["CORE_EX1_559"]
    );
    assert_eq!(
        parent_ids("CORE_CS2_029", Some(RelatedParentScope::Wild)),
        ["GIFT_02", "WORK_027t3", "TOY_373", "EX1_559"]
    );
    assert_eq!(
        parent_ids(
            "CORE_CS2_029",
            Some(RelatedParentScope::Arena {
                game_build: Some(258_741),
            })
        ),
        ["WORK_027t3", "CORE_EX1_559"]
    );
    assert_eq!(
        parent_ids("CORE_CS2_029", Some(RelatedParentScope::TavernBrawl)),
        [
            "GIFT_02",
            "PVPDR_DMF_Shamant1",
            "WORK_027t3",
            "TOY_373",
            "EX1_559"
        ]
    );
    assert_eq!(
        parent_ids("CORE_CS2_029", Some(RelatedParentScope::Classic)),
        ["VAN_PRO_001c"]
    );
    // 历史竞技场赛季未知时不裁剪构筑系列，但仍排除对决/经典
    assert_eq!(
        parent_ids(
            "CORE_CS2_029",
            Some(RelatedParentScope::Arena {
                game_build: Some(200_000),
            })
        ),
        ["GIFT_02", "WORK_027t3", "TOY_373", "EX1_559"]
    );

    // 混写 Core_ 印次对齐（LOE_115 -> Core_LOE_115）
    assert_eq!(
        parent_ids("LOE_115a", Some(RelatedParentScope::Standard)),
        ["Core_LOE_115"]
    );
    assert_eq!(
        parent_ids("LOE_115a", Some(RelatedParentScope::Wild)),
        ["LOE_115"]
    );

    // 不可收藏衍生物在标准内无来源时回落到狂野构筑，但仍剔除战棋来源；战棋模式内反过来只留战棋来源
    assert_eq!(
        parent_ids("RLK_705t", Some(RelatedParentScope::Standard)),
        ["RLK_705"]
    );
    assert_eq!(
        parent_ids("RLK_705t", Some(RelatedParentScope::Battlegrounds)),
        ["TB_BaconShop_HP_049"]
    );

    // 赛制过滤发生在 8 张上限截断之前：9 张狂野币源不会把标准币源挤出配额
    assert_eq!(
        parent_ids("GAME_005", Some(RelatedParentScope::Standard)),
        ["CATA_200", "TIME_713"]
    );
    assert_eq!(parent_ids("GAME_005", None).len(), RELATED_PARENTS_MAX);
    assert!(
        !parent_ids("GAME_005", None).contains(&"CATA_200".to_string()),
        "基线对照：未按赛制过滤时前 8 张狂野币源已占满上限"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn secrets_pool_dedupes_by_name_and_filters_format() {
    let dir = tmp_dir("secrets");
    let mut db = db_in(&dir);
    let mk = |id: &str, set: &str, name: &str| CardDataWire {
        id: id.into(),
        dbf_id: id.len() as i64 * 7,
        name: name.into(),
        cost: 2.0,
        card_type: Some("SPELL".into()),
        card_class: Some("MAGE".into()),
        set: Some(set.into()),
        collectible: Some(true),
        mechanics: Some(vec!["SECRET".into()]),
        ..CardDataWire::default()
    };
    db.load_from_array(vec![
        mk("OLD_1", "EXPERT1", "同名奥秘"),
        mk("CORE_1", "CORE", "同名奥秘"),
        mk("VAN_X", "VANILLA", "经典专用"),
        mk("WILD_1", "GVG", "狂野奥秘"),
    ]);
    let wild = db.secrets_of_class_with("MAGE", CardPoolFormat::Wild, |_| false);
    let ids: Vec<&str> = wild.iter().map(|c| c.id.as_str()).collect();
    assert!(!ids.contains(&"VAN_X"), "VANILLA 必须排除：{ids:?}");
    assert_eq!(ids.len(), 2, "同名去重后只剩两张：{ids:?}");
    assert!(ids.contains(&"OLD_1"), "先到先得：{ids:?}");
    // 规则表覆盖版本优先。注意：缓存键不含触发表，
    // 所以换判据前必须清缓存，否则拿到的是上一次的结果。
    db.clear_pool_caches();
    let known = db.secrets_of_class_with("MAGE", CardPoolFormat::Wild, |id| id == "CORE_1");
    assert!(known.iter().any(|c| c.id == "CORE_1"));
    // 标准只收白名单
    db.clear_pool_caches();
    let std_pool = db.secrets_of_class_with("MAGE", CardPoolFormat::Standard, |_| false);
    assert_eq!(std_pool.len(), 1);
    assert_eq!(std_pool[0].id, "CORE_1");
    // none 恒空
    assert!(db
        .secrets_of_class_with("MAGE", CardPoolFormat::None, |_| false)
        .is_empty());
    // 经典只出 VANILLA；竞技场按赛季白名单（EXPERT1 / GVG 不在 36.0 池里）
    db.clear_pool_caches();
    let classic = db.secrets_of_class_with("MAGE", CardPoolFormat::Classic, |_| false);
    assert_eq!(
        classic.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        vec!["VAN_X"]
    );
    let arena = db.secrets_of_class_with("MAGE", CardPoolFormat::Arena, |_| false);
    assert_eq!(
        arena.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        vec!["CORE_1"]
    );
    // trait 入口与固有方法同一套裁剪
    db.clear_pool_caches();
    let via_trait =
        hm_core::CardsDb::secrets_of_class(&db, "MAGE", hm_core::cards_db::CardPoolFormat::Classic);
    assert_eq!(via_trait.len(), 1);
    assert_eq!(via_trait[0].id, "VAN_X");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 竞技场 / 经典两档的同名多版本取舍同样由「哪条路先跑」钉死：带规则表的一条先填缓存，之后无规则表的
/// trait 路径读到的就是触发表覆盖的那一版（宿主预热依赖的正是这一点，所以四档格式都得预热）；反过来
/// trait 先跑则「先到先得」，把触发表外的版本钉进缓存，带规则表的一条也翻不回来。眼下三份随包 / 金标
/// 快照里竞技场白名单与 `VANILLA` 系列都没有同名多版本奥秘，这里用造的卡锁住该性质。
#[test]
fn arena_and_classic_secret_pools_pin_whichever_path_runs_first() {
    fn ids(pool: &[CardData]) -> Vec<&str> {
        pool.iter().map(|c| c.id.as_str()).collect()
    }
    let dir = tmp_dir("secrets-arena-classic");
    let mut db = db_in(&dir);
    let mk = |id: &str, set: &str, name: &str| CardDataWire {
        id: id.into(),
        dbf_id: id.len() as i64 * 7,
        name: name.into(),
        cost: 3.0,
        card_type: Some("SPELL".into()),
        card_class: Some("MAGE".into()),
        set: Some(set.into()),
        collectible: Some(true),
        mechanics: Some(vec!["SECRET".into()]),
        ..CardDataWire::default()
    };
    // 触发表外的那版排在前面：「先到先得」会挑中它。TITANS / CORE 都在竞技场白名单里，
    // 两张 VANILLA 都能进经典池
    db.load_from_array(vec![
        mk("TTN_X", "TITANS", "同名竞技场奥秘"),
        mk("CORE_EX1_289", "CORE", "同名竞技场奥秘"),
        mk("VAN_TTN_X", "VANILLA", "同名经典奥秘"),
        mk("VAN_EX1_289", "VANILLA", "同名经典奥秘"),
    ]);
    let ruled = |id: &str| id == "CORE_EX1_289" || id == "VAN_EX1_289";

    // 带规则表先跑：两档都留触发表覆盖的那版
    let arena = db.secrets_of_class_with("MAGE", CardPoolFormat::Arena, ruled);
    assert_eq!(ids(&arena), ["CORE_EX1_289"]);
    let classic = db.secrets_of_class_with("MAGE", CardPoolFormat::Classic, ruled);
    assert_eq!(ids(&classic), ["VAN_EX1_289"]);
    // 不清缓存：trait 路径读到的是被钉住的同一结果
    let via_trait = hm_core::CardsDb::secrets_of_class(&db, "MAGE", CardPoolFormat::Arena);
    assert_eq!(
        ids(&via_trait),
        ["CORE_EX1_289"],
        "竞技场档缓存该由带规则表的那条钉住"
    );
    let via_trait = hm_core::CardsDb::secrets_of_class(&db, "MAGE", CardPoolFormat::Classic);
    assert_eq!(
        ids(&via_trait),
        ["VAN_EX1_289"],
        "经典档缓存该由带规则表的那条钉住"
    );

    // 反过来 trait 先跑：先到先得，钉住的是触发表外的那版——预热要抢在前面的原因
    db.clear_pool_caches();
    let via_trait = hm_core::CardsDb::secrets_of_class(&db, "MAGE", CardPoolFormat::Arena);
    assert_eq!(ids(&via_trait), ["TTN_X"]);
    let via_trait = hm_core::CardsDb::secrets_of_class(&db, "MAGE", CardPoolFormat::Classic);
    assert_eq!(ids(&via_trait), ["VAN_TTN_X"]);
    let arena = db.secrets_of_class_with("MAGE", CardPoolFormat::Arena, ruled);
    assert_eq!(
        ids(&arena),
        ["TTN_X"],
        "缓存已被 trait 路径钉死，带规则表也翻不回来"
    );
    let classic = db.secrets_of_class_with("MAGE", CardPoolFormat::Classic, ruled);
    assert_eq!(ids(&classic), ["VAN_TTN_X"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn collectible_pool_prefers_core_on_name_clash() {
    let dir = tmp_dir("pool");
    let mut db = db_in(&dir);
    let mk = |id: &str, set: &str| CardDataWire {
        id: id.into(),
        dbf_id: id.len() as i64,
        name: "重名".into(),
        cost: 1.0,
        set: Some(set.into()),
        collectible: Some(true),
        ..CardDataWire::default()
    };
    db.load_from_array(vec![mk("OLD", "EXPERT1"), mk("CORE_NEW", "CORE")]);
    let pool = db.collectible_pool_filtered(&any_class(), CardPoolFormat::Wild, None);
    assert_eq!(pool.len(), 1);
    assert_eq!(pool[0].id, "CORE_NEW", "标准同名优先 CORE");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 旧核心影子版本（CORE_HIDDEN）不进狂野生成池与奥秘池——以前同名去重先到先得，
/// 留下的是影子版的过期卡面（6 费）而不是现行的 5 费版本。
#[test]
fn core_hidden_shadows_stay_out_of_generation_and_secret_pools() {
    let dir = tmp_dir("core-hidden");
    let mut db = db_in(&dir);
    let mk = |id: &str, dbf: i64, set: &str, name: &str, cost: f64, spell: bool| CardDataWire {
        id: id.into(),
        dbf_id: dbf,
        name: name.into(),
        cost,
        card_type: Some(if spell { "SPELL" } else { "MINION" }.into()),
        card_class: Some("ROGUE".into()),
        set: Some(set.into()),
        collectible: Some(true),
        mechanics: spell.then(|| vec!["SECRET".to_owned()]),
        ..CardDataWire::default()
    };
    db.load_from_array(vec![
        mk(
            "CORE_LOOT_204",
            102203,
            "PLACEHOLDER_202204",
            "Cheat Death",
            2.0,
            true,
        ),
        CardDataWire {
            set: None,
            ..mk("CORE_ICC_910", 1, "", "Pillager", 6.0, false)
        },
        mk("ICC_910", 2, "ICECROWN", "Pillager", 5.0, false),
        mk("CORE_SEC_1", 3, "CORE_HIDDEN", "Shadow Secret", 2.0, true),
        mk("SEC_1", 4, "LEGACY", "Shadow Secret", 2.0, true),
    ]);
    assert_eq!(
        db.get("CORE_LOOT_204").unwrap().set.as_deref(),
        Some("CORE_HIDDEN")
    );
    let wild = db.collectible_pool_filtered(&any_class(), CardPoolFormat::Wild, None);
    let ids: Vec<(&str, i64)> = wild.iter().map(|c| (c.id.as_str(), c.cost)).collect();
    assert_eq!(ids, [("SEC_1", 2), ("ICC_910", 5)]);
    let secrets = db.secrets_of_class_with("ROGUE", CardPoolFormat::Wild, |_| false);
    assert_eq!(
        secrets.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        ["SEC_1"]
    );
    let six_cost = GenPoolFilter {
        cost: Some(6),
        ..any_class()
    };
    assert!(db
        .collectible_pool_filtered(&six_cost, CardPoolFormat::Wild, None)
        .is_empty());
    assert!(UNGENERATABLE_SETS.contains(&"HERO_SKINS"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 普通生成池比照泰坦排除奇闻（FABLED / FABLED_PLUS）；`ids` 池与指名该机制的池照常。
#[test]
fn fabled_cards_stay_out_of_ordinary_generation_pools() {
    let dir = tmp_dir("fabled");
    let mut db = db_in(&dir);
    let mk = |id: &str, dbf: i64, mechanic: Option<&str>| CardDataWire {
        id: id.into(),
        dbf_id: dbf,
        name: format!("name-{id}"),
        cost: 5.0,
        card_type: Some("MINION".into()),
        set: Some("TIME_TRAVEL".into()),
        collectible: Some(true),
        mechanics: mechanic.map(|m| vec![m.to_owned()]),
        ..CardDataWire::default()
    };
    db.load_from_array(vec![
        mk("TIME_211", 1, Some("FABLED")),
        mk("TIME_005", 2, Some("FABLED_PLUS")),
        mk("TTN_1", 3, Some("TITAN")),
        mk("PLAIN", 4, None),
    ]);
    let ids = |filter: GenPoolFilter| -> Vec<String> {
        db.collectible_pool_filtered(&filter, CardPoolFormat::Wild, None)
            .into_iter()
            .map(|c| c.id)
            .collect()
    };
    let any = GenPoolFilter {
        any_class: Some(true),
        ..GenPoolFilter::default()
    };
    assert_eq!(ids(any.clone()), ["PLAIN"]);
    assert_eq!(
        ids(GenPoolFilter {
            mechanic: Some("FABLED".into()),
            ..any.clone()
        }),
        ["TIME_211"]
    );
    assert_eq!(
        ids(GenPoolFilter {
            ids: Some(vec!["TIME_211".into(), "TIME_005".into()]),
            ..any
        }),
        ["TIME_005", "TIME_211"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// `card-support-questions.md` Q26：“来自过去”的生成不出当前标准里有同名可收藏牌的旧版本；别的过去牌照常。
#[test]
fn past_pool_skips_old_versions_reprinted_in_standard() {
    let dir = tmp_dir("past-dupes");
    let mut db = db_in(&dir);
    let mk = |id: &str, dbf: i64, name: &str, set: &str| CardDataWire {
        id: id.into(),
        dbf_id: dbf,
        name: name.into(),
        cost: 1.0,
        card_type: Some("SPELL".into()),
        set: Some(set.into()),
        collectible: Some(true),
        ..CardDataWire::default()
    };
    db.load_from_array(vec![
        mk("BOT_OLD", 1, "闪电箭", "BOOMSDAY"),
        mk("CORE_BOT_OLD", 2, "闪电箭", "CORE"),
        mk("BOT_ONLY", 3, "只在过去", "BOOMSDAY"),
    ]);
    let filter = GenPoolFilter {
        any_class: Some(true),
        ..GenPoolFilter::default()
    };
    assert_eq!(
        db.generation_pool(&filter, CardPoolFormat::Wild, None, true)
            .ids,
        ["BOT_ONLY"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 三种来路共用的 HSJSON 卡表：一张过去系列（BOOMSDAY）的可收藏法术，一张当前标准（BE）的。
fn past_pool_cards() -> Value {
    json!([
        { "id": "BOT_PAST", "dbfId": 1, "name": "过去的牌", "cost": 1, "type": "SPELL",
          "set": "BOOMSDAY", "collectible": true },
        { "id": "BE_NOW", "dbfId": 2, "name": "当前的牌", "cost": 1, "type": "SPELL",
          "set": "BE", "collectible": true }
    ])
}

fn past_pool_ids(db: &CardsDb) -> Option<Vec<String>> {
    hm_core::CardsDb::past_pool(db, &any_class(), None)
        .map(|cards| cards.into_iter().map(|c| c.id).collect())
}

/// 随包快照就是 [`PAST_SETS_BUILD`]（卡表确定是该 build）→ 过去系列池有值；只读快照同一份索引。
#[test]
fn past_pool_is_given_for_the_bundled_snapshot_of_its_build() {
    use std::io::Write as _;
    let dir = tmp_dir("past-bundled");
    let bundled = dir.join("bundled");
    std::fs::create_dir_all(&bundled).expect("mkdir");
    let snapshot = snapshot::CardsSnapshot {
        v: snapshot::CARDS_SNAPSHOT_VERSION,
        locale: "zhCN".into(),
        build: PAST_SETS_BUILD,
        generated_at: "2026-11-07".into(),
        cards: map_hsjson_cards(&past_pool_cards()).expect("裁剪"),
    };
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(
        snapshot::encode_cards_snapshot(&snapshot)
            .expect("encode")
            .as_bytes(),
    )
    .expect("gzip");
    std::fs::write(
        bundled.join(cards_snapshot_file_name("zhCN")),
        gz.finish().expect("gzip"),
    )
    .expect("write");
    let mut db = CardsDb::new(
        dir.join("cache"),
        CardsDbOptions {
            bundled_dir: Some(bundled),
            ..CardsDbOptions::default()
        },
    );
    db.load(&StubHttpClient::new(), "zhCN", false); // 全部 404 = 离线
    assert_eq!(db.source, Some(CardsDbSource::Bundled));
    assert_eq!(db.build, Some(PAST_SETS_BUILD));
    assert_eq!(past_pool_ids(&db), Some(vec!["BOT_PAST".to_owned()]));
    assert_eq!(
        past_pool_ids(&db.snapshot_copy()),
        Some(vec!["BOT_PAST".to_owned()]),
        "只读快照共用索引，判据一起带过去"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 按 `latest/` 别名下载、`build` 只是保守估计恰好等于 [`PAST_SETS_BUILD`] 的卡表，补充事实不管是
/// 未知还是继承（记录逐卡全同也一样——继承不证明系列成员与该 build 一致），过去系列池都按未知处理；
/// 落盘重开、以及只盖了 build 没有正文证明的缓存同样如此。
#[test]
fn past_pool_is_withheld_when_the_build_is_only_estimated() {
    let cards = past_pool_cards();
    let alias_url = snapshot::hsjson_cards_url("zhCN");
    let reviewed_url = snapshot::hsjson_build_cards_url(PAST_SETS_BUILD, "zhCN");

    // 未知：镜像只同步了 latest/（build 目录 404），比对也比不了
    let dir = tmp_dir("past-alias-unknown");
    let stub = StubHttpClient::new();
    stub.route_bytes(
        snapshot::HSJSON_LATEST_INDEX_URL,
        snapshot::hsjson_fixture::latest_index(PAST_SETS_BUILD),
    );
    stub.route_json(&alias_url, &cards);
    let mut db = db_in(&dir);
    db.load(&stub, "zhCN", true);
    assert_eq!(db.source, Some(CardsDbSource::Network));
    assert_eq!(db.build, Some(PAST_SETS_BUILD), "估计值恰好等于已核实版本");
    assert_eq!(db.facts_build, None);
    assert_eq!(
        hm_core::CardsDb::mechanic_facts(&db, "BOT_PAST"),
        MechanicFacts::Unknown
    );
    assert_eq!(past_pool_ids(&db), None);
    let mut reopened = db_in(&dir);
    assert!(reopened.load_cache_only("zhCN"));
    assert_eq!(reopened.build, Some(PAST_SETS_BUILD));
    assert_eq!(
        past_pool_ids(&reopened),
        None,
        "重开：meta 只盖了估计的 build"
    );
    let _ = std::fs::remove_dir_all(&dir);

    // 继承：下载前探不到 build，下载别名之后才探到已核实版本，逐卡比对记录全同。
    let dir = tmp_dir("past-alias-inherit");
    let stub = StubHttpClient::new();
    stub.route_json(&alias_url, &cards);
    stub.route_json(&reviewed_url, &cards);
    let http = SequencedIndex {
        stub,
        bodies: Mutex::new(
            [
                "<html>no build here</html>".to_owned(),
                snapshot::hsjson_fixture::latest_index(PAST_SETS_BUILD),
            ]
            .into_iter()
            .collect(),
        ),
    };
    let mut db = db_in(&dir);
    db.load(&http, "zhCN", true);
    assert_eq!(db.source, Some(CardsDbSource::Network));
    assert_eq!(http.stub.call_count(&alias_url), 1, "走的是别名");
    assert_eq!(db.build, Some(PAST_SETS_BUILD), "下载后探到的 build 盖章");
    assert_eq!(
        db.facts_build,
        Some(PAST_SETS_BUILD),
        "补充事实从已核实版本继承"
    );
    assert_eq!(
        hm_core::CardsDb::mechanic_facts(&db, "BOT_PAST"),
        MechanicFacts::Inherited
    );
    assert_eq!(
        past_pool_ids(&db),
        None,
        "继承的事实版本不证明卡表就是该 build"
    );
    let mut reopened = db_in(&dir);
    assert!(reopened.load_cache_only("zhCN"));
    assert_eq!(
        hm_core::CardsDb::mechanic_facts(&reopened, "BOT_PAST"),
        MechanicFacts::Inherited
    );
    assert_eq!(past_pool_ids(&reopened), None);
    let _ = std::fs::remove_dir_all(&dir);

    // 只盖了 build、没有正文证明的缓存
    let dir = tmp_dir("past-unproven-cache");
    seed_cache(&dir, PAST_SETS_BUILD, &cards);
    let mut db = db_in(&dir);
    assert!(db.load_cache_only("zhCN"));
    assert_eq!(db.build, Some(PAST_SETS_BUILD));
    assert_eq!(past_pool_ids(&db), None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 按 build 目录下载到的卡表就是 [`PAST_SETS_BUILD`] → 有值；meta 记了正文摘要，重开仍确定。
#[test]
fn past_pool_is_given_for_a_build_directory_download() {
    let dir = tmp_dir("past-build-dir");
    let stub = StubHttpClient::new();
    stub.route_bytes(
        snapshot::HSJSON_LATEST_INDEX_URL,
        snapshot::hsjson_fixture::latest_index(PAST_SETS_BUILD),
    );
    stub.route_json(
        snapshot::hsjson_build_cards_url(PAST_SETS_BUILD, "zhCN"),
        &past_pool_cards(),
    );
    let mut db = db_in(&dir);
    db.load(&stub, "zhCN", true);
    assert_eq!(db.source, Some(CardsDbSource::Network));
    assert_eq!(db.build, Some(PAST_SETS_BUILD));
    assert_eq!(db.facts_build, Some(PAST_SETS_BUILD));
    assert_eq!(past_pool_ids(&db), Some(vec!["BOT_PAST".to_owned()]));
    let mut reopened = db_in(&dir);
    assert!(reopened.load_cache_only("zhCN"));
    assert_eq!(
        past_pool_ids(&reopened),
        Some(vec!["BOT_PAST".to_owned()]),
        "meta 记了正文摘要，重开仍确定是该 build"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// `card-support-questions.md` Q25：任务、带 `DONT_PICK_FROM_SUBSETS` 标志的牌与几张点名的单卡不进普通生成池；
/// `ids` 池与点名机制的池照常（成员带标志也照常）。
#[test]
fn quests_and_named_cards_stay_out_of_ordinary_generation_pools() {
    let dir = tmp_dir("quests");
    let mut db = db_in(&dir);
    let mk = |id: &str, dbf: i64, mechanic: Option<&str>| CardDataWire {
        id: id.into(),
        dbf_id: dbf,
        name: format!("name-{id}"),
        cost: 1.0,
        card_type: Some("SPELL".into()),
        set: Some("UNGORO".into()),
        collectible: Some(true),
        mechanics: mechanic.map(|m| vec![m.to_owned()]),
        ..CardDataWire::default()
    };
    db.load_from_array(vec![
        CardDataWire {
            mechanics: Some(vec!["QUEST".into(), "DONT_PICK_FROM_SUBSETS".into()]),
            ..mk("UNG_028", 1, None)
        },
        mk("TOY_378", 2, None),
        mk("JAIL_500", 3, None),
        mk("PLAIN", 4, None),
        mk("DRG_099", 5, Some("DONT_PICK_FROM_SUBSETS")),
    ]);
    let ids = |filter: GenPoolFilter| -> Vec<String> {
        db.collectible_pool_filtered(&filter, CardPoolFormat::Wild, None)
            .into_iter()
            .map(|c| c.id)
            .collect()
    };
    let any = GenPoolFilter {
        any_class: Some(true),
        ..GenPoolFilter::default()
    };
    assert_eq!(ids(any.clone()), ["PLAIN"]);
    assert_eq!(
        ids(GenPoolFilter {
            mechanic: Some("QUEST".into()),
            ..any.clone()
        }),
        ["UNG_028"],
        "点名机制的池不受标志影响"
    );
    assert_eq!(
        ids(GenPoolFilter {
            ids: Some(vec!["TOY_378".into(), "DRG_099".into()]),
            ..any
        }),
        ["DRG_099", "TOY_378"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn delayed_battlecry_wakeups_are_only_excluded_from_random_board_pools() {
    let dir = tmp_dir("random-board");
    let mut db = db_in(&dir);
    let minion = |id: &str, dbf_id, mechanics: &[&str]| CardDataWire {
        id: id.into(),
        dbf_id,
        name: id.into(),
        cost: 4.0,
        card_type: Some("MINION".into()),
        set: Some("BLACK_TEMPLE".into()),
        collectible: Some(true),
        mechanics: Some(mechanics.iter().map(|tag| (*tag).into()).collect()),
        ..CardDataWire::default()
    };
    db.load_from_array(vec![
        minion("BT_850", 58_549, &["DORMANT", "BATTLECRY"]),
        CardDataWire {
            set: Some("LOOTAPALOOZA".into()),
            ..minion("LOOT_526", 46_454, &["DORMANT", "BATTLECRY"])
        },
        minion("AUTO_WAKE_DORMANT", 2, &["DORMANT"]),
        minion("COLOSSAL_EXAMPLE", 1, &["COLOSSAL"]),
    ]);
    let filter = GenPoolFilter {
        card_type: Some("MINION".into()),
        any_class: Some(true),
        ..GenPoolFilter::default()
    };
    let ids = |filter: &GenPoolFilter| {
        db.collectible_pool_filtered(filter, CardPoolFormat::Wild, None)
            .into_iter()
            .map(|c| c.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids(&filter),
        [
            "AUTO_WAKE_DORMANT",
            "BT_850",
            "COLOSSAL_EXAMPLE",
            "LOOT_526"
        ]
    );
    assert_eq!(
        ids(&GenPoolFilter {
            random_to_board: Some(true),
            any: Some(vec![GenPoolFilter {
                cost: Some(4),
                ..GenPoolFilter::default()
            }]),
            ..filter
        }),
        ["AUTO_WAKE_DORMANT"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 竞技场单卡禁配只作用于普通生成。围攻城门已有当季法术发现出选证据。
#[test]
fn arena_bans_only_apply_to_arena_generation() {
    let dir = tmp_dir("arena-bans");
    let mut db = db_in(&dir);
    let mk = |id: &str, dbf: i64| CardDataWire {
        id: id.into(),
        dbf_id: dbf,
        name: format!("name-{id}"),
        cost: 1.0,
        card_type: Some("SPELL".into()),
        set: Some("TIME_TRAVEL".into()),
        collectible: Some(true),
        ..CardDataWire::default()
    };
    let mut sidequest = mk("TLC_EVENT_400", 120_648);
    sidequest.set = Some("EVENT".into());
    sidequest.mechanics = Some(vec!["SIDE_QUEST".into()]);
    db.load_from_array(vec![mk("END_001", 1), mk("PLAIN", 2), sidequest]);
    let any = GenPoolFilter {
        any_class: Some(true),
        ..GenPoolFilter::default()
    };
    let ids = |filter: &GenPoolFilter, format| -> Vec<String> {
        db.collectible_pool_filtered(filter, format, None)
            .into_iter()
            .map(|c| c.id)
            .collect()
    };
    assert_eq!(ids(&any, CardPoolFormat::Arena), ["PLAIN", "TLC_EVENT_400"]);
    assert_eq!(
        ids(&any, CardPoolFormat::Wild),
        ["END_001", "PLAIN", "TLC_EVENT_400"]
    );
    let named = GenPoolFilter {
        ids: Some(vec!["END_001".into()]),
        ..any
    };
    assert_eq!(
        ids(&named, CardPoolFormat::Arena),
        ["END_001"],
        "点名的池照常"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// trait 侧的 `collectible_pool` 与本包的
/// `collectible_pool_filtered` 同口径：格式裁剪照旧，过滤器为空即全卡池。
#[test]
fn trait_collectible_pool_applies_format_and_filter() {
    let dir = tmp_dir("fmt");
    let mut db = db_in(&dir);
    let mut wild_only = card("W_1", 1, 1.0);
    wild_only.set = Some("GVG".into());
    db.load_from_array(vec![card("S_1", 2, 1.0), wild_only]);
    let any = GenPoolFilter {
        any_class: Some(true),
        ..GenPoolFilter::default()
    };
    let ids = |v: Vec<CardData>| -> Vec<String> { v.into_iter().map(|c| c.id).collect() };
    assert_eq!(
        ids(hm_core::CardsDb::collectible_pool(
            &db,
            &any,
            hm_core::cards_db::CardPoolFormat::Standard,
            None
        )),
        vec!["S_1".to_string()],
        "standard 只留标准系列"
    );
    assert_eq!(
        hm_core::CardsDb::collectible_pool(
            &db,
            &any,
            hm_core::cards_db::CardPoolFormat::Wild,
            None
        )
        .len(),
        2,
        "wild = 全卡池"
    );
    assert!(
        hm_core::CardsDb::collectible_pool(
            &db,
            &any,
            hm_core::cards_db::CardPoolFormat::None,
            None
        )
        .is_empty(),
        "none 不出候选"
    );
    let minions_only = GenPoolFilter {
        any_class: Some(true),
        card_type: Some("MINION".into()),
        ..GenPoolFilter::default()
    };
    assert!(
        hm_core::CardsDb::collectible_pool(
            &db,
            &minions_only,
            hm_core::cards_db::CardPoolFormat::Wild,
            None
        )
        .is_empty(),
        "夹具卡没有 type，随从过滤器一张都不该命中"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn search_filters_and_limits() {
    let dir = tmp_dir("search");
    let mut db = db_in(&dir);
    let mk = |id: &str, name: &str, cost: f64, ty: &str, rarity: &str| CardDataWire {
        id: id.into(),
        dbf_id: id.len() as i64 * 11,
        name: name.into(),
        cost,
        card_type: Some(ty.into()),
        rarity: Some(rarity.into()),
        card_class: Some("MAGE".into()),
        collectible: Some(true),
        ..CardDataWire::default()
    };
    let mut initial_hero = mk("HERO_1", "fire hero", 0.0, "HERO", "FREE");
    initial_hero.set = Some("HERO_SKINS".into());
    db.load_from_array(vec![
        mk("AAA_1", "fireball", 4.0, "SPELL", "FREE"),
        mk("AAA_2", "firelands", 9.0, "MINION", "LEGENDARY"),
        mk("BBB_1", "frost", 3.0, "SPELL", "COMMON"),
        mk("HERO_CARD", "fire hero card", 6.0, "HERO", "LEGENDARY"),
        initial_hero,
    ]);
    let hits = db.search_collectible("fire", 30, &SearchFilter::default());
    let ids: Vec<&str> = hits.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["AAA_1", "HERO_CARD", "AAA_2"],
        "可收藏英雄牌按名称可搜：{ids:?}"
    );
    let heroes = db.search_collectible(
        "",
        30,
        &SearchFilter {
            card_class: Some("MAGE".into()),
            card_type: Some("HERO".into()),
            ..SearchFilter::default()
        },
    );
    assert_eq!(
        heroes.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        ["HERO_CARD"],
        "职业浏览保留英雄卡，排除初始英雄"
    );
    // FREE 归 COMMON 桶
    let common = db.search_collectible(
        "fire",
        30,
        &SearchFilter {
            rarity: Some("common".into()),
            ..SearchFilter::default()
        },
    );
    assert_eq!(common.len(), 1);
    assert_eq!(common[0].id, "AAA_1");
    // 7+ 费
    let expensive = db.search_collectible(
        "fire",
        30,
        &SearchFilter {
            cost: Some("7+".into()),
            ..SearchFilter::default()
        },
    );
    assert_eq!(expensive.len(), 1);
    assert_eq!(expensive[0].id, "AAA_2");
    // 少于两字符且无职业过滤 → 空
    assert!(db
        .search_collectible("f", 30, &SearchFilter::default())
        .is_empty());
    // limit 生效
    assert_eq!(
        db.search_collectible("fire", 1, &SearchFilter::default())
            .len(),
        1
    );
    let mut wild = mk("OLD", "fire wild", 0.0, "SPELL", "COMMON");
    wild.set = Some("GVG".into());
    let mut standard = mk("NEW", "fire standard", 6.0, "HERO", "LEGENDARY");
    standard.set = Some("CORE".into());
    let mut shadow = mk("CORE_OLD", "fire wild", 0.0, "SPELL", "COMMON");
    shadow.set = Some("PLACEHOLDER_202204".into());
    shadow.dbf_id = 180;
    standard.dbf_id = 181;
    let mut classic = mk("VAN_OLD", "fire wild", 1.0, "SPELL", "COMMON");
    classic.set = Some("VANILLA".into());
    classic.dbf_id = 182;
    db.load_from_array(vec![shadow, classic, wild, standard]);
    let hits = db.search_collectible("fire", 30, &SearchFilter::default());
    assert_eq!(
        hits.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        ["OLD", "NEW"],
        "构筑候选保留狂野原版和现行核心版"
    );
    let shadow = db.get_by_dbf(180).expect("历史卡号仍可读取");
    assert_eq!(shadow.set.as_deref(), Some("CORE_HIDDEN"));
    assert_eq!(db.builder_card(shadow).deck_eligible, Some(false));
    let classic = db.get_by_dbf(182).expect("历史经典卡号仍可读取");
    assert_eq!(classic.id, "VAN_OLD");
    assert_eq!(db.builder_card(classic).deck_eligible, Some(false));
    assert_eq!(
        db.search_collectible("fire", 1, &SearchFilter::default())[0].id,
        "OLD",
        "狂野保留仍可构筑的旧系列"
    );
    let standard = db.search_collectible(
        "fire",
        1,
        &SearchFilter {
            standard_only: true,
            ..SearchFilter::default()
        },
    );
    assert_eq!(standard[0].id, "NEW", "标准过滤必须先于 limit");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn builder_search_applies_wild_bans_only_to_the_requested_format() {
    let dir = tmp_dir("wild_search");
    let mut db = db_in(&dir);
    db.load_from_array(
        [
            ("EDR_271", 115_809, "Grove Shaper", "EMERALD_DREAM"),
            (
                "JAIL_509",
                126_125,
                "Godfrey the Betrayer",
                "ESCAPEFROM_VIOLET_HOLD",
            ),
            (
                "ETC_541",
                92_237,
                "Tony, King of Piracy",
                "BATTLE_OF_THE_BANDS",
            ),
        ]
        .into_iter()
        .map(|(id, dbf_id, name, set)| CardDataWire {
            id: id.into(),
            dbf_id,
            name: name.into(),
            set: Some(set.into()),
            card_type: Some("MINION".into()),
            collectible: Some(true),
            ..CardDataWire::default()
        })
        .collect(),
    );
    let wild = SearchFilter {
        wild_only: true,
        ..SearchFilter::default()
    };
    let standard = SearchFilter {
        standard_only: true,
        ..SearchFilter::default()
    };
    assert!(db.search_collectible("JAIL_509", 30, &wild).is_empty());
    for id in ["EDR_271", "ETC_541"] {
        assert_eq!(db.search_collectible(id, 30, &wild)[0].id, id);
    }
    for id in ["EDR_271", "JAIL_509"] {
        assert_eq!(db.search_collectible(id, 30, &standard)[0].id, id);
        assert_eq!(
            db.search_collectible(id, 30, &SearchFilter::default())[0].id,
            id
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bundled_official_relations_cover_cthun_sources_and_treasure_fiend() {
    let cache = tempfile::tempdir().unwrap();
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let related: crate::cards::related::RelatedData =
        serde_json::from_slice(&std::fs::read(data.join("related-cards.json")).unwrap()).unwrap();
    let mut db = CardsDb::new(
        cache.path(),
        CardsDbOptions {
            bundled_dir: Some(data),
            ..Default::default()
        },
    );
    db.set_related(related);
    for locale in ["zhCN", "enUS"] {
        db.load(&crate::net::http_client::OfflineHttpClient, locale, false);
        let treasure = db.get("BE_EVENT_103").unwrap();
        assert!(db
            .related
            .construction
            .as_ref()
            .unwrap()
            .card(treasure.dbf_id)
            .is_some());
        for source in ["BE_012", "BE_204", "BE_726", "BE_014", "BE_771", "BE_778"] {
            let tokens = db.related_groups(source).tokens;
            for ability in ["BE_013t1", "BE_013t2", "BE_013t3", "BE_013t4"] {
                assert_eq!(
                    tokens.iter().filter(|c| c.id == ability).count(),
                    1,
                    "{locale} {source} {ability}"
                );
            }
        }
    }
}

#[test]
fn bundled_construction_allows_active_37_2_cards_in_sideboards() {
    let cache = tempfile::tempdir().unwrap();
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let mut related: crate::cards::related::RelatedData =
        serde_json::from_slice(&std::fs::read(data.join("related-cards.json")).unwrap()).unwrap();
    let mut db = CardsDb::new(
        cache.path(),
        CardsDbOptions {
            bundled_dir: Some(data),
            ..CardsDbOptions::default()
        },
    );
    db.set_related(related.clone());

    for locale in ["zhCN", "enUS"] {
        db.load(&crate::net::http_client::OfflineHttpClient, locale, false);
        for (id, class) in [
            ("BE_EVENT_106", "DRUID"),
            ("BE_EVENT_107", "WARRIOR"),
            ("BE_EVENT_108", "ROGUE"),
        ] {
            let card = db.get(id).expect("活动牌已存在于随包卡库");
            assert!(db.construction_of(card.dbf_id).is_some(), "{locale} {id}");
            let candidates = db.search_collectible(
                id,
                20,
                &SearchFilter {
                    card_class: Some(class.into()),
                    wild_only: true,
                    sideboard_owner: Some(hm_contract::deck_rules::ETC_DBF),
                    ..SearchFilter::default()
                },
            );
            assert!(candidates.iter().any(|card| card.id == id), "{locale} {id}");
        }
    }

    let seal = db.get("BE_EVENT_106").unwrap().dbf_id;
    let official = related.construction.as_mut().unwrap();
    official.covered.push(seal);
    official.covered.sort_unstable();
    official.covered.dedup();
    official.cards.insert(
        seal.to_string(),
        hm_contract::ipc::DeckConstructionCard {
            banned_from_sideboard: true,
            ..Default::default()
        },
    );
    db.set_related(related);
    assert!(db.construction_of(seal).unwrap().banned_from_sideboard);

    db.set_related(Default::default());
    let face = CardDataWire::from(db.get("BE_EVENT_106").unwrap());
    for (build, eligible) in [
        (256_589, false),
        (258_741, true),
        (260_263, true),
        (260_747, true),
        (999_999, false),
    ] {
        db.load_from_array_with_build(vec![face.clone()], Some(build));
        assert_eq!(db.construction_of(seal).is_some(), eligible, "{build}");
    }
    db.load_from_array(vec![face]);
    assert!(db.construction_of(seal).is_none());
    db.load_from_array(Vec::new());
    assert!(db.construction_of(seal).is_none());
}

#[test]
fn old_event_sideboard_requires_a_verified_cache_body_even_without_mechanic_facts() {
    let cache = tempfile::tempdir().unwrap();
    let body = json!([card("BE_EVENT_106", 132_663, 4.0)]).to_string();
    std::fs::write(cache.path().join("cards-zhCN-v7.json"), &body).unwrap();
    let hash = hm_core::util::sha256_hex(body.as_bytes());
    for (stamp, eligible) in [
        (Some(hash), true),
        (None, false),
        (Some("0".repeat(64)), false),
    ] {
        std::fs::write(
            cache.path().join("cards-zhCN-v7.meta.json"),
            json!({"v":1, "build":258_741, "bodySha256":stamp}).to_string(),
        )
        .unwrap();
        let mut db = db_in(cache.path());
        assert!(db.load_cache_only("zhCN"));
        assert_eq!(db.construction_of(132_663).is_some(), eligible);
        assert_eq!(
            hm_core::CardsDb::mechanic_facts(&db, "BE_EVENT_106"),
            MechanicFacts::Unknown
        );
    }
}

#[test]
fn patch_37_2_2_draft_class_exceptions_and_printings() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = db_in(dir.path());
    for build in [Some(258_741), Some(260_748), None] {
        db.load_from_array_with_build(vec![], build);
        assert!(!db.arena_draft_reference_excludes("BE_996", None));
        assert!(!db.arena_draft_reference_excludes("WW_025", Some("rogue")));
    }
    for build in [260_263, 260_747] {
        db.load_from_array_with_build(vec![], Some(build));
        for id in [
            "BE_996",
            "Core_EX1_162",
            "CORE_WON_351",
            "CFM_325",
            "TIME_063",
        ] {
            assert!(db.arena_draft_reference_excludes(id, None), "{id}");
        }
        for (id, allowed) in [
            ("WW_025", "mage shaman"),
            ("WW_397", "mage shaman"),
            ("WW_428", "mage shaman"),
            ("TTN_479", "mage shaman"),
            ("VAC_442", "mage shaman"),
            ("DEEP_034", "mage shaman"),
            ("WW_435", "hunter"),
            ("WW_351", "hunter"),
            ("Core_LOE_039", "hunter"),
            ("YOG_514", "rogue shaman warlock"),
            ("KAR_062", "druid priest"),
            ("TLC_EVENT_400", "deathknight hunter"),
            ("TTN_723", "hunter rogue"),
            ("TIME_064", "deathknight hunter shaman"),
            (
                "CS3_022",
                "deathknight demonhunter hunter paladin rogue shaman warrior",
            ),
            (
                "CORE_GIL_534",
                "deathknight demonhunter hunter paladin rogue shaman warrior",
            ),
        ] {
            assert!(!db.arena_draft_reference_excludes(id, None));
            for class in crate::arena::ARENA_CLASS_CONTEXTS {
                assert_eq!(
                    db.arena_draft_reference_excludes(id, Some(class)),
                    !allowed.split_whitespace().any(|c| c == class),
                    "{id} {class}"
                );
            }
        }
        for reduced in ["VAC_514", "BE_285"] {
            for class in crate::arena::ARENA_CLASS_CONTEXTS {
                assert!(!db.arena_draft_reference_excludes(reduced, Some(class)));
            }
        }
    }
}

#[test]
fn bg_minions_group_by_tier() {
    let dir = tmp_dir("bg");
    let mut db = db_in(&dir);
    let mk = |id: &str, tier: f64, cost: f64| CardDataWire {
        id: id.into(),
        dbf_id: id.len() as i64 * 3,
        name: format!("n-{id}"),
        cost,
        tech_level: Some(tier),
        bg_pool: Some(true),
        ..CardDataWire::default()
    };
    let mut not_pool = mk("NP", 1.0, 1.0);
    not_pool.bg_pool = Some(false);
    db.load_from_array(vec![
        mk("T1_B", 1.0, 3.0),
        mk("T1_A", 1.0, 1.0),
        mk("T2", 2.0, 2.0),
        not_pool,
    ]);
    let tiers = db.bg_minions_by_tier();
    assert_eq!(tiers.len(), 2);
    let t1: Vec<&str> = tiers[&1].iter().map(|c| c.id.as_str()).collect();
    assert_eq!(t1, vec!["T1_A", "T1_B"], "组内按 cost 排序");
    // 第二次走缓存，结果一致
    assert_eq!(db.bg_minions_by_tier().len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

fn poison<T>(mutex: &Mutex<T>) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _guard = mutex.lock();
        panic!("持锁时 panic");
    }));
    assert!(mutex.is_poisoned());
}

/// 池缓存的锁被 panic 毒化后照常取回：照样写缓存、同一份卡表恒返回同一个战棋池 `Arc`，换卡表时照样清空。
#[test]
fn poisoned_pool_caches_still_cache_and_clear() {
    let dir = tmp_dir("poisoned-pools");
    let mut db = db_in(&dir);
    let minion = |id: &str, tier: f64| CardDataWire {
        id: id.into(),
        dbf_id: id.len() as i64 * 3,
        name: format!("n-{id}"),
        cost: 1.0,
        tech_level: Some(tier),
        bg_pool: Some(true),
        ..CardDataWire::default()
    };
    db.load_from_array(vec![minion("OLD", 1.0), card("OLD_C", 11, 2.0)]);
    poison(&db.secret_pool);
    poison(&db.gen_pool_cache);
    poison(&db.bg_minions_cache);

    let first = db.bg_minions_by_tier();
    assert!(std::sync::Arc::ptr_eq(&first, &db.bg_minions_by_tier()));
    let pool = db.collectible_pool_filtered(&any_class(), CardPoolFormat::Wild, None);
    assert_eq!(
        pool.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        ["OLD_C"]
    );
    assert!(db
        .secrets_of_class_with("MAGE", CardPoolFormat::Wild, |_| false)
        .is_empty());
    assert_eq!(
        (lock(&db.gen_pool_cache).len(), lock(&db.secret_pool).len()),
        (1, 1),
        "毒化后照常写缓存"
    );

    db.load_from_array(vec![minion("NEW", 2.0), card("NEW_C", 12, 2.0)]);
    assert_eq!(
        (lock(&db.gen_pool_cache).len(), lock(&db.secret_pool).len()),
        (0, 0),
        "换卡表清空缓存"
    );
    let second = db.bg_minions_by_tier();
    assert!(!std::sync::Arc::ptr_eq(&first, &second));
    assert_eq!(second.keys().copied().collect::<Vec<_>>(), [2]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dark_gifts_and_special_pools_from_firestone() {
    let dir = tmp_dir("fs-pack");
    let mut db = db_in(&dir);
    db.load_from_array(vec![
        card("DG_1", 1, 1.0),
        card("DG_2", 2, 1.0),
        card("DG_3", 3, 1.0),
    ]);
    let mut pack = firestone::empty_firestone_pack();
    pack.version = "18.1".into();
    pack.related.insert("P".into(), vec!["DG_1".into()]);
    pack.groups.insert(
        "DARK_GIFTS".into(),
        vec!["DG_1".into(), "DG_2".into(), "DG_3".into()],
    );
    db.load_firestone_pack(Some(&pack));
    assert_eq!(db.firestone_version.as_deref(), Some("18.1"));
    assert_eq!(db.firestone_related_count, 1);
    assert!(db.is_dark_gift_id("DG_1"));
    assert!(db.is_dark_gift_id("CORE_DG_1"), "CORE_ 互查");
    assert!(!db.is_dark_gift_id("OTHER"));
    assert!(db.pool_looks_like_dark_gifts(&["DG_1", "DG_2", "DG_3"]));
    assert_eq!(
        db.special_pool_key_of(&["DG_1", "DG_2"]).as_deref(),
        Some("DARK_GIFTS")
    );
    // 空包清空状态
    db.load_firestone_pack(None);
    assert!(db.firestone_version.is_none());
    assert!(!db.is_dark_gift_id("DG_1"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pick_newest_related_clamps_future_mtime() {
    let related = |children: Value| {
        json!({ "children": children, "parents": {}, "construction": {
            "v": 1, "source": "official", "revision": "r", "covered": [1], "cards": {}
        }})
    };
    let old = related(json!({ "1": [2] }));
    let new = related(json!({ "3": [4] }));
    let picked = pick_newest_related(&[(old.clone(), 100), (new, 200)], 1_000).expect("pick");
    assert!(picked.children.contains_key("3"));
    // 未来文件钳到 now：与 now 相同的候选按「先到先得」
    let picked2 = pick_newest_related(
        &[(old, 5_000), (related(json!({ "9": [1] })), 1_000)],
        1_000,
    )
    .expect("pick");
    assert!(picked2.children.contains_key("1"));
    assert!(pick_newest_related(&[(json!({}), 1)], 10).is_none());
}

/// 没有构筑事实的关系缓存不是合法候选：再新也跳过，随包快照连同它的构筑事实胜出。
#[test]
fn pick_newest_related_skips_candidates_without_construction() {
    let bundled = json!({"children":{"1":[2]},"parents":{},"construction":{
        "v":1,"source":"official","revision":"sha256:offline","covered":[1,2],"cards":{}
    }});
    let stale = json!({"children":{"3":[4]},"parents":{}});
    let picked =
        pick_newest_related(&[(stale.clone(), 200), (bundled, 100)], 1_000).expect("随包合法");
    assert_eq!(
        picked.children.keys().collect::<Vec<_>>(),
        ["1"],
        "缺构筑事实的较新缓存不参与择优"
    );
    assert!(picked.construction.expect("构筑事实").card(1).is_some());
    assert!(pick_newest_related(&[(stale, 200)], 1_000).is_none());
}

#[test]
fn load_uses_cache_and_writes_v7_plus_meta() {
    use crate::net::http_client::HttpResponse;
    let dir = tmp_dir("load");
    let stub = StubHttpClient::new();
    stub.route_bytes(
        snapshot::HSJSON_LATEST_INDEX_URL,
        b"<a href=\"/v1/251952/\">".to_vec(),
    );
    let url = snapshot::hsjson_cards_url("zhCN");
    let cards = |cost| json!([{ "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": cost, "collectible": true }]);
    let response = |body: &Value, etag: &str| HttpResponse {
        etag: Some(etag.into()),
        last_modified: Some("Wed, 14 Oct 2026 00:00:00 GMT".into()),
        ..HttpResponse::ok(body.to_string().into_bytes())
    };
    let unchanged = || HttpResponse {
        status: 304,
        body: Vec::new(),
        etag: None,
        last_modified: None,
    };
    stub.route_response(&url, response(&cards(4), "\"cards-1\""));
    let mut db = db_in(&dir);
    db.load(&stub, "zhCN", false);
    assert_eq!(db.status, CardsDbStatus::Ready);
    assert_eq!(db.source, Some(CardsDbSource::Network));
    assert_eq!(db.build, Some(251_952));
    assert_eq!(db.count(), 1);
    assert!(db.persist_error.is_none(), "{:?}", db.persist_error);
    // v7 卡表与版本 1 的 meta 按既有磁盘格式落盘。
    let cache_text = std::fs::read_to_string(dir.join("cards-zhCN-v7.json")).expect("v7");
    assert!(cache_text.starts_with('['), "裸数组，无信封：{cache_text}");
    let meta: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("cards-zhCN-v7.meta.json")).expect("meta"),
    )
    .expect("meta json");
    assert_eq!(meta["v"], json!(1));
    assert_eq!(meta["build"], json!(251_952));
    assert!(meta["fetchedAt"].is_number());

    // 同 build 也请求精确端点；有 validator 的缓存只接收 304，无需重新构建。
    stub.route_response(&url, unchanged());
    let downloads = stub.call_count(&snapshot::hsjson_cards_url("zhCN"));
    let mut db2 = db_in(&dir);
    db2.load(&stub, "zhCN", false);
    assert_eq!(db2.source, Some(CardsDbSource::Cache));
    assert_eq!(db2.build, Some(251_952));
    assert_eq!(
        stub.call_count(&snapshot::hsjson_cards_url("zhCN")),
        downloads + 1,
        "同 build 做条件复核"
    );
    assert_eq!(
        stub.last_request(&url).unwrap().headers,
        vec![("If-None-Match".into(), "\"cards-1\"".into())]
    );
    let before = db2.snapshot_copy();
    assert!(!load_cards_phased(
        &ExclusiveCardsDb(std::cell::RefCell::new(&mut db2)),
        &stub,
        "zhCN",
        false,
        |_, _| {}
    ));
    assert!(db2.shares_index_with(&before), "运行中的304保持index Arc");

    stub.route_response(&url, response(&cards(5), "\"cards-2\""));
    db2.load(&stub, "zhCN", false);
    assert_eq!(db2.get("CS2_029").unwrap().cost, 5);
    assert!(!db2.shares_index_with(&before), "同号重传更新真正卡体");
    let updated = db2.snapshot_copy();
    let meta_before = std::fs::read(db2.meta_path("zhCN")).unwrap();
    stub.route_response(&url, response(&json!({}), "\"invalid\""));
    db2.load(&stub, "zhCN", false);
    assert!(db2.shares_index_with(&updated));
    assert!(db2.error.is_some());
    assert_eq!(
        std::fs::read(db2.meta_path("zhCN")).unwrap(),
        meta_before,
        "非法新体不提交validator"
    );
    stub.route_response(&url, unchanged());
    db2.load(&stub, "zhCN", false);
    assert!(db2.shares_index_with(&updated));
    assert_eq!(stub.last_request(&url).unwrap().headers[0].1, "\"cards-2\"");

    let english = snapshot::hsjson_cards_url("enUS");
    stub.route_response(&english, response(&cards(6), "\"english\""));
    db2.load(&stub, "enUS", false);
    assert!(
        stub.last_request(&english).unwrap().headers.is_empty(),
        "validator不跨语言"
    );
    db2.sources.cards_api = "https://mirror.example/v1".into();
    let mirror = db2.sources.hsjson_cards_url("enUS");
    stub.route_bytes(
        db2.sources.hsjson_latest_index_url(),
        snapshot::hsjson_fixture::latest_index(251_952),
    );
    stub.route_response(&mirror, response(&cards(7), "\"mirror\""));
    db2.load(&stub, "enUS", false);
    assert!(
        stub.last_request(&mirror).unwrap().headers.is_empty(),
        "validator不跨数据源URL"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn conditional_cards_require_the_matching_persisted_body() {
    use crate::net::http_client::HttpResponse;
    let dir = tmp_dir("cards-validator-body");
    let cards = |cost| json!([{ "id":"CARD", "dbfId":1, "name":"Card", "cost":cost }]);
    seed_cache(&dir, 251_952, &cards(1)); // 旧用户 meta 无 validator。
    let url = snapshot::hsjson_build_cards_url(251_952, "zhCN");
    let stub = StubHttpClient::new();
    stub.route_bytes(
        snapshot::HSJSON_LATEST_INDEX_URL,
        snapshot::hsjson_fixture::latest_index(251_952),
    );
    let modified = "Wed, 14 Oct 2026 00:00:00 GMT";
    stub.route_response(
        &url,
        HttpResponse {
            last_modified: Some(modified.into()),
            ..HttpResponse::ok(cards(2).to_string().into_bytes())
        },
    );
    let mut db = db_in(&dir);
    db.load(&stub, "zhCN", false);
    assert!(stub.last_request(&url).unwrap().headers.is_empty());
    let before = db.snapshot_copy();
    stub.route_response(
        &url,
        HttpResponse {
            status: 304,
            body: Vec::new(),
            etag: None,
            last_modified: None,
        },
    );
    db.load(&stub, "zhCN", false);
    assert!(db.shares_index_with(&before));
    assert_eq!(
        stub.last_request(&url).unwrap().headers,
        vec![("If-Modified-Since".into(), modified.into())]
    );

    // 模拟正文提交后 meta 写失败：旧 hash 不允许对更新后的正文发旧条件头。
    std::fs::write(db.cache_path("zhCN"), cards(3).to_string()).unwrap();
    let mut reopened = db_in(&dir);
    reopened.load(&stub, "zhCN", false);
    assert!(stub.last_request(&url).unwrap().headers.is_empty());
    assert_eq!(reopened.get("CARD").unwrap().cost, 3);
    let error = reopened.error.clone().unwrap();
    assert!(error.detail.contains("304 without matching"), "{error:?}");
    assert_eq!(error.kind, hm_core::err_kind::ErrKind::Other);

    // 正文写入失败必须保留旧 meta，不能发布新 validator。
    let meta = std::fs::read(reopened.meta_path("zhCN")).unwrap();
    std::fs::remove_file(reopened.cache_path("zhCN")).unwrap();
    std::fs::create_dir(reopened.cache_path("zhCN")).unwrap();
    stub.route_response(
        &url,
        HttpResponse {
            etag: Some("\"new\"".into()),
            ..HttpResponse::ok(cards(4).to_string().into_bytes())
        },
    );
    reopened.load(&stub, "zhCN", true);
    assert!(reopened.persist_error.is_some());
    assert!(reopened.card_validator.is_none());
    assert_eq!(std::fs::read(reopened.meta_path("zhCN")).unwrap(), meta);
    let _ = std::fs::remove_dir_all(dir);
}

/// `cardsApiBase` 配了镜像，build 探测与卡表下载都走镜像，缺省地址一次都不碰；
/// 只读快照（`snapshot_copy`）带着同一份基址。
#[test]
fn load_downloads_from_the_configured_mirror() {
    let dir = tmp_dir("mirror");
    let mirror = DataSourceBases {
        cards_api: "https://hsjson.mirror.cn/v1".to_string(),
        ..DataSourceBases::default()
    };
    let stub = StubHttpClient::new();
    stub.route_bytes(
        "https://hsjson.mirror.cn/v1/latest/",
        b"<a href=\"/v1/251952/\">".to_vec(),
    );
    stub.route_json(
        "https://hsjson.mirror.cn/v1/latest/zhCN/cards.json",
        &json!([{ "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4, "collectible": true }]),
    );
    let mut db = CardsDb::new(
        &dir,
        CardsDbOptions {
            sources: mirror.clone(),
            ..CardsDbOptions::default()
        },
    );
    db.load(&stub, "zhCN", false);
    assert_eq!(db.source, Some(CardsDbSource::Network));
    assert_eq!(db.build, Some(251_952));
    assert_eq!(db.count(), 1);
    assert_eq!(stub.call_count(snapshot::HSJSON_LATEST_INDEX_URL), 0);
    assert_eq!(stub.call_count(&snapshot::hsjson_cards_url("zhCN")), 0);
    // 按 build 目录取卡表的请求同样走镜像（镜像没登记 build 目录
    // → 404 → 回落镜像别名）。只查别名的话，build 目录误打缺省地址也会被 404 回落掩住、
    // 照样通过。
    assert_eq!(
        stub.call_count("https://hsjson.mirror.cn/v1/251952/zhCN/cards.json"),
        1,
        "build 目录走镜像"
    );
    assert_eq!(
        stub.call_count(&snapshot::hsjson_build_cards_url(251_952, "zhCN")),
        0,
        "build 目录也不碰缺省地址"
    );
    assert_eq!(db.snapshot_copy().sources, mirror);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn forced_refresh_reprobes_build_after_download() {
    // 强制刷新不能拿启动时缓存的 latest_build 盖章（跨补丁后下次启动会再下一遍）
    let dir = tmp_dir("force-build");
    let stub = StubHttpClient::new();
    stub.route_bytes(
        snapshot::HSJSON_LATEST_INDEX_URL,
        b"<a href=\"/v1/251952/\">".to_vec(),
    );
    stub.route_json(
        snapshot::hsjson_cards_url("zhCN"),
        &json!([{ "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4, "collectible": true }]),
    );
    db_in(&dir).load(&stub, "zhCN", false);
    // 旧源没有 validator：同 build 完整复核，不能仅凭 build 永久跳过。
    let mut db = db_in(&dir);
    db.load(&stub, "zhCN", false);
    assert_eq!(db.source, Some(CardsDbSource::Network));
    assert_eq!(db.build, Some(251_952));
    // 会话中途上线新补丁，用户点「刷新卡库」
    stub.route_bytes(
        snapshot::HSJSON_LATEST_INDEX_URL,
        b"<a href=\"/v1/260000/\">".to_vec(),
    );
    db.load(&stub, "zhCN", true);
    assert_eq!(db.build, Some(260_000), "下载成功后必须重探 build");
    let meta: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("cards-zhCN-v7.meta.json")).expect("meta"),
    )
    .expect("meta json");
    assert_eq!(meta["build"], json!(260_000));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 在缓存目录里放一份 v7 卡表 + meta（`build` 盖章）。
fn seed_cache(dir: &Path, build: i64, cards: &Value) {
    std::fs::write(dir.join("cards-zhCN-v7.json"), cards.to_string()).expect("写缓存");
    std::fs::write(
        dir.join("cards-zhCN-v7.meta.json"),
        json!({ "v": 1, "build": build, "fetchedAt": system_now_ms() }).to_string(),
    )
    .expect("写 meta");
}

fn cached_build(dir: &Path) -> Option<i64> {
    let meta: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("cards-zhCN-v7.meta.json")).expect("meta"),
    )
    .expect("meta json");
    meta["build"].as_i64()
}

/// 目录索引按调用次序依次应答（最后一份一直留着），其余地址交给桩：模拟「下载期间上游换了 build」。
#[derive(Debug)]
struct SequencedIndex {
    stub: StubHttpClient,
    bodies: Mutex<std::collections::VecDeque<String>>,
}

impl HttpClient for SequencedIndex {
    fn fetch_response_limited_with_progress(
        &self,
        req: &HttpRequest,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<crate::net::http_client::HttpResponse, HttpError> {
        if req.url == snapshot::HSJSON_LATEST_INDEX_URL {
            let mut bodies = self.bodies.lock().expect("lock");
            let body = if bodies.len() > 1 {
                bodies.pop_front()
            } else {
                bodies.front().cloned()
            };
            return body
                .map(|b| crate::net::http_client::HttpResponse::ok(b.into_bytes()))
                .ok_or(HttpError::Status(404));
        }
        self.stub
            .fetch_response_limited_with_progress(req, progress)
    }
}

/// 卡表按目录索引给出的 build 目录下载（`/v1/<build>/<locale>/cards.json`），不走
/// `latest/` 别名。2026-09-24 实抓：`/v1/latest/` 索引 `cf-cache-status: REVALIDATED` 的同时，
/// `latest/zhCN/cards.json` 是 `UPDATING`、`age: 284`——CDN 正拿旧副本应答（两者都是
/// `stale-while-revalidate=1800`、各自缓存）。旧实现按别名下载、再探索引盖章：旧卡表被盖成新
/// build，之后启动与追版本都认为已是最新，新卡直到下一个 build 都显示成 `#dbf`。
#[test]
fn download_uses_the_build_directory_named_by_the_index() {
    let dir = tmp_dir("build-dir");
    let old_cards = json!([{ "id": "OLD_1", "dbfId": 1, "name": "旧", "cost": 1 }]);
    seed_cache(&dir, 251_951, &old_cards);
    let sources = DataSourceBases::default();
    let stub = StubHttpClient::new();
    stub.route_bytes(
        snapshot::HSJSON_LATEST_INDEX_URL,
        snapshot::hsjson_fixture::LATEST_INDEX_251952,
    );
    // 别名：CDN 还拿着上一个 build 的副本
    stub.route_json(snapshot::hsjson_cards_url("zhCN"), &old_cards);
    stub.route_json(
        sources.hsjson_build_cards_url(251_952, "zhCN"),
        &json!([
            { "id": "OLD_1", "dbfId": 1, "name": "旧", "cost": 1 },
            { "id": "NEW_1", "dbfId": 2, "name": "新", "cost": 2 }
        ]),
    );
    let mut db = db_in(&dir);
    db.load(&stub, "zhCN", false);
    assert_eq!(db.source, Some(CardsDbSource::Network));
    assert_eq!(db.build, Some(251_952));
    assert!(db.get("NEW_1").is_some(), "装的是 251952 目录里的卡表");
    assert_eq!(
        stub.call_count(&sources.hsjson_build_cards_url(251_952, "zhCN")),
        1
    );
    assert_eq!(
        stub.call_count(&snapshot::hsjson_cards_url("zhCN")),
        0,
        "上游有 build 目录时不碰 latest 别名"
    );
    assert_eq!(cached_build(&dir), Some(251_952));
    let cached = std::fs::read_to_string(dir.join("cards-zhCN-v7.json")).expect("缓存");
    assert!(cached.contains("NEW_1"), "落盘的也是 251952 的卡表");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 一律连不上（传输层失败），记下每次请求：看卡表正文被给了几次尝试。
#[derive(Debug, Default)]
struct DeadNet {
    seen: Mutex<Vec<HttpRequest>>,
}

impl HttpClient for DeadNet {
    fn fetch_response_limited_with_progress(
        &self,
        req: &HttpRequest,
        _progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<crate::net::http_client::HttpResponse, HttpError> {
        self.seen.lock().expect("lock").push(req.clone());
        Err(HttpError::Network(
            "error sending request for url (https://api.hearthstonejson.com/v1/latest/)".into(),
        ))
    }
}

/// 「刷新卡牌数据」（强制下载）时目录索引探测根本没连上（断网 / 代理指向死端口）——
/// 卡表正文只试一次，失败原文落到 `error`、保留旧库；探测有应答（404）时正文照旧按 3 次重试。
#[test]
fn forced_refresh_tries_once_when_the_source_is_unreachable() {
    let dir = tmp_dir("dead-net");
    let old_cards = json!([{ "id": "OLD_1", "dbfId": 1, "name": "旧", "cost": 1 }]);
    seed_cache(&dir, 251_951, &old_cards);
    let mut db = db_in(&dir);
    // 先从缓存装好（索引 404 = 有应答但探不到 build，缓存按 mtime 算新鲜，不下载）
    db.load(&StubHttpClient::new(), "zhCN", false);
    assert_eq!(db.status, CardsDbStatus::Ready);
    assert!(db.get("OLD_1").is_some());

    let dead = DeadNet::default();
    db.load(&dead, "zhCN", true);
    let seen = dead.seen.lock().expect("lock").clone();
    let urls: Vec<&str> = seen.iter().map(|r| r.url.as_str()).collect();
    assert_eq!(
        urls,
        vec![
            snapshot::HSJSON_LATEST_INDEX_URL.to_string(),
            snapshot::hsjson_cards_url("zhCN"),
        ],
        "先探目录索引，再取一次别名卡表"
    );
    assert_eq!(seen[1].max_attempts, 1, "探测没连上：正文只试一次");
    assert_eq!(db.status, CardsDbStatus::Ready, "保留旧库");
    assert!(db.get("OLD_1").is_some());
    assert!(
        db.error
            .as_ref()
            .is_some_and(|e| e.kind == hm_core::err_kind::ErrKind::Net
                && e.detail.contains("error sending request")),
        "连不上判成「网络不可达」，原文留着：{:?}",
        db.error
    );

    // 对照：探测有应答（404）时正文照旧按配置的次数重试
    let stub = StubHttpClient::new();
    db.load(&stub, "zhCN", true);
    let alias = stub
        .last_request(&snapshot::hsjson_cards_url("zhCN"))
        .expect("取过别名卡表");
    assert_eq!(
        alias.max_attempts,
        CardsDbOptions::default().download_max_attempts
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// build 目录因超时 / 5xx 失败时不再回落到别名多等一轮（别名同源，大概率同样失败）；
/// 只有 403 / 404（镜像没有逐 build 目录）才回落。
#[test]
fn build_directory_outage_does_not_fall_back_to_the_alias() {
    let dir = tmp_dir("build-dir-503");
    let old_cards = json!([{ "id": "OLD_1", "dbfId": 1, "name": "旧", "cost": 1 }]);
    seed_cache(&dir, 251_951, &old_cards);
    let sources = DataSourceBases::default();
    let stub = StubHttpClient::new();
    stub.route_bytes(
        snapshot::HSJSON_LATEST_INDEX_URL,
        snapshot::hsjson_fixture::LATEST_INDEX_251952,
    );
    stub.route_status(sources.hsjson_build_cards_url(251_952, "zhCN"), 503);
    stub.route_json(snapshot::hsjson_cards_url("zhCN"), &old_cards);
    let mut db = db_in(&dir);
    db.load(&stub, "zhCN", false);
    assert_eq!(stub.call_count(&snapshot::hsjson_cards_url("zhCN")), 0);
    assert_eq!(db.status, CardsDbStatus::Ready, "保留缓存");
    assert_eq!(db.build, Some(251_951));
    assert_eq!(db.latest_build, Some(251_952));
    assert_eq!(
        db.error,
        Some(hm_contract::types::HostErrorVM {
            kind: hm_core::err_kind::ErrKind::Other,
            detail: "HTTP 503".into(),
        })
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 启动时本地 build **高于**探到的线上 build（CDN 拿旧索引应答 / 镜像落后）也算最新，
/// 不下载——旧口径要求相等，会去下一份更旧的卡表把新卡库换掉（与「已装好先探 build」口径不一致）。
#[test]
fn startup_keeps_a_cache_newer_than_the_probed_build() {
    let dir = tmp_dir("cache-newer");
    seed_cache(
        &dir,
        251_952,
        &json!([
            { "id": "OLD_1", "dbfId": 1, "name": "旧", "cost": 1 },
            { "id": "NEW_1", "dbfId": 2, "name": "新", "cost": 2 }
        ]),
    );
    let sources = DataSourceBases::default();
    let stub = StubHttpClient::new();
    stub.route_bytes(
        snapshot::HSJSON_LATEST_INDEX_URL,
        snapshot::hsjson_fixture::latest_index(251_951),
    );
    let stale = json!([{ "id": "OLD_1", "dbfId": 1, "name": "旧", "cost": 1 }]);
    stub.route_json(snapshot::hsjson_cards_url("zhCN"), &stale);
    stub.route_json(sources.hsjson_build_cards_url(251_951, "zhCN"), &stale);
    let mut db = db_in(&dir);
    db.load(&stub, "zhCN", false);
    assert_eq!(db.source, Some(CardsDbSource::Cache));
    assert_eq!(db.build, Some(251_952));
    assert_eq!(db.latest_build, Some(251_951));
    assert!(db.get("NEW_1").is_some());
    assert!(db.error.is_none(), "{:?}", db.error);
    assert_eq!(stub.call_count(&snapshot::hsjson_cards_url("zhCN")), 0);
    assert_eq!(
        stub.call_count(&sources.hsjson_build_cards_url(251_951, "zhCN")),
        0
    );
    assert_eq!(cached_build(&dir), Some(251_952));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn forced_refresh_keeps_newer_loaded_cards_and_cache() {
    let dir = tempfile::tempdir().unwrap();
    let current = json!([{ "id": "NEW_1", "dbfId": 2, "name": "新", "cost": 2 }]);
    let older = json!([{ "id": "OLD_1", "dbfId": 1, "name": "旧", "cost": 1 }]);
    seed_cache(dir.path(), 258_741, &current);
    let mut db = db_in(dir.path());
    db.load(&StubHttpClient::new(), "zhCN", false);
    let index = std::sync::Arc::clone(&db.index);
    let body = std::fs::read(dir.path().join("cards-zhCN-v7.json")).unwrap();
    let older_url = DataSourceBases::default().hsjson_build_cards_url(256_589, "zhCN");
    let stub = StubHttpClient::new();
    stub.route_bytes(
        snapshot::HSJSON_LATEST_INDEX_URL,
        snapshot::hsjson_fixture::latest_index(256_589),
    );
    stub.route_json(&older_url, &older);

    db.load(&stub, "zhCN", true);

    assert_eq!(db.build, Some(258_741));
    assert_eq!(db.latest_build, Some(256_589));
    assert_eq!(db.status, CardsDbStatus::Ready);
    assert!(db.error.is_none());
    assert!(std::sync::Arc::ptr_eq(&db.index, &index));
    assert_eq!(stub.call_count(&older_url), 0);
    assert_eq!(cached_build(dir.path()), Some(258_741));
    assert_eq!(
        std::fs::read(dir.path().join("cards-zhCN-v7.json")).unwrap(),
        body
    );
}

#[test]
fn forced_refresh_uses_newer_bundle_when_starting_with_an_old_cache() {
    let dir = tempfile::tempdir().unwrap();
    let older = json!([{ "id": "OLD_1", "dbfId": 1, "name": "旧", "cost": 1 }]);
    seed_cache(dir.path(), 256_589, &older);
    let bundled_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let bundled_build = peek_bundled_snapshot_build(Some(&bundled_dir), "zhCN").unwrap();
    assert!(bundled_build > 256_589);
    let mut db = CardsDb::new(
        dir.path(),
        CardsDbOptions {
            bundled_dir: Some(bundled_dir),
            ..CardsDbOptions::default()
        },
    );
    let older_url = DataSourceBases::default().hsjson_build_cards_url(256_589, "zhCN");
    let stub = StubHttpClient::new();
    stub.route_bytes(
        snapshot::HSJSON_LATEST_INDEX_URL,
        snapshot::hsjson_fixture::latest_index(256_589),
    );
    stub.route_json(&older_url, &older);

    db.load(&stub, "zhCN", true);

    assert_eq!(db.build, Some(bundled_build));
    assert_eq!(db.source, Some(CardsDbSource::Bundled));
    assert_eq!(db.status, CardsDbStatus::Ready);
    assert!(db.error.is_none());
    assert!(db.get("BE_EVENT_108").is_some());
    assert_eq!(stub.call_count(&older_url), 0);
    assert_eq!(cached_build(dir.path()), Some(bundled_build));
}

/// 镜像只暴露不带 build 号的 `/v1/latest/` 时：常规启动保留本地已盖章卡库，不拿无版本别名盲覆盖；
/// 用户显式「刷新卡牌数据」（`force_download = true`）则允许校验通过的无版本超集更新入库。
#[test]
fn unversioned_mirror_keeps_stamped_cache_until_forced_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let mirror = DataSourceBases {
        cards_api: "https://hsjson.mirror.cn/v1".to_string(),
        ..DataSourceBases::default()
    };
    seed_cache(
        dir.path(),
        258_741,
        &json!([{ "id": "OLD_1", "dbfId": 1, "name": "旧", "cost": 1 }]),
    );
    let stub = StubHttpClient::new();
    stub.route_bytes(
        "https://hsjson.mirror.cn/v1/latest/",
        b"<html>latest</html>".to_vec(),
    );
    let alias_url = "https://hsjson.mirror.cn/v1/latest/zhCN/cards.json";
    stub.route_json(
        alias_url,
        &json!([
            { "id": "OLD_1", "dbfId": 1, "name": "旧", "cost": 1 },
            { "id": "NEW_1", "dbfId": 2, "name": "新", "cost": 2 }
        ]),
    );
    let mut db = CardsDb::new(
        dir.path(),
        CardsDbOptions {
            sources: mirror,
            ..CardsDbOptions::default()
        },
    );

    db.load(&stub, "zhCN", false);
    assert_eq!(db.build, Some(258_741), "常规启动保留已盖章缓存");
    assert!(db.get("NEW_1").is_none());
    assert_eq!(stub.call_count(alias_url), 0);

    db.load(&stub, "zhCN", true);
    assert_eq!(db.source, Some(CardsDbSource::Network));
    assert_eq!(db.status, CardsDbStatus::Ready);
    assert!(db.error.is_none(), "{:?}", db.error);
    assert!(
        db.get("NEW_1").is_some(),
        "显式强制刷新安装无版本镜像新卡表"
    );
    assert_eq!(stub.call_count(alias_url), 1);
}

#[test]
fn refresh_keeps_newer_cards_when_alias_reprobe_is_older() {
    for force in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let current = json!([{ "id": "NEW_1", "dbfId": 2, "name": "新", "cost": 2 }]);
        let older = json!([{ "id": "OLD_1", "dbfId": 1, "name": "旧", "cost": 1 }]);
        seed_cache(dir.path(), 258_741, &current);
        let mut db = db_in(dir.path());
        db.load(&StubHttpClient::new(), "zhCN", false);
        let index = std::sync::Arc::clone(&db.index);
        let body = std::fs::read(dir.path().join("cards-zhCN-v7.json")).unwrap();
        let alias_url = snapshot::hsjson_cards_url("zhCN");
        let stub = StubHttpClient::new();
        stub.route_json(&alias_url, &older);
        let http = SequencedIndex {
            stub,
            bodies: Mutex::new(
                [258_741, 256_589]
                    .into_iter()
                    .map(snapshot::hsjson_fixture::latest_index)
                    .collect(),
            ),
        };

        db.load(&http, "zhCN", force);

        assert_eq!(http.stub.call_count(&alias_url), 1);
        assert_eq!(db.build, Some(258_741), "force={force}");
        assert_eq!(db.latest_build, Some(256_589));
        assert_eq!(db.status, CardsDbStatus::Ready);
        assert!(db.error.is_none());
        assert!(std::sync::Arc::ptr_eq(&db.index, &index));
        assert_eq!(cached_build(dir.path()), Some(258_741));
        assert_eq!(
            std::fs::read(dir.path().join("cards-zhCN-v7.json")).unwrap(),
            body
        );
    }
}

/// 镜像没有逐 build 目录、回落到 `latest/` 别名时，下载前后两次探测不一致（下载期间
/// 上游换了 build）就按**较小**的盖章——别名给的可能还是旧卡表。旧实现拿下载后那次盖章，
/// 旧卡表被标成新 build。盖小号的代价只是下一轮再下一次；`latest_build` 记新的，状态页与追版本都
/// 看得到「数据源已有新 build」。
#[test]
fn alias_fallback_stamps_the_older_of_the_two_probes() {
    let dir = tmp_dir("alias-min");
    let cards = json!([{ "id": "OLD_1", "dbfId": 1, "name": "旧", "cost": 1 }]);
    seed_cache(&dir, 251_950, &cards);
    let stub = StubHttpClient::new();
    // 两个 build 目录都没登记（404）= 镜像只同步了 latest/
    stub.route_json(snapshot::hsjson_cards_url("zhCN"), &cards);
    let http = SequencedIndex {
        stub,
        bodies: Mutex::new(
            [
                snapshot::hsjson_fixture::latest_index(251_951),
                snapshot::hsjson_fixture::latest_index(251_952),
            ]
            .into_iter()
            .collect(),
        ),
    };
    let mut db = db_in(&dir);
    db.load(&http, "zhCN", false);
    assert_eq!(db.source, Some(CardsDbSource::Network));
    assert_eq!(
        http.stub.call_count(&snapshot::hsjson_cards_url("zhCN")),
        1,
        "回落到别名"
    );
    assert_eq!(db.build, Some(251_951), "两次探测取小的盖章");
    assert_eq!(db.latest_build, Some(251_952));
    assert_eq!(cached_build(&dir), Some(251_951));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 缓存 meta 的 build 只有证明卡表就是它时才当补充事实的版本——meta 记的正文摘要一致，
/// 或摘要一致的 validator 来自这个 build 的目录；否则事实未知（TIME_211 不带 FABLED）。
#[test]
fn cached_build_is_a_facts_version_only_when_the_body_is_proven() {
    let dir = tmp_dir("facts-proof");
    let body =
        json!([{ "id": "TIME_211", "dbfId": 119_928, "name": "Fabled", "cost": 5 }]).to_string();
    let hash = hm_core::util::sha256_hex(body.as_bytes());
    let fabled = |meta: Value| {
        std::fs::write(dir.join("cards-zhCN-v7.json"), &body).expect("写缓存");
        std::fs::write(dir.join("cards-zhCN-v7.meta.json"), meta.to_string()).expect("写 meta");
        let mut db = db_in(&dir);
        assert!(db.load_cache_only("zhCN"));
        assert_eq!(db.build, Some(PAST_SETS_BUILD), "比新旧用的 build 照旧");
        db.get("TIME_211").expect("卡").has_mechanic("FABLED")
    };
    let validator = |url: String| {
        json!({
            "url": url, "locale": "zhCN", "build": PAST_SETS_BUILD,
            "etag": "\"e\"", "lastModified": null, "cacheHash": hash
        })
    };
    assert!(
        !fabled(json!({ "v": 1, "build": PAST_SETS_BUILD })),
        "没有证明"
    );
    assert!(fabled(
        json!({ "v": 1, "build": PAST_SETS_BUILD, "bodySha256": hash })
    ));
    assert!(
        !fabled(json!({ "v": 1, "build": PAST_SETS_BUILD, "bodySha256": "0".repeat(64) })),
        "meta 之后正文换过"
    );
    let build_dir = DataSourceBases::default().hsjson_build_cards_url(PAST_SETS_BUILD, "zhCN");
    assert!(fabled(
        json!({ "v": 1, "build": PAST_SETS_BUILD, "validator": validator(build_dir) })
    ));
    assert!(
        !fabled(json!({
            "v": 1, "build": PAST_SETS_BUILD,
            "validator": validator(snapshot::hsjson_cards_url("zhCN"))
        })),
        "别名下载的卡表"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 按 build 目录下载的卡表带补充事实、meta 记正文摘要；回落到别名的只盖保守的 build，
/// 事实未知、不记摘要。重开读缓存与下载时同口径。
#[test]
fn only_build_directory_downloads_carry_facts() {
    let cards = json!([{ "id": "TIME_211", "dbfId": 119_928, "name": "Fabled", "cost": 5 }]);
    let sources = DataSourceBases::default();
    for exact in [true, false] {
        let dir = tmp_dir(if exact { "facts-dir" } else { "facts-alias" });
        let stub = StubHttpClient::new();
        stub.route_bytes(
            snapshot::HSJSON_LATEST_INDEX_URL,
            snapshot::hsjson_fixture::latest_index(PAST_SETS_BUILD),
        );
        if exact {
            stub.route_json(
                sources.hsjson_build_cards_url(PAST_SETS_BUILD, "zhCN"),
                &cards,
            );
        } else {
            stub.route_json(snapshot::hsjson_cards_url("zhCN"), &cards);
        }
        let mut db = db_in(&dir);
        db.load(&stub, "zhCN", true);
        assert_eq!(db.build, Some(PAST_SETS_BUILD), "exact={exact}");
        assert_eq!(
            db.get("TIME_211").expect("卡").has_mechanic("FABLED"),
            exact
        );
        let meta: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("cards-zhCN-v7.meta.json")).expect("meta"),
        )
        .expect("json");
        assert_eq!(meta.get("bodySha256").is_some(), exact, "{meta}");
        let mut reopened = db_in(&dir);
        assert!(reopened.load_cache_only("zhCN"));
        assert_eq!(
            reopened.get("TIME_211").expect("卡").has_mechanic("FABLED"),
            exact
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn minion(id: &str, dbf: i64, cost: i64, text: &str) -> Value {
    json!({
        "id": id, "dbfId": dbf, "name": id, "cost": cost, "type": "MINION",
        "set": "EMERALD_DREAM", "collectible": true, "text": text
    })
}

fn meta_of(dir: &Path) -> Value {
    serde_json::from_str(
        &std::fs::read_to_string(dir.join("cards-zhCN-v7.meta.json")).expect("meta"),
    )
    .expect("json")
}

/// 卡表不是审阅过的 build 时，按 build 目录取随包 build的同语言卡表逐卡比对：
/// 记录相同的卡沿用它的补充事实，新卡与改过的卡事实未知；比对结果随正文摘要记进 meta，重开照用。
#[test]
fn uncovered_build_inherits_facts_of_unchanged_cards() {
    let dir = tmp_dir("inherit");
    let sources = DataSourceBases::default();
    let next_build = PAST_SETS_BUILD + 1;
    let reviewed = json!([
        minion("BE_013", 132_339, 10, "Old God"),
        minion("TIME_211", 119_928, 5, "Fabled"),
        minion("PLAIN_1", 1, 5, "plain"),
    ]);
    let patched = json!([
        minion("BE_013", 132_339, 10, "Old God"),
        minion("TIME_211", 119_928, 5, "Fabled, now rewritten"),
        minion("PLAIN_1", 1, 5, "plain"),
        minion("NEW_1", 2, 5, "new"),
    ]);
    let stub = StubHttpClient::new();
    stub.route_bytes(
        snapshot::HSJSON_LATEST_INDEX_URL,
        snapshot::hsjson_fixture::latest_index(next_build),
    );
    stub.route_json(sources.hsjson_build_cards_url(next_build, "zhCN"), &patched);
    stub.route_json(
        sources.hsjson_build_cards_url(PAST_SETS_BUILD, "zhCN"),
        &reviewed,
    );
    let mut db = db_in(&dir);
    db.load(&stub, "zhCN", true);
    assert_eq!(db.build, Some(next_build));
    assert_eq!(db.facts_build, Some(PAST_SETS_BUILD));
    let check = |db: &CardsDb| {
        let facts = |id: &str| hm_core::CardsDb::mechanic_facts(db, id);
        assert_eq!(facts("BE_013"), MechanicFacts::Inherited);
        assert_eq!(facts("PLAIN_1"), MechanicFacts::Inherited);
        assert_eq!(facts("TIME_211"), MechanicFacts::Unknown, "改过的卡");
        assert_eq!(facts("NEW_1"), MechanicFacts::Unknown, "新卡");
        assert_eq!(facts("MISSING"), MechanicFacts::Unknown);
        assert!(db.get("BE_013").expect("卡").has_mechanic("OLD_GOD"));
        assert!(!db.get("TIME_211").expect("卡").has_mechanic("FABLED"));
        let ordinary = GenPoolFilter {
            card_type: Some("MINION".into()),
            ..any_class()
        };
        let pool = |filter: &GenPoolFilter| {
            let ids: Vec<String> = hm_core::CardsDb::collectible_pool(
                db,
                filter,
                hm_core::cards_db::CardPoolFormat::Wild,
                None,
            )
            .into_iter()
            .map(|c| c.id)
            .collect();
            let unknown = hm_core::CardsDb::collectible_pool_unknown(
                db,
                filter,
                hm_core::cards_db::CardPoolFormat::Wild,
                None,
            );
            (ids, unknown)
        };
        assert_eq!(
            pool(&ordinary),
            (vec!["PLAIN_1".to_owned()], 2),
            "古神照旧排除；新卡与改过的卡可能是古神 / 奇闻，不列为确定候选"
        );
        let objectives = GenPoolFilter {
            mechanic: Some("OBJECTIVE".into()),
            ..ordinary.clone()
        };
        assert_eq!(pool(&objectives), (Vec::new(), 2), "不能当成确定为空");
        let ten = GenPoolFilter {
            cost: Some(10),
            ..ordinary
        };
        assert_eq!(pool(&ten), (Vec::new(), 0), "费用排除了未知的卡");
    };
    check(&db);
    let meta = meta_of(&dir);
    let body = std::fs::read(dir.join("cards-zhCN-v7.json")).expect("正文");
    assert_eq!(
        meta["factsInherit"],
        json!({
            "from": PAST_SETS_BUILD,
            "bodySha256": hm_core::util::sha256_hex(&body),
            "changed": ["NEW_1", "TIME_211"]
        })
    );
    let mut reopened = db_in(&dir);
    assert!(reopened.load_cache_only("zhCN"));
    assert_eq!(reopened.facts_build, Some(PAST_SETS_BUILD));
    check(&reopened);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 带 `If-None-Match` 的卡表请求一律 304（正文没变），其余交给桩。
#[derive(Debug)]
struct Conditional(StubHttpClient);

impl HttpClient for Conditional {
    fn fetch_response_limited_with_progress(
        &self,
        req: &HttpRequest,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<crate::net::http_client::HttpResponse, HttpError> {
        if req.headers.iter().any(|(name, _)| name == "If-None-Match") {
            return Ok(crate::net::http_client::HttpResponse {
                status: 304,
                body: Vec::new(),
                etag: None,
                last_modified: None,
            });
        }
        self.0.fetch_response_limited_with_progress(req, progress)
    }
}

/// 比对用的卡表这次取不到（超时 / 5xx）时事实全部未知，不记比对、不留 validator，下一次下载整份重下
/// 再比；数据源压根没有那份卡表（404）时记下“比不了”、留着 validator，换审阅 build 之前不再重下。
#[test]
fn unreachable_reviewed_table_leaves_facts_unknown() {
    let sources = DataSourceBases::default();
    let next_build = PAST_SETS_BUILD + 1;
    let patched = json!([minion("BE_013", 132_339, 10, "Old God")]);
    for transient in [true, false] {
        let dir = tmp_dir(if transient {
            "inherit-503"
        } else {
            "inherit-404"
        });
        let http = Conditional(StubHttpClient::new());
        http.0.route_bytes(
            snapshot::HSJSON_LATEST_INDEX_URL,
            snapshot::hsjson_fixture::latest_index(next_build),
        );
        http.0.route_response(
            sources.hsjson_build_cards_url(next_build, "zhCN"),
            crate::net::http_client::HttpResponse {
                etag: Some("\"p\"".into()),
                ..crate::net::http_client::HttpResponse::ok(patched.to_string().into_bytes())
            },
        );
        let reviewed_url = sources.hsjson_build_cards_url(PAST_SETS_BUILD, "zhCN");
        if transient {
            http.0.route_status(&reviewed_url, 503);
        }
        let mut db = db_in(&dir);
        db.load(&http, "zhCN", true);
        assert_eq!(db.build, Some(next_build), "transient={transient}");
        assert_eq!(db.facts_build, None);
        assert_eq!(
            hm_core::CardsDb::mechanic_facts(&db, "BE_013"),
            MechanicFacts::Unknown
        );
        assert!(!db.get("BE_013").expect("卡").has_mechanic("OLD_GOD"));
        assert_eq!(db.card_validator.is_some(), !transient);
        let meta = meta_of(&dir);
        assert_eq!(meta.get("validator").is_some(), !transient, "{meta}");
        if transient {
            assert!(meta.get("factsInherit").is_none(), "{meta}");
        } else {
            assert_eq!(meta["factsInherit"]["from"], json!(PAST_SETS_BUILD));
            assert!(meta["factsInherit"].get("changed").is_none(), "{meta}");
        }
        let mut reopened = db_in(&dir);
        assert!(reopened.load_cache_only("zhCN"));
        assert_eq!(
            hm_core::CardsDb::mechanic_facts(&reopened, "BE_013"),
            MechanicFacts::Unknown
        );
        // 比对卡表恢复后：只有无条件重下的那一种补上比对
        http.0.route_json(&reviewed_url, &patched);
        let before = http.0.call_count(&reviewed_url);
        db.load(&http, "zhCN", false);
        assert_eq!(http.0.call_count(&reviewed_url) > before, transient);
        assert_eq!(
            hm_core::CardsDb::mechanic_facts(&db, "BE_013"),
            if transient {
                MechanicFacts::Inherited
            } else {
                MechanicFacts::Unknown
            }
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// meta 里的继承比对只在正文摘要对得上、且比的就是当前的继承来源时才用；比对过时（审阅 build 已换）
/// 或摘要对不上时事实未知，并作废 validator 让下一次下载整份重下、重新比对。
#[test]
fn stale_or_foreign_inheritance_records_are_ignored() {
    let dir = tmp_dir("inherit-stale");
    let body = json!([minion("BE_013", 132_339, 10, "Old God")]).to_string();
    let hash = hm_core::util::sha256_hex(body.as_bytes());
    let next_build = PAST_SETS_BUILD + 1;
    std::fs::write(dir.join("cards-zhCN-v7.json"), &body).expect("写缓存");
    let open = |inherit: Value| {
        let validator = json!({
            "url": "https://example.invalid/cards.json", "locale": "zhCN", "build": next_build,
            "etag": "\"e\"", "lastModified": null, "cacheHash": hash
        });
        std::fs::write(
            dir.join("cards-zhCN-v7.meta.json"),
            json!({ "v": 1, "build": next_build, "validator": validator, "factsInherit": inherit })
                .to_string(),
        )
        .expect("写 meta");
        let mut db = db_in(&dir);
        db.load(&crate::net::http_client::OfflineHttpClient, "zhCN", false);
        assert_eq!(db.source, Some(CardsDbSource::Cache));
        (
            hm_core::CardsDb::mechanic_facts(&db, "BE_013"),
            db.card_validator.is_some(),
        )
    };
    assert_eq!(
        open(json!({ "from": PAST_SETS_BUILD, "bodySha256": hash, "changed": [] })),
        (MechanicFacts::Inherited, true)
    );
    for stale in [
        json!({ "from": 256_589, "bodySha256": hash, "changed": [] }),
        json!({ "from": PAST_SETS_BUILD, "bodySha256": "0".repeat(64), "changed": [] }),
        Value::Null,
    ] {
        assert_eq!(
            open(stale.clone()),
            (MechanicFacts::Unknown, false),
            "{stale}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 发版用的随包卡库逐卡都有审阅过的补充事实——随包 build 必须是审阅过的 build，
/// 不能靠继承或留着未知的卡出包。
#[test]
fn release_snapshots_have_reviewed_facts_for_every_card() {
    let bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    for locale in ["zhCN", "enUS"] {
        let dir = tmp_dir(&format!("release-{locale}"));
        let mut db = CardsDb::new(
            &dir,
            CardsDbOptions {
                bundled_dir: Some(bundled.clone()),
                ..CardsDbOptions::default()
            },
        );
        db.load(&crate::net::http_client::OfflineHttpClient, locale, false);
        assert_eq!(db.source, Some(CardsDbSource::Bundled), "{locale}");
        assert!(db.count() > 30_000, "{locale}: {}", db.count());
        assert_eq!(db.facts_build, db.build, "{locale}");
        let unreviewed: Vec<&str> = db
            .index
            .cards
            .iter()
            .filter(|c| hm_core::CardsDb::mechanic_facts(&db, &c.id) != MechanicFacts::Reviewed)
            .map(|c| c.id.as_str())
            .take(5)
            .collect();
        assert!(unreviewed.is_empty(), "{locale}: {unreviewed:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn load_offline_with_no_data_reports_error() {
    let dir = tmp_dir("offline");
    let stub = StubHttpClient::new();
    let mut db = db_in(&dir);
    db.load(&stub, "zhCN", false);
    assert_eq!(db.status, CardsDbStatus::Error);
    assert!(db.error.is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 随包快照 build 新于用户缓存时改用随包并落成缓存——旧实现有缓存就不看随包，
/// 较久没联网后升级、启动探测又失败时一直用旧缓存，新卡显示成 cardId。
#[test]
fn newer_bundled_snapshot_supersedes_older_cache_offline() {
    let dir = tmp_dir("bundled-newer");
    std::fs::write(
        dir.join("cards-zhCN-v7.json"),
        json!([{ "id": "OLD_1", "dbfId": 1, "name": "旧", "cost": 1 }]).to_string(),
    )
    .expect("写缓存");
    std::fs::write(
        dir.join("cards-zhCN-v7.meta.json"),
        json!({ "v": 1, "build": 100, "fetchedAt": system_now_ms() }).to_string(),
    )
    .expect("写 meta");
    let bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let bundled_build =
        peek_bundled_snapshot_build(Some(&bundled), "zhCN").expect("随包快照头部有 build");
    assert!(bundled_build > 100);
    let mut db = CardsDb::new(
        &dir,
        CardsDbOptions {
            bundled_dir: Some(bundled),
            ..CardsDbOptions::default()
        },
    );
    db.load(&StubHttpClient::new(), "zhCN", false); // 全部 404 = 离线
    assert_eq!(db.build, Some(bundled_build));
    assert!(db.count() > 1000, "用的是随包卡表：{}", db.count());
    assert!(db.get("OLD_1").is_none());
    let meta: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("cards-zhCN-v7.meta.json")).expect("meta"),
    )
    .expect("json");
    assert_eq!(meta["build"], json!(bundled_build), "随包落成用户缓存");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 无法确定 build 的缓存（meta 缺失）张数少于随包快照时，改用随包并落成带 build 的缓存——
/// 旧口径这类缓存一律压过随包（实测切到英文后 35807 张的旧缓存压过 36022 张的随包快照）；张数多于随包时照旧用缓存。
#[test]
fn bundled_snapshot_supersedes_smaller_cache_without_build() {
    let bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let open = |dir: &Path| {
        CardsDb::new(
            dir,
            CardsDbOptions {
                bundled_dir: Some(bundled.clone()),
                ..CardsDbOptions::default()
            },
        )
    };
    let bundled_build =
        peek_bundled_snapshot_build(Some(&bundled), "enUS").expect("随包快照头部有 build");
    let bundled_count = load_bundled_snapshot_at(Some(&bundled), "enUS")
        .expect("随包英文快照")
        .cards
        .len();
    let old = json!([{ "id": "OLD_1", "dbfId": 1, "name": "Old", "cost": 1 }]);

    // v7 缓存没有 meta：说不出 build
    let dir = tmp_dir("unstamped-v7");
    std::fs::write(dir.join("cards-enUS-v7.json"), old.to_string()).expect("写缓存");
    let mut db = open(&dir);
    db.load(&StubHttpClient::new(), "enUS", false); // 全部 404 = 离线
    assert_eq!(db.build, Some(bundled_build));
    assert!(db.count() > 1000, "用的是随包卡表：{}", db.count());
    assert!(db.get("OLD_1").is_none());
    let meta: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("cards-enUS-v7.meta.json")).expect("meta"),
    )
    .expect("json");
    assert_eq!(
        meta["build"],
        json!(bundled_build),
        "随包落成带 build 的缓存"
    );
    let _ = std::fs::remove_dir_all(&dir);

    // 对照：张数多于随包的无 build 缓存照旧用缓存
    let dir = tmp_dir("unstamped-bigger");
    let rows: Vec<Value> = (1..=bundled_count + 1)
        .map(|i| json!({ "id": format!("GEN_{i}"), "dbfId": 10_000_000 + i, "name": format!("Card {i}"), "cost": 1 }))
        .collect();
    std::fs::write(
        dir.join("cards-enUS-v7.json"),
        Value::Array(rows).to_string(),
    )
    .expect("写缓存");
    let mut db = open(&dir);
    db.load(&StubHttpClient::new(), "enUS", false);
    assert_eq!(db.source, Some(CardsDbSource::Cache));
    assert_eq!(db.build, None);
    assert_eq!(db.count(), bundled_count + 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `cards-<locale>-v6.json` 与它的 meta 不是缓存（加 `elite` 字段时升到 v7，旧缓存里没有这个字段，
/// `card-support-questions.md` Q21）：不算已有缓存、离线与只读缓存都不读它，读本地时删掉；
/// 别的语言的旧缓存等那个语言读本地时再删。
#[test]
fn stale_cache_versions_are_never_read_and_get_removed() {
    let dir = tmp_dir("v6-orphan");
    let v6 = dir.join("cards-zhCN-v6.json");
    let v6_meta = dir.join("cards-zhCN-v6.meta.json");
    let other_locale = dir.join("cards-enUS-v6.json");
    std::fs::write(
        &v6,
        json!([{ "id": "OLD_1", "dbfId": 1, "name": "旧", "cost": 1 }]).to_string(),
    )
    .expect("写 v6");
    std::fs::write(&v6_meta, json!({ "v": 1, "build": 1 }).to_string()).expect("写 v6 meta");
    std::fs::write(&other_locale, "[]").expect("写 enUS v6");
    let mut db = db_in(&dir);
    assert!(!db.has_cache("zhCN"));
    assert!(!db.load_cache_only("zhCN"));
    assert!(!v6.exists() && !v6_meta.exists(), "读本地时删掉旧版本");
    assert!(other_locale.exists());
    db.load(&StubHttpClient::new(), "zhCN", false); // 全部 404 = 离线
    assert_eq!(db.status, CardsDbStatus::Error);
    assert!(db.get("OLD_1").is_none());

    let stub = StubHttpClient::new();
    stub.route_bytes(
        snapshot::HSJSON_LATEST_INDEX_URL,
        snapshot::hsjson_fixture::latest_index(251_952),
    );
    stub.route_json(
        snapshot::hsjson_build_cards_url(251_952, "zhCN"),
        &json!([{ "id": "NEW_1", "dbfId": 2, "name": "新", "cost": 2 }]),
    );
    db.load(&stub, "zhCN", false);
    assert_eq!(db.source, Some(CardsDbSource::Network));
    assert!(db.get("NEW_1").is_some());
    assert!(dir.join("cards-zhCN-v7.json").exists());
    assert!(!v6.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 下载结果条数骤减（上游发布不完整）时拒收、保留旧库并记错误。
#[test]
fn collapsed_card_table_download_is_rejected() {
    let dir = tmp_dir("collapse");
    let stub = StubHttpClient::new();
    stub.route_bytes(
        snapshot::HSJSON_LATEST_INDEX_URL,
        b"<a href=\"/v1/100/\">".to_vec(),
    );
    let full: Vec<Value> = (1..=20)
        .map(|i| json!({ "id": format!("C_{i}"), "dbfId": i, "name": format!("卡{i}"), "cost": 1 }))
        .collect();
    stub.route_json(snapshot::hsjson_cards_url("zhCN"), &Value::Array(full));
    let mut db = db_in(&dir);
    db.load(&stub, "zhCN", false);
    assert_eq!(db.count(), 20);
    // 新 build 上线，但发布残缺：只剩 5 张
    stub.route_bytes(
        snapshot::HSJSON_LATEST_INDEX_URL,
        b"<a href=\"/v1/101/\">".to_vec(),
    );
    let broken: Vec<Value> = (1..=5)
        .map(|i| json!({ "id": format!("C_{i}"), "dbfId": i, "name": format!("卡{i}"), "cost": 1 }))
        .collect();
    stub.route_json(snapshot::hsjson_cards_url("zhCN"), &Value::Array(broken));
    db.load(&stub, "zhCN", true);
    assert_eq!(db.count(), 20, "保留旧库");
    assert_eq!(db.status, CardsDbStatus::Ready);
    assert!(
        db.error.as_ref().is_some_and(
            |e| e.kind == hm_core::err_kind::ErrKind::Other && e.detail.contains("card table")
        ),
        "{:?}",
        db.error
    );
    let cached: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("cards-zhCN-v7.json")).expect("缓存"),
    )
    .expect("json");
    assert_eq!(cached.as_array().map(Vec::len), Some(20), "残缺卡表不落盘");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 缓存读失败（杀软 / 共享冲突）不是损坏，不得删文件。
#[cfg(unix)]
#[test]
fn unreadable_cache_is_not_deleted() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tmp_dir("unreadable");
    let cache = dir.join("cards-zhCN-v7.json");
    std::fs::write(
        &cache,
        json!([{ "id": "A", "dbfId": 1, "name": "甲", "cost": 1 }]).to_string(),
    )
    .expect("写");
    std::fs::set_permissions(&cache, std::fs::Permissions::from_mode(0o000)).expect("chmod");
    if std::fs::read(&cache).is_ok() {
        let _ = std::fs::remove_dir_all(&dir);
        return; // root
    }
    let mut db = db_in(&dir);
    assert!(!db.load_cache_only("zhCN"));
    std::fs::set_permissions(&cache, std::fs::Permissions::from_mode(0o644)).expect("chmod");
    assert!(cache.exists(), "读失败不删缓存");
    assert!(db.load_cache_only("zhCN"), "恢复可读后照常用");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 缓存直接反序列化成类型化卡表（不再先建整棵 `Value` 树再二次反序列化）；
/// 类型表达不了的几条（空数组、空 id / name、非正 dbfId）与字段类型不符照旧判坏、删除自愈。
#[test]
fn cache_reads_typed_in_one_pass_and_rejects_bad_rows() {
    let dir = tmp_dir("typed-cache");
    let path = dir.join("cards-zhCN-v7.json");
    std::fs::write(
        &path,
        r#"[{"id":"A","dbfId":1,"name":"甲","cost":1,"mechanics":["TAUNT"]}]"#,
    )
    .expect("write");
    let (cards, _) = read_cards_cache_body(&path, false).expect("合法缓存");
    assert_eq!(cards.len(), 1);
    assert_eq!(
        cards[0].mechanics.as_deref(),
        Some(&["TAUNT".to_string()][..])
    );
    for bad in [
        r#"[]"#,
        r#"[{"id":"A","dbfId":0,"name":"甲","cost":1}]"#,
        r#"[{"id":"","dbfId":1,"name":"甲","cost":1}]"#,
        r#"[{"id":"A","dbfId":1,"name":"","cost":1}]"#,
        r#"[{"id":"A","dbfId":1,"name":"甲","cost":"1"}]"#,
        r#"[{"id":"A","dbfId":1,"name":"甲","cost":1,"mechanics":"TAUNT"}]"#,
        r#"{"id":"A"}"#,
    ] {
        std::fs::write(&path, bad).expect("write");
        assert!(read_cards_cache_body(&path, false).is_none(), "{bad}");
        assert!(!path.exists(), "坏缓存删除自愈：{bad}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn corrupt_cache_is_deleted_and_self_heals() {
    let dir = tmp_dir("corrupt");
    std::fs::write(dir.join("cards-zhCN-v7.json"), "{not json").expect("write");
    let stub = StubHttpClient::new();
    stub.route_json(
        snapshot::hsjson_cards_url("zhCN"),
        &json!([{ "id": "A", "dbfId": 1, "name": "甲", "cost": 1 }]),
    );
    let mut db = db_in(&dir);
    db.load(&stub, "zhCN", false);
    assert_eq!(db.status, CardsDbStatus::Ready);
    assert_eq!(db.count(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn card_sets_cache_round_trips_and_derives_arena() {
    let dir = tmp_dir("sets");
    let mut db = db_in(&dir);
    let mut cards = Vec::new();
    for i in 0..ARENA_SETS_MIN_MATCHED {
        let mut c = card(&format!("A_{i}"), i as i64 + 1, 1.0);
        c.set = Some(ARENA_SETS_37_0[i % ARENA_SETS_37_0.len()].to_owned());
        cards.push(c);
    }
    db.load_from_array(cards);
    db.build = Some(777);
    let ids: Vec<String> = (0..ARENA_SETS_MIN_MATCHED)
        .map(|i| format!("A_{i}"))
        .collect();
    assert!(db.apply_arena_discover_pool(&ids));
    assert_eq!(db.arena_sets().len(), ARENA_SETS_37_0.len());
    assert!(db.derived_arena.is_some(), "派生结果生效");
    // 再来一次同样的池子：不算改变
    assert!(!db.apply_arena_discover_pool(&ids));
    // 新实例从缓存恢复
    let db2 = db_in(&dir);
    assert_eq!(db2.arena_sets().len(), ARENA_SETS_37_0.len());
    assert!(db2.derived_arena.is_some(), "读回缓存，不是内置名单");
    assert_eq!(db2.arena_sets_build, Some(777));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn arena_derivation_does_not_stamp_standard_build() {
    // 竞技场派生落盘时不能把标准系列的 build 盖章一起刷新
    let dir = tmp_dir("sets-stamp");
    std::fs::write(
        dir.join("card-sets-v1.json"),
        r#"{"v":1,"build":1,"standardBuild":1,"standard":["S_0","S_1","S_2"]}"#,
    )
    .expect("write");
    let mut db = db_in(&dir);
    let mut cards = Vec::new();
    for i in 0..ARENA_SETS_MIN_MATCHED {
        let mut c = card(&format!("A_{i}"), i as i64 + 1, 1.0);
        c.set = Some(ARENA_SETS_37_0[i % ARENA_SETS_37_0.len()].to_owned());
        cards.push(c);
    }
    db.load_from_array(cards);
    db.build = Some(2); // 跨补丁：标准系列按 build 1 派生，理应重拉
    let ids: Vec<String> = (0..ARENA_SETS_MIN_MATCHED)
        .map(|i| format!("A_{i}"))
        .collect();
    assert!(db.apply_arena_discover_pool(&ids));
    // 桩客户端没有路由官网 → 真去拉就会记一次失败
    let stub = StubHttpClient::new();
    db.sources.official_cards_api = "https://mirror.example/cards".to_owned();
    assert!(!db.refresh_standard_sets(&stub, false));
    assert!(stub
        .last_request(&sets::official_standard_page_url(
            &db.sources.official_cards_api,
            1
        ))
        .is_some());
    assert!(
        db.standard_sets_state.last_error.is_some(),
        "标准系列必须在新 build 下重新派生"
    );
    // 盘上：竞技场盖新 build，标准仍是旧 build
    let text = std::fs::read_to_string(dir.join("card-sets-v1.json")).expect("read");
    let cache = sets::decode_card_sets_cache(&text).expect("decode");
    assert_eq!(cache.standard_build, Some(1));
    assert_eq!(cache.arena_build, Some(2));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn arena_discover_pool_rejects_thin_sample() {
    let dir = tmp_dir("thin");
    let mut db = db_in(&dir);
    db.load_from_array(vec![card("A_0", 1, 1.0)]);
    assert!(!db.apply_arena_discover_pool(&["A_0".into()]));
    assert!(db.derived_arena.is_none(), "沿用内置赛季名单");
    assert_eq!(
        db.arena_sets_state.last_error,
        Some(format!("matched 1 < {ARENA_SETS_MIN_MATCHED}"))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn old_arena_cache_and_discovery_pool_cannot_override_official_rotation() {
    let dir = tmp_dir("old-arena-season");
    let old_sets = [
        "BATTLE_OF_THE_BANDS",
        "CORE",
        "ESCAPEFROM_VIOLET_HOLD",
        "EVENT",
        "REVENDRETH",
        "TIME_TRAVEL",
        "WHIZBANGS_WORKSHOP",
    ];
    std::fs::write(
        dir.join("card-sets-v1.json"),
        json!({"v": 1, "standardBuild": 777, "standard": ["CORE", "BE", "EVENT"],
            "arenaBuild": 777, "arena": old_sets})
        .to_string(),
    )
    .expect("write old season");
    let mut db = db_in(&dir);
    let expected: IndexSet<String> = ARENA_SETS_37_0.iter().map(|s| (*s).to_owned()).collect();
    assert_eq!(db.arena_sets(), expected, "旧缓存必须回落官方赛季名单");
    assert!(db.derived_arena.is_none());
    assert_eq!(db.standard_sets_build, Some(777), "保留标准卡池版本");
    let cards = (0..ARENA_SETS_MIN_MATCHED)
        .map(|i| {
            let mut c = card(&format!("OLD_{i}"), i as i64 + 1, 1.0);
            c.set = Some(old_sets[i % old_sets.len()].to_owned());
            c
        })
        .collect();
    db.load_from_array(cards);
    db.build = Some(777);
    let ids = (0..ARENA_SETS_MIN_MATCHED)
        .map(|i| format!("OLD_{i}"))
        .collect::<Vec<_>>();
    assert!(!db.apply_arena_discover_pool(&ids), "足量旧发现池仍须拒收");
    assert_eq!(db.arena_sets(), expected);
    assert!(db
        .arena_sets_state
        .last_error
        .as_deref()
        .is_some_and(|e| e.contains("official 37.0")));
    let text = std::fs::read_to_string(dir.join("card-sets-v1.json")).expect("read cache");
    let cache = sets::decode_card_sets_cache(&text).expect("standard retained");
    assert!(cache.arena.is_none(), "清除不可信竞技场缓存");
    assert_eq!(cache.arena_build, None);
    assert_eq!(cache.standard_build, Some(777));
    assert_eq!(db_in(&dir).arena_sets(), expected, "重开也不恢复旧赛季");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn arena_season_requires_all_and_only_official_sets() {
    let mut sets: Vec<String> = ARENA_SETS_37_0.iter().map(|s| (*s).to_owned()).collect();
    sets.reverse();
    assert!(arena_season_mismatch(&sets).is_none(), "顺序无关");
    sets.retain(|s| s != "BE");
    assert!(arena_season_mismatch(&sets)
        .expect("missing expansion")
        .contains("missing [BE]"));
    sets.push("BE".into());
    sets.push("WHIZBANGS_WORKSHOP".into());
    assert!(arena_season_mismatch(&sets)
        .expect("extra old set")
        .contains("unexpected [WHIZBANGS_WORKSHOP]"));
}

#[test]
fn refresh_related_blocks_regression() {
    let dir = tmp_dir("refresh-rel");
    let stub = StubHttpClient::new();
    // 只有一条，远低于现有 10 条的 60%
    stub.route_json(
        related::related_page_url(crate::net::sources::DEFAULT_OFFICIAL_CARDS_API_BASE, 1),
        &json!({ "pageCount": 1, "cards": [{ "id": 1, "childIds": [2] }] }),
    );
    let mut db = db_in(&dir);
    let mut children = IndexMap::new();
    for i in 1..=10i64 {
        children.insert(i.to_string(), vec![i + 100]);
    }
    db.set_related(RelatedData {
        construction: None,
        children,
        parents: IndexMap::new(),
    });
    let save_to = dir.join("related-cards.json");
    assert!(!db.refresh_related(&stub, &save_to), "劣化必须拒绝");
    assert_eq!(db.related_entry_count(), 10, "旧数据保留");
    assert!(!save_to.exists(), "不得写盘");
    let msg = db
        .last_related_error
        .as_ref()
        .expect("error")
        .message
        .clone();
    assert!(msg.contains("api pageCount=1"), "{msg}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn refresh_related_success_writes_and_clears_error() {
    let dir = tmp_dir("refresh-ok");
    let stub = StubHttpClient::new();
    let api = "https://mirror.example/cards";
    stub.route_json(
        related::related_page_url(api, 1),
        &json!({ "pageCount": 1, "cards": [
            { "id": 1, "childIds": [2, 3] },
            { "id": 2, "parentId": 1 }
        ] }),
    );
    let mut db = db_in(&dir);
    db.sources.official_cards_api = api.to_owned();
    let save_to = dir.join("related-cards.json");
    assert!(db.refresh_related(&stub, &save_to));
    assert!(save_to.exists());
    assert!(db.last_related_error.is_none());
    assert!(db.related_persist_error.is_none());
    let installed = db.related.clone();
    assert!(!db.refresh_related(&stub, &save_to), "相同内容不发布新快照");

    // 内容相同仍更新错误状态，并重试落盘；返回值只反映内容变动。
    db.last_related_error = Some(RelatedErrorInfo {
        message: "previous fetch failed".into(),
        page: Some(1),
        attempts: Some(3),
    });
    assert!(!db.refresh_related(&stub, &dir), "目录不能用作缓存文件");
    assert!(db.last_related_error.is_none());
    assert!(db.related_persist_error.is_some());
    assert_eq!(db.related, installed);
    assert!(!db.refresh_related(&stub, &save_to), "重试写盘也不抬修订");
    assert!(db.related_persist_error.is_none());
    assert_eq!(
        serde_json::from_slice::<RelatedData>(&std::fs::read(&save_to).expect("read cache"))
            .expect("decode cache"),
        installed,
        "恢复后缓存完整保存"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn card_lite_skips_absent_fields() {
    let mut c = card("X", 1, 3.0).to_core();
    c.mechanics = Some(Vec::new());
    let lite = c.to_lite();
    assert_eq!(lite.cost, 3);
    assert!(lite.mechanics.is_none(), "空 mechanics 不占位");
    assert!(lite.attack.is_none());
    let value = serde_json::to_value(&lite).expect("serialize");
    assert!(value.get("attack").is_none());
    assert!(value.get("mechanics").is_none());
}
