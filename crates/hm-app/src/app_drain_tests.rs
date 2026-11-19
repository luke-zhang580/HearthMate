//! [`crate::drain::deliver_drain`] 的接线测试。
//!
//! 全部走真 `Stores`（临时 userData），不起 Tauri：`deliver_drain` 本来就是
//! 「无 `Ctx`、无 `AppHandle`」的那一半。

use crate::drain::deliver_drain;
use crate::engine::EngineDrain;
use crate::stores::test_stores;
use hm_contract::types::{MatchRecord, MemReaderVM};

fn now_ms() -> i64 {
    hm_data::clock::system_now_ms()
}

fn record(ts: i64, game_type: &str) -> MatchRecord {
    MatchRecord {
        ts,
        source_key: Some(format!("test:{game_type}:{ts}")),
        game_type: Some(game_type.to_string()),
        format_type: Some("FT_STANDARD".to_string()),
        my_class: Some("MAGE".to_string()),
        opp_class: Some("DRUID".to_string()),
        result: "WON".to_string(),
        turns: 8,
        duration_sec: 300,
        ..MatchRecord::default()
    }
}

#[test]
fn collection_sync_uses_live_save_and_exit_and_preserves_local_metadata() {
    use hm_core::log::tail::{LineBatch, LogKind};
    use hm_data::decklib::DeckPatch;

    let session = tempfile::tempdir().expect("游戏日志目录");
    let user_data = tempfile::tempdir().expect("本地卡组库目录");
    let stores = test_stores(user_data.path());
    let mut engine = crate::test_support::test_engine();
    engine.reset_session(
        &session.path().to_string_lossy(),
        now_ms(),
        hm_core::log::arena::SessionAnchor::default(),
    );
    let decks =
        include_str!("../../../docs/acceptance/wave-b-2026-10-14/hs/Decks.log.redacted.log");
    let batch = |kind, text: &str| LineBatch {
        kind,
        lines: text.lines().map(str::to_owned).collect(),
    };
    let enter = || {
        batch(
            LogKind::Loading,
            "D 20:21:00.0000000 LoadingScreen.OnSceneLoaded() - prevMode=HUB currMode=COLLECTIONMANAGER",
        )
    };
    let leave = || {
        batch(
            LogKind::Loading,
            "D 20:21:10.0000000 LoadingScreen.OnSceneLoaded() - prevMode=COLLECTIONMANAGER currMode=HUB",
        )
    };
    let original_code = decks
        .lines()
        .nth(5)
        .unwrap()
        .split_whitespace()
        .last()
        .unwrap();
    let updated_code = decks
        .lines()
        .nth(8)
        .unwrap()
        .split_whitespace()
        .last()
        .unwrap();
    let save = |name: &str, code: &str| {
        batch(
            LogKind::Decks,
            &format!(
                "I 20:21:05.0000000 Finished Editing Deck:\nI 20:21:05.0000000 ### {name}\nI 20:21:05.0000000 # Deck ID: 9485180996\nI 20:21:05.0000000 {code}"
            ),
        )
    };
    engine.feed_batches(
        &[
            batch(LogKind::Decks, decks),
            enter(),
            save("旧名称", original_code),
            leave(),
        ],
        false,
    );
    let _ = deliver_drain(&stores, &engine.drain());
    assert!(
        stores.with_deck_lib(|lib| lib.is_empty()),
        "历史回放不写卡组库"
    );

    engine.feed_batches(&[enter(), save("已保存", original_code)], true);
    assert!(deliver_drain(&stores, &engine.drain()));
    let saved = stores.with_deck_lib(|lib| lib.list());
    assert_eq!(saved.len(), 1, "保存时只同步所保存的套牌");
    assert_eq!(saved[0].name, "已保存");
    stores.with_deck_lib_mut(|lib| {
        lib.update(
            &saved[0].id,
            &DeckPatch {
                tags: Some(vec!["练习".into()]),
                notes: Some("本地备注".into()),
                ..DeckPatch::default()
            },
        )
        .expect("保存本地标签与备注");
    });
    engine.feed_batches(&[save("已改名", updated_code)], true);
    assert!(deliver_drain(&stores, &engine.drain()));

    std::fs::write(
        session.path().join("Net.log"),
        "D 20:21:08.0000000 Network.DeleteDeck 9492790348\r\n",
    )
    .expect("写入真实格式的删除日志");
    engine.feed_batches(&[leave()], true);
    assert!(deliver_drain(&stores, &engine.drain()));
    engine.feed_batches(&[enter(), leave()], true);
    assert!(
        !deliver_drain(&stores, &engine.drain()),
        "再次离场同步应为空操作"
    );

    drop(stores);
    let reopened = test_stores(user_data.path());
    let decks = reopened.with_deck_lib(|lib| lib.list());
    assert_eq!(decks.len(), 2, "只保存仍可用的两套收藏卡组");
    let updated = decks.iter().find(|deck| deck.id == saved[0].id).unwrap();
    assert_eq!(updated.name, "已改名");
    assert_eq!(updated.code, updated_code);
    assert_eq!(updated.tags, ["练习"]);
    assert_eq!(updated.notes, "本地备注");
    assert_eq!(updated.created_at, saved[0].created_at);
    assert!(decks.iter().any(|deck| deck.name == "自定义 战士"));
}

