//! 构筑追踪器的单点回归（2026-09-22 改进计划 §2.2 的 CR-10 / 13 / 47 / 48 / 49）。
//!
//! 每条先按旧行为写成红测，再修到绿；场景都用 [`PowerEvent`] 直接喂 [`Tracker`]，
//! 断言会话字段或 VM，出问题时能直接指到分支。

use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::test_support::{MapCardsDb, SecretPoolRule};
use hm_core::tracker::model::DeckEntry;
use hm_core::tracker::Tracker;
use hm_core::types::OppHandOrigin;

fn card(id: &str, dbf_id: i64, card_type: &str) -> CardData {
    CardData {
        id: id.into(),
        dbf_id,
        name: format!("卡{id}"),
        cost: 2,
        card_type: Some(card_type.into()),
        ..CardData::default()
    }
}

fn secret(id: &str, dbf_id: i64) -> CardData {
    CardData {
        mechanics: Some(vec!["SECRET".into()]),
        card_class: Some("MAGE".into()),
        ..card(id, dbf_id, "SPELL")
    }
}

fn tracker(cards: Vec<CardData>) -> Tracker {
    // 共用替身（C3-14）：精确 id、职业按 id 取、奥秘池 = 卡库里全部带 SECRET 机制的牌
    let db = MapCardsDb {
        class_lookup: true,
        secrets_by_mechanic: SecretPoolRule::AllMechanic,
        ..MapCardsDb::from_cards(cards)
    };
    Tracker::new(Box::new(db)).with_now(Box::new(|| 1_789_819_200_000))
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

fn with_from_controller(mut ev: PowerEvent, from: i64) -> PowerEvent {
    if let PowerEvent::Zone {
        from_controller, ..
    } = &mut ev
    {
        *from_controller = Some(from);
    }
    ev
}

/// 开局到第 3 回合（我方回合），本地 = 1、对手 = 2。
fn started(cards: Vec<CardData>) -> Tracker {
    let mut t = tracker(cards);
    t.feed_power_events(
        &[
            PowerEvent::GameStart {
                synthesized: None,
                reconnect: None,
                log_time: None,
            },
            PowerEvent::LocalPlayer {
                player_id: 1,
                name: Some("Me#1".into()),
            },
            PowerEvent::Turn {
                turn: 3,
                current_player_id: 1,
            },
        ],
        false,
        true,
    );
    t
}

fn feed(t: &mut Tracker, evs: &[PowerEvent]) {
    t.feed_power_events(evs, false, true);
}

/// 对手导入了一副含 `card_id` ×2 的卡组。
fn import_opp_deck(t: &mut Tracker, dbf_id: i64) {
    t.cs.opp_deck_imported = true;
    t.cs.opp_dbf_by_card_id.clear();
    t.cs.opp_entries.insert(
        dbf_id,
        DeckEntry {
            dbf_id,
            initial: 2,
            remaining: 2,
            premium: None,
        },
    );
}

/* ─────────────── CR-47 ─────────────── */

/// CR-47：被效果从手牌拉上场（无 PLAY 块、`being_played=false`）不是「打出」。
#[test]
fn cr47_hand_to_play_without_play_block_is_not_a_play() {
    let mut t = started(vec![card("A", 11, "MINION")]);
    feed(
        &mut t,
        &[
            zone(10, "A", 1, "DECK", "HAND"),
            zone(10, "A", 1, "HAND", "PLAY"),
            zone(20, "A", 2, "DECK", "HAND"),
            zone(20, "A", 2, "HAND", "PLAY"),
        ],
    );
    assert_eq!(t.cs.my_played.get("A"), None, "我方被拉上场不计打出");
    assert_eq!(t.cs.opp_played.get("A"), None, "对手被拉上场不计打出");
    // 真打出照常计
    feed(
        &mut t,
        &[
            zone(11, "A", 1, "DECK", "HAND"),
            played(11, "A", 1, "PLAY"),
            zone(21, "A", 2, "DECK", "HAND"),
            played(21, "A", 2, "PLAY"),
        ],
    );
    assert_eq!(t.cs.my_played.get("A"), Some(&1));
    assert_eq!(t.cs.opp_played.get("A"), Some(&1));
}

/// CR-47：「获得」的牌被拉上场，也不计「打出非卡组牌」。
#[test]
fn cr47_pulled_gained_card_is_not_counted_as_not_in_deck_played() {
    let mut t = started(vec![card("A", 11, "MINION")]);
    feed(
        &mut t,
        &[
            zone(10, "A", 1, "SETASIDE", "HAND"),
            zone(10, "A", 1, "HAND", "PLAY"),
        ],
    );
    assert_eq!(t.cs.my_not_in_deck_played, 0);
}

/* ─────────────── CR-10 ─────────────── */

/// CR-10：对手被弹回手的原卡组牌不是「生成」，重打不计 `opp_not_in_deck_played`。
#[test]
fn cr10_bounced_opp_card_is_not_marked_created() {
    let mut t = started(vec![card("A", 11, "MINION")]);
    feed(
        &mut t,
        &[
            zone(20, "A", 2, "DECK", "HAND"),
            played(20, "A", 2, "PLAY"),
            zone(20, "A", 2, "PLAY", "HAND"),
        ],
    );
    let rec = t.cs.opp_hand.get(&20).expect("弹回手的牌在对手手里");
    assert_ne!(rec.origin, OppHandOrigin::Created, "原卡组牌弹回不是生成");
    feed(&mut t, &[played(20, "A", 2, "PLAY")]);
    assert_eq!(t.cs.opp_not_in_deck_played, 0);
    assert_eq!(t.cs.opp_played.get("A"), Some(&2));
}

/// CR-10 对照：真生成的牌（CREATED→HAND）重打照常计。
#[test]
fn cr10_created_opp_card_still_counts() {
    let mut t = started(vec![card("A", 11, "MINION")]);
    feed(
        &mut t,
        &[
            zone(20, "A", 2, "CREATED", "HAND"),
            played(20, "A", 2, "PLAY"),
        ],
    );
    assert_eq!(t.cs.opp_not_in_deck_played, 1);
}

/* ─────────────── CR-13 ─────────────── */

/// CR-13：对手牌库里的「生成牌」被换控进我方牌库，不能扣对手卡组剩余。
#[test]
fn cr13_control_change_of_generated_opp_deck_card_keeps_opp_remaining() {
    let mut t = started(vec![card("A", 11, "MINION")]);
    import_opp_deck(&mut t, 11);
    // 对手本局洗入一张 A（生成牌）
    feed(&mut t, &[zone(30, "A", 2, "CREATED", "DECK")]);
    assert!(t.cs.opp_deck_generated.contains(&30));
    feed(
        &mut t,
        &[PowerEvent::ControlChange {
            entity_id: 30,
            card_id: "A".into(),
            from_controller: 2,
            to_controller: 1,
            zone: "DECK".into(),
        }],
    );
    assert_eq!(t.cs.opp_entries[&11].remaining, 2, "生成牌不占原卡组");
}

/// CR-13：已扣过账的实体换控不再二次扣。
#[test]
fn cr13_control_change_does_not_double_debit() {
    let mut t = started(vec![card("A", 11, "MINION")]);
    import_opp_deck(&mut t, 11);
    t.cs.opp_deck_origin.insert(31, "A".into());
    t.cs.opp_deck_debited.insert(31);
    t.cs.opp_entries.get_mut(&11).expect("条目").remaining = 1;
    feed(
        &mut t,
        &[PowerEvent::ControlChange {
            entity_id: 31,
            card_id: "A".into(),
            from_controller: 2,
            to_controller: 1,
            zone: "DECK".into(),
        }],
    );
    assert_eq!(t.cs.opp_entries[&11].remaining, 1);
}

/// CR-13 对照：原卡组牌换控照常扣一次。
#[test]
fn cr13_control_change_of_original_opp_deck_card_debits_once() {
    let mut t = started(vec![card("A", 11, "MINION")]);
    import_opp_deck(&mut t, 11);
    feed(
        &mut t,
        &[PowerEvent::ControlChange {
            entity_id: 32,
            card_id: "A".into(),
            from_controller: 2,
            to_controller: 1,
            zone: "DECK".into(),
        }],
    );
    assert_eq!(t.cs.opp_entries[&11].remaining, 1);
}

/* ─────────────── CR-49 ─────────────── */

/// CR-49：我方牌库隐藏离开、进了对手手牌，对手打出后揭示身份——扣的是**我方**的账，
/// 不能记到对手卡组上。
#[test]
fn cr49_my_hidden_deck_card_played_by_opp_debits_my_side() {
    let mut t = started(vec![card("A", 11, "MINION")]);
    import_opp_deck(&mut t, 11);
    feed(
        &mut t,
        &[with_from_controller(zone(40, "", 2, "DECK", "HAND"), 1)],
    );
    assert!(t.cs.pending_deck_exit.contains_key(&40), "前置：挂账");
    feed(&mut t, &[played(40, "A", 2, "PLAY")]);
    assert_eq!(t.cs.opp_entries[&11].remaining, 2, "对手卡组剩余不动");
    assert!(!t.cs.opp_deck_debited.contains(&40));
    assert!(t.cs.my_deck_debited.contains(&40), "我方那本账销掉");
    assert!(!t.cs.pending_deck_exit.contains_key(&40));
}

/* ─────────────── CR-48 ─────────────── */

fn secret_setup() -> Tracker {
    let mut t = started(vec![
        secret("S1", 101),
        secret("S2", 102),
        secret("S3", 103),
        CardData {
            card_class: Some("MAGE".into()),
            ..card("HERO_08", 900, "HERO")
        },
    ]);
    t.cs.heroes.insert(2, "HERO_08".into());
    t
}

/// B2-20：原始牌库公开 Fabled 成员才推断同组，生成牌不触发；已见成员不重复猜测。
#[test]
fn b2_20_fabled_guesses_follow_original_deck_evidence() {
    let cards = vec![
        card("TIME_609", 1, "MINION"),
        card("TIME_609t1", 2, "MINION"),
        card("TIME_609t2", 3, "MINION"),
    ];
    let mut t = started(cards);
    feed(&mut t, &[zone(50, "TIME_609", 2, "CREATED", "HAND")]);
    assert!(t.opp_vm().guess.is_none(), "生成同名牌不证明完整组合");
    feed(
        &mut t,
        &[
            zone(50, "TIME_609", 2, "HAND", "DECK"),
            zone(50, "TIME_609", 2, "DECK", "HAND"),
        ],
    );
    assert!(
        t.opp_vm().guess.is_none(),
        "生成后洗入再抽到仍非原始牌库证据"
    );
    feed(
        &mut t,
        &[
            zone(60, "TIME_609t1", 2, "DECK", "HAND"),
            played(60, "TIME_609t1", 2, "PLAY"),
        ],
    );
    let guesses = t.opp_vm().guess.unwrap();
    assert_eq!(guesses.len(), 1, "公开过的主卡和姊妹不重复预测");
    assert_eq!(guesses[0].card_id, "TIME_609t2");
    assert_eq!(guesses[0].fabled, Some(true));
    feed(&mut t, &[zone(61, "TIME_609t2", 2, "DECK", "HAND")]);
    assert!(t.opp_vm().guess.is_none());
}

fn candidates(t: &Tracker) -> Vec<(String, bool)> {
    t.secrets_vm()
        .expect("有活跃奥秘")
        .candidates
        .into_iter()
        .map(|c| (c.card_id, c.possible))
        .collect()
}

/// CR-48：同一玩家在场奥秘不可同名——揭示出 S1 后，其余与它同时在场的未知奥秘不可能是 S1。
#[test]
fn cr48_revealed_secret_excludes_itself_from_other_active_secrets() {
    let mut t = secret_setup();
    feed(
        &mut t,
        &[
            zone(50, "", 2, "HAND", "SECRET"),
            zone(51, "", 2, "HAND", "SECRET"),
        ],
    );
    feed(
        &mut t,
        &[
            PowerEvent::Reveal {
                entity_id: 50,
                card_id: "S1".into(),
                controller: 2,
                zone: "SECRET".into(),
                premium: 0,
                identity_changed: None,
                creator_dbf_id: None,
                creator_card_id: None,
            },
            zone(50, "S1", 2, "SECRET", "GRAVEYARD"),
        ],
    );
    assert!(
        t.cs.active_secrets
            .get(&51)
            .is_some_and(|s| s.contains("S1")),
        "与 S1 同时在场的奥秘排除 S1"
    );
}

/// CR-48：身份已知的在场奥秘（被偷来的我方奥秘）同样并入其余未知奥秘的排除。
#[test]
fn cr48_known_secret_is_excluded_from_unknown_candidates() {
    let mut t = secret_setup();
    feed(&mut t, &[zone(51, "", 2, "HAND", "SECRET")]);
    // 我方 S2 被对手偷走：身份已知
    feed(&mut t, &[zone(52, "S2", 1, "HAND", "SECRET")]);
    feed(
        &mut t,
        &[PowerEvent::ControlChange {
            entity_id: 52,
            card_id: "S2".into(),
            from_controller: 1,
            to_controller: 2,
            zone: "SECRET".into(),
        }],
    );
    assert!(t.cs.opp_known_secrets.contains_key(&52), "前置：已知奥秘");
    let got = candidates(&t);
    assert!(
        got.contains(&("S2".to_string(), false)),
        "未知奥秘不可能与已知的 S2 同名：{got:?}"
    );
    assert!(got.contains(&("S1".to_string(), true)));
}

/* ─────────────── CR-45 ─────────────── */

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

/// CR-45：客户端内断线重连（L2）同一局重打 CREATE_GAME + 全量快照。快照重放不得覆盖对手手牌的
/// 入手回合与来源、我方入手回合、对手奥秘排除集，也不得重复计对手召唤。
#[test]
fn cr45_l2_snapshot_replay_keeps_live_model() {
    let mut t = started(vec![card("A", 11, "MINION"), card("B", 12, "MINION")]);
    feed(
        &mut t,
        &[
            zone(20, "", 2, "DECK", "HAND"),
            zone(10, "A", 1, "DECK", "HAND"),
            zone(50, "", 2, "HAND", "SECRET"),
            zone(60, "B", 2, "CREATED", "PLAY"),
        ],
    );
    t.cs.active_secrets
        .get_mut(&50)
        .expect("前置：对手奥秘在场")
        .insert("S1".into());
    assert_eq!(t.cs.opp_summoned.get("B").map(|r| r.count), Some(1));
    feed(
        &mut t,
        &[
            PowerEvent::Turn {
                turn: 7,
                current_player_id: 1,
            },
            PowerEvent::GameStart {
                synthesized: None,
                reconnect: Some(true),
                log_time: None,
            },
            snap(zone(20, "", 2, "CREATED", "HAND")),
            snap(zone(10, "A", 1, "CREATED", "HAND")),
            snap(zone(50, "", 2, "CREATED", "SECRET")),
            snap(zone(60, "B", 2, "CREATED", "PLAY")),
        ],
    );
    let rec = t.cs.opp_hand.get(&20).expect("对手手牌还在");
    assert_eq!(rec.turn, 3, "对手入手回合保留");
    assert_eq!(rec.origin, OppHandOrigin::Drawn, "对手来源保留");
    assert_eq!(
        t.cs.my_hand_enter_turn.get(&10).map(|e| e.turn),
        Some(3),
        "我方入手回合保留"
    );
    assert!(
        t.cs.active_secrets
            .get(&50)
            .is_some_and(|s| s.contains("S1")),
        "奥秘排除集保留"
    );
    assert_eq!(
        t.cs.opp_summoned.get("B").map(|r| r.count),
        Some(1),
        "快照重放不是召唤"
    );
}

/// CR-45：断线期间已离手的对手手牌，不在快照里就不该留成幽灵条目。
#[test]
fn cr45_l2_drops_opp_hand_entries_missing_from_snapshot() {
    let mut t = started(vec![card("A", 11, "MINION")]);
    feed(
        &mut t,
        &[
            zone(20, "", 2, "DECK", "HAND"),
            zone(21, "", 2, "DECK", "HAND"),
        ],
    );
    feed(
        &mut t,
        &[
            PowerEvent::GameStart {
                synthesized: None,
                reconnect: Some(true),
                log_time: None,
            },
            snap(zone(20, "", 2, "CREATED", "HAND")),
        ],
    );
    assert!(t.cs.opp_hand.contains_key(&20));
    assert!(!t.cs.opp_hand.contains_key(&21), "快照里没有的不留");
}

/* ─────────────── CR-46 ─────────────── */

/// 只有一条规则的桩：我方施放法术 → 排除 `S_CAT`（猫戏法一类）；其余同 `NoRules`。
struct SpellRules(hm_core::tracker::rules_api::NoRules);

mod spell_rules {
    use super::SpellRules;
    use hm_core::cards_db::CardData;
    use hm_core::tracker::rules_api::{
        CounterTable, PlayerCounterTagKind, PoolKind, RulesProvider, SecretTrigger,
        SecretTriggerCtx, SecretTriggerInfo,
    };
    use hm_core::types::OracleKind;

    impl RulesProvider for SpellRules {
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
            if t == SecretTrigger::SpellPlayed {
                vec!["S_CAT".into()]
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

fn spell_played(entity_id: i64, secret_triggered_in_play: Option<bool>) -> PowerEvent {
    let mut ev = played(entity_id, "FB", 1, "PLAY");
    if let PowerEvent::Zone {
        secret_triggered_in_play: flag,
        ..
    } = &mut ev
    {
        *flag = secret_triggered_in_play;
    }
    ev
}

fn secret_tracker() -> Tracker {
    let mut t = started(vec![card("FB", 13, "SPELL")]);
    t = t.with_rules(Box::new(SpellRules(hm_core::tracker::rules_api::NoRules)));
    feed(&mut t, &[zone(50, "", 2, "HAND", "SECRET")]);
    t
}

/// CR-46：法术被法术反制（PLAY 块内嵌套奥秘 TRIGGER）时，不按「已施放」排除其它奥秘。
#[test]
fn cr46_countered_spell_does_not_eliminate_other_secrets() {
    let mut t = secret_tracker();
    feed(
        &mut t,
        &[
            zone(12, "FB", 1, "DECK", "HAND"),
            spell_played(12, Some(true)),
        ],
    );
    assert!(
        !t.cs.active_secrets[&50].contains("S_CAT"),
        "被反制的法术不算施放"
    );
}

/// CR-46 对照：正常施放照常排除。
#[test]
fn cr46_resolved_spell_still_eliminates() {
    let mut t = secret_tracker();
    feed(
        &mut t,
        &[zone(12, "FB", 1, "DECK", "HAND"), spell_played(12, None)],
    );
    assert!(t.cs.active_secrets[&50].contains("S_CAT"));
}

/* ─────────────── IR2-I2-06：幸运币的「非起始卡组牌」口径两侧一致 ─────────────── */

/// 开局（setup 阶段）的区移动。
fn setup(mut ev: PowerEvent) -> PowerEvent {
    if let PowerEvent::Zone { setup_phase, .. } = &mut ev {
        *setup_phase = true;
    }
    ev
}

/// IR2-I2-06：后手的幸运币打出——两侧都计入「非起始卡组牌」（对手侧 setup 阶段 CREATED→HAND 记
/// 「生成」，旧实现的我方却挡在 setup 判定外，两侧口径相反）。
#[test]
fn ir2_i2_06_opening_coin_counts_as_not_in_deck_on_both_sides() {
    let mut t = started(vec![card("GAME_005", 1746, "SPELL")]);
    feed(
        &mut t,
        &[
            setup(zone(70, "GAME_005", 1, "CREATED", "HAND")),
            played(70, "GAME_005", 1, "PLAY"),
        ],
    );
    assert_eq!(t.cs.my_not_in_deck_played, 1, "我方幸运币计入");
    feed(
        &mut t,
        &[
            setup(zone(71, "GAME_005", 2, "CREATED", "HAND")),
            played(71, "GAME_005", 2, "PLAY"),
        ],
    );
    assert_eq!(t.cs.opp_not_in_deck_played, 1, "对手幸运币计入（口径不变）");
}

/// IR2-I2-06：我方在手的幸运币带「获得」标记，与对手面板的「生成」对称；开局以 CREATED→HAND
/// 放进手里的其它牌（合成夹具的起手写法）照旧不算。
#[test]
fn ir2_i2_06_opening_coin_in_hand_is_marked_gained() {
    let mut t = started(vec![
        card("GAME_005", 1746, "SPELL"),
        card("A", 11, "MINION"),
    ]);
    feed(
        &mut t,
        &[
            setup(zone(70, "GAME_005", 1, "CREATED", "HAND")),
            setup(zone(71, "A", 1, "CREATED", "HAND")),
        ],
    );
    assert!(t.cs.my_hand_gained.contains_key(&70), "幸运币带「获得」");
    assert!(!t.cs.my_hand_gained.contains_key(&71));
}

/// 已知的公开附魔实体驱动永久效果，不从战吼是否打出猜条件；沿用区域/揭示/重连事件验证生命周期。
#[test]
fn permanent_player_effects_follow_live_enchantments() {
    use hm_core::types::EffectKind;
    let rules = hm_core::rules::RuleSet::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules"),
    );
    let mut t = started(vec![
        card("BE_852", 129842, "MINION"),
        card("BE_852e", 133123, "ENCHANTMENT"),
        card("BE_852e2", 135044, "ENCHANTMENT"),
        card("BE_250", 129112, "SPELL"),
        card("BE_250e", 129741, "ENCHANTMENT"),
    ])
    .with_rules(Box::new(rules));
    feed(&mut t, &[played(10, "BE_852", 1, "PLAY")]);
    assert!(t.effects_vm().is_none(), "打出本体不等于效果已成立");
    feed(
        &mut t,
        &[
            zone(20, "BE_852e", 1, "CREATED", "PLAY"),
            zone(21, "BE_852e", 1, "CREATED", "PLAY"),
            zone(22, "BE_852e2", 1, "CREATED", "PLAY"),
            zone(30, "BE_250e", 2, "CREATED", "PLAY"),
            zone(31, "BE_250e", 2, "CREATED", "PLAY"),
        ],
    );
    let vm = t.effects_vm().unwrap();
    assert_eq!(vm.mine.len(), 1, "随从上的复制亡语附魔不是玩家效果");
    assert_eq!(vm.mine[0].kind, EffectKind::Permanent);
    assert_eq!(vm.mine[0].card_id, "BE_852");
    assert_eq!(vm.mine[0].stacks, Some(2));
    assert_eq!(vm.opp.len(), 1, "不可叠加的效果只展示一项");
    assert_eq!(vm.opp[0].stacks, None);
    feed(&mut t, &[zone(20, "BE_852e", 1, "PLAY", "REMOVEDFROMGAME")]);
    assert_eq!(t.effects_vm().unwrap().mine[0].stacks, None);
    // 重连只还原真实重放的永久实体，已消失的对手附魔不留幽灵。
    let mut replay = zone(21, "BE_852e", 1, "CREATED", "PLAY");
    if let PowerEvent::Zone {
        synthesized_snapshot,
        ..
    } = &mut replay
    {
        *synthesized_snapshot = Some(true);
    }
    feed(
        &mut t,
        &[
            PowerEvent::GameStart {
                synthesized: Some(true),
                reconnect: Some(true),
                log_time: None,
            },
            replay,
            zone(40, "BE_852", 1, "DECK", "HAND"),
        ],
    );
    let vm = t.effects_vm().unwrap();
    assert_eq!(vm.mine.len(), 1);
    assert!(vm.opp.is_empty());
    feed(&mut t, &[zone(21, "BE_852e", 1, "PLAY", "GRAVEYARD")]);
    assert!(t.effects_vm().is_none());
}
