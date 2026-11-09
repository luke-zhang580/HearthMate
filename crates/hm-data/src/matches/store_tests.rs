use super::*;

fn rec_json(ts: i64) -> Value {
    json!({
        "ts": ts,
        "sourceKey": format!("m-{ts}"),
        "result": "WON",
        "turns": 8,
        "durationSec": 300,
        "gameType": "GT_RANKED",
        "formatType": "FT_STANDARD",
    })
}

fn opts() -> MatchStoreOptions {
    MatchStoreOptions {
        clock: Clock::Fixed(1_700_000_000_000),
        tz: LocalTz::Fixed(0),
        ..MatchStoreOptions::default()
    }
}

fn bg_json(ts: i64, game_type: &str, hero: &str, place: i64) -> Value {
    json!({
        "ts": ts,
        "sourceKey": format!("bg-{ts}"),
        "result": "WON",
        "turns": 8,
        "durationSec": 300,
        "gameType": game_type,
        "bgHeroCardId": hero,
        "bgHeroName": hero,
        "bgPlace": place,
    })
}

/// 战绩存原 id（含皮肤），按英雄聚合时归一到基础英雄，同一英雄不因皮肤拆成两桶。
#[test]
fn bg_hero_summary_folds_skins_into_base_hero() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut store = MatchStore::open(&dir.path().join("matches.json"), opts());
    store
        .append_unique(&bg_json(1, "GT_BATTLEGROUNDS", "TB_BaconShop_HERO_49", 1))
        .expect("写入");
    store
        .append_unique(&bg_json(
            2,
            "GT_BATTLEGROUNDS",
            "TB_BaconShop_HERO_49_SKIN_A",
            5,
        ))
        .expect("写入");
    let summary = store.summary(None, false);
    let keys: Vec<&String> = summary.bg.heroes.keys().collect();
    assert_eq!(keys, vec!["TB_BaconShop_HERO_49"]);
    assert_eq!(summary.bg.heroes["TB_BaconShop_HERO_49"].games, 2);
    assert_eq!(
        store.list()[1].bg_hero_card_id.as_deref(),
        Some("TB_BaconShop_HERO_49_SKIN_A"),
        "战绩保留原 id"
    );
}

/// 战棋局不进分职业 / 对阵职业 / 按时长三个构筑向分项——旧实现全落 `_`（界面「未知」），
/// 前四按 WON 混进按时长的胜负。战棋桶照常统计；缺职业的构筑局仍记 `_`。
/// （用户拍板后总场次也不含战棋，见 `summary_totals_months_coin_and_streak_exclude_battlegrounds`。）
#[test]
fn summary_class_and_duration_breakdowns_exclude_battlegrounds() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut store = MatchStore::open(&dir.path().join("matches.json"), opts());
    let mut ranked = rec_json(1);
    ranked["myClass"] = json!("MAGE");
    ranked["oppClass"] = json!("DRUID");
    store.append_unique(&ranked).expect("构筑");
    store.append_unique(&rec_json(2)).expect("缺职业的构筑局");
    store
        .append_unique(&bg_json(3, "GT_BATTLEGROUNDS", "TB_BaconShop_HERO_49", 2))
        .expect("战棋");
    store
        .append_unique(&bg_json(
            4,
            "GT_BATTLEGROUNDS_DUO",
            "TB_BaconShop_HERO_15",
            1,
        ))
        .expect("Duo");
    let summary = store.summary(None, false);
    assert_eq!(summary.total, 2, "总场次只数两局构筑（战棋拆出总胜负）");
    assert_eq!(summary.by_class.get("MAGE").map(|b| b.total), Some(1));
    assert_eq!(
        summary.by_class.get("_").map(|b| b.total),
        Some(1),
        "「未知」只剩缺职业的构筑局，不再装战棋：{:?}",
        summary.by_class
    );
    assert_eq!(summary.vs_class.get("_").map(|b| b.total), Some(1));
    let by_class_total: i64 = summary.by_class.values().map(|b| b.total).sum();
    let vs_class_total: i64 = summary.vs_class.values().map(|b| b.total).sum();
    let duration_total: i64 = summary.by_duration.values().map(|b| b.total).sum();
    assert_eq!(
        (by_class_total, vs_class_total, duration_total),
        (2, 2, 2),
        "三个分项只数两局构筑"
    );
    assert_eq!(summary.bg.games, 1);
    assert_eq!(summary.bg_duo.as_ref().map(|b| b.games), Some(1));
}

/// 计数指纹器：数一共解了几次卡组码。
#[derive(Debug, Default)]
struct CountingFingerprint(std::sync::atomic::AtomicUsize);

impl crate::matches::DeckFingerprint for CountingFingerprint {
    fn fingerprint(&self, deck_code: &str) -> Option<String> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Some(format!("fp:{deck_code}"))
    }
}

/// 卡组库 200 套——一次修订内只建一次整数化投影、每个卡组码只解一次指纹（旧实现每套
/// 卡组都全扫活动集、逐行克隆卡组码与指纹串）；口径与逐行扫描相同（同名 ∪ 同牌表、按对手职业分桶）。
/// 落库一局后投影作废、重建一次，已解过的码不再解。
#[test]
fn deck_stats_for_many_decks_build_one_index_per_revision() {
    let dir = tempfile::tempdir().expect("临时目录");
    let counter = Arc::new(CountingFingerprint::default());
    let fingerprint: Arc<dyn crate::matches::DeckFingerprint> = counter.clone();
    let mut store = MatchStore::open(
        &dir.path().join("matches.json"),
        MatchStoreOptions {
            fingerprint: Some(fingerprint),
            ..opts()
        },
    );
    for i in 0..2000_i64 {
        let mut r = rec_json(i + 1);
        r["deckCode"] = json!(format!("CODE{}", i % 200));
        r["deckName"] = json!(format!("卡组{}", i % 200));
        r["oppClass"] = json!(if i % 2 == 0 { "MAGE" } else { "DRUID" });
        r["result"] = json!(if i % 3 == 0 { "LOST" } else { "WON" });
        store.append_unique(&r).expect("落库");
    }
    let builds = store.deck_stats_index_builds;
    let decks: Vec<_> = (0..200)
        .map(|d| (format!("CODE{d}"), format!("卡组{d}")))
        .collect();
    let queries: Vec<_> = decks
        .iter()
        .map(|(code, name)| (code.as_str(), Some(name.as_str())))
        .collect();
    let started = std::time::Instant::now();
    let all = store.deck_stats_batch(&queries);
    eprintln!(
        "200 decks / 2000 matches batch cold: {:?}",
        started.elapsed()
    );
    let started = std::time::Instant::now();
    assert_eq!(store.deck_stats_batch(&queries), all);
    eprintln!(
        "200 decks / 2000 matches batch cached: {:?}",
        started.elapsed()
    );
    assert_eq!(all.len(), 200);
    assert_eq!(
        store.deck_stats_index_builds,
        builds + 1,
        "200 套只建一次投影"
    );
    assert_eq!(
        counter.0.load(std::sync::atomic::Ordering::Relaxed),
        200,
        "每个卡组码只解一次指纹"
    );
    assert_eq!(all.iter().map(|s| s.total).sum::<i64>(), 2000);
    // 第 0 套：每隔 200 局命中一次，6 胜 4 负，都对法师
    assert_eq!(
        (all[0].w, all[0].l, all[0].total, all[0].by_name_count),
        (6, 4, 10, 0)
    );
    assert_eq!(all[0].by_opp.get("MAGE").map(|b| b.total), Some(10));
    // 本套对阵的展示行随战绩下发（6 胜 4 负 → 60%、高档）
    let rows = all[0].by_opp_rows.as_deref().unwrap_or_default();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(
        (rows[0].key.as_str(), rows[0].rate, rows[0].rate_tone),
        ("MAGE", 60, hm_contract::match_views::WrTone::High)
    );
    // 总胜率的色阶随战绩下发，60 → 高档。
    assert_eq!(
        (all[0].rate, all[0].rate_tone),
        (60, hm_contract::match_views::WrTone::High)
    );
    // 同名换了牌表：按名字并进来，计入 by_name_count
    let mut renamed = rec_json(10_000);
    renamed["deckCode"] = json!("CODE_OTHER");
    renamed["deckName"] = json!("卡组1");
    store.append_unique(&renamed).expect("落库");
    let mut batch = store.deck_stats_batch(&[
        ("CODE1", Some("卡组1")),
        ("CODE_OTHER", Some("卡组1")),
        ("CODE1", Some("卡组1")),
    ]);
    let d1 = batch.remove(0);
    assert_eq!((d1.total, d1.by_name_count), (11, 1), "{d1:?}");
    assert_eq!((batch[0].total, batch[0].by_name_count), (11, 10));
    assert_eq!(
        serde_json::to_value(&d1).unwrap(),
        serde_json::to_value(&batch[1]).unwrap()
    );
    assert_eq!(
        serde_json::to_value(&d1).unwrap(),
        serde_json::to_value(store.deck_stats("CODE1", Some("卡组1"))).unwrap()
    );
    assert_eq!(
        store.deck_stats_index_builds,
        builds + 2,
        "落库一局重建一次"
    );
    let _ = store.deck_stats("CODE2", Some("卡组2"));
    assert_eq!(
        store.deck_stats_index_builds,
        builds + 2,
        "同一修订内不再重建"
    );
    assert_eq!(
        counter.0.load(std::sync::atomic::Ordering::Relaxed),
        201,
        "已解过的码不再解，只多了新码"
    );
}

/// 旧版本在「同一次启动先构筑后战棋」时，把上一局构筑的卡组码 / 卡组名写进了战棋记录
/// （佣兵同理）。盘上格式不动，卡组战绩读时排除这类记录——按牌表、按卡组名两条匹配路都不收。
#[test]
fn deck_stats_skip_legacy_deckless_records_carrying_a_deck() {
    const CODE: &str = "AAECAa0GAewHAoYIicMCAA==";
    const NAME: &str = "我的构筑";
    let dir = tempfile::tempdir().expect("临时目录");
    let mut store = MatchStore::open(&dir.path().join("matches.json"), opts());
    let mut ranked = rec_json(1);
    ranked["result"] = json!("LOST");
    ranked["deckCode"] = json!(CODE);
    ranked["deckName"] = json!(NAME);
    store.append_unique(&ranked).expect("构筑负");
    // 三条旧数据：战棋前四 / Duo 第一（都记 WON）、佣兵胜，都带着那副构筑卡组
    let mut solo = bg_json(2, "GT_BATTLEGROUNDS", "TB_BaconShop_HERO_49", 3);
    let mut duo = bg_json(3, "GT_BATTLEGROUNDS_DUO", "TB_BaconShop_HERO_15", 1);
    let mut mercs = rec_json(4);
    mercs["gameType"] = json!("GT_MERCENARIES_PVP");
    for legacy in [&mut solo, &mut duo, &mut mercs] {
        legacy["deckCode"] = json!(CODE);
        legacy["deckName"] = json!(NAME);
        store
            .append_unique(&*legacy)
            .expect("旧版本写下的带卡组记录");
    }

    let by_list = store.deck_stats(CODE, None);
    assert_eq!(
        (by_list.w, by_list.l, by_list.total),
        (0, 1, 1),
        "按牌表只数那局构筑：旧实现 3-1：{by_list:?}"
    );
    let by_name = store.deck_stats(CODE, Some(NAME));
    assert_eq!(
        (by_name.w, by_name.l, by_name.total, by_name.by_name_count),
        (0, 1, 1, 0),
        "同名那条路也不收战棋 / 佣兵：{by_name:?}"
    );
    // 读时过滤，不改盘上记录
    assert_eq!(
        store
            .records()
            .iter()
            .filter(|r| r.deck_code.as_deref() == Some(CODE))
            .count(),
        4
    );
}

/// 补录的段位（StarLevel 45 = 钻石 6，带量程标记）写进 WAL，重开重放后原样读回；
/// 旧实现 sanitize 时把 stars 夹到 10（读回「青铜 1」），量程标记也会丢。
#[test]
fn sidecar_rank_keeps_star_level_and_scale_across_reopen() {
    let dir = tempfile::tempdir().expect("临时目录");
    let path = dir.path().join("matches.json");
    {
        let mut store = MatchStore::open(&path, opts());
        store.append_unique(&rec_json(1)).expect("天梯");
        let rank = json!({ "league": 5, "stars": 45, "starScale": 50 });
        assert!(store
            .patch_missing_sidecar("source:m-1", None, Some(&rank))
            .expect("补录"));
    }
    let store = MatchStore::open(&path, opts());
    let got = store.records()[0].rank.clone().expect("段位已补");
    assert_eq!(
        (got.league, got.stars, got.star_scale),
        (Some(5), Some(45), Some(50))
    );
}

/// 战棋拆出总胜负：顶层 w / l / tied / total、月份、先后手与连胜只数非战棋局；
/// 战棋前四（`result = WON`）既不算胜也不打断构筑连胜，只进 `bg` / `bgDuo`。
/// 全部局数 = total + bg.games + bgDuo.games；日期范围仍覆盖全部筛选后的记录。
#[test]
fn summary_totals_months_coin_and_streak_exclude_battlegrounds() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut store = MatchStore::open(&dir.path().join("matches.json"), opts());
    let mut won = rec_json(1);
    won["coinPlay"] = json!("coin");
    store.append_unique(&won).expect("构筑胜");
    let mut lost = rec_json(2);
    lost["result"] = json!("LOST");
    lost["coinPlay"] = json!("play");
    store.append_unique(&lost).expect("构筑负");
    // 两局战棋都是「前四记 WON」，且排在最新：旧实现把它们算成 3-1 / 月份 4 场 / 连胜 2
    let mut solo = bg_json(3, "GT_BATTLEGROUNDS", "TB_BaconShop_HERO_49", 3);
    solo["coinPlay"] = json!("coin");
    store.append_unique(&solo).expect("战棋");
    store
        .append_unique(&bg_json(
            4,
            "GT_BATTLEGROUNDS_DUO",
            "TB_BaconShop_HERO_15",
            1,
        ))
        .expect("Duo");

    let summary = store.summary(None, false);
    assert_eq!(
        (summary.w, summary.l, summary.tied, summary.total),
        (1, 1, 0, 2),
        "总胜负只数构筑"
    );
    let month = summary.months.get("1970-01").expect("有这个月");
    assert_eq!((month.w, month.l, month.total), (1, 1, 2), "月份同口径");
    assert_eq!(summary.months.len(), 1);
    let coin_total: i64 = summary.by_coin.values().map(|b| b.total).sum();
    assert_eq!(coin_total, 2, "先后手只数构筑：{:?}", summary.by_coin);
    let streak = summary.streak.as_ref().expect("最新一局构筑是负");
    assert_eq!(
        (streak.result, streak.count),
        (hm_contract::types::StreakResult::Lost, 1),
        "连胜只看构筑局：战棋前四不算连胜"
    );
    let bg_all = summary.bg.games + summary.bg_duo.as_ref().map_or(0, |b| b.games);
    assert_eq!(bg_all, 2, "战棋另进 bg / bgDuo");
    assert_eq!(summary.total + bg_all, 4, "全部局数由三桶相加");
    assert_eq!((summary.first_ts, summary.last_ts), (Some(1), Some(4)));

    // 只看战棋：胜负格为空（0 场、无连胜、无月份），战棋桶照常
    let bg_only = MatchFilter {
        game_type: Some("GT_BATTLEGROUNDS".to_string()),
        ..MatchFilter::default()
    };
    let summary = store.summary(Some(&bg_only), false);
    assert_eq!((summary.w, summary.l, summary.total), (0, 0, 0));
    assert!(summary.months.is_empty(), "只看战棋时没有胜负月份");
    assert!(summary.streak.is_none(), "只看战棋时没有连胜 / 连败");
    assert_eq!(summary.bg.games, 1);
    assert_eq!(summary.bg.top4, 1);
}

/// Duo（名次 1–4）与单人分桶，前四率 / 场均名次不再混算；Duo 以前二为胜。
#[test]
fn bg_summary_keeps_duo_in_its_own_bucket() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut store = MatchStore::open(&dir.path().join("matches.json"), opts());
    store
        .append_unique(&bg_json(1, "GT_BATTLEGROUNDS", "TB_BaconShop_HERO_49", 6))
        .expect("写入");
    store
        .append_unique(&bg_json(
            2,
            "GT_BATTLEGROUNDS_DUO",
            "TB_BaconShop_HERO_15",
            2,
        ))
        .expect("写入");
    store
        .append_unique(&bg_json(
            3,
            "GT_BATTLEGROUNDS_DUO",
            "TB_BaconShop_HERO_15",
            4,
        ))
        .expect("写入");
    let summary = store.summary(None, false);
    assert_eq!(summary.bg.games, 1);
    assert_eq!(summary.bg.top4, 0);
    assert_eq!(summary.bg.top2, None);
    assert!(!summary.bg.heroes.contains_key("TB_BaconShop_HERO_15"));
    let duo = summary.bg_duo.expect("Duo 桶");
    assert_eq!(duo.games, 2);
    assert_eq!(duo.top2, Some(1), "Duo 以前二为胜");
    assert_eq!(duo.places, vec![0, 1, 0, 1]);
    assert_eq!(duo.heroes["TB_BaconShop_HERO_15"].games, 2);
    // Duo 英雄表的前二场次（单人英雄不填）
    assert_eq!(duo.heroes["TB_BaconShop_HERO_15"].top2, Some(1));
    assert_eq!(summary.bg.heroes["TB_BaconShop_HERO_49"].top2, None);
}

