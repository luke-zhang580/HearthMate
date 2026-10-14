//! `DeckVM.hand`（我方手牌逐张）的单点断言。
//!
//! 金标 `vm.json` 是终局快照，绝大多数 case 的 `inGame` 已经是 `false`，手牌形状
//! 在那里只有零星覆盖；这里把语义逐条钉死：抽牌 / 生成（CREATOR）/ 减费（COST 标签）/
//! 滞留回合（游戏回合口径，两侧同单位）/ 双向偷牌 / 离手后移除 / 终局为空。
//!
//! 夹具风格同 `tests/dynamic_related.rs`：最小卡库 + 真卡组码导入 + 逐事件喂。

use hm_core::cards_db::CardData;
use hm_core::deckstring::{encode_deckstring, DeckDefinition};
use hm_core::events::PowerEvent;
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::deckstring_impl::HmDeckstring;
use hm_core::tracker::Tracker;
use hm_core::types::OwnHandCardVM;

/* ───────────────────────────── 夹具 ───────────────────────────── */

/// 最小卡库（共用替身，C3-14）：按 id 建表，别名只做 `CORE_`/`VAN_` 回退，职业按别名取。
fn tiny_db(cards: Vec<CardData>) -> MapCardsDb {
    MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        ..MapCardsDb::from_cards(cards)
    }
}

fn card(id: &str, dbf: i64, name: &str, cost: i64) -> CardData {
    CardData {
        id: id.into(),
        dbf_id: dbf,
        name: name.into(),
        cost,
        card_type: Some("MINION".into()),
        card_class: Some("MAGE".into()),
        collectible: true,
        ..CardData::default()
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
    Tracker::new(Box::new(tiny_db(cards())))
        .with_deckstring(Box::new(HmDeckstring))
        .with_now(Box::new(|| 1_789_819_200_000))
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

fn start(t: &mut Tracker, turn: i64) {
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
                turn,
                current_player_id: 1,
            },
        ],
        false,
        true,
    );
}

fn zone(entity_id: i64, card_id: &str, from: &str, to: &str) -> PowerEvent {
    PowerEvent::Zone {
        entity_id,
        card_id: card_id.into(),
        controller: 1,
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

/// 同 [`zone`]，但归对手控制（`controller = 2`）。
fn opp_zone(entity_id: i64, card_id: &str, from: &str, to: &str) -> PowerEvent {
    let mut ev = zone(entity_id, card_id, from, to);
    if let PowerEvent::Zone { controller, .. } = &mut ev {
        *controller = 2;
    }
    ev
}

/// 手牌换控（偷牌）：`from_controller` → `to_controller`。
fn steal(entity_id: i64, card_id: &str, from_controller: i64, to_controller: i64) -> PowerEvent {
    PowerEvent::ControlChange {
        entity_id,
        card_id: card_id.into(),
        from_controller,
        to_controller,
        zone: "HAND".into(),
    }
}

fn zone_with_creator(entity_id: i64, card_id: &str, creator: &str) -> PowerEvent {
    let mut ev = zone(entity_id, card_id, "", "HAND");
    if let PowerEvent::Zone {
        creator_card_id, ..
    } = &mut ev
    {
        *creator_card_id = Some(creator.into());
    }
    ev
}

fn tag(entity_id: i64, card_id: &str, tag: &str, value: i64) -> PowerEvent {
    PowerEvent::EntityTag {
        entity_id,
        controller: 1,
        card_id: card_id.into(),
        tag: tag.into(),
        value,
        card_type: None,
        zone: Some("HAND".into()),
    }
}

fn hand(t: &Tracker) -> Vec<OwnHandCardVM> {
    t.deck_vm()
        .expect("对局中应当有 deckVM")
        .hand
        .unwrap_or_default()
}

/* ───────────────────────────── 断言 ───────────────────────────── */

/// 从自己牌库抽到的牌：不打「获得」标，`turn` 记入手回合。
#[test]
fn drawn_card_is_not_marked_gained() {
    let mut t = tracker();
    import_deck(&mut t, &[(101, 2), (102, 1)]);
    start(&mut t, 2);
    t.feed_power_events(&[zone(11, "A1", "DECK", "HAND")], false, true);

    let list = hand(&t);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].card_id, "A1");
    assert_eq!(list[0].name, "卡组甲");
    assert_eq!(list[0].cost, 3, "没有 COST 标签时用卡库费用");
    assert_eq!(list[0].base_cost, None, "费用没变就不给 baseCost");
    assert_eq!(list[0].gained, None, "自己牌库抽到的不是「获得」");
    assert_eq!(list[0].turn, Some(2), "入手回合");
    assert_eq!(list[0].turns_in_hand, None, "当回合入手，在手 0 回合");
}

