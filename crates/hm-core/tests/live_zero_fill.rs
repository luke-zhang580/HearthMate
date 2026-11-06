//! 现场完整定义省略的 0 值数值标签（Q18 甲的同一条件）。
//!
//! 本局 `CREATE_GAME` 是现场看到的新局、定义是带 cardId 的 FULL / SHOW / CHANGE_ENTITY 时，
//! 客户端不打印值为 0 的标签，缺失即 0；重连快照、合成开局（中途接入）、倒回之后、截断之后与战棋
//! 仍保持未知。

use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::test_support::scenario::{self, card};
use hm_core::tracker::Tracker;

/// 现场开局：定义先于 `GameType` 到达，开局定义的 0 要等排除战棋后才补。
const LIVE_HEAD: &str = "CREATE_GAME
GameEntity EntityID=1
:CARDTYPE=GAME
Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
:CARDTYPE=PLAYER
:HERO_ENTITY=70
Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
:CARDTYPE=PLAYER
:HERO_ENTITY=72";

/// 客户端内重连：重打的 `CREATE_GAME` 头部 STEP 已在对局中。
const RECONNECT_HEAD: &str = "CREATE_GAME
GameEntity EntityID=1
:CARDTYPE=GAME
:STEP=MAIN_ACTION
Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
:CARDTYPE=PLAYER
:HERO_ENTITY=70
Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
:CARDTYPE=PLAYER
:HERO_ENTITY=72";

/// 中途接入：没有 `CREATE_GAME`，由快照头部合成开局。
const SYNTHESIZED_HEAD: &str = "GameEntity EntityID=1
:CARDTYPE=GAME
:STEP=MAIN_ACTION
Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
:CARDTYPE=PLAYER
:HERO_ENTITY=70
Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
:CARDTYPE=PLAYER
:HERO_ENTITY=72";

const RANKED: &str = "G GameType=GT_RANKED
G PlayerID=1, PlayerName=Alice#111
G PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER";

/// 开局手里的任务：目标 6，进度为 0 所以定义里没有 `QUEST_PROGRESS`。
const QUEST_IN_HAND: &str = "+40 QUEST_Q
:p=1
:t=S
:COST=1
:QUEST_PROGRESS_TOTAL=6
:z=HAND";

/// 恐怖的龙蛋式 0/2 随从：定义里没有 `ATK`，先放 SETASIDE 再入场。
const EGG_SUMMONED: &str = "+50 EGG_T
:p=1
:t=M
:COST=1
:HEALTH=2
:z=SETASIDE
@50 z=PLAY";

/// `G ` 开头的是 DebugPrintGame 行，其余按 `scenario::expand` 写成 Power 行。
fn feed(p: &mut PowerLogParser, script: &str) -> Vec<PowerEvent> {
    let mut events = Vec::new();
    for line in script.lines().filter(|l| !l.is_empty()) {
        match line.strip_prefix("G ") {
            Some(game) => scenario::parse(p, &mut events, "Game", game),
            None => scenario::parse(p, &mut events, "Power", &scenario::expand(line)),
        }
    }
    p.end_batch_into(&mut events);
    events
}

/// 定义块在下一条 Power 行到达时才收尾。
fn defined(p: &mut PowerLogParser, definition: &str) -> Vec<PowerEvent> {
    feed(p, &format!("{definition}\n@1 TURN=3"))
}

/// 事件里补出的 0：实体标签记 `"<id> <TAG>"`，玩家标签记 `"p<id> <TAG>"`。
fn zeros(events: &[PowerEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            PowerEvent::EntityTag {
                entity_id,
                tag,
                value: 0,
                ..
            } if matches!(tag.as_str(), "ATK" | "COST" | "ARMOR" | "QUEST_PROGRESS") => {
                Some(format!("{entity_id} {tag}"))
            }
            PowerEvent::PlayerTag {
                player_id,
                tag,
                value: 0,
            } => Some(format!("p{player_id} {tag}")),
            _ => None,
        })
        .collect()
}