/// 留牌统计与其余汇总同一遍筛选（同一个缓存键）；筛选范围里没有调度记录时缺省。
#[test]
fn summary_includes_mulligan_stats_under_the_same_filter() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut store = MatchStore::open(&dir.path().join("matches.json"), opts());
    store.append_unique(&rec_json(1)).expect("写入");
    assert!(
        store.summary(None, false).mulligan.is_none(),
        "旧战绩没有调度记录"
    );
    let with_mulligan = |ts: i64, opp: &str, result: &str| {
        json!({
            "ts": ts,
            "sourceKey": format!("mu-{ts}"),
            "result": result,
            "turns": 8,
            "durationSec": 300,
            "gameType": "GT_RANKED",
            "formatType": "FT_STANDARD",
            "deckCode": "CODE",
            "oppClass": opp,
            "mulligan": {
                "initial": [
                    { "cardId": "A", "name": "甲", "advice": "keep" },
                    { "cardId": "B", "name": "乙" }
                ],
                "replaced": [{ "cardId": "B", "name": "乙" }],
                "final": [{ "cardId": "A", "name": "甲" }, { "cardId": "C", "name": "丙" }],
                "coin": false
            }
        })
    };
    store
        .append_unique(&with_mulligan(2, "HUNTER", "WON"))
        .expect("写入");
    store
        .append_unique(&with_mulligan(3, "PRIEST", "LOST"))
        .expect("写入");
    let all = store.summary(None, false).mulligan.expect("有留牌统计");
    assert_eq!(all.games, 2);
    let keys: Vec<(String, Option<String>)> = all
        .groups
        .iter()
        .map(|g| (g.deck_key.clone(), g.opp_class.clone()))
        .collect();
    assert_eq!(
        keys,
        vec![
            ("CODE".to_string(), None),
            ("CODE".to_string(), Some("HUNTER".to_string())),
            ("CODE".to_string(), Some("PRIEST".to_string())),
        ]
    );
    let a = all.groups[0]
        .cards
        .iter()
        .find(|c| c.card_id == "A")
        .expect("A");
    assert_eq!(
        (
            a.kept,
            a.kept_wins,
            a.kept_decided,
            a.advice_n,
            a.advice_agree
        ),
        (2, 1, 2, 2, 2)
    );
    let only_hunter = MatchFilter {
        opp_class: Some("HUNTER".to_string()),
        ..MatchFilter::default()
    };
    let hunter = store
        .summary(Some(&only_hunter), false)
        .mulligan
        .expect("筛选后仍有");
    assert_eq!(hunter.games, 1);
    assert!(hunter
        .groups
        .iter()
        .all(|g| g.opp_class.as_deref() != Some("PRIEST")));
}

/// 活动集按对局时刻排序——重试队列晚到的旧局、晚于追赶重投的 spill 局不再排在最新位置；
/// WAL 重放后顺序不变，旧版本留下的乱序快照开档即按时刻排好。
#[test]
fn late_landing_older_match_is_placed_by_ts_and_survives_reopen() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let ts_of = |recs: &[MatchRecord]| recs.iter().map(|r| r.ts).collect::<Vec<i64>>();
    {
        let mut store = MatchStore::open(&file, opts());
        store.append_unique(&rec_json(2000)).expect("写入");
        // 20:00 那局落库失败，20:20 那局先落了；重试成功时它是更早的一局
        store.append_unique(&rec_json(1000)).expect("重试队列晚到");
        assert!(store.append_unique(&rec_json(1500)).expect("spill 重投"));
        store.append_unique(&rec_json(3000)).expect("写入");
        assert_eq!(ts_of(store.records()), vec![1000, 1500, 2000, 3000]);
        let page = store.view_page(10, None, false);
        assert_eq!(page_ts(&page), vec![1000, 1500, 2000, 3000], "分页时间升序");
        let latest = store.view_page(1, None, false);
        assert_eq!(page_ts(&latest), vec![3000], "最新一页是时刻最晚的一局");
        // 游标语义不变：按键定位，取它之前的
        let before = store.view_page_before(10, "source:m-2000", false);
        assert!(!before.reset);
        assert_eq!(page_ts(&before), vec![1000, 1500]);
    }
    // 全靠 WAL 重放：顺序与写入时一致
    let store = MatchStore::open(&file, opts());
    assert_eq!(ts_of(store.records()), vec![1000, 1500, 2000, 3000]);

    // 旧版本按落库先后写下的乱序快照：开档即按时刻稳定排序
    let legacy_dir = tempfile::tempdir().expect("临时目录");
    let legacy = legacy_dir.path().join("matches.json");
    fs::write(
        &legacy,
        serde_json::to_string(&json!([rec_json(3000), rec_json(1000), rec_json(2000)]))
            .expect("json"),
    )
    .expect("写旧快照");
    let mut store = MatchStore::open(&legacy, opts());
    assert_eq!(ts_of(store.records()), vec![1000, 2000, 3000]);
    store.append_unique(&rec_json(1500)).expect("写入");
    assert_eq!(ts_of(store.records()), vec![1000, 1500, 2000, 3000]);
    drop(store);
    let store = MatchStore::open(&legacy, opts());
    assert_eq!(
        ts_of(store.records()),
        vec![1000, 1500, 2000, 3000],
        "乱序快照 + WAL 重放后同样有序"
    );
    // 已加载窗口里的晚到旧局必须增量出现；窗口之前的补录留给「更早」。
    let mut store = store;
    let first = store.page_view(MatchListQuery {
        limit: 2,
        ..MatchListQuery::default()
    });
    assert!(first.reset);
    store.append_unique(&rec_json(2500)).expect("窗口内晚到");
    store.append_unique(&rec_json(500)).expect("窗口外晚到");
    let delta = store.page_view(MatchListQuery {
        limit: 2,
        since_revision: Some(first.revision),
        oldest_key: Some("source:m-2000"),
        ..MatchListQuery::default()
    });
    assert!(!delta.reset);
    assert_eq!(
        delta.records.iter().map(|r| r.ts).collect::<Vec<_>>(),
        [2500]
    );
    assert_eq!(delta.total, 6);
    let stale_older = store.page_view(MatchListQuery {
        limit: 2,
        before: Some("source:m-2000"),
        base_revision: Some(first.revision),
        ..MatchListQuery::default()
    });
    assert!(stale_older.reset, "跨版本翻页同包重置，不能拼出缺口");
    let older = store.page_view(MatchListQuery {
        limit: 10,
        before: Some("source:m-2000"),
        base_revision: Some(delta.revision),
        ..MatchListQuery::default()
    });
    assert!(!older.reset);
    assert_eq!(
        older.records.iter().map(|r| r.ts).collect::<Vec<_>>(),
        [500, 1000, 1500]
    );
    for i in 0..=MATCH_CHANGES_MAX {
        store
            .set_note("source:m-3000", &i.to_string())
            .expect("备注变化");
    }
    assert!(
        store
            .page_view(MatchListQuery {
                limit: 2,
                since_revision: Some(delta.revision),
                oldest_key: Some("source:m-2000"),
                ..MatchListQuery::default()
            })
            .reset,
        "有界日志断档同包重置"
    );
}

#[test]
fn append_then_reopen_replays_wal() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    {
        let mut store = MatchStore::open(&file, opts());
        store.append_unique(&rec_json(1)).expect("写入");
        store.append_unique(&rec_json(2)).expect("写入");
        assert_eq!(store.len(), 2);
    }
    // 没有 compact，快照还不存在，全靠 WAL 重放
    assert!(!file.exists());
    let store = MatchStore::open(&file, opts());
    assert_eq!(store.len(), 2);
    assert_eq!(store.list()[1].ts, 2);
    assert!(store.issues().is_empty());
}

#[test]
fn wal_frames_are_newline_wrapped() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let mut store = MatchStore::open(&file, opts());
    store.append_unique(&rec_json(1)).expect("写入");
    let text = fs::read_to_string(dir.path().join("matches.json.wal")).expect("读 WAL");
    assert!(text.starts_with('\n'), "每帧前置换行");
    assert!(text.ends_with('\n'));
    assert_eq!(text.lines().filter(|l| !l.trim().is_empty()).count(), 1);
}

#[test]
fn append_unique_is_idempotent_on_same_source_key() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let mut store = MatchStore::open(&file, opts());
    assert!(store.append_unique(&rec_json(1)).expect("首次"));
    assert!(
        !store.append_unique(&rec_json(1)).expect("重放"),
        "同键第二次不应新增"
    );
    assert_eq!(store.len(), 1);
}

#[test]
fn sorted_pages_cover_active_and_archive_with_stable_ties_and_unknown_durations() {
    use hm_contract::match_sort::MatchSort;
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let rows: Vec<Value> = [
        (1, 999, 1),
        (2, 5, 20),
        (3, 0, 20),
        (4, 5, 4),
        (5, 99, 6),
        (6, 1, 7),
    ]
    .into_iter()
    .map(|(ts, duration, turns)| {
        let mut row = rec_json(ts);
        row["durationSec"] = json!(duration);
        row["turns"] = json!(turns);
        row
    })
    .collect();
    fs::write(
        dir.path().join("matches.archive.jsonl"),
        rows[..3]
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .expect("归档");
    let mut store = MatchStore::open(&file, opts());
    for row in &rows[3..] {
        store.append_unique(row).expect("活动集");
    }
    for (sort, expected) in [
        (MatchSort::Newest, [6, 5, 4, 3, 2, 1]),
        (MatchSort::Oldest, [1, 2, 3, 4, 5, 6]),
        (MatchSort::Longest, [1, 5, 4, 2, 6, 3]),
        (MatchSort::Shortest, [6, 4, 2, 5, 1, 3]),
        (MatchSort::MostTurns, [3, 2, 6, 5, 4, 1]),
        (MatchSort::FewestTurns, [1, 4, 5, 6, 3, 2]),
    ] {
        let mut before: Option<String> = None;
        let mut actual = Vec::new();
        for _ in 0..3 {
            let page = store.page_view(MatchListQuery {
                sort,
                limit: 2,
                include_archived: true,
                before: before.as_deref(),
                base_revision: Some(store.revision()),
                ..MatchListQuery::default()
            });
            assert_eq!(page.total, 6);
            assert_eq!(page.reset, before.is_none());
            before = page.records.first().map(|r| r.record_key.clone());
            actual.extend(page.records.iter().rev().map(|r| r.ts));
        }
        assert_eq!(actual, expected, "{sort:?}");
    }
    let first = store.page_view(MatchListQuery {
        sort: MatchSort::Longest,
        limit: 2,
        include_archived: true,
        ..MatchListQuery::default()
    });
    let mut late = rec_json(7);
    late["durationSec"] = json!(1200);
    store.append_unique(&late).expect("新长局");
    let delta = store.page_view(MatchListQuery {
        sort: MatchSort::Longest,
        limit: 2,
        include_archived: true,
        since_revision: Some(first.revision),
        oldest_key: Some(&first.records[0].record_key),
        ..MatchListQuery::default()
    });
    assert!(!delta.reset);
    assert_eq!(delta.records.iter().map(|r| r.ts).collect::<Vec<_>>(), [7]);
}

fn wal_line_count(dir: &Path) -> usize {
    fs::read_to_string(dir.join("matches.json.wal"))
        .expect("读 WAL")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .count()
}

/// 截断写回后按实时口径重读同一局——同键、时刻折到当天（差 7 h）、时长按墙钟
/// （原记录有时长，以原记录为准），合并结果与已存记录相同：不写 WAL、不升修订号（不广播）、返回「不是新记录」。
#[test]
fn same_key_identical_replay_writes_no_wal_line() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let mut store = MatchStore::open(&file, opts());
    let first = rec_json(1);
    assert!(store.append_unique(&first).expect("首次"));
    assert_eq!(wal_line_count(dir.path()), 1);
    let rev = store.revision();
    let mut replay = first.clone();
    replay["ts"] = json!(1 + 7 * 3_600_000);
    replay["durationSec"] = json!(2);
    assert!(!store.append_unique(&replay).expect("重放"));
    assert_eq!(
        wal_line_count(dir.path()),
        1,
        "合并结果与已存记录相同：不写 WAL"
    );
    assert_eq!(store.revision(), rev, "未变化：不升修订号");
    assert_eq!(store.len(), 1);
    assert_eq!(store.list()[0].ts, 1, "时刻以先落库的为准");
    assert_eq!(store.list()[0].duration_sec, 300);
}

/// 同键重放补开局码或身份指纹以外的明细，同样落一行 WAL 并刷新该键；相同补录保持幂等。
#[test]
fn same_key_replay_with_new_field_writes_one_wal_line() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let code = "AAECAa0GAewHAoYIicMCAA==";
    {
        let mut store = MatchStore::open(&file, opts());
        let first = rec_json(1);
        assert!(store.append_unique(&first).expect("首次"));
        let rev = store.revision();
        let mut replay = first.clone();
        replay["deckCode"] = json!(code);
        assert!(!store.append_unique(&replay).expect("补字段"));
        assert_eq!(wal_line_count(dir.path()), 2, "字段确有不同：照旧写一行");
        assert!(store.revision() > rev);
        assert_eq!(store.len(), 1);
        assert_eq!(store.list()[0].deck_code.as_deref(), Some(code));
        let rev = store.revision();
        replay["mulligan"] = json!({
            "initial": [{ "cardId": "A", "name": "甲" }],
            "replaced": [],
            "final": [{ "cardId": "A", "name": "甲" }],
            "coin": false
        });
        replay["myHero"] = json!("HERO_08");
        assert!(
            same_match_fingerprint(
                &store.records()[0],
                &sanitize_match_record(&replay).expect("补录")
            ),
            "这些明细不属于身份指纹，但必须持久化"
        );
        assert!(!store.append_unique(&replay).expect("补齐明细"));
        assert_eq!(wal_line_count(dir.path()), 3);
        let delta = store.page_view(MatchListQuery {
            limit: 200,
            since_revision: Some(rev),
            oldest_key: Some("source:m-1"),
            ..MatchListQuery::default()
        });
        assert!(!delta.reset);
        assert!(delta.revision > rev);
        assert_eq!(delta.removed_keys, ["source:m-1"]);
        assert_eq!(delta.records[0].record_key, "source:m-1");
        assert!(!store.append_unique(&replay).expect("重复补录"));
        assert_eq!(store.revision(), delta.revision);
        assert_eq!(wal_line_count(dir.path()), 3, "完整内容相同才跳过写入");
    }
    let store = MatchStore::open(&file, opts());
    assert_eq!(store.len(), 1);
    assert_eq!(store.list()[0].deck_code.as_deref(), Some(code));
    assert!(store.records()[0].mulligan.is_some());
    assert_eq!(store.records()[0].my_hero.as_deref(), Some("HERO_08"));
}

/// 只差卡名（卡库语言前后不同，牌与张数相同、排序随名字变）记 `*.name`；真不同的字段记字段名。
#[test]
fn identity_diff_fields_tells_locale_only_name_changes_apart() {
    let card = |id: &str, name: &str, count: i64| hm_contract::types::MatchPlayedCard {
        card_id: id.to_string(),
        name: name.to_string(),
        count,
    };
    let play = |id: &str, name: &str| hm_contract::types::MatchTimelinePlay {
        turn: 1,
        side: hm_contract::types::MatchSide::Me,
        card_id: id.to_string(),
        name: name.to_string(),
    };
    let mut zh = sanitize_match_record(&rec_json(1)).expect("记录");
    zh.my_played = Some(vec![
        card("VAC_409", "鹦鹉乐园", 1),
        card("TOY_714", "飞速离架", 1),
    ]);
    zh.timeline = Some(vec![play("VAC_409", "鹦鹉乐园")]);
    let mut en = zh.clone();
    en.my_played = Some(vec![
        card("TOY_714", "Fly Off the Shelves", 1),
        card("VAC_409", "Parrot Sanctuary", 1),
    ]);
    en.timeline = Some(vec![play("VAC_409", "Parrot Sanctuary")]);
    assert_eq!(
        identity_diff_fields(&zh, &en),
        ["myPlayed.name", "timeline.name"]
    );
    assert!(
        !same_match_fingerprint(&zh, &en),
        "现行指纹含卡名：语言不同即判不同"
    );
    en.deck_code = Some("AAEB".to_string());
    en.my_played = Some(vec![card("VAC_409", "Parrot Sanctuary", 2)]);
    assert_eq!(
        identity_diff_fields(&zh, &en),
        ["deckCode", "myPlayed", "timeline.name"]
    );
    assert!(identity_diff_fields(&zh, &zh).is_empty());
}

