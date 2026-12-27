//! 构筑追踪器的单点回归。
//!
//! 每条先按旧行为写成红测，再修到绿。区移动经 [`PowerLogParser`] 产生后喂 [`Tracker`]，
//! 其它事件（换控 / 揭示 / 回合）仍可直接构造；断言会话字段或 VM，出问题时能直接指到分支。

use hm_contract::types::OppHandOrigin;
use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::test_support::scenario::{self, dealt, header};
use hm_core::test_support::{MapCardsDb, SecretPoolRule};
use hm_core::tracker::Tracker;

fn card(id: &str, dbf_id: i64, card_type: &str) -> CardData {
    CardData {
        collectible: false,
        ..hm_core::test_support::scenario::named_card(2, id, dbf_id, card_type)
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
    // 共用替身：精确 id、职业按 id 取、奥秘池 = 卡库里全部带 SECRET 机制的牌
    let db = MapCardsDb {
        class_lookup: true,
        secrets_by_mechanic: SecretPoolRule::AllMechanic,
        ..MapCardsDb::from_cards(cards)
    };
    Tracker::new(Box::new(db)).with_now(Box::new(|| 1_789_819_200_000))
}

/// 解析器开一局（本地 = 1、对手 = 2）：`deal` 在开局发牌期建好，再接 `text`。
fn begin(t: &mut Tracker, deal: &str, text: &str) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    feed(t, &header(&mut p));
    feed(
        t,
        &[PowerEvent::LocalPlayer {
            player_id: 1,
            name: Some("Me#1".into()),
        }],
    );
    log(t, &mut p, &(dealt(deal) + text));
    p
}

/// [`begin`] 到第 3 回合（我方回合）。
fn begun(mut t: Tracker, deal: &str) -> (Tracker, PowerLogParser) {
    let p = begin(
        &mut t,
        deal,
        "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1",
    );
    (t, p)
}

/// 定义块最后一行是续行时补一条 STEP，让解析器封口（与金标 `lines` 同口径）。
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

/// 手里的 `eid` 打出（PLAY 块内进场）。
fn play(eid: i64) -> String {
    format!(">PLAY {eid} 0\n@{eid} z=PLAY\n.")
}

/// 重连快照头：CREATE_GAME 的 GameEntity 已在 MAIN_ACTION，后接两名玩家。
const RECONNECT_HEAD: &str = "CREATE_GAME
GameEntity EntityID=1
:STEP=MAIN_ACTION
Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
:t=PLAYER
Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
:t=PLAYER
";

/// 客户端内重连：解析器按 GameEntity 头部 STEP 判重连，随后的定义是快照对齐。
fn reconnect(t: &mut Tracker, entities: &str) {
    let mut p = PowerLogParser::new();
    log(
        t,
        &mut p,
        &format!("{RECONNECT_HEAD}{entities}@1 STEP=MAIN_ACTION"),
    );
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
    t.cs.history.opp_deck_imported = true;
    t.cs.history.opp_deck.add(dbf_id, 2);
}

/// 对手导入卡组里 `dbf_id` 那一行的剩余张数（没有这一行即用例失败）。
fn opp_remaining(t: &Tracker, dbf_id: i64) -> i64 {
    t.cs.history
        .opp_deck
        .get(dbf_id)
        .expect("对手卡组条目")
        .remaining
}

/* ────────────────────────────── */

/// 被效果从手牌拉上场（无 PLAY 块、`being_played=false`）不是「打出」。
#[test]
fn cr47_hand_to_play_without_play_block_is_not_a_play() {
    let (mut t, mut p) = begun(
        tracker(vec![card("A", 11, "MINION")]),
        "10:A:1:DECK 20:A:2:DECK 11:A:1:DECK 21:A:2:DECK",
    );
    log(
        &mut t,
        &mut p,
        "@10 z=HAND\n@10 z=PLAY\n@20 z=HAND\n@20 z=PLAY",
    );
    assert_eq!(t.cs.played.mine.get("A"), None, "我方被拉上场不计打出");
    assert_eq!(t.cs.played.opp.get("A"), None, "对手被拉上场不计打出");
    log(
        &mut t,
        &mut p,
        &format!(
            "@11 z=HAND\n{}\n@21 z=HAND\n>PLAY 21 0\n~21 A\n:p=2\n:t=M\n:z=PLAY\n.",
            play(11)
        ),
    );
    assert_eq!(t.cs.played.mine.get("A"), Some(&1));
    assert_eq!(t.cs.played.opp.get("A"), Some(&1));
}