fn entity_tag(events: &[PowerEvent], id: i64, name: &str) -> Vec<i64> {
    events
        .iter()
        .filter_map(|e| match e {
            PowerEvent::EntityTag {
                entity_id,
                tag,
                value,
                ..
            } if *entity_id == id && tag == name => Some(*value),
            _ => None,
        })
        .collect()
}

#[track_caller]
fn assert_only(values: &[i64], want: i64) {
    assert!(
        !values.is_empty() && values.iter().all(|v| *v == want),
        "{values:?}"
    );
}

#[test]
fn live_full_definitions_publish_omitted_zeros() {
    let mut p = PowerLogParser::new();
    let mut events = feed(&mut p, LIVE_HEAD);
    events.extend(feed(
        &mut p,
        &format!(
            "{QUEST_IN_HAND}\n+70 HERO_A\n:p=1\n:t=H\n:HEALTH=30\n:z=PLAY\n@1 STEP=BEGIN_MULLIGAN"
        ),
    ));
    assert!(zeros(&events).is_empty(), "GameType 之前不补");

    let opening = zeros(&feed(&mut p, RANKED));
    for zero in [
        "40 QUEST_PROGRESS",
        "70 ARMOR",
        "p1 RESOURCES_USED",
        "p1 RESOURCES",
        "p2 RESOURCES",
        "p2 TEMP_RESOURCES",
        "p1 CURRENT_SPELLPOWER",
    ] {
        assert!(opening.iter().any(|z| z == zero), "{zero}: {opening:?}");
    }
    assert!(!opening.iter().any(|z| z == "40 COST"), "定义里印了费用");

    let events = feed(&mut p, EGG_SUMMONED);
    assert_eq!(entity_tag(&events, 50, "ATK"), vec![0]);
    assert_eq!(entity_tag(&events, 50, "HEALTH"), vec![2]);

    // 0 费法术进手；0 攻武器上场
    let events = defined(&mut p, "+51 SPELL_Z\n:p=1\n:t=S\n:z=HAND");
    assert_only(&entity_tag(&events, 51, "COST"), 0);
    let events = defined(
        &mut p,
        "+52 WEAPON_Z\n:p=1\n:t=W\n:COST=2\n:DURABILITY=2\n:z=PLAY",
    );
    assert_only(&entity_tag(&events, 52, "ATK"), 0);

    // 定义里印了的值不补；CHANGE_ENTITY 省略的攻击覆盖旧身份的攻击
    let events = defined(
        &mut p,
        "+53 MINION_A\n:p=1\n:t=M\n:ATK=3\n:HEALTH=3\n:z=PLAY",
    );
    assert_only(&entity_tag(&events, 53, "ATK"), 3);
    let events = defined(&mut p, "!53 EGG_T\n:p=1\n:t=M\n:COST=1\n:HEALTH=2\n:z=PLAY");
    assert_only(&entity_tag(&events, 53, "ATK"), 0);

    // 隐藏定义（没有 cardId）不是完整定义
    let events = defined(&mut p, "+54\n:p=2\n:z=DECK");
    assert!(zeros(&events).is_empty());
}

fn egg_atk_after(head: &str, middle: &str) -> Vec<i64> {
    let mut p = PowerLogParser::new();
    feed(&mut p, head);
    feed(&mut p, RANKED);
    let events = feed(&mut p, &format!("{middle}\n{EGG_SUMMONED}"));
    entity_tag(&events, 50, "ATK")
}

