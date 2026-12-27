//! 重连快照重放回归。
//!
//! 这些用例使用合成日志行，经 [`PowerLogParser`] 检查事件形态后送入 [`Tracker`]，
//! 包括 Turn{N, 0} 等解析产出；不将合成日志覆盖等同真实客户端重连验收。

use hm_contract::bg::{BgHpCurvePointVM, BgOfferKind, MatchBgOfferPick};
use hm_contract::types::{DeckKnownCardVM, DeckPosition, DeckPositionNamed, GraveKind};
use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::test_support::scenario::named_card;
use hm_core::test_support::scenario::{self, dealt, header};
use hm_core::test_support::{MapCardsDb, SecretPoolRule};
use hm_core::tracker::Tracker;

/* ─────────────── 替身 ─────────────── */

/// 「我方回合结束」会排除的奥秘（规则桩 [`TriggerRules`] 的产出）。
const END_TURN_SECRET: &str = "S_END";

/// 只有一条规则的桩：我方回合结束 → 排除 [`END_TURN_SECRET`]；其余同 `NoRules`。
struct TriggerRules(hm_core::tracker::rules_api::NoRules);

mod trigger_rules {
    use super::{TriggerRules, END_TURN_SECRET};
    use hm_contract::types::OracleKind;
    use hm_core::cards_db::CardData;
    use hm_core::rules::pools::PoolKind;
    use hm_core::rules::secrets::{SecretTrigger, SecretTriggerCtx, SecretTriggerInfo};
    use hm_core::rules::special_counters::PlayerCounterTagKind;
    use hm_core::tracker::rules_api::{CounterTable, RulesProvider};

    impl RulesProvider for TriggerRules {
        fn oracle_base_id(&self, c: &str) -> String {
            self.0.oracle_base_id(c)
        }
        fn oracle_of(&self, c: &str) -> Option<OracleKind> {
            self.0.oracle_of(c)
        }
        fn held_oracle_cap(&self, c: &str) -> Option<usize> {
            self.0.held_oracle_cap(c)
        }
        fn secrets_eliminated_by(&self, t: SecretTrigger, _c: &SecretTriggerCtx) -> Vec<String> {
            if t == SecretTrigger::EndMyTurn {
                vec![END_TURN_SECRET.to_string()]
            } else {
                Vec::new()
            }
        }
        fn normalize_secret_id(&self, c: &str) -> String {
            self.0.normalize_secret_id(c)
        }
        fn secret_ids_from_related_cards(&self, r: &[CardData]) -> Option<Vec<String>> {
            self.0.secret_ids_from_related_cards(r)
        }
        fn secret_source_eliminations(&self, p: &[String], a: Option<&[String]>) -> Vec<String> {
            self.0.secret_source_eliminations(p, a)
        }
        fn secret_trigger_info(&self, c: &str) -> SecretTriggerInfo {
            self.0.secret_trigger_info(c)
        }
        fn player_counter_tag(&self, t: &str) -> Option<PlayerCounterTagKind> {
            self.0.player_counter_tag(t)
        }
        fn counter_table_contains(&self, t: CounterTable, c: &str) -> bool {
            self.0.counter_table_contains(t, c)
        }
        fn libram_reduction_on_play(&self, c: &str) -> Option<i64> {
            self.0.libram_reduction_on_play(c)
        }
        fn libram_reduction_on_death(&self, c: &str) -> Option<i64> {
            self.0.libram_reduction_on_death(c)
        }
        fn pool_kind_of(&self, c: &str) -> Option<PoolKind> {
            self.0.pool_kind_of(c)
        }
    }
}

fn tracker(cards: Vec<CardData>) -> Tracker {
    // 共用替身：精确 id、职业按 id 取、奥秘池 = 卡库里全部带 SECRET 机制的牌
    let db = MapCardsDb {
        class_lookup: true,
        secrets_by_mechanic: SecretPoolRule::AllMechanic,
        ..MapCardsDb::from_cards(cards)
    };
    Tracker::new(Box::new(db))
        .with_now(Box::new(|| 1_789_819_200_000))
        .with_rules(Box::new(TriggerRules(hm_core::tracker::rules_api::NoRules)))
}

fn begin(t: &mut Tracker, deal: &str, text: &str) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    feed(t, &header(&mut p));
    feed(t, &[local_player()]);
    log(t, &mut p, &(dealt(deal) + text));
    p
}

fn begun(mut t: Tracker, deal: &str) -> (Tracker, PowerLogParser) {
    let p = begin(
        &mut t,
        deal,
        "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1",
    );
    (t, p)
}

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

fn log(t: &mut Tracker, p: &mut PowerLogParser, text: &str) {
    feed(t, &scenario::lines(p, &close_def(text)));
}

fn play(eid: i64) -> String {
    format!(">PLAY {eid} 0\n@{eid} z=PLAY\n.")
}

/// 场景行版重连快照头（与 [`reconnect_head`] 同口径）。
const RECONNECT_SCENARIO: &str = "CREATE_GAME
GameEntity EntityID=1
:STEP=MAIN_ACTION
Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
:t=PLAYER
Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
:t=PLAYER
";

fn reconnect(t: &mut Tracker, entities: &str) {
    reconnect_keeping_parser(t, entities);
}

/// 同 [`reconnect`]，但把看过这份快照的解析器交回来：重连后的日志行要接着它喂（实体表以快照为准）。
fn reconnect_keeping_parser(t: &mut Tracker, entities: &str) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    log(
        t,
        &mut p,
        &format!("{RECONNECT_SCENARIO}{entities}@1 STEP=MAIN_ACTION"),
    );
    p
}

/// 只取重连快照里的区移动（不含 `GameStart`），用于同一局里再补几条快照对齐。
fn snap_entities(entities: &str) -> Vec<PowerEvent> {
    let mut p = PowerLogParser::new();
    scenario::lines(
        &mut p,
        &format!("{RECONNECT_SCENARIO}{entities}@1 STEP=MAIN_ACTION"),
    )
    .into_iter()
    .filter(|e| {
        matches!(
            e,
            PowerEvent::Zone {
                synthesized_snapshot: true,
                ..
            }
        )
    })
    .collect()
}

fn feed(t: &mut Tracker, evs: &[PowerEvent]) {
    t.feed_power_events(evs, false, true);
}

fn game_start(reconnect: Option<bool>) -> PowerEvent {
    PowerEvent::GameStart {
        synthesized: None,
        reconnect,
        log_time: None,
    }
}

fn local_player() -> PowerEvent {
    PowerEvent::LocalPlayer {
        player_id: 1,
        name: Some("Me#1".into()),
    }
}

fn turn(turn: i64, current_player_id: i64) -> PowerEvent {
    PowerEvent::Turn {
        turn,
        current_player_id,
    }
}

