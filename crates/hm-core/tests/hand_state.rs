//! 手牌状态账本的单点断言：入手回合 / 创建者 / 「获得」/ 减费（COST 标签）/ 滞留回合（游戏回合口径）/
//! 双向偷牌，以及对手手牌行上的同一口径。
//!
//! 金标 `vm.json` 是终局快照，绝大多数 case 的 `inGame` 已经是 `false`，这些账在那里只有零星覆盖；
//! 这里逐事件喂，直接读 `Tracker::cs` 与 `opp_vm()`。
//!
//! 夹具风格同 `tests/dynamic_related.rs`：最小卡库 + 真卡组码导入 + 逐事件喂。

use hm_core::cards_db::CardData;
use hm_core::deckstring::{encode_deckstring, DeckDefinition};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::test_support::scenario::{dealt, header, lines};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::{hand_age_rounds, Tracker};

/* ───────────────────────────── 夹具 ───────────────────────────── */

/// 最小卡库（共用替身）：按 id 建表，别名只做 `CORE_`/`VAN_` 回退，职业按别名取。
fn tiny_db(cards: Vec<CardData>) -> MapCardsDb {
    MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        ..MapCardsDb::from_cards(cards)
    }
}

fn card(id: &str, dbf: i64, name: &str, cost: i64) -> CardData {
    CardData {
        name: name.into(),
        cost,
        card_class: Some("MAGE".into()),
        ..hm_core::test_support::scenario::card(id, dbf, "MINION")
    }
}

fn cards() -> Vec<CardData> {
    vec![
        card("A1", 101, "卡组甲", 3),
        card("A2", 102, "卡组乙", 5),
        card("GEN", 201, "生成物", 4),
        card("MAKER", 202, "创造者", 2),
        card("OPPX", 203, "对手的牌", 6),
    ]
}

fn tracker() -> Tracker {
    Tracker::new(Box::new(tiny_db(cards()))).with_now(Box::new(|| 1_789_819_200_000))
}

/// 导入一份真卡组码（`dbfId` 必须落在上面的卡库里，否则抽牌会被当成「获得」）。
fn import_deck(t: &mut Tracker, entries: &[(i64, i64)]) {
    let def = DeckDefinition {
        format: 2,
        heroes: vec![637],
        cards: entries.to_vec(),
        sideboards: Vec::new(),
    };
    let code = encode_deckstring(&def).expect("编码卡组码");
    t.set_active_deck(&code).expect("导入卡组码");
}

/// 推进 TURN（半回合）。
fn turn_to(t: &mut Tracker, turn: i64) {
    t.feed_power_events(
        &[PowerEvent::Turn {
            turn,
            current_player_id: if turn % 2 == 1 { 1 } else { 2 },
        }],
        false,
        true,
    );
}

/// 解析器开一局（本地玩家 1）：`deal` 在开局发牌期建好（`scenario::dealt`），再接 `text`。
fn begin(t: &mut Tracker, deal: &str, text: &str) -> PowerLogParser {
    let mut p = PowerLogParser::new();
    t.feed_power_events(&header(&mut p), false, true);
    t.feed_power_events(
        &[PowerEvent::LocalPlayer {
            player_id: 1,
            name: Some("Me#1".into()),
        }],
        false,
        true,
    );
    log(&mut p, t, &(dealt(deal) + text));
    p
}

/// [`begin`]，开局发牌期结束在第 `turn` 个半回合、我方行动。
fn start(t: &mut Tracker, turn: i64, deal: &str) -> PowerLogParser {
    begin(
        t,
        deal,
        &format!("@1 TURN={turn}\n@2 CURRENT_PLAYER=1\n@1 STEP=MAIN_READY"),
    )
}

/// 场景行经解析器喂给 tracker（一批）。
fn log(p: &mut PowerLogParser, t: &mut Tracker, text: &str) {
    t.feed_power_events(&lines(p, text), false, true);
}