/// 生成 / 发现进手：`gained` + 创建者（id 与卡名都要落地）。
#[test]
fn generated_card_records_creator_and_gained() {
    let mut t = tracker();
    import_deck(&mut t, &[(101, 2)]);
    start(&mut t, 3);
    t.feed_power_events(&[zone_with_creator(21, "GEN", "MAKER")], false, true);

    let list = hand(&t);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].card_id, "GEN");
    assert_eq!(list[0].gained, Some(true), "非牌库起始牌");
    assert_eq!(list[0].creator_card_id.as_deref(), Some("MAKER"));
    assert_eq!(list[0].creator_name.as_deref(), Some("创造者"));
}

/// 减费：手牌 COST 标签优先，`baseCost` 给出卡库原价供渲染层显示 `cost←baseCost`。
#[test]
fn cost_tag_wins_and_exposes_base_cost() {
    let mut t = tracker();
    import_deck(&mut t, &[(102, 2)]);
    start(&mut t, 4);
    t.feed_power_events(
        &[zone(31, "A2", "DECK", "HAND"), tag(31, "A2", "COST", 2)],
        false,
        true,
    );

    let list = hand(&t);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].cost, 2, "COST 标签覆盖卡库费用");
    assert_eq!(list[0].base_cost, Some(5), "原价 5 → 现价 2");

    // 标签被撤销（value < 0）后回到卡库费用，baseCost 随即消失
    t.feed_power_events(&[tag(31, "A2", "COST", -1)], false, true);
    let list = hand(&t);
    assert_eq!(list[0].cost, 5);
    assert_eq!(list[0].base_cost, None);
}

/// `turnsInHand` 的单位是**游戏回合**（双方各走一次 = 1 回合），不是 TURN 半回合。
///
/// 口径与真实夹具 `real-arena-underground-2026-09-10` 对齐：TURN 1 入手、终局 TURN 12
/// → 5 个游戏回合（`ceil(12/2) − ceil(1/2)`），不是 11。
#[test]
fn turns_in_hand_counts_game_rounds_not_half_turns() {
    let mut t = tracker();
    import_deck(&mut t, &[(101, 2), (102, 1)]);
    start(&mut t, 1);
    t.feed_power_events(&[zone(11, "A1", "DECK", "HAND")], false, true);

    // 同一个游戏回合内的后半（对手那半回合）不算一回合
    turn_to(&mut t, 2);
    assert_eq!(
        hand(&t)[0].turns_in_hand,
        None,
        "TURN 2 仍是第 1 个游戏回合"
    );

    turn_to(&mut t, 3);
    assert_eq!(hand(&t)[0].turns_in_hand, Some(1));
    turn_to(&mut t, 4);
    assert_eq!(hand(&t)[0].turns_in_hand, Some(1));
    turn_to(&mut t, 12);
    assert_eq!(hand(&t)[0].turns_in_hand, Some(5), "不是 11");
}