/// 「记录好友对战」关掉时好友局不落库、不进重试队列，但仍要广播（对局内结果展示照常）。
#[test]
fn friendly_match_is_skipped_but_still_broadcasts_when_setting_off() {
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    let now = now_ms();
    let drain = EngineDrain {
        matches: vec![(record(now, "GT_VS_FRIEND"), false)],
        skip_friendly_matches: true,
        ..EngineDrain::default()
    };
    assert!(deliver_drain(&stores, &drain), "被过滤的好友局仍要广播");
    assert_eq!(stores.with_matches(|m| m.len()), 0, "好友局不得落库");
    assert!(
        stores.pending_match_writes_vm().is_none(),
        "被过滤的不是失败，不进重试队列"
    );
    assert_eq!(stores.matches_revision(), 0, "战绩版本号不动");

    // 同一批里的天梯局照常落库
    let drain = EngineDrain {
        matches: vec![
            (record(now + 1, "GT_VS_FRIEND"), false),
            (record(now + 2, "GT_RANKED"), false),
        ],
        skip_friendly_matches: true,
        ..EngineDrain::default()
    };
    assert!(deliver_drain(&stores, &drain));
    let rows = stores.with_matches(|m| m.list());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].game_type.as_deref(), Some("GT_RANKED"));
}

/// 开关打开（缺省）时好友局照常落库。
#[test]
fn friendly_match_lands_when_setting_on() {
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    let drain = EngineDrain {
        matches: vec![(record(now_ms(), "GT_VS_FRIEND"), false)],
        ..EngineDrain::default()
    };
    assert!(deliver_drain(&stores, &drain));
    assert_eq!(stores.with_matches(|m| m.len()), 1);
}

/// 侧车读到的段位（`stars` 是 StarLevel 1–50，宿主带量程标记）。
fn medal(league: i64, stars: i64) -> hm_contract::types::RankMedal {
    hm_contract::types::RankMedal {
        league: Some(league),
        stars: Some(stars),
        legend: None,
        star_scale: Some(50),
    }
}

fn mem(bg_rating: Option<i64>, standard: Option<hm_contract::types::RankMedal>) -> MemReaderVM {
    MemReaderVM {
        attached: true,
        bg_rating,
        rank_detail: standard.map(|m| hm_contract::types::RankDetail {
            standard: Some(m),
            wild: None,
        }),
        ..MemReaderVM::default()
    }
}

