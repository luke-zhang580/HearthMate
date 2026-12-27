//! Power.log 解析器的本地玩家解析。
//!
//! 好友局双方都有真名、本地是 2 号位时，真实日志的行序是「调度期揭示先于 DebugPrintGame 的名字」：
//! 揭示先把本地锁成 2（弱启发），第一个名字是 1 号位的（与本地不符，什么也不做），第二个名字
//! 到达时双名齐了、旧实现直接 return → `local_via_names` 永远是 false，战绩永远不记。

use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;

const HEAD: &[&str] = &[
    "D 10:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -     GameEntity EntityID=1",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -         tag=CARDTYPE value=GAME",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -         tag=ZONE value=PLAY",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -     Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -         tag=CONTROLLER value=1",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -         tag=CARDTYPE value=PLAYER",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -         tag=HERO_ENTITY value=10",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -     Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -         tag=CONTROLLER value=2",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -         tag=CARDTYPE value=PLAYER",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -         tag=HERO_ENTITY value=11",
    "D 10:00:00.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=10 CardID=HERO_08",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=HERO",
    "D 10:00:00.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=11 CardID=HERO_01",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=HERO",
    "D 10:00:00.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=INVALID",
    "D 10:00:00.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=30 CardID=",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=INVALID",
];

/// 本地（2 号位）起手揭示。
const REVEAL_P2: &[&str] = &[
    "D 10:00:00.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=30 zone=DECK zonePos=0 cardId= player=2] CardID=CS2_029",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
];

const META: &[&str] = &[
    "D 10:00:00.0000000 GameState.DebugPrintGame() - BuildNumber=244584",
    "D 10:00:00.0000000 GameState.DebugPrintGame() - GameType=GT_VS_FRIEND",
    "D 10:00:00.0000000 GameState.DebugPrintGame() - FormatType=FT_STANDARD",
];

const NAMES: &[&str] = &[
    "D 10:00:00.0000000 GameState.DebugPrintGame() - PlayerID=1, PlayerName=Alice#111",
    "D 10:00:00.0000000 GameState.DebugPrintGame() - PlayerID=2, PlayerName=Bob#222",
];

const MULLIGAN: &str =
    "D 10:00:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN";

const TAIL: &[&str] = &[
    "D 10:00:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY",
    "D 10:00:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=3",
    "D 10:00:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=Alice#111 tag=PLAYSTATE value=LOST ",
    "D 10:00:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=Bob#222 tag=PLAYSTATE value=WON ",
    "D 10:00:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE",
];

fn run(parts: &[&[&str]]) -> Vec<PowerEvent> {
    let mut p = PowerLogParser::new();
    let mut out = Vec::new();
    for part in parts {
        for line in *part {
            p.handle_line_into(line, &mut out);
        }
    }
    out
}