/// 卡库解析的展示名（牌表 / timeline / 调度记录的卡名、
/// 战棋英雄名、上次战斗阵容的随从名）不算差异，牌表不比顺序；牌 ID、张数、timeline 顺序 / 回合、调度的
/// 云端建议、用户文本、英雄 ID 任一不同都算。
#[test]
fn same_record_ignoring_card_names_compares_ids_and_counts_only() {
    use hm_contract::bg::{MatchBgCombat, MatchBgCombatMinion};
    use hm_contract::mulligan::{MatchMulligan, MatchMulliganCard, MulliganAdvice};
    use hm_contract::types::{MatchPlayedCard, MatchSide, MatchTimelinePlay};
    let card = |id: &str, name: &str, count: i64| MatchPlayedCard {
        card_id: id.to_string(),
        name: name.to_string(),
        count,
    };
    let play = |turn: i64, side: MatchSide, id: &str, name: &str| MatchTimelinePlay {
        turn,
        side,
        card_id: id.to_string(),
        name: name.to_string(),
    };
    let mull = |id: &str, name: &str| MatchMulliganCard {
        card_id: id.to_string(),
        name: name.to_string(),
        advice: None,
    };
    let minion = |name: &str| MatchBgCombatMinion {
        card_id: "BG_X".to_string(),
        name: Some(name.to_string()),
        atk: 2,
        health: 3,
        ..MatchBgCombatMinion::default()
    };
    let mut zh = sanitize_match_record(&rec_json(1)).expect("记录");
    zh.my_played = Some(vec![
        card("VAC_409", "鹦鹉乐园", 1),
        card("TOY_714", "飞速离架", 1),
    ]);
    zh.opp_played = Some(vec![card("CS2_029", "火球术", 2)]);
    zh.timeline = Some(vec![
        play(1, MatchSide::Me, "VAC_409", "鹦鹉乐园"),
        play(2, MatchSide::Opp, "CS2_029", "火球术"),
    ]);
    zh.mulligan = Some(MatchMulligan {
        initial: vec![mull("VAC_409", "鹦鹉乐园"), mull("TOY_714", "飞速离架")],
        replaced: vec![mull("TOY_714", "飞速离架")],
        final_hand: vec![mull("VAC_409", "鹦鹉乐园"), mull("CS2_029", "火球术")],
        coin: false,
    });
    zh.bg_hero_card_id = Some("TB_BaconShop_HERO_49".to_string());
    zh.bg_hero_name = Some("雷诺·杰克逊".to_string());
    zh.bg_last_combat = Some(MatchBgCombat {
        mine: vec![minion("随从")],
        opp: vec![minion("对面随从")],
        ..MatchBgCombat::default()
    });
    let mut en = zh.clone();
    // 同张数同费用的两张按卡名排序：换了语言先后也换
    en.my_played = Some(vec![
        card("TOY_714", "Fly Off the Shelves", 1),
        card("VAC_409", "Parrot Sanctuary", 1),
    ]);
    en.opp_played = Some(vec![card("CS2_029", "Fireball", 2)]);
    en.timeline = Some(vec![
        play(1, MatchSide::Me, "VAC_409", "Parrot Sanctuary"),
        play(2, MatchSide::Opp, "CS2_029", "Fireball"),
    ]);
    en.mulligan = Some(MatchMulligan {
        initial: vec![
            mull("VAC_409", "Parrot Sanctuary"),
            mull("TOY_714", "Fly Off the Shelves"),
        ],
        replaced: vec![mull("TOY_714", "Fly Off the Shelves")],
        final_hand: vec![
            mull("VAC_409", "Parrot Sanctuary"),
            mull("CS2_029", "Fireball"),
        ],
        coin: false,
    });
    en.bg_hero_name = Some("Reno Jackson".to_string());
    en.bg_last_combat = Some(MatchBgCombat {
        mine: vec![minion("Minion")],
        opp: vec![minion("Their minion")],
        ..MatchBgCombat::default()
    });
    assert_ne!(zh, en, "整条 == 的旧口径判它们不同");
    assert!(same_record_ignoring_card_names(&zh, &en));
    assert!(same_record_ignoring_card_names(&en, &zh), "对称");
    assert!(same_record_ignoring_card_names(&zh, &zh));
    assert!(
        !same_match_fingerprint(&zh, &en),
        "身份指纹（legacy 键 / 碰撞键）不在本裁定范围内，仍含卡名"
    );

    // 下面每一处改动都该算差异
    let differs = |mutate: &dyn Fn(&mut MatchRecord), what: &str| {
        let mut other = en.clone();
        mutate(&mut other);
        assert!(
            !same_record_ignoring_card_names(&zh, &other),
            "{what} 不同应判不同"
        );
    };
    differs(
        &|r| r.my_played.as_mut().expect("牌表")[0].count = 2,
        "牌表张数",
    );
    differs(
        &|r| r.opp_played.as_mut().expect("牌表")[0].card_id = "EX1_001".to_string(),
        "牌表牌 ID",
    );
    differs(
        &|r| r.my_played.as_mut().expect("牌表").truncate(1),
        "牌表少一张",
    );
    differs(&|r| r.opp_played = None, "牌表缺省与有值");
    differs(&|r| r.opp_played = Some(Vec::new()), "牌表空表与有值");
    differs(
        &|r| r.timeline.as_mut().expect("timeline").swap(0, 1),
        "timeline 顺序",
    );
    differs(
        &|r| r.timeline.as_mut().expect("timeline")[0].turn = 2,
        "timeline 回合",
    );
    differs(
        &|r| r.timeline.as_mut().expect("timeline")[0].side = MatchSide::Opp,
        "timeline 方位",
    );
    differs(&|r| r.timeline = None, "timeline 缺省与有值");
    differs(
        &|r| r.mulligan.as_mut().expect("调度").initial[0].card_id = "EX1_001".to_string(),
        "调度牌 ID",
    );
    differs(
        &|r| r.mulligan.as_mut().expect("调度").initial[0].advice = Some(MulliganAdvice::Keep),
        "调度云端建议",
    );
    differs(
        &|r| r.mulligan.as_mut().expect("调度").coin = true,
        "调度后手",
    );
    differs(
        &|r| r.bg_hero_card_id = Some("TB_BaconShop_HERO_01".to_string()),
        "战棋英雄 ID",
    );
    differs(
        &|r| r.bg_last_combat.as_mut().expect("阵容").mine[0].atk = 9,
        "阵容身材",
    );
    differs(
        &|r| r.deck_name = Some("我的卡组".to_string()),
        "卡组名（用户文本）",
    );
    differs(&|r| r.note = Some("笔记".to_string()), "笔记（用户文本）");
    differs(
        &|r| r.opp_name = Some("对手#1234".to_string()),
        "对手名（用户文本）",
    );
    differs(&|r| r.result = "LOST".to_string(), "胜负");
}

/// 同一局在某种卡库语言下落库的样子：牌表 / timeline / 调度记录都带该语言的卡名（既有诊断样本中
/// 中英来回的就是这类名字）。牌表顺序也随语言变——落库按「张数 → 费用 → 卡名」排，这两张同张数同费用，
/// 中文 鹦鹉乐园 排前、英文 Fly Off the Shelves 排前。
fn localized_rec_json(ts: i64, english: bool) -> Value {
    let name = |id: &str| match (id, english) {
        ("VAC_409", false) => "鹦鹉乐园",
        ("VAC_409", true) => "Parrot Sanctuary",
        ("TOY_714", false) => "飞速离架",
        ("TOY_714", true) => "Fly Off the Shelves",
        ("CS2_029", false) => "火球术",
        ("CS2_029", true) => "Fireball",
        _ => "?",
    };
    let card = |id: &str, count: i64| json!({ "cardId": id, "name": name(id), "count": count });
    let play = |turn: i64, side: &str, id: &str| json!({ "turn": turn, "side": side, "cardId": id, "name": name(id) });
    let mull = |id: &str| json!({ "cardId": id, "name": name(id) });
    let mut rec = rec_json(ts);
    rec["myPlayed"] = if english {
        json!([card("TOY_714", 1), card("VAC_409", 1)])
    } else {
        json!([card("VAC_409", 1), card("TOY_714", 1)])
    };
    rec["oppPlayed"] = json!([card("CS2_029", 2)]);
    rec["timeline"] = json!([
        play(1, "me", "VAC_409"),
        play(2, "opp", "CS2_029"),
        play(3, "me", "TOY_714"),
    ]);
    rec["mulligan"] = json!({
        "initial": [mull("VAC_409"), mull("TOY_714")],
        "replaced": [mull("TOY_714")],
        "final": [mull("VAC_409"), mull("CS2_029")],
        "coin": false,
    });
    rec
}

/// 同一局换了卡库语言再重放——牌表 / timeline /
/// 调度记录只差卡名（同张数同费用的牌表顺序也随名字变），判同一条：不写 WAL（字节数都不变）、不升修订号、
/// 已存记录原样保留。
#[test]
fn same_key_replay_differing_only_in_card_name_language_writes_no_wal_line() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let wal = dir.path().join("matches.json.wal");
    let mut store = MatchStore::open(&file, opts());
    let zh = localized_rec_json(1, false);
    assert!(store.append_unique(&zh).expect("首次"));
    let stored = store.records()[0].clone();
    assert_eq!(stored.my_played.as_ref().map(Vec::len), Some(2));
    assert!(stored.mulligan.is_some());
    let wal_bytes = fs::metadata(&wal).expect("WAL").len();
    let rev = store.revision();
    let en = localized_rec_json(1, true);
    assert_ne!(
        sanitize_match_record(&en).expect("记录"),
        stored,
        "两份确实不是逐字节相同：卡名与牌表顺序不同"
    );
    assert!(!store.append_unique(&en).expect("英文重放"));
    assert_eq!(wal_line_count(dir.path()), 1, "只差卡名语言：不写 WAL");
    assert_eq!(
        fs::metadata(&wal).expect("WAL").len(),
        wal_bytes,
        "WAL 一个字节都不多"
    );
    assert_eq!(store.revision(), rev, "未变化：不升修订号（不广播）");
    assert_eq!(store.len(), 1);
    assert_eq!(
        store.records()[0],
        stored,
        "已存记录原样保留（含先落库那种语言的卡名与顺序）"
    );
    // 切回中文再重放同样不写
    assert!(!store.append_unique(&zh).expect("中文重放"));
    assert_eq!(wal_line_count(dir.path()), 1);
    assert_eq!(store.revision(), rev);
}

/// 回归：同键重放的牌表张数或牌 ID 确有不同（不只是卡名）——照旧合并、写一行 WAL、升修订号。
#[test]
fn same_key_replay_with_changed_card_count_or_id_still_writes_wal_line() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let mut store = MatchStore::open(&file, opts());
    assert!(store
        .append_unique(&localized_rec_json(1, false))
        .expect("首次"));
    let rev = store.revision();
    // 张数不同（卡名顺便换成英文：差异里只有张数该算数）
    let mut more = localized_rec_json(1, true);
    more["myPlayed"][0]["count"] = json!(2);
    assert!(!store.append_unique(&more).expect("张数变了"));
    assert_eq!(wal_line_count(dir.path()), 2, "张数确有不同：写一行");
    assert!(store.revision() > rev);
    assert_eq!(store.len(), 1);
    let played = store.records()[0].my_played.clone().expect("牌表");
    assert_eq!(
        played
            .iter()
            .find(|c| c.card_id == "TOY_714")
            .map(|c| c.count),
        Some(2)
    );
    // 牌 ID 不同
    let rev = store.revision();
    let mut other = more.clone();
    other["timeline"][0]["cardId"] = json!("EX1_001");
    assert!(!store.append_unique(&other).expect("牌 ID 变了"));
    assert_eq!(wal_line_count(dir.path()), 3, "牌 ID 确有不同：写一行");
    assert!(store.revision() > rev);
    assert_eq!(
        store.records()[0]
            .timeline
            .as_ref()
            .map(|t| t[0].card_id.as_str()),
        Some("EX1_001")
    );
    // 相同内容再重放：幂等
    assert!(!store.append_unique(&other).expect("重复重放"));
    assert_eq!(wal_line_count(dir.path()), 3);
}

/// 回归：同键重放除卡名外还有别的字段不同（卡组名是用户文本、先后手）——照旧覆盖写一行 WAL，
/// 覆盖后的记录是重放那份（含它那种语言的卡名）。胜负 / 回合数不在此列：它们进 `same_stable_source_match`，
/// 不同就不算同一局，走碰撞键另记一条，到不了合并。
#[test]
fn same_key_replay_with_non_name_difference_still_writes_wal_line() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let mut store = MatchStore::open(&file, opts());
    assert!(store
        .append_unique(&localized_rec_json(1, false))
        .expect("首次"));
    let rev = store.revision();
    let mut named = localized_rec_json(1, true);
    named["deckName"] = json!("我的卡组");
    assert!(!store.append_unique(&named).expect("卡组名变了"));
    assert_eq!(
        wal_line_count(dir.path()),
        2,
        "卡组名是用户文本：算差异，写一行"
    );
    assert!(store.revision() > rev);
    assert_eq!(store.len(), 1);
    let rec = &store.records()[0];
    assert_eq!(rec.deck_name.as_deref(), Some("我的卡组"));
    assert_eq!(
        rec.timeline.as_ref().map(|t| t[0].name.as_str()),
        Some("Parrot Sanctuary"),
        "覆盖写入的是重放那份，卡名随它"
    );
    let rev = store.revision();
    let mut coin = named.clone();
    coin["coinPlay"] = json!("coin");
    assert!(!store.append_unique(&coin).expect("先后手变了"));
    assert_eq!(wal_line_count(dir.path()), 3);
    assert!(store.revision() > rev);
    assert_eq!(
        store.records()[0].coin_play,
        Some(hm_contract::types::CoinPlay::Coin)
    );
}

#[test]
fn set_note_survives_reopen_and_keeps_note_on_replay() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    {
        let mut store = MatchStore::open(&file, opts());
        store.append_unique(&rec_json(1)).expect("写入");
        assert!(store.set_note("source:m-1", "笔记").expect("改笔记"));
        let filter = MatchFilter {
            note: Some("笔记".to_owned()),
            ..MatchFilter::default()
        };
        let first = store.page_view(MatchListQuery {
            limit: 200,
            filter: Some(&filter),
            ..MatchListQuery::default()
        });
        store.append_unique(&rec_json(2)).expect("另一局");
        store.set_note("source:m-2", "笔记").expect("进入筛选");
        let delta = store.page_view(MatchListQuery {
            limit: 200,
            filter: Some(&filter),
            since_revision: Some(first.revision),
            oldest_key: Some("source:m-1"),
            ..MatchListQuery::default()
        });
        assert!(!delta.reset);
        assert_eq!(delta.records[0].record_key, "source:m-2");
        store.set_note("source:m-2", "别的内容").expect("离开筛选");
        let removed = store.page_view(MatchListQuery {
            limit: 200,
            filter: Some(&filter),
            since_revision: Some(delta.revision),
            oldest_key: Some("source:m-1"),
            ..MatchListQuery::default()
        });
        assert!(!removed.reset);
        assert!(removed.records.is_empty());
        assert_eq!(removed.removed_keys, ["source:m-2"]);
        // 重放同一局不得抹掉笔记
        assert!(!store.append_unique(&rec_json(1)).expect("重放"));
        assert_eq!(store.list()[0].note.as_deref(), Some("笔记"));
    }
    let store = MatchStore::open(&file, opts());
    assert_eq!(store.list()[0].note.as_deref(), Some("笔记"));
}

#[test]
fn checkpoint_skips_replayed_prefix() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    {
        let mut store = MatchStore::open(&file, opts());
        for i in 1..=101 {
            store.append_unique(&rec_json(i)).expect("写入");
        }
        // 第 100 帧触发 compact：快照落地、WAL 清空后又写了第 101 条
        assert_eq!(store.len(), 101);
    }
    let text = fs::read_to_string(dir.path().join("matches.json.wal")).expect("读 WAL");
    assert_eq!(
        text.lines().filter(|l| !l.trim().is_empty()).count(),
        1,
        "compact 后 WAL 只剩 compact 之后那一帧"
    );
    let store = MatchStore::open(&file, opts());
    assert_eq!(store.len(), 101, "快照 + 残余 WAL 必须恰好还原");
}

#[test]
fn equal_length_note_survives_interrupted_compact() {
    for stage in ["checkpoint", "snapshot"] {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let mut store = MatchStore::open(&file, opts());
        let mut record = rec_json(1);
        record["note"] = json!("aaaa");
        record["myHero"] = json!("HERO_01");
        store.append_unique(&record).expect("写入");
        store.compact().expect("旧快照");
        let old_bytes = fs::metadata(&file).expect("快照").len();
        store.set_note("source:m-1", "bbbb").expect("笔记 WAL");
        assert_eq!(
            to_json_bytes(&store.records, Some(1)).unwrap().len() as u64,
            old_bytes
        );
        store.compact_stop_after = Some(stage);
        assert!(store.compact().is_err());
        drop(store);
        for _ in 0..2 {
            let restored = MatchStore::open(&file, opts());
            assert_eq!(restored.list()[0].note.as_deref(), Some("bbbb"), "{stage}");
            assert_eq!(restored.list()[0].my_hero.as_deref(), Some("HERO_01"));
            assert_eq!(restored.len(), 1);
        }
    }
}

/// `checkpoint` 行不是合法的 v1 `snapshotHash`（旧 v2、哈希坏、缺哈希）就判不出
/// 提交边界——后面跟着匹配的 v1 检查点也一样：整份 WAL 不重放、不重写，快照与 WAL 原件不动、不另存副本，
/// 拒绝一切写入并记 `wal-recovery`。换上核验过的 WAL（这里直接移走）之后照常写。
#[test]
fn unrecognized_checkpoint_blocks_writes_and_leaves_originals_untouched() {
    let unknown = [
        json!({ "op": "checkpoint", "v": 2, "count": 1, "bytes": 1 }),
        json!({ "op": "checkpoint", "snapshotHash": "not-a-hash" }),
        json!({ "op": "checkpoint" }),
    ];
    for (line, strong_after) in unknown.iter().flat_map(|l| [(l, false), (l, true)]) {
        for source_key in [true, false] {
            let label = format!("{line} strong={strong_after} sourceKey={source_key}");
            let dir = tempfile::tempdir().expect("临时目录");
            let file = dir.path().join("matches.json");
            let mut record = rec_json(1);
            if !source_key {
                record.as_object_mut().expect("对象").remove("sourceKey");
            }
            record["note"] = json!("aaaa");
            let records = vec![sanitize_match_record(&record).expect("清洗")];
            fs::write(&file, to_json_bytes(&records, Some(1)).expect("json")).expect("快照");
            let key = match_record_key(&records[0]);
            let mut body = format!(
                "\n{}\n",
                json!({ "op": "note", "key": key, "note": "bbbb" })
            );
            body.push_str(&format!("\n{line}\n"));
            if strong_after {
                let strong = json!({
                    "op": "checkpoint",
                    "snapshotHash": records_snapshot_hash(&records),
                });
                body.push_str(&format!("\n{strong}\n"));
            }
            body.push_str(&format!(
                "\n{}\n\n{{broken",
                json!({ "op": "append", "rec": rec_json(2) })
            ));
            let wal_file = dir.path().join("matches.json.wal");
            fs::write(&wal_file, &body).expect("WAL");
            let snapshot = fs::read(&file).expect("快照");
            for _ in 0..2 {
                let mut reopened = MatchStore::open(&file, opts());
                assert_eq!(reopened.len(), 1, "{label}：不重放");
                assert_eq!(reopened.records[0].note.as_deref(), Some("aaaa"), "{label}");
                assert!(
                    reopened
                        .issues()
                        .iter()
                        .any(|i| i.kind == StoreIssueKind::ReadError
                            && i.detail
                                .as_deref()
                                .is_some_and(|d| d.starts_with("wal-recovery:"))),
                    "{label}：{:?}",
                    reopened.issues()
                );
                assert!(
                    matches!(
                        reopened.append_unique(&rec_json(3)),
                        Err(MatchStoreError::AmbiguousWal)
                    ),
                    "{label}"
                );
                assert!(
                    matches!(
                        reopened.set_note(&key, "cccc"),
                        Err(MatchStoreError::AmbiguousWal)
                    ),
                    "{label}"
                );
                assert!(
                    matches!(reopened.clear_all(), Err(MatchStoreError::AmbiguousWal)),
                    "{label}"
                );
                assert_eq!(fs::read(&file).expect("快照"), snapshot, "{label}");
                assert_eq!(fs::read_to_string(&wal_file).expect("WAL"), body, "{label}");
            }
            let names: Vec<String> = fs::read_dir(dir.path())
                .expect("readdir")
                .flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect();
            assert_eq!(names.len(), 2, "{label}：不另存副本 {names:?}");
            fs::remove_file(&wal_file).expect("移走 WAL");
            let mut restored = MatchStore::open(&file, opts());
            restored
                .append_unique(&rec_json(3))
                .unwrap_or_else(|e| panic!("{label}：换掉 WAL 之后照常写：{e}"));
        }
    }
}