/// 落库前叠内存帧——战棋局写 `bgRating`，构筑局写按赛制取的段位徽章。
#[test]
fn match_lands_with_sidecar_bg_rating_and_rank() {
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    let now = now_ms();
    let mut bg = record(now, "GT_BATTLEGROUNDS");
    bg.bg_place = Some(2);
    let drain = EngineDrain {
        matches: vec![(bg, false), (record(now + 1, "GT_RANKED"), false)],
        // StarLevel 25 = 黄金 6（旧实现落库夹成 10，读回是「青铜 1」）
        mem: Some(mem(Some(6543), Some(medal(5, 25)))),
        ..EngineDrain::default()
    };
    assert!(deliver_drain(&stores, &drain));
    let rows = stores.with_matches(|m| m.list());
    let bg = rows
        .iter()
        .find(|r| r.game_type.as_deref() == Some("GT_BATTLEGROUNDS"))
        .expect("战棋局");
    assert_eq!(bg.bg_rating, Some(6543), "战棋局该带内存帧的 MMR");
    assert!(bg.rank.is_none());
    let ranked = rows
        .iter()
        .find(|r| r.game_type.as_deref() == Some("GT_RANKED"))
        .expect("天梯局");
    assert_eq!(
        ranked.rank,
        Some(medal(5, 25)),
        "天梯局该带段位徽章，StarLevel 与量程标记原样落库"
    );
    assert!(ranked.bg_rating.is_none());
}

/// 落库时侧车还没读到分数 → 挂补录队列；之后的内存帧读到了再补写（只补一次、已有不覆盖）。
#[test]
fn missing_sidecar_score_is_patched_when_a_later_frame_arrives() {
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    let now = now_ms();
    let drain = EngineDrain {
        matches: vec![
            (record(now - 2, "GT_BATTLEGROUNDS"), true),
            // 结束时刻不能晚于「现在」：补录窗口不信未来时刻
            (record(now - 1, "GT_RANKED"), true),
        ],
        mem: Some(mem(None, None)),
        ..EngineDrain::default()
    };
    assert!(deliver_drain(&stores, &drain));
    assert!(stores
        .with_matches(|m| m.list())
        .iter()
        .all(|r| r.bg_rating.is_none() && r.rank.is_none()));

    let revision = stores.matches_revision();
    let later = EngineDrain {
        // StarLevel 45 = 钻石 6（补录路径同样不得夹到 10）
        mem: Some(mem(Some(7000), Some(medal(5, 45)))),
        ..EngineDrain::default()
    };
    assert!(deliver_drain(&stores, &later), "补写要报有变化");
    assert!(stores.matches_revision() > revision, "补写要抬战绩版本号");
    let rows = stores.with_matches(|m| m.list());
    let bg = rows
        .iter()
        .find(|r| r.game_type.as_deref() == Some("GT_BATTLEGROUNDS"))
        .expect("战棋局");
    assert_eq!(bg.bg_rating, Some(7000));
    let ranked = rows
        .iter()
        .find(|r| r.game_type.as_deref() == Some("GT_RANKED"))
        .expect("天梯局");
    assert_eq!(ranked.rank, Some(medal(5, 45)));

    // 队列已清空：再来一帧不同分数也不覆盖
    let again = EngineDrain {
        mem: Some(mem(Some(9999), Some(medal(1, 1)))),
        ..EngineDrain::default()
    };
    assert!(!deliver_drain(&stores, &again));
    let bg = stores
        .with_matches(|m| m.list())
        .into_iter()
        .find(|r| r.game_type.as_deref() == Some("GT_BATTLEGROUNDS"))
        .expect("战棋局");
    assert_eq!(bg.bg_rating, Some(7000), "已补过的不再覆盖");
}