#[test]
fn zeros_stay_unknown_outside_a_live_start() {
    assert_eq!(egg_atk_after(LIVE_HEAD, ""), vec![0], "对照：现场开局补 0");
    assert!(
        egg_atk_after(RECONNECT_HEAD, ">TRIGGER 1 0\n.").is_empty(),
        "重连快照"
    );
    assert!(
        egg_atk_after(SYNTHESIZED_HEAD, ">TRIGGER 1 0\n.").is_empty(),
        "中途接入"
    );
    assert!(
        egg_atk_after(LIVE_HEAD, ">GAME_RESET 1 0\n.").is_empty(),
        "倒回"
    );
    assert!(
        egg_atk_after(LIVE_HEAD, "@2 USED_REWIND=1").is_empty(),
        "回溯"
    );

    // 截断：宿主重置解析器，之后的内容没有现场开局
    let mut p = PowerLogParser::new();
    feed(&mut p, LIVE_HEAD);
    feed(&mut p, RANKED);
    p.reset();
    feed(&mut p, SYNTHESIZED_HEAD);
    feed(&mut p, RANKED);
    let events = feed(&mut p, &format!(">TRIGGER 1 0\n.\n{EGG_SUMMONED}"));
    assert!(entity_tag(&events, 50, "ATK").is_empty(), "截断");

    let mut p = PowerLogParser::new();
    let mut events = feed(&mut p, LIVE_HEAD);
    events.extend(feed(&mut p, QUEST_IN_HAND));
    events.extend(feed(
        &mut p,
        "G GameType=GT_BATTLEGROUNDS\nG PlayerID=1, PlayerName=Alice#111",
    ));
    events.extend(feed(&mut p, EGG_SUMMONED));
    assert!(zeros(&events).is_empty(), "战棋");
}

/// 开局两位英雄和一张牌库牌，接在玩家定义之后。定义块要等下一条 Power 行才收尾，牌库牌让
/// 第二位英雄在 `GameType` 之前定下来，对手才认得出。
const HEROES: &str = "+70 HERO_A
:p=1
:t=H
:HEALTH=30
:z=PLAY
+72 HERO_B
:p=2
:t=H
:HEALTH=30
:z=PLAY
+80
:p=2
:z=DECK";

fn player_mana_zeros(events: &[PowerEvent]) -> Vec<String> {
    zeros(events)
        .into_iter()
        .filter(|z| z.ends_with(" RESOURCES"))
        .collect()
}

/// 玩家只在 `CREATE_GAME` 里定义；倒回 / 回溯不会重发玩家定义，和其他实体共用的闩锁由
/// [`zeros_stay_unknown_outside_a_live_start`] 覆盖。
#[test]
fn player_mana_stays_unknown_outside_a_live_start() {
    let opening = |p: &mut PowerLogParser, head: &str, game: &str| {
        let mut events = feed(p, &format!("{head}\n{HEROES}"));
        events.extend(feed(p, game));
        player_mana_zeros(&events)
    };
    let fresh = |head: &str| opening(&mut PowerLogParser::new(), head, RANKED);
    assert_eq!(fresh(LIVE_HEAD), ["p1 RESOURCES", "p2 RESOURCES"], "对照");
    assert!(fresh(RECONNECT_HEAD).is_empty(), "重连快照");
    assert!(fresh(SYNTHESIZED_HEAD).is_empty(), "中途接入");

    let mut p = PowerLogParser::new();
    opening(&mut p, LIVE_HEAD, RANKED);
    p.reset();
    assert!(opening(&mut p, SYNTHESIZED_HEAD, RANKED).is_empty(), "截断");

    let battlegrounds = "G GameType=GT_BATTLEGROUNDS\nG PlayerID=1, PlayerName=Alice#111";
    assert!(
        opening(&mut PowerLogParser::new(), LIVE_HEAD, battlegrounds).is_empty(),
        "战棋"
    );
}