/// 我方实体 20 = 创造者（在场）造出 `entity_id` 进手。
fn create_with_maker(p: &mut PowerLogParser, t: &mut Tracker, entity_id: i64, card_id: &str) {
    log(
        p,
        t,
        &format!("+{entity_id} {card_id}\n:p=1\n:CREATOR=20\n:z=HAND\n@1 STEP=MAIN_ACTION"),
    );
}

fn tag(entity_id: i64, card_id: &str, tag: &str, value: i64) -> PowerEvent {
    PowerEvent::EntityTag {
        pending_one_mana_cancelled: false,
        pending_two_mana_cancelled: false,
        cached_cost: false,
        whispers_cost_blocks: Vec::new(),
        entity_id,
        controller: 1,
        card_id: card_id.into(),
        tag: tag.into(),
        value,
        card_type: None,
        zone: Some("HAND".into()),
    }
}

/// 我方手牌实体 `id` 的滞留时长（游戏回合），与宿主投影同一个换算。
fn age(t: &Tracker, id: i64) -> i64 {
    hand_age_rounds(
        t.cs.game.turn,
        t.cs.history.my_hand_enter_turn.get(&id).map(|e| e.turn),
        t.cs.turns_in_hand.get(&id).copied(),
    )
}

/* ───────────────────────────── 断言 ───────────────────────────── */

/// 从自己牌库抽到的牌：不记「获得」、没有创建者，入手回合照记。
#[test]
fn drawn_card_is_not_marked_gained() {
    let mut t = tracker();
    import_deck(&mut t, &[(101, 2), (102, 1)]);
    let mut p = start(&mut t, 2, "11:A1:1:DECK");
    log(&mut p, &mut t, "@11 z=HAND");

    assert_eq!(t.cs.my_hand.get(&11).map(String::as_str), Some("A1"));
    assert!(
        !t.cs.my_hand_gained.contains_key(&11),
        "自己牌库抽到的不是「获得」"
    );
    assert!(!t.cs.history.my_hand_creator.contains_key(&11));
    assert_eq!(
        t.cs.history.my_hand_enter_turn.get(&11).map(|e| e.turn),
        Some(2),
        "入手回合"
    );
    assert_eq!(age(&t, 11), 0, "当回合入手，在手 0 回合");
}

/// 生成 / 发现进手：记「获得」与创建者。
#[test]
fn generated_card_records_creator_and_gained() {
    let mut t = tracker();
    import_deck(&mut t, &[(101, 2)]);
    let mut p = start(&mut t, 3, "20:MAKER:1:PLAY");
    create_with_maker(&mut p, &mut t, 21, "GEN");

    assert_eq!(t.cs.my_hand.get(&21).map(String::as_str), Some("GEN"));
    assert!(t.cs.my_hand_gained.contains_key(&21), "非牌库起始牌");
    assert_eq!(
        t.cs.history.my_hand_creator.get(&21).map(String::as_str),
        Some("MAKER")
    );
}

/// 减费：手牌 COST 标签记成实体的现价；标签被撤销（value < 0）后这一条跟着清掉，回到卡库费用。
#[test]
fn cost_tag_wins_and_exposes_base_cost() {
    let mut t = tracker();
    import_deck(&mut t, &[(102, 2)]);
    let mut p = start(&mut t, 4, "31:A2:1:DECK");
    log(&mut p, &mut t, "@31 z=HAND");
    t.feed_power_events(&[tag(31, "A2", "COST", 2)], false, true);
    assert_eq!(t.cs.entity_cost.get(&31), Some(&2), "COST 标签覆盖卡库费用");

    t.feed_power_events(&[tag(31, "A2", "COST", -1)], false, true);
    assert_eq!(t.cs.entity_cost.get(&31), None);
}

