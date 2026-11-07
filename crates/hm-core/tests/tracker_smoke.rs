//! `hm-core::tracker` 的公开面冒烟：金标覆盖的是「整串事件 → VM」，
//! 这里补几条**单点语义**的断言，出问题时能直接指到分支。

use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::log::decks::DecksLogParser;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{dealt, header, lines, parse};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::deckstring_impl::HmDeckstring;
use hm_core::tracker::Tracker;
use hm_core::types::{CoinPlay, GraveKind, MatchRecord};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// 最小卡库（共用替身，C3-14）：按 id 建表，别名只做 `CORE_`/`VAN_` 回退，职业按别名取。
fn tiny_db(cards: Vec<CardData>) -> MapCardsDb {
    MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        ..MapCardsDb::from_cards(cards)
    }
}

fn minion(id: &str, name: &str, cost: i64) -> CardData {
    CardData {
        id: id.into(),
        dbf_id: id.len() as i64,
        name: name.into(),
        cost,
        card_type: Some("MINION".into()),
        ..CardData::default()
    }
}

const NOW: i64 = 1_789_819_200_000;

fn tracker(cards: Vec<CardData>) -> Tracker {
    Tracker::new(Box::new(tiny_db(cards))).with_now(Box::new(|| NOW))
}

/// 装仓库真表（`data/rules`）的 tracker。`OVERLOAD_LOCKED` 这类玩家计数标签由
/// `specialCounters.json` 的 `playerCounterTags` 分派（生产 `engine.rs` 必装规则表），
/// 缺省的 `NoRules` 下根本不记——依赖它的断言必须用这一版。
fn tracker_with_repo_rules(cards: Vec<CardData>) -> Tracker {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("data")
        .join("rules");
    let rules = RuleSet::load(&dir);
    assert!(
        rules.rule_data_issues().is_empty(),
        "仓库规则表应当干净：{:?}",
        rules.rule_data_issues()
    );
    tracker(cards).with_rules(Box::new(rules))
}

/// 解析器开一局（本地玩家 1）：`deal` 在开局发牌期建好（`scenario::dealt`），再接 `text`。
fn game(deal: &str, text: &str) -> (PowerLogParser, Vec<PowerEvent>) {
    let mut p = PowerLogParser::new();
    let mut evs = header(&mut p);
    evs.push(PowerEvent::LocalPlayer {
        player_id: 1,
        name: Some("Me#1".into()),
    });
    evs.extend(lines(&mut p, &(dealt(deal) + text)));
    (p, evs)
}

fn start() -> Vec<PowerEvent> {
    vec![
        PowerEvent::GameStart {
            synthesized: None,
            reconnect: None,
            log_time: None,
        },
        PowerEvent::LocalPlayer {
            player_id: 1,
            name: Some("Me#1".into()),
        },
    ]
}

#[test]
fn game_vm_reports_turn_and_match_start() {
    let mut t = tracker(vec![]);
    let mut evs = start();
    evs.push(PowerEvent::Turn {
        turn: 1,
        current_player_id: 1,
    });
    t.feed_power_events(&evs, false, true);
    let vm = t.game_vm();
    assert!(vm.in_game);
    assert_eq!(vm.turn, 1);
    assert!(vm.my_turn);
    assert_eq!(vm.turn_started_at, Some(NOW), "实时行才记回合起点");
    assert_eq!(vm.match_started_at, Some(NOW));
    assert_eq!(vm.my_think_sec, 0.0, "注入的固定时钟下思考时长恒 0");
}

#[test]
fn catchup_batch_does_not_start_the_think_clock() {
    let mut t = tracker(vec![]);
    let mut evs = start();
    evs.push(PowerEvent::Turn {
        turn: 1,
        current_player_id: 1,
    });
    t.feed_power_events(&evs, true, false);
    let vm = t.game_vm();
    assert!(vm.in_game);
    assert_eq!(vm.turn_started_at, None, "追赶行不起思考计时");
}