/// 旧笔记行 `{"op":"note","ts":…}`（没有 key）按坏行丢弃、WAL 按合法行重写；
/// 同一份 WAL 里今天写出的行（v1 检查点 / append / 带 key 的 note / sidecar）照常重放，不判整份损坏。
/// 重写前原 WAL 原样留底为 `matches.json.wal.corrupt-<ts>`（丢掉的旧行还能找回）；重写后再开不再另留。
#[test]
fn legacy_note_by_ts_line_is_dropped_without_failing_current_lines() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let mut keyless = rec_json(1);
    keyless.as_object_mut().expect("对象").remove("sourceKey");
    let snapshot = vec![sanitize_match_record(&keyless).expect("清洗")];
    fs::write(&file, to_json_bytes(&snapshot, Some(1)).expect("json")).expect("写快照");
    let wal = dir.path().join("matches.json.wal");
    let lines = [
        json!({ "op": "checkpoint", "snapshotHash": records_snapshot_hash(&snapshot) }),
        json!({ "op": "note", "ts": 1, "note": "旧笔记" }),
        json!({ "op": "append", "rec": rec_json(100_000) }),
        json!({ "op": "note", "key": "source:m-100000", "note": "新笔记" }),
        json!({ "op": "sidecar", "key": "source:m-100000", "bgRating": 7200 }),
    ];
    let body: String = lines.iter().map(|l| format!("\n{l}\n")).collect();
    fs::write(&wal, &body).expect("写 WAL");
    let store = MatchStore::open(&file, opts());
    assert!(!store.ambiguous_wal && !store.snapshot_load_failed);
    assert!(store.issues().is_empty(), "{:?}", store.issues());
    assert_eq!(store.len(), 2);
    assert_eq!(store.records[0].note, None, "旧笔记行不再生效");
    assert_eq!(store.records[1].note.as_deref(), Some("新笔记"));
    assert_eq!(store.records[1].bg_rating, Some(7200));
    let healed = fs::read_to_string(&wal).expect("读回");
    assert!(!healed.contains("旧笔记"), "{healed}");
    assert_eq!(
        healed.lines().filter(|l| !l.trim().is_empty()).count(),
        3,
        "{healed}"
    );
    let kept = dir.path().join("matches.json.wal.corrupt-1700000000000");
    assert_eq!(
        fs::read_to_string(&kept).expect("重写前留底"),
        body,
        "留底是重写前的原 WAL"
    );
    drop(store);
    let reopened = MatchStore::open(&file, opts());
    assert_eq!(reopened.len(), 2);
    let corrupt_copies = fs::read_dir(dir.path())
        .expect("readdir")
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains(".corrupt-"))
        .count();
    assert_eq!(corrupt_copies, 1, "重写后的 WAL 合法，再开不另留底");
}

/// WAL 有坏行但留底写不出来（这里用同名目录占住留底文件名）：本次照常按合法行重放，WAL 原样不动，
/// 压缩也不清空它（只追加），等下次启动留底成功再重写。
#[test]
fn wal_with_bad_lines_is_not_rewritten_when_the_corrupt_copy_fails() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let wal = dir.path().join("matches.json.wal");
    let body = format!(
        "\n{}\n\n{}\n\n{}\n",
        json!({ "op": "append", "rec": rec_json(1) }),
        json!({ "op": "note", "ts": 1, "note": "旧笔记" }),
        json!({ "op": "append", "rec": rec_json(2) }),
    );
    fs::write(&wal, &body).expect("写 WAL");
    let blocker = dir.path().join("matches.json.wal.corrupt-1700000000000");
    fs::create_dir(&blocker).expect("占位");
    let mut store = MatchStore::open(&file, opts());
    assert_eq!(store.len(), 2, "合法行照常重放");
    assert_eq!(
        fs::read_to_string(&wal).expect("读回"),
        body,
        "留底失败不重写"
    );
    store.compact().expect("只追加不压缩");
    assert_eq!(
        fs::read_to_string(&wal).expect("读回"),
        body,
        "压缩不清空没留底的 WAL"
    );
    drop(store);
    fs::remove_dir(&blocker).expect("移走占位");
    let store = MatchStore::open(&file, opts());
    assert_eq!(store.len(), 2);
    assert_eq!(fs::read_to_string(&blocker).expect("这次留底成功"), body);
    assert!(!fs::read_to_string(&wal).expect("读回").contains("旧笔记"));
}

#[test]
fn broken_wal_tail_is_dropped_and_rewritten() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let wal = dir.path().join("matches.json.wal");
    fs::write(
        &wal,
        format!(
            "\n{}\n\n{{\"op\":\"append\",\"rec\":{{\"ts\":\n\n{{\"op\":\"nonsense\"}}\n\n{}\n",
            json!({ "op": "append", "rec": rec_json(1) }),
            json!({ "op": "append", "rec": rec_json(2) }),
        ),
    )
    .expect("写 WAL");
    let store = MatchStore::open(&file, opts());
    assert_eq!(store.len(), 2);
    let healed = fs::read_to_string(&wal).expect("读回");
    assert_eq!(
        healed.lines().filter(|l| !l.trim().is_empty()).count(),
        2,
        "坏行应被剔除并原子重写"
    );
}

#[test]
fn wal_tail_cut_inside_utf8_char_does_not_block_compaction() {
    // WAL 截在多字节 UTF-8 中间 → 只算坏尾行，战绩库照常压缩
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let wal = dir.path().join("matches.json.wal");
    let mut body = format!("\n{}\n\n", json!({ "op": "append", "rec": rec_json(1) })).into_bytes();
    body.extend_from_slice("{\"op\":\"append\",\"rec\":{\"myClass\":\"".as_bytes());
    body.extend_from_slice(&"法".as_bytes()[..1]);
    fs::write(&wal, &body).expect("写 WAL");
    let store = MatchStore::open(&file, opts());
    assert!(!store.snapshot_load_failed, "坏尾巴不等于读失败");
    assert_eq!(store.len(), 1);
    assert!(
        store
            .issues()
            .iter()
            .all(|i| i.kind != StoreIssueKind::ReadError),
        "{:?}",
        store.issues()
    );
}

#[test]
fn snapshot_with_invalid_utf8_is_read_lossily_and_backed_up() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let mut rec = rec_json(1);
    rec["oppName"] = json!("PLACEHOLDER");
    let text = serde_json::to_string(&json!([rec])).expect("序列化");
    let (head, tail) = text.split_once("PLACEHOLDER").expect("占位");
    let mut body = head.as_bytes().to_vec();
    body.extend_from_slice(&[0xd5, 0xc5, 0xc8, 0xfd]); // GBK「张三」
    body.extend_from_slice(tail.as_bytes());
    fs::write(&file, &body).expect("写");
    let store = MatchStore::open(&file, opts());
    assert!(!store.snapshot_load_failed, "已留底即可正常压缩");
    assert_eq!(store.len(), 1);
    let issue = store
        .issues()
        .into_iter()
        .find(|i| i.kind == StoreIssueKind::Corrupt)
        .expect("记 issue");
    let backup = dir.path().join(issue.backup.expect("有备份"));
    assert_eq!(fs::read(&backup).expect("留底"), body);
}

/// 用户可见的备份只有调用方先写的标准备份包；存储层只写回滚用的
/// `.clear-restore-*`，提交后删掉，不在用户目录另留 `*.pre-clear-*`。
#[test]
fn clear_all_backs_up_then_empties() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let pending = dir.path().join("pending-matches.json");
    fs::write(&pending, r#"{"v":1,"pending":[],"failed":[]}"#).expect("待重投队列");
    let mut store = MatchStore::open(
        &file,
        MatchStoreOptions {
            pending_file: Some(pending),
            ..opts()
        },
    );
    store.append_unique(&rec_json(1)).expect("写入");
    append_match_archive(
        &match_archive_path(&file),
        &[sanitize_match_record(&rec_json(0)).expect("清洗")],
    )
    .expect("归档");
    let revision = store.revision();
    let cleared = store.clear_all().expect("清空");
    let reset = store.page_view(MatchListQuery {
        limit: 200,
        since_revision: Some(revision),
        ..MatchListQuery::default()
    });
    assert!(reset.reset && reset.records.is_empty());
    assert_eq!(cleared, 1);
    assert_eq!(store.len(), 0);
    assert_eq!(store.archived_count(), 0, "归档也要清空");
    assert_eq!(
        store.last_clear_steps,
        ["journal", "archive-clear", "snapshot", "wal", "pending"]
    );
    assert_eq!(fs::read_to_string(&file).expect("读快照"), "[]");
    assert!(!match_clear_journal_path(&file).exists(), "事务日志须清掉");
    let left: Vec<String> = fs::read_dir(dir.path())
        .expect("readdir")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.contains(".pre-clear-") || n.contains(".clear-restore-"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// 闸门拒绝清除时 `last_clear_error` 记下本次原因，上一次清除的步骤与备份路径不再残留。
#[test]
fn clear_gate_failures_replace_the_previous_diagnostics() {
    type Gate = (fn(&mut MatchStore), &'static str);
    let gates: [Gate; 3] = [
        (|s| s.snapshot_unprotected = true, "match-store-unprotected"),
        (
            |s| {
                s.recovery_blocked = Some("archive: busy".into());
                s.recovery_retry_at = Some(std::time::Instant::now());
            },
            "clear-recovery pending: archive: busy",
        ),
        (|s| s.ambiguous_wal = true, "wal-recovery required"),
    ];
    for (block, reason) in gates {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let mut store = MatchStore::open(&file, opts());
        store.append_unique(&rec_json(1)).expect("写入");
        append_match_archive(
            &match_archive_path(&file),
            &[sanitize_match_record(&rec_json(0)).expect("清洗")],
        )
        .expect("归档");
        store.clear_all().expect("第一次清空");
        assert!(!store.last_clear_steps.is_empty());
        store.append_unique(&rec_json(2)).expect("再写入");
        block(&mut store);
        let error = store.clear_all().expect_err(reason);
        assert!(error.to_string().starts_with(reason), "{error}");
        assert_eq!(
            store.last_clear_error.as_deref(),
            Some(error.to_string().as_str())
        );
        assert!(store.last_clear_steps.is_empty(), "{reason}");
        assert_eq!(store.len(), 1, "拒绝时不动数据");
    }
}

/// 「含归档」范围里的归档行按键取得到整条记录（导入对手卡组 / 导出回放只读这一条；
/// 旧实现只查活动集，必然「找不到」）。笔记仍只写活动集（归档是只追加的 JSONL），归档键回 false。
#[test]
fn find_record_reaches_archived_rows_but_notes_stay_active_only() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let mut old = rec_json(1);
    old["oppPlayed"] = json!([{ "cardId": "CS2_029", "name": "Fireball", "count": 1 }]);
    append_match_archive(
        &match_archive_path(&file),
        &[sanitize_match_record(&old).expect("清洗")],
    )
    .expect("归档");
    let mut store = MatchStore::open(&file, opts());
    store.append_unique(&rec_json(2)).expect("写入");
    assert_eq!(
        store.find_record("source:m-2", false).map(|r| r.ts),
        Some(2)
    );
    assert!(
        store.find_record("source:m-1", false).is_none(),
        "不含归档时只查活动集"
    );
    let archived = store.find_record("source:m-1", true).expect("归档行取得到");
    assert_eq!(archived.ts, 1);
    assert_eq!(
        archived.opp_played.as_ref().map(Vec::len),
        Some(1),
        "整条回读，不是去掉出牌的轻量投影"
    );
    assert!(store.find_record("source:none", true).is_none());
    assert!(
        !store.set_note("source:m-1", "x").expect("不报错"),
        "归档行笔记不可写"
    );
}

/// 写一份「清空进行到一半」的事务日志，phase = mutating。
fn write_mutating_journal(file: &Path, journal: &serde_json::Value) {
    fs::write(
        match_clear_journal_path(file),
        serde_json::to_string(journal).expect("序列化"),
    )
    .expect("写 journal");
}

#[test]
fn interrupted_clear_is_rolled_back_and_journal_removed() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let backup = dir.path().join("matches.json.clear-restore-1");
    fs::write(
        &backup,
        serde_json::to_string(&json!([rec_json(1)])).expect("序列化"),
    )
    .expect("写备份");
    fs::write(&file, "[]").expect("清空到一半的快照");
    write_mutating_journal(
        &file,
        &json!({ "v": 1, "phase": "mutating", "snapshotBackup": backup }),
    );
    let store = MatchStore::open(&file, opts());
    assert_eq!(store.len(), 1, "快照从恢复副本还原");
    assert!(
        !match_clear_journal_path(&file).exists(),
        "全部还原成功才删 journal"
    );
    assert!(store.issues().is_empty(), "{:?}", store.issues());
    assert!(!backup.exists(), "回滚成功后恢复副本删掉（IR-C-17）");
}

/// journal 只有驼峰一种写法：读写同形，别的键名一律不认。
#[test]
fn clear_journal_round_trips_camel_case_and_rejects_other_keys() {
    let camel = json!({
        "v": 1, "phase": "mutating",
        "snapshotBackup": "/a", "walBackup": "/b", "archiveBackup": "/c", "pendingBackup": "/d",
    });
    let journal: ClearJournal = serde_json::from_value(camel.clone()).expect("驼峰");
    assert_eq!(journal.snapshot_backup.as_deref(), Some(Path::new("/a")));
    assert_eq!(journal.wal_backup.as_deref(), Some(Path::new("/b")));
    assert_eq!(journal.archive_backup.as_deref(), Some(Path::new("/c")));
    assert_eq!(journal.pending_backup.as_deref(), Some(Path::new("/d")));
    assert_eq!(serde_json::to_value(&journal).expect("序列化"), camel);
    let snake = json!({
        "v": 1, "phase": "mutating",
        "snapshot_backup": "/a", "wal_backup": "/b", "archive_backup": "/c", "pending_backup": "/d",
    });
    assert!(serde_json::from_value::<ClearJournal>(snake).is_err());
}

/// 还原写失败不得被吞——记 issue、保留 journal（只留下没还原成功的那几项），
/// 下次启动继续重试；已还原成功的文件不再被旧副本覆盖。
#[test]
fn interrupted_clear_rollback_failure_keeps_journal_and_notes_issue() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let snap_backup = dir.path().join("matches.json.clear-restore-1");
    let wal_backup = dir.path().join("matches.json.wal.clear-restore-1");
    fs::write(
        &snap_backup,
        serde_json::to_string(&json!([rec_json(1)])).expect("序列化"),
    )
    .expect("写备份");
    fs::write(&wal_backup, "").expect("写 WAL 备份");
    // 让 WAL 的还原必然失败：目标路径是个目录
    fs::create_dir(dir.path().join("matches.json.wal")).expect("占位目录");
    write_mutating_journal(
        &file,
        &json!({
            "v": 1,
            "phase": "mutating",
            "snapshotBackup": snap_backup,
            "walBackup": wal_backup,
        }),
    );
    let store = MatchStore::open(&file, opts());
    assert_eq!(store.len(), 1, "能还原的照样还原");
    let journal = match_clear_journal_path(&file);
    assert!(journal.exists(), "还原失败必须保留 journal");
    let kept: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&journal).expect("读 journal")).expect("JSON");
    assert_eq!(kept["phase"], json!("mutating"));
    assert!(
        kept.get("snapshotBackup").is_none(),
        "已还原的项从 journal 里摘掉：{kept}"
    );
    assert_eq!(kept["walBackup"], json!(wal_backup), "只留下没还原的那项");
    let issue = store
        .issues()
        .into_iter()
        .find(|i| {
            i.detail
                .as_deref()
                .is_some_and(|d| d.starts_with("clear-recovery"))
        })
        .unwrap_or_else(|| panic!("须记 issue：{:?}", store.issues()));
    assert_eq!(issue.kind, StoreIssueKind::PersistFailed);

    // 启动时恢复和运行中恢复都保持版本约定：新开档从 0 开始，运行中重载只能向前并要求 reset。
    drop(store);
    let wal = dir.path().join("matches.json.wal");
    fs::remove_dir(&wal).expect("解除还原阻塞");
    let mut store = MatchStore::open(&file, opts());
    assert_eq!(store.revision(), 0, "新会话版本仍从 0 开始");
    store.append_unique(&rec_json(2)).expect("运行中新增");
    store.append_unique(&rec_json(3)).expect("再次新增");
    let rev = store.revision();
    fs::copy(&wal, &wal_backup).expect("保存清空前 WAL");
    fs::remove_file(&wal).expect("模拟清空已改 WAL");
    fs::create_dir(&wal).expect("阻止清空回滚");
    write_mutating_journal(
        &file,
        &json!({ "v": 1, "phase": "mutating", "walBackup": wal_backup }),
    );
    store.recover_interrupted_clear();
    assert!(store.recovery_blocked.is_some());
    fs::remove_dir(&wal).expect("解除运行中还原阻塞");
    store
        .append_unique(&rec_json(4))
        .expect("写入前完成还原并重载");
    assert!(store.revision() > rev, "重载不能把已发布的内容版本归零");
    let page = store.page_view(MatchListQuery {
        limit: 200,
        since_revision: Some(rev),
        oldest_key: Some("source:m-1"),
        ..MatchListQuery::default()
    });
    assert!(page.reset, "重载边界后的旧游标必须同包重置");
    assert_eq!(
        page.records.iter().map(|r| r.ts).collect::<Vec<_>>(),
        [1, 2, 3, 4]
    );
}