/// 「获得」的牌被拉上场，也不计「打出非卡组牌」。
#[test]
fn cr47_pulled_gained_card_is_not_counted_as_not_in_deck_played() {
    let (mut t, mut p) = begun(tracker(vec![card("A", 11, "MINION")]), "");
    log(
        &mut t,
        &mut p,
        "+10 A\n:p=1\n:t=M\n:z=SETASIDE\n@10 z=HAND\n@10 z=PLAY",
    );
    assert_eq!(t.cs.history.not_in_deck_played.mine, 0);
}

/* ────────────────────────────── */

/// 对手被弹回手的原卡组牌不是「生成」，重打不计 `opp_not_in_deck_played`。
#[test]
fn cr10_bounced_opp_card_is_not_marked_created() {
    let (mut t, mut p) = begun(tracker(vec![card("A", 11, "MINION")]), "20:A:2:DECK");
    log(
        &mut t,
        &mut p,
        "@20 z=HAND\n>PLAY 20 0\n~20 A\n:p=2\n:t=M\n:z=PLAY\n.\n@20 z=HAND",
    );
    let rec = t.cs.opp_hand.get(&20).expect("弹回手的牌在对手手里");
    assert_ne!(rec.origin, OppHandOrigin::Created, "原卡组牌弹回不是生成");
    log(&mut t, &mut p, &play(20));
    assert_eq!(t.cs.history.not_in_deck_played.opp, 0);
    assert_eq!(t.cs.played.opp.get("A"), Some(&2));
}

/// 对照：真生成的牌（CREATED→HAND）重打照常计。
#[test]
fn cr10_created_opp_card_still_counts() {
    let (mut t, mut p) = begun(tracker(vec![card("A", 11, "MINION")]), "");
    log(
        &mut t,
        &mut p,
        &format!("+20 A\n:p=2\n:t=M\n:z=HAND\n{}", play(20)),
    );
    assert_eq!(t.cs.history.not_in_deck_played.opp, 1);
}

/* ────────────────────────────── */

/// 对手牌库里的「生成牌」被换控进我方牌库，不能扣对手卡组剩余。
#[test]
fn cr13_control_change_of_generated_opp_deck_card_keeps_opp_remaining() {
    let (mut t, mut p) = begun(tracker(vec![card("A", 11, "MINION")]), "");
    import_opp_deck(&mut t, 11);
    log(&mut t, &mut p, "+30 A\n:p=2\n:t=M\n:z=DECK");
    assert!(t.cs.history.opp_deck_generated.contains(&30));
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
    assert_eq!(opp_remaining(&t, 11), 2, "生成牌不占原卡组");
}

/// 已扣过账的实体换控不再二次扣。
#[test]
fn cr13_control_change_does_not_double_debit() {
    let mut t = started(vec![card("A", 11, "MINION")]);
    import_opp_deck(&mut t, 11);
    t.cs.history.opp_deck_origin.insert(31, "A".into());
    t.cs.history.opp_deck_debited.insert(31);
    t.cs.history.opp_deck.get_mut(11).expect("条目").remaining = 1;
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
    assert_eq!(opp_remaining(&t, 11), 1);
}

/// 对照：原卡组牌换控照常扣一次。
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
    assert_eq!(opp_remaining(&t, 11), 1);
}

/* ────────────────────────────── */

/// 我方牌库隐藏离开、进了对手手牌，对手打出后揭示身份——扣的是**我方**的账，
/// 不能记到对手卡组上。
#[test]
fn cr49_my_hidden_deck_card_played_by_opp_debits_my_side() {
    let (mut t, mut p) = begun(tracker(vec![card("A", 11, "MINION")]), "40::1:DECK");
    import_opp_deck(&mut t, 11);
    log(&mut t, &mut p, "~40 \n:p=2\n:z=HAND");
    assert!(t.cs.pending_deck_exit.contains_key(&40), "前置：挂账");
    log(&mut t, &mut p, &format!("~40 A\n:z=HAND\n{}", play(40)));
    assert_eq!(opp_remaining(&t, 11), 2, "对手卡组剩余不动");
    assert!(!t.cs.history.opp_deck_debited.contains(&40));
    assert!(t.cs.my_deck_debited.contains(&40), "我方那本账销掉");
    assert!(!t.cs.pending_deck_exit.contains_key(&40));
}