#[test]
fn events_before_local_player_are_buffered_and_replayed() {
    let mut t = tracker(vec![minion("A", "甲", 1)]);
    let is_local = |e: &PowerEvent| matches!(e, PowerEvent::LocalPlayer { player_id: 1, .. });
    // 名字行（DebugPrintGame）晚于开局打印：localPlayer 未到，抽牌事件先进缓冲
    let mut p = PowerLogParser::new();
    let head = "CREATE_GAME
GameEntity EntityID=1
:t=GAME
Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
:t=PLAYER
Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
:t=PLAYER
";
    let pre = lines(
        &mut p,
        &(head.to_owned()
            + &dealt("10:A:1:DECK")
            + "@1 STEP=MAIN_READY\n@1 TURN=2\n@2 CURRENT_PLAYER=1\n@10 z=HAND"),
    );
    assert!(!pre.iter().any(is_local), "前提：解析器也还没认出本地玩家");
    t.feed_power_events(&pre, false, true);
    assert_eq!(t.cs.my_player_id, 0);
    assert_eq!(t.cs.my_cards_drawn, 0, "未解析前不落账");
    assert!(t.game_vm().local_unresolved == Some(true));

    let mut names = Vec::new();
    parse(&mut p, &mut names, "Game", "PlayerID=1, PlayerName=Me#1");
    parse(
        &mut p,
        &mut names,
        "Game",
        "PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER",
    );
    assert!(names.iter().any(is_local), "唯一有名者即本地：{names:?}");
    t.feed_power_events(&names, false, true);
    assert_eq!(t.cs.my_player_id, 1);
    assert_eq!(t.cs.my_cards_drawn, 1, "缓冲按原序重放，抽牌补记");
    assert_eq!(t.cs.game.turn, 2, "turn 也在缓冲里，重放时同样生效");
    assert_eq!(t.game_vm().local_unresolved, None);
}

/// localPlayer 未解析时的事件缓冲（TS `pending` 环形缓冲，P3-25）：满 `MAX_PENDING` 再进一条就丢最旧的
/// 一条、保序；丢过就置 `GameVM.pendingOverflow`，本局内不再清；localPlayer 到达后剩下的按原序重放。
#[test]
fn pending_buffer_drops_the_oldest_past_max_pending_and_replays_the_rest_in_order() {
    use hm_core::tracker::model::MAX_PENDING;
    let turn = |n: usize| PowerEvent::Turn {
        turn: n as i64,
        current_player_id: 1,
    };
    let game_start = || PowerEvent::GameStart {
        synthesized: None,
        reconnect: None,
        log_time: None,
    };
    let turns = |n: usize| (1..=n).map(turn).collect::<Vec<_>>();

    // 刚好满：一条不丢、不置位
    let mut full = tracker(vec![]);
    full.feed_power_events(&[game_start()], false, true);
    full.feed_power_events(&turns(MAX_PENDING), false, true);
    assert_eq!(full.cs.my_player_id, 0, "前提：本地玩家仍未解析");
    assert_eq!(full.cs.pending.len(), MAX_PENDING);
    assert_eq!(
        full.cs.pending.front(),
        Some(&turn(1)),
        "满而未溢：第一条还在"
    );
    assert!(!full.cs.pending_overflowed);
    assert_eq!(full.game_vm().pending_overflow, None);
    assert_eq!(full.game_vm().local_unresolved, Some(true));

    // 多进 3 条：从头丢 3 条，尾部是最新的
    let extra = 3;
    let mut t = tracker(vec![]);
    t.feed_power_events(&[game_start()], false, true);
    t.feed_power_events(&turns(MAX_PENDING + extra), false, true);
    assert_eq!(
        t.cs.pending.len(),
        MAX_PENDING,
        "缓冲只留最近 MAX_PENDING 条"
    );
    assert_eq!(
        t.cs.pending.front(),
        Some(&turn(extra + 1)),
        "最旧的几条被丢"
    );
    assert_eq!(t.cs.pending.back(), Some(&turn(MAX_PENDING + extra)));
    assert!(t.cs.pending_overflowed);
    assert_eq!(t.game_vm().pending_overflow, Some(true));

    t.feed_power_events(
        &[PowerEvent::LocalPlayer {
            player_id: 1,
            name: Some("Me#1".into()),
        }],
        false,
        true,
    );
    assert_eq!(t.cs.my_player_id, 1);
    assert!(t.cs.pending.is_empty(), "重放后缓冲清空");
    assert_eq!(
        t.cs.game.turn,
        (MAX_PENDING + extra) as i64,
        "按原序重放：最后生效的是尾部那条"
    );
    assert_eq!(t.game_vm().local_unresolved, None);
    assert_eq!(
        t.game_vm().pending_overflow,
        Some(true),
        "丢过事件的警示本局内保留"
    );
}