/// 清空**已成功**之后删 journal 失败（杀软 / 索引器占着），恢复副本也没删掉——
/// 旧实现 journal 恒为 `mutating`，下次启动当成中断事务回滚，「清除全部战绩」被撤销、战绩复活。
/// 现在成功提交后先把 journal 改写成 `committed`，启动时对它只做清理。
#[test]
fn committed_clear_is_not_rolled_back_when_cleanup_fails() {
    {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let wal = dir.path().join("matches.json.wal");
        let archive = match_archive_path(&file);
        let pending = dir.path().join("pending-matches.json");
        fs::write(&file, json!([rec_json(1)]).to_string()).expect("原快照");
        fs::write(
            &wal,
            format!("{}\n", json!({"op":"append","rec":rec_json(2)})),
        )
        .expect("原 WAL");
        append_match_archive(
            &archive,
            &[sanitize_match_record(&rec_json(0)).expect("记录")],
        )
        .expect("原归档");
        let mut old_boundary = super::super::CatchupClearBoundary::new();
        old_boundary.remember(&sanitize_match_record(&rec_json(8)).expect("已清除旧记录"));
        let pending_before = json!({"v":1,"pending":[{"record":rec_json(7)}],"failed":[],"catchupClearedMatches":old_boundary});
        fs::write(&pending, pending_before.to_string()).expect("原 pending");
        let options = MatchStoreOptions {
            pending_file: Some(pending.clone()),
            ..opts()
        };
        let mut store = MatchStore::open(&file, options.clone());
        let revision = store.revision();
        let originals: Vec<_> = [&wal, &archive]
            .into_iter()
            .map(|path| fs::read(path).expect("原文件"))
            .collect();
        store.fail_clear_commit_for_test = true;
        store.skip_clear_cleanup_for_test = true;
        let mut new_boundary = old_boundary;
        store
            .remember_cleared_matches(&mut new_boundary)
            .expect("捕获新清除身份");
        assert!(
            store
                .clear_all_with(ClearOptions {
                    catchup_cleared_matches: Some(&new_boundary),
                })
                .is_err(),
            "committed 没落盘不能报成功"
        );
        assert_eq!(sorted_keys(&store), ["m-1", "m-2"]);
        assert_eq!(store.revision(), revision, "失败不发布空数据版本");
        for (path, before) in [&wal, &archive].into_iter().zip(originals) {
            assert_eq!(fs::read(path).expect("还原文件"), before, "{path:?}");
        }
        let pending_after: Value =
            serde_json::from_str(&fs::read_to_string(&pending).expect("还原 pending"))
                .expect("JSON");
        assert_eq!(pending_after, pending_before);
        let journal: Value = serde_json::from_str(
            &fs::read_to_string(match_clear_journal_path(&file)).expect("回滚日志"),
        )
        .expect("JSON");
        assert_eq!(journal["phase"], "rolled-back");
        drop(store);
        let mut reopened = MatchStore::open(&file, options);
        assert_eq!(sorted_keys(&reopened), ["m-1", "m-2"], "重开无丢局或重复");
        assert_eq!(reopened.archived_count(), 1);
    }
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let mut store = MatchStore::open(&file, opts());
    store.append_unique(&rec_json(1)).expect("写入");
    store.skip_clear_cleanup_for_test = true; // 删 journal / 删副本全部「失败」
    assert_eq!(store.clear_all().expect("清空"), 1);
    drop(store);
    let journal = match_clear_journal_path(&file);
    assert!(journal.exists(), "夹具：清理失败，journal 留在盘上");
    let leftovers = |d: &Path| -> Vec<String> {
        fs::read_dir(d)
            .expect("readdir")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.contains(".clear-restore-"))
            .collect()
    };
    assert!(!leftovers(dir.path()).is_empty(), "夹具：恢复副本也留着");
    let store = MatchStore::open(&file, opts());
    assert_eq!(store.len(), 0, "已提交的清空不应被回滚");
    assert!(!journal.exists(), "committed journal 启动时删掉");
    assert!(leftovers(dir.path()).is_empty(), "残留的恢复副本一并清掉");
}

/// 清空进行到一半：快照 / WAL 已写空，副本里是 m-1（快照）与 m-2（WAL）。返回 journal 与两份副本路径。
fn half_cleared_fixture(dir: &Path, file: &Path) -> (Value, PathBuf, PathBuf) {
    let snap_backup = dir.join("matches.json.clear-restore-1");
    let wal_backup = dir.join("matches.json.wal.clear-restore-1");
    fs::write(
        &snap_backup,
        serde_json::to_string(&json!([rec_json(1)])).expect("json"),
    )
    .expect("写");
    fs::write(
        &wal_backup,
        format!("{}\n", json!({"op":"append","rec": rec_json(2)})),
    )
    .expect("写");
    fs::write(file, "[]").expect("写");
    fs::write(dir.join("matches.json.wal"), "").expect("写");
    let journal = json!({
        "v": 1,
        "phase": "mutating",
        "snapshotBackup": snap_backup,
        "walBackup": wal_backup,
    });
    (journal, snap_backup, wal_backup)
}

fn sorted_keys(store: &MatchStore) -> Vec<String> {
    let mut k: Vec<String> = store
        .list()
        .iter()
        .filter_map(|r| r.source_key.clone())
        .collect();
    k.sort();
    k
}

/// 启动回滚**成功**之后删 journal 失败（杀软 / 索引器占着刚写的文件）——旧实现 journal
/// 仍是 mutating、恢复副本也没删，下次启动再回滚一次，本会话新落的局被清空前副本整份覆盖。
#[test]
fn rolled_back_clear_is_not_rolled_back_again_when_journal_removal_fails() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let (journal, snap_backup, wal_backup) = half_cleared_fixture(dir.path(), &file);
    write_mutating_journal(&file, &journal);
    {
        let mut store = MatchStore::open(&file, opts());
        assert_eq!(sorted_keys(&store), vec!["m-1", "m-2"], "回滚成功");
        store.append_unique(&rec_json(3)).expect("本会话新落一局");
    }
    // 模拟删 journal 失败：原样的 mutating journal 还在盘上
    write_mutating_journal(&file, &journal);
    let store = MatchStore::open(&file, opts());
    assert_eq!(
        sorted_keys(&store),
        vec!["m-1", "m-2", "m-3"],
        "本会话新落的局不得被二次回滚覆盖"
    );
    assert!(
        !snap_backup.exists() && !wal_backup.exists(),
        "回滚成功后恢复副本删掉（IR-C-17）"
    );
    assert!(!match_clear_journal_path(&file).exists());
}

/// 回滚成功后副本与 journal 都删不掉——journal 已原子收成 `rolled-back`，
/// 之后每次启动都只清理、不回滚。
#[test]
fn rolled_back_journal_is_terminal_even_if_cleanup_fails() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let (journal, snap_backup, wal_backup) = half_cleared_fixture(dir.path(), &file);
    let journal_file = match_clear_journal_path(&file);
    let terminal = {
        let mut store = MatchStore::open(&file, opts());
        store.skip_clear_cleanup_for_test = true; // 删副本 / 删 journal 全部「失败」
        write_mutating_journal(&file, &journal);
        store.recover_interrupted_clear();
        let text = fs::read_to_string(&journal_file).expect("journal 删不掉，仍在");
        let kept: Value = serde_json::from_str(&text).expect("json");
        assert_eq!(kept["phase"], json!("rolled-back"), "{kept}");
        assert!(
            snap_backup.exists() && wal_backup.exists(),
            "夹具：副本也没删掉"
        );
        text
    };
    {
        let mut store = MatchStore::open(&file, opts());
        assert_eq!(sorted_keys(&store), vec!["m-1", "m-2"]);
        store.append_unique(&rec_json(3)).expect("本会话新落一局");
    }
    // 删除持续失败：终态 journal 与两份副本原样还在
    fs::write(&journal_file, &terminal).expect("写回");
    fs::write(
        &snap_backup,
        serde_json::to_string(&json!([rec_json(1)])).expect("json"),
    )
    .expect("写回");
    fs::write(
        &wal_backup,
        format!("{}\n", json!({"op":"append","rec": rec_json(2)})),
    )
    .expect("写回");
    let store = MatchStore::open(&file, opts());
    assert_eq!(sorted_keys(&store), vec!["m-1", "m-2", "m-3"]);
}

#[test]
fn clear_journal_write_failure_keeps_recovery_blocked_and_copies() {
    for pending_failed in [false, true] {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        let mut store = MatchStore::open(&file, opts());
        let backup = dir.path().join("matches.json.clear-restore-1");
        fs::write(&backup, "[]").expect("恢复副本");
        let journal_file = match_clear_journal_path(&file);
        // 目录使 journal 的原子替换失败；成功回滚与仅 pending 未恢复都不能放行。
        fs::create_dir(&journal_file).expect("阻止 journal 替换");
        let original = ClearJournal {
            v: 1,
            phase: CLEAR_PHASE_MUTATING.to_string(),
            snapshot_backup: Some(backup.clone()),
            ..ClearJournal::default()
        };
        let left = ClearJournal {
            snapshot_backup: None,
            pending_backup: pending_failed.then(|| dir.path().join("pending.clear-restore-1")),
            ..original.clone()
        };
        let failures = if pending_failed {
            vec!["pending: busy".to_string()]
        } else {
            Vec::new()
        };
        store.finish_clear_journal(&journal_file, &original, &left, &failures);
        assert!(
            store.recovery_blocked.is_some(),
            "pending_failed={pending_failed}"
        );
        assert!(backup.exists(), "journal 未推进不得清理旧副本");
        store.recovery_retry_at = Some(std::time::Instant::now());
        assert!(matches!(
            store.append_unique(&rec_json(3)),
            Err(MatchStoreError::RecoveryPending(_))
        ));
        assert_eq!(store.len(), 0, "拒写期间的新局由上层保留在 pending");
    }
}

/// journal 指向的不是本事务建的 `.clear-restore-*` 副本（手改 / 外来的 journal）——
/// 回滚照样用它还原，但收尾不删它。
#[test]
fn rollback_cleanup_keeps_user_visible_pre_clear_backups() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let backup = dir.path().join("matches.pre-clear-1.json");
    fs::write(
        &backup,
        serde_json::to_string(&json!([rec_json(1)])).expect("序列化"),
    )
    .expect("写备份");
    fs::write(&file, "[]").expect("清空到一半的快照");
    write_mutating_journal(
        &file,
        &json!({ "v": 1, "phase": "mutating", "snapshotBackup": backup }),
    );
    let store = MatchStore::open(&file, opts());
    assert_eq!(store.len(), 1);
    assert!(backup.exists(), "用户可见的 pre-clear 备份不删");
    assert!(!match_clear_journal_path(&file).exists());
}

/// 还原失败项留在 journal 等下次启动重试时，本会话**不得**往待还原的目标写新数据——
/// 旧实现照常往 WAL 追加，下次启动重试用清空前副本整份覆盖 WAL，本会话新打的局消失。
/// 现在：写入先重试还原；还原不成就拒写（上层进重试队列，不丢）；一旦还原成功，从盘上重载后照常写。
#[cfg(unix)]
#[test]
fn failed_wal_restore_blocks_writes_until_recovery_succeeds() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let wal = dir.path().join("matches.json.wal");
    let snap_backup = dir.path().join("matches.json.clear-restore-1");
    let wal_backup = dir.path().join("matches.json.wal.clear-restore-1");
    fs::write(
        &snap_backup,
        serde_json::to_string(&json!([rec_json(1)])).expect("json"),
    )
    .expect("写");
    fs::write(
        &wal_backup,
        format!("{}\n", json!({"op":"append","rec": rec_json(2)})),
    )
    .expect("写");
    fs::write(&file, "[]").expect("写");
    fs::write(&wal, "").expect("写");
    write_mutating_journal(
        &file,
        &json!({"v":1,"phase":"mutating","snapshotBackup": snap_backup, "walBackup": wal_backup}),
    );
    fs::set_permissions(&wal_backup, fs::Permissions::from_mode(0o000)).expect("chmod");
    if fs::read(&wal_backup).is_ok() {
        fs::set_permissions(&wal_backup, fs::Permissions::from_mode(0o644)).expect("chmod");
        return; // root：权限挡不住读
    }
    let keys = |s: &MatchStore| -> Vec<String> {
        let mut k: Vec<String> = s
            .list()
            .iter()
            .filter_map(|r| r.source_key.clone())
            .collect();
        k.sort();
        k
    };
    {
        let mut store = MatchStore::open(&file, opts());
        assert!(
            store.append_unique(&rec_json(3)).is_err(),
            "WAL 还原未完成时不得往 WAL 追加"
        );
        assert_eq!(fs::read_to_string(&wal).expect("读 WAL"), "", "WAL 未被写");
        // 故障消失：同一会话里下一次写入先完成还原并从盘上重载，再照常落库
        fs::set_permissions(&wal_backup, fs::Permissions::from_mode(0o644)).expect("chmod");
        store.recovery_retry_at = None; // 跳过 1 s 节流
        store
            .append_unique(&rec_json(3))
            .expect("还原成功后照常落库");
        assert_eq!(keys(&store), vec!["m-1", "m-2", "m-3"]);
        assert!(
            !match_clear_journal_path(&file).exists(),
            "还原完成即删 journal"
        );
    }
    let store = MatchStore::open(&file, opts());
    assert_eq!(
        keys(&store),
        vec!["m-1", "m-2", "m-3"],
        "重开后本会话新局仍在"
    );
}

