//! 第十二轮 L14（复审 H-152）：本局历史有缺口之后，按事件累计的计数徽章不出。
//!
//! 三条缺口路径都走解析器的真实产出（场景行 → [`PowerLogParser`] → [`Tracker`]，写法同 `reconnect_replay.rs` /
//! D-57 的 `l10_history_gap.rs`）：客户端内重连（同一局重打 CREATE_GAME + 全量快照）、离场后重连（`on_scene` 存
//! 快照并清场，重连时经 `reconnect.rs` 的快照恢复路径还原历史）、中途接入（没有快照，CREATE_GAME 头已是
//! MAIN_ACTION）。门在 `counters/badges.rs` 的 `hidden_by_history_gap`（`BadgeInput::history_gap`，由
//! `Tracker::history_gap` 给），分类表在 `counters.rs` 的 `reads_history`：
//!
//! - 整局累计（阵亡 `died`、抽牌……）：缺口之后整局不出，连 Always 也不出；
//! - 回合窗口（本回合出牌 `played`、本 / 上回合法术 `spells`……）：缺口止于第 g 回合，g+2 之后（两侧各再走完一个
//!   回合）才重新可信；
//! - 玩家标签（法力上限 `maxResources`、英雄技能次数 `heroPower`、疲劳 `fatigue`……）：快照原样带回，不受影响、照常更新。

use hm_contract::ipc::CounterSide;
use hm_core::cards_db::CardData;
use hm_core::counters::badges::{counter_badges, BadgeInput, BadgeSettings, HistoryGap};
use hm_core::counters::{default_counter_modes, CounterSideModes, CounterVis, SpecialCounterId};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{self, dealt, header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use std::path::PathBuf;

use SpecialCounterId as C;

const MINE: CounterSide = CounterSide::Mine;
const OPP: CounterSide = CounterSide::Opp;

/* ─────────────── 替身 ─────────────── */

/// 仓库规则表：玩家标签 → 计数器的映射（`specialCounters.json` 的 `playerCounterTags`）从这里来。
fn repo_rules() -> RuleSet {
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
    rules
}

fn card(id: &str, dbf_id: i64, card_type: &str, klass: &str) -> CardData {
    CardData {
        id: id.into(),
        dbf_id,
        name: format!("卡{id}"),
        cost: 2,
        card_type: Some(card_type.into()),
        card_class: Some(klass.into()),
        collectible: true,
        ..CardData::default()
    }
}

/// 我方法师（HERO_08）、对手战士（HERO_01）、一张白板随从、一张法术。
fn cards() -> Vec<CardData> {
    vec![
        card("HERO_08", 637, "HERO", "MAGE"),
        card("HERO_01", 7, "HERO", "WARRIOR"),
        card("M_1", 104, "MINION", "NEUTRAL"),
        card("S_1", 105, "SPELL", "MAGE"),
    ]
}

fn tracker() -> Tracker {
    let db = MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        ..MapCardsDb::from_cards(cards())
    };
    Tracker::new(Box::new(db))
        .with_now(Box::new(|| 1_789_819_200_000))
        .with_rules(Box::new(repo_rules()))
}

/* ─────────────── 日志行工具（与 `reconnect_replay.rs` 同口径） ─────────────── */

fn feed(t: &mut Tracker, evs: &[PowerEvent]) {
    t.feed_power_events(evs, false, true);
}

fn local_player() -> PowerEvent {
    PowerEvent::LocalPlayer {
        player_id: 1,
        name: Some("Me#1".into()),
    }
}

fn heroes() -> [PowerEvent; 2] {
    [
        PowerEvent::Hero {
            player_id: 1,
            hero_card_id: "HERO_08".into(),
            card_class: Some("MAGE".into()),
        },
        PowerEvent::Hero {
            player_id: 2,
            hero_card_id: "HERO_01".into(),
            card_class: Some("WARRIOR".into()),
        },
    ]
}

