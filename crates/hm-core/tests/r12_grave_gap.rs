//! 第十二轮 L23（复审 H-162）：本局历史有缺口之后，墓地面板的张数合计不再当确定值。
//!
//! 缺口（客户端内重连 / 离场后重连 / 中途接入，`PlayTimeline::has_gap()`）期间进墓地的牌没看到：快照只补得出
//! 「断线前在场、现在在墓地」的那几只，断线期间登场又阵亡的、对手那边同样阵亡的都补不进来，墓地集合只是下界。
//! 于是（与 H-111 / H-152「缺口后计数给 None」、H-117「缺口后机制池不出」同口径，U-7）：
//!
//! - 区头「墓地 ×N」的两侧合计（`GraveVM.mineTotal` / `.oppTotal`）在缺口后为 `None`；无缺口时照旧是确定值；
//! - 逐张观测到的墓地行照旧列出（身份是观测到的，不是推断），行上的 `count` 只是下界——契约里它不是 `Option`，
//!   渲染层按本侧合计缺省就不写「×N」；
//! - 机制池徽章 / 阵亡行池标记仍按 H-117 整块不出。
//!
//! 三条缺口路径都走解析器的真实产出（场景行 → [`PowerLogParser`] → [`Tracker`]，写法同 `r12_history_gap_badges.rs`）。