#[test]
fn coin_in_opening_hand_means_going_second() {
    let mut t = tracker(vec![minion("A", "甲", 1)]);
    let (_, evs) = game(
        "",
        "@1 TURN=1\n@3 CURRENT_PLAYER=1\n+10 GAME_005\n:p=1\n:z=HAND\n@1 STEP=BEGIN_MULLIGAN",
    );
    t.feed_power_events(&evs, false, true);
    assert_eq!(t.game_vm().coin_play, Some(CoinPlay::Coin));
}

#[test]
fn three_known_cards_without_coin_means_going_first() {
    let mut t = tracker(vec![minion("A", "甲", 1)]);
    let (_, evs) = game(
        "10:A:1:DECK 11:A:1:DECK 12:A:1:DECK",
        "@1 TURN=1\n@2 CURRENT_PLAYER=1\n@10 z=HAND\n@11 z=HAND\n@12 z=HAND",
    );
    t.feed_power_events(&evs, false, true);
    assert_eq!(t.game_vm().coin_play, Some(CoinPlay::Play));
}

#[test]
fn board_and_grave_track_both_sides() {
    let mut t = tracker(vec![minion("A", "甲", 3), minion("B", "乙", 2)]);
    let (mut p, evs) = game(
        "10:A:1:HAND 20:B:2:HAND",
        "@1 STEP=MAIN_READY\n@1 TURN=1\n@2 CURRENT_PLAYER=1\n@10 z=PLAY\n@20 z=PLAY",
    );
    t.feed_power_events(&evs, false, true);
    let board = t.board_vm().expect("双方都有随从");
    assert_eq!(board.mine.len(), 1);
    assert_eq!(board.opp.len(), 1);
    assert_eq!(board.mine[0].card_id, "A");
    assert_eq!(board.mine[0].play_index, 1, "入场序从 1 起");
    assert_eq!(board.opp[0].play_index, 2);

    // 我方随从阵亡 → 墓地 + 计数
    t.feed_power_events(&lines(&mut p, "@10 z=GRAVEYARD"), false, true);
    let grave = t.grave_vm().expect("有墓地条目");
    assert_eq!(grave.mine.len(), 1);
    assert_eq!(grave.mine[0].kind, GraveKind::Died);
    assert_eq!(grave.mine[0].count, 1);
    assert!(grave.opp.is_empty());
    let pools = grave.pools.expect("我方阵亡随从进复活池");
    assert_eq!(pools.resurrect.count, 1);
    assert_eq!(pools.deathrattle.count, 0);
    let board = t.board_vm().expect("对手随从还在");
    assert!(board.mine.is_empty());
}

#[test]
fn opp_hand_is_tracked_card_by_card() {
    let mut t = tracker(vec![minion("A", "甲", 3)]);
    // 对手从牌库抽一张（身份未知）
    let (mut p, evs) = game(
        "20::2:DECK",
        "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1\n@20 z=HAND",
    );
    t.feed_power_events(&evs, false, true);
    let vm = t.opp_vm();
    assert_eq!(vm.hand.len(), 1);
    assert_eq!(vm.hand[0].origin, hm_core::types::OppHandOrigin::Drawn);
    assert_eq!(vm.hand[0].card_id, None, "抽到的牌身份未知");
    assert_eq!(t.cs.opp_cards_drawn, 1);

    // 随后揭示身份
    t.feed_power_events(&lines(&mut p, "~20 A\n@1 STEP=MAIN_ACTION"), false, true);
    let vm = t.opp_vm();
    assert_eq!(vm.hand[0].card_id.as_deref(), Some("A"));
    assert_eq!(vm.hand[0].name.as_deref(), Some("甲"));
}