/// 滞留时长的单位是**游戏回合**（双方各走一次 = 1 回合），不是 TURN 半回合。
///
/// 口径与真实夹具 `real-arena-underground-2026-09-10` 对齐：TURN 1 入手、终局 TURN 12
/// → 5 个游戏回合（`ceil(12/2) − ceil(1/2)`），不是 11。
#[test]
fn turns_in_hand_counts_game_rounds_not_half_turns() {
    let mut t = tracker();
    import_deck(&mut t, &[(101, 2), (102, 1)]);
    let mut p = start(&mut t, 1, "11:A1:1:DECK");
    log(&mut p, &mut t, "@11 z=HAND");

    // 同一个游戏回合内的后半（对手那半回合）不算一回合
    turn_to(&mut t, 2);
    assert_eq!(age(&t, 11), 0, "TURN 2 仍是第 1 个游戏回合");

    turn_to(&mut t, 3);
    assert_eq!(age(&t, 11), 1);
    turn_to(&mut t, 4);
    assert_eq!(age(&t, 11), 1);
    turn_to(&mut t, 12);
    assert_eq!(age(&t, 11), 5, "不是 11");
}

/// 调度期入手的牌同样按入手 TURN 算滞留。
///
/// 真实日志（`real-arena-underground-2026-09-10/input.log:359` 的 `TURN=1` 早于 `:367` 起的起手发牌）
/// 里调度期入手 TURN 恒为 1；入手 TURN 不能因为是调度期就丢掉、退到 `NUM_TURNS_IN_HAND`
/// （零点在 2，进手当回合即记 2），否则终局 TURN 12 时高报成 7 而不是 5。
#[test]
fn mulligan_cards_count_turns_in_hand_from_the_enter_turn() {
    let mut t = tracker();
    import_deck(&mut t, &[(101, 2), (102, 1)]);
    begin(
        &mut t,
        "11:A1:1:DECK",
        "@1 TURN=1\n@2 CURRENT_PLAYER=1\n@1 STEP=BEGIN_MULLIGAN\n@11 z=HAND\n@1 STEP=MAIN_READY",
    );
    turn_to(&mut t, 12);
    // 标签按真实日志的零点：(12 − 1) + 2 = 13
    t.feed_power_events(&[tag(11, "A1", "NUM_TURNS_IN_HAND", 13)], false, true);

    let entered = t.cs.history.my_hand_enter_turn.get(&11).copied();
    assert_eq!(entered.map(|e| e.from_mulligan), Some(true), "调度期入手");
    assert_eq!(entered.map(|e| e.turn), Some(1), "入手 TURN 照记");
    assert_eq!(
        age(&t, 11),
        5,
        "ceil(12/2) − ceil(1/2) = 5，不是按标签折算的 7"
    );
}

/// 对手手牌行（`OppHandCardVM.turnsInHand`）同样按游戏回合计。
#[test]
fn opp_hand_turns_in_hand_uses_the_same_unit() {
    let mut t = tracker();
    import_deck(&mut t, &[(101, 2)]);
    let mut p = start(&mut t, 1, "61:OPPX:2:DECK");
    log(&mut p, &mut t, "@61 z=HAND");
    turn_to(&mut t, 12);

    let opp_hand = t.opp_vm().hand;
    assert_eq!(opp_hand.len(), 1);
    assert_eq!(opp_hand[0].turn, 1, "入手 TURN 照记半回合");
    assert_eq!(opp_hand[0].turns_in_hand, Some(5), "滞留时长按游戏回合");
}