/// 待重投队列（pending-matches.json）的还原改为**合并**——会话里 spill 进去的记录
/// 不被下次重试整份覆盖掉。
#[test]
fn pending_restore_merges_instead_of_overwriting() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let pending = dir.path().join("pending-matches.json");
    let backup = dir.path().join("pending-matches.json.clear-restore-1");
    let item =
        |ts: i64| json!({ "record": rec_json(ts), "context": { "catchup": false }, "attempts": 1 });
    fs::write(
        &backup,
        json!({"v":1,"pending":[item(1)],"failed":[]}).to_string(),
    )
    .expect("写");
    // 本会话 spill 进去的（清空之后）
    fs::write(
        &pending,
        json!({"v":1,"pending":[item(7)],"failed":[]}).to_string(),
    )
    .expect("写");
    write_mutating_journal(
        &file,
        &json!({"v":1,"phase":"mutating","pendingBackup": backup}),
    );
    let _store = MatchStore::open(
        &file,
        MatchStoreOptions {
            pending_file: Some(pending.clone()),
            ..opts()
        },
    );
    let merged: Value =
        serde_json::from_str(&fs::read_to_string(&pending).expect("读")).expect("json");
    let ts: Vec<i64> = merged["pending"]
        .as_array()
        .expect("pending")
        .iter()
        .filter_map(|p| p["record"]["ts"].as_i64())
        .collect();
    assert!(ts.contains(&1) && ts.contains(&7), "合并而非覆盖：{merged}");

    fs::write(&backup, r#"{"v":1,"pending":[],"failed":[]}"#).expect("备份");
    for raw in [
        "{ incomplete",
        "[]",
        r#"{"v":1,"unknown":[]}"#,
        r#"{"v":1,"pending":[],"failed":{"record":"unread"}}"#,
    ] {
        fs::write(&pending, raw).expect("当前队列");
        assert!(merge_pending_from_backup(&pending, Some(&backup)).is_err());
        assert_eq!(fs::read_to_string(&pending).expect("原文件"), raw);
        assert!(backup.exists());
    }
    fs::remove_file(&pending).expect("移除文件");
    fs::create_dir(&pending).expect("模拟不可读文件");
    let error = merge_pending_from_backup(&pending, Some(&backup)).expect_err("读失败");
    assert!(
        matches!(error, ClearRestoreError::ReadCurrent { .. }),
        "{error}"
    );
    assert!(error.to_string().contains("read current"), "{error}");
    assert!(pending.is_dir());
    fs::remove_dir(&pending).expect("解除读失败");

    let saved = json!({"v":1,"pending":[{"record":rec_json(1)}]});
    fs::write(&backup, saved.to_string()).expect("旧版只含 pending");
    merge_pending_from_backup(&pending, Some(&backup)).expect("文件不存在可以还原");
    let restored: Value =
        serde_json::from_str(&fs::read_to_string(&pending).expect("读")).expect("JSON");
    assert_eq!(restored, saved);
    let current = json!({"v":1,"failed":[{"record":rec_json(7),"reason":"exhausted"}]});
    fs::write(&pending, current.to_string()).expect("旧版只含 failed");
    merge_pending_from_backup(&pending, Some(&backup)).expect("两个队列合并");
    let merged: Value =
        serde_json::from_str(&fs::read_to_string(&pending).expect("读")).expect("JSON");
    assert_eq!(merged["pending"], saved["pending"]);
    assert_eq!(merged["failed"], current["failed"]);
    fs::write(&backup, r#"{"v":1,"pending":{}}"#).expect("形状不明的副本");
    let before = fs::read(&pending).expect("当前内容");
    assert!(merge_pending_from_backup(&pending, Some(&backup)).is_err());
    assert_eq!(fs::read(&pending).expect("当前内容保留"), before);

    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;

        let current = json!({"v":1,"pending":[{"record":rec_json(7)}],"failed":[]});
        fs::write(&pending, current.to_string()).expect("新局唯一的 spill 副本");
        fs::write(&backup, r#"{"v":1,"pending":[],"failed":[]}"#).expect("清空前副本");
        // 允许写与替换，禁止读：旧实现吞读错后仍能成功用旧备份覆盖新局。
        let locked = fs::OpenOptions::new()
            .write(true)
            .share_mode(0x2 | 0x4)
            .open(&pending)
            .expect("锁住读权限");
        let error = merge_pending_from_backup(&pending, Some(&backup)).expect_err("拒绝覆盖");
        assert!(
            matches!(error, ClearRestoreError::ReadCurrent { .. }),
            "{error}"
        );
        drop(locked);
        let kept: Value =
            serde_json::from_str(&fs::read_to_string(&pending).expect("读回")).expect("JSON");
        assert_eq!(kept, current);
    }
}

/// 认不出的 journal（半截 JSON / 版本或阶段不认识 / 多出的键）不能据以回滚——改名为
/// `.corrupt-<ts>` 留底并记 Corrupt issue，之后写入照常；它登记的恢复副本没人删，留给用户找回。
#[test]
fn unrecognized_clear_journal_is_kept_as_evidence() {
    for raw in [
        "{ 半截".to_string(),
        json!({ "v": 2, "phase": "mutating" }).to_string(),
        json!({ "v": 1, "phase": "unknown" }).to_string(),
        json!({ "v": 1, "phase": "mutating", "futureBackup": "/x" }).to_string(),
    ] {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        fs::write(match_clear_journal_path(&file), &raw).expect("写 journal");
        let mut store = MatchStore::open(&file, opts());
        assert!(!match_clear_journal_path(&file).exists(), "{raw}");
        let issue = store
            .issues()
            .into_iter()
            .find(|i| i.kind == StoreIssueKind::Corrupt)
            .unwrap_or_else(|| panic!("{raw}：须记 Corrupt issue"));
        let kept = dir.path().join(issue.backup.expect("改名留底"));
        assert!(
            base_name(&kept).starts_with("matches.clear-journal.json.corrupt-"),
            "{kept:?}"
        );
        assert_eq!(fs::read_to_string(&kept).expect("留底"), raw);
        store.append_unique(&rec_json(1)).expect("留底之后照常写入");
    }
}

/// 旧 Rust 版写出的蛇形键 journal 不再认（`deny_unknown_fields`）：不回滚，按认不出的
/// journal 留底；它指向的 `.clear-restore-*` 副本原样留着。
#[test]
fn snake_case_clear_journal_is_quarantined_not_rolled_back() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let backup = dir.path().join("matches.json.clear-restore-1");
    fs::write(
        &backup,
        serde_json::to_string(&json!([rec_json(1)])).expect("序列化"),
    )
    .expect("写备份");
    fs::write(&file, "[]").expect("清空到一半的快照");
    write_mutating_journal(
        &file,
        &json!({ "v": 1, "phase": "mutating", "snapshot_backup": backup }),
    );
    let store = MatchStore::open(&file, opts());
    assert_eq!(store.len(), 0, "认不出的 journal 不能据以回滚");
    assert!(!match_clear_journal_path(&file).exists());
    assert!(backup.exists(), "恢复副本留给用户找回");
    let issue = store
        .issues()
        .into_iter()
        .find(|i| i.kind == StoreIssueKind::Corrupt)
        .expect("记 Corrupt issue");
    let kept = dir.path().join(issue.backup.expect("journal 改名留底"));
    assert!(fs::read_to_string(kept)
        .expect("留底")
        .contains("snapshot_backup"));
}

/// 认不出的 journal 改名留底失败时原件不动、本会话拒写（再清除一次会覆盖它）；
/// 下一次写入前重试，留底成功即放行。
#[cfg(windows)]
#[test]
fn clear_journal_that_cannot_be_moved_aside_blocks_writes_until_it_can() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let journal = match_clear_journal_path(&file);
    fs::write(&journal, "{ 半截").expect("写 journal");
    // FILE_SHARE_READ：读得到，改名不行
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&journal)
        .expect("占住 journal");
    let mut store = MatchStore::open(&file, opts());
    assert!(journal.exists(), "留底失败：原件不动");
    assert!(
        store
            .issues()
            .iter()
            .any(|i| i.kind == StoreIssueKind::Corrupt && i.backup.is_none()),
        "{:?}",
        store.issues()
    );
    store.recovery_retry_at = Some(std::time::Instant::now());
    assert!(matches!(
        store.append_unique(&rec_json(1)),
        Err(MatchStoreError::RecoveryPending(_))
    ));
    drop(held);
    store.recovery_retry_at = None;
    store.append_unique(&rec_json(1)).expect("留底成功后放行");
    assert!(!journal.exists());
    assert_eq!(store.len(), 1);
}

/// 认不出的 journal 开档时改名留底失败、写入前重试才成功：重试记下的那条 Corrupt（带留底文件名）在放行时
/// 的重开之后仍在。journal 已不在盘上，重开读盘读不回它；丢了它，状态页就指不出那份留底。
#[cfg(windows)]
#[test]
fn clear_journal_moved_aside_on_retry_keeps_its_corrupt_issue() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let journal = match_clear_journal_path(&file);
    fs::write(&journal, "{ 半截").expect("写 journal");
    // FILE_SHARE_READ：读得到，改名不行
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&journal)
        .expect("占住 journal");
    let mut store = MatchStore::open(&file, opts());
    assert!(store.clear_recovery_pending(), "夹具：开档时留底失败、拒写");
    drop(held);
    store.append_unique(&rec_json(1)).expect("重试留底后放行");
    assert!(!journal.exists());
    let issue = store
        .issues()
        .into_iter()
        .find(|i| i.kind == StoreIssueKind::Corrupt)
        .unwrap_or_else(|| panic!("重试时记的 Corrupt 丢了：{:?}", store.issues()));
    assert_eq!(issue.detail.as_deref(), Some("clear-journal"));
    let kept = dir.path().join(issue.backup.expect("带着留底文件名"));
    assert!(
        base_name(&kept).starts_with("matches.clear-journal.json.corrupt-"),
        "{kept:?}"
    );
    assert_eq!(fs::read_to_string(&kept).expect("留底"), "{ 半截");
}

#[test]
fn clear_all_refuses_when_unprotected() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let mut store = MatchStore::open(&file, opts());
    store.snapshot_unprotected = true;
    let err = store.clear_all().expect_err("必须拒绝");
    assert!(err.to_string().starts_with("match-store-unprotected"));
}

fn write_archive_lines(file: &Path, n: i64) {
    let mut body = String::new();
    for i in 0..n {
        let rec = sanitize_match_record(&rec_json(i + 1)).expect("清洗");
        body.push_str(&serde_json::to_string(&rec).expect("序列化"));
        body.push('\n');
    }
    fs::write(match_archive_path(file), body).expect("写归档");
}

/// 导出快照是独立的值——取完即可放锁，存储照常写入（落库 / 滚动归档），
/// 锁外拼出的全量与取快照那一刻的 `all_records(true)` 一致：之后追加的活动集记录与归档行都不进来。
#[test]
fn export_snapshot_resolves_without_the_store() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    fs::write(&file, "[]").expect("快照");
    write_archive_lines(&file, 3);
    let mut store = MatchStore::open(&file, opts());
    store.append_unique(&rec_json(10)).expect("写入");
    // 活动集与归档同键：以活动集为准，只出一条
    store.append_unique(&rec_json(2)).expect("写入");
    let keys = |recs: &[MatchRecord]| recs.iter().map(match_record_key).collect::<Vec<_>>();
    let expected = keys(&store.all_records(true));
    assert_eq!(
        expected.len(),
        4,
        "归档 3 条（其中 1 条被活动集顶替）+ 活动集 2 条"
    );
    let snapshot = store.export_snapshot(true);
    let csv_snapshot = store.export_snapshot(true);
    // 「导出进行中」：存储不被占着，照常落库、归档文件也在变
    store
        .append_unique(&rec_json(20))
        .expect("导出期间照常落库");
    append_match_archive(
        &match_archive_path(&file),
        &[sanitize_match_record(&rec_json(5)).expect("清洗")],
    )
    .expect("归档追加");
    let (records, error) = snapshot.into_records();
    assert!(error.is_none());
    assert_eq!(keys(&records), expected, "只含取快照那一刻的内容");
    let (csv_records, error) = csv_snapshot.into_csv_records();
    assert!(error.is_none());
    assert_eq!(
        super::super::csv::matches_to_csv(&csv_records, LocalTz::Fixed(480)),
        super::super::csv::matches_to_csv(&records, LocalTz::Fixed(480)),
        "CSV 投影也绑定取快照时的活动集和归档前缀"
    );
    // 不含归档：就是活动集快照
    let (active, error) = store.export_snapshot(false).into_records();
    assert!(error.is_none());
    assert_eq!(active.len(), 3);
    // 清除会原子替换归档路径；已开始的导出仍读取之前捕获的完整文件。
    let expected = keys(&store.all_records(true));
    let snapshot = store.export_snapshot(true);
    let csv_snapshot = store.export_snapshot(true);
    store.clear_all().expect("导出期间清除");
    let (records, error) = snapshot.into_records();
    assert!(error.is_none(), "{error:?}");
    assert_eq!(keys(&records), expected, "清除不能静默截掉正在导出的归档");
    let (csv_records, error) = csv_snapshot.into_csv_records();
    assert!(error.is_none());
    assert_eq!(
        super::super::csv::matches_to_csv(&csv_records, LocalTz::Fixed(480)),
        super::super::csv::matches_to_csv(&records, LocalTz::Fixed(480))
    );
}

#[test]
fn export_rejects_truncated_archive_in_full_and_csv_modes() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    fs::write(&file, "[]").expect("快照");
    write_archive_lines(&file, 3);
    let mut store = MatchStore::open(&file, opts());
    store.append_unique(&rec_json(10)).expect("活动记录");
    let full = store.export_snapshot(true);
    let csv = store.export_snapshot(true);
    let archive = match_archive_path(&file);
    let bytes = fs::read(&archive).expect("归档");
    let first_line = bytes.iter().position(|b| *b == b'\n').unwrap() + 1;
    fs::OpenOptions::new()
        .write(true)
        .open(archive)
        .unwrap()
        .set_len(first_line as u64)
        .expect("真实截断，仅剩第一条");
    for (rows, error) in [full.into_records(), csv.into_csv_records()] {
        assert_eq!(error.unwrap().kind(), std::io::ErrorKind::UnexpectedEof);
        assert_eq!(rows.len(), 1, "不能把可读的部分归档当完整导出");
        assert_eq!(rows[0].ts, 10, "出错时只返回活动快照");
    }
}

/// 归档读失败（杀软独占 / 权限抖动）不是「空归档」——旧实现按 0 条建索引并
/// **落盘**（size 为指纹），恢复可读后「归档 0 局」一直粘着；含归档的列表 / CSV 也静默缺归档。
#[cfg(unix)]
#[test]
fn unreadable_archive_is_not_indexed_cached_or_persisted() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    fs::write(&file, "[]").expect("快照");
    write_archive_lines(&file, 5);
    let archive = match_archive_path(&file);
    fs::set_permissions(&archive, fs::Permissions::from_mode(0o000)).expect("chmod");
    if fs::read(&archive).is_ok() {
        // root 跑测试时权限挡不住读，本用例无从复现
        fs::set_permissions(&archive, fs::Permissions::from_mode(0o644)).expect("chmod");
        return;
    }
    {
        let mut store = MatchStore::open(&file, opts());
        let _ = store.archived_count();
        let _ = store.all_records(true);
        assert!(
            !match_archive_index_path(&archive).exists(),
            "读失败时不得写索引"
        );
        assert!(
            store
                .issues()
                .iter()
                .any(|i| i.kind == StoreIssueKind::ReadError
                    && i.detail
                        .as_deref()
                        .is_some_and(|d| d.starts_with("archive"))),
            "读失败要记 issue：{:?}",
            store.issues()
        );
        // 同一会话里恢复可读：没有缓存空结果，下一次就读得到
        fs::set_permissions(&archive, fs::Permissions::from_mode(0o644)).expect("chmod");
        assert_eq!(store.archived_count(), 5, "读失败的空结果不得被缓存");
        assert!(
            store.issues().iter().all(|i| !i
                .detail
                .as_deref()
                .is_some_and(|d| d.starts_with("archive"))),
            "恢复后清掉归档读失败的 issue"
        );
    }
    let mut store = MatchStore::open(&file, opts());
    assert_eq!(store.archived_count(), 5);
    assert_eq!(store.all_records(true).len(), 5);
}

/// 归档里有一条 UTF-8 半行（追加中途被杀）只丢那一行，其余照常计数与列出。
#[test]
fn archive_with_torn_utf8_line_keeps_other_records() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    fs::write(&file, "[]").expect("快照");
    write_archive_lines(&file, 2);
    let archive = match_archive_path(&file);
    let mut bytes = fs::read(&archive).expect("读");
    let mut torn = rec_json(9);
    torn["oppName"] = json!("对手甲乙丙");
    let torn = serde_json::to_string(&torn).expect("序列化");
    let cut = torn.find("对手").expect("有中文") + 4;
    bytes.extend_from_slice(&torn.as_bytes()[..cut]);
    bytes.extend_from_slice(b"\r\n\n");
    // 坏行后的旧记录仍按原始字节位置回读；投影前先算完整身份键，
    // 同键最后一行胜出，分页 / 明细不能丢掉已从轻量缓存移除的大字段与英雄身份。
    let mut legacy = rec_json(3);
    legacy.as_object_mut().unwrap().remove("sourceKey");
    legacy["myPlayed"] = json!([{ "cardId": "CS2_029", "name": "火球术", "count": 2 }]);
    legacy["timeline"] =
        json!([{ "turn": 2, "side": "me", "cardId": "CS2_029", "name": "火球术" }]);
    legacy["myHero"] = json!("HERO_07");
    legacy["note"] = json!("较早版本");
    bytes.extend_from_slice(legacy.to_string().as_bytes());
    bytes.extend_from_slice(b"\r\n");
    legacy["note"] = json!("最后版本");
    bytes.extend_from_slice(legacy.to_string().as_bytes()); // 最后一行没有换行
    fs::write(&archive, &bytes).expect("写");
    let mut store = MatchStore::open(&file, opts());
    assert_eq!(store.archived_count(), 3);
    let page = store.view_page(50, None, true);
    assert_eq!(page.total, 3);
    assert_eq!(page_ts(&page), [1, 2, 3]);
    let records = store.page_records(&page, true);
    let full = &records[2];
    assert_eq!(full.note.as_deref(), Some("最后版本"));
    assert_eq!(full.my_played.as_ref().unwrap()[0].count, 2);
    assert_eq!(full.timeline.as_ref().unwrap()[0].name, "火球术");
    assert_eq!(full.my_hero.as_deref(), Some("HERO_07"));
    assert_eq!(
        store.find_record(&match_record_key(full), true).as_ref(),
        Some(full)
    );
    assert_eq!(store.all_records(true), records);
}

/// 英雄身份是具名字段：快照压缩 / WAL 重放照写；重放那份没认出英雄时，合并保留已有的。
/// 本构建不认识的键读入时丢掉，压缩后快照里不再有。
#[test]
fn match_heroes_survive_compaction_wal_and_replay_merge() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let mut first = rec_json(1);
    first["myHero"] = json!("HERO_01");
    first["futureField"] = json!(1);
    fs::write(&file, serde_json::to_string(&json!([first])).expect("json")).expect("写快照");
    let mut via_wal = rec_json(2);
    via_wal["oppHero"] = json!("HERO_02");
    fs::write(
        dir.path().join("matches.json.wal"),
        format!("\n{}\n", json!({ "op": "append", "rec": via_wal })),
    )
    .expect("写 WAL");
    let snapshot_field = |ts: i64, key: &str| -> Value {
        let rows: Value =
            serde_json::from_str(&fs::read_to_string(&file).expect("读快照")).expect("json");
        rows.as_array()
            .expect("数组")
            .iter()
            .find(|r| r["ts"] == json!(ts))
            .map_or(Value::Null, |r| r[key].clone())
    };
    for round in 0..3_i64 {
        let mut store = MatchStore::open(&file, opts());
        for i in 0..MAX_WAL_OPS as i64 {
            store
                .append_unique(&rec_json(10_000 + round * 1_000 + i))
                .expect("写入");
        }
        drop(store);
        assert_eq!(
            snapshot_field(1, "myHero"),
            json!("HERO_01"),
            "第 {round} 轮压缩后仍在"
        );
        assert_eq!(
            snapshot_field(2, "oppHero"),
            json!("HERO_02"),
            "WAL 重放进来的也在（第 {round} 轮）"
        );
        assert_eq!(
            snapshot_field(1, "futureField"),
            Value::Null,
            "第 {round} 轮"
        );
    }
    // 冷启动追赶重投同一局：重放那份没认出英雄，合并时照旧记录保留
    let mut store = MatchStore::open(&file, opts());
    let mut replay = rec_json(1);
    replay["oppName"] = json!("追赶补到的对手名");
    assert!(!store.append_unique(&replay).expect("重放"));
    drop(store);
    let store = MatchStore::open(&file, opts());
    let merged = store.list().into_iter().find(|r| r.ts == 1).expect("还在");
    assert_eq!(merged.opp_name.as_deref(), Some("追赶补到的对手名"));
    assert_eq!(merged.my_hero.as_deref(), Some("HERO_01"), "重放合并保留");
}