/// F6（REVIEW §2.1）：调度期入手的牌同样按入手 TURN 算滞留。
///
/// 真实日志（`real-arena-underground-2026-09-10/input.log:359` 的 `TURN=1` 早于 `:367` 起的起手发牌）
/// 里调度期入手 TURN 恒为 1；旧实现对 `from_mulligan` 的牌丢弃入手 TURN、退到
/// `NUM_TURNS_IN_HAND`（零点在 2，进手当回合即记 2），终局 TURN 12 时高报成 7 而不是 5。
/// 调度期入手的 `turn` 仍记 0（Firestone 的「M」标），只有滞留时长改走精确口径。
#[test]
fn mulligan_cards_count_turns_in_hand_from_the_enter_turn() {
    let mut t = tracker();
    import_deck(&mut t, &[(101, 2), (102, 1)]);
    start(&mut t, 1);
    let mut dealt = zone(11, "A1", "DECK", "HAND");
    if let PowerEvent::Zone {
        during_mulligan, ..
    } = &mut dealt
    {
        *during_mulligan = true;
    }
    t.feed_power_events(&[dealt], false, true);
    turn_to(&mut t, 12);
    // 标签按真实日志的零点：(12 − 1) + 2 = 13
    t.feed_power_events(&[tag(11, "A1", "NUM_TURNS_IN_HAND", 13)], false, true);

    let list = hand(&t);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].turn, Some(0), "调度期入手仍标 0（M）");
    assert_eq!(
        list[0].turns_in_hand,
        Some(5),
        "ceil(12/2) − ceil(1/2) = 5，不是按标签折算的 7"
    );
}

/// 对手手牌走同一条口径（`OppHandCardVM.turnsInHand`），与我方手牌一个单位。
#[test]
fn opp_hand_turns_in_hand_uses_the_same_unit() {
    let mut t = tracker();
    import_deck(&mut t, &[(101, 2)]);
    start(&mut t, 1);
    t.feed_power_events(&[opp_zone(61, "OPPX", "DECK", "HAND")], false, true);
    turn_to(&mut t, 12);

    let opp_hand = t.opp_vm().hand;
    assert_eq!(opp_hand.len(), 1);
    assert_eq!(opp_hand[0].turn, 1, "入手 TURN 照记半回合");
    assert_eq!(opp_hand[0].turns_in_hand, Some(5), "滞留时长按游戏回合");
}

/// 我从对手手里偷来一张：`deck.hand[i].stolen` 为真，打出后随该行一起消失。
#[test]
fn cards_stolen_from_the_opponent_are_flagged_until_played() {
    let mut t = tracker();
    import_deck(&mut t, &[(101, 2)]);
    start(&mut t, 5);
    // 对手先抽到那张牌，再被我换控过来
    t.feed_power_events(&[opp_zone(41, "OPPX", "DECK", "HAND")], false, true);
    assert_eq!(t.opp_vm().hand.len(), 1, "换控前它在对手手里");

    t.feed_power_events(&[steal(41, "OPPX", 2, 1)], false, true);
    let list = hand(&t);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].card_id, "OPPX");
    assert_eq!(list[0].stolen, Some(true), "从对手手里偷来的");
    assert!(t.opp_vm().hand.is_empty(), "对手手里那张已经走了");

    // 打出后连行带账一起清掉
    t.feed_power_events(&[zone(41, "OPPX", "HAND", "PLAY")], false, true);
    assert!(
        t.deck_vm().expect("仍有卡组").hand.is_none(),
        "手牌空了就不给 hand 键"
    );
    assert!(!t.cs.my_stolen_hand.contains(&41), "离手即销账");
}

/// 反向：我的牌被对手偷走，标记落在**对手**手牌那一行，我方这边不受影响。
#[test]
fn cards_stolen_by_the_opponent_only_mark_the_opponent_row() {
    let mut t = tracker();
    import_deck(&mut t, &[(101, 2), (102, 1)]);
    start(&mut t, 5);
    t.feed_power_events(
        &[
            zone(51, "A1", "DECK", "HAND"),
            zone(52, "A2", "DECK", "HAND"),
        ],
        false,
        true,
    );
    t.feed_power_events(&[steal(51, "A1", 1, 2)], false, true);

    let opp_hand = t.opp_vm().hand;
    assert_eq!(opp_hand.len(), 1);
    assert_eq!(opp_hand[0].stolen, Some(true), "对手手里那张标「偷走」");

    let list = hand(&t);
    assert_eq!(list.len(), 1, "被偷走的那张已不在我手里");
    assert_eq!(list[0].card_id, "A2");
    assert_eq!(list[0].stolen, None, "我方剩下的牌不该被污染");
    assert!(t.cs.my_stolen_hand.is_empty(), "两本账互不串味");
}