#[test]
fn hidden_shuffled_copy_leaving_the_deck_preserves_a_known_copy_of_the_same_card() {
    use hm_core::deckstring::DeckDefinition;

    for destination in ["HAND", "GRAVEYARD"] {
        for reveal_late in [false, true] {
            let mut t = tracker(vec![card("A", 11, "MINION"), card("REV_946", 12, "MINION")]);
            let code = scenario::deck_code(&DeckDefinition {
                format: 2,
                heroes: vec![637],
                cards: vec![(11, 1), (12, 1)],
                sideboards: Vec::new(),
            });
            t.set_active_deck(&code).expect("starting deck");
            let (mut t, mut p) = begun(t, "10:A:1:DECK 40:REV_946:1:HAND");
            log(
                &mut t,
                &mut p,
                "+51 A\n:p=1\n:t=MINION\n:z=DECK\n+52\n:p=1\n:z=DECK",
            );
            assert_eq!(t.cs.created.get("A"), Some(&1));
            assert_eq!(t.cs.created.get("?"), Some(&1));

            if reveal_late {
                log(&mut t, &mut p, &format!("@52 ZONE={destination}"));
                assert!(t.cs.pending_deck_exit.contains_key(&52));
            }
            let reveal = format!("~52 A\n:p=1\n:t=MINION\n:z={destination}");
            log(&mut t, &mut p, &reveal);
            log(&mut t, &mut p, &reveal);

            assert_eq!(
                t.cs.created.get("A"),
                Some(&1),
                "{destination}, {reveal_late}"
            );
            assert_eq!(t.cs.created.get("?").copied().unwrap_or(0), 0);
            assert!(t.cs.my_deck_debited.contains(&52));
            assert!(!t.cs.my_deck_debited.contains(&51));
            assert!(!t.cs.pending_deck_exit.contains_key(&52));
            let deck = t.deck_vm().expect("own deck projection");
            let starting = deck.cards.iter().find(|card| card.card_id == "A").unwrap();
            assert_eq!(starting.remaining, 1);
        }
    }
}

#[test]
fn hidden_shuffled_copy_revealed_on_return_updates_its_existing_deck_slot() {
    let (mut t, mut p) = begun(tracker(vec![card("A", 11, "MINION")]), "");
    log(
        &mut t,
        &mut p,
        "+51 A\n:p=1\n:t=MINION\n:z=DECK\n+52\n:p=1\n:z=DECK\n@52 ZONE=HAND",
    );
    assert!(t.cs.pending_deck_exit.contains_key(&52));

    log(&mut t, &mut p, "~52 A\n:p=1\n:t=MINION\n:z=DECK");
    assert!(!t.cs.pending_deck_exit.contains_key(&52));
    assert_eq!(t.cs.created.get("A"), Some(&2));
    assert_eq!(t.cs.created.get("?").copied().unwrap_or(0), 0);

    log(&mut t, &mut p, "@52 ZONE=GRAVEYARD");
    assert_eq!(t.cs.created.get("A"), Some(&1));
    assert_eq!(t.cs.created.get("?").copied().unwrap_or(0), 0);
}

/* ────────────────────────────── */

fn secret_cards() -> Vec<CardData> {
    vec![
        secret("S1", 101),
        secret("S2", 102),
        secret("S3", 103),
        CardData {
            card_class: Some("MAGE".into()),
            ..card("HERO_08", 900, "HERO")
        },
    ]
}

fn secret_setup() -> (Tracker, PowerLogParser) {
    let (mut t, p) = begun(tracker(secret_cards()), "");
    t.cs.heroes.insert(2, "HERO_08".into());
    (t, p)
}

fn tracker_with_repo_rules(cards: Vec<CardData>) -> Tracker {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/rules");
    tracker(cards).with_rules(Box::new(hm_core::rules::RuleSet::load(&dir)))
}

