//! 重连快照重放的回归（IR2 第二轮审阅 I2 / I 组，r7-core）。
//!
//! 仓库里没有真实的「客户端内重连」Power.log（`fixtures/golden/power/reconnect*` 都是合成的，
//! 见 `impl/r7/reports/r7-core.md` 的真机项）；这里按解析器的真实产出构造：重连的日志行走
//! [`PowerLogParser`]，断言它发出的事件形态，再喂 [`Tracker`]。不经解析器、手写事件的旧用例
//! （`constructed_fixes.rs` 的 CR-45）恰好漏掉了 `Turn{N, 0}` 这一条（IR2-I2-01）。
//!
//! 每条先按旧行为写成红测，再修到绿。

use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::test_support::{MapCardsDb, SecretPoolRule};
use hm_core::tracker::Tracker;
use hm_core::types::{BgHpCurvePointVM, BgOfferKind, GraveKind, MatchBgOfferPick};

/* ─────────────── 替身 ─────────────── */

/// 「我方回合结束」会排除的奥秘（规则桩 [`TriggerRules`] 的产出）。
const END_TURN_SECRET: &str = "S_END";

/// 只有一条规则的桩：我方回合结束 → 排除 [`END_TURN_SECRET`]；其余同 `NoRules`。
struct TriggerRules(hm_core::tracker::rules_api::NoRules);

mod trigger_rules {
    use super::{TriggerRules, END_TURN_SECRET};
    use hm_core::cards_db::CardData;
    use hm_core::tracker::rules_api::{
        CounterTable, PlayerCounterTagKind, PoolKind, RulesProvider, SecretTrigger,
        SecretTriggerCtx, SecretTriggerInfo,
    };
    use hm_core::types::OracleKind;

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
        fn pool_kind_of(&self, c: &str, n: Option<&str>, t: Option<&str>) -> Option<PoolKind> {
            self.0.pool_kind_of(c, n, t)
        }
    }
}

fn card(id: &str, dbf_id: i64, card_type: &str) -> CardData {
    CardData {
        id: id.into(),
        dbf_id,
        name: format!("卡{id}"),
        cost: 2,
        card_type: Some(card_type.into()),
        collectible: true,
        ..CardData::default()
    }
}

fn tracker(cards: Vec<CardData>) -> Tracker {
    // 共用替身（C3-14）：精确 id、职业按 id 取、奥秘池 = 卡库里全部带 SECRET 机制的牌
    let db = MapCardsDb {
        class_lookup: true,
        secrets_by_mechanic: SecretPoolRule::AllMechanic,
        ..MapCardsDb::from_cards(cards)
    };
    Tracker::new(Box::new(db))
        .with_now(Box::new(|| 1_789_819_200_000))
        .with_rules(Box::new(TriggerRules(hm_core::tracker::rules_api::NoRules)))
}

fn zone(entity_id: i64, card_id: &str, controller: i64, from: &str, to: &str) -> PowerEvent {
    PowerEvent::Zone {
        entity_id,
        card_id: card_id.into(),
        controller,
        from: from.into(),
        to: to.into(),
        during_mulligan: false,
        being_played: false,
        setup_phase: false,
        premium: 0,
        creator_card_id: None,
        creator_dbf_id: None,
        from_controller: None,
        secret_triggered: None,
        dormant: None,
        deathrattle: None,
        reborn: None,
        card_type: None,
        identity_changed: None,
        synthesized_snapshot: None,
        secret_triggered_in_play: None,
        block_ctx: None,
    }
}

/// 经 PLAY 块打出（`being_played`）。
fn played(entity_id: i64, card_id: &str, controller: i64, to: &str) -> PowerEvent {
    let mut ev = zone(entity_id, card_id, controller, "HAND", to);
    if let PowerEvent::Zone { being_played, .. } = &mut ev {
        *being_played = true;
    }
    ev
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
    let mut t = tracker(vec![card("FB", 13, "SPELL")]);
    feed(
        &mut t,
        &[
            game_start(None),
            local_player(),
            turn(7, 1),
            zone(50, "", 2, "HAND", "SECRET"),
            zone(12, "FB", 1, "DECK", "HAND"),
            played(12, "FB", 1, "PLAY"),
        ],
    );
    t.cs.my_elemental_streak = 2;
    t.cs.my_elementals_this_turn = 1;
    assert!(t.cs.game.my_turn, "前置：轮到我方");
    assert_eq!(t.cs.my_cards_played_this_turn, 1, "前置：本回合打过 1 张");
    assert!(
        t.cs.active_secrets
            .get(&50)
            .is_some_and(|s| !s.contains(END_TURN_SECRET)),
        "前置：对手奥秘在场、尚未按「我方回合结束」排除"
    );
    t
}