#[test]
fn reset_session_clears_the_game_but_keeps_used_queue_seq() {
    let mut t = tracker(vec![minion("A", "甲", 1)]);
    let (_, evs) = game(
        "10:A:1:HAND",
        "@1 STEP=MAIN_READY\n@1 TURN=1\n@2 CURRENT_PLAYER=1\n@10 z=PLAY",
    );
    t.feed_power_events(&evs, false, true);
    t.used_queue_seq = 7;
    assert!(t.board_vm().is_some());

    t.reset_session("Hearthstone_2026_09_19_12_00_00");
    assert!(t.board_vm().is_none());
    assert!(!t.cs.game.in_game);
    assert_eq!(t.cs.my_player_id, 0);
    assert_eq!(t.used_queue_seq, 7, "乱斗守卫的 seq 有意不随会话清零");
    assert_eq!(t.log_session_key, "Hearthstone_2026_09_19_12_00_00");
}

#[test]
fn game_over_delivers_a_match_record_once() {
    let mut t = tracker(vec![minion("A", "甲", 1)]);
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let sink = seen.clone();
    t = t.with_on_match(Box::new(move |rec, catchup| {
        sink.lock()
            .map(|mut v| v.push(format!("{}:{}:{catchup}", rec.result, rec.turns)))
            .ok();
    }));
    let mut evs = start();
    evs.push(PowerEvent::GameMeta {
        build_number: None,
        game_type: Some("GT_RANKED".into()),
        format_type: Some("FT_STANDARD".into()),
        scenario_id: None,
    });
    evs.push(PowerEvent::Turn {
        turn: 1,
        current_player_id: 1,
    });
    let over = PowerEvent::GameOver {
        result: "WON".into(),
        turns: 12,
        my_name: None,
        opp_name: Some("Opp#2".into()),
        local_resolved: true,
        log_time: None,
        spectated: None,
    };
    evs.push(over.clone());
    // 重复 gameOver 不得重复投递
    evs.push(over);
    t.feed_power_events(&evs, false, true);
    let got = seen.lock().map(|v| v.clone()).unwrap_or_default();
    assert_eq!(got, vec!["WON:12:false".to_string()]);
    assert_eq!(t.game_vm().result.as_deref(), Some("WON"));
    assert!(!t.game_vm().in_game);
}

fn player_tags(tags: &[(&str, i64)]) -> Vec<PowerEvent> {
    let mut evs = start();
    evs.extend(tags.iter().map(|(tag, value)| PowerEvent::PlayerTag {
        player_id: 1,
        tag: (*tag).into(),
        value: *value,
    }));
    evs
}

/// 回合开始时被过载锁定的水晶已计入 `RESOURCES_USED`，`OVERLOAD_LOCKED` 不再另扣。
///
/// 用真表：`OVERLOAD_LOCKED` 经 `playerCounterTags` 才落进 `cs.overload_locked`，
/// 在 `NoRules` 下它根本进不来，测不出“不另扣”。
#[test]
fn remaining_mana_counts_overload_through_resources_used() {
    let mut t = tracker_with_repo_rules(vec![]);
    t.feed_power_events(
        &player_tags(&[
            ("RESOURCES", 7),
            ("TEMP_RESOURCES", 0),
            ("RESOURCES_USED", 2),
            ("OVERLOAD_LOCKED", 2),
        ]),
        false,
        true,
    );
    assert_eq!(t.cs.overload_locked.get(&1), Some(&2));
    assert_eq!(
        t.game_vm().my_mana,
        Some(5),
        "RESOURCES=7、RESOURCES_USED=2（含过载锁定的 2）时可用法力是 5，不是 3"
    );
}