/// 原始牌库公开 Fabled 成员才推断同组，生成牌不触发；已见成员不重复猜测。
#[test]
fn b2_20_fabled_guesses_follow_original_deck_evidence() {
    let (mut t, mut p) = begun(
        tracker_with_repo_rules(vec![
            card("TIME_609", 1, "MINION"),
            card("TIME_609t1", 2, "MINION"),
            card("TIME_609t2", 3, "MINION"),
        ]),
        "60:TIME_609t1:2:DECK 61:TIME_609t2:2:DECK",
    );
    log(&mut t, &mut p, "+50 TIME_609\n:p=2\n:t=M\n:z=HAND");
    assert!(t.opp_vm().guess.is_none(), "生成同名牌不证明完整组合");
    log(&mut t, &mut p, "@50 z=DECK\n@50 z=HAND");
    assert!(
        t.opp_vm().guess.is_none(),
        "生成后洗入再抽到仍非原始牌库证据"
    );
    log(
        &mut t,
        &mut p,
        "@60 z=HAND\n>PLAY 60 0\n~60 TIME_609t1\n:p=2\n:t=M\n:z=PLAY\n.",
    );
    let guesses = t.opp_vm().guess.unwrap();
    assert_eq!(guesses.len(), 1, "公开过的主卡和姊妹不重复预测");
    assert_eq!(guesses[0].card_id, "TIME_609t2");
    assert_eq!(guesses[0].fabled, Some(true));
    log(&mut t, &mut p, "~61 TIME_609t2\n:p=2\n:t=M\n:z=HAND");
    assert!(t.opp_vm().guess.is_none());
}

#[test]
fn azshara_predicts_the_two_locations_from_the_original_deck() {
    let (mut t, mut p) = begun(
        tracker_with_repo_rules(vec![
            card("TIME_211", 1, "MINION"),
            card("TIME_211t1", 2, "LOCATION"),
            card("TIME_211t2", 3, "LOCATION"),
            card("TIME_211a", 4, "SPELL"),
            card("TIME_211b", 5, "SPELL"),
        ]),
        "60:TIME_211:2:DECK",
    );
    log(
        &mut t,
        &mut p,
        "@60 z=HAND\n>PLAY 60 0\n~60 TIME_211\n:p=2\n:t=M\n:z=PLAY\n.",
    );
    let mut ids: Vec<_> = t
        .opp_vm()
        .guess
        .unwrap()
        .into_iter()
        .map(|c| c.card_id)
        .collect();
    ids.sort();
    assert_eq!(ids, ["TIME_211t1", "TIME_211t2"]);
}

fn candidates(t: &Tracker) -> Vec<(String, bool)> {
    t.secrets_vm()
        .expect("有活跃奥秘")
        .candidates
        .into_iter()
        .map(|c| (c.card_id, c.possible))
        .collect()
}

/// 同一玩家在场奥秘不可同名——揭示出 S1 后，其余与它同时在场的未知奥秘不可能是 S1。
#[test]
fn cr48_revealed_secret_excludes_itself_from_other_active_secrets() {
    let (mut t, mut p) = secret_setup();
    log(
        &mut t,
        &mut p,
        "+50\n:p=2\n:t=S\n:z=HAND\n+51\n:p=2\n:t=S\n:z=HAND\n@50 z=SECRET\n@51 z=SECRET",
    );
    feed(
        &mut t,
        &[PowerEvent::Reveal {
            deck_observation: Default::default(),
            entity_id: 50,
            card_id: "S1".into(),
            controller: 2,
            zone: "SECRET".into(),
            premium: 0,
            identity_changed: None,
            creator_dbf_id: None,
            creator_card_id: None,
        }],
    );
    log(&mut t, &mut p, "~50 S1\n:z=SECRET\n@50 z=GRAVEYARD");
    assert!(
        t.cs.active_secrets
            .get(&51)
            .is_some_and(|s| s.contains("S1")),
        "与 S1 同时在场的奥秘排除 S1"
    );
}