/// 竞技场 / 休闲 / 乱斗 / 好友局与幻变天梯落库时不叠此刻的天梯徽章，
/// 也不进补录队列（旧实现一律按段位写：打完一局竞技场，段位折线就换成竞技场局组成的「狂野」线）。
#[test]
fn non_ladder_matches_never_take_the_ladder_rank() {
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    let now = now_ms();
    let with_format = |ts: i64, game_type: &str, format_type: &str| MatchRecord {
        format_type: Some(format_type.to_string()),
        ..record(ts, game_type)
    };
    let both = |stars: i64| hm_contract::types::RankDetail {
        standard: Some(medal(5, stars)),
        wild: Some(medal(5, stars + 1)),
    };
    let skipped = [
        with_format(now - 6, "GT_ARENA", "FT_WILD"),
        with_format(now - 5, "GT_CASUAL", "FT_STANDARD"),
        with_format(now - 4, "GT_TAVERNBRAWL", "FT_WILD"),
        with_format(now - 3, "GT_VS_FRIEND", "FT_STANDARD"),
        with_format(now - 2, "GT_RANKED", "FT_TWIST"),
    ];
    let mut matches: Vec<(MatchRecord, bool)> =
        skipped.iter().cloned().map(|r| (r, false)).collect();
    matches.push((with_format(now - 1, "GT_RANKED", "FT_WILD"), false));
    let drain = EngineDrain {
        matches,
        mem: Some(MemReaderVM {
            attached: true,
            rank_detail: Some(both(46)),
            ..MemReaderVM::default()
        }),
        ..EngineDrain::default()
    };
    assert!(deliver_drain(&stores, &drain));
    let rows = stores.with_matches(|m| m.list());
    assert_eq!(rows.len(), 6);
    for row in &rows {
        if row.game_type.as_deref() == Some("GT_RANKED")
            && row.format_type.as_deref() == Some("FT_WILD")
        {
            assert_eq!(row.rank, Some(medal(5, 47)), "狂野天梯取狂野徽章");
        } else {
            assert!(
                row.rank.is_none(),
                "{:?} / {:?} 落库不得带天梯段位",
                row.game_type,
                row.format_type
            );
        }
    }

    // 落库时没读到分数：非天梯局不进补录队列，之后的帧读到段位也不补写
    let dir2 = tempfile::tempdir().expect("临时目录");
    let stores2 = test_stores(dir2.path());
    let drain = EngineDrain {
        matches: skipped.iter().cloned().map(|r| (r, false)).collect(),
        mem: Some(mem(None, None)),
        ..EngineDrain::default()
    };
    assert!(deliver_drain(&stores2, &drain));
    let later = EngineDrain {
        mem: Some(MemReaderVM {
            attached: true,
            rank_detail: Some(both(30)),
            ..MemReaderVM::default()
        }),
        ..EngineDrain::default()
    };
    assert!(!deliver_drain(&stores2, &later), "没有可补的对局，不报变化");
    assert!(stores2
        .with_matches(|m| m.list())
        .iter()
        .all(|r| r.rank.is_none()));
}

/// 追赶重放的**旧**对局（超出补录窗口）既不叠当前帧、也不挂补录队列：
/// 否则每次冷启动都会把此刻的 MMR 写进几天前的战棋局。
#[test]
fn stale_catchup_match_never_takes_the_current_frame() {
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    let old = now_ms() - 3 * 24 * 3_600_000;
    let drain = EngineDrain {
        matches: vec![(record(old, "GT_BATTLEGROUNDS"), true)],
        mem: Some(mem(Some(6543), None)),
        ..EngineDrain::default()
    };
    assert!(deliver_drain(&stores, &drain));
    let later = EngineDrain {
        mem: Some(mem(Some(7000), None)),
        ..EngineDrain::default()
    };
    let _ = deliver_drain(&stores, &later);
    let rows = stores.with_matches(|m| m.list());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].bg_rating, None);
}