/// IR-A2-02：解析器须转发 `TEMP_RESOURCES`（硬币 / 激活后临时水晶），否则少报。
#[test]
fn remaining_mana_adds_temp_resources() {
    let mut t = tracker(vec![]);
    t.feed_power_events(
        &player_tags(&[
            ("RESOURCES", 2),
            ("TEMP_RESOURCES", 1),
            ("RESOURCES_USED", 0),
        ]),
        false,
        true,
    );
    assert_eq!(
        t.game_vm().my_mana,
        Some(3),
        "打出幸运币后 RESOURCES=2、TEMP_RESOURCES=1，可用法力应为 3"
    );
}

#[test]
fn remaining_mana_is_unknown_without_temp_or_used() {
    for missing in ["TEMP_RESOURCES", "RESOURCES_USED"] {
        let tags: Vec<_> = [
            ("RESOURCES", 5),
            ("TEMP_RESOURCES", 0),
            ("RESOURCES_USED", 1),
        ]
        .into_iter()
        .filter(|(tag, _)| *tag != missing)
        .collect();
        let mut t = tracker(vec![]);
        t.feed_power_events(&player_tags(&tags), false, true);
        assert_eq!(t.game_vm().my_mana, None, "缺 {missing}");
    }
}

#[test]
fn ai_games_are_not_recorded() {
    let mut t = tracker(vec![]);
    let seen = std::sync::Arc::new(std::sync::Mutex::new(0usize));
    let sink = seen.clone();
    t = t.with_on_match(Box::new(move |_, _| {
        sink.lock().map(|mut n| *n += 1).ok();
    }));
    let mut evs = start();
    evs.push(PowerEvent::GameMeta {
        build_number: None,
        game_type: Some("GT_VS_AI".into()),
        format_type: None,
        scenario_id: None,
    });
    evs.push(PowerEvent::GameOver {
        result: "WON".into(),
        turns: 3,
        my_name: None,
        opp_name: None,
        local_resolved: true,
        log_time: None,
        spectated: None,
    });
    t.feed_power_events(&evs, false, true);
    assert_eq!(seen.lock().map(|n| *n).unwrap_or(99), 0);
}