/// 身份已知的在场奥秘（被偷来的我方奥秘）同样并入其余未知奥秘的排除。
#[test]
fn cr48_known_secret_is_excluded_from_unknown_candidates() {
    let (mut t, mut p) = secret_setup();
    log(
        &mut t,
        &mut p,
        "+51\n:p=2\n:t=S\n:z=HAND\n@51 z=SECRET\n+52 S2\n:p=1\n:t=S\n:z=HAND\n@52 z=SECRET",
    );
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

/* ────────────────────────────── */

/// 客户端内断线重连同一局重打 CREATE_GAME + 全量快照。快照重放不得覆盖对手手牌的
/// 入手回合与来源、我方入手回合、对手奥秘排除集，也不得重复计对手召唤。
#[test]
fn cr45_l2_snapshot_replay_keeps_live_model() {
    let (mut t, mut p) = begun(
        tracker(vec![card("A", 11, "MINION"), card("B", 12, "MINION")]),
        "20::2:DECK 10:A:1:DECK",
    );
    log(
        &mut t,
        &mut p,
        "@20 z=HAND\n@10 z=HAND\n+50\n:p=2\n:t=S\n:z=HAND\n@50 z=SECRET\n+60 B\n:p=2\n:t=M\n:z=PLAY",
    );
    t.cs.active_secrets
        .get_mut(&50)
        .expect("前置：对手奥秘在场")
        .insert("S1".into());
    assert_eq!(t.cs.history.opp_summoned.get("B").map(|r| r.count), Some(1));
    feed(
        &mut t,
        &[PowerEvent::Turn {
            turn: 7,
            current_player_id: 1,
        }],
    );
    reconnect(
        &mut t,
        "+20\n:p=2\n:z=HAND\n+10 A\n:p=1\n:t=M\n:z=HAND\n+50\n:p=2\n:t=S\n:z=SECRET\n+60 B\n:p=2\n:t=M\n:z=PLAY\n",
    );
    let rec = t.cs.opp_hand.get(&20).expect("对手手牌还在");
    assert_eq!(rec.turn, 3, "对手入手回合保留");
    assert_eq!(rec.origin, OppHandOrigin::Drawn, "对手来源保留");
    assert_eq!(
        t.cs.history.my_hand_enter_turn.get(&10).map(|e| e.turn),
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
        t.cs.history.opp_summoned.get("B").map(|r| r.count),
        Some(1),
        "快照重放不是召唤"
    );
}

/// 断线期间已离手的对手手牌，不在快照里就不该留成幽灵条目。
#[test]
fn cr45_l2_drops_opp_hand_entries_missing_from_snapshot() {
    let (mut t, mut p) = begun(
        tracker(vec![card("A", 11, "MINION")]),
        "20::2:DECK 21::2:DECK",
    );
    log(&mut t, &mut p, "@20 z=HAND\n@21 z=HAND");
    reconnect(&mut t, "+20\n:p=2\n:z=HAND\n");
    assert!(t.cs.opp_hand.contains_key(&20));
    assert!(!t.cs.opp_hand.contains_key(&21), "快照里没有的不留");
}

/* ────────────────────────────── */

/// 只有一条规则的桩：我方施放法术 → 排除 `S_CAT`（猫戏法一类）；其余同 `NoRules`。
struct SpellRules(hm_core::tracker::rules_api::NoRules);

mod spell_rules {
    use super::SpellRules;
    use hm_contract::types::OracleKind;
    use hm_core::cards_db::CardData;
    use hm_core::rules::pools::PoolKind;
    use hm_core::rules::secrets::{SecretTrigger, SecretTriggerCtx, SecretTriggerInfo};
    use hm_core::rules::special_counters::PlayerCounterTagKind;
    use hm_core::tracker::rules_api::{CounterTable, RulesProvider};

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
        fn pool_kind_of(&self, c: &str) -> Option<PoolKind> {
            self.0.pool_kind_of(c)
        }
    }
}

fn secret_tracker() -> (Tracker, PowerLogParser) {
    let (mut t, mut p) = begun(
        tracker(vec![card("FB", 13, "SPELL")])
            .with_rules(Box::new(SpellRules(hm_core::tracker::rules_api::NoRules))),
        "12:FB:1:DECK",
    );
    log(&mut t, &mut p, "+50\n:p=2\n:t=S\n:z=HAND\n@50 z=SECRET");
    (t, p)
}

/// 法术被法术反制（PLAY 块内嵌套奥秘 TRIGGER）时，不按「已施放」排除其它奥秘。
#[test]
fn cr46_countered_spell_does_not_eliminate_other_secrets() {
    let (mut t, mut p) = secret_tracker();
    log(
        &mut t,
        &mut p,
        "@12 z=HAND\n>PLAY 12 0\n@12 z=PLAY\n>TRIGGER 50 0\n@12 COUNTER=1\n.\n.",
    );
    assert!(
        !t.cs.active_secrets[&50].contains("S_CAT"),
        "被反制的法术不算施放"
    );
}

/// 对照：正常施放照常排除。
#[test]
fn cr46_resolved_spell_still_eliminates() {
    let (mut t, mut p) = secret_tracker();
    log(&mut t, &mut p, &format!("@12 z=HAND\n{}", play(12)));
    assert!(t.cs.active_secrets[&50].contains("S_CAT"));
}

/* ─────────────── 幸运币的「非起始卡组牌」口径两侧一致 ─────────────── */