/// 三选一礼包（传说团队）提交时，面卡带的子卡要按内存侧车的 `arenaChoices` /
/// `arenaPackages` 映射进 picks（每个 Pick 前按当拍内存帧设映射）。
#[test]
fn arena_package_members_follow_the_memory_choices() {
    use hm_core::log::arena::ArenaEvent;
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    let card = |id: &str, rarity: &str| {
        serde_json::json!({ "id": id, "dbfId": 0, "name": id, "cost": 1, "type": "MINION",
            "rarity": rarity, "cardClass": "NEUTRAL", "set": "CORE", "collectible": true })
    };
    crate::stores::test_load_cards(
        &stores,
        &serde_json::json!([
            card("LEG_A", "LEGENDARY"),
            card("LEG_B", "LEGENDARY"),
            card("LEG_C", "LEGENDARY"),
            card("SUB_1", "COMMON"),
            card("SUB_2", "COMMON"),
            card("PLAIN", "COMMON"),
        ]),
    );
    let pick = |id: &str| {
        (
            ArenaEvent::Pick {
                card_id: id.to_string(),
                name: id.to_string(),
                ts: None,
            },
            false,
        )
    };
    let memory = MemReaderVM {
        attached: true,
        arena_choices: Some(vec!["LEG_A".into(), "LEG_B".into(), "LEG_C".into()]),
        arena_packages: Some(vec![
            vec!["SUB_9".into()],
            vec!["SUB_1".into(), "SUB_2".into()],
            vec![],
        ]),
        ..MemReaderVM::default()
    };
    let drain = EngineDrain {
        arena_events: vec![
            (
                ArenaEvent::Begin {
                    run_key: Some("draft:9".into()),
                    ts: Some(now_ms()),
                },
                false,
            ),
            // 传说团队预览：先后看了两张面卡，最后确认 LEG_B
            pick("LEG_A"),
            pick("LEG_B"),
            // 下一张普通牌触发结算
            pick("PLAIN"),
        ],
        mem: Some(memory),
        ..EngineDrain::default()
    };
    assert!(deliver_drain(&stores, &drain));
    let picks: Vec<String> = stores.with_arena(|a| {
        a.current()
            .map(|r| r.picks.iter().map(|p| p.card_id.clone()).collect())
            .unwrap_or_default()
    });
    assert_eq!(picks, vec!["LEG_B", "SUB_1", "SUB_2", "PLAIN"]);
}