/// 构筑局进行到第 7 回合、轮到我方（本地 = 1、对手 = 2）：对手 1 个未知奥秘（实体 50）在场，
/// 我方本回合已打出 1 张法术（实体 12），元素连击 2 且本回合打过元素。
fn my_turn_mid_game() -> Tracker {
    let mut t = tracker(vec![named_card(2, "FB", 13, "SPELL")]);
    let mut p = begin(
        &mut t,
        "12:FB:1:DECK",
        "@1 STEP=MAIN_READY\n@1 TURN=7\n@2 CURRENT_PLAYER=1",
    );
    log(
        &mut t,
        &mut p,
        &format!(
            "+50\n:p=2\n:t=S\n:z=HAND\n@50 z=SECRET\n@12 z=HAND\n{}",
            play(12)
        ),
    );
    t.cs.history.elemental_streak.mine = 2;
    t.cs.elementals_this_turn.mine = 1;
    assert!(t.cs.game.my_turn, "前置：轮到我方");
    assert_eq!(t.cs.cards_played_this_turn.mine, 1, "前置：本回合打过 1 张");
    assert!(
        t.cs.active_secrets
            .get(&50)
            .is_some_and(|s| !s.contains(END_TURN_SECRET)),
        "前置：对手奥秘在场、尚未按「我方回合结束」排除"
    );
    t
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

/* ─────────────── 日志行工具 ─────────────── */

const P: &str = "D 10:00:00.0000000 GameState.DebugPrintPower() - ";

fn pw(s: &str) -> String {
    format!("{P}{s}")
}

/// 一批行过一个新解析器（逐行 `handle_line_into`，与宿主同口径）。
fn parse(lines: &[String]) -> Vec<PowerEvent> {
    let mut parser = PowerLogParser::new();
    let mut out = Vec::new();
    for l in lines {
        parser.handle_line_into(l, &mut out);
    }
    out
}

/// 重连快照的头部：`CREATE_GAME` + GameEntity（当前回合 / STEP）+ 两个 Player（当前玩家标在
/// Player 块里），与真实日志同序——`TURN` 在 GameEntity 块、`CURRENT_PLAYER` 在其后的 Player 块。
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

fn parsed_history_pair() -> (Tracker, PowerLogParser) {
    let mut t = tracker(vec![
        named_card(2, "M", 11, "MINION"),
        named_card(2, "O", 12, "MINION"),
    ]);
    let mut p = PowerLogParser::new();
    feed(&mut t, &scenario::ranked_header(&mut p));
    t.on_scene(Some("GAMEPLAY".into()));
    log(&mut t, &mut p, &(dealt("20:M:1:DECK 21:M:1:DECK 30:O:2:DECK")
        + "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1\n@20 z=HAND\n@21 z=HAND\n@30 z=HAND"));
    assert_eq!(
        (t.cs.history.cards_drawn.mine, t.cs.history.cards_drawn.opp),
        (2, 1)
    );
    (t, p)
}

#[test]
fn parsed_history_roundtrip_keeps_side_totals_without_restoring_missing_hands() {
    for leave in [false, true] {
        let (mut t, mut p) = parsed_history_pair();
        log(&mut t, &mut p, ">PLAY 20 0\n@20 z=PLAY\n.\n@20 z=GRAVEYARD\n>PLAY 30 0\n~30 O\n:p=2\n:t=M\n:z=PLAY\n.\n@30 z=GRAVEYARD\n@21 CONTROLLER=2");
        assert_eq!(
            (
                t.cs.history.minions_died.mine,
                t.cs.history.minions_died.opp
            ),
            (1, 1)
        );
        assert_eq!(t.opp_vm().hand[0].entity_id, 21);
        assert_eq!(t.opp_vm().hand[0].stolen, Some(true));
        if leave {
            t.on_scene(Some("HUB".into()));
            assert_eq!(
                (t.cs.history.cards_drawn.mine, t.cs.history.cards_drawn.opp),
                (0, 0)
            );
            t.on_scene(Some("GAMEPLAY".into()));
        }
        let mut raw = reconnect_head(3, 1);
        raw.extend(snapshot_entity(20, "M", "GRAVEYARD", 1, "MINION"));
        raw.extend(snapshot_entity(30, "O", "GRAVEYARD", 2, "MINION"));
        raw.extend(snapshot_entity(80, "O", "HAND", 2, "MINION"));
        raw.push(after_snapshot());
        let mut p = PowerLogParser::new();
        let mut events = Vec::new();
        for line in raw {
            p.handle_line_into(&line, &mut events);
        }
        scenario::parse(
            &mut p,
            &mut events,
            "Game",
            "PlayerID=1, PlayerName=Alice#111",
        );
        scenario::parse(
            &mut p,
            &mut events,
            "Game",
            "PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER",
        );
        assert!(events.iter().any(|e| matches!(
            e,
            PowerEvent::GameStart {
                reconnect: Some(true),
                ..
            }
        )));
        feed(&mut t, &events);
        assert_eq!(
            (t.cs.history.cards_drawn.mine, t.cs.history.cards_drawn.opp),
            (2, 1),
            "leave={leave}"
        );
        assert_eq!(
            (
                t.cs.history.minions_died.mine,
                t.cs.history.minions_died.opp
            ),
            (1, 1)
        );
        assert_eq!(t.cs.played.mine.get("M"), Some(&1));
        assert_eq!(t.cs.played.opp.get("O"), Some(&1));
        assert!(t.cs.my_hand.is_empty());
        assert_eq!(t.opp_vm().hand.len(), 1);
        assert_eq!(t.opp_vm().hand[0].entity_id, 80);
        assert_ne!(t.opp_vm().hand[0].stolen, Some(true));

        let mut new_parser = PowerLogParser::new();
        feed(&mut t, &scenario::ranked_header(&mut new_parser));
        assert_eq!(
            (t.cs.history.cards_drawn.mine, t.cs.history.cards_drawn.opp),
            (0, 0)
        );
        assert_eq!(
            (
                t.cs.history.minions_died.mine,
                t.cs.history.minions_died.opp
            ),
            (0, 0)
        );
        assert!(t.cs.history.grave.mine.is_empty());
        assert!(t.cs.history.grave.opp.is_empty());
        assert!(t.cs.played.mine.is_empty());
        assert!(t.cs.played.opp.is_empty());
    }
}

#[test]
fn parsed_rollback_restores_nested_opponent_history_without_replaying_mine_twice() {
    let (mut t, mut p) = parsed_history_pair();
    log(
        &mut t,
        &mut p,
        ">PLAY 30 0\n~30 O\n:p=2\n:t=M\n:z=PLAY\n.\n>PLAY 20 0\n@20 z=PLAY\n@30 z=GRAVEYARD\n.",
    );
    assert_eq!(t.cs.history.minions_died.opp, 1);
    let events = scenario::lines(&mut p, ">GAME_RESET 20 0\n>PLAY 20 0\n@20 z=PLAY\n.\n.");
    assert!(events
        .iter()
        .any(|e| matches!(e, PowerEvent::ActionRollback { .. })));
    feed(&mut t, &events);
    assert_eq!(t.cs.history.minions_died.opp, 0);
    assert_eq!(t.cs.history.minions_died.mine, 0);
    assert!(t.cs.history.grave.opp.is_empty());
    assert_eq!(t.cs.played.opp.get("O"), Some(&1));
    assert_eq!(t.cs.played.mine.get("M"), Some(&1));
    assert_eq!(
        (t.cs.history.cards_drawn.mine, t.cs.history.cards_drawn.opp),
        (2, 1)
    );
}

fn turns_of(evs: &[PowerEvent]) -> Vec<(i64, i64)> {
    evs.iter()
        .filter_map(|e| match e {
            PowerEvent::Turn {
                turn,
                current_player_id,
            } => Some((*turn, *current_player_id)),
            _ => None,
        })
        .collect()
}

/* ─────────────── 重放的 Turn{N, 0} 不是回合翻转 ─────────────── */

/// 我方回合里收到「当前玩家 = 0」的回合事件——不判翻转、不触发「我方回合结束」
/// 奥秘排除、不滚本回合 / 元素连击计数器。
#[test]
fn ir2_i2_01_turn_without_current_player_is_not_a_flip() {
    let mut t = my_turn_mid_game();
    feed(&mut t, &[turn(7, 0)]);
    assert!(t.cs.game.my_turn, "仍是我方回合");
    assert_eq!(t.cs.game.turn, 7);
    assert!(
        !t.cs.active_secrets[&50].contains(END_TURN_SECRET),
        "没有回合结束，不得排除「我方回合结束」类奥秘"
    );
    assert_eq!(t.cs.cards_played_this_turn.mine, 1, "本回合出牌数不归零");
    assert_eq!(t.cs.history.elemental_streak.mine, 2, "元素连击不提前滚动");
    assert_eq!(t.cs.elementals_this_turn.mine, 1);
}

/// 客户端内重连（断线时是我方回合），重连日志过真实解析器：先 `Turn{7, 0}`
/// （GameEntity 块的 TURN）再 `Turn{7, 1}`（Player 块的 CURRENT_PLAYER）。追踪器不得当成
/// 两次回合翻转。
#[test]
fn ir2_i2_01_in_client_reconnect_on_my_turn_is_not_an_end_of_turn() {
    let mut t = my_turn_mid_game();
    let mut lines = reconnect_head(7, 1);
    lines.extend(snapshot_entity(50, "", "SECRET", 2, "SPELL"));
    lines.push(after_snapshot());
    let evs = parse(&lines);
    assert!(
        matches!(
            evs.first(),
            Some(PowerEvent::GameStart {
                reconnect: Some(true),
                ..
            })
        ),
        "头部 STEP=MAIN_ACTION：按重连发出：{evs:?}"
    );
    assert_eq!(
        turns_of(&evs),
        vec![(7, 0), (7, 1)],
        "解析器真实产出：GameEntity 的 TURN 先于 Player 块的 CURRENT_PLAYER"
    );
    feed(&mut t, &evs);
    assert!(t.cs.game.in_game, "客户端内重连不清场");
    assert!(t.cs.game.my_turn, "重连后仍是我方回合");
    assert!(
        t.cs.active_secrets
            .get(&50)
            .is_some_and(|s| !s.contains(END_TURN_SECRET)),
        "重放不得凭空触发「我方回合结束」排除：{:?}",
        t.cs.active_secrets
    );
    assert_eq!(
        t.cs.cards_played_this_turn.mine, 1,
        "本回合出牌数重连前后不变"
    );
    assert_eq!(
        t.cs.history.elemental_streak.mine, 2,
        "元素连击重连前后不变"
    );
}

/// 「断线先回主界面再重连」——快照恢复的对手元素连击与延系「上回合」不得被
/// 重放里的 `Turn{N, 我}` 当成「对手回合结束」滚掉（清场后的 `my_turn = false` 曾让它判成翻转）。
#[test]
fn ir2_i2_01_reconnect_after_leave_keeps_opp_turn_history() {
    let mut t = tracker(vec![named_card(2, "A", 11, "MINION")]);
    t.on_scene(Some("GAMEPLAY".into()));
    feed(&mut t, &[game_start(None), local_player(), turn(3, 1)]);
    t.cs.history.elemental_streak.opp = 2;
    t.cs.history
        .kindred
        .opp
        .races_last_turn
        .insert("BEAST".into());

    // 断线 → 客户端退回主界面（存快照并清场）→ 自动重连
    t.on_scene(Some("HUB".into()));
    assert!(!t.cs.game.in_game, "前置：离场即清场");
    t.on_scene(Some("GAMEPLAY".into()));
    feed(
        &mut t,
        &[
            game_start(Some(true)),
            local_player(),
            turn(3, 0),
            turn(3, 1),
        ],
    );
    assert!(t.cs.game.in_game);
    assert!(t.cs.game.my_turn, "断线时轮到我方，重连后仍是");
    assert_eq!(t.cs.history.elemental_streak.opp, 2, "对手元素连击不被滚掉");
    assert!(
        t.cs.history.kindred.opp.races_last_turn.contains("BEAST"),
        "对手延系「上回合」不被清空：{:?}",
        t.cs.history.kindred.opp
    );
}

/* ─────────────── 客户端内重连以快照为准重建在场集合 ─────────────── */

/// 客户端内重连后，断线期间离场的随从 / 奥秘不留幽灵；原在场、重放成
/// `CREATED→GRAVEYARD` 的随从按「断线期间阵亡」进墓地、计阵亡数；仍在场的保留场序。
#[test]
fn ir2_i2_02_in_client_reconnect_rebuilds_the_board_from_the_snapshot() {
    let (mut t, mut p) = begun(
        tracker(vec![
            named_card(2, "A", 11, "MINION"),
            named_card(2, "B", 12, "MINION"),
            named_card(2, "C", 13, "MINION"),
        ]),
        "70:A:1:DECK",
    );
    log(
        &mut t,
        &mut p,
        &format!(
            "+60 B\n:p=2\n:t=M\n:z=PLAY\n+61 C\n:p=2\n:t=M\n:z=PLAY\n+50\n:p=2\n:t=S\n:z=HAND\n@50 z=SECRET\n@70 z=HAND\n{}",
            play(70)
        ),
    );
    let seq_61 = t.cs.minions_in_play.get(&61).map(|m| m.seq);
    assert!(seq_61.is_some(), "前置：C 在场");
    assert!(t.cs.minions_in_play.contains_key(&60) && t.cs.minions_in_play.contains_key(&70));
    assert!(t.cs.active_secrets.contains_key(&50), "前置：对手奥秘在场");
    assert_eq!(
        (
            t.cs.history.minions_died.mine,
            t.cs.history.minions_died.opp
        ),
        (0, 0)
    );

    reconnect(
        &mut t,
        "+60 B\n:p=2\n:t=M\n:z=GRAVEYARD\n+61 C\n:p=2\n:t=M\n:z=PLAY\n+50 S1\n:p=2\n:t=S\n:z=GRAVEYARD\n+70 A\n:p=1\n:t=M\n:z=GRAVEYARD\n",
    );
    assert!(
        !t.cs.minions_in_play.contains_key(&60),
        "断线期间阵亡的对手随从不留幽灵"
    );
    assert!(
        !t.cs.minions_in_play.contains_key(&70),
        "断线期间阵亡的我方随从不留幽灵"
    );
    assert_eq!(
        t.cs.minions_in_play.get(&61).map(|m| m.seq),
        seq_61,
        "仍在场的随从保留断线前的场序"
    );
    assert!(t.cs.active_secrets.is_empty(), "断线期间离场的奥秘不留幽灵");
    assert!(t.secrets_vm().is_none(), "奥秘面板不再多一个");
    assert_eq!(died(&t, false, "B"), 1, "对手随从按断线期间阵亡进墓地");
    assert_eq!(died(&t, true, "A"), 1, "我方随从按断线期间阵亡进墓地");
    assert_eq!(t.cs.history.minions_died.opp, 1);
    assert_eq!(t.cs.history.minions_died.mine, 1);
}

/// 快照里根本没重放的在场实体（持续物 / 随从 / 我方手牌）也不留幽灵——
/// 第一条非快照的区移动到达即收尾。
#[test]
fn ir2_i2_02_entities_missing_from_the_snapshot_are_dropped() {
    let (mut t, mut p) = begun(
        tracker(vec![
            named_card(2, "A", 11, "MINION"),
            named_card(2, "B", 12, "MINION"),
            named_card(2, "W", 15, "WEAPON"),
            named_card(2, "F", 16, "SPELL"),
        ]),
        "20:F:1:DECK 22:A:1:DECK",
    );
    log(
        &mut t,
        &mut p,
        "+60 B\n:p=2\n:t=M\n:z=PLAY\n+62 W\n:p=2\n:t=W\n:z=PLAY\n@20 z=HAND",
    );
    assert!(t.effects_vm().is_some(), "前置：对手武器在场");
    assert!(t.cs.my_hand.contains_key(&20), "前置：F 在手");
    reconnect(&mut t, "+21 A\n:p=1\n:t=M\n:z=HAND\n");
    log(&mut t, &mut p, "@22 z=HAND");
    assert!(t.cs.minions_in_play.is_empty(), "没重放的随从不回到场上");
    assert!(t.effects_vm().is_none(), "没重放的武器不回到持续物面板");
    assert!(!t.cs.my_hand.contains_key(&20), "没重放的手牌不回到手里");
    assert!(t.cs.reconnect_board_replay.is_idle(), "收尾后基线清空");
}

/// 断线跨过我方抽牌——那张原卡组牌以 `CREATED→HAND` 重放，牌库侧等不到
/// `from:'DECK'` 的扣账。按手牌基线补扣卡组条目并计一次抽牌；断线前就在手的不重复扣。
#[test]
fn ir2_i2_02_draw_while_disconnected_is_debited_from_the_deck() {
    let (mut t, mut p) = begun(
        tracker(vec![
            named_card(2, "A", 11, "MINION"),
            named_card(2, "D", 14, "MINION"),
        ]),
        "20:A:1:DECK",
    );
    t.deck.add(11, 2);
    t.deck.add(14, 2);
    log(&mut t, &mut p, "@20 z=HAND");
    assert_eq!(
        t.deck.get(11).map(|e| e.remaining),
        Some(1),
        "前置：A 抽到已扣"
    );
    let drawn = t.cs.history.cards_drawn.mine;
    reconnect(
        &mut t,
        "+20 A\n:p=1\n:t=M\n:z=HAND\n+21 D\n:p=1\n:t=M\n:z=HAND\n",
    );
    assert_eq!(
        t.deck.get(14).map(|e| e.remaining),
        Some(1),
        "断线期间抽到的 D 补扣"
    );
    assert_eq!(
        t.deck.get(11).map(|e| e.remaining),
        Some(1),
        "断线前就在手的 A 不重复扣"
    );
    assert_eq!(t.cs.history.cards_drawn.mine, drawn + 1, "补计一次抽牌");
    assert!(t.cs.my_hand.contains_key(&20) && t.cs.my_hand.contains_key(&21));
    assert!(
        !t.cs.my_hand_gained.contains_key(&21),
        "原卡组牌不是「获得」"
    );
}

/// 有创建者的（断线期间生成进手）不是从牌库抽的，不扣卡组。
#[test]
fn ir2_i2_02_generated_card_in_the_snapshot_is_not_debited() {
    let (mut t, mut p) = begun(
        tracker(vec![named_card(2, "D", 14, "MINION")]),
        "23::1:DECK",
    );
    t.deck.add(14, 2);
    log(&mut t, &mut p, "+22\n:p=1\n:z=DECK\n@23 z=HAND");
    let drawn = t.cs.history.cards_drawn.mine;
    reconnect(
        &mut t,
        "+99 GEN\n:p=1\n:t=M\n:z=SETASIDE\n+21 D\n:p=1\n:t=M\n:CREATOR=99\n:z=HAND\n+22\n:p=1\n:z=HAND\n+23\n:p=2\n:z=DECK\n",
    );
    assert_eq!(t.deck.get(14).map(|e| e.remaining), Some(2));
    assert_eq!(
        t.cs.history.cards_drawn.mine,
        drawn + 1,
        "旧生成库牌算入手，新生成进手不伪作抽牌"
    );
    assert_eq!(t.cs.created.get("?"), Some(&0));
    assert!(t.cs.my_hand_gained.contains_key(&21));
    let mut play_p = PowerLogParser::new();
    header(&mut play_p);
    let played = scenario::lines(
        &mut play_p,
        &format!(
            "+21 D\n:p=1\n:t=M\n:z=HAND\n@1 STEP=MAIN_READY\n{}",
            play(21)
        ),
    )
    .into_iter()
    .rev()
    .find(|e| {
        matches!(
            e,
            PowerEvent::Zone {
                entity_id: 21,
                being_played: true,
                ..
            }
        )
    })
    .expect("played");
    feed(&mut t, &[played]);
    assert_eq!(t.cs.history.not_in_deck_played.mine, 1);

    // 再重连：已扣过的未知生成牌回库，只恢复一个未知桶；跨owner的旧挂账不能被回库抹掉。
    let mut replay = snap_entities("+22\n:p=1\n:z=DECK\n+23\n:p=2\n:z=DECK\n");
    replay.extend(snap_entities("+22\n:p=1\n:z=DECK\n"));
    feed(&mut t, &replay);
    assert_eq!(t.cs.created.get("?"), Some(&1));
    assert!(!t.cs.my_deck_debited.contains(&22));
    assert!(t.cs.pending_deck_exit.get(&23).is_some_and(|p| p.mine));
    let stolen_reveal = PowerEvent::Reveal {
        deck_observation: Default::default(),
        entity_id: 23,
        card_id: "D".into(),
        controller: 2,
        zone: "DECK".into(),
        premium: 0,
        identity_changed: None,
        creator_card_id: None,
        creator_dbf_id: None,
    };
    feed(&mut t, &[stolen_reveal.clone(), stolen_reveal]);
    assert_eq!(
        t.deck.get(14).map(|e| e.remaining),
        Some(1),
        "晚揭示只结算旧owner一次"
    );
    assert!(!t.cs.pending_deck_exit.contains_key(&23));
    assert_eq!(t.cs.created.get("?"), Some(&1));

    // 再次离库仍隐藏，普通 PLAY 定义先移区才 Reveal(PLAY)，也必须按旧生成来源计数。
    let mut lines = reconnect_head(3, 1);
    lines.extend(snapshot_entity(22, "", "HAND", 1, "MINION"));
    lines.push(after_snapshot());
    lines.extend([
        pw("BLOCK_START BlockType=PLAY Entity=[entityName=UNKNOWN ENTITY id=22 zone=HAND zonePos=1 cardId= player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1"),
        pw("SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY id=22 zone=HAND zonePos=1 cardId= player=1] CardID=D"),
        pw("    tag=ZONE value=PLAY"),
        pw("BLOCK_END"),
    ]);
    feed(&mut t, &parse(&lines));
    assert_eq!(t.cs.created.get("?"), Some(&0));
    assert_eq!(t.cs.history.not_in_deck_played.mine, 2);
    assert_eq!(t.deck.get(14).map(|e| e.remaining), Some(1));
}

/// 同一路径经真实解析器——重连快照里墓地实体、场上实体、手牌逐个 `FULL_ENTITY`；
/// 断线期间对手奥秘已触发（快照里没有），我方回合已结束（`Turn{9,0}` → `Turn{9,2}`）。
#[test]
fn ir2_i2_02_parser_driven_reconnect_rebuilds_the_board() {
    let t = tracker(vec![
        named_card(2, "A", 11, "MINION"),
        named_card(2, "B", 12, "MINION"),
        named_card(2, "C", 13, "MINION"),
        named_card(2, "D", 14, "MINION"),
        named_card(2, "E", 15, "MINION"),
        named_card(2, "F", 16, "MINION"),
    ]);
    let (mut t, mut p) = begun(
        t,
        "80:A:1:DECK 90:A:2:DECK 91:A:2:DECK 96:A:1:DECK 97:D:1:DECK 98:E:1:DECK 99:C:1:DECK 103:E:2:DECK 104:F:1:DECK 106:C:2:DECK",
    );
    t.deck.add(11, 2);
    t.deck.add(13, 1);
    t.deck.add(14, 2);
    t.deck.add(15, 2);
    t.deck.add(16, 1);
    log(
        &mut t,
        &mut p,
        "+60 B
:p=2
:t=M
:z=PLAY
+61 C
:p=2
:t=M
:z=PLAY
+50
:p=2
:t=S
:z=HAND
@50 z=SECRET
@80 z=HAND
@90 z=HAND
@91 z=HAND
+92 A
:p=1
:t=M
:z=DECK
+93 A
:p=1
:t=M
:z=DECK
+94
:p=1
:z=DECK
+95
:p=1
:z=DECK
@96 z=HAND
@96 z=DECK
@97 z=HAND
@97 z=DECK
@98 z=HAND
@98 z=DECK
@99 z=HAND
+100 A
:p=1
:t=M
:z=DECK
+101 A
:p=1
:t=M
:z=DECK
+102 A
:p=1
:t=M
:z=DECK
@103 z=HAND
@103 z=DECK
@104 z=HAND
@106 z=HAND",
    );
    feed(
        &mut t,
        &[
            PowerEvent::Joust {
                entity_id: 105,
                card_id: "E".into(),
                controller: 1,
                zone: "DECK".into(),
            },
            PowerEvent::Reveal {
                deck_observation: Default::default(),
                entity_id: 80,
                card_id: "B".into(),
                controller: 1,
                zone: "HAND".into(),
                premium: 0,
                identity_changed: Some(true),
                creator_dbf_id: None,
                creator_card_id: None,
            },
        ],
    );
    let drawn = t.cs.history.cards_drawn.mine;
    let mut changed_hand = t.cs.opp_hand[&90].clone();
    changed_hand.card_id = Some("B".into());
    let hidden_hand = t.cs.opp_hand[&91].clone();
    let mut lines = reconnect_head(9, 2);
    lines.extend(snapshot_entity(60, "B", "GRAVEYARD", 2, "MINION"));
    lines.extend(snapshot_entity(61, "C", "PLAY", 2, "MINION"));
    lines.extend(snapshot_entity(80, "", "HAND", 1, "MINION"));
    lines.extend(snapshot_entity(81, "D", "HAND", 1, "MINION"));
    lines.extend(snapshot_entity(90, "B", "HAND", 2, "MINION"));
    lines.extend(snapshot_entity(91, "", "HAND", 2, "MINION"));
    lines.extend(snapshot_entity(92, "B", "DECK", 1, "MINION"));
    lines.extend(snapshot_entity(93, "", "DECK", 1, "MINION"));
    lines.extend(snapshot_entity(94, "B", "DECK", 1, "MINION"));
    lines.extend(snapshot_entity(95, "", "DECK", 1, "MINION"));
    lines.extend(snapshot_entity(96, "A", "PLAY", 1, "MINION"));
    lines.extend(snapshot_entity(97, "D", "GRAVEYARD", 1, "MINION"));
    lines.extend(snapshot_entity(98, "B", "DECK", 1, "MINION"));
    lines.extend(snapshot_entity(99, "", "DECK", 1, "MINION"));
    lines.extend(snapshot_entity(100, "A", "HAND", 1, "MINION"));
    lines.push(pw("    tag=CREATOR_DBID value=11"));
    lines.extend(snapshot_entity(101, "A", "PLAY", 1, "MINION"));
    lines.extend(snapshot_entity(102, "A", "GRAVEYARD", 1, "MINION"));
    lines.extend(snapshot_entity(103, "E", "HAND", 1, "MINION"));
    lines.extend(snapshot_entity(104, "F", "DECK", 2, "MINION"));
    lines.extend(snapshot_entity(106, "C", "DECK", 1, "MINION"));
    lines.extend(snapshot_entity(105, "E", "HAND", 1, "MINION"));
    lines.push(pw("    tag=CREATOR_DBID value=11"));
    lines.push(after_snapshot());
    let evs = parse(&lines);
    feed(&mut t, &evs);
    assert!(!t.cs.game.my_turn, "断线期间我方回合已结束");
    assert_eq!(
        t.cs.minions_in_play.keys().copied().collect::<Vec<_>>(),
        vec![61, 96, 101],
        "场上以快照为准，已有 C 与断线期间上场的两张 A"
    );
    assert!(t.cs.active_secrets.is_empty(), "已触发的奥秘不留幽灵");
    assert_eq!(died(&t, false, "B"), 1, "B 断线期间阵亡");
    assert_eq!(
        t.deck.get(14).map(|e| e.remaining),
        Some(0),
        "断线期间抽到的 D 补扣"
    );
    assert_eq!(
        t.cs.history.cards_drawn.mine,
        drawn + 3,
        "新抽 D、旧库生成 A、拼点已知 E 算抽牌，对手来源 E 不算"
    );
    assert_eq!(
        t.cs.my_hand.get(&80).map(String::as_str),
        Some("B"),
        "空快照保留变形后的最新已知身份"
    );
    assert_eq!(
        t.deck.get(13).map(|e| e.remaining),
        Some(1),
        "隐藏身份原牌回库只归还一次"
    );
    assert_eq!(
        t.deck.get(15).map(|e| e.remaining),
        Some(0),
        "库中原牌变形与已知库牌离开各扣一张 E，对手来源 E 不扣我方"
    );
    assert_eq!(
        t.deck.get(16).map(|e| e.remaining),
        Some(0),
        "转对手库的原 F 从我方库结算"
    );
    assert!(
        t.cs.history.opp_deck_generated.contains(&104),
        "原先已在我手的来源转对手库仍非对手初始牌"
    );
    assert!(t.cs.my_deck_generated.contains(&106));
    assert_eq!(
        t.cs.created.get("C"),
        Some(&1),
        "原先已在对手手中的来源进入我库仍记生成桶"
    );
    assert!(
        t.cs.deck_model_tainted.mine,
        "已知原牌在库中变形沿既有降级口径"
    );
    assert!(t.cs.my_hand_gained.contains_key(&100) && t.cs.my_hand_gained.contains_key(&103));
    assert!(t.cs.played.mine.is_empty(), "快照不补造未观察的出牌");
    assert_eq!(
        t.cs.history.minions_died.mine, 0,
        "旧库牌重放到墓地不等于观察到阵亡"
    );
    assert!(t.cs.my_hand.contains_key(&80) && t.cs.my_hand.contains_key(&81));
    assert_eq!(
        t.cs.opp_hand.get(&90),
        Some(&changed_hand),
        "快照的新身份覆盖旧身份，其余来源记录保留"
    );
    assert_eq!(
        t.cs.opp_hand.get(&91),
        Some(&hidden_hand),
        "隐藏快照不抹去已有身份"
    );
    assert_eq!(
        t.cs.created.get("A"),
        Some(&1),
        "只替换库中已变形实体，隐藏实体仍保留原身份"
    );
    assert_eq!(t.cs.created.get("B"), Some(&3));
    assert_eq!(
        t.cs.created.get("?"),
        Some(&1),
        "只将已揭示的未知生成牌转正，隐藏快照仍保留未知桶"
    );
    assert_eq!(t.cs.my_deck_origin.get(&92).map(String::as_str), Some("B"));
    feed(
        &mut t,
        &snap_entities("+92 B\n:p=1\n:t=M\n:z=DECK\n+94 B\n:p=1\n:t=M\n:z=DECK\n"),
    );
    assert_eq!(t.cs.created.get("B"), Some(&3), "重复重放不重复入账");
    log(
        &mut t,
        &mut p,
        "~92 B\n:z=DECK\n@92 z=HAND\n~94 B\n:z=DECK\n@94 z=HAND",
    );
    assert_eq!(
        t.cs.created.get("B"),
        Some(&1),
        "抽到仅扣对应两张新身份桶，库内变形那张仍在"
    );
    assert_eq!(t.cs.created.get("A"), Some(&1));
    assert_eq!(t.cs.created.get("?"), Some(&1));
    assert_eq!(
        t.deck.get(11).map(|e| e.remaining),
        Some(0),
        "原 A 断线期间已离库，抽取生成牌不再扣初始卡组条目"
    );
}

/* ─────────────── 离场后重连保留对手奥秘的自动排除 ─────────────── */

/// 「断线回主界面再重连」——对手奥秘此前累积的自动排除随快照回来（只回填给重放
/// 命中的奥秘）；断线期间离场的奥秘不留幽灵。
#[test]
fn ir2_i2_04_reconnect_after_leave_keeps_secret_eliminations() {
    let mut t = tracker(vec![named_card(2, "A", 11, "MINION")]);
    t.on_scene(Some("GAMEPLAY".into()));
    let mut p = begin(
        &mut t,
        "",
        "@1 STEP=MAIN_READY\n@1 TURN=7\n@2 CURRENT_PLAYER=1",
    );
    log(&mut t, &mut p, "+50\n:p=2\n:t=S\n:z=HAND\n@50 z=SECRET");
    feed(&mut t, &[turn(8, 2)]);
    log(&mut t, &mut p, "+51\n:p=2\n:t=S\n:z=HAND\n@51 z=SECRET");
    assert!(
        t.cs.active_secrets[&50].contains(END_TURN_SECRET),
        "前置：50 已按「我方回合结束」排除"
    );
    assert!(t.cs.active_secrets.contains_key(&51), "前置：51 在场");

    t.on_scene(Some("HUB".into()));
    assert!(!t.cs.game.in_game, "前置：离场即清场");
    t.on_scene(Some("GAMEPLAY".into()));
    let mut lines = reconnect_head(8, 2);
    lines.extend(snapshot_entity(50, "", "SECRET", 2, "SPELL"));
    lines.push(after_snapshot());
    let mut evs = parse(&lines);
    evs.insert(1, local_player());
    feed(&mut t, &evs);
    assert!(
        t.cs.active_secrets
            .get(&50)
            .is_some_and(|s| s.contains(END_TURN_SECRET)),
        "排除集随快照回来：{:?}",
        t.cs.active_secrets
    );
    assert!(
        !t.cs.active_secrets.contains_key(&51),
        "快照里没有的奥秘不留幽灵"
    );
}

/* ─────────────── 战棋局离场后重连保留战棋会话 ─────────────── */

fn bg_meta() -> PowerEvent {
    PowerEvent::GameMeta {
        build_number: None,
        game_type: Some("GT_BATTLEGROUNDS".into()),
        format_type: None,
        scenario_id: None,
    }
}

/// 战棋局「断线先回主界面再重连」——整份战棋会话随快照回来（饰品 / 黑暗赠礼选择、
/// 血线、英雄候选、各英雄的历史阵容与升本记录），战绩的 `bgOfferPicks` 不只剩重连后的部分。
#[test]
fn ir2_i_03_battlegrounds_reconnect_after_leave_keeps_the_session() {
    let mut t = Tracker::new(Box::new(MapCardsDb::default()))
        .with_bg(Box::new(hm_core::bg::BgOps::new()))
        .with_now(Box::new(|| 1_789_819_200_000));
    t.on_scene(Some("GAMEPLAY".into()));
    feed(&mut t, &[game_start(None), bg_meta(), local_player()]);
    assert!(t.bg.bg_mode, "前置：战棋局");
    t.bg.bg_offer_picks.push(MatchBgOfferPick {
        kind: BgOfferKind::Trinket,
        offered: vec!["T1".into(), "T2".into()],
        chosen: "T1".into(),
    });
    t.bg.bg_hp_curve.push(BgHpCurvePointVM {
        turn: 4,
        mine: 30,
        opp: Some(25),
    });
    t.bg.bg_hero_picks.insert(90, "TB_BaconShop_HERO_01".into());
    let curve = t.bg.bg_hp_curve.clone();

    t.on_scene(Some("HUB".into()));
    assert!(t.bg.bg_offer_picks.is_empty(), "前置：离场即清场");
    t.on_scene(Some("GAMEPLAY".into()));
    feed(&mut t, &[game_start(Some(true)), bg_meta(), local_player()]);
    assert!(t.cs.game.in_game);
    assert_eq!(t.bg.bg_offer_picks.len(), 1, "断线前的饰品选择随快照回来");
    assert_eq!(t.bg.bg_hp_curve, curve, "血线保留断线前各点");
    assert_eq!(
        t.bg.bg_hero_picks.get(&90).map(String::as_str),
        Some("TB_BaconShop_HERO_01")
    );
}

/// 离场后开的是新局（不是重连），战棋会话不继承。
#[test]
fn ir2_i_03_new_game_after_leave_does_not_inherit_the_session() {
    let mut t = Tracker::new(Box::new(MapCardsDb::default()))
        .with_bg(Box::new(hm_core::bg::BgOps::new()))
        .with_now(Box::new(|| 1_789_819_200_000));
    t.on_scene(Some("GAMEPLAY".into()));
    feed(&mut t, &[game_start(None), bg_meta(), local_player()]);
    t.bg.bg_offer_picks.push(MatchBgOfferPick::default());
    t.on_scene(Some("HUB".into()));
    t.on_scene(Some("GAMEPLAY".into()));
    feed(&mut t, &[game_start(None), bg_meta(), local_player()]);
    assert!(t.bg.bg_offer_picks.is_empty(), "新局不吸入上一局的快照");
}

/* ─────────────── 历史缺口之后作废牌库位置情报（顶 / 底 / 序号），身份保留 ─────────────── */

/// 对手的陷害（`CAP_403`）把我方牌库里的 `original` 置顶（写法同 `r12_time_061.rs::frame_up_top`）：选项是
/// SETASIDE 里以 `LINKED_ENTITY` 指向库牌的副本 `copy`，选择行（`EntityChoices` / `EntitiesChosen`）经解析器
/// 产生 `DeckEdge`——显式的顶 / 底标记只在已知牌表里，不进序号表。
fn frame_up_top(t: &mut Tracker, p: &mut PowerLogParser, copy: i64, original: i64, card: &str) {
    log(
        t,
        p,
        &format!("+{copy} {card}\n:p=2\n:z=SETASIDE\n@{copy} LINKED_ENTITY={original}"),
    );
    let option = format!(
        "Entities[0]=[entityName={card} id={copy} zone=SETASIDE zonePos=0 cardId={card} player=2]"
    );
    let mut ev = Vec::new();
    for (kind, text) in [
        (
            "EntityChoices",
            "id=3 Player=Bob#222 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1",
        ),
        (
            "EntityChoices",
            "Source=[entityName=陷害 id=72 zone=GRAVEYARD zonePos=0 cardId=CAP_403 player=2]",
        ),
        ("EntityChoices", option.as_str()),
        ("EntitiesChosen", "id=3 Player=Bob#222 EntitiesCount=1"),
        ("EntitiesChosen", option.as_str()),
    ] {
        scenario::parse(p, &mut ev, kind, text);
    }
    feed(t, &ev);
}

fn ids(cards: &[DeckKnownCardVM]) -> Vec<String> {
    cards.iter().map(|c| c.card_id.clone()).collect()
}

/// 对手面板里牌库已知牌的 `(卡号, 位置)`。
fn opp_known_positions(t: &Tracker) -> Vec<(String, Option<DeckPosition>)> {
    t.opp_vm()
        .deck_known
        .iter()
        .map(|c| (c.card_id.clone(), c.position))
        .collect()
}

/// 我方牌库 X / Y / Z（41 / 42 / 43）、手里一张 K（31），对手牌库一张已知的 X（51）；开到第 3 回合（我方）后
/// 记下四处位置情报：对手的陷害把 X 置顶（显式标记）、Y 序号 2（中间）、Z 序号 3 = 张数（牌库底）、对手的 X
/// 序号 1（牌库顶）。发牌期建好的库牌要等位置 / 揭示事件才进已知牌表，所以 Y 也给一个序号。
fn deck_with_known_positions(t: &mut Tracker) -> PowerLogParser {
    let mut p = begin(
        t,
        "41:X:1:DECK 42:Y:1:DECK 43:Z:1:DECK 31:K:1:HAND 51:X:2:DECK",
        "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1",
    );
    log(
        t,
        &mut p,
        "@42 ZONE_POSITION=2\n@43 ZONE_POSITION=3\n~51 X\n:p=2\n:z=DECK\n:ZONE_POSITION=1",
    );
    frame_up_top(t, &mut p, 135, 41, "X");
    assert_eq!(t.cs.counts.deck.mine, 3, "前置：我方牌库 3 张");
    let deck = t.deck_vm().expect("在局中且有手牌");
    assert_eq!(ids(&deck.top_known), ["X"], "前置：陷害置顶");
    assert_eq!(
        ids(&deck.bottom_known),
        ["Z"],
        "前置：序号 3 = 张数即牌库底"
    );
    assert_eq!(t.cs.history.deck_positions.get(&42), Some(&(1, 2)));
    assert_eq!(t.cs.history.deck_positions.get(&43), Some(&(1, 3)));
    assert_eq!(t.cs.history.deck_positions.get(&51), Some(&(2, 1)));
    assert!(
        !t.cs.history.deck_positions.contains_key(&41),
        "前置：显式置顶不进序号表"
    );
    assert_eq!(
        opp_known_positions(t),
        [(
            "X".to_string(),
            Some(DeckPosition::Named(DeckPositionNamed::Top))
        )],
        "前置：对手牌库顶已知"
    );
    p
}

/// 历史缺口之后双方位置信息作废、身份仍保留，位置未知处理与洗牌一致。
fn assert_deck_order_forgotten(t: &Tracker) {
    assert!(
        t.cs.history.deck_positions.is_empty(),
        "序号表清掉：{:?}",
        t.cs.history.deck_positions
    );
    for (eid, card) in [(41, "X"), (42, "Y"), (43, "Z")] {
        let entry =
            t.cs.history
                .deck_known
                .mine
                .get(&eid)
                .unwrap_or_else(|| panic!("{eid} 的身份保留：{:?}", t.cs.history.deck_known.mine));
        assert_eq!(entry.card_id, card, "{eid} 的身份保留");
        assert_eq!(entry.position, None, "{eid} 的位置作废");
    }
    let deck = t.deck_vm().expect("在局中且有手牌");
    assert!(
        deck.top_known.is_empty(),
        "过时的牌库顶不再当确定值显示：{:?}",
        ids(&deck.top_known)
    );
    assert!(
        deck.bottom_known.is_empty(),
        "过时的牌库底不再当确定值显示：{:?}",
        ids(&deck.bottom_known)
    );
    assert_eq!(
        opp_known_positions(t),
        [("X".to_string(), None)],
        "对手的已知牌仍在、位置作废"
    );
}

/// 重连（历史缺口）之后双侧匿名 `ZONE_POSITION=1` 均不得拿私有实体 ID 泄漏位置（R17.2-08 / R17.14-03），
/// 公开揭示后再置顶两方均照常记。
fn assert_new_marks_still_recorded(t: &mut Tracker, p: &mut PowerLogParser) {
    log(t, p, "@42 ZONE_POSITION=1\n@51 ZONE_POSITION=1");
    let deck = t.deck_vm().expect("在局中且有手牌");
    assert!(
        deck.top_known.is_empty(),
        "缺口后我方匿名 ZONE_POSITION=1 不得关联私有 entity_id 泄漏 Top（R17.14-03）：{:?}",
        ids(&deck.top_known)
    );
    assert!(deck.bottom_known.is_empty(), "旧的牌库底不回来");
    assert_eq!(
        opp_known_positions(t),
        [("X".to_string(), None)],
        "对手匿名 ZONE_POSITION=1 不得关联私有 entity_id 泄漏 Top（R17.2-08）"
    );
    log(
        t,
        p,
        "~42 Y\n:p=1\n:z=DECK\n@42 ZONE_POSITION=1\n~51 X\n:p=2\n:z=DECK\n@51 ZONE_POSITION=1",
    );
    let deck = t.deck_vm().expect("在局中且有手牌");
    assert_eq!(ids(&deck.top_known), ["Y"], "我方侧公开揭示后再置顶照常记");
    assert!(deck.bottom_known.is_empty(), "旧的牌库底不回来");
    assert_eq!(
        opp_known_positions(t),
        [(
            "X".to_string(),
            Some(DeckPosition::Named(DeckPositionNamed::Top))
        )],
        "对手侧公开揭示后再置顶同样照常记"
    );
}

/// 客户端内重连（同一局重打 CREATE_GAME + 全量快照）。会话留在内存里，断线前的「牌库顶 X / 底 Z」
/// 与序号也原样在，但快照只给实体在哪个区、不给牌库内顺序——断线期间的洗牌 / 倒转 / 顶底抽牌看不见。重连后
/// 顶 / 底都不出、序号表清空，已知身份仍在（面板里的牌名不丢），之后新的置顶照常记。
#[test]
fn h157_in_client_reconnect_forgets_deck_order_but_keeps_identities() {
    let mut t = tracker(vec![
        named_card(2, "X", 11, "MINION"),
        named_card(2, "Y", 12, "MINION"),
        named_card(2, "Z", 13, "MINION"),
        named_card(2, "K", 14, "MINION"),
    ]);
    deck_with_known_positions(&mut t);

    // 全量快照：库牌都是暗牌（只给区），手里的 K 可见
    let mut p = reconnect_keeping_parser(
        &mut t,
        "+41\n:p=1\n:z=DECK\n+42\n:p=1\n:z=DECK\n+43\n:p=1\n:z=DECK\n+31 K\n:p=1\n:t=M\n:z=HAND\n+51\n:p=2\n:z=DECK\n",
    );
    assert!(t.cs.game.in_game, "客户端内重连不清场");
    assert!(t.history_gap().is_some(), "走的是缺口路径");
    assert_deck_order_forgotten(&t);
    assert_new_marks_still_recorded(&mut t, &mut p);
}

/// 离场后重连（`on_scene` HUB 存快照并清场 → GAMEPLAY → 重连快照头，写法同
/// `r12_history_gap_badges.rs::reconnect_after_leave_restores_the_evidence_but_hides_event_badges`）。
/// `restore_reconnect_snapshot` 的 history 组把 `deck_positions` 与已知牌的位置原样带回，随后的缺口钩子作废它们：
/// 身份仍在、顶 / 底 / 序号都不出，之后新的置顶照常记。
#[test]
fn h157_reconnect_after_leave_forgets_restored_deck_order_but_keeps_identities() {
    let mut t = tracker(vec![
        named_card(2, "X", 11, "MINION"),
        named_card(2, "Y", 12, "MINION"),
        named_card(2, "Z", 13, "MINION"),
        named_card(2, "K", 14, "MINION"),
    ]);
    t.on_scene(Some("GAMEPLAY".into()));
    deck_with_known_positions(&mut t);

    // 断线 → 客户端退回主界面（存快照并清场）→ 自动重连
    t.on_scene(Some("HUB".into()));
    assert!(!t.cs.game.in_game, "前置：离场即清场");
    assert!(
        t.cs.history.deck_known.mine.is_empty() && t.cs.history.deck_positions.is_empty(),
        "前置：清场后已知牌表与序号表只在快照里"
    );
    t.on_scene(Some("GAMEPLAY".into()));
    let mut lines = reconnect_head(3, 1);
    lines.extend(snapshot_entity(41, "", "DECK", 1, "MINION"));
    lines.extend(snapshot_entity(42, "", "DECK", 1, "MINION"));
    lines.extend(snapshot_entity(43, "", "DECK", 1, "MINION"));
    lines.extend(snapshot_entity(31, "K", "HAND", 1, "MINION"));
    lines.extend(snapshot_entity(51, "", "DECK", 2, "MINION"));
    lines.push(after_snapshot());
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
        "头部 STEP=MAIN_ACTION：按重连发出：{evs:?}"
    );
    evs.insert(1, local_player());
    feed(&mut t, &evs);
    assert!(t.cs.game.in_game);
    assert!(t.history_gap().is_some(), "走的是缺口路径");
    assert_deck_order_forgotten(&t);
    assert_new_marks_still_recorded(&mut t, &mut p);
}