/// 开局到第 3 回合、轮到我方（本地 = 1、对手 = 2）。
fn started(cards: Vec<CardData>) -> Tracker {
    let mut t = tracker(cards);
    feed(&mut t, &[game_start(None), local_player(), turn(3, 1)]);
    t
}

/// 标成重连快照重放的一条（解析器在 `reset_game` 后对整局实体发 `CREATED→<当前区>`）。
fn snap(mut ev: PowerEvent) -> PowerEvent {
    if let PowerEvent::Zone {
        synthesized_snapshot,
        ..
    } = &mut ev
    {
        *synthesized_snapshot = Some(true);
    }
    ev
}

/// 某侧墓地里某张牌的「阵亡」张数。
fn died(t: &Tracker, mine: bool, card_id: &str) -> i64 {
    let grave = if mine {
        &t.cs.my_grave
    } else {
        &t.cs.opp_grave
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

/// 一批行过一个新解析器（批尾 `end_batch_into`，与宿主同口径）。
fn parse(lines: &[String]) -> Vec<PowerEvent> {
    let mut parser = PowerLogParser::new();
    let mut out = Vec::new();
    for l in lines {
        parser.handle_line_into(l, &mut out);
    }
    parser.end_batch_into(&mut out);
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

/* ─────────────── IR2-I2-01：重放的 Turn{N, 0} 不是回合翻转 ─────────────── */

/// IR2-I2-01：我方回合里收到「当前玩家 = 0」的回合事件——不判翻转、不触发「我方回合结束」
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
    assert_eq!(t.cs.my_cards_played_this_turn, 1, "本回合出牌数不归零");
    assert_eq!(t.cs.my_elemental_streak, 2, "元素连击不提前滚动");
    assert_eq!(t.cs.my_elementals_this_turn, 1);
}

/// IR2-I2-01：客户端内重连（断线时是我方回合），重连日志过真实解析器：先 `Turn{7, 0}`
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
        t.cs.my_cards_played_this_turn, 1,
        "本回合出牌数重连前后不变"
    );
    assert_eq!(t.cs.my_elemental_streak, 2, "元素连击重连前后不变");
}

/// IR2-I2-01 ③：「断线先回主界面再重连」——快照恢复的对手元素连击与延系「上回合」不得被
/// 重放里的 `Turn{N, 我}` 当成「对手回合结束」滚掉（清场后的 `my_turn = false` 曾让它判成翻转）。
#[test]
fn ir2_i2_01_reconnect_after_leave_keeps_opp_turn_history() {
    let mut t = tracker(vec![card("A", 11, "MINION")]);
    t.on_scene(Some("GAMEPLAY".into()));
    feed(&mut t, &[game_start(None), local_player(), turn(3, 1)]);
    t.cs.opp_elemental_streak = 2;
    t.cs.opp_kindred.races_last_turn.insert("BEAST".into());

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
    assert_eq!(t.cs.opp_elemental_streak, 2, "对手元素连击不被滚掉");
    assert!(
        t.cs.opp_kindred.races_last_turn.contains("BEAST"),
        "对手延系「上回合」不被清空：{:?}",
        t.cs.opp_kindred
    );
}

/* ─────────────── IR2-I2-02：客户端内重连以快照为准重建在场集合 ─────────────── */