#[test]
fn anonymous_mulligan_binds_a_late_name_only_to_one_observed_controller() {
    let picked = "D 10:00:01.0000000 GameState.DebugPrintEntitiesChosen() - id=7 Player=Alice#111 EntitiesCount=0";
    let offers = [
        "D 10:00:00.0000000 GameState.DebugPrintEntityChoices() - id=7 Player=UNKNOWN HUMAN PLAYER TaskList= ChoiceType=MULLIGAN CountMin=0 CountMax=3",
        "D 10:00:00.0000000 GameState.DebugPrintEntityChoices() -   Entities[0]=[entityName=Card id=201 zone=DECK zonePos=0 cardId= player=1]",
    ];
    let conflict = "D 10:00:00.0000000 GameState.DebugPrintEntityChoices() -   Entities[1]=[entityName=Card id=202 zone=DECK zonePos=0 cardId= player=2]";
    let names = |records: Vec<PowerEvent>| {
        records
            .into_iter()
            .filter_map(|ev| match ev {
                PowerEvent::PlayerName { player_id, name } => Some((player_id, name)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(run(&[HEAD, &offers, &[picked]])),
        [(1, "Alice#111".to_owned())]
    );
    assert!(names(run(&[HEAD, &offers, &[conflict, picked]])).is_empty());
}

fn game_over(events: &[PowerEvent]) -> (String, Option<String>, bool) {
    events
        .iter()
        .find_map(|e| match e {
            PowerEvent::GameOver {
                result,
                my_name,
                local_resolved,
                ..
            } => Some((result.clone(), my_name.clone(), *local_resolved)),
            _ => None,
        })
        .expect("有 GameOver")
}

fn local_player(events: &[PowerEvent]) -> i64 {
    events
        .iter()
        .find_map(|e| match e {
            PowerEvent::LocalPlayer { player_id, .. } => Some(*player_id),
            _ => None,
        })
        .expect("有 LocalPlayer")
}

/// 真实行序（CREATE_GAME 内揭示 → BEGIN_MULLIGAN → 名字；见真实夹具
/// `real-arena-underground-2026-09-10` 第 362 / 495 / 501 行），本地 2 号位的好友局必须能记战绩。
#[test]
fn friendly_game_as_player_two_with_reveal_before_names_is_recorded() {
    let setup: &[&str] = &[MULLIGAN];
    let events = run(&[HEAD, REVEAL_P2, setup, META, NAMES, TAIL]);
    assert_eq!(local_player(&events), 2, "揭示锁定本地 = 2");
    let (result, my_name, local_resolved) = game_over(&events);
    assert_eq!(result, "WON");
    assert_eq!(my_name.as_deref(), Some("Bob#222"));
    assert!(local_resolved, "揭示证据在前、名字在后且本地槽被命名：可信");
}

/// 对照：本地 1 号位的同一行序原本就能记（名字 1 号先到、与揭示一致即升级）。
#[test]
fn friendly_game_as_player_one_with_reveal_before_names_is_recorded() {
    let reveal_p1: &[&str] = &[
        "D 10:00:00.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=CS2_029",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
    ];
    let setup: &[&str] = &[MULLIGAN];
    let events = run(&[HEAD, reveal_p1, setup, META, NAMES, TAIL]);
    assert_eq!(local_player(&events), 1);
    let (result, _, local_resolved) = game_over(&events);
    assert_eq!(result, "LOST");
    assert!(local_resolved);
}

/// 回归护栏：名字先到（旧行序）时交叉校验冲突仍然不记战绩。
#[test]
fn names_first_then_conflicting_reveal_still_blocks_recording() {
    let setup: &[&str] = &[MULLIGAN];
    let events = run(&[HEAD, META, NAMES, setup, REVEAL_P2, TAIL]);
    let (result, _, local_resolved) = game_over(&events);
    assert_eq!(result, "WON", "胜负按证据方");
    assert!(!local_resolved);
}

/// 我方打出的 ZONE=PLAY 延迟到 BLOCK_END 才发；块内嵌套了对手奥秘的 TRIGGER 时，
/// 这条区移动带 `secret_triggered_in_play`。
#[test]
fn nested_secret_trigger_marks_the_pending_play() {
    let play: &[&str] = &[
        "D 10:00:00.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=40 CardID=CS2_029",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
        "D 10:00:00.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=41 CardID=",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=ZONE value=SECRET",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
        "D 10:00:00.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=PLAY Entity=40 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=40 tag=ZONE value=PLAY ",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     BLOCK_START BlockType=TRIGGER Entity=41 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -         SHOW_ENTITY - Updating Entity=41 CardID=EX1_287",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -             tag=ZONE value=GRAVEYARD",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     BLOCK_END",
        "D 10:00:00.0000000 GameState.DebugPrintPower() - BLOCK_END",
    ];
    let mulligan_done: &[&str] = &[
        MULLIGAN,
        "D 10:00:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY",
    ];
    let events = run(&[HEAD, META, NAMES, mulligan_done, play]);
    let flags: Vec<(String, bool, bool)> = events
        .iter()
        .filter_map(|e| match e {
            PowerEvent::Zone {
                entity_id: 40,
                to,
                secret_triggered_in_play,
                being_played,
                ..
            } if to == "PLAY" => Some((to.clone(), *secret_triggered_in_play, *being_played)),
            _ => None,
        })
        .collect();
    assert_eq!(
        flags,
        vec![("PLAY".to_string(), true, true)],
        "挂起的打出带奥秘已响应标记"
    );
}

/// 命名 / 数值标签都进入语义视图：英雄 CLASS 供职业兜底，任务进度进入 effects VM。
#[test]
fn named_and_numeric_tags_reach_hero_and_quest_views() {
    let hero_lines: &[&str] = &[
        "D 10:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     GameEntity EntityID=1",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -         tag=CARDTYPE value=GAME",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -         tag=HERO_ENTITY value=10",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -         tag=HERO_ENTITY value=11",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     Player EntityID=4 PlayerID=3 GameAccountId=[hi=1 lo=4]",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -         tag=HERO_ENTITY value=12",
        "D 10:00:00.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=10 CardID=HERO_08zz",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=HERO",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=CLASS value=MAGE",
        "D 10:00:00.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=11 CardID=HERO_01zz",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=HERO",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=199 value=10",
        "D 10:00:00.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=12 CardID=TB_BaconShop_HERO_01",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=3",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=HERO",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=CLASS value=NEUTRAL",
        "D 10:00:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN",
    ];
    let events = run(&[hero_lines]);
    let heroes: Vec<(i64, String, Option<String>)> = events
        .iter()
        .filter_map(|e| match e {
            PowerEvent::Hero {
                player_id,
                hero_card_id,
                card_class,
            } => Some((*player_id, hero_card_id.clone(), card_class.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        heroes,
        vec![
            (1, "HERO_08zz".to_string(), Some("MAGE".to_string())),
            (2, "HERO_01zz".to_string(), Some("WARRIOR".to_string())),
            (3, "TB_BaconShop_HERO_01".to_string(), None),
        ]
    );

    for (progress, total) in [("QUEST_PROGRESS", "QUEST_PROGRESS_TOTAL"), ("534", "535")] {
        let quest_lines = [
            "FULL_ENTITY - Creating ID=50 CardID=UNG_028".to_owned(),
            "    tag=CONTROLLER value=1".to_owned(),
            "    tag=CARDTYPE value=SPELL".to_owned(),
            "    tag=ZONE value=SECRET".to_owned(),
            format!("    tag={total} value=7"),
            format!("TAG_CHANGE Entity=50 tag={progress} value=3"),
        ]
        .map(|line| format!("D 10:00:01.0000000 GameState.DebugPrintPower() - {line}"));
        let quest_refs: Vec<&str> = quest_lines.iter().map(String::as_str).collect();
        let events = run(&[hero_lines, &quest_refs]);
        let cards = MapCardsDb::from_cards([hm_core::cards_db::CardData {
            id: "UNG_028".into(),
            name: "Open the Waygate".into(),
            card_type: Some("SPELL".into()),
            mechanics: Some(vec!["QUEST".into()]),
            ..Default::default()
        }]);
        let mut tracker = Tracker::new(Box::new(cards));
        tracker.feed_power_events(&events, false, false);
        tracker.on_power(&PowerEvent::LocalPlayer {
            player_id: 1,
            name: None,
        });
        let vm = tracker.effects_vm().expect("任务应出现在持续物面板");
        assert_eq!(vm.mine.len(), 1);
        assert_eq!(vm.mine[0].kind, hm_contract::types::EffectKind::Quest);
        assert_eq!(vm.mine[0].card_id, "UNG_028");
        assert_eq!(
            (vm.mine[0].progress, vm.mine[0].total),
            (Some(3), Some(7)),
            "{progress}/{total}"
        );
    }
}

/// 天梯局 DebugPrintGame 只打印本地一人的 BattleTag（对手 `UNKNOWN HUMAN PLAYER`），
/// 对手名字是调度期 `TAG_CHANGE` 引用时认领的。认领之后调度期再揭示一张对手牌库牌（开局效果等）
/// 不是「双名局」的反证：旧口径把认领也数成双名，判冲突、整局不记且结果按对手给。
#[test]
fn ranked_mulligan_reveal_of_opponent_card_keeps_the_record() {
    let meta_ranked: &[&str] = &[
        "D 10:00:00.0000000 GameState.DebugPrintGame() - GameType=GT_RANKED",
        "D 10:00:00.0000000 GameState.DebugPrintGame() - FormatType=FT_WILD",
    ];
    let names_ranked: &[&str] = &[
        "D 10:00:00.0000000 GameState.DebugPrintGame() - PlayerID=1, PlayerName=UNKNOWN HUMAN PLAYER",
        "D 10:00:00.0000000 GameState.DebugPrintGame() - PlayerID=2, PlayerName=Bob#222",
    ];
    let mulligan_opp: &[&str] = &[
        MULLIGAN,
        // 对手 BattleTag 首次出现：认领 1 号位
        "D 10:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=Alice#111 tag=MULLIGAN_STATE value=INPUT",
        // 调度期揭示对手牌库里的一张牌（开局效果）
        "D 10:00:02.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=GIL_826",
        "D 10:00:02.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
    ];
    // 2026 真实行序（揭示先于名字）与名字先到的旧行序都要能记
    for parts in [
        [
            HEAD,
            REVEAL_P2,
            meta_ranked,
            names_ranked,
            mulligan_opp,
            TAIL,
        ],
        [
            HEAD,
            meta_ranked,
            names_ranked,
            REVEAL_P2,
            mulligan_opp,
            TAIL,
        ],
    ] {
        let events = run(&parts);
        assert_eq!(local_player(&events), 2);
        let (result, my_name, local_resolved) = game_over(&events);
        assert_eq!(result, "WON", "胜负按本地（Bob）给，不按被揭示的对手");
        assert_eq!(my_name.as_deref(), Some("Bob#222"));
        assert!(local_resolved, "对手名字是认领来的，不是双名局：照常记战绩");
    }
}

/* ───────────── 真机缺陷 #7 / #8：唯一真名压过弱启发 ───────────── */

/// 开局阶段揭示一张对手（1 号位）控制的牌进手牌——假想的错锁来源（开局效果等）。
const REVEAL_P1_OPP: &[&str] = &[
    "D 10:00:00.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=GIL_826",
    "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
];

/// `CREATE_GAME` 块收尾（真实金标第 495 行 `NEXT_STEP`）：关闭最后一个揭示块，名字行在它之后。
const NEXT_STEP: &[&str] = &[
    "D 10:00:00.0000000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=1 tag=NEXT_STEP value=BEGIN_MULLIGAN ",
];

const META_RANKED: &[&str] = &[
    "D 10:00:00.0000000 GameState.DebugPrintGame() - BuildNumber=254477",
    "D 10:00:00.0000000 GameState.DebugPrintGame() - GameType=GT_RANKED",
    "D 10:00:00.0000000 GameState.DebugPrintGame() - FormatType=FT_WILD",
];

/// 天梯：只打印本地（2 号位）一人的 BattleTag。
const NAMES_RANKED: &[&str] = &[
    "D 10:00:00.0000000 GameState.DebugPrintGame() - PlayerID=1, PlayerName=UNKNOWN HUMAN PLAYER",
    "D 10:00:00.0000000 GameState.DebugPrintGame() - PlayerID=2, PlayerName=Bob#222",
];

/// 一个解析器顺序喂完各段：返回（各段的事件、诊断）。
fn run_parts(parts: &[&[&str]]) -> (Vec<Vec<PowerEvent>>, Vec<String>) {
    let mut p = PowerLogParser::new();
    let mut per_part = Vec::new();
    for part in parts {
        let mut out = Vec::new();
        for line in *part {
            p.handle_line_into(line, &mut out);
        }
        per_part.push(out);
    }
    (per_part, p.take_diag_notes())
}

fn local_players(events: &[PowerEvent]) -> Vec<(i64, Option<String>)> {
    events
        .iter()
        .filter_map(|e| match e {
            PowerEvent::LocalPlayer { player_id, name } => Some((*player_id, name.clone())),
            _ => None,
        })
        .collect()
}

fn tracker_fed(events: &[PowerEvent]) -> Tracker {
    let mut t = Tracker::new(Box::new(MapCardsDb::from_cards(Vec::new())))
        .with_now(Box::new(|| 1_789_819_200_000));
    t.feed_power_events(events, false, false);
    t
}

/// 真机缺陷 #7 / #8（2026-10-14 首局狂野天梯，本地 = 2 号位后手）：2026 行序下起手揭示先于
/// DebugPrintGame 的名字；开局阶段若先揭示了一张对手的牌，弱启发把本地锁成 1 号位，唯一真名
/// 却是 2 号位。旧实现名字永远纠正不回来：我方起手被画进对手手牌，终局又「仅弱启发」不记战绩。
/// 现在唯一真名压过弱启发、`localPlayer` 压到名字到达后才发（只发一次、发的就是更正后的），
/// tracker 从头按 2 号位归属，对手手牌里没有我方起手。
#[test]
fn ranked_unique_name_overrides_weak_lock_on_opponent_reveal() {
    let mulligan: &[&str] = &[MULLIGAN];
    let (parts, notes) = run_parts(&[
        HEAD,
        REVEAL_P1_OPP,
        REVEAL_P2,
        NEXT_STEP,
        META_RANKED,
        NAMES_RANKED,
        mulligan,
        TAIL,
    ]);
    let all: Vec<PowerEvent> = parts.iter().flatten().cloned().collect();
    assert_eq!(
        local_players(&all),
        vec![(2, Some("Bob#222".to_owned()))],
        "只发一次、发的是唯一真名者"
    );
    let named_at = all
        .iter()
        .position(|e| matches!(e, PowerEvent::PlayerName { player_id: 2, .. }))
        .expect("有 2 号位 PlayerName");
    let local_at = all
        .iter()
        .position(|e| matches!(e, PowerEvent::LocalPlayer { .. }))
        .expect("有 LocalPlayer");
    assert!(local_at > named_at, "弱启发的 localPlayer 压到名字之后才发");
    let (result, my_name, local_resolved) = game_over(&all);
    assert_eq!(result, "WON", "胜负按 2 号位（Bob）给");
    assert_eq!(my_name.as_deref(), Some("Bob#222"));
    assert!(local_resolved, "唯一真名确认后照常记战绩");
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0].contains("弱启发锁定的本地玩家 1 与唯一真名玩家 2 不一致，改认后者"),
        "{notes:?}"
    );
    assert!(
        notes[0].contains("锁定来源：实体 20 GIL_826 区 HAND 阶段 setup"),
        "{notes:?}"
    );
    assert!(!notes[0].contains("Bob"), "诊断不得含玩家名：{notes:?}");

    // 调度期（终局前）的 tracker 视图：我方起手不在对手手牌里，本地已解析
    let until_mulligan: Vec<PowerEvent> = parts[..7].iter().flatten().cloned().collect();
    let t = tracker_fed(&until_mulligan);
    let opp_hand = t.opp_vm().hand;
    assert!(
        opp_hand
            .iter()
            .all(|c| c.card_id.as_deref() != Some("CS2_029")),
        "我方起手不得出现在对手手牌：{opp_hand:?}"
    );
    assert_ne!(t.game_vm().local_unresolved, Some(true));
}

/// 名字之前已打印 GameType（弱启发不压着、已先发出）时仍按唯一真名更正：补发一次
/// `localPlayer`，诊断注明已先发出；tracker 无法重建此前的归属，置冲突位让 GameVM 提示。
#[test]
fn late_unique_name_correction_after_emitted_weak_lock() {
    let mulligan: &[&str] = &[MULLIGAN];
    let (parts, notes) = run_parts(&[
        HEAD,
        META_RANKED,
        REVEAL_P1_OPP,
        REVEAL_P2,
        NEXT_STEP,
        NAMES_RANKED,
        mulligan,
        TAIL,
    ]);
    let all: Vec<PowerEvent> = parts.iter().flatten().cloned().collect();
    let locals: Vec<i64> = local_players(&all).into_iter().map(|(p, _)| p).collect();
    assert_eq!(locals, vec![1, 2], "先发弱启发、再补发更正");
    let (result, _, local_resolved) = game_over(&all);
    assert_eq!(result, "WON");
    assert!(local_resolved);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("已先发出"), "{notes:?}");
    let until_mulligan: Vec<PowerEvent> = parts[..7].iter().flatten().cloned().collect();
    let t = tracker_fed(&until_mulligan);
    assert_eq!(t.game_vm().local_unresolved, Some(true), "本局视图可能不准");
}

/// 好友局（双名）的 2026 行序：第一个名字行只有 1 号位真名时不得误判「唯一」而改认，
/// 揭示锁定的 2 号位由第二个名字确认。
#[test]
fn friendly_first_name_line_does_not_trigger_unique_override() {
    let mulligan: &[&str] = &[MULLIGAN];
    let (parts, notes) = run_parts(&[HEAD, REVEAL_P2, NEXT_STEP, META, NAMES, mulligan, TAIL]);
    let all: Vec<PowerEvent> = parts.iter().flatten().cloned().collect();
    let locals: Vec<i64> = local_players(&all).into_iter().map(|(p, _)| p).collect();
    assert_eq!(locals, vec![2]);
    let (result, my_name, local_resolved) = game_over(&all);
    assert_eq!(result, "WON");
    assert_eq!(my_name.as_deref(), Some("Bob#222"));
    assert!(local_resolved);
    assert!(notes.is_empty(), "{notes:?}");
}

/// 观战不改认：被揭示的是被观战者，唯一真名口径不适用；仍不记战绩。
#[test]
fn spectating_keeps_weak_lock_without_override() {
    let spectate: &[&str] =
        &["D 09:59:59.0000000 ================== Begin Spectating 1st player =================="];
    let mulligan: &[&str] = &[MULLIGAN];
    let (parts, notes) = run_parts(&[
        spectate,
        HEAD,
        REVEAL_P1_OPP,
        REVEAL_P2,
        NEXT_STEP,
        META_RANKED,
        NAMES_RANKED,
        mulligan,
        TAIL,
    ]);
    let all: Vec<PowerEvent> = parts.iter().flatten().cloned().collect();
    let locals: Vec<i64> = local_players(&all).into_iter().map(|(p, _)| p).collect();
    assert_eq!(locals, vec![1], "开局阶段结束时按弱启发发出");
    let (_, _, local_resolved) = game_over(&all);
    assert!(!local_resolved);
    assert!(notes.is_empty(), "{notes:?}");
}

/// 真机 2026-12-07 回归：开局阶段对手的 `JAIL_430` / `JAIL_397` 在 `ZONE=DECK` 被揭示（先于本地起手 `ZONE=HAND`），
/// 天梯与双名好友局均不得把对手误锁为本地玩家，也不得产生弱启发改认诊断。
#[test]
fn opponent_setup_deck_reveal_jail430_and_jail397_never_mislocks_local_player() {
    let opp_deck_reveals: &[&str] = &[
        "D 10:00:00.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=JAIL_430",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
        "D 10:00:00.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=JAIL_397",
        "D 10:00:00.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
    ];
    let mulligan: &[&str] = &[MULLIGAN];

    // 1) 天梯局：零弱启发冲突诊断，直接由本地起手 HAND 与唯一真名锁定 2 号位
    let (ranked_parts, ranked_notes) = run_parts(&[
        HEAD,
        opp_deck_reveals,
        REVEAL_P2,
        NEXT_STEP,
        META_RANKED,
        NAMES_RANKED,
        mulligan,
        TAIL,
    ]);
    let ranked_all: Vec<PowerEvent> = ranked_parts.iter().flatten().cloned().collect();
    assert_eq!(
        local_players(&ranked_all),
        vec![(2, Some("Bob#222".to_owned()))]
    );
    let (res, my_name, resolved) = game_over(&ranked_all);
    assert_eq!(
        (res.as_str(), my_name.as_deref(), resolved),
        ("WON", Some("Bob#222"), true)
    );
    assert!(
        ranked_notes.is_empty(),
        "对手 setup DECK 揭示不得触发弱启发冲突告警：{ranked_notes:?}"
    );

    // 2) 双名好友局（揭示先于名字，以及名字先于调度期 DECK 揭示）：均稳定锁定 2 号位并正常记战绩
    let (friendly_parts, friendly_notes) = run_parts(&[
        HEAD,
        opp_deck_reveals,
        REVEAL_P2,
        NEXT_STEP,
        META,
        NAMES,
        mulligan,
        TAIL,
    ]);
    let friendly_all: Vec<PowerEvent> = friendly_parts.iter().flatten().cloned().collect();
    assert_eq!(local_player(&friendly_all), 2);
    let (f_res, f_name, f_resolved) = game_over(&friendly_all);
    assert_eq!(
        (f_res.as_str(), f_name.as_deref(), f_resolved),
        ("WON", Some("Bob#222"), true)
    );
    assert!(friendly_notes.is_empty(), "{friendly_notes:?}");
}