/// 真机缺陷 #13：传说组那一步要等下一张普通选牌才结算，那时内存帧已换成普通候选（或过场时为空）——
/// 当拍映射查不到面卡，退回本轮最近一次见到的传说组候选。查看过另一组再改回只展开最终那一组；
/// 后面普通选牌里再出现同一张面卡不展开。
#[test]
fn legendary_step_members_survive_the_next_offer_frame() {
    use hm_core::log::arena::ArenaEvent;
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    let card = |id: &str, rarity: &str| {
        serde_json::json!({ "id": id, "dbfId": 0, "name": id, "cost": 1, "type": "MINION",
            "rarity": rarity, "cardClass": "NEUTRAL", "set": "CORE", "collectible": true })
    };
    crate::stores::test_load_cards(
        &stores,
        &serde_json::json!([
            card("LEG_A", "LEGENDARY"),
            card("LEG_B", "LEGENDARY"),
            card("LEG_C", "LEGENDARY"),
            card("SUB_1", "COMMON"),
            card("SUB_2", "COMMON"),
            card("SUB_3", "COMMON"),
            card("SUB_9", "COMMON"),
            card("PLAIN", "COMMON"),
            card("PLAIN_2", "COMMON"),
            card("PLAIN_3", "COMMON"),
        ]),
    );
    let pick = |id: &str| {
        (
            ArenaEvent::Pick {
                card_id: id.to_string(),
                name: id.to_string(),
                ts: None,
            },
            false,
        )
    };
    let legendary_frame = MemReaderVM {
        attached: true,
        arena_choices: Some(vec!["LEG_A".into(), "LEG_B".into(), "LEG_C".into()]),
        arena_packages: Some(vec![
            vec!["SUB_9".into()],
            vec!["SUB_1".into(), "SUB_2".into(), "SUB_3".into()],
            vec!["SUB_9".into()],
        ]),
        ..MemReaderVM::default()
    };
    let normal_frame = MemReaderVM {
        attached: true,
        arena_choices: Some(vec!["PLAIN".into(), "LEG_B".into(), "PLAIN_3".into()]),
        arena_packages: Some(vec![vec![], vec![], vec![]]),
        ..MemReaderVM::default()
    };
    let picks = || -> Vec<String> {
        stores.with_arena(|a| {
            a.current()
                .map(|r| r.picks.iter().map(|p| p.card_id.clone()).collect())
                .unwrap_or_default()
        })
    };
    // 选定英雄之后：开轮 + 传说组候选帧
    let begin = EngineDrain {
        arena_events: vec![(
            ArenaEvent::Begin {
                run_key: Some("draft:9536685330".into()),
                ts: Some(now_ms()),
            },
            false,
        )],
        mem: Some(legendary_frame.clone()),
        ..EngineDrain::default()
    };
    assert!(deliver_drain(&stores, &begin));
    // 真机顺序：查看 LEG_B → 查看 LEG_A → 回到 LEG_B 确认（三行 Client chooses）
    let browse = EngineDrain {
        arena_events: vec![pick("LEG_B"), pick("LEG_A"), pick("LEG_B")],
        mem: Some(legendary_frame),
        ..EngineDrain::default()
    };
    assert!(deliver_drain(&stores, &browse));
    // 下一张普通选牌到达时，内存帧已是普通候选
    let next = EngineDrain {
        arena_events: vec![pick("PLAIN")],
        mem: Some(normal_frame.clone()),
        ..EngineDrain::default()
    };
    assert!(deliver_drain(&stores, &next));
    assert_eq!(
        picks(),
        vec!["LEG_B", "SUB_1", "SUB_2", "SUB_3", "PLAIN"],
        "面卡 + 三张子卡，只展开最终确认的那一组"
    );
    // 后面普通选牌里再出现同一张面卡：照普通牌记，不再展开
    let later = EngineDrain {
        arena_events: vec![pick("LEG_B"), pick("PLAIN_2")],
        mem: Some(normal_frame),
        ..EngineDrain::default()
    };
    assert!(deliver_drain(&stores, &later));
    assert_eq!(
        picks(),
        vec!["LEG_B", "SUB_1", "SUB_2", "SUB_3", "PLAIN", "LEG_B", "PLAIN_2"]
    );
}

/// 每拍的内存三选一 + 礼包子卡进本机「传说 → 组卡」表——不依赖 Pick 事件、
/// 不广播；偏移失准的帧不学；表落在 `userData/arena-packages.json`（随写盘循环冲刷）。
#[test]
fn memory_package_offers_feed_the_local_package_book() {
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    let offer = |suspect: bool| MemReaderVM {
        attached: true,
        arena_choices: Some(vec!["LEG_A".into(), "LEG_B".into(), "LEG_C".into()]),
        arena_packages: Some(vec![
            vec!["A_1".into(), "A_2".into()],
            vec!["B_1".into()],
            vec![],
        ]),
        offsets_suspect: suspect.then_some(true),
        ..MemReaderVM::default()
    };
    let suspect = EngineDrain {
        mem: Some(offer(true)),
        ..EngineDrain::default()
    };
    assert!(!deliver_drain(&stores, &suspect));
    assert!(stores.arena_package_index().is_empty(), "偏移失准的帧不学");

    let drain = EngineDrain {
        mem: Some(offer(false)),
        ..EngineDrain::default()
    };
    assert!(!deliver_drain(&stores, &drain), "学表不广播");
    let index = stores.arena_package_index();
    assert_eq!(index.len(), 2, "没有子卡的候选不是传说组");
    assert_eq!(
        index.members_of("LEG_A"),
        Some(&["A_1".to_string(), "A_2".to_string()][..])
    );
    // 下一拍同一帧：去重、不再置脏
    stores.flush_dirty();
    assert!(dir.path().join("arena-packages.json").exists());
    assert!(!deliver_drain(&stores, &drain));
    assert!(!stores.with_arena(|a| a.is_dirty()));
}