/// 后手的幸运币打出——两侧都计入「非起始卡组牌」（对手侧 setup 阶段 CREATED→HAND 记
/// 「生成」，旧实现的我方却挡在 setup 判定外，两侧口径相反）。
#[test]
fn ir2_i2_06_opening_coin_counts_as_not_in_deck_on_both_sides() {
    let (mut t, mut p) = begun(
        tracker(vec![card("GAME_005", 1746, "SPELL")]),
        "70:GAME_005:1:HAND 71:GAME_005:2:HAND",
    );
    log(&mut t, &mut p, &play(70));
    assert_eq!(t.cs.history.not_in_deck_played.mine, 1, "我方幸运币计入");
    log(&mut t, &mut p, &play(71));
    assert_eq!(
        t.cs.history.not_in_deck_played.opp, 1,
        "对手幸运币计入（口径不变）"
    );
}

/// 我方在手的幸运币带「获得」标记，与对手面板的「生成」对称；开局以 CREATED→HAND
/// 放进手里的其它牌（合成夹具的起手写法）照旧不算。
#[test]
fn ir2_i2_06_opening_coin_in_hand_is_marked_gained() {
    let (t, _) = begun(
        tracker(vec![
            card("GAME_005", 1746, "SPELL"),
            card("A", 11, "MINION"),
        ]),
        "70:GAME_005:1:HAND 71:A:1:HAND",
    );
    assert!(t.cs.my_hand_gained.contains_key(&70), "幸运币带「获得」");
    assert!(!t.cs.my_hand_gained.contains_key(&71));
}

/// 已知的公开附魔实体驱动永久效果，不从战吼是否打出猜条件；沿用区域/揭示/重连事件验证生命周期。
#[test]
fn permanent_player_effects_follow_live_enchantments() {
    use hm_contract::types::EffectKind;
    let rules = hm_core::rules::RuleSet::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules"),
    );
    let t = tracker(vec![
        card("BE_852", 129842, "MINION"),
        card("BE_852e", 133123, "ENCHANTMENT"),
        card("BE_852e2", 135044, "ENCHANTMENT"),
        card("BE_250", 129112, "SPELL"),
        card("BE_250e", 129741, "ENCHANTMENT"),
    ])
    .with_rules(Box::new(rules));
    let (mut t, mut p) = begun(t, "10:BE_852:1:HAND 40:BE_852:1:DECK");
    log(&mut t, &mut p, &play(10));
    assert!(t.effects_vm().is_none(), "打出本体不等于效果已成立");
    log(
        &mut t,
        &mut p,
        "+20 BE_852e
:p=1
:t=ENCHANTMENT
:z=PLAY
+21 BE_852e
:p=1
:t=ENCHANTMENT
:z=PLAY
+22 BE_852e2
:p=1
:t=ENCHANTMENT
:z=PLAY
+30 BE_250e
:p=2
:t=ENCHANTMENT
:z=PLAY
+31 BE_250e
:p=2
:t=ENCHANTMENT
:z=PLAY",
    );
    let vm = t.effects_vm().unwrap();
    assert_eq!(vm.mine.len(), 1, "随从上的复制亡语附魔不是玩家效果");
    assert_eq!(vm.mine[0].kind, EffectKind::Permanent);
    assert_eq!(vm.mine[0].card_id, "BE_852");
    assert_eq!(vm.mine[0].stacks, Some(2));
    assert_eq!(vm.opp.len(), 1, "不可叠加的效果只展示一项");
    assert_eq!(vm.opp[0].stacks, None);
    log(&mut t, &mut p, "@20 z=REMOVEDFROMGAME");
    assert_eq!(t.effects_vm().unwrap().mine[0].stacks, None);
    reconnect(&mut t, "+21 BE_852e\n:p=1\n:t=ENCHANTMENT\n:z=PLAY\n");
    log(&mut t, &mut p, "@40 z=HAND");
    let vm = t.effects_vm().unwrap();
    assert_eq!(vm.mine.len(), 1);
    assert!(vm.opp.is_empty());
    log(&mut t, &mut p, "@21 z=GRAVEYARD");
    assert!(t.effects_vm().is_none());
}