/// 定义块最后一行是续行时补一条 STEP，让解析器封口。
fn close_def(text: &str) -> String {
    let last = text
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("");
    if last.starts_with(':') || last.starts_with(['+', '~', '!', '%']) {
        format!("{}\n@1 STEP=MAIN_ACTION", text.trim_end())
    } else {
        text.to_string()
    }
}

/// 场景行经解析器喂给 tracker（一批）。
fn log(t: &mut Tracker, p: &mut PowerLogParser, text: &str) {
    feed(t, &scenario::lines(p, &close_def(text)));
}

/// 开一局到第 3 回合（我方回合），本地 = 1、对手 = 2；`deal` 的实体在开局发牌期建好。
fn begun(t: &mut Tracker, deal: &str) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    feed(t, &header(&mut p));
    feed(t, &[local_player()]);
    feed(t, &heroes());
    log(
        t,
        &mut p,
        &(dealt(deal) + "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1"),
    );
    p
}

/// 手里的 `eid` 打出（PLAY 块内进场）。
fn play(eid: i64) -> String {
    format!(">PLAY {eid} 0\n@{eid} z=PLAY\n.")
}

/// 手里的法术 `eid` 施放完毕（进场再进墓地）。
fn cast(eid: i64) -> String {
    format!(">PLAY {eid} 0\n@{eid} z=PLAY\n@{eid} z=GRAVEYARD\n.")
}

/// 回合翻到 `turn`，由 `player_id` 行动。
fn turn(turn: i64, player_id: i64) -> String {
    format!("@1 TURN={turn}\n@{} CURRENT_PLAYER=1", player_id + 1)
}

/// 场景行版重连快照头（客户端内重连：同一局重打 CREATE_GAME，GameEntity 带当前回合、STEP 已是 MAIN_ACTION）；
/// `player_tags` 是本地玩家（EntityID=2）定义块里的标签行（`:TAG=value`），快照把玩家标签原样带回。
fn reconnect_scenario(turn: i64, player_tags: &str) -> String {
    format!(
        "CREATE_GAME\nGameEntity EntityID=1\n:TURN={turn}\n:STEP=MAIN_ACTION\n\
         Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]\n:t=PLAYER\n{player_tags}\
         Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]\n:t=PLAYER\n"
    )
}

/// 客户端内重连：重打 CREATE_GAME + 全量实体快照 `entities`，解析器按重连发出 `GameStart{reconnect}`。
/// 返回看过这份快照的解析器，之后的日志行接着它喂。
fn reconnect_in_client(
    t: &mut Tracker,
    turn: i64,
    player_tags: &str,
    entities: &str,
) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    let events = scenario::lines(
        &mut p,
        &format!(
            "{}{entities}@1 STEP=MAIN_ACTION",
            reconnect_scenario(turn, player_tags)
        ),
    );
    assert!(
        matches!(
            events.first(),
            Some(PowerEvent::GameStart {
                reconnect: Some(true),
                ..
            })
        ),
        "头部 STEP=MAIN_ACTION：解析器按重连发出：{events:?}"
    );
    feed(t, &events);
    p
}

const P: &str = "D 10:00:00.0000000 GameState.DebugPrintPower() - ";

fn pw(s: &str) -> String {
    format!("{P}{s}")
}

/// 重连 / 中途接入时的快照头：CREATE_GAME + GameEntity（当前回合 / STEP）+ 两个 Player（本地玩家带法力上限 5）。
fn reconnect_head(turn_no: i64, current_player: i64) -> Vec<String> {
    let cp = |pid: i64| if pid == current_player { 1 } else { 0 };
    vec![
        pw("CREATE_GAME"),
        pw("    GameEntity EntityID=1"),
        pw(&format!("        tag=TURN value={turn_no}")),
        pw("        tag=STEP value=MAIN_ACTION"),
        pw("    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=1]"),
        pw("        tag=CONTROLLER value=1"),
        pw("        tag=MAXRESOURCES value=5"),
        pw(&format!("        tag=CURRENT_PLAYER value={}", cp(1))),
        pw("    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=2]"),
        pw("        tag=CONTROLLER value=2"),
        pw(&format!("        tag=CURRENT_PLAYER value={}", cp(2))),
    ]
}