/// 滚动归档把挤出的记录连同英雄身份一起写进归档，含归档查询读得回。
#[test]
fn match_heroes_survive_rolling_archive() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let mut rows: Vec<Value> = (1..=MATCH_ACTIVE_RECORDS_MAX as i64 + 1)
        .map(rec_json)
        .collect();
    rows[0]["myHero"] = json!("keep");
    fs::write(&file, serde_json::to_string(&rows).expect("json")).expect("写快照");
    let mut store = MatchStore::open(&file, opts());
    assert_eq!(
        store.len(),
        MATCH_ACTIVE_RECORDS_MAX,
        "超出上限的一条进归档"
    );
    let archived = fs::read_to_string(match_archive_path(&file)).expect("读归档");
    assert!(archived.contains(r#""myHero":"keep""#), "{archived}");
    let all = store.all_records(true);
    let oldest = all.iter().find(|r| r.ts == 1).expect("在归档里");
    assert_eq!(oldest.my_hero.as_deref(), Some("keep"));
}

/// 同键整条重写（`WalOp::Append`）写出的那行带着英雄身份，关库重开仍在；重放那份没认出英雄时
/// 合并保留已有的，写出的那行同样带着。不经合并、直接落进 WAL 的同键整条缺英雄时，重放按整条替换，
/// 英雄随之没有。
#[test]
fn same_key_wal_rewrites_carry_heroes() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let wal = dir.path().join("matches.json.wal");
    let last_wal_heroes = || -> (Value, Value) {
        let text = fs::read_to_string(&wal).expect("读 WAL");
        let line = text
            .lines()
            .rfind(|l| !l.trim().is_empty())
            .expect("有一行");
        let row: Value = serde_json::from_str(line).expect("json");
        assert_eq!(row["op"], json!("append"));
        (row["rec"]["myHero"].clone(), row["rec"]["oppHero"].clone())
    };
    let heroes = (json!("HERO_01"), json!("HERO_02"));
    let mut first = rec_json(1);
    first["myHero"] = heroes.0.clone();
    first["oppHero"] = heroes.1.clone();
    {
        let mut store = MatchStore::open(&file, opts());
        assert!(store.append_unique(&first).expect("首次"));
        let mut with_heroes = first.clone();
        with_heroes["deckCode"] = json!("AAECAa0GAewHAoYIicMCAA==");
        assert!(!store.append_unique(&with_heroes).expect("同键带英雄"));
        assert_eq!(wal_line_count(dir.path()), 2);
        assert_eq!(last_wal_heroes(), heroes);
        let mut without = with_heroes.clone();
        let obj = without.as_object_mut().expect("对象");
        obj.remove("myHero");
        obj.remove("oppHero");
        without["oppName"] = json!("重放补到的对手名");
        assert!(!store.append_unique(&without).expect("同键不带英雄"));
        assert_eq!(wal_line_count(dir.path()), 3);
        assert_eq!(last_wal_heroes(), heroes, "合并结果整条写出，英雄随行");
    }
    let store = MatchStore::open(&file, opts());
    assert_eq!(store.len(), 1);
    let rec = &store.records()[0];
    assert_eq!(rec.opp_name.as_deref(), Some("重放补到的对手名"));
    assert_eq!(
        (rec.my_hero.as_deref(), rec.opp_hero.as_deref()),
        (Some("HERO_01"), Some("HERO_02"))
    );
    drop(store);

    let mut foreign = rec_json(1);
    foreign["oppName"] = json!("外来整条");
    let mut text = fs::read_to_string(&wal).expect("读 WAL");
    text.push_str(&format!(
        "\n{}\n",
        json!({ "op": "append", "rec": foreign })
    ));
    fs::write(&wal, text).expect("写 WAL");
    let store = MatchStore::open(&file, opts());
    assert_eq!(store.len(), 1);
    let rec = &store.records()[0];
    assert_eq!(rec.opp_name.as_deref(), Some("外来整条"));
    assert_eq!(
        (rec.my_hero.as_deref(), rec.opp_hero.as_deref()),
        (None, None),
        "WAL 重放按整条替换"
    );
}

/// 快照、WAL、归档里带本构建不认识的键的记录照常读入：不记问题、不拒写；
/// 之后压缩写出的快照与 WAL 里不再有这些键。归档只追加，原行不改写。
#[test]
fn records_with_unknown_keys_stay_writable_and_are_written_back_without_them() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let mut snap = rec_json(1);
    snap["myHero"] = json!("HERO_01");
    snap["futureField"] = json!({ "nested": [1, null] });
    fs::write(&file, serde_json::to_string(&json!([snap])).expect("json")).expect("写快照");
    let mut via_wal = rec_json(2);
    via_wal["futureField"] = json!(2);
    fs::write(
        dir.path().join("matches.json.wal"),
        format!(
            "\n{}\n",
            json!({ "op": "append", "futureOpField": true, "rec": via_wal })
        ),
    )
    .expect("写 WAL");
    let mut archived = rec_json(0);
    archived["oppHero"] = json!("HERO_09");
    archived["futureField"] = json!(3);
    fs::write(match_archive_path(&file), format!("{archived}\n")).expect("写归档");

    let mut store = MatchStore::open(&file, opts());
    assert!(store.issues().is_empty(), "{:?}", store.issues());
    assert_eq!(store.len(), 2);
    assert_eq!(store.archived_count(), 1);
    assert_eq!(
        store
            .find_record("source:m-0", true)
            .and_then(|r| r.opp_hero),
        Some("HERO_09".into())
    );
    assert!(store.set_note("source:m-1", "读入后改备注").expect("可写"));
    store.append_unique(&rec_json(3)).expect("可写");
    for i in 0..MAX_WAL_OPS as i64 {
        store.append_unique(&rec_json(100 + i)).expect("写入");
    }
    assert!(store.issues().is_empty(), "{:?}", store.issues());
    drop(store);
    let snapshot = fs::read_to_string(&file).expect("读快照");
    let wal = fs::read_to_string(dir.path().join("matches.json.wal")).expect("读 WAL");
    for text in [&snapshot, &wal] {
        assert!(!text.contains("futureField"), "{text}");
        assert!(!text.contains("futureOpField"), "{text}");
    }
    let store = MatchStore::open(&file, opts());
    let first = store.list().into_iter().find(|r| r.ts == 1).expect("还在");
    assert_eq!(first.note.as_deref(), Some("读入后改备注"));
    assert_eq!(first.my_hero.as_deref(), Some("HERO_01"));
    assert!(store.list().iter().any(|r| r.ts == 2));
}

/// 「归档已写、Trim WAL 未写」崩溃之后，下次启动同一批再裁剪一次——旧实现再追加一份，
/// 归档里同一局两行、「已归档 N 局」偏大。现在开档裁剪前核对归档，已在的不再追加。
#[test]
fn lost_trim_does_not_archive_the_same_batch_twice() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let rows: Vec<Value> = (1..=MATCH_ACTIVE_RECORDS_MAX as i64 + 1)
        .map(rec_json)
        .collect();
    fs::write(&file, serde_json::to_string(&rows).expect("json")).expect("写快照");
    // 崩溃前那一次滚动：最旧的 m-1 已写进归档，trim 记录没写下
    append_match_archive(
        &match_archive_path(&file),
        &[sanitize_match_record(&rows[0]).expect("清洗")],
    )
    .expect("归档");
    let mut store = MatchStore::open(&file, opts());
    assert_eq!(store.len(), MATCH_ACTIVE_RECORDS_MAX);
    let archived = fs::read_to_string(match_archive_path(&file)).expect("读归档");
    assert_eq!(
        archived.lines().filter(|l| !l.trim().is_empty()).count(),
        1,
        "同一局不追加第二份"
    );
    assert_eq!(store.archived_count(), 1);
    assert_eq!(store.all_records(true).len(), MATCH_ACTIVE_RECORDS_MAX + 1);

    // 同键补录后再次滚动：原归档只有旧内容，不能把新笔记 / 明细当重复丢掉。
    // 补正后的时刻更早，仍按文件中的最后版本取值，不能按 ts 选旧版本。
    let mut corrected = rows[0].clone();
    corrected["ts"] = json!(0);
    corrected["note"] = json!("补录后的复盘");
    corrected["myHero"] = json!("HERO_09");
    corrected["oppPlayed"] = json!([{ "cardId": "CS2_029", "name": "Fireball", "count": 1 }]);
    store.append_unique(&corrected).expect("补录归档旧局");
    store.append_unique(&corrected).expect("相同补录再次重试");
    let expected = sanitize_match_record(&corrected).expect("清洗补录");
    assert_eq!(
        store.find_record("source:m-1", true),
        Some(expected.clone())
    );
    assert_eq!(store.archived_count(), 1, "更新同键记录不增加归档局数");
    let archived = fs::read_to_string(match_archive_path(&file)).expect("读归档");
    assert_eq!(
        archived
            .lines()
            .filter(|line| !line.trim().is_empty())
            .count(),
        2,
        "内容改变追加一次，同内容重试不重复"
    );
    let (exported, error) = store.export_snapshot(true).into_records();
    assert!(error.is_none());
    assert_eq!(
        exported
            .iter()
            .find(|row| row.source_key.as_deref() == Some("m-1")),
        Some(&expected)
    );
    drop(store);
    let mut reopened = MatchStore::open(&file, opts());
    reopened
        .append_unique(&corrected)
        .expect("尚未查询归档时重试旧局");
    assert_eq!(reopened.find_record("source:m-1", true), Some(expected));
    assert_eq!(reopened.archived_count(), 1);
}

/// 索引与「含归档」的范围同口径去重——不含归档的总数 + 已归档 == 含归档的总数；盘上聚合只描述
/// 归档。之后开档直接复用（不为局数解析 JSONL），活动集变了只扣重叠；坏查询缓存、时区口径改变都重建。
#[test]
fn archive_index_is_reused_and_subtracts_the_current_active_set() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    fs::write(
        &file,
        serde_json::to_string(&json!([rec_json(5)])).expect("json"),
    )
    .expect("写快照");
    let archive = match_archive_path(&file);
    let line = |ts: i64| {
        serde_json::to_string(&sanitize_match_record(&rec_json(ts)).expect("清洗")).expect("json")
    };
    fs::write(&archive, format!("{}\n{}\n{}\n", line(1), line(1), line(5))).expect("写归档");
    let mut store = MatchStore::open(&file, opts());
    assert_eq!(
        store.archived_count(),
        1,
        "m-1 两行算一局、m-5 在活动集里不算"
    );
    let active_only = store.view_page(50, None, false);
    let with_archive = store.view_page(50, None, true);
    assert_eq!(
        active_only.total + active_only.archived.expect("archived"),
        with_archive.total
    );
    let on_disk: Value = serde_json::from_str(
        &fs::read_to_string(match_archive_index_path(&archive)).expect("读索引"),
    )
    .expect("json");
    assert_eq!(on_disk["total"], json!(2), "盘上聚合独立于活动集");
    assert_eq!(on_disk[ARCHIVE_INDEX_ONLY_FLAG], json!(true));

    drop(store);
    let mut store = MatchStore::open(&file, opts());
    assert!(store.archive_cache.is_none());
    assert_eq!(store.archived_count(), 1);
    assert!(
        store.archive_cache.is_none(),
        "活动键和时区未变，重开首页不能为归档局数解析 JSONL"
    );
    let index_file = match_archive_index_path(&archive);
    let cached_query = fs::read(&index_file).expect("读查询索引");
    assert!(store
        .set_note("source:m-5", "更改笔记不改变去重键")
        .expect("笔记"));
    assert_eq!(store.archived_count(), 1);
    assert!(store.archive_cache.is_none());
    assert_eq!(fs::read(&index_file).expect("读查询索引"), cached_query);

    // 归档正文和字节数未变，唯一的归档局重新进入活动集；查询必须立即扣掉旧归档值。
    // 活动版本月份与胜负都变了，不能拿它自己的桶去扣归档。
    let mut replay = rec_json(1);
    replay["ts"] = json!(1_700_000_000_000_i64);
    replay["result"] = json!("LOST");
    store.append_unique(&replay).expect("旧局补录回活动集");
    assert_eq!(store.archived_count(), 0);
    assert!(
        store.archive_cache.is_some(),
        "活动集合改变后只初始化一次成员缓存"
    );
    assert!(store.archive_months().is_empty());
    assert_eq!(
        store.view_page(50, None, false).total,
        store.view_page(50, None, true).total
    );
    drop(store);
    let mut reopened = MatchStore::open(&file, opts());
    assert_eq!(reopened.archived_count(), 0, "重开后也按当前活动集扣重叠");
    assert!(reopened.archive_months().is_empty());
    assert!(reopened.archive_cache.is_none(), "新活动签名也已持久化");
    // 查询加速件也沿用既有索引版本 / 非负计数校验；坏缓存不能直接显示错误局数。
    for (field, invalid) in [("v", 99), ("total", -1)] {
        let mut cached: Value = serde_json::from_slice(&fs::read(&index_file).unwrap()).unwrap();
        cached["activeQuery"]["index"][field] = json!(invalid);
        fs::write(&index_file, cached.to_string()).unwrap();
        reopened = MatchStore::open(&file, opts());
        assert_eq!(reopened.archived_count(), 0);
        assert!(reopened.archive_cache.is_some(), "坏查询缓存需重建");
    }
    reopened.tz = LocalTz::Fixed(480);
    assert_eq!(reopened.archived_count(), 0);
    assert!(
        reopened.archive_cache.is_some(),
        "时区口径改变不能复用旧聚合"
    );
}

/// 盘上索引缺口径标记 `archiveOnly`（逐行计数、`months` 含战棋、扣过当时活动集的旧口径，日历对得上也一样）
/// 一律当缺失、从归档重建：同键算一局、战棋只进 `total` 不进 `months`、活动集里有的查询时
/// 再扣。写回的索引只描述归档，下次开档直接复用。
#[test]
fn archive_index_without_archive_only_marker_is_rebuilt() {
    for stale in [
        json!({}),
        json!({ "dedup": true }),
        json!({ "dedup": true, "monthsNonBg": true }),
    ] {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("matches.json");
        fs::write(
            &file,
            serde_json::to_string(&json!([rec_json(5)])).expect("json"),
        )
        .expect("写快照");
        let archive = match_archive_path(&file);
        let line = |v: Value| {
            serde_json::to_string(&sanitize_match_record(&v).expect("清洗")).expect("json")
        };
        // 归档：天梯 m-1（两行，同键算一局）、m-5（活动集里也有，不算）、单人战棋、Duo 战棋
        let body = [
            line(rec_json(1)),
            line(rec_json(1)),
            line(rec_json(5)),
            line(bg_json(2, "GT_BATTLEGROUNDS", "TB_BaconShop_HERO_01", 3)),
            line(bg_json(
                3,
                "GT_BATTLEGROUNDS_DUO",
                "TB_BaconShop_HERO_02",
                1,
            )),
        ]
        .join("\n")
            + "\n";
        fs::write(&archive, body).expect("写归档");
        let size = fs::metadata(&archive).expect("stat").len();
        let month = match_month_key(1, LocalTz::Fixed(0));
        let index_file = match_archive_index_path(&archive);
        let mut store = MatchStore::open(&file, opts());
        // 旧口径：逐行计数 5 局，两局战棋（存的都是 WON）也算成了胜
        let mut old = json!({
            "v": 1,
            "size": size,
            "total": 5,
            "months": { month.as_str(): { "w": 5, "l": 0, "tied": 0, "total": 5 } },
            "calendar": store.archive_calendar(),
        });
        let flags = stale.as_object().expect("对象").clone();
        old.as_object_mut().expect("对象").extend(flags);
        fs::write(&index_file, old.to_string()).expect("写旧索引");

        assert_eq!(
            store.archived_count(),
            3,
            "{stale}：战棋照算；m-1 两行算一局、m-5 在活动集里不算"
        );
        let months = store.archive_months();
        assert_eq!(
            months.get(&month),
            Some(&MatchSummaryBucket {
                w: 1,
                l: 0,
                tied: 0,
                total: 1
            }),
            "{stale}：只剩天梯 m-1：{months:?}"
        );
        assert_eq!(months.len(), 1);
        let active_only = store.view_page(50, None, false);
        assert_eq!(
            active_only.total + active_only.archived.expect("archived"),
            store.view_page(50, None, true).total
        );

        // 重建后的盘上索引只描述归档：包含查询时被活动集遮住的 m-5。
        let text = fs::read_to_string(&index_file).expect("读索引");
        let on_disk: Value = serde_json::from_str(&text).expect("json");
        assert_eq!(on_disk[ARCHIVE_INDEX_ONLY_FLAG], json!(true));
        assert!(on_disk.get("dedup").is_none() && on_disk.get("monthsNonBg").is_none());
        assert_eq!(on_disk["total"], json!(4));
        assert_eq!(
            super::super::archive::decode_archive_index(&text),
            store
                .archive_index_cache
                .as_ref()
                .map(|cached| cached.index.clone())
        );

        // 下次开档复用重建的聚合：增添哨兵月份，仍须读到；成员缓存初始化不重算已有聚合。
        let mut tagged = on_disk;
        tagged["months"]["1999-01"] = json!({ "w": 9, "l": 9, "tied": 0, "total": 18 });
        tagged
            .as_object_mut()
            .expect("object")
            .remove("activeQuery");
        fs::write(&index_file, tagged.to_string()).expect("写哨兵");
        drop(store);
        let mut reopened = MatchStore::open(&file, opts());
        assert_eq!(reopened.archived_count(), 3);
        assert!(
            reopened.archive_months().contains_key("1999-01"),
            "重建后的归档聚合直接复用"
        );
    }
}