/// 礼包映射的门槛：候选与礼包都恰好 3 项才给；面卡不在候选里查不到。
#[test]
fn arena_package_members_need_three_choices_and_packages() {
    use crate::stores::arena_package_members;
    let choices: Vec<String> = vec!["A".into(), "B".into(), "C".into()];
    let packages: Vec<Vec<String>> = vec![vec!["a".into()], vec![], vec!["c1".into(), "c2".into()]];
    let lookup = arena_package_members(Some(&choices), Some(&packages)).expect("整三张给映射");
    assert_eq!(
        lookup.members_of("C"),
        Some(vec!["c1".to_string(), "c2".to_string()])
    );
    assert_eq!(lookup.members_of("B"), Some(Vec::new()));
    assert_eq!(lookup.members_of("Z"), None);
    assert!(arena_package_members(Some(&choices[..2]), Some(&packages)).is_none());
    assert!(arena_package_members(Some(&choices), None).is_none());
}

/// 帧计数快照随 `hs.memReader.arenaDeckFrameStats` 下发（渲染层状态页在读）；无数据不挂字段。
#[test]
fn frame_stats_ride_on_the_mem_reader_vm() {
    let vm = MemReaderVM {
        attached: true,
        ..MemReaderVM::default()
    };
    let json = serde_json::to_value(super::with_arena_deck_frame_stats(&vm, None)).expect("序列化");
    assert!(json.get("arenaDeckFrameStats").is_none());
    let mut stats = crate::arena_mem_deck::ArenaDeckFrameStats::new();
    stats.insert(
        "run/nonEmpty/scene10".to_string(),
        hm_contract::types::ArenaDeckFrameStat {
            frames: 120,
            first_ts: 1,
            last_ts: 2,
        },
    );
    let json =
        serde_json::to_value(super::with_arena_deck_frame_stats(&vm, Some(stats))).expect("序列化");
    assert_eq!(
        json["arenaDeckFrameStats"]["run/nonEmpty/scene10"],
        serde_json::json!({ "frames": 120, "firstTs": 1, "lastTs": 2 })
    );
}

/// 侧车牌集帧计数经数据面（`Ctx` 锁外）进帧，来源是**这份**存储发布的快照——
/// 原先 `build_hs_vm` 在 `Ctx` 锁内去读进程级 static，同进程别的存储发布的计数也会串进来。
#[test]
fn deliver_drain_publishes_frame_stats_into_this_stores_data_plane() {
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    assert!(super::DataPlane::collect(&ctx, &ctx.engine().snapshot())
        .arena_deck_frame_stats
        .is_none());
    let draft = hm_memory::protocol::ArenaDraft {
        decks: Some(hm_memory::protocol::ArenaDecks {
            draft: Some(hm_memory::protocol::DeckSlots {
                slots: vec![hm_memory::protocol::DeckSlot {
                    card_id: "CS2_029".to_string(),
                    count: 2,
                }],
                ..hm_memory::protocol::DeckSlots::default()
            }),
            ..hm_memory::protocol::ArenaDecks::default()
        }),
        ..hm_memory::protocol::ArenaDraft::default()
    };
    let drain = EngineDrain {
        memory_deck: Some(draft),
        mem: Some(MemReaderVM {
            attached: true,
            scene: Some(10),
            ..MemReaderVM::default()
        }),
        ..EngineDrain::default()
    };
    assert!(deliver_drain(&ctx.stores(), &drain), "首帧计数即发布");
    let data = super::DataPlane::collect(&ctx, &ctx.engine().snapshot());
    let stats = data.arena_deck_frame_stats.expect("数据面带上计数");
    assert_eq!(stats["noRun/nonEmpty/scene10"].frames, 1);
    // 别的上下文（别的存储）看不到这一份
    let other = tempfile::tempdir().expect("临时目录");
    let other = crate::context::test_context(other.path());
    assert!(
        super::DataPlane::collect(&other, &other.engine().snapshot())
            .arena_deck_frame_stats
            .is_none()
    );
}