/// 快照里的一个实体（`FULL_ENTITY - Creating`）。
fn snapshot_entity(
    id: i64,
    card_id: &str,
    zone: &str,
    controller: i64,
    card_type: &str,
) -> Vec<String> {
    vec![
        pw(&format!("FULL_ENTITY - Creating ID={id} CardID={card_id}")),
        pw(&format!("    tag=ZONE value={zone}")),
        pw(&format!("    tag=CONTROLLER value={controller}")),
        pw(&format!("    tag=CARDTYPE value={card_type}")),
    ]
}

/// 真实格式的「重连 / 中途接入」整段（头 + 快照实体 + 收尾）过一个新解析器喂给 tracker，`GameStart` 之后补认领
/// 本地玩家；返回看过这份快照的解析器。
fn join(
    t: &mut Tracker,
    turn_no: i64,
    current_player: i64,
    entities: &[Vec<String>],
) -> PowerLogParser {
    let mut lines = reconnect_head(turn_no, current_player);
    for e in entities {
        lines.extend(e.iter().cloned());
    }
    lines.push(pw(
        "TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
    ));
    let mut p = PowerLogParser::new();
    let mut evs = Vec::new();
    for l in &lines {
        p.handle_line_into(l, &mut evs);
    }
    assert!(
        matches!(
            evs.first(),
            Some(PowerEvent::GameStart {
                reconnect: Some(true),
                ..
            })
        ),
        "头部 STEP=MAIN_ACTION：解析器按重连发出：{evs:?}"
    );
    evs.insert(1, local_player());
    feed(t, &evs);
    p
}

/* ─────────────── 断言工具 ─────────────── */

/// 两侧某枚徽章的数值文案（该计数器两侧的模式 = `vis`，其余全 auto；没有徽章为 `None`）。缺口、回合号与
/// 「施放结果丢失」都从 tracker 取，与宿主 `attach_counter_badges` 同口径。
fn badge(t: &Tracker, id: SpecialCounterId, vis: CounterVis) -> (Option<String>, Option<String>) {
    let counters = t.counters_vm();
    let game = t.game_vm();
    let mut counter_modes = default_counter_modes();
    counter_modes.insert(
        id,
        CounterSideModes {
            mine: vis,
            opp: vis,
        },
    );
    let settings = BadgeSettings {
        show_counters: true,
        click_through_locked: true,
        counter_modes,
    };
    let unknown = t.unknown_counters();
    let badges = counter_badges(&BadgeInput {
        counters: counters.as_ref(),
        settings: &settings,
        in_game: game.in_game,
        game_type: Some("GT_RANKED"),
        my_class: Some("MAGE"),
        opp_class: Some("WARRIOR"),
        my_deck_left: Some(20),
        opp_deck_left: 20,
        my_spell_results_lost: t.spell_results_lost(true),
        opp_spell_results_lost: t.spell_results_lost(false),
        history_gap: t.history_gap(),
        turn: game.turn,
        unknown: &unknown,
        unreachable: &[],
    });
    let text = |side: CounterSide| {
        badges
            .iter()
            .find(|b| b.id == id && b.side == side)
            .map(|b| b.text.raw.clone().unwrap_or_default())
    };
    (text(MINE), text(OPP))
}

fn some(s: &str) -> Option<String> {
    Some(s.to_owned())
}

/// 两侧都不出。
fn hidden(t: &Tracker, id: SpecialCounterId, vis: CounterVis, why: &str) {
    assert_eq!(badge(t, id, vis), (None, None), "{id:?} / {vis:?}：{why}");
}

/* ─────────────── 对照：无缺口 ─────────────── */