/// 记录已写进 WAL 与内存之后，同一次调用里的快照压缩失败（磁盘将满：几 KB 的 WAL 行
/// 写得进、十几 MB 的快照写不进）不再让 `append` 返回 `Err`——旧实现宿主把已落库的局放进重试队列、
/// 跳过侧车补录，之后每一局都再整份序列化 + 失败写一遍。现在记 `PersistFailed`，退避 100 次写操作再试。
#[test]
fn compact_failure_does_not_fail_the_append() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let wal = dir.path().join("matches.json.wal");
    let mut store = MatchStore::open(&file, opts());
    fs::create_dir_all(file.join("x")).expect("占位目录：快照的原子改名必失败");
    for i in 1..=150 {
        store
            .append_unique(&rec_json(i))
            .expect("记录已在 WAL 里，压缩失败不算写失败");
    }
    assert_eq!(store.len(), 150);
    let issue = store
        .issues()
        .into_iter()
        .find(|i| i.kind == StoreIssueKind::PersistFailed)
        .expect("记 issue");
    assert_eq!(issue.detail.as_deref(), Some(COMPACT_DETAIL), "{issue:?}");
    assert!(
        issue.error.is_some(),
        "压缩失败的系统原因随 issue 带上：{issue:?}"
    );
    let checkpoints = |text: &str| {
        text.lines()
            .filter(|l| l.contains("\"checkpoint\""))
            .count()
    };
    assert_eq!(
        checkpoints(&fs::read_to_string(&wal).expect("读 WAL")),
        1,
        "失败后退避，不每一局都重压"
    );
    // 空间腾出：退避期满的那一次压缩成功，issue 清掉
    fs::remove_dir_all(&file).expect("解除占位");
    for i in 151..=200 {
        store.append_unique(&rec_json(i)).expect("写入");
    }
    assert!(
        store
            .issues()
            .iter()
            .all(|i| i.kind != StoreIssueKind::PersistFailed),
        "{:?}",
        store.issues()
    );
    assert_eq!(
        fs::read_to_string(&wal).expect("读 WAL"),
        "",
        "压缩成功清空 WAL"
    );
    drop(store);
    assert_eq!(MatchStore::open(&file, opts()).len(), 200);
}

#[test]
fn invalid_record_is_a_permanent_failure() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut store = MatchStore::open(&dir.path().join("matches.json"), opts());
    let err = store
        .append_unique(&json!({ "ts": "x" }))
        .expect_err("必须拒绝");
    assert_eq!(err.to_string(), "invalid match record");
}

/// `summary_reply` 的逐局序列与摘要同一个范围、同一个筛选——「含归档」时连归档一起
/// 按时间排，「结果」筛选照样生效（与渲染层旧的 `filteredMatches` 同口径）；摘要本体不带派生字段。
#[test]
fn summary_reply_series_follow_scope_and_filter() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let ranked = |ts: i64, stars: i64, result: &str| {
        let mut v = rec_json(ts);
        v["result"] = json!(result);
        v["rank"] = json!({ "league": 5, "stars": stars, "starScale": 50 });
        v
    };
    let line =
        |v: &Value| serde_json::to_string(&sanitize_match_record(v).expect("清洗")).expect("json");
    fs::write(
        &file,
        serde_json::to_string(&json!([ranked(30, 30, "WON")])).expect("json"),
    )
    .expect("写快照");
    fs::write(
        match_archive_path(&file),
        format!(
            "{}\n{}\n",
            line(&ranked(10, 10, "WON")),
            line(&ranked(20, 20, "LOST"))
        ),
    )
    .expect("写归档");
    let mut store = MatchStore::open(&file, opts());
    let scores = |s: &MatchSummary| -> Vec<i64> {
        s.rank_series
            .as_ref()
            .map(|r| r.points.iter().map(|p| p.score).collect())
            .unwrap_or_default()
    };
    assert_eq!(scores(&store.summary_reply(None, false)), [30]);
    assert_eq!(
        scores(&store.summary_reply(None, true)),
        [10, 20, 30],
        "含归档：连归档一起按时间排"
    );
    let lost = MatchFilter {
        result: Some("LOST".to_string()),
        ..MatchFilter::default()
    };
    assert_eq!(scores(&store.summary_reply(Some(&lost), true)), [20]);
    // 段位筛选使用同一全范围口径，不能只过滤当前页或复用别的段位摘要。
    for (tier, expected) in [("bronze", 10), ("silver", 20), ("gold", 30)] {
        let filter = MatchFilter {
            rank_tier: Some(tier.into()),
            ..Default::default()
        };
        assert_eq!(
            scores(&store.summary_reply(Some(&filter), true)),
            [expected]
        );
        let page = store.view_page(1, Some(&filter), true);
        assert_eq!(page.total, 1);
        assert_eq!(page.records[0].ts, expected);
        let matrix = store.archetype_matrix(Some(&filter), true, &|_| None);
        assert_eq!(matrix.total, 1);
    }
    let archived_rank = MatchFilter {
        rank_tier: Some("bronze".into()),
        ..Default::default()
    };
    assert_eq!(store.view_page(1, Some(&archived_rank), false).total, 0);
    let body = store.summary(None, true);
    assert!(
        body.rank_series.is_none() && body.share_card.is_none(),
        "摘要本体（金标口径）不带派生字段"
    );
}

/// `summary_reply` 回包按「数据代次 + 范围 + 筛选」缓存。同一修订内重复取
/// 不再派生（命中与清空两级缓存后的现算逐字段相同）；范围 / 筛选不同各算各的；落库 / 改笔记 / 清除让缓存
/// 与摘要本体一起作废，回包立刻反映新数据；摘要本体不被回包的派生字段污染。
#[test]
fn summary_reply_is_cached_per_revision_scope_and_filter() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let ranked = |ts: i64, stars: i64, result: &str| {
        let mut v = rec_json(ts);
        v["result"] = json!(result);
        v["rank"] = json!({ "league": 5, "stars": stars, "starScale": 50 });
        v
    };
    let line =
        |v: &Value| serde_json::to_string(&sanitize_match_record(v).expect("清洗")).expect("json");
    fs::write(
        &file,
        serde_json::to_string(&json!([ranked(20, 20, "LOST"), ranked(30, 30, "WON")]))
            .expect("json"),
    )
    .expect("写快照");
    fs::write(
        match_archive_path(&file),
        format!("{}\n", line(&ranked(10, 10, "WON"))),
    )
    .expect("写归档");
    let mut store = MatchStore::open(&file, opts());
    let scores = |s: &MatchSummary| -> Vec<i64> {
        s.rank_series
            .as_ref()
            .map(|r| r.points.iter().map(|p| p.score).collect())
            .unwrap_or_default()
    };
    // 清空两级缓存后现算一份（无缓存口径），用来对拍
    let uncached = |store: &mut MatchStore, filter: Option<&MatchFilter>, all: bool| {
        store.summary_cache.clear();
        store.summary_reply_cache.clear();
        store.summary_reply(filter, all)
    };

    let first = store.summary_reply(None, true);
    assert_eq!(store.summary_reply_builds, 1);
    assert_eq!(scores(&first), [10, 20, 30]);
    assert_eq!(store.summary_reply(None, true), first);
    assert_eq!(
        store.summary_reply_builds, 1,
        "同一修订、同一范围与筛选：命中缓存"
    );
    assert_eq!(
        store.summary(None, true).rank_series,
        None,
        "摘要本体不被回包的派生字段污染"
    );

    // 范围不同、筛选不同：各算各的，各自命中
    let active = store.summary_reply(None, false);
    assert_eq!(scores(&active), [20, 30]);
    let lost = MatchFilter {
        result: Some("LOST".to_string()),
        ..MatchFilter::default()
    };
    let lost_reply = store.summary_reply(Some(&lost), true);
    assert_eq!(scores(&lost_reply), [20]);
    assert_eq!(store.summary_reply_builds, 3);
    assert_eq!(store.summary_reply(None, false), active);
    assert_eq!(store.summary_reply(Some(&lost), true), lost_reply);
    assert_eq!(store.summary_reply_builds, 3, "两组都命中");
    assert_eq!(
        store.summary_reply(Some(&MatchFilter::default()), true),
        first,
        "空筛选与缺省同结果"
    );

    // 命中 = 无缓存现算（逐字段）
    assert_eq!(uncached(&mut store, None, true), first);
    assert_eq!(uncached(&mut store, Some(&lost), true), lost_reply);
    assert_eq!(uncached(&mut store, None, false), active);

    // 落库一局：缓存作废，回包含新局；作废后的结果仍与无缓存现算一致
    let builds = store.summary_reply_builds;
    store.append_unique(&ranked(40, 40, "WON")).expect("落库");
    let after = store.summary_reply(None, true);
    assert_eq!(store.summary_reply_builds, builds + 1, "落库后重新派生");
    assert_eq!(scores(&after), [10, 20, 30, 40]);
    assert_eq!(after.total, first.total + 1);
    assert_eq!(
        store.summary_reply(None, false).total,
        active.total + 1,
        "另一范围的旧回包也已作废"
    );
    assert_eq!(uncached(&mut store, None, true), after);

    // 改笔记：同样作废（笔记筛选立刻命中）
    let key = match_record_key(&store.list()[0]);
    assert!(store.set_note(&key, "复盘").expect("写笔记"));
    let noted = MatchFilter {
        note: Some("复盘".to_string()),
        ..MatchFilter::default()
    };
    let noted_reply = store.summary_reply(Some(&noted), true);
    assert_eq!(noted_reply.total, 1, "{noted_reply:?}");
    assert_eq!(uncached(&mut store, Some(&noted), true), noted_reply);

    // 清除全部战绩：回包回到空
    let cached_before_clear = store.summary_reply(None, false);
    assert!(cached_before_clear.total > 0);
    store.clear_all().expect("清除");
    let cleared = store.summary_reply(None, false);
    assert_eq!(cleared.total, 0, "{cleared:?}");
    assert_eq!(scores(&cleared), Vec::<i64>::new());
}

/// 回包缓存有上限（每份带逐局序列），超出时按插入序淘汰最早的一份。
#[test]
fn summary_reply_cache_is_bounded() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut store = MatchStore::open(&dir.path().join("matches.json"), opts());
    store.append_unique(&rec_json(1)).expect("落库");
    for i in 0..SUMMARY_REPLY_CACHE_MAX + 3 {
        let filter = MatchFilter {
            opp_name: Some(format!("对手{i}")),
            ..MatchFilter::default()
        };
        let _ = store.summary_reply(Some(&filter), false);
    }
    assert_eq!(store.summary_reply_cache.len(), SUMMARY_REPLY_CACHE_MAX);
    let builds = store.summary_reply_builds;
    let oldest = MatchFilter {
        opp_name: Some("对手0".to_string()),
        ..MatchFilter::default()
    };
    let _ = store.summary_reply(Some(&oldest), false);
    assert_eq!(store.summary_reply_builds, builds + 1, "最早的一份已被淘汰");
}

/// `dedup` / `monthsNonBg` 两个一次性重建标记退役——带 `archiveOnly` 与当前日历的盘上索引
/// 直接复用，不因缺这两个键整份重读归档；写出的索引也不再带它们。
#[test]
fn archive_index_without_retired_markers_is_reused() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    fs::write(&file, "[]").expect("快照");
    write_archive_lines(&file, 3);
    let index_file = match_archive_index_path(&match_archive_path(&file));
    assert_eq!(MatchStore::open(&file, opts()).archived_count(), 3);
    let mut cached: Value =
        serde_json::from_slice(&fs::read(&index_file).expect("索引")).expect("json");
    assert_eq!(cached[ARCHIVE_INDEX_ONLY_FLAG], json!(true));
    let obj = cached.as_object_mut().expect("对象");
    assert!(
        obj.remove("dedup").is_none() && obj.remove("monthsNonBg").is_none(),
        "不再写退役标记：{obj:?}"
    );
    // 复用探针：重建的话是 3
    cached["activeQuery"]["index"]["total"] = json!(42);
    fs::write(&index_file, cached.to_string()).expect("写回");
    let mut store = MatchStore::open(&file, opts());
    assert_eq!(store.archived_count(), 42, "沿用盘上索引");
    assert!(store.archive_cache.is_none(), "没有为它重读归档");
}

/// 带 `sourceKey` 的记录不再顶替 ±30 s 内无 `sourceKey` 的旧记录（「同局升级」），
/// 另记一条；旧记录与它的笔记原样保留。写入与 WAL 重放同口径。
#[test]
fn sourced_record_no_longer_replaces_a_keyless_one() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let mut keyless = rec_json(1_000_000);
    keyless.as_object_mut().expect("对象").remove("sourceKey");
    keyless["note"] = json!("旧笔记");
    let sourced = rec_json(1_010_000);
    {
        let mut store = MatchStore::open(&file, opts());
        store.append_unique(&keyless).expect("旧记录");
        assert!(store.append_unique(&sourced).expect("落库"), "是新记录");
        assert_eq!(store.len(), 2);
    }
    let store = MatchStore::open(&file, opts());
    assert_eq!(store.len(), 2, "重放不顶替");
    assert_eq!(store.records[0].source_key, None);
    assert_eq!(store.records[0].note.as_deref(), Some("旧笔记"));
    assert_eq!(store.records[1].source_key.as_deref(), Some("m-1010000"));
    assert_eq!(store.records[1].note, None, "不继承旧记录的笔记");
}

/// watcher 提供会话目录键，实时对局落库时带 `sourceKey`（hm-core 开局时由会话键 +
/// CREATE_GAME 时刻生成），所以删掉「同局升级」只影响旧构建留下的无键记录。
#[test]
fn live_tracker_records_always_carry_a_source_key() {
    use hm_core::log::power::PowerLogParser;
    use hm_core::log::tail::{split_catchup_log_lines, MAX_CATCHUP_LINE_CHARS};
    use hm_core::tracker::Tracker;
    use std::sync::Mutex;
    let input = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/golden/power/real-arena-underground-2026-09-10/input.log");
    let text = fs::read_to_string(&input).expect("读真实 Power.log 夹具");
    let sink: Arc<Mutex<Vec<MatchRecord>>> = Arc::default();
    let out = Arc::clone(&sink);
    let mut tracker = Tracker::new(Box::new(hm_core::test_support::NullCardsDb::default()))
        .with_on_match(Box::new(move |rec, _| out.lock().expect("锁").push(rec)));
    tracker.reset_session("Logs/Hearthstone_2026_09_10_21_35_00");
    let mut parser = PowerLogParser::new();
    for chunk in split_catchup_log_lines(&text, MAX_CATCHUP_LINE_CHARS).chunks(500) {
        let mut events = Vec::new();
        for line in chunk {
            parser.handle_line_into(line, &mut events);
        }
        tracker.feed_power_events(&events, false, false);
    }
    let records = sink.lock().expect("锁").clone();
    assert!(!records.is_empty(), "夹具里有一局");
    assert!(
        records
            .iter()
            .all(|r| r.source_key.as_deref().is_some_and(|k| !k.is_empty())),
        "{records:?}"
    );
}

/// 范围下标的不变量（归档下标只在归档缓存在时出现）破了就按同一句话 panic；
/// 不再静默换成活动集第 0 条、空记录或「不命中」。
#[test]
fn slot_accessors_panic_on_a_broken_scope_invariant() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    fs::write(&file, "[]").expect("快照");
    write_archive_lines(&file, 2);
    let mut store = MatchStore::open(&file, opts());
    store.append_unique(&rec_json(10)).expect("活动集");
    let archived = store
        .scope(true)
        .into_iter()
        .find(|slot| matches!(slot, Slot::Archived(_)))
        .expect("有归档行");
    store.archive_cache = None;
    type Probe = fn(&MatchStore, Slot);
    let probes: [(&str, Probe); 4] = [
        ("slot_key", |s, slot| {
            let _ = s.slot_key(slot);
        }),
        ("slot_record", |s, slot| {
            let _ = s.slot_record(slot);
        }),
        ("slot_matches_key", |s, slot| {
            let _ = s.slot_matches_key(slot, "source:m-1", &[]);
        }),
        ("materialize", |s, slot| {
            let _ = s.materialize(&[slot]);
        }),
    ];
    for (name, probe) in probes {
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            probe(&store, archived);
        }));
        let payload = caught.expect_err(name);
        let message = payload
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_default();
        assert!(message.contains("scope 保有归档缓存"), "{name}：{message}");
    }
}

/// 归档 stat 失败（权限 / 占用 / 路径非法）是读失败而不是「没有归档」：记归档读失败的 issue，
/// 沿用最后已知的索引，不把「已归档 N 局」清零。
#[test]
fn archive_stat_failure_is_a_read_error_not_an_empty_archive() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    fs::write(&file, "[]").expect("快照");
    write_archive_lines(&file, 3);
    let mut store = MatchStore::open(&file, opts());
    assert_eq!(store.archived_count(), 3);
    store.archive_file = if cfg!(windows) {
        dir.path().join("bad?name.archive.jsonl")
    } else {
        let plain = dir.path().join("plain-file");
        fs::write(&plain, b"x").expect("普通文件");
        plain.join("matches.archive.jsonl")
    };
    let stat = fs::metadata(&store.archive_file).expect_err("夹具：stat 必失败");
    assert!(!is_not_found_error(&stat), "夹具：不是「不存在」：{stat:?}");
    assert_eq!(store.archived_count(), 3, "沿用最后已知的索引");
    let _ = store.view_page(50, None, true);
    assert!(
        store
            .issues()
            .iter()
            .any(|i| i.kind == StoreIssueKind::ReadError
                && i.detail.as_deref() == Some("archive")
                && i.error.is_some()),
        "{:?}",
        store.issues()
    );
}
