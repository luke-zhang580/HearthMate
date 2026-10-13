//! Power.log 解析器的本地玩家解析（CR-09）。
//!
//! 好友局双方都有真名、本地是 2 号位时，真实日志的行序是「调度期揭示先于 DebugPrintGame 的名字」：
//! 揭示先把本地锁成 2（弱启发），第一个名字是 1 号位的（与本地不符，什么也不做），第二个名字
//! 到达时双名齐了、旧实现直接 return → `local_via_names` 永远是 false，战绩永远不记。

use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;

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

/// CR-09：真实行序（CREATE_GAME 内揭示 → BEGIN_MULLIGAN → 名字；见真实夹具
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

/// CR-09 对照：本地 1 号位的同一行序原本就能记（名字 1 号先到、与揭示一致即升级）。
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

/// CR-09 回归护栏：名字先到（旧行序）时交叉校验冲突仍然不记战绩（L-01 不变）。
#[test]
fn names_first_then_conflicting_reveal_still_blocks_recording() {
    let setup: &[&str] = &[MULLIGAN];
    let events = run(&[HEAD, META, NAMES, setup, REVEAL_P2, TAIL]);
    let (result, _, local_resolved) = game_over(&events);
    assert_eq!(result, "WON", "胜负按证据方");
    assert!(!local_resolved);
}

/// CR-46：我方打出的 ZONE=PLAY 延迟到 BLOCK_END 才发；块内嵌套了对手奥秘的 TRIGGER 时，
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
    let flags: Vec<(String, Option<bool>, bool)> = events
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
        vec![("PLAY".to_string(), Some(true), true)],
        "挂起的打出带奥秘已响应标记"
    );
}

/// IR2-I-04：英雄实体自己的 `CLASS` 标签随 `Hero` 事件转发（名字与数值两种写法都认；
/// 战棋英雄的 `NEUTRAL` 不转发），追踪器在卡库查不到英雄卡时拿它定职业。
#[test]
fn hero_event_carries_the_hero_class_tag() {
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
}

/// wp17 I-1：天梯局 DebugPrintGame 只打印本地一人的 BattleTag（对手 `UNKNOWN HUMAN PLAYER`），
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