/// drain 带的本局 Power.log 片段写进 `<userData>/replays/`（新文件，不碰战绩格式）；
/// 同键再投一次（追赶重放）不重写；战绩照常落库。`deliver_drain` 漏接片段这一步时这里红。
#[test]
fn snippets_land_in_the_replays_dir() {
    use hm_core::events::PowerEvent;
    use hm_data::matches::snippet::{
        read_snippet, snippet_dir, snippet_path, SnippetCapture, SnippetError,
    };
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    let replays = snippet_dir(&stores.paths().user_data);
    let session = "Logs/Hearthstone_2026_09_10_21_35_00";
    let t = "10:00:00.0";
    let key = hm_core::tracker::match_::match_source_key_for_session(session, t).expect("来源键");
    assert!(
        matches!(read_snippet(&replays, &key), Err(SnippetError::NotFound)),
        "落库前没有片段，目录也不存在（R2：缺目录照常）"
    );

    let mut cap = SnippetCapture::new();
    let line = |payload: &str| format!("D {t} GameState.DebugPrintPower() - {payload}");
    cap.observe_line(&line("CREATE_GAME"), &[], session);
    cap.observe_line(
        &line("    Player EntityID=2 PlayerID=1"),
        &[PowerEvent::GameStart {
            synthesized: None,
            reconnect: None,
            log_time: Some(t.to_string()),
        }],
        session,
    );
    cap.observe_line(
        &line("TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE"),
        &[PowerEvent::GameOver {
            result: "WON".to_string(),
            turns: 5,
            my_name: None,
            opp_name: None,
            local_resolved: true,
            log_time: None,
            spectated: None,
        }],
        session,
    );
    let snippet = cap.claim(&key).expect("认领");
    let rec = MatchRecord {
        source_key: Some(key.clone()),
        ..record(now_ms(), "GT_RANKED")
    };
    let drain = EngineDrain {
        matches: vec![(rec, false)],
        snippets: vec![snippet.clone()],
        ..EngineDrain::default()
    };
    stores.set_replay_capture_enabled(false);
    assert!(deliver_drain(&stores, &drain));
    assert_eq!(stores.with_matches(|m| m.len()), 1, "关闭保存仍记录战绩");
    assert!(
        matches!(read_snippet(&replays, &key), Err(SnippetError::NotFound)),
        "排队后关闭也不写片段"
    );
    stores.set_replay_capture_enabled(true);
    let _ = deliver_drain(&stores, &drain);
    assert_eq!(stores.with_matches(|m| m.len()), 1, "战绩照常落库");
    let back = read_snippet(&replays, &key).expect("片段已写盘");
    assert_eq!(back.meta.lines, 3);
    assert_eq!(back.meta.source_key, key);

    // 同键再投（追赶重放）：文件不重写（修改时间不变，淘汰顺序不被打乱）
    let path = snippet_path(&replays, &key);
    let before = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .expect("mtime");
    let again = EngineDrain {
        snippets: vec![snippet],
        ..EngineDrain::default()
    };
    stores.set_replay_capture_enabled(false);
    let _ = deliver_drain(&stores, &again);
    let after = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .expect("mtime");
    assert_eq!(before, after);
}