/// 无缺口的对照：三类计数都照常——阵亡 1（整局）、本回合出牌 1（回合窗口）、法力上限 5（标签）；tracker 不报缺口。
#[test]
fn without_a_gap_all_three_kinds_show() {
    let mut t = tracker();
    let mut p = begun(&mut t, "21:M_1:1:PLAY 22:M_1:1:HAND");
    log(
        &mut t,
        &mut p,
        &format!("@2 MAXRESOURCES=5\n@21 z=GRAVEYARD\n{}", play(22)),
    );
    assert_eq!(t.history_gap(), None);
    assert_eq!(
        badge(&t, C::Died, CounterVis::Auto),
        (some("1 (1)"), None),
        "本局 1（本回合 1）"
    );
    assert_eq!(badge(&t, C::Played, CounterVis::Auto), (some("1"), None));
    assert_eq!(
        badge(&t, C::MaxResources, CounterVis::Auto),
        (some("5"), None)
    );
}

/* ─────────────── 三条缺口路径 ─────────────── */

/// 客户端内重连：断线期间的阵亡 / 出牌看不到，缺口前的记录只是证据——整局累计与回合窗口两类连 Always 也不出；
/// 玩家标签照出。tracker 报缺口止于第 3 回合（快照里 GameEntity 的 TURN）。
#[test]
fn in_client_reconnect_hides_event_badges_but_not_tag_badges() {
    let mut t = tracker();
    let mut p = begun(&mut t, "21:M_1:1:PLAY 22:M_1:1:HAND");
    log(
        &mut t,
        &mut p,
        &format!("@2 MAXRESOURCES=5\n@21 z=GRAVEYARD\n{}", play(22)),
    );
    assert_eq!(
        badge(&t, C::Died, CounterVis::Always),
        (some("1 (1)"), some("0")),
        "前置：缺口前阵亡 1"
    );

    reconnect_in_client(
        &mut t,
        3,
        "",
        "+21 M_1\n:p=1\n:t=M\n:z=GRAVEYARD\n+22 M_1\n:p=1\n:t=M\n:z=PLAY\n",
    );
    assert!(t.cs.game.in_game, "前置：同一局继续");
    assert_eq!(t.history_gap(), Some(HistoryGap { turn: Some(3) }));
    assert_eq!(t.cs.history.minions_died.mine, 1, "缺口前的记录保留为证据");
    for vis in [CounterVis::Auto, CounterVis::Always] {
        hidden(&t, C::Died, vis, "整局累计：断线期间的阵亡没看到");
        hidden(&t, C::Drawn, vis, "整局累计：断线期间的抽牌没看到");
        hidden(&t, C::Played, vis, "回合窗口：缺口落在本回合");
    }
    assert_eq!(
        badge(&t, C::MaxResources, CounterVis::Auto),
        (some("5"), None),
        "标签类不受影响"
    );
}

/// 离场后重连（走 `reconnect.rs` 的快照恢复路径）：历史组把阵亡数原样还原，但只是断线前的证据——整局累计与
/// 回合窗口不出；法力上限由快照里的玩家标签带回，照出。
#[test]
fn reconnect_after_leave_restores_the_evidence_but_hides_event_badges() {
    let mut t = tracker();
    t.on_scene(Some("GAMEPLAY".into()));
    let mut p = begun(&mut t, "21:M_1:1:PLAY 22:M_1:1:HAND");
    log(
        &mut t,
        &mut p,
        &format!("@2 MAXRESOURCES=5\n@21 z=GRAVEYARD\n{}", play(22)),
    );
    assert_eq!(badge(&t, C::Died, CounterVis::Auto), (some("1 (1)"), None));

    // 断线 → 客户端退回主界面（存快照并清场）→ 自动重连
    t.on_scene(Some("HUB".into()));
    assert!(!t.cs.game.in_game, "前置：离场即清场");
    assert_eq!(
        t.cs.history.minions_died.mine, 0,
        "前置：清场后阵亡数只在快照里"
    );
    t.on_scene(Some("GAMEPLAY".into()));
    join(
        &mut t,
        3,
        1,
        &[snapshot_entity(22, "M_1", "PLAY", 1, "MINION")],
    );
    assert!(t.cs.game.in_game);
    assert_eq!(t.history_gap(), Some(HistoryGap { turn: Some(3) }));
    assert_eq!(
        t.cs.history.minions_died.mine, 1,
        "快照恢复路径把阵亡数原样还原"
    );
    for vis in [CounterVis::Auto, CounterVis::Always] {
        hidden(&t, C::Died, vis, "还原的只是证据，整局次数仍不出");
        hidden(&t, C::Played, vis, "回合窗口：缺口落在本回合");
    }
    assert_eq!(
        badge(&t, C::MaxResources, CounterVis::Auto),
        (some("5"), None),
        "玩家标签由快照带回"
    );
}

