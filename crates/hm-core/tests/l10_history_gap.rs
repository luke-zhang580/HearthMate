//! 第十二轮 L10：历史缺口之后不再给确定值（复审 B2-3 → H-111、B1-1 → H-117）。
//!
//! 三条缺口路径都走解析器的真实产出（场景行 → [`PowerLogParser`] → [`Tracker`]）：
//! 客户端内重连（同一局重打 CREATE_GAME + 全量快照）、离场后重连（`on_scene` 存快照并清场，重连时
//! 经 `reconnect.rs` 的快照恢复路径还原历史）、中途接入（没有快照，CREATE_GAME 头已是 MAIN_ACTION）。
//!
//! - H-111：`my/opp_secrets_triggered` 在缺口后为 `None`，奥秘触发徽章整格不出（连 Always 也不出）；
//!   无缺口时没触发就是 `Some(0)`。口径同 H-39 的对角色施法计数与 `pools.rs` 的 `SecretsTriggered` 池。
//! - H-117：墓地机制池（`poolRules` 的 resurrect 一类）、`died` 生成池、苔丝 / 混音带、墓地面板的三个
//!   机制池徽章在缺口后整块不出；金刚鹦鹉的「上一个战吼」在缺口之后重新观测到打出才恢复。

use hm_contract::counters::CounterSide;
use hm_core::cards_db::CardData;
use hm_core::counters::badges::{counter_badges, BadgeInput, BadgeSettings};
use hm_core::counters::{default_counter_modes, CounterSideModes, CounterVis, SpecialCounterId};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{self, dealt, header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;
use hm_core::types::{GraveKind, MatchSide, OracleKind};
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

/// 规则表点名的真卡（`data/rules`）+ 池里的合成牌。我方法师（HERO_08）、对手战士（HERO_01）。
fn cards() -> Vec<CardData> {
    vec![
        card("HERO_08", 637, "HERO", "MAGE"),
        card("HERO_01", 7, "HERO", "WARRIOR"),
        // 我方奥秘（触发一次记一次）
        with_mechanic(card("S1", 101, "SPELL", "MAGE"), "SECRET"),
        // 奥秘触发计数的激活牌（`specialCounters.json` SECRETS_TRIGGERED_COUNTER_CARDS）
        with_mechanic(card("DMF_109", 102, "MINION", "NEUTRAL"), "BATTLECRY"),
        // 墓地池成员：亡语随从、白板随从
        with_mechanic(card("M_DR", 103, "MINION", "NEUTRAL"), "DEATHRATTLE"),
        card("M_1", 104, "MINION", "NEUTRAL"),
        // 复活池（`poolRules.json` resurrect）与 died 生成池（`genPool.json` AV_207：died + DEATHRATTLE）的查询卡
        card("SCH_514", 105, "SPELL", "PRIEST"),
        card("AV_207", 106, "SPELL", "PRIEST"),
        // 苔丝（`oracles.json` tess）与她要重放的他职业牌
        card("GIL_598", 107, "MINION", "ROGUE"),
        card("P_1", 108, "MINION", "PRIEST"),
        // 混音带（`oracles.json` mixtape）与对手打出的牌
        card("ETC_074", 109, "SPELL", "NEUTRAL"),
        card("N_1", 110, "MINION", "NEUTRAL"),
        // 金刚鹦鹉（`oracles.json` macaw）与两张战吼随从
        with_mechanic(card("DED_509", 111, "MINION", "NEUTRAL"), "BATTLECRY"),
        with_mechanic(card("BC_1", 112, "MINION", "NEUTRAL"), "BATTLECRY"),
        with_mechanic(card("BC_2", 113, "MINION", "NEUTRAL"), "BATTLECRY"),
    ]
}

fn tracker() -> Tracker {
    let db = MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        gen_pool: true,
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

/// 我方奥秘 `eid`（S1）进 SECRET 区再触发一次、进墓地。
fn my_secret_fires(eid: i64) -> String {
    format!("+{eid} S1\n:t=S\n:p=1\n:z=SECRET\n>TRIGGER {eid} 0 SECRET\n.\n@{eid} z=GRAVEYARD")
}

/// 场景行版重连快照头（客户端内重连：同一局重打 CREATE_GAME，STEP 已是 MAIN_ACTION）。
const RECONNECT_SCENARIO: &str = "CREATE_GAME
GameEntity EntityID=1
:STEP=MAIN_ACTION
Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
:t=PLAYER
Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
:t=PLAYER
";

/// 客户端内重连：重打 CREATE_GAME + 全量实体快照 `entities`，解析器按重连发出 `GameStart{reconnect}`。
fn reconnect_in_client(t: &mut Tracker, entities: &str) {
    let mut p = PowerLogParser::new();
    log(
        t,
        &mut p,
        &format!("{RECONNECT_SCENARIO}{entities}@1 STEP=MAIN_ACTION"),
    );
}

const P: &str = "D 10:00:00.0000000 GameState.DebugPrintPower() - ";

fn pw(s: &str) -> String {
    format!("{P}{s}")
}

/// 一批真实格式日志行过一个新解析器（与宿主同口径）。
fn parse(lines: &[String]) -> Vec<PowerEvent> {
    let mut parser = PowerLogParser::new();
    let mut out = Vec::new();
    for l in lines {
        parser.handle_line_into(l, &mut out);
    }
    out
}

/// 重连 / 中途接入时的快照头：CREATE_GAME + GameEntity（当前回合 / STEP）+ 两个 Player。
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

/// 快照之后的第一行常规日志：收尾最后一个定义块。
fn after_snapshot() -> String {
    pw("TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION")
}

/// 真实格式的「重连 / 中途接入」整段：头 + 快照实体 + 收尾，`GameStart` 之后补认领本地玩家。
fn join_events(turn_no: i64, current_player: i64, entities: &[Vec<String>]) -> Vec<PowerEvent> {
    let mut lines = reconnect_head(turn_no, current_player);
    for e in entities {
        lines.extend(e.iter().cloned());
    }
    lines.push(after_snapshot());
    let mut evs = parse(&lines);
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
    evs
}

/* ─────────────── 断言工具 ─────────────── */

/// 两侧的奥秘触发计数（`CountersVM.my/oppSecretsTriggered`）。
fn secrets_triggered(t: &Tracker) -> (Option<i64>, Option<i64>) {
    let vm = t.counters_vm().expect("对局中有计数器 VM");
    (vm.my_secrets_triggered, vm.opp_secrets_triggered)
}

/// 两侧奥秘触发徽章的数值文案（`vis` 为该计数器两侧的模式；没有徽章为 `None`）。
fn secrets_triggered_badges(t: &Tracker, vis: CounterVis) -> (Option<String>, Option<String>) {
    let counters = t.counters_vm();
    let mut counter_modes = default_counter_modes();
    counter_modes.insert(
        SpecialCounterId::SecretsTriggered,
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
    let badges = counter_badges(&BadgeInput {
        counters: counters.as_ref(),
        settings: &settings,
        in_game: true,
        game_type: Some("GT_RANKED"),
        my_class: Some("MAGE"),
        opp_class: Some("WARRIOR"),
        my_deck_left: Some(20),
        opp_deck_left: 20,
        my_spell_results_lost: false,
        opp_spell_results_lost: false,
        // 不接 H-152 的缺口门：这里只验 H-111 上游（缺口 → `None`）自己就让徽章不出；门另在 r12_history_gap_badges.rs 验
        history_gap: None,
        turn: 3,
        unknown: &[],
        unreachable: &[],
    });
    let text = |side: CounterSide| {
        badges
            .iter()
            .find(|b| b.id == SpecialCounterId::SecretsTriggered && b.side == side)
            .map(|b| b.text.raw.clone().unwrap_or_default())
    };
    (text(CounterSide::Mine), text(CounterSide::Opp))
}

fn related_ids(t: &Tracker, card_id: &str, side: MatchSide) -> Option<Vec<String>> {
    t.dynamic_related_for(card_id, side, None)
        .map(|vm| vm.cards.into_iter().map(|c| c.card_id).collect())
}

fn oracle_of(t: &Tracker, card_id: &str) -> Option<(Option<OracleKind>, Vec<String>)> {
    t.dynamic_related(card_id).map(|vm| {
        (
            vm.oracle_kind,
            vm.cards.into_iter().map(|c| c.card_id).collect(),
        )
    })
}

/// 某侧墓地里某张牌的「阵亡」张数。
fn died(t: &Tracker, mine: bool, card_id: &str) -> i64 {
    let grave = if mine {
        &t.cs.history.grave.mine
    } else {
        &t.cs.history.grave.opp
    };
    grave
        .values()
        .filter(|g| g.card_id == card_id && g.kind == GraveKind::Died)
        .map(|g| g.count)
        .sum()
}

/* ─────────────── H-111：奥秘触发计数 ─────────────── */

/// 无缺口的对照：没触发就是 `Some(0)`（Auto 不出、Always 出「0」，手里有赛尔盖时 Auto 也出「0」）；
/// 触发两次后两侧文案分别是「2」与「0」。
#[test]
fn h111_without_a_gap_the_count_is_definite_and_zero_is_shown() {
    let mut t = tracker();
    let mut p = begun(&mut t, "");
    assert_eq!(secrets_triggered(&t), (Some(0), Some(0)));
    assert_eq!(
        secrets_triggered_badges(&t, CounterVis::Auto),
        (None, None),
        "没数、没协同：Auto 不出"
    );
    assert_eq!(
        secrets_triggered_badges(&t, CounterVis::Always),
        (Some("0".into()), Some("0".into())),
        "Always 连 0 也显示"
    );

    log(&mut t, &mut p, "+80 DMF_109\n:p=1\n:t=M\n:z=HAND");
    assert_eq!(
        secrets_triggered_badges(&t, CounterVis::Auto),
        (Some("0".into()), None),
        "手里有赛尔盖：我方 Auto 出「0」"
    );

    log(
        &mut t,
        &mut p,
        &format!("{}\n{}", my_secret_fires(90), my_secret_fires(91)),
    );
    assert_eq!(secrets_triggered(&t), (Some(2), Some(0)));
    assert_eq!(
        secrets_triggered_badges(&t, CounterVis::Auto),
        (Some("2".into()), None)
    );
}

/// 客户端内重连：断线期间触发的奥秘看不到，断线前的记录只是证据，整局次数无从得知——两侧都为 `None`，
/// 徽章连 Always 也不出；`secret_triggers` 本身保留（候选池侧同一份历史）。
#[test]
fn h111_in_client_reconnect_hides_the_secrets_triggered_counter() {
    let mut t = tracker();
    let mut p = begun(&mut t, "80:DMF_109:1:HAND");
    log(&mut t, &mut p, &my_secret_fires(90));
    assert_eq!(
        secrets_triggered(&t),
        (Some(1), Some(0)),
        "前置：缺口前触发过一次"
    );
    assert_eq!(
        secrets_triggered_badges(&t, CounterVis::Auto),
        (Some("1".into()), None)
    );

    reconnect_in_client(&mut t, "+80 DMF_109\n:p=1\n:t=M\n:z=HAND\n");
    assert_eq!(
        t.cs.history
            .secret_triggers
            .get(&1)
            .and_then(|m| m.get("S1")),
        Some(&1),
        "缺口前的触发记录保留为证据"
    );
    assert_eq!(
        secrets_triggered(&t),
        (None, None),
        "缺口后两侧都拿不准，不给确定值"
    );
    assert_eq!(
        secrets_triggered_badges(&t, CounterVis::Always),
        (None, None),
        "徽章整格不出，连 Always 也不出"
    );
    assert_eq!(secrets_triggered_badges(&t, CounterVis::Auto), (None, None));

    // 缺口之后再触发一次：记录照记，但整局次数仍然拿不准
    log(&mut t, &mut p, &my_secret_fires(92));
    assert_eq!(
        t.cs.history
            .secret_triggers
            .get(&1)
            .and_then(|m| m.get("S1")),
        Some(&2)
    );
    assert_eq!(secrets_triggered(&t), (None, None));
}

/// 离场后重连（走 `reconnect.rs` 的快照恢复路径）：历史组把 `secret_triggers` 原样还原，但缺口照样
/// 标记——还原的只是断线前的证据，计数与徽章仍不出。
#[test]
fn h111_reconnect_after_leave_restores_the_evidence_but_not_the_count() {
    let mut t = tracker();
    t.on_scene(Some("GAMEPLAY".into()));
    let mut p = begun(&mut t, "80:DMF_109:1:HAND");
    log(&mut t, &mut p, &my_secret_fires(90));
    assert_eq!(secrets_triggered(&t), (Some(1), Some(0)));

    // 断线 → 客户端退回主界面（存快照并清场）→ 自动重连
    t.on_scene(Some("HUB".into()));
    assert!(!t.cs.game.in_game, "前置：离场即清场");
    assert!(
        t.cs.history.secret_triggers.is_empty(),
        "前置：清场后触发记录只在快照里"
    );
    t.on_scene(Some("GAMEPLAY".into()));
    feed(
        &mut t,
        &join_events(3, 1, &[snapshot_entity(80, "DMF_109", "HAND", 1, "MINION")]),
    );
    assert!(t.cs.game.in_game);
    assert_eq!(
        t.cs.history
            .secret_triggers
            .get(&1)
            .and_then(|m| m.get("S1")),
        Some(&1),
        "快照恢复路径把触发记录原样还原"
    );
    assert_eq!(
        secrets_triggered(&t),
        (None, None),
        "还原的只是证据，整局次数仍不出"
    );
    assert_eq!(
        secrets_triggered_badges(&t, CounterVis::Always),
        (None, None)
    );
}

/// 中途接入（没有快照）：触发记录为空，手里有赛尔盖时旧口径按 `unwrap_or(0)` 显示「0」；
/// 现在两侧都为 `None`，徽章不出。
#[test]
fn h111_mid_game_join_without_a_snapshot_shows_no_count() {
    let mut t = tracker();
    feed(
        &mut t,
        &join_events(
            5,
            1,
            &[
                snapshot_entity(80, "DMF_109", "HAND", 1, "MINION"),
                snapshot_entity(90, "", "SECRET", 2, "SPELL"),
            ],
        ),
    );
    assert!(t.cs.game.in_game, "前置：中途接入进入对局");
    assert!(
        t.cs.history.secret_triggers.is_empty(),
        "前置：没有任何触发记录"
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(
        vm.my_secrets_triggered_synergy,
        Some(true),
        "前置：手里有赛尔盖，协同为真"
    );
    assert_eq!(
        (vm.my_secrets_triggered, vm.opp_secrets_triggered),
        (None, None),
        "没看到的那段可能触发过：不给 0"
    );
    assert_eq!(
        secrets_triggered_badges(&t, CounterVis::Auto),
        (None, None),
        "协同为真也不再显示「0」"
    );
    assert_eq!(
        secrets_triggered_badges(&t, CounterVis::Always),
        (None, None)
    );
}

/* ─────────────── H-117：墓地类池、苔丝 / 混音带、墓地徽章、金刚鹦鹉 ─────────────── */

/// 客户端内重连：断线期间登场又阵亡的随从不在墓地里（快照只补得出「断线前在场」的那只），
/// 复活池 / died 生成池 / 墓地面板的机制池徽章整块不出；逐张观测到的墓地行照旧。
#[test]
fn h117_in_client_reconnect_hides_graveyard_pools_and_badges() {
    let mut t = tracker();
    let mut p = begun(&mut t, "21:M_DR:1:PLAY 22:M_1:1:PLAY");
    log(&mut t, &mut p, "@22 z=GRAVEYARD");
    assert_eq!(
        related_ids(&t, "SCH_514", MatchSide::Me).as_deref(),
        Some(&["M_1".to_owned()][..]),
        "对照：缺口前复活池列出阵亡的白板随从"
    );
    assert_eq!(
        related_ids(&t, "AV_207", MatchSide::Me),
        Some(Vec::new()),
        "对照：缺口前 died 生成池是空池（亡语随从还没死），不隐藏"
    );
    let grave = t.grave_vm().expect("有墓地行");
    assert!(grave.pools.is_some(), "对照：缺口前有机制池徽章");

    // 断线期间：21（亡语随从）阵亡，另一只从未见过登场的 23 也阵亡了
    reconnect_in_client(
        &mut t,
        "+21 M_DR\n:p=1\n:t=M\n:z=GRAVEYARD\n+23 M_1\n:p=1\n:t=M\n:z=GRAVEYARD\n",
    );
    assert_eq!(
        died(&t, true, "M_DR"),
        1,
        "断线前在场的随从按断线期间阵亡补记"
    );
    assert_eq!(
        died(&t, true, "M_1"),
        1,
        "断线期间登场又阵亡的 23 补不进墓地（只有断线前的 22）：墓地集合不完整"
    );
    for (query, what) in [("SCH_514", "复活池"), ("AV_207", "died 生成池")] {
        for side in [MatchSide::Me, MatchSide::Opp] {
            assert_eq!(
                related_ids(&t, query, side),
                None,
                "{what}（{side:?} 侧）缺口后整块不出"
            );
        }
    }
    let grave = t.grave_vm().expect("观测到的墓地行仍在");
    assert_eq!(
        (grave.pools, grave.opp_pools),
        (None, None),
        "可复活 / 亡语 / 鱼人三个徽章整块不出"
    );
    assert_eq!(grave.mine.len(), 2, "逐张观测到的墓地行照旧");
    assert!(
        grave.mine.iter().all(|c| c.pool_marks.is_none()),
        "阵亡行不再标池"
    );
}

/// 客户端内重连：苔丝（重放本局打出的他职业牌）与混音带（对手本局打出过的牌）都是整局聚合，
/// 缺口期间的打出没有记录，整块不出。
#[test]
fn h117_in_client_reconnect_hides_tess_and_mixtape() {
    let mut t = tracker();
    let mut p = begun(&mut t, "40:P_1:1:HAND 41:GIL_598:1:HAND");
    log(&mut t, &mut p, &play(40));
    feed(
        &mut t,
        &[PowerEvent::Turn {
            turn: 4,
            current_player_id: 2,
        }],
    );
    log(
        &mut t,
        &mut p,
        &format!("+50 N_1\n:p=2\n:t=M\n:z=HAND\n{}", play(50)),
    );
    assert_eq!(
        oracle_of(&t, "GIL_598"),
        Some((Some(OracleKind::Tess), vec!["P_1".to_owned()])),
        "对照：缺口前苔丝列出打出过的牧师牌"
    );
    assert_eq!(
        oracle_of(&t, "ETC_074"),
        Some((Some(OracleKind::Mixtape), vec!["N_1".to_owned()])),
        "对照：缺口前混音带列出对手打出过的牌"
    );

    reconnect_in_client(
        &mut t,
        "+40 P_1\n:p=1\n:t=M\n:z=PLAY\n+41 GIL_598\n:p=1\n:t=M\n:z=HAND\n+50 N_1\n:p=2\n:t=M\n:z=PLAY\n",
    );
    assert_eq!(t.cs.played.mine.get("P_1"), Some(&1), "打出记录保留为证据");
    assert_eq!(oracle_of(&t, "GIL_598"), None, "苔丝整块不出");
    assert_eq!(oracle_of(&t, "ETC_074"), None, "混音带整块不出");
    assert_eq!(
        related_ids(&t, "ETC_074", MatchSide::Opp),
        None,
        "对手侧的混音带同样不出"
    );
}

/// 金刚鹦鹉：「上一个战吼」是「最后一张」语义——缺口期间可能打出过别的战吼，缺口后不出；
/// 缺口之后再观测到一次战吼打出，上一个战吼重新确定，照常显示。
#[test]
fn h117_macaw_hides_after_a_gap_until_a_new_battlecry_is_seen() {
    let mut t = tracker();
    let mut p = begun(&mut t, "60:BC_1:1:HAND 61:BC_2:1:HAND 62:DED_509:1:HAND");
    log(&mut t, &mut p, &play(60));
    assert_eq!(
        oracle_of(&t, "DED_509"),
        Some((Some(OracleKind::Macaw), vec!["BC_1".to_owned()])),
        "对照：缺口前上一个战吼是 BC_1"
    );

    reconnect_in_client(
        &mut t,
        "+60 BC_1\n:p=1\n:t=M\n:z=PLAY\n+61 BC_2\n:p=1\n:t=M\n:z=HAND\n+62 DED_509\n:p=1\n:t=M\n:z=HAND\n",
    );
    assert_eq!(
        t.cs.last_battlecry_card_id.as_deref(),
        Some("BC_1"),
        "记录本身保留"
    );
    assert_eq!(
        oracle_of(&t, "DED_509"),
        None,
        "断线期间可能打出过别的战吼：整块不出"
    );

    log(&mut t, &mut p, &play(61));
    assert_eq!(
        oracle_of(&t, "DED_509"),
        Some((Some(OracleKind::Macaw), vec!["BC_2".to_owned()])),
        "缺口之后再观测到战吼打出：上一个战吼重新确定"
    );
}

/// 离场后重连（快照恢复路径）：墓地与打出记录原样还原，但都只是断线前的证据——
/// 复活池、died 生成池、苔丝、墓地徽章一律不出。
#[test]
fn h117_reconnect_after_leave_restores_the_grave_but_hides_the_pools() {
    let mut t = tracker();
    t.on_scene(Some("GAMEPLAY".into()));
    let mut p = begun(&mut t, "21:M_DR:1:PLAY 40:P_1:1:HAND");
    log(&mut t, &mut p, &format!("@21 z=GRAVEYARD\n{}", play(40)));
    assert_eq!(
        related_ids(&t, "AV_207", MatchSide::Me).as_deref(),
        Some(&["M_DR".to_owned()][..])
    );
    assert_eq!(
        related_ids(&t, "SCH_514", MatchSide::Me).as_deref(),
        Some(&["M_DR".to_owned()][..])
    );
    assert!(oracle_of(&t, "GIL_598").is_some());

    t.on_scene(Some("HUB".into()));
    assert!(
        t.cs.history.grave.mine.is_empty(),
        "前置：清场后墓地只在快照里"
    );
    t.on_scene(Some("GAMEPLAY".into()));
    feed(
        &mut t,
        &join_events(3, 1, &[snapshot_entity(40, "P_1", "PLAY", 1, "MINION")]),
    );
    assert_eq!(died(&t, true, "M_DR"), 1, "快照恢复路径把墓地原样还原");
    assert_eq!(t.cs.played.mine.get("P_1"), Some(&1), "打出记录同样还原");
    assert_eq!(related_ids(&t, "AV_207", MatchSide::Me), None);
    assert_eq!(related_ids(&t, "SCH_514", MatchSide::Me), None);
    assert_eq!(oracle_of(&t, "GIL_598"), None);
    let grave = t.grave_vm().expect("还原的墓地行仍在");
    assert_eq!((grave.pools, grave.opp_pools), (None, None));
}

/// 中途接入（没有快照）：墓地为空、打出为空，旧口径把 died 生成池当空池显示、混音带显示空表；
/// 现在都整块不出。
#[test]
fn h117_mid_game_join_without_a_snapshot_hides_history_pools() {
    let mut t = tracker();
    feed(
        &mut t,
        &join_events(
            5,
            1,
            &[
                snapshot_entity(21, "M_DR", "GRAVEYARD", 1, "MINION"),
                snapshot_entity(41, "GIL_598", "HAND", 1, "MINION"),
                snapshot_entity(62, "DED_509", "HAND", 1, "MINION"),
            ],
        ),
    );
    feed(&mut t, &heroes());
    assert!(
        t.cs.history.grave.mine.is_empty(),
        "前置：快照里的墓地实体无从判断是阵亡还是弃掉，不补记"
    );
    assert_eq!(t.grave_vm(), None, "墓地没有任何记录：面板缺省");
    assert_eq!(
        related_ids(&t, "AV_207", MatchSide::Me),
        None,
        "died 生成池不当空池显示"
    );
    assert_eq!(related_ids(&t, "SCH_514", MatchSide::Me), None);
    assert_eq!(oracle_of(&t, "GIL_598"), None, "苔丝不出");
    assert_eq!(oracle_of(&t, "ETC_074"), None, "混音带不出");
    assert_eq!(
        oracle_of(&t, "DED_509"),
        None,
        "没见过任何战吼：金刚鹦鹉不出"
    );
}