/// 留牌阶段双方法力：现场开局显示 0，第一回合水晶到了照常更新。
fn mana_through_the_mulligan(head: &str, chunk: usize) -> Vec<(Option<i64>, Option<i64>)> {
    let steps = [
        format!("{head}\n{HEROES}"),
        RANKED.to_owned(),
        "@1 STEP=BEGIN_MULLIGAN".to_owned(),
        "@1 STEP=MAIN_READY\n@1 TURN=1\n@2 RESOURCES=1\n@1 STEP=MAIN_ACTION".to_owned(),
    ];
    let mut t = scenario::empty(cards());
    t.now = Box::new(|| 36_000_000);
    let mut p = PowerLogParser::new();
    let mut shown = Vec::new();
    for step in steps {
        let lines: Vec<&str> = step.lines().collect();
        for batch in lines.chunks(chunk) {
            t.feed_power_events(&feed(&mut p, &batch.join("\n")), false, true);
        }
        let vm = t.game_vm();
        shown.push((vm.my_mana, vm.opp_mana));
    }
    shown
}

#[test]
fn live_mulligan_shows_zero_mana_until_the_first_crystal() {
    for chunk in [1, usize::MAX] {
        assert_eq!(
            mana_through_the_mulligan(LIVE_HEAD, chunk),
            [
                (None, None),
                (Some(0), Some(0)),
                (Some(0), Some(0)),
                (Some(1), Some(0)),
            ],
            "chunk {chunk}"
        );
        let snapshot = mana_through_the_mulligan(SYNTHESIZED_HEAD, chunk);
        assert_eq!(snapshot[1], (None, None), "中途接入 chunk {chunk}");
        assert_eq!(
            snapshot[3].0, None,
            "中途接入：水晶到了，临时与已用水晶仍未知，剩余法力不出 chunk {chunk}"
        );
    }
}

fn cards() -> Vec<CardData> {
    vec![
        CardData {
            mechanics: Some(vec!["QUEST".into()]),
            ..card("QUEST_Q", 9, "SPELL")
        },
        card("EGG_T", 10, "MINION"),
    ]
}

/// 开局到任务入场、龙蛋入场的整段日志。
fn opening(head: &str) -> String {
    format!(
        "{head}\n{QUEST_IN_HAND}\n{RANKED}\n@1 STEP=MAIN_READY\n@1 TURN=3\n@40 z=SECRET\n{EGG_SUMMONED}"
    )
}

fn replay(script: &str, chunk: usize) -> Tracker {
    let mut t = scenario::empty(cards());
    t.now = Box::new(|| 36_000_000);
    let mut p = PowerLogParser::new();
    let lines: Vec<&str> = script.lines().collect();
    for batch in lines.chunks(chunk) {
        let events = feed(&mut p, &batch.join("\n"));
        t.feed_power_events(&events, false, true);
    }
    t
}

fn egg_atk_hp(t: &Tracker) -> Option<String> {
    t.board_vm()?
        .mine
        .into_iter()
        .find(|m| m.entity_id == Some(50))?
        .atk_hp
}

fn quest_progress(t: &Tracker) -> Option<(Option<i64>, Option<i64>)> {
    t.effects_vm()?
        .mine
        .into_iter()
        .find(|e| e.card_id == "QUEST_Q")
        .map(|e| (e.progress, e.total))
}

#[test]
fn live_zeros_reach_the_board_and_quest_rows() {
    for chunk in [1, usize::MAX] {
        let t = replay(&opening(LIVE_HEAD), chunk);
        assert_eq!(egg_atk_hp(&t).as_deref(), Some("0/2"), "chunk {chunk}");
        assert_eq!(
            quest_progress(&t),
            Some((Some(0), Some(6))),
            "chunk {chunk}"
        );
    }
}

#[test]
fn snapshot_games_keep_the_unknown_rows() {
    for chunk in [1, usize::MAX] {
        let t = replay(&opening(SYNTHESIZED_HEAD), chunk);
        assert_eq!(egg_atk_hp(&t).as_deref(), Some("?/2"), "chunk {chunk}");
        assert_eq!(quest_progress(&t), Some((None, None)), "chunk {chunk}");
    }
}