/// 中途接入（没有快照）：阵亡 / 出牌记录为空，旧口径会把 0 当确定值（Always 显示「0」）；现在整局累计与回合窗口
/// 两类都不出，快照头里的玩家标签照出。
#[test]
fn mid_game_join_without_a_snapshot_shows_only_tag_badges() {
    let mut t = tracker();
    join(
        &mut t,
        5,
        1,
        &[
            snapshot_entity(22, "M_1", "PLAY", 1, "MINION"),
            snapshot_entity(23, "M_1", "GRAVEYARD", 1, "MINION"),
        ],
    );
    feed(&mut t, &heroes());
    assert!(t.cs.game.in_game, "前置：中途接入进入对局");
    assert_eq!(t.history_gap(), Some(HistoryGap { turn: Some(5) }));
    assert_eq!(
        t.cs.history.minions_died.mine, 0,
        "前置：快照里的墓地实体无从判断是阵亡还是弃掉，不补记"
    );
    for vis in [CounterVis::Auto, CounterVis::Always] {
        hidden(&t, C::Died, vis, "没看到的那段可能有阵亡：不给 0");
        hidden(&t, C::Drawn, vis, "没看到的那段可能有抽牌：不给 0");
        hidden(&t, C::Played, vis, "本回合之前的出牌没看到");
    }
    assert_eq!(
        badge(&t, C::MaxResources, CounterVis::Auto),
        (some("5"), None),
        "玩家标签来自快照头"
    );
}

/* ─────────────── 标签类不受影响 ─────────────── */

/// 玩家标签类（法力上限、英雄技能次数、疲劳）：客户端内重连的快照把标签带回（值以快照为准），之后的 TAG_CHANGE
/// 照常更新；缺口期间两侧都照出，连疲劳的危险色口径也不变。英雄技能次数的自动显示要本侧有相关卡，这里用「总是」
/// 看数值（对手侧 0 也出）。
#[test]
fn player_tag_badges_survive_the_gap_and_keep_updating() {
    let mut t = tracker();
    let mut p = begun(&mut t, "");
    log(
        &mut t,
        &mut p,
        "@2 MAXRESOURCES=5\n@2 NUM_TIMES_HERO_POWER_USED_THIS_GAME=1\n@3 FATIGUE=2",
    );
    assert_eq!(
        badge(&t, C::MaxResources, CounterVis::Auto),
        (some("5"), None)
    );
    assert_eq!(
        badge(&t, C::HeroPower, CounterVis::Always),
        (some("1"), some("0"))
    );
    assert_eq!(
        badge(&t, C::Fatigue, CounterVis::Auto),
        (None, some("3")),
        "对手已疲劳 2：下一次 3"
    );

    let mut p = reconnect_in_client(
        &mut t,
        3,
        ":MAXRESOURCES=6\n:NUM_TIMES_HERO_POWER_USED_THIS_GAME=2\n",
        "",
    );
    assert!(t.history_gap().is_some(), "前置：有缺口");
    assert_eq!(
        badge(&t, C::MaxResources, CounterVis::Auto),
        (some("6"), None),
        "快照里的玩家标签带回新值"
    );
    assert_eq!(
        badge(&t, C::HeroPower, CounterVis::Always),
        (some("2"), some("0"))
    );
    assert_eq!(badge(&t, C::Fatigue, CounterVis::Auto), (None, some("3")));

    log(&mut t, &mut p, "@3 FATIGUE=3\n@2 MAXRESOURCES=7");
    assert_eq!(badge(&t, C::Fatigue, CounterVis::Auto), (None, some("4")));
    assert_eq!(
        badge(&t, C::MaxResources, CounterVis::Auto),
        (some("7"), None),
        "缺口之后的 TAG_CHANGE 照常更新"
    );
}