use hm_core::cards_db::CardData;
use hm_core::counters::badges::HistoryGap;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{self, dealt, header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use hm_core::types::{GraveCardVM, GraveKind, GraveVM};
use std::path::PathBuf;

/* ─────────────── 替身 ─────────────── */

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

fn with_mechanic(mut c: CardData, m: &str) -> CardData {
    c.mechanics = Some(vec![m.into()]);
    c
}

/// 我方法师（HERO_08）、对手战士（HERO_01）、一张白板随从、一张亡语随从。
fn cards() -> Vec<CardData> {
    vec![
        card("HERO_08", 637, "HERO", "MAGE"),
        card("HERO_01", 7, "HERO", "WARRIOR"),
        card("M_1", 104, "MINION", "NEUTRAL"),
        with_mechanic(card("M_DR", 103, "MINION", "NEUTRAL"), "DEATHRATTLE"),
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

/* ─────────────── 日志行工具（与 `r12_history_gap_badges.rs` 同口径） ─────────────── */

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

/// 快照里的一个实体（场景行写法）：`+<eid> <card>` + 控制方 / 类型 / 区。
fn snap(eid: i64, card_id: &str, player: i64, zone: &str) -> String {
    format!("+{eid} {card_id}\n:p={player}\n:t=M\n:z={zone}\n")
}

/// 场景行版重连快照头（客户端内重连：同一局重打 CREATE_GAME，GameEntity 带当前回合、STEP 已是 MAIN_ACTION）。
fn reconnect_scenario(turn: i64) -> String {
    format!(
        "CREATE_GAME\nGameEntity EntityID=1\n:TURN={turn}\n:STEP=MAIN_ACTION\n\
         Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]\n:t=PLAYER\n\
         Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]\n:t=PLAYER\n"
    )
}

/// 客户端内重连：重打 CREATE_GAME + 全量实体快照 `entities`，解析器按重连发出 `GameStart{reconnect}`。
/// 返回看过这份快照的解析器，之后的日志行接着它喂。
fn reconnect_in_client(t: &mut Tracker, turn: i64, entities: &str) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    let events = scenario::lines(
        &mut p,
        &format!("{}{entities}@1 STEP=MAIN_ACTION", reconnect_scenario(turn)),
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

/// 重连 / 中途接入时的真实格式快照头：CREATE_GAME + GameEntity（当前回合 / STEP）+ 两个 Player。
fn reconnect_head(turn_no: i64, current_player: i64) -> Vec<String> {
    let cp = |pid: i64| if pid == current_player { 1 } else { 0 };
    vec![
        pw("CREATE_GAME"),
        pw("    GameEntity EntityID=1"),
        pw(&format!("        tag=TURN value={turn_no}")),
        pw("        tag=STEP value=MAIN_ACTION"),
        pw("    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=1]"),
        pw("        tag=CONTROLLER value=1"),
        pw(&format!("        tag=CURRENT_PLAYER value={}", cp(1))),
        pw("    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=2]"),
        pw("        tag=CONTROLLER value=2"),
        pw(&format!("        tag=CURRENT_PLAYER value={}", cp(2))),
    ]
}

/// 快照里的一个实体（`FULL_ENTITY - Creating`）。
fn snapshot_entity(id: i64, card_id: &str, zone: &str, controller: i64) -> Vec<String> {
    vec![
        pw(&format!("FULL_ENTITY - Creating ID={id} CardID={card_id}")),
        pw(&format!("    tag=ZONE value={zone}")),
        pw(&format!("    tag=CONTROLLER value={controller}")),
        pw("    tag=CARDTYPE value=MINION"),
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

/// 一侧墓地行的（卡号，张数）表，按卡号排好（行序是 kind → cost → 卡名，这里只看集合）。
fn rows(cards: &[GraveCardVM]) -> Vec<(String, i64)> {
    let mut out: Vec<(String, i64)> = cards.iter().map(|c| (c.card_id.clone(), c.count)).collect();
    out.sort();
    out
}

fn pair(id: &str, n: i64) -> (String, i64) {
    (id.to_owned(), n)
}

/// 缺口后的墓地面板口径：两侧合计 `None`、机制池与阵亡行池标记整块不出；行照列。
fn assert_gap_shape(grave: &GraveVM) {
    assert_eq!(
        (grave.mine_total, grave.opp_total),
        (None, None),
        "H-162：缺口后合计不是确定值，区头不写 ×N"
    );
    assert_eq!(
        (grave.pools.as_ref(), grave.opp_pools.as_ref()),
        (None, None),
        "H-117：机制池徽章整块不出"
    );
    assert!(
        grave
            .mine
            .iter()
            .chain(&grave.opp)
            .all(|c| c.pool_marks.is_none()),
        "阵亡行不标池"
    );
    assert!(
        grave
            .mine
            .iter()
            .chain(&grave.opp)
            .all(|c| c.kind == GraveKind::Died),
        "本文件只造阵亡行"
    );
}

/* ─────────────── 对照：无缺口 ─────────────── */

/// 无缺口的对照：我方白板随从阵亡两只、对手一只——两侧合计与逐行张数都是确定值，机制池照出；再死一只亡语随从，
/// 合计与行数跟着涨。tracker 不报缺口。
#[test]
fn without_a_gap_totals_and_row_counts_are_definite() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "21:M_1:1:PLAY 22:M_1:1:PLAY 23:M_DR:1:PLAY 31:M_1:2:PLAY",
    );
    log(
        &mut t,
        &mut p,
        "@21 z=GRAVEYARD\n@22 z=GRAVEYARD\n@31 z=GRAVEYARD",
    );
    assert_eq!(t.history_gap(), None);

    let grave = t.grave_vm().expect("两侧都有墓地行");
    assert_eq!((grave.mine_total, grave.opp_total), (Some(2), Some(1)));
    assert_eq!(rows(&grave.mine), vec![pair("M_1", 2)]);
    assert_eq!(rows(&grave.opp), vec![pair("M_1", 1)]);
    assert_eq!(
        grave.pools.as_ref().map(|p| p.resurrect.count),
        Some(2),
        "对照：无缺口时可复活池照出"
    );
    assert_eq!(grave.opp_pools.as_ref().map(|p| p.resurrect.count), Some(1));

    log(&mut t, &mut p, "@23 z=GRAVEYARD");
    let grave = t.grave_vm().expect("有墓地行");
    assert_eq!(grave.mine_total, Some(3), "再死一只：合计是确定值");
    assert_eq!(rows(&grave.mine), vec![pair("M_1", 2), pair("M_DR", 1)]);
    assert!(
        grave
            .mine
            .iter()
            .any(|c| c.card_id == "M_DR" && c.pool_marks.is_some()),
        "对照：无缺口时亡语行带池标记"
    );
}

/* ─────────────── 三条缺口路径 ─────────────── */

/// 客户端内重连：断线前我方白板随从死了两只、对手一只，亡语随从在场。断线期间亡语随从阵亡（快照里它在墓地，
/// 按「断线前在场」补记），另有一只从未见过登场的白板随从（24）和对手的一只（32）也阵亡了——补不进墓地，两侧
/// 集合都只是下界。缺口后：合计 `None`、机制池不出；缺口前死的与补记的身份照列（张数只是下界：我方 M_1 实死 3
/// 只记 2）。缺口之后再观测到阵亡，行上张数照记，合计仍不出。
#[test]
fn in_client_reconnect_drops_totals_but_keeps_observed_rows() {
    let mut t = tracker();
    let mut p = begun(
        &mut t,
        "21:M_1:1:PLAY 22:M_1:1:PLAY 23:M_DR:1:PLAY 31:M_1:2:PLAY",
    );
    log(
        &mut t,
        &mut p,
        "@21 z=GRAVEYARD\n@22 z=GRAVEYARD\n@31 z=GRAVEYARD",
    );
    let before = t.grave_vm().expect("前置：缺口前有墓地行");
    assert_eq!(
        (before.mine_total, before.opp_total),
        (Some(2), Some(1)),
        "前置：缺口前合计是确定值"
    );

    let snapshot = [
        snap(21, "M_1", 1, "GRAVEYARD"),
        snap(22, "M_1", 1, "GRAVEYARD"),
        snap(23, "M_DR", 1, "GRAVEYARD"),
        snap(24, "M_1", 1, "GRAVEYARD"),
        snap(25, "M_1", 1, "PLAY"),
        snap(31, "M_1", 2, "GRAVEYARD"),
        snap(32, "M_1", 2, "GRAVEYARD"),
    ]
    .concat();
    let mut p = reconnect_in_client(&mut t, 3, &snapshot);
    assert!(t.cs.game.in_game, "前置：同一局继续");
    assert_eq!(t.history_gap(), Some(HistoryGap { turn: Some(3) }));

    let grave = t.grave_vm().expect("观测到的墓地行仍在");
    assert_gap_shape(&grave);
    assert_eq!(
        rows(&grave.mine),
        vec![pair("M_1", 2), pair("M_DR", 1)],
        "缺口前死的两只白板随从与补记的亡语随从照列；断线期间登场又阵亡的 24 补不进来（实死 3 只记 2）"
    );
    assert_eq!(
        rows(&grave.opp),
        vec![pair("M_1", 1)],
        "对手侧同样只剩缺口前观测到的那一只（32 补不进来）"
    );

    // 缺口之后再观测到一次阵亡：行上张数照记（仍是下界），合计仍然拿不准
    log(&mut t, &mut p, "@25 z=GRAVEYARD");
    let grave = t.grave_vm().expect("有墓地行");
    assert_gap_shape(&grave);
    assert_eq!(rows(&grave.mine), vec![pair("M_1", 3), pair("M_DR", 1)]);
}

/// 离场后重连（走 `reconnect.rs` 的快照恢复路径）：历史组把墓地原样还原，但只是断线前的证据——行照列、
/// 合计与机制池不出。
#[test]
fn reconnect_after_leave_restores_rows_but_not_totals() {
    let mut t = tracker();
    t.on_scene(Some("GAMEPLAY".into()));
    let mut p = begun(
        &mut t,
        "21:M_1:1:PLAY 22:M_1:1:PLAY 23:M_DR:1:PLAY 31:M_1:2:PLAY",
    );
    log(
        &mut t,
        &mut p,
        "@21 z=GRAVEYARD\n@22 z=GRAVEYARD\n@31 z=GRAVEYARD",
    );
    assert_eq!(t.grave_vm().and_then(|g| g.mine_total), Some(2));

    // 断线 → 客户端退回主界面（存快照并清场）→ 自动重连
    t.on_scene(Some("HUB".into()));
    assert!(!t.cs.game.in_game, "前置：离场即清场");
    assert!(
        t.cs.history.grave.mine.is_empty(),
        "前置：清场后墓地只在快照里"
    );
    t.on_scene(Some("GAMEPLAY".into()));
    join(&mut t, 3, 1, &[snapshot_entity(23, "M_DR", "PLAY", 1)]);
    assert!(t.cs.game.in_game);
    assert_eq!(t.history_gap(), Some(HistoryGap { turn: Some(3) }));

    let grave = t.grave_vm().expect("还原的墓地行仍在");
    assert_gap_shape(&grave);
    assert_eq!(
        rows(&grave.mine),
        vec![pair("M_1", 2)],
        "快照恢复路径把墓地原样还原：身份照列"
    );
    assert_eq!(rows(&grave.opp), vec![pair("M_1", 1)]);
}

/// 中途接入（没有快照）：墓地为空，面板缺省（快照里的墓地实体无从判断是阵亡还是弃掉，不补记）；接入之后观测到
/// 一次阵亡，那一行照列，两侧合计仍不出——接入之前死过什么无从得知。
#[test]
fn mid_game_join_lists_later_deaths_without_totals() {
    let mut t = tracker();
    let mut p = join(
        &mut t,
        5,
        1,
        &[
            snapshot_entity(22, "M_1", "PLAY", 1),
            snapshot_entity(23, "M_1", "GRAVEYARD", 1),
            snapshot_entity(31, "M_1", "PLAY", 2),
        ],
    );
    feed(&mut t, &heroes());
    assert!(t.cs.game.in_game, "前置：中途接入进入对局");
    assert_eq!(t.history_gap(), Some(HistoryGap { turn: Some(5) }));
    assert_eq!(t.grave_vm(), None, "墓地没有任何记录：面板缺省");

    log(&mut t, &mut p, "@22 z=GRAVEYARD");
    let grave = t.grave_vm().expect("接入后观测到的阵亡进墓地");
    assert_gap_shape(&grave);
    assert_eq!(rows(&grave.mine), vec![pair("M_1", 1)]);
    assert!(grave.opp.is_empty(), "对手侧没观测到阵亡，没有行");
    assert_eq!(
        grave.opp_total, None,
        "对手侧一行都没有也不给 0：接入前可能死过"
    );
}