/// 我从对手手里偷来一张：对手那一行消失，我方保留身份，打出后离手。
#[test]
fn cards_stolen_from_the_opponent_keep_identity_until_played() {
    let mut t = tracker();
    import_deck(&mut t, &[(101, 2)]);
    // 对手先抽到那张牌，再被我换控过来
    let mut p = start(&mut t, 5, "41:OPPX:2:DECK");
    log(&mut p, &mut t, "@41 z=HAND");
    assert_eq!(t.opp_vm().hand.len(), 1, "换控前它在对手手里");

    log(
        &mut p,
        &mut t,
        "~41 OPPX\n:p=1\n:t=M\n:z=HAND\n@1 STEP=MAIN_ACTION",
    );
    assert_eq!(t.cs.my_hand.get(&41).map(String::as_str), Some("OPPX"));
    assert!(t.opp_vm().hand.is_empty(), "对手手里那张已经走了");

    log(&mut p, &mut t, "@41 z=PLAY");
    assert!(!t.cs.my_hand.contains_key(&41));
    assert!(t.opp_vm().hand.is_empty(), "打出后不重建对手的旧手牌");
}

/// 反向：我的牌被对手偷走，标记落在**对手**手牌那一行，我方这边不受影响。
#[test]
fn cards_stolen_by_the_opponent_only_mark_the_opponent_row() {
    let mut t = tracker();
    import_deck(&mut t, &[(101, 2), (102, 1)]);
    let mut p = start(&mut t, 5, "51:A1:1:DECK 52:A2:1:DECK");
    log(&mut p, &mut t, "@51 z=HAND\n@52 z=HAND");
    log(&mut p, &mut t, "@51 CONTROLLER=2");

    let opp_hand = t.opp_vm().hand;
    assert_eq!(opp_hand.len(), 1);
    assert_eq!(opp_hand[0].stolen, Some(true), "对手手里那张标「偷走」");

    assert!(!t.cs.my_hand.contains_key(&51), "被偷走的那张已不在我手里");
    assert!(t.cs.my_hand.contains_key(&52));
    assert_eq!(t.cs.my_hand.get(&52).map(String::as_str), Some("A2"));
}

#[test]
fn parsed_hand_swap_keeps_each_side_after_reconnect_then_removes_departed_cards() {
    use hm_core::test_support::scenario::{parse, ranked_header};
    let mut t = tracker();
    let mut p = PowerLogParser::new();
    t.feed_power_events(&ranked_header(&mut p), false, true);
    t.on_scene(Some("GAMEPLAY".into()));
    log(&mut p, &mut t, &(dealt("41:OPPX:2:DECK 51:A1:1:DECK")
        + "@1 STEP=MAIN_READY\n@1 TURN=3\n@2 CURRENT_PLAYER=1\n@41 z=HAND\n@51 z=HAND\n~41 OPPX\n:p=1\n:t=M\n:z=HAND\n@51 CONTROLLER=2"));
    assert_eq!(t.cs.my_hand.get(&41).map(String::as_str), Some("OPPX"));
    assert_eq!(t.opp_vm().hand[0].entity_id, 51);
    assert_eq!(t.opp_vm().hand[0].stolen, Some(true));

    let mut p = PowerLogParser::new();
    let mut events = lines(&mut p, "CREATE_GAME\nGameEntity EntityID=1\n:TURN=3\n:STEP=MAIN_ACTION\nPlayer EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]\n:t=PLAYER\n:CURRENT_PLAYER=1\nPlayer EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]\n:t=PLAYER\n+41 OPPX\n:p=1\n:t=M\n:z=HAND\n+51 A1\n:p=2\n:t=M\n:z=HAND\n@1 STEP=MAIN_ACTION");
    parse(
        &mut p,
        &mut events,
        "Game",
        "PlayerID=1, PlayerName=Alice#111",
    );
    parse(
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
    t.feed_power_events(&events, false, true);
    assert_eq!(t.cs.my_hand.get(&41).map(String::as_str), Some("OPPX"));
    assert_eq!(t.opp_vm().hand.len(), 1);
    assert_eq!(t.opp_vm().hand[0].entity_id, 51);
    assert_eq!(t.opp_vm().hand[0].stolen, Some(true));
    log(&mut p, &mut t, ">PLAY 41 0\n@41 z=PLAY\n.\n@51 z=DECK");
    assert!(!t.cs.my_hand.contains_key(&41));
    assert!(t.opp_vm().hand.is_empty());
}