/// 离手（打出）后立刻从 VM 里消失；手牌清空时整个 `hand` 缺省。
#[test]
fn played_card_leaves_the_hand_vm() {
    let mut t = tracker();
    import_deck(&mut t, &[(101, 2), (102, 1)]);
    start(&mut t, 6);
    t.feed_power_events(
        &[
            zone(51, "A1", "DECK", "HAND"),
            zone(52, "A2", "DECK", "HAND"),
        ],
        false,
        true,
    );
    assert_eq!(hand(&t).len(), 2);

    t.feed_power_events(&[zone(51, "A1", "HAND", "PLAY")], false, true);
    let list = hand(&t);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].card_id, "A2");

    t.feed_power_events(&[zone(52, "A2", "HAND", "PLAY")], false, true);
    assert!(
        t.deck_vm().expect("仍有卡组").hand.is_none(),
        "手牌空了就不给 hand 键（缺省 = 不存在）"
    );
}

/// 终局：`inGame` 落下后不再产出手牌（金标终局快照因此绝大多数不含该键）。
#[test]
fn hand_is_absent_after_the_game_ends() {
    let mut t = tracker();
    import_deck(&mut t, &[(101, 2)]);
    start(&mut t, 7);
    t.feed_power_events(&[zone(61, "A1", "DECK", "HAND")], false, true);
    assert_eq!(hand(&t).len(), 1);

    t.feed_power_events(
        &[PowerEvent::GameOver {
            result: "WON".into(),
            turns: 7,
            my_name: None,
            opp_name: None,
            local_resolved: true,
            log_time: None,
            spectated: None,
        }],
        false,
        true,
    );
    assert!(!t.cs.game.in_game, "终局后不再 inGame");
    assert!(
        t.deck_vm().and_then(|d| d.hand).is_none(),
        "终局快照不含手牌"
    );
}

/// 排序：pos 升序优先，缺 pos 的排最后；同位再按费用与卡名。
#[test]
fn hand_sorts_by_pos_then_cost_then_name() {
    let mut t = tracker();
    import_deck(&mut t, &[(101, 2), (102, 2), (203, 1)]);
    start(&mut t, 8);
    t.feed_power_events(
        &[
            zone(71, "A2", "DECK", "HAND"),
            zone(72, "A1", "DECK", "HAND"),
            zone(73, "OPPX", "DECK", "HAND"),
        ],
        false,
        true,
    );
    // 只给两张牌 ZONE_POSITION，第三张无 pos
    t.feed_power_events(
        &[
            tag(72, "A1", "ZONE_POSITION", 1),
            tag(71, "A2", "ZONE_POSITION", 2),
        ],
        false,
        true,
    );

    let list = hand(&t);
    let ids: Vec<&str> = list.iter().map(|c| c.card_id.as_str()).collect();
    assert_eq!(ids, vec!["A1", "A2", "OPPX"]);
    assert_eq!(list[2].pos, None, "没有 ZONE_POSITION 的牌排在最后");
}

/// F1-01 拼装：手牌里拼装过的随从组出「基础名 · 拼入名」（与自身卡号相同的那一半不重复列），来源照旧。
#[test]
fn assembled_minion_name_joins_donor_name() {
    let mut t = tracker();
    import_deck(&mut t, &[(101, 2)]);
    start(&mut t, 3);
    t.feed_power_events(
        &[
            zone_with_creator(21, "GEN", "MAKER"),
            tag(21, "GEN", "CRAFTABLE_FIRST_HALF_DBID", 201),
            tag(21, "GEN", "CRAFTABLE_SECOND_HALF_DBID", 203),
        ],
        false,
        true,
    );
    let list = hand(&t);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].card_id, "GEN");
    assert_eq!(list[0].name, "生成物 · 对手的牌");
    assert_eq!(list[0].creator_name.as_deref(), Some("创造者"));
}