/// 跨局复用同一个 [`PowerLogParser`] 时，`spell_damage_turns` 在开新局时清零，
/// 不会因上一局同回合已记过法术伤害而吞掉新局同一回合的 `SPELL_DAMAGE_TURN_TAG`。
#[test]
fn spell_damage_turns_reset_between_games() {
    let cards = || {
        vec![
            card("CATA_483", 120001, "MINION"),
            card("CS2_029", 315, "SPELL"),
            card("HERO_08", 637, "HERO"),
        ]
    };
    let mut p = PowerLogParser::new();
    let mut t1 = tracker(cards());
    feed(&mut t1, &header(&mut p));
    feed(
        &mut t1,
        &[PowerEvent::LocalPlayer {
            player_id: 1,
            name: Some("Me#1".into()),
        }],
    );
    let ev1 = scenario::lines(
        &mut p,
        "+5 HERO_08\n:t=H\n:p=2\n:z=PLAY\n@3 HERO_ENTITY=5\n\
         +10 CATA_483\n:t=M\n:p=1\n:z=HAND\n\
         +11 CS2_029\n:t=S\n:p=1\n:z=HAND\n\
         @1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1\n\
         >PLAY 11 5\n@11 z=PLAY\n>POWER 11 5\nMETA_DATA - Meta=DAMAGE Data=6 InfoCount=1\nInfo[0] = 5\n.\n@11 z=GRAVEYARD\n.",
    );
    feed(&mut t1, &ev1);
    assert!(ev1.iter().any(|e| matches!(
        e,
        PowerEvent::PlayerTag {
            player_id: 1,
            tag,
            value: 3
        } if tag == "HM_SPELL_DAMAGE_TURN"
    )));

    let mut t2 = tracker(cards());
    feed(&mut t2, &header(&mut p));
    feed(
        &mut t2,
        &[PowerEvent::LocalPlayer {
            player_id: 1,
            name: Some("Me#1".into()),
        }],
    );
    let ev2 = scenario::lines(
        &mut p,
        "+5 HERO_08\n:t=H\n:p=2\n:z=PLAY\n@3 HERO_ENTITY=5\n\
         +10 CATA_483\n:t=M\n:p=1\n:z=HAND\n\
         +11 CS2_029\n:t=S\n:p=1\n:z=HAND\n\
         @1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1\n\
         >PLAY 11 5\n@11 z=PLAY\n>POWER 11 5\nMETA_DATA - Meta=DAMAGE Data=6 InfoCount=1\nInfo[0] = 5\n.\n@11 z=GRAVEYARD\n.",
    );
    feed(&mut t2, &ev2);
    assert!(
        ev2.iter().any(|e| matches!(
            e,
            PowerEvent::PlayerTag {
                player_id: 1,
                tag,
                value: 3
            } if tag == "HM_SPELL_DAMAGE_TURN"
        )),
        "新局第 3 回合的法术伤害不被上一局残留抑制"
    );
}

/// 起始牌库实体在牌库内原地变形（`CHANGE_ENTITY`）成疫病同名牌后，抽起该槽位不得误扣洗入的衍生疫病计数。
#[test]
fn in_place_deck_transform_does_not_debit_created_plagues() {
    let mut t = tracker(vec![
        card("ORIG_1", 9001, "MINION"),
        card("TTN_450t", 9002, "SPELL"),
    ]);
    t.deck.add(9001, 1);
    let (mut t, mut p) = begun(t, "40:ORIG_1:1:DECK");
    log(
        &mut t,
        &mut p,
        "+90 TTN_450t\n:t=S\n:p=1\n:z=DECK\n!40 TTN_450t\n:t=S\n:p=1\n:z=DECK",
    );
    log(&mut t, &mut p, "@40 z=HAND");
    let vm = t.deck_vm().expect("deck vm");
    let plague = vm
        .created_cards
        .iter()
        .find(|c| c.card_id == "TTN_450t")
        .expect("衍生疫病仍在牌库");
    assert_eq!(plague.count, 1, "抽起变形的原卡组槽位不扣减衍生疫病");
}

/// 手牌原地 `CHANGE_ENTITY` 变形后标记为「获得」，并清理旧身份残留的硬币与锻造状态。
#[test]
fn hand_change_entity_marks_gained_and_clears_coin_and_forged() {
    let (mut t, mut p) = begun(
        tracker(vec![
            card("GAME_005", 1746, "SPELL"),
            card("ORIG_A", 9101, "MINION"),
            card("NEW_B", 9102, "MINION"),
        ]),
        "70:GAME_005:1:HAND 71:ORIG_A:1:HAND",
    );
    log(&mut t, &mut p, "@70 COIN_CARD=1\n@71 FORGED=1");
    assert!(t.cs.coin_entities.contains_key(&70));
    assert!(t.cs.forged_entities.contains(&71));

    log(
        &mut t,
        &mut p,
        "!70 NEW_B\n:t=M\n:p=1\n:z=HAND\n!71 NEW_B\n:t=M\n:p=1\n:z=HAND",
    );
    assert!(!t.cs.coin_entities.contains_key(&70), "变形后不再算硬币");
    assert!(!t.cs.forged_entities.contains(&71), "变形后清理旧锻造标记");
    assert!(t.cs.my_hand_gained.contains_key(&70));
    assert!(
        t.cs.my_hand_gained.contains_key(&71),
        "手牌变形后的新卡面计入获得牌"
    );
}