/// IR2-I2-02：客户端内重连后，断线期间离场的随从 / 奥秘不留幽灵；原在场、重放成
/// `CREATED→GRAVEYARD` 的随从按「断线期间阵亡」进墓地、计阵亡数；仍在场的保留场序。
#[test]
fn ir2_i2_02_in_client_reconnect_rebuilds_the_board_from_the_snapshot() {
    let mut t = started(vec![
        card("A", 11, "MINION"),
        card("B", 12, "MINION"),
        card("C", 13, "MINION"),
    ]);
    feed(
        &mut t,
        &[
            zone(60, "B", 2, "CREATED", "PLAY"),
            zone(61, "C", 2, "CREATED", "PLAY"),
            zone(50, "", 2, "HAND", "SECRET"),
            zone(70, "A", 1, "DECK", "HAND"),
            played(70, "A", 1, "PLAY"),
        ],
    );
    let seq_61 = t.cs.minions_in_play.get(&61).map(|m| m.seq);
    assert!(seq_61.is_some(), "前置：C 在场");
    assert!(t.cs.minions_in_play.contains_key(&60) && t.cs.minions_in_play.contains_key(&70));
    assert!(t.cs.active_secrets.contains_key(&50), "前置：对手奥秘在场");
    assert_eq!((t.cs.my_minions_died, t.cs.opp_minions_died), (0, 0));

    feed(
        &mut t,
        &[
            game_start(Some(true)),
            snap(zone(60, "B", 2, "CREATED", "GRAVEYARD")),
            snap(zone(61, "C", 2, "CREATED", "PLAY")),
            snap(zone(50, "S1", 2, "CREATED", "GRAVEYARD")),
            snap(zone(70, "A", 1, "CREATED", "GRAVEYARD")),
        ],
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
    assert_eq!(t.cs.opp_minions_died, 1);
    assert_eq!(t.cs.my_minions_died, 1);
}

/// IR2-I2-02：快照里根本没重放的在场实体（持续物 / 随从 / 我方手牌）也不留幽灵——
/// 第一条非快照的区移动到达即收尾。
#[test]
fn ir2_i2_02_entities_missing_from_the_snapshot_are_dropped() {
    let mut t = started(vec![
        card("A", 11, "MINION"),
        card("B", 12, "MINION"),
        card("W", 15, "WEAPON"),
        card("F", 16, "SPELL"),
    ]);
    feed(
        &mut t,
        &[
            zone(60, "B", 2, "CREATED", "PLAY"),
            zone(62, "W", 2, "CREATED", "PLAY"),
            zone(20, "F", 1, "DECK", "HAND"),
        ],
    );
    assert!(t.effects_vm().is_some(), "前置：对手武器在场");
    assert!(t.cs.my_hand.contains_key(&20), "前置：F 在手");
    feed(
        &mut t,
        &[
            game_start(Some(true)),
            // 快照里只剩一张与此无关的我方手牌；随后是常规日志
            snap(zone(21, "A", 1, "CREATED", "HAND")),
            zone(22, "A", 1, "DECK", "HAND"),
        ],
    );
    assert!(t.cs.minions_in_play.is_empty(), "没重放的随从不回到场上");
    assert!(t.effects_vm().is_none(), "没重放的武器不回到持续物面板");
    assert!(!t.cs.my_hand.contains_key(&20), "没重放的手牌不回到手里");
    assert!(t.cs.reconnect_board_replay.is_idle(), "收尾后基线清空");
}

/// IR2-I2-02：断线跨过我方抽牌——那张原卡组牌以 `CREATED→HAND` 重放，牌库侧等不到
/// `from:'DECK'` 的扣账。按手牌基线补扣卡组条目并计一次抽牌；断线前就在手的不重复扣。
#[test]
fn ir2_i2_02_draw_while_disconnected_is_debited_from_the_deck() {
    let mut t = started(vec![card("A", 11, "MINION"), card("D", 14, "MINION")]);
    t.deck.add(11, 2);
    t.deck.add(14, 2);
    feed(&mut t, &[zone(20, "A", 1, "DECK", "HAND")]);
    assert_eq!(
        t.deck.get(11).map(|e| e.remaining),
        Some(1),
        "前置：A 抽到已扣"
    );
    let drawn = t.cs.my_cards_drawn;
    feed(
        &mut t,
        &[
            game_start(Some(true)),
            snap(zone(20, "A", 1, "CREATED", "HAND")),
            snap(zone(21, "D", 1, "CREATED", "HAND")),
        ],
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
    assert_eq!(t.cs.my_cards_drawn, drawn + 1, "补计一次抽牌");
    assert!(t.cs.my_hand.contains_key(&20) && t.cs.my_hand.contains_key(&21));
    assert!(
        !t.cs.my_hand_gained.contains_key(&21),
        "原卡组牌不是「获得」"
    );
}

/// IR2-I2-02：有创建者的（断线期间生成进手）不是从牌库抽的，不扣卡组。
#[test]
fn ir2_i2_02_generated_card_in_the_snapshot_is_not_debited() {
    let mut t = started(vec![card("D", 14, "MINION")]);
    t.deck.add(14, 2);
    feed(
        &mut t,
        &[
            zone(22, "", 1, "CREATED", "DECK"),
            zone(23, "", 1, "DECK", "HAND"),
        ],
    );
    let drawn = t.cs.my_cards_drawn;
    let mut generated = snap(zone(21, "D", 1, "CREATED", "HAND"));
    if let PowerEvent::Zone {
        creator_card_id, ..
    } = &mut generated
    {
        *creator_card_id = Some("GEN".into());
    }
    feed(
        &mut t,
        &[
            game_start(Some(true)),
            generated,
            snap(zone(22, "", 1, "CREATED", "HAND")),
            snap(zone(23, "", 2, "CREATED", "DECK")),
        ],
    );
    assert_eq!(t.deck.get(14).map(|e| e.remaining), Some(2));
    assert_eq!(
        t.cs.my_cards_drawn,
        drawn + 1,
        "旧生成库牌算入手，新生成进手不伪作抽牌"
    );
    assert_eq!(t.cs.created.get("?"), Some(&0));
    assert!(t.cs.my_hand_gained.contains_key(&21));
    feed(&mut t, &[played(21, "D", 1, "PLAY")]);
    assert_eq!(t.cs.my_not_in_deck_played, 1);

    // 再重连：已扣过的未知生成牌回库，只恢复一个未知桶；跨owner的旧挂账不能被回库抹掉。
    feed(
        &mut t,
        &[
            game_start(Some(true)),
            snap(zone(22, "", 1, "CREATED", "DECK")),
            snap(zone(23, "", 2, "CREATED", "DECK")),
            snap(zone(22, "", 1, "CREATED", "DECK")),
        ],
    );
    assert_eq!(t.cs.created.get("?"), Some(&1));
    assert!(!t.cs.my_deck_debited.contains(&22));
    assert!(t.cs.pending_deck_exit.get(&23).is_some_and(|p| p.mine));
    let stolen_reveal = PowerEvent::Reveal {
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
    assert_eq!(t.cs.my_not_in_deck_played, 2);
    assert_eq!(t.deck.get(14).map(|e| e.remaining), Some(1));
}

/// IR2-I2-02：同一路径经真实解析器——重连快照里墓地实体、场上实体、手牌逐个 `FULL_ENTITY`；
/// 断线期间对手奥秘已触发（快照里没有），我方回合已结束（`Turn{9,0}` → `Turn{9,2}`）。
#[test]
fn ir2_i2_02_parser_driven_reconnect_rebuilds_the_board() {
    let mut t = started(vec![
        card("A", 11, "MINION"),
        card("B", 12, "MINION"),
        card("C", 13, "MINION"),
        card("D", 14, "MINION"),
        card("E", 15, "MINION"),
        card("F", 16, "MINION"),
    ]);
    t.deck.add(11, 2);
    t.deck.add(13, 1);
    t.deck.add(14, 2);
    t.deck.add(15, 2);
    t.deck.add(16, 1);
    feed(
        &mut t,
        &[
            zone(60, "B", 2, "CREATED", "PLAY"),
            zone(61, "C", 2, "CREATED", "PLAY"),
            zone(50, "", 2, "HAND", "SECRET"),
            zone(80, "A", 1, "DECK", "HAND"),
            zone(90, "A", 2, "DECK", "HAND"),
            zone(91, "A", 2, "DECK", "HAND"),
            zone(92, "A", 1, "CREATED", "DECK"),
            zone(93, "A", 1, "CREATED", "DECK"),
            zone(94, "", 1, "CREATED", "DECK"),
            zone(95, "", 1, "CREATED", "DECK"),
            // 原始库牌与生成库牌在断线期间离库：快照区域不携带 from:DECK。
            zone(96, "A", 1, "DECK", "HAND"),
            zone(96, "A", 1, "HAND", "DECK"),
            zone(97, "D", 1, "DECK", "HAND"),
            zone(97, "D", 1, "HAND", "DECK"),
            zone(98, "E", 1, "DECK", "HAND"),
            zone(98, "E", 1, "HAND", "DECK"),
            zone(99, "C", 1, "DECK", "HAND"),
            zone(100, "A", 1, "CREATED", "DECK"),
            zone(101, "A", 1, "CREATED", "DECK"),
            zone(102, "A", 1, "CREATED", "DECK"),
            zone(103, "E", 2, "DECK", "HAND"),
            zone(103, "E", 2, "HAND", "DECK"),
            zone(104, "F", 1, "DECK", "HAND"),
            zone(106, "C", 2, "DECK", "HAND"),
            PowerEvent::Joust {
                entity_id: 105,
                card_id: "E".into(),
                controller: 1,
                zone: "DECK".into(),
            },
            PowerEvent::Reveal {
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
    let drawn = t.cs.my_cards_drawn;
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
        t.cs.my_cards_drawn,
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
        t.cs.opp_deck_generated.contains(&104),
        "原先已在我手的来源转对手库仍非对手初始牌"
    );
    assert!(t.cs.my_deck_generated.contains(&106));
    assert_eq!(
        t.cs.created.get("C"),
        Some(&1),
        "原先已在对手手中的来源进入我库仍记生成桶"
    );
    assert!(
        t.cs.my_deck_model_tainted,
        "已知原牌在库中变形沿既有降级口径"
    );
    assert!(t.cs.my_hand_gained.contains_key(&100) && t.cs.my_hand_gained.contains_key(&103));
    assert!(t.cs.my_played.is_empty(), "快照不补造未观察的出牌");
    assert_eq!(t.cs.my_minions_died, 0, "旧库牌重放到墓地不等于观察到阵亡");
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
        &[
            snap(zone(92, "B", 1, "CREATED", "DECK")),
            snap(zone(94, "B", 1, "CREATED", "DECK")),
        ],
    );
    assert_eq!(t.cs.created.get("B"), Some(&3), "重复重放不重复入账");
    feed(
        &mut t,
        &[
            zone(92, "B", 1, "DECK", "HAND"),
            zone(94, "B", 1, "DECK", "HAND"),
        ],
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

/* ─────────────── IR2-I2-04：离场后重连保留对手奥秘的自动排除 ─────────────── */

/// IR2-I2-04：「断线回主界面再重连」——对手奥秘此前累积的自动排除随快照回来（只回填给重放
/// 命中的奥秘）；断线期间离场的奥秘不留幽灵。
#[test]
fn ir2_i2_04_reconnect_after_leave_keeps_secret_eliminations() {
    let mut t = tracker(vec![card("A", 11, "MINION")]);
    t.on_scene(Some("GAMEPLAY".into()));
    feed(
        &mut t,
        &[
            game_start(None),
            local_player(),
            turn(7, 1),
            zone(50, "", 2, "HAND", "SECRET"),
            // 我方回合结束：单奥秘立即落账
            turn(8, 2),
            zone(51, "", 2, "HAND", "SECRET"),
        ],
    );
    assert!(
        t.cs.active_secrets[&50].contains(END_TURN_SECRET),
        "前置：50 已按「我方回合结束」排除"
    );
    assert!(t.cs.active_secrets.contains_key(&51), "前置：51 在场");

    t.on_scene(Some("HUB".into()));
    assert!(!t.cs.game.in_game, "前置：离场即清场");
    t.on_scene(Some("GAMEPLAY".into()));
    feed(
        &mut t,
        &[
            game_start(Some(true)),
            local_player(),
            turn(8, 0),
            turn(8, 2),
            snap(zone(50, "", 2, "CREATED", "SECRET")),
        ],
    );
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

/* ─────────────── IR2-I-03：战棋局离场后重连保留战棋会话 ─────────────── */

fn bg_meta() -> PowerEvent {
    PowerEvent::GameMeta {
        build_number: None,
        game_type: Some("GT_BATTLEGROUNDS".into()),
        format_type: None,
        scenario_id: None,
    }
}

/// IR2-I-03：战棋局「断线先回主界面再重连」——整份战棋会话随快照回来（饰品 / 黑暗赠礼选择、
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

/// IR2-I-03 的反面：离场后开的是新局（不是重连），战棋会话不继承。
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