/* ─────────────── 回合窗口类的恢复 ─────────────── */

/// 回合窗口类（本回合出牌、本 / 上回合法术）：缺口止于第 3 回合，第 4、5 回合仍不出（上一回合的窗口可能还是缺口
/// 回合的），第 6 回合起重新可信、照出；整局累计类此后一直不出，标签类全程照出。
#[test]
fn turn_window_badges_recover_two_turns_after_the_gap_turn() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "21:M_1:1:PLAY 22:M_1:1:HAND 40:S_1:1:HAND 31:M_1:2:HAND",
    );
    log(
        &mut t,
        &mut p,
        &format!(
            "@2 MAXRESOURCES=5\n@21 z=GRAVEYARD\n{}\n{}",
            play(22),
            cast(40)
        ),
    );
    assert_eq!(badge(&t, C::Played, CounterVis::Auto), (some("2"), None));
    assert_eq!(
        badge(&t, C::Spells, CounterVis::Auto),
        (some("1/0"), None),
        "前置：本回合施放 1"
    );

    let mut p = reconnect_in_client(
        &mut t,
        3,
        "",
        "+22 M_1\n:p=1\n:t=M\n:z=PLAY\n+31 M_1\n:p=2\n:t=M\n:z=HAND\n",
    );
    assert_eq!(t.history_gap(), Some(HistoryGap { turn: Some(3) }));
    hidden(&t, C::Played, CounterVis::Always, "缺口回合");
    hidden(&t, C::Spells, CounterVis::Always, "缺口回合");

    // 第 4 回合（对手）：上一回合窗口还是缺口回合的
    log(&mut t, &mut p, &turn(4, 2));
    assert_eq!(t.game_vm().turn, 4);
    hidden(&t, C::Played, CounterVis::Always, "缺口回合 + 1");
    hidden(&t, C::Spells, CounterVis::Always, "缺口回合 + 1");
    // 第 5 回合（我方）：我方「上一回合」仍是缺口回合
    log(&mut t, &mut p, &turn(5, 1));
    hidden(&t, C::Played, CounterVis::Always, "缺口回合 + 2");
    hidden(&t, C::Spells, CounterVis::Always, "缺口回合 + 2");
    hidden(&t, C::Died, CounterVis::Always, "整局累计一直不出");
    assert_eq!(
        badge(&t, C::MaxResources, CounterVis::Auto),
        (some("5"), None),
        "标签类全程照出"
    );
    // 第 6 回合（对手）：两侧都各自完整走完了一个回合，回合窗口类恢复；对手打出一张即显示 1
    log(&mut t, &mut p, &format!("{}\n{}", turn(6, 2), play(31)));
    assert_eq!(t.game_vm().turn, 6);
    assert_eq!(
        badge(&t, C::Played, CounterVis::Auto),
        (None, some("1")),
        "缺口回合 + 3：本回合出牌重新可信"
    );
    assert_eq!(
        badge(&t, C::Spells, CounterVis::Always),
        (some("0/0"), some("0/0")),
        "本 / 上回合法术两段窗口都在缺口之后"
    );
    hidden(&t, C::Died, CounterVis::Always, "整局累计此后一直不出");
}