/// IR2-I-01：同一次游戏启动里先打构筑、再打战棋 / 佣兵。战棋排队不写 Decks.log，追踪器手上仍是
/// 上一局构筑的排队卡组（回到构筑还要用，不清）；但战棋 / 佣兵的战绩落库时 `deckCode` / `deckName`
/// 必须为空——旧实现照写，战棋前四（WON）因此记进这副构筑卡组的战绩。
#[test]
fn battlegrounds_after_constructed_records_no_deck() {
    // 真实 Decks.log 里的一串卡组码（`replay_e2e` 同款，HmDeckstring 解得开）
    const CODE: &str = "AAEBAd7wBBWe+Qan/Aaq/Abl/galhQe0jwfBjweFlQfSlweLmAf8rwePsQfQsgfTsgftsgeEvQem4Aeo4Aer4Afg9gfm9gcDw/wGp+AH++AHAangBwMA";
    let mut t = tracker(vec![])
        .with_decks(Box::new(DecksLogParser::new()))
        .with_deckstring(Box::new(HmDeckstring));
    let seen: Arc<Mutex<Vec<MatchRecord>>> = Arc::default();
    let sink = Arc::clone(&seen);
    t = t.with_on_match(Box::new(move |rec, _| {
        if let Ok(mut v) = sink.lock() {
            v.push(rec);
        }
    }));
    let code_line = format!("I 21:35:10.4 {CODE}");
    t.feed_decks([
        "I 21:35:10.4 Finding Game With Deck:",
        "I 21:35:10.4 ### 我的构筑",
        "I 21:35:10.4 # Deck ID: 1000000001",
        code_line.as_str(),
    ]);
    assert_eq!(t.active_code.as_deref(), Some(CODE), "前提：排队卡组已绑定");

    let games = [
        "GT_RANKED",
        "GT_BATTLEGROUNDS",
        "GT_BATTLEGROUNDS_DUO",
        "GT_MERCENARIES_PVP",
        "GT_CASUAL",
    ];
    for gt in games {
        let mut evs = start();
        evs.push(PowerEvent::GameMeta {
            build_number: None,
            game_type: Some(gt.into()),
            format_type: None,
            scenario_id: None,
        });
        evs.push(PowerEvent::GameOver {
            result: "WON".into(),
            turns: 10,
            my_name: None,
            opp_name: None,
            local_resolved: true,
            log_time: None,
            spectated: None,
        });
        t.feed_power_events(&evs, false, true);
    }

    let got: Vec<(Option<String>, Option<String>, Option<String>)> = seen
        .lock()
        .map(|v| {
            v.iter()
                .map(|r| {
                    (
                        r.game_type.clone(),
                        r.deck_code.clone(),
                        r.deck_name.clone(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(got.len(), games.len(), "每局都落库：{got:?}");
    for (gt, code, name) in &got {
        match gt.as_deref() {
            Some("GT_RANKED" | "GT_CASUAL") => assert_eq!(
                (code.as_deref(), name.as_deref()),
                (Some(CODE), Some("我的构筑")),
                "{gt:?} 照旧带卡组"
            ),
            _ => assert_eq!(
                (code.as_deref(), name.as_deref()),
                (None, None),
                "{gt:?} 不用构筑卡组，不得带上一局的卡组码 / 卡组名"
            ),
        }
    }
    assert_eq!(
        t.active_code.as_deref(),
        Some(CODE),
        "打完战棋 / 佣兵回到构筑，卡组仍绑定（源头只清战绩字段，不解绑）"
    );
}

/// IR2-I-04：卡库还没收录的新英雄皮肤（补丁日 / 商城上新）——战绩的我方 / 对手职业退回英雄实体
/// 自己的 `CLASS` 标签，不再永久记成空（分职业统计进「未知」、职业筛选漏局、对手原型不判）。
#[test]
fn match_record_class_falls_back_to_the_hero_class_tag() {
    let mut t = tracker(vec![]);
    let seen: Arc<Mutex<Vec<MatchRecord>>> = Arc::default();
    let sink = Arc::clone(&seen);
    t = t.with_on_match(Box::new(move |rec, _| {
        if let Ok(mut v) = sink.lock() {
            v.push(rec);
        }
    }));
    let mut evs = start();
    evs.extend([
        PowerEvent::GameMeta {
            build_number: None,
            game_type: Some("GT_RANKED".into()),
            format_type: Some("FT_STANDARD".into()),
            scenario_id: None,
        },
        PowerEvent::Hero {
            player_id: 1,
            hero_card_id: "HERO_08zz".into(),
            card_class: Some("MAGE".into()),
        },
        PowerEvent::Hero {
            player_id: 2,
            hero_card_id: "HERO_01zz".into(),
            card_class: Some("WARRIOR".into()),
        },
        PowerEvent::GameOver {
            result: "WON".into(),
            turns: 10,
            my_name: None,
            opp_name: None,
            local_resolved: true,
            log_time: None,
            spectated: None,
        },
    ]);
    t.feed_power_events(&evs, false, true);
    let got: Vec<(Option<String>, Option<String>)> = seen
        .lock()
        .map(|v| {
            v.iter()
                .map(|r| (r.my_class.clone(), r.opp_class.clone()))
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(
        got,
        vec![(Some("MAGE".to_string()), Some("WARRIOR".to_string()))],
        "卡库查不到英雄卡：职业取日志标签"
    );
}

/// IR2-I-04 的口径：卡库查得到时仍以卡库为准（日志标签只是兜底）。
#[test]
fn hero_class_prefers_the_card_database() {
    let hero = CardData {
        id: "HERO_08".into(),
        dbf_id: 637,
        name: "吉安娜".into(),
        card_type: Some("HERO".into()),
        card_class: Some("MAGE".into()),
        ..CardData::default()
    };
    let mut t = tracker(vec![hero]);
    let mut evs = start();
    evs.push(PowerEvent::Hero {
        player_id: 1,
        hero_card_id: "HERO_08".into(),
        card_class: Some("PRIEST".into()),
    });
    t.feed_power_events(&evs, false, true);
    assert_eq!(t.class_of_player(1).as_deref(), Some("MAGE"));
    assert_eq!(t.game_vm().my_class.as_deref(), Some("MAGE"));
}