/// `COUNTERED=1` 标签别名与 `PLAY` 块闭合后的异议类随从反制，均将随从计入被反制而非成功结算。
#[test]
fn countered_tag_and_post_zone_objection_settle_minion_as_countered() {
    let rules = hm_core::rules::RuleSet::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules"),
    );
    let (mut t, mut p) = begun(
        tracker(vec![
            card("ETC_113", 90113, "MINION"),
            card("MAW_006", 79500, "SPELL"),
        ])
        .with_rules(Box::new(rules)),
        "10:ETC_113:1:HAND 11:ETC_113:1:HAND 50:MAW_006:2:SECRET",
    );
    log(
        &mut t,
        &mut p,
        ">PLAY 10 0\n@10 COUNTERED=1\n@10 z=GRAVEYARD\n.",
    );
    assert!(
        t.cs.history.countered_played.mine.contains_key("ETC_113"),
        "COUNTERED=1 归一为反制"
    );
    assert!(
        !t.once_per_game_used(hm_contract::types::MatchSide::Me, "ETC_113"),
        "被反制的随从不记每局一次已生效"
    );

    log(
        &mut t,
        &mut p,
        ">PLAY 11 0\n@11 z=PLAY\n>TRIGGER 50 0\n@11 COUNTER=1\n@11 z=REMOVEDFROMGAME\n.\n.",
    );
    assert_eq!(
        t.cs.history.countered_played.mine.get("ETC_113"),
        Some(&2),
        "PLAY 块闭合后由异议反制移除的随从同样计入被反制"
    );
    assert!(!t.once_per_game_used(hm_contract::types::MatchSide::Me, "ETC_113"));
}

/// 对手莎拉达希尔衍生牌即使未经打出（直接弃入墓地揭示），也照常缩窄同批次其余未揭示梦境手牌的候选池。
#[test]
fn shaladrassil_discarded_dream_narrows_remaining_opponent_dreams() {
    use hm_contract::types::{CardQueryContext, MatchSide};
    let rules = hm_core::rules::RuleSet::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules"),
    );
    let (mut t, mut p) = begun(
        tracker(vec![
            card("EDR_846", 114000, "SPELL"),
            card("DREAM_01", 334, "MINION"),
            card("DREAM_02", 335, "MINION"),
            card("DREAM_03", 336, "SPELL"),
            card("DREAM_04", 338, "SPELL"),
            card("DREAM_05", 339, "SPELL"),
            card("EDR_846t1", 114001, "MINION"),
            card("EDR_846t2", 114002, "MINION"),
            card("EDR_846t3", 114003, "SPELL"),
            card("EDR_846t4", 114004, "SPELL"),
            card("EDR_846t5", 114005, "SPELL"),
        ])
        .with_rules(Box::new(rules)),
        "80:EDR_846:2:HAND",
    );
    log(
        &mut t,
        &mut p,
        "@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n\
         >PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n\
         +90\n:p=2\n:z=HAND\n:CREATOR=80\n\
         +91\n:p=2\n:z=HAND\n:CREATOR=80\n\
         +92\n:p=2\n:z=HAND\n:CREATOR=80\n.\n@80 z=GRAVEYARD\n.\n\
         ~90 DREAM_04\n:p=2\n:t=S\n:z=HAND\n@90 z=GRAVEYARD",
    );
    let query = CardQueryContext {
        side: MatchSide::Opp,
        entity_id: Some(91),
        match_started_at: t.match_started_at().unwrap(),
    };
    let mut ids: Vec<_> = t
        .card_related_context("EDR_846", Some(&query))
        .dynamic
        .expect("同批梦境候选池")
        .cards
        .into_iter()
        .map(|c| c.card_id)
        .collect();
    ids.sort();
    assert_eq!(ids, ["DREAM_01", "DREAM_02", "DREAM_03", "DREAM_05"]);
}
