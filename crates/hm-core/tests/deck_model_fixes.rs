//! 卡组模型与重连的定向回归。
//!
//! 场景使用两种输入方式，分别覆盖状态转移与解析边界：
//!
//! - [`PowerEvent`] 直接喂 [`Tracker`]（断言会话字段或 VM，出问题时能直接指到分支）；
//! - 原始日志行走「[`PowerLogParser`] → [`Tracker`]」全链路（解析器口径也一起锁住）。

use hm_core::cards_db::CardData;
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::test_support::scenario::named_card;
use hm_core::test_support::scenario::{self, dealt, header};
use hm_core::test_support::{MapCardsDb, SecretPoolRule};
use hm_core::tracker::Tracker;
use indexmap::IndexMap;

/// 使用共用 MapCardsDb：按精确 id 查询，启用职业查询与全部 SECRET 机制奥秘池。
/// 其余行为使用共用替身默认值。
fn db_of(cards: impl IntoIterator<Item = CardData>) -> MapCardsDb {
    MapCardsDb {
        class_lookup: true,
        secrets_by_mechanic: SecretPoolRule::AllMechanic,
        ..MapCardsDb::from_cards(cards)
    }
}

fn tracker(cards: Vec<CardData>) -> Tracker {
    let db = db_of(cards);
    Tracker::new(Box::new(db)).with_now(Box::new(|| 1_789_819_200_000))
}

/// 解析器开一局（本地 = 1、对手 = 2）：`deal` 在开局发牌期建好（`scenario::dealt`），再接 `text`。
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

/// 场景行经解析器喂给 tracker（一批）。
fn log(t: &mut Tracker, p: &mut PowerLogParser, text: &str) {
    feed(t, &scenario::lines(p, text));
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

fn known_edge(t: &Tracker, mine: bool, edge: hm_contract::types::DeckPositionNamed) -> Vec<String> {
    use hm_contract::types::{DeckKnownCardVM, DeckPosition, DeckPositionNamed};
    let (known, count) = if mine {
        (&t.cs.history.deck_known.mine, t.cs.counts.deck.mine)
    } else {
        (&t.cs.history.deck_known.opp, t.cs.counts.deck.opp)
    };
    let vms: Vec<DeckKnownCardVM> = known
        .iter()
        .filter(|(_, entry)| !entry.card_id.is_empty())
        .map(|(&entity, entry)| DeckKnownCardVM {
            entity_id: Some(entity),
            card_id: entry.card_id.clone(),
            name: entry.card_id.clone(),
            cost: entry.observed_cost.unwrap_or(0),
            source: entry.source,
            position: match entry.position {
                Some(DeckPosition::Index(1)) => Some(DeckPosition::Named(DeckPositionNamed::Top)),
                Some(DeckPosition::Index(n)) if count > 0 && n == count => {
                    Some(DeckPosition::Named(DeckPositionNamed::Bottom))
                }
                other => other,
            },
            ..DeckKnownCardVM::default()
        })
        .collect();
    hm_core::tracker::model::known_at_deck_edge(&vms, edge)
        .into_iter()
        .map(|c| c.card_id)
        .collect()
}

#[test]
fn deck_order_position_before_identity_and_counts_is_not_lost() {
    use hm_contract::types::DeckPositionNamed::{Bottom, Top};
    let mut t = started(vec![
        named_card(2, "X", 31, "MINION"),
        named_card(2, "Y", 32, "MINION"),
    ]);
    let mut parser = PowerLogParser::new();
    let mut lines = midgame_head();
    for (id, pos) in [(41, 1), (42, 2)] {
        lines.extend([
            pw(&format!("FULL_ENTITY - Creating ID={id} CardID=")),
            pw("    tag=CONTROLLER value=1"),
            pw("    tag=ZONE value=DECK"),
            pw(&format!("    tag=ZONE_POSITION value={pos}")),
        ]);
    }
    feed(&mut t, &parse(&mut parser, &lines));
    assert!(
        t.cs.history.deck_known.mine.is_empty(),
        "未知身份不能凭位置展示"
    );
    let mut reveal = Vec::new();
    for (id, cid) in [(41, "X"), (42, "Y")] {
        reveal.push(pw(&format!(
            "SHOW_ENTITY - Updating Entity={id} CardID={cid}"
        )));
        reveal.push(pw("    tag=CARDTYPE value=MINION"));
    }
    reveal.push(pw("TAG_CHANGE Entity=GameEntity tag=TURN value=3"));
    feed(&mut t, &parse(&mut parser, &reveal));
    assert_eq!(known_edge(&t, true, Top), ["X"]);
    assert_eq!(
        known_edge(&t, true, Bottom),
        ["Y"],
        "counts={:?}; positions={:?}",
        t.cs.counts,
        t.cs.history.deck_positions
    );
    feed(
        &mut t,
        &parse(
            &mut parser,
            &[
                pw("TAG_CHANGE Entity=41 tag=ZONE value=HAND"),
                pw("TAG_CHANGE Entity=42 tag=ZONE_POSITION value=1"),
            ],
        ),
    );
    assert_eq!(known_edge(&t, true, Top), ["Y"], "抽走顶牌后下一张成为顶牌");
    assert!(!t.cs.history.deck_known.mine.contains_key(&41));
    feed(
        &mut t,
        &parse(
            &mut parser,
            &[pw("TAG_CHANGE Entity=42 tag=ZONE_POSITION value=0")],
        ),
    );
    assert!(
        known_edge(&t, true, Top).is_empty(),
        "位置归零不能保留顶牌标记"
    );
}

#[test]
fn hidden_top_card_requires_its_own_creator_and_expires_with_the_position() {
    use hm_contract::types::{DeckKnownSource, DeckPosition, DeckPositionNamed};
    for (source, card_type) in [
        ("WORK_014", "MINION"),
        ("TOT_116", "SPELL"),
        ("BE_150", "SPELL"),
    ] {
        let (mut t, mut parser) = begun(tracker(vec![]), &format!("30:{source}:2:HAND"));
        log(&mut t, &mut parser, ">PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n+60\n:p=2\n:z=DECK\n@60 DISPLAYED_CREATOR=30\n.\n.");
        let rows = t.opp_vm().deck_known;
        let placed = rows.iter().find(|r| r.entity_id == Some(60)).unwrap();
        assert_eq!(placed.source, DeckKnownSource::PlacedByEffect, "{source}");
        assert_eq!(
            placed.position,
            Some(DeckPosition::Named(DeckPositionNamed::Top))
        );
        assert_eq!(placed.card_type.as_deref(), Some(card_type));
        assert!(placed.card_id.is_empty());
        assert_eq!(placed.cost, -1);
        feed(&mut t, &[PowerEvent::DeckShuffled { player_id: 2 }]);
        log(&mut t, &mut parser, "@60 DISPLAYED_CREATOR=30");
        assert!(t
            .opp_vm()
            .deck_known
            .iter()
            .all(|r| r.entity_id != Some(60)));
    }
    let (mut t, mut parser) = begun(tracker(vec![]), "30:BE_150:2:HAND");
    log(
        &mut t,
        &mut parser,
        ">PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n+60\n:p=2\n:z=DECK\n@60 DISPLAYED_CREATOR=99\n.\n.",
    );
    assert!(t.opp_vm().deck_known.is_empty());
}

#[test]
fn returning_a_minion_to_deck_keeps_only_fresh_cost_observations() {
    const CARD: &str = "BE_013";
    for (return_to_deck, deck_cost) in [
        ("@60 z=DECK", None),
        ("@60 z=DECK\n@60 COST=6", Some(6)),
        ("%60 BE_013\n:COST=6\n:z=DECK", Some(6)),
        ("%60 BE_013\n:z=DECK\n:COST=6", Some(6)),
    ] {
        let (mut t, mut parser) = begun(
            tracker(vec![named_card(10, CARD, 132_339, "MINION")]),
            "60:BE_013:1:HAND",
        );
        let hand_cost = |tracker: &Tracker| {
            tracker
                .deck_vm()
                .and_then(|deck| deck.hand)
                .and_then(|hand| hand.into_iter().find(|card| card.entity_id == 60))
                .and_then(|card| card.cost)
        };
        log(&mut t, &mut parser, "@60 COST=8");
        assert_eq!(hand_cost(&t), Some(8));

        log(
            &mut t,
            &mut parser,
            &format!("{return_to_deck}\n@1 STEP=MAIN_ACTION"),
        );
        assert_eq!(
            t.cs.history.deck_known.mine[&60].observed_cost, deck_cost,
            "{return_to_deck}"
        );
        assert_eq!(hand_cost(&t), None);

        log(&mut t, &mut parser, "@60 z=HAND\n@1 STEP=MAIN_ACTION");
        assert_eq!(hand_cost(&t), deck_cost.or(Some(10)), "{return_to_deck}");
    }
}

/// 2026-10-30 术士对牧师：保留真实日志的先创建后揭示、LINKED_ENTITY 与选择行顺序；省去个人信息。
#[test]
fn deck_order_imp_gangster_bottom_and_frame_up_top_follow_real_log_order() {
    use hm_contract::types::DeckPositionNamed::{Bottom, Top};
    let mut t = started(vec![]);
    let mut parser = PowerLogParser::new();
    let mut lines = midgame_head();
    lines.extend([
        pw("BLOCK_START BlockType=TRIGGER Entity=[entityName=小鬼马仔 id=11 zone=GRAVEYARD zonePos=0 cardId=JAIL_399 player=1] EffectCardId= EffectIndex=0 Target=0"),
    ]);
    for id in [110, 111] {
        lines.extend([
            pw(&format!("FULL_ENTITY - Creating ID={id} CardID=")),
            pw("    tag=ZONE value=DECK"),
            pw("    tag=CONTROLLER value=1"),
            pw(&format!(
                "SHOW_ENTITY - Updating Entity={id} CardID=JAIL_399t1"
            )),
            pw("    tag=CONTROLLER value=1"),
            pw("    tag=CARDTYPE value=MINION"),
            pw("    tag=ZONE value=DECK"),
            pw("    tag=CREATOR value=11"),
            pw(&format!("HIDE_ENTITY - Entity={id} tag=ZONE value=DECK")),
        ]);
    }
    lines.push(pw("BLOCK_END"));
    feed(&mut t, &parse(&mut parser, &lines));
    assert_eq!(known_edge(&t, true, Bottom), ["JAIL_399t1", "JAIL_399t1"]);

    // 陷害选择的是 SETASIDE 副本，真正的库牌没有 ZONE_POSITION=1。
    let choice = vec![
        pw("FULL_ENTITY - Creating ID=135 CardID=JAIL_399t1"),
        pw("    tag=CONTROLLER value=2"), pw("    tag=ZONE value=SETASIDE"),
        pw("TAG_CHANGE Entity=135 tag=LINKED_ENTITY value=110"),
        "D 10:00:01.0000000 GameState.DebugPrintEntityChoices() - id=3 Player=Opp#456 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1".into(),
        "D 10:00:01.0000000 GameState.DebugPrintEntityChoices() - Source=[entityName=陷害 id=72 zone=GRAVEYARD zonePos=0 cardId=CAP_403 player=2]".into(),
        "D 10:00:01.0000000 GameState.DebugPrintEntityChoices() - Entities[0]=[entityName=小鬼奶奶 id=135 zone=SETASIDE zonePos=0 cardId=JAIL_399t1 player=2]".into(),
    ];
    feed(&mut t, &parse(&mut parser, &choice));
    let chosen: [String; 2] = [
        "D 10:00:02.0000000 GameState.DebugPrintEntitiesChosen() - id=3 Player=Opp#456 EntitiesCount=1".into(),
        "D 10:00:02.0000000 GameState.DebugPrintEntitiesChosen() - Entities[0]=[entityName=小鬼奶奶 id=135 zone=SETASIDE zonePos=0 cardId=JAIL_399t1 player=2]".into(),
    ];
    // A linked copy from a different choice cannot move a second real card.
    feed(
        &mut t,
        &parse(
            &mut parser,
            &[
                pw("FULL_ENTITY - Creating ID=136 CardID=JAIL_399t1"),
                pw("    tag=CONTROLLER value=2"),
                pw("    tag=ZONE value=SETASIDE"),
                pw("TAG_CHANGE Entity=136 tag=LINKED_ENTITY value=111"),
                chosen[0].clone(),
                chosen[1].replace("id=135 ", "id=136 "),
            ],
        ),
    );
    assert!(known_edge(&t, true, Top).is_empty());
    feed(&mut t, &parse(&mut parser, &choice[3..]));
    // head 和选中实体跨轮询批次也要识别，不能把未选中的发现选项都记成顶牌。
    feed(&mut t, &parse(&mut parser, &chosen[..1]));
    assert!(known_edge(&t, true, Top).is_empty());
    feed(&mut t, &parse(&mut parser, &chosen[1..]));
    assert_eq!(known_edge(&t, true, Top), ["JAIL_399t1"]);
    assert_eq!(known_edge(&t, true, Bottom), ["JAIL_399t1"]);
    assert!(!t.cs.history.deck_known.mine.contains_key(&135));

    feed(
        &mut t,
        &parse(&mut parser, &[pw("SHUFFLE_DECK PlayerID=1")]),
    );
    assert!(known_edge(&t, true, Top).is_empty());
    assert!(known_edge(&t, true, Bottom).is_empty());
    assert_eq!(
        t.cs.history.deck_known.mine.len(),
        2,
        "洗牌只作废顺序，公开身份仍保留"
    );
}

#[test]
fn sphere_moves_only_the_linked_deck_copy_after_the_choice() {
    use hm_contract::types::{DeckPosition, DeckPositionNamed};

    let (mut tracker, mut parser) = begun(
        tracker(vec![
            named_card(1, "SCH_259", 59_151, "WEAPON"),
            named_card(2, "A", 31, "MINION"),
            named_card(3, "B", 32, "SPELL"),
        ]),
        "30::2:DECK 31::2:DECK 32::2:DECK 34::1:DECK 42:SCH_259:2:PLAY",
    );
    log(
        &mut tracker,
        &mut parser,
        "~30 A\n:ZONE_POSITION=1\n~31 A\n:ZONE_POSITION=2\n~32 B\n:ZONE_POSITION=3\n~34 A\n:ZONE_POSITION=1\n\
         >TRIGGER 42 0 TRIGGER_VISUAL\n+51 \n:p=2\n:z=SETASIDE\n+52 \n:p=2\n:z=SETASIDE\n.",
    );
    let edge = |t: &Tracker, named| {
        t.opp_vm()
            .deck_known
            .iter()
            .filter(|row| row.position == Some(DeckPosition::Named(named)))
            .filter_map(|row| row.entity_id)
            .collect::<Vec<_>>()
    };
    assert_eq!(edge(&tracker, DeckPositionNamed::Top), [30]);
    let offer = [
        "D 10:00:01.0000000 GameState.DebugPrintEntityChoices() - id=13 Player=Bob#222 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1".to_owned(),
        "D 10:00:01.0000000 GameState.DebugPrintEntityChoices() - Source=[entityName=Sphere id=42 zone=PLAY zonePos=0 cardId=SCH_259 player=2]".to_owned(),
        "D 10:00:01.0000000 GameState.DebugPrintEntityChoices() - Entities[0]=[entityName=UNKNOWN ENTITY id=51 zone=SETASIDE zonePos=0 cardId= player=2]".to_owned(),
        "D 10:00:01.0000000 GameState.DebugPrintEntityChoices() - Entities[1]=[entityName=UNKNOWN ENTITY id=52 zone=SETASIDE zonePos=0 cardId= player=2]".to_owned(),
        "D 10:00:02.0000000 GameState.DebugPrintEntitiesChosen() - id=13 Player=Bob#222 EntitiesCount=1".to_owned(),
        "D 10:00:02.0000000 GameState.DebugPrintEntitiesChosen() - Entities[0]=[entityName=UNKNOWN ENTITY id=52 zone=SETASIDE zonePos=0 cardId= player=2]".to_owned(),
    ];
    feed(&mut tracker, &parse(&mut parser, &offer));
    assert_eq!(edge(&tracker, DeckPositionNamed::Top), [30]);
    log(
        &mut tracker,
        &mut parser,
        "~52 SCH_259t\n:p=2\n:t=S\n:z=GRAVEYARD\n:CREATOR=42\n\
         ~51 A\n:p=2\n:t=M\n:z=GRAVEYARD\n:CREATOR=42\n:LINKED_ENTITY=30\n\
         :COPIED_FROM_ENTITY_ID=30\n@42 DAMAGE=1",
    );
    assert_eq!(edge(&tracker, DeckPositionNamed::Bottom), [30]);
    assert_eq!(edge(&tracker, DeckPositionNamed::Top), [31]);
    assert_eq!(tracker.deck_vm().unwrap().top_known[0].entity_id, Some(34));
    log(&mut tracker, &mut parser, "@31 z=HAND");
    assert_eq!(edge(&tracker, DeckPositionNamed::Bottom), [30]);
    assert!(!tracker.cs.history.deck_known.opp.contains_key(&52));
}

#[test]
fn lavagorger_dredge_records_the_original_deck_entity_and_its_cost() {
    use hm_contract::types::{DeckPosition, DeckPositionNamed};

    let play_choice = |t: &mut Tracker, p: &mut PowerLogParser| {
        log(
            t,
            p,
            "+85 HERO_01ag\n:p=2\n:t=H\n:z=PLAY\n:ARMOR=2\n@3 HERO_ENTITY=85\n\
             ~31 A\n:p=2\n:z=DECK\n:ZONE_POSITION=1\n\
             >PLAY 43 0\n@43 z=PLAY\n>POWER 43 0\n+71 \n:p=2\n:z=SETASIDE\n+72 \n:p=2\n:z=SETASIDE",
        );
        let mut events = Vec::new();
        for line in [
            "id=13 Player=Bob#222 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1",
            "Source=43",
            "Entities[0]=71",
            "Entities[1]=72",
        ] {
            scenario::parse(p, &mut events, "EntityChoices", line);
        }
        for line in ["id=13 Player=Bob#222 EntitiesCount=1", "Entities[0]=72"] {
            scenario::parse(p, &mut events, "EntitiesChosen", line);
        }
        feed(t, &events);
        log(t, p, "~71 A\n:p=2\n:t=M\n:z=SETASIDE\n:1565=31\n:COST=9");
    };

    let armor = "SUB_SPELL_START - SpellPrefabGUID=ReuseFX_Physical_BuffImpact_Armor_Super_Midair:29b87804598da434c835e91af43d9e60 Source=43 TargetCount=1\n\
                 Targets[0] = 85\n@85 ARMOR=5\nSUB_SPELL_END";
    let history = "META_DATA - Meta=HISTORY_TARGET Data=0 InfoCount=1\nInfo[0] = 30";
    let cases = [
        (
            "matching observations",
            ":COST=3\n:1565=30",
            history,
            armor,
            Some(3),
            true,
        ),
        ("armor fallback", ":1565=30", history, armor, Some(3), true),
        ("history link", ":COST=0", history, "", Some(0), true),
        (
            "disagreeing amounts",
            ":COST=5\n:1565=30",
            history,
            armor,
            None,
            true,
        ),
        (
            "unrelated armor",
            ":1565=30",
            history,
            "@85 ARMOR=5",
            None,
            true,
        ),
        (
            "unrevealed choice",
            ":1565=30",
            history,
            armor,
            Some(3),
            true,
        ),
        ("conflicting links", ":1565=31", history, armor, None, false),
        ("other player's deck", ":1565=32", "", armor, None, false),
    ];
    for (name, option, history, armor, cost, moved) in cases {
        let (mut t, mut p) = begun(
            tracker(vec![
                named_card(4, "TID_714", 75_631, "MINION"),
                named_card(7, "A", 31, "MINION"),
            ]),
            "30::2:DECK 31::2:DECK 32::1:DECK 43:TID_714:2:HAND",
        );
        let mut meta = Vec::new();
        scenario::parse(&mut p, &mut meta, "Game", "GameType=GT_RANKED");
        feed(&mut t, &meta);
        play_choice(&mut t, &mut p);
        let face = if name == "unrevealed choice" { "" } else { "A" };
        log(
            &mut t,
            &mut p,
            &format!("~72 {face}\n:p=2\n:t=M\n:z=SETASIDE\n{option}\n{history}\n{armor}\n.\n."),
        );
        let rows = t.opp_vm().deck_known;
        let row = rows
            .iter()
            .find(|row| row.position == Some(DeckPosition::Named(DeckPositionNamed::Top)));
        let expected_top = if moved {
            (!face.is_empty()).then_some(30)
        } else {
            Some(31)
        };
        assert_eq!(row.and_then(|row| row.entity_id), expected_top, "{name}");
        assert!(rows.iter().all(|row| row.entity_id != Some(72)), "{name}");
        assert_eq!(t.cs.entity_cost.get(&30).copied(), cost, "{name}");
        if moved {
            if let Some(row) = row {
                assert_eq!(row.cost, cost.unwrap_or(7), "{name}");
            }
            log(&mut t, &mut p, "@30 z=HAND");
            let rows = t.opp_vm().deck_known;
            // R17.2-01：对手匿名探底（face == ""）在 2 张牌库中无法公开证明原牌顶 31 未被探底，
            // 抽走匿名探底牌后 31 仅保留身份、不恢复 Top 占位（零泄漏）；公开揭示选项仍恢复 Top。
            let expected_pos =
                (!face.is_empty()).then_some(DeckPosition::Named(DeckPositionNamed::Top));
            assert!(
                rows.iter()
                    .any(|row| row.entity_id == Some(31) && row.position == expected_pos),
                "{name}: {rows:?}"
            );
            assert!(rows.iter().all(|row| row.entity_id != Some(30)), "{name}");
        }
    }
}

#[test]
fn deck_order_shuffle_is_scoped_to_player_and_plain_reveal_has_no_edge() {
    use hm_contract::types::{
        DeckPosition,
        DeckPositionNamed::{Bottom, Top},
    };
    let mut t = started(vec![]);
    for pid in [1, 2] {
        feed(
            &mut t,
            &[PowerEvent::DeckEdge {
                entity_id: pid + 40,
                controller: pid,
                card_id: format!("X{pid}"),
                edge: Bottom,
                observed_cost: None,
                dredged: false,
            }],
        );
    }
    t.cs.history.deck_positions.insert(43, (1, 1));
    feed(&mut t, &[PowerEvent::DeckShuffled { player_id: 1 }]);
    assert!(known_edge(&t, true, Bottom).is_empty());
    assert_eq!(known_edge(&t, false, Bottom), ["X2"]);
    assert!(t.cs.history.deck_positions.is_empty());
    t.note_deck_known(
        43,
        1,
        "REVEALED",
        hm_contract::types::DeckKnownSource::Reveal,
        None,
    );
    assert!(known_edge(&t, true, Top).is_empty());
    assert_ne!(
        t.cs.history.deck_known.mine[&43].position,
        Some(DeckPosition::Named(Top))
    );
}

fn entity_tag(entity_id: i64, controller: i64, card_id: &str, tag: &str, value: i64) -> PowerEvent {
    PowerEvent::EntityTag {
        pending_one_mana_cancelled: false,
        pending_two_mana_cancelled: false,
        cached_cost: false,
        whispers_cost_blocks: Vec::new(),
        entity_id,
        controller,
        card_id: card_id.into(),
        tag: tag.into(),
        value,
        card_type: Some("MINION".into()),
        zone: Some("PLAY".into()),
    }
}

/* ─────────────── 日志行工具 ─────────────── */

const P: &str = "D 10:00:00.0000000 GameState.DebugPrintPower() - ";
const G: &str = "D 10:00:00.0000000 GameState.DebugPrintGame() - ";

fn pw(s: &str) -> String {
    format!("{P}{s}")
}

/// 一局构筑的开头：GameEntity（STEP 可选）、两名玩家、双方英雄、名字与本地玩家。
fn game_head(step: Option<&str>) -> Vec<String> {
    let mut v = vec![
        pw("CREATE_GAME"),
        pw("    GameEntity EntityID=1"),
        pw("        tag=CARDTYPE value=GAME"),
        pw("        tag=ZONE value=PLAY"),
    ];
    if let Some(step) = step {
        v.push(pw(&format!("        tag=STEP value={step}")));
    }
    v.extend([
        pw("    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]"),
        pw("        tag=CONTROLLER value=1"),
        pw("        tag=CARDTYPE value=PLAYER"),
        pw("        tag=HERO_ENTITY value=4"),
        pw("    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]"),
        pw("        tag=CONTROLLER value=2"),
        pw("        tag=CARDTYPE value=PLAYER"),
        pw("        tag=HERO_ENTITY value=5"),
        pw("FULL_ENTITY - Creating ID=4 CardID=HERO_08"),
        pw("    tag=ZONE value=PLAY"),
        pw("    tag=CONTROLLER value=1"),
        pw("    tag=CARDTYPE value=HERO"),
        pw("FULL_ENTITY - Creating ID=5 CardID=HERO_01"),
        pw("    tag=ZONE value=PLAY"),
        pw("    tag=CONTROLLER value=2"),
        pw("    tag=CARDTYPE value=HERO"),
        format!("{G}GameType=GT_RANKED"),
        format!("{G}FormatType=FT_STANDARD"),
        format!("{G}PlayerID=1, PlayerName=Me#123"),
        format!("{G}PlayerID=2, PlayerName=Opp#456"),
    ]);
    v
}

/// 一批行过解析器（逐行 `handle_line_into`，与宿主同口径）。
fn parse(parser: &mut PowerLogParser, lines: &[String]) -> Vec<PowerEvent> {
    let mut out = Vec::new();
    for l in lines {
        parser.handle_line_into(l, &mut out);
    }
    out
}

/* ─────────────── i64 极值下的算术溢出 ─────────────── */

/// `DAMAGE` 从 i64::MAX 跳到 −i64::MAX 不 panic；没有 `Meta=DAMAGE` 也不算受伤。
#[test]
fn b1_09_extreme_damage_delta_does_not_overflow() {
    let mut parser = PowerLogParser::new();
    let mut lines = game_head(None);
    lines.push(pw(
        "TAG_CHANGE Entity=4 tag=DAMAGE value=9223372036854775807",
    ));
    lines.push(pw(
        "TAG_CHANGE Entity=4 tag=DAMAGE value=-9223372036854775807",
    ));
    let events = parse(&mut parser, &lines);
    let damages: Vec<i64> = events
        .iter()
        .filter_map(|e| match e {
            PowerEvent::Damage { amount, .. } => Some(*amount),
            _ => None,
        })
        .collect();
    assert!(
        damages.is_empty(),
        "生命 DAMAGE 不算受伤，极值也不 panic：{damages:?}"
    );
}

/// 场上两个随从攻击力 1 与 i64::MAX，`counters_vm` 场攻求和溢出。
#[test]
fn b1_09_board_attack_sum_saturates() {
    let (mut t, _) = begun(
        tracker(vec![named_card(2, "M", 11, "MINION")]),
        "30:M:1:PLAY 31:M:1:PLAY",
    );
    feed(
        &mut t,
        &[
            entity_tag(30, 1, "M", "ATK", 1),
            entity_tag(31, 1, "M", "ATK", i64::MAX),
        ],
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_board_atk, i64::MAX);
}

#[test]
fn constructed_numeric_combat_tags_use_the_named_event_and_clear_the_same_flag() {
    let (mut t, mut parser) = begun(
        tracker(vec![named_card(2, "M", 11, "MINION")]),
        "30:M:1:PLAY",
    );
    log(&mut t, &mut parser, "@30 CARDTYPE=MINION");
    let tags = [
        ("188", "SILENCED"),
        ("189", "WINDFURY"),
        ("190", "TAUNT"),
        ("191", "STEALTH"),
        ("194", "DIVINE_SHIELD"),
        ("197", "CHARGE"),
        ("217", "DEATHRATTLE"),
        ("227", "CANT_ATTACK"),
        ("240", "IMMUNE"),
        ("260", "FROZEN"),
        ("363", "POISONOUS"),
        ("373", "IMMUNE_WHILE_ATTACKING"),
        ("685", "LIFESTEAL"),
        ("791", "RUSH"),
        ("1085", "REBORN"),
        ("1207", "MEGA_WINDFURY"),
        ("1211", "ELUSIVE"),
        ("1518", "DORMANT"),
        ("2853", "VENOMOUS"),
    ];
    for (number, name) in tags {
        for (encoding, state) in [(number, 1), (name, 0), (name, 1), (number, 0)] {
            let events = scenario::lines(&mut parser, &format!("@30 {encoding}={state}"));
            assert!(
                events.iter().any(|event| matches!(event,
                PowerEvent::EntityTag { entity_id: 30, tag, value, .. }
                if tag == name && *value == state)),
                "{name} via {encoding}={state}: {events:?}"
            );
            feed(&mut t, &events);
        }
    }
    let board_flags = |t: &Tracker| {
        let board = t.board_vm().unwrap();
        let minion = &board.mine[0];
        (minion.divine_shield, minion.stealth, minion.frozen)
    };
    log(&mut t, &mut parser, "@30 194=1\n@30 STEALTH=1\n@30 260=1");
    assert_eq!(board_flags(&t), (Some(true), Some(true), Some(true)));
    log(
        &mut t,
        &mut parser,
        "@30 DIVINE_SHIELD=0\n@30 191=0\n@30 FROZEN=0",
    );
    assert_eq!(board_flags(&t), (None, None, None));
}

#[test]
fn colossus_freeze_cost_is_an_observation_of_the_live_entity() {
    let (mut tracker, mut parser) = begun(
        tracker(vec![
            named_card(10, "BE_254", 129790, "MINION"),
            named_card(4, "CS2_182", 90, "MINION"),
        ]),
        "",
    );
    let label = |tracker: &Tracker, entity| {
        let board = tracker.board_vm().unwrap();
        let minion = board
            .mine
            .into_iter()
            .chain(board.opp)
            .find(|minion| minion.entity_id == entity)
            .unwrap();
        minion
            .keywords
            .unwrap_or_default()
            .into_iter()
            .find(|text| {
                matches!(
                    text.key.as_deref(),
                    Some("overlay.boardFrozen" | "overlay.colossusFrozenSpellMana")
                )
            })
    };
    let progress = |tracker: &Tracker, entity| {
        label(tracker, entity)
            .and_then(|text| text.vars)
            .and_then(|vars| {
                vars.get("n")
                    .and_then(|n| n.raw.as_deref()?.parse::<i64>().ok())
            })
    };
    log(
        &mut tracker,
        &mut parser,
        "+70 BE_254\n:p=1\n:t=M\n:2=15\n:z=PLAY\n@70 260=1\n\
         +71 BE_254\n:p=2\n:t=M\n:TAG_SCRIPT_DATA_NUM_1=7\n:FROZEN=1\n:z=PLAY\n\
         +72 BE_254\n:p=1\n:t=M\n:FROZEN=1\n:z=PLAY\n\
         +73 CS2_182\n:p=2\n:t=M\n:TAG_SCRIPT_DATA_NUM_1=13\n:FROZEN=1\n:z=PLAY\n@1 STEP=MAIN_ACTION",
    );
    assert_eq!(progress(&tracker, 70), Some(15));
    assert_eq!(progress(&tracker, 71), Some(7));
    for entity in [72, 73] {
        assert_eq!(
            label(&tracker, entity).unwrap().key.as_deref(),
            Some("overlay.boardFrozen")
        );
    }

    log(
        &mut tracker,
        &mut parser,
        "@70 TAG_SCRIPT_DATA_NUM_1=13\n@71 2=invalid",
    );
    assert_eq!(progress(&tracker, 70), Some(13));
    assert_eq!(progress(&tracker, 71), None);
    log(
        &mut tracker,
        &mut parser,
        "@71 2=4\n@71 188=1\n@70 FROZEN=0",
    );
    assert_eq!(progress(&tracker, 71), None);
    assert!(label(&tracker, 70).is_none());
    log(
        &mut tracker,
        &mut parser,
        "~70 BE_254\n:z=PLAY\n@70 FROZEN=1",
    );
    assert_eq!(
        label(&tracker, 70).unwrap().key.as_deref(),
        Some("overlay.boardFrozen")
    );

    log(
        &mut tracker,
        &mut parser,
        "@70 2=5\n@70 z=HAND\n@70 z=PLAY\n@70 260=1",
    );
    assert_eq!(progress(&tracker, 70), None);
    log(
        &mut tracker,
        &mut parser,
        "!70 CS2_182\n:p=1\n:t=M\n:z=PLAY\n:TAG_SCRIPT_DATA_NUM_1=9\n\
         !70 BE_254\n:p=1\n:t=M\n:z=PLAY\n:FROZEN=1\n@1 STEP=MAIN_ACTION",
    );
    assert_eq!(progress(&tracker, 70), None);
    log(&mut tracker, &mut parser, "@70 2=1");
    assert_eq!(progress(&tracker, 70), Some(1));
    log(&mut tracker, &mut parser, "@70 2=0\n@70 260=0\n@70 260=1");
    assert_eq!(
        label(&tracker, 70).unwrap().key.as_deref(),
        Some("overlay.boardFrozen")
    );
}

/// 本回合英雄受伤累计 `+= amount` 裸加。
#[test]
fn b1_09_damage_on_turn_saturates() {
    let mut t = started(vec![]);
    let hit = PowerEvent::Damage {
        entity_id: 4,
        controller: 1,
        card_id: "HERO_08".into(),
        is_hero: true,
        amount: i64::MAX,
        armor_absorbed: None,
        attacker_entity_id: None,
        attacker_controller: None,
        attacker_is_minion: None,
        secret_action: None,
    };
    feed(&mut t, &[hit.clone(), hit]);
    assert_eq!(t.cs.history.damage_on_turn.mine, i64::MAX);
}

/* ─────────────── 日志数值的累加边界 ─────────────── */

/// 手牌 / 场上实体的一条标签（`zone` 由调用方给，法术在手里是 `HAND`）。
fn tag_in(
    entity_id: i64,
    controller: i64,
    card_id: &str,
    card_type: &str,
    zone: &str,
    tag: &str,
    value: i64,
) -> PowerEvent {
    PowerEvent::EntityTag {
        pending_one_mana_cancelled: false,
        pending_two_mana_cancelled: false,
        cached_cost: false,
        whispers_cost_blocks: Vec::new(),
        entity_id,
        controller,
        card_id: card_id.into(),
        tag: tag.into(),
        value,
        card_type: Some(card_type.into()),
        zone: Some(zone.into()),
    }
}

/// 法术法力 `my_spell_mana += spent` / `opp_spell_mana += spent` 裸加，`spent` 取自日志
/// `COST` 标签；畸形日志两张 `COST=i64::MAX` 的法术打出后 debug 档 panic、release 档回绕成负数。
#[test]
fn ir_a_08_spell_mana_saturates() {
    let (mut t, mut p) = begun(
        tracker(vec![named_card(2, "S", 12, "SPELL")]),
        "40:S:1:DECK 41:S:1:DECK 50:S:2:HAND 51:S:2:HAND",
    );
    log(&mut t, &mut p, "@40 z=HAND\n@41 z=HAND");
    feed(
        &mut t,
        &[
            tag_in(40, 1, "S", "SPELL", "HAND", "COST", i64::MAX),
            tag_in(41, 1, "S", "SPELL", "HAND", "COST", i64::MAX),
        ],
    );
    log(
        &mut t,
        &mut p,
        ">PLAY 40 0\n@40 z=PLAY\n.\n>PLAY 41 0\n@41 z=PLAY\n.",
    );
    assert_eq!(t.cs.history.spell_mana.mine, i64::MAX, "我方法术法力饱和");
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_spell_mana, i64::MAX);

    // 对手一侧同口径（`note_opp_play`）
    feed(
        &mut t,
        &[
            tag_in(50, 2, "S", "SPELL", "HAND", "COST", i64::MAX),
            tag_in(51, 2, "S", "SPELL", "HAND", "COST", i64::MAX),
        ],
    );
    log(
        &mut t,
        &mut p,
        ">PLAY 50 0\n@50 z=PLAY\n.\n>PLAY 51 0\n@51 z=PLAY\n.",
    );
    assert_eq!(t.cs.history.spell_mana.opp, i64::MAX, "对手法术法力饱和");
}

/// `card-support-questions.md` Q20（按 HDT `AbyssalCurseCounter`）：我方徽章是我给对手的诅咒、对手徽章是对手给我的，各取最近一次的
/// 伤害值，不相加；诅咒离手后仍保留该值。
#[test]
fn q20_abyssal_curse_keeps_the_latest_value_given_to_the_other_side() {
    let t =
        tracker(vec![named_card(2, "TSC_955t", 70, "SPELL")]).with_rules(Box::new(repo_rules()));
    let curse = |eid: i64, controller: i64, value: i64| {
        tag_in(
            eid,
            controller,
            "TSC_955t",
            "SPELL",
            "HAND",
            "TAG_SCRIPT_DATA_NUM_1",
            value,
        )
    };
    let (mut t, mut p) = begun(
        t,
        "60:TSC_955t:1:SETASIDE 61:TSC_955t:1:SETASIDE 70:TSC_955t:2:SETASIDE",
    );
    log(&mut t, &mut p, "@60 z=HAND\n@61 z=HAND\n@70 z=HAND");
    feed(
        &mut t,
        &[
            curse(60, 1, i64::MAX),
            curse(61, 1, i64::MAX),
            curse(70, 2, 3),
            curse(70, 2, 4),
        ],
    );
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_abyssal_curse, Some(4), "我给对手的诅咒，取最近一次");
    assert_eq!(
        vm.opp_abyssal_curse,
        Some(i64::MAX),
        "对手给我的诅咒，不相加"
    );
    log(&mut t, &mut p, "@70 z=GRAVEYARD");
    let vm = t.counters_vm().expect("对局中");
    assert_eq!(vm.my_abyssal_curse, Some(4), "诅咒离手后值仍保留");
}

/* ─────────────── 断线后先离开对局场景再重连 ─────────────── */

/// GameEntity 头部没结束就不定夺（解析器没有批尾钩子，读取批次切在哪里都一样）；
/// 普通新局在首个 Player 行立即启动。
#[test]
fn b1_03_trailing_create_game_waits_for_header_end() {
    let mut parser = PowerLogParser::new();
    let mut out = Vec::new();
    parser.handle_line_into(&pw("CREATE_GAME"), &mut out);
    assert!(out.is_empty(), "头部没读完之前不定夺");
    parser.handle_line_into(&pw("    GameEntity EntityID=1"), &mut out);
    parser.handle_line_into(&pw("        tag=CARDTYPE value=GAME"), &mut out);
    assert!(out.is_empty(), "头部续行也不定夺");
    parser.handle_line_into(
        &pw("    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]"),
        &mut out,
    );
    assert!(matches!(
        out.as_slice(),
        [PowerEvent::GameStart {
            reconnect: None,
            synthesized: None,
            ..
        }]
    ));
}

/// 本地 1 号位的一小段对局：牌库 3 张（20..22 隐藏），调度后抽到 20=A，第 3 回合打出。
fn b1_03_opening() -> Vec<String> {
    let mut v = game_head(None);
    for id in 20..=22 {
        v.push(pw(&format!("FULL_ENTITY - Creating ID={id} CardID=")));
        v.push(pw("    tag=ZONE value=DECK"));
        v.push(pw("    tag=CONTROLLER value=1"));
        v.push(pw("    tag=CARDTYPE value=INVALID"));
    }
    v.extend([
        pw("TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN"),
        pw("TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY"),
        pw("TAG_CHANGE Entity=GameEntity tag=TURN value=3"),
        pw("TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1"),
        pw("SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=20 zone=DECK zonePos=0 cardId= player=1] CardID=A"),
        pw("    tag=CARDTYPE value=MINION"),
        pw("    tag=ZONE value=HAND"),
        pw("BLOCK_START BlockType=PLAY Entity=[entityName=卡A id=20 zone=HAND zonePos=1 cardId=A player=1] EffectCardId=System.Collections.Generic.List`1[System.String] EffectIndex=0 Target=0 SubOption=-1 "),
        pw("    TAG_CHANGE Entity=[entityName=卡A id=20 zone=HAND zonePos=1 cardId=A player=1] tag=ZONE value=PLAY "),
        pw("BLOCK_END"),
    ]);
    v
}

/// 重连快照：CREATE_GAME 的 GameEntity 带当前 STEP，随后整局实体重放。
fn b1_03_reconnect_snapshot() -> Vec<String> {
    let mut v = game_head(Some("MAIN_ACTION"));
    v.extend([
        pw("FULL_ENTITY - Creating ID=20 CardID=A"),
        pw("    tag=ZONE value=PLAY"),
        pw("    tag=CONTROLLER value=1"),
        pw("    tag=CARDTYPE value=MINION"),
    ]);
    for id in 21..=22 {
        v.push(pw(&format!("FULL_ENTITY - Creating ID={id} CardID=")));
        v.push(pw("    tag=ZONE value=DECK"));
        v.push(pw("    tag=CONTROLLER value=1"));
        v.push(pw("    tag=CARDTYPE value=INVALID"));
    }
    v.push(pw("TAG_CHANGE Entity=GameEntity tag=TURN value=3"));
    v
}

/// 重连快照头（场景行）：CREATE_GAME 的 GameEntity 已在 MAIN_ACTION，后接两名玩家。
const RECONNECT_HEAD: &str = "CREATE_GAME
GameEntity EntityID=1
:STEP=MAIN_ACTION
Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
:t=PLAYER
Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
:t=PLAYER
";

/// 离开对局场景：tracker 存快照并清场，宿主随之 `PowerLogParser::reset()`（`with_power_reset`）。
fn leave_gameplay(t: &mut Tracker, parser: &mut PowerLogParser) {
    t.on_scene(Some("HUB".into()));
    parser.reset();
}

/// 构筑局中断线 → 客户端退回主界面 → 自动重连。重连快照的 `CREATE_GAME` 此前在
/// `running=false` 下被当成新局，快照白存：出牌历史丢失、抽牌数归零。
#[test]
fn b1_03_reconnect_after_leaving_gameplay_restores_snapshot() {
    for split_create_game in [false, true] {
        let mut parser = PowerLogParser::new();
        let mut t = tracker(vec![named_card(2, "A", 11, "MINION")]);
        t.on_scene(Some("GAMEPLAY".into()));
        let evs = parse(&mut parser, &b1_03_opening());
        feed(&mut t, &evs);
        assert_eq!(t.cs.played.mine.get("A"), Some(&1), "前置：断线前打出了 A");
        assert_eq!(t.cs.history.cards_drawn.mine, 1, "前置：断线前抽了 1 张");

        leave_gameplay(&mut t, &mut parser);
        assert!(!t.cs.game.in_game, "离场即清场");

        t.on_scene(Some("GAMEPLAY".into()));
        let snapshot = b1_03_reconnect_snapshot();
        let evs = if split_create_game {
            let first = parse(&mut parser, &snapshot[..1]);
            assert!(first.is_empty(), "孤立的 CREATE_GAME 还不能判定对局身份");
            feed(&mut t, &first);
            assert!(!t.cs.game.in_game, "头部未完成，不能先按新局清掉恢复快照");
            parse(&mut parser, &snapshot[1..])
        } else {
            parse(&mut parser, &snapshot)
        };
        assert!(
            evs.iter().any(|e| matches!(
                e,
                PowerEvent::GameStart {
                    reconnect: Some(true),
                    ..
                }
            )),
            "解析器按 GameEntity 头部的 STEP 判重连，不看 running"
        );
        feed(&mut t, &evs);
        assert!(t.cs.game.in_game);
        assert_eq!(t.cs.played.mine.get("A"), Some(&1), "出牌历史从快照恢复");
        assert_eq!(t.cs.play_timeline.len(), 1, "出牌时间线从快照恢复");
        assert_eq!(t.cs.history.cards_drawn.mine, 1, "抽牌数从快照恢复");
        let zones: Vec<bool> = evs
            .iter()
            .filter_map(|e| match e {
                PowerEvent::Zone {
                    from,
                    synthesized_snapshot,
                    ..
                } if from == "CREATED" => Some(*synthesized_snapshot),
                _ => None,
            })
            .collect();
        assert!(
            !zones.is_empty() && zones.iter().all(|s| *s),
            "重连快照的整局实体按「快照对齐」发出：{zones:?}"
        );
    }
}

/// 离场后重连走「清场 + 快照白名单恢复」，白名单漏了我方手牌入手回合与被反制账——
/// 整手牌入手回合被改写成重连回合（`turnsInHand` 归零），被反制的法术重新计入「本局法术」。
#[test]
fn ir_a_03_reconnect_after_leave_keeps_hand_enter_turn_and_countered_plays() {
    let mut t = tracker(vec![
        named_card(2, "A", 11, "MINION"),
        named_card(2, "S", 12, "SPELL"),
    ]);
    t.on_scene(Some("GAMEPLAY".into()));
    let mut p = begin(
        &mut t,
        "20:A:1:DECK 21:S:1:DECK 50::2:SECRET",
        "@1 STEP=MAIN_READY\n@1 TURN=1\n@2 CURRENT_PLAYER=1\n@20 z=HAND\n@21 z=HAND\n@1 TURN=3",
    );
    // 对手的法术反制（奥秘 TRIGGER 里 COUNTER=1）落在我方这张法术上
    log(
        &mut t,
        &mut p,
        ">PLAY 21 0\n@21 z=PLAY\n>TRIGGER 50 0\n@21 COUNTER=1\n.\n.",
    );
    assert_eq!(t.cs.played.mine.get("S"), Some(&1), "前置：打出照记");
    let before = t.counters_vm().expect("对局中");
    assert_eq!(before.my_spells_played, 0, "前置：被反制的法术不计");
    assert_eq!(
        t.cs.history.my_hand_enter_turn.get(&20).map(|e| e.turn),
        Some(1),
        "前置：A 第 1 回合入手"
    );

    // 断线 → 客户端退回主界面（存快照并清场）→ 自动重连，快照把整手牌重放成 CREATED→HAND
    t.on_scene(Some("HUB".into()));
    p.reset();
    assert!(!t.cs.game.in_game, "离场即清场");
    t.on_scene(Some("GAMEPLAY".into()));
    let head = scenario::lines(&mut p, &format!("{RECONNECT_HEAD}@1 TURN=3"));
    assert!(head.iter().any(|e| matches!(
        e,
        PowerEvent::GameStart {
            reconnect: Some(true),
            ..
        }
    )));
    feed(&mut t, &head);
    feed(
        &mut t,
        &[PowerEvent::LocalPlayer {
            player_id: 1,
            name: Some("Me#1".into()),
        }],
    );
    let replayed = scenario::lines(&mut p, "+20 A\n:p=1\n:z=HAND\n@1 STEP=MAIN_ACTION");
    assert!(replayed.iter().any(|e| matches!(
        e,
        PowerEvent::Zone {
            entity_id: 20,
            synthesized_snapshot: true,
            ..
        }
    )));
    feed(&mut t, &replayed);
    assert!(t.cs.game.in_game);
    assert_eq!(
        t.cs.played.mine.get("S"),
        Some(&1),
        "前置：出牌历史从快照恢复"
    );
    let entered = t.cs.history.my_hand_enter_turn.get(&20).copied();
    assert_eq!(
        entered.map(|e| e.turn),
        Some(1),
        "入手回合保留断线前的第 1 回合，不改写成重连回合"
    );
    assert_eq!(
        hm_core::tracker::hand_age_rounds(
            t.cs.game.turn,
            entered.map(|e| e.turn),
            t.cs.turns_in_hand.get(&20).copied()
        ),
        1,
        "在手 1 个游戏回合，不归零"
    );
    let after = t.counters_vm().expect("对局中");
    assert_eq!(
        after.my_spells_played, before.my_spells_played,
        "被反制的法术不因重连重新计入本局法术"
    );
}

/// 离场后开始新局时，GameEntity 无 MAIN_* STEP，旧快照必须作废。
#[test]
fn b1_03_new_game_after_leaving_discards_snapshot() {
    let mut parser = PowerLogParser::new();
    let mut t = tracker(vec![named_card(2, "A", 11, "MINION")]);
    t.on_scene(Some("GAMEPLAY".into()));
    let evs = parse(&mut parser, &b1_03_opening());
    feed(&mut t, &evs);
    leave_gameplay(&mut t, &mut parser);
    t.on_scene(Some("GAMEPLAY".into()));
    let evs = parse(&mut parser, &game_head(None));
    assert!(evs.iter().any(|e| matches!(
        e,
        PowerEvent::GameStart {
            reconnect: None,
            synthesized: None,
            ..
        }
    )));
    feed(&mut t, &evs);
    assert!(t.cs.game.in_game);
    assert!(t.cs.played.mine.is_empty(), "新局不继承上一局的快照");
    assert_eq!(t.cs.history.cards_drawn.mine, 0);
}

/* ─────────────── 洗入按「块 × 牌库主人」计次、洗进对手牌库的来源 ─────────────── */

/// 对局已开打（第 3 回合、我方回合）的日志头，后面直接接块。
fn midgame_head() -> Vec<String> {
    midgame_head_with(Vec::new())
}

/// [`midgame_head`]，`setup` 行在开局发牌期（调度前）。
fn midgame_head_with(setup: Vec<String>) -> Vec<String> {
    let mut v = game_head(None);
    v.extend(setup);
    v.extend([
        pw("TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN"),
        pw("TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY"),
        pw("TAG_CHANGE Entity=GameEntity tag=TURN value=3"),
        pw("TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=1"),
    ]);
    v
}

/// `[entityName=… id=… zone=… cardId=… player=…]` 形式的实体引用。
fn eref(id: i64, zone: &str, card_id: &str, player: i64) -> String {
    format!(
        "[entityName=卡{card_id} id={id} zone={zone} zonePos=1 cardId={card_id} player={player}]"
    )
}

/// 一次打出：手里的 `id` 进 PLAY 块，块内先落 ZONE=PLAY，再接 `inner`。
fn play_block(id: i64, card_id: &str, player: i64, inner: &[String]) -> Vec<String> {
    let mut v = vec![
        pw(&format!("SHOW_ENTITY - Updating Entity={} CardID={card_id}", eref(id, "DECK", "", player))),
        pw("    tag=CARDTYPE value=SPELL"),
        pw("    tag=ZONE value=HAND"),
        pw(&format!("    tag=CONTROLLER value={player}")),
        pw(&format!(
            "BLOCK_START BlockType=PLAY Entity={} EffectCardId=System.Collections.Generic.List`1[System.String] EffectIndex=0 Target=0 SubOption=-1 ",
            eref(id, "HAND", card_id, player)
        )),
        pw(&format!("    TAG_CHANGE Entity={} tag=ZONE value=PLAY ", eref(id, "HAND", card_id, player))),
    ];
    v.extend(inner.iter().cloned());
    v.push(pw("BLOCK_END"));
    v
}

/// 块内新建一张进某方牌库的牌（身份可见，CREATOR 指向 `creator`）。
fn created_into_deck(id: i64, card_id: &str, controller: i64, creator: i64) -> Vec<String> {
    vec![
        pw(&format!(
            "    FULL_ENTITY - Creating ID={id} CardID={card_id}"
        )),
        pw("        tag=CARDTYPE value=SPELL"),
        pw(&format!("        tag=CONTROLLER value={controller}")),
        pw(&format!("        tag=CREATOR value={creator}")),
        pw("        tag=ZONE value=DECK"),
    ]
}

fn replay_lines(t: &mut Tracker, lines: &[String]) {
    let mut parser = PowerLogParser::new();
    let evs = parse(&mut parser, lines);
    feed(t, &evs);
}

/// 「洗入 3 张 X」一次效果 = 游戏里的 1 次洗入（Knockback / Underbrush Tracker 按「次」），
/// 旧实现按张记 3。
#[test]
fn b2_07_shuffle_counter_counts_times_not_cards() {
    let mut t = tracker(vec![
        named_card(2, "SRC", 31, "SPELL"),
        named_card(2, "X", 32, "SPELL"),
    ]);
    let mut lines = midgame_head();
    let mut inner = Vec::new();
    for id in 41..=43 {
        inner.extend(created_into_deck(id, "X", 1, 40));
    }
    lines.extend(play_block(40, "SRC", 1, &inner));
    replay_lines(&mut t, &lines);
    assert_eq!(t.cs.history.shuffled.mine, 1, "一次效果洗入 3 张只算 1 次");
    assert_eq!(t.cs.created.get("X"), Some(&3), "牌库模型照样按张记");
}

/// 两次独立的洗入效果算 2 次。
#[test]
fn b2_07_separate_blocks_count_separately() {
    let mut t = tracker(vec![
        named_card(2, "SRC", 31, "SPELL"),
        named_card(2, "X", 32, "SPELL"),
    ]);
    let mut lines = midgame_head();
    lines.extend(play_block(40, "SRC", 1, &created_into_deck(41, "X", 1, 40)));
    lines.extend(play_block(50, "SRC", 1, &created_into_deck(51, "X", 1, 50)));
    replay_lines(&mut t, &lines);
    assert_eq!(t.cs.history.shuffled.mine, 2);
}

/// 我方效果洗入对手牌库的牌不计入对手已知洗入账；它们在对手已知牌库中的来源为
/// 「我洗进去的」，不是「揭示」（生成牌没有 from_controller，旧实现按目标牌库控制者判成 reveal）。
#[test]
fn b2_07_cr50_my_shuffle_into_opp_deck() {
    let mut t = tracker(vec![
        named_card(2, "SRC", 31, "SPELL"),
        named_card(2, "BOMB", 33, "SPELL"),
    ]);
    let mut lines = midgame_head();
    let mut inner = created_into_deck(41, "BOMB", 2, 40);
    inner.extend(created_into_deck(42, "BOMB", 2, 40));
    lines.extend(play_block(40, "SRC", 1, &inner));
    replay_lines(&mut t, &lines);
    assert_eq!(t.cs.history.shuffled.opp, 0, "不是对手自己的效果");
    assert_eq!(t.cs.history.shuffled.mine, 0);
    let sources: Vec<_> =
        t.cs.history
            .deck_known
            .opp
            .values()
            .map(|e| e.source)
            .collect();
    assert_eq!(
        sources,
        vec![
            hm_contract::types::DeckKnownSource::ShuffledByMe,
            hm_contract::types::DeckKnownSource::ShuffledByMe
        ]
    );
}

/* ─────────────── 伪装随从（Can be played on either side） ─────────────── */

fn repo_rules() -> hm_core::rules::RuleSet {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("data")
        .join("rules");
    let rules = hm_core::rules::RuleSet::load(&dir);
    assert!(
        rules.rule_data_issues().is_empty(),
        "{:?}",
        rules.rule_data_issues()
    );
    rules
}

#[test]
fn chromie_freezes_candidates_at_the_observed_draw_without_revealing_the_hand() {
    let cards = vec![
        named_card(6, "TIME_103", 121_672, "MINION"),
        named_card(1, "A", 31, "SPELL"),
        named_card(2, "B", 32, "SPELL"),
        named_card(3, "C", 33, "MINION"),
    ];
    let (mut t, mut p) = begun(
        tracker(cards).with_rules(Box::new(repo_rules())),
        "30::2:DECK 31::2:DECK 41:A:2:HAND 42:TIME_103:2:HAND 43:C:2:HAND",
    );
    let code = scenario::deck_code(&hm_core::deckstring::DeckDefinition {
        format: 2,
        heroes: vec![637],
        cards: vec![(31, 1), (32, 1)],
        sideboards: vec![],
    });
    t.import_opponent_deck(&code).unwrap();
    assert!(t.opp_vm().deck_model_reliable);
    log(
        &mut t,
        &mut p,
        ">PLAY 41 0\n@41 z=PLAY\n@41 z=GRAVEYARD\n.\n\
         >PLAY 42 0\n@42 z=PLAY\n.\n@42 z=GRAVEYARD\n\
         >TRIGGER 42 0 DEATHRATTLE\n@30 z=HAND\n.",
    );
    let hand = |t: &Tracker| {
        t.opp_vm()
            .hand
            .into_iter()
            .find(|card| card.entity_id == 30)
            .unwrap()
    };
    let candidates = |t: &Tracker| {
        let item = hand(t);
        assert!(item.card_id.is_none());
        assert!(item.creator_card_id.is_none());
        assert_eq!(item.drawer_card_id.as_deref(), Some("TIME_103"));
        item.possible_cards
            .unwrap()
            .into_iter()
            .map(|card| card.card_id)
            .collect::<Vec<_>>()
    };
    assert_eq!(candidates(&t), ["A"]);
    log(&mut t, &mut p, ">PLAY 43 0\n@43 z=PLAY\n.\n@31 z=HAND");
    assert_eq!(candidates(&t), ["A"]);
    assert!(t
        .opp_vm()
        .hand
        .iter()
        .find(|card| card.entity_id == 31)
        .unwrap()
        .possible_cards
        .is_none());
    log(&mut t, &mut p, "~30 A\n@1 STEP=MAIN_ACTION");
    assert_eq!(hand(&t).card_id.as_deref(), Some("A"));
    assert!(hand(&t).possible_cards.is_none());
}

#[test]
fn kiljaeden_portal_replaces_only_its_deck_and_keeps_unseen_demons_hidden() {
    use hm_contract::types::{MatchSide, OppHandOrigin};

    let mut demon = named_card(1, "PORTAL_DEMON", 31, "MINION");
    demon.races = Some(vec!["DEMON".into()]);
    let mut kiljaeden = named_card(7, "GDB_145", 112_361, "MINION");
    kiljaeden.races.clone_from(&demon.races);
    let mut portal = named_card(0, "GDB_145e", 112_362, "ENCHANTMENT");
    portal.collectible = false;
    for (controller, replaced) in [(1, 51), (2, 52)] {
        let db = MapCardsDb {
            gen_pool: true,
            ..db_of([demon.clone(), kiljaeden.clone(), portal.clone()])
        };
        let (mut t, mut parser) = begun(
            Tracker::new(Box::new(db))
                .with_now(Box::new(|| 1_789_819_200_000))
                .with_rules(Box::new(repo_rules())),
            "51:PORTAL_DEMON:1:DECK 52:PORTAL_DEMON:2:DECK",
        );
        t.on_power(&PowerEvent::GameMeta {
            build_number: Some(258_741),
            game_type: Some("GT_RANKED".into()),
            format_type: Some("FT_STANDARD".into()),
            scenario_id: None,
        });
        let deck_code = scenario::deck_code(&hm_core::deckstring::DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(31, 1)],
            sideboards: vec![],
        });
        t.set_active_deck(&deck_code).unwrap();
        t.import_opponent_deck(&deck_code).unwrap();
        log(
            &mut t,
            &mut parser,
            &format!(
                "+80 GDB_145\n:p={controller}\n:t=M\n:z=HAND\n>PLAY 80 0\n@80 z=PLAY\n.\n\
                 +81 GDB_145e\n:p={controller}\n:t=ENCHANTMENT\n:z=SETASIDE\n:CREATOR=80\n\
                 @1 STEP=MAIN_ACTION"
            ),
        );
        assert!(!t.cs.deck_model_tainted.mine);
        assert!(!t.cs.deck_model_tainted.opp);

        let deck_source = if controller == 1 {
            ":CREATOR=81\n:CREATOR_DBID=112362\n"
        } else {
            ""
        };
        let portal_events = scenario::lines(
            &mut parser,
            &format!(
                ">POWER 80 0\n@{replaced} z=SETASIDE\n@81 z=PLAY\n.\n\
                 >TRIGGER 81 0\n+91 PORTAL_DEMON\n:p={controller}\n:t=M\n:z=SETASIDE\n\
                 {deck_source}:COST=1\n\
                 HIDE_ENTITY - Entity=[name=PORTAL_DEMON id=91 zone=SETASIDE zonePos=0 cardId=PORTAL_DEMON player={controller}] tag=ZONE value=DECK\n\
                 +92 PORTAL_DEMON\n:p={controller}\n:t=M\n:z=DECK\n:CREATOR=81\n\
                 +93 GDB_145e2\n:p={controller}\n:t=ENCHANTMENT\n:z=SETASIDE\n:CREATOR=81\n\
                 @93 z=PLAY\n.\n\
                 @81 3=2"
            ),
        );
        assert!(portal_events.iter().any(|event| matches!(
            event, PowerEvent::Zone { entity_id: 93, card_id, to, .. }
                if card_id == "GDB_145e2" && to == "PLAY"
        )));
        feed(&mut t, &portal_events);
        let mine = controller == 1;
        assert_eq!(t.cs.deck_model_tainted.mine, mine);
        assert_eq!(t.cs.deck_model_tainted.opp, !mine);
        let counters = t.counters_vm().unwrap();
        assert_eq!(counters.my_kiljaeden, mine.then_some(2));
        assert_eq!(counters.opp_kiljaeden, (!mine).then_some(2));
        let deck = t.deck_vm().unwrap();
        assert!(deck.created_cards.is_empty());
        assert!(t.cs.history.deck_known.mine.is_empty());
        assert!(t.opp_vm().deck_known.is_empty());
        if mine {
            assert_eq!(deck.unknown_count, 2);
            assert_eq!(deck.cards[0].remaining, 0);
        }

        let draw = if mine {
            "~91 PORTAL_DEMON\n:z=HAND\n:t=M\n:COST=1\n@1 STEP=MAIN_ACTION".into()
        } else {
            format!(
                "TAG_CHANGE Entity=[name=PORTAL_DEMON id=91 zone=DECK zonePos=0 cardId=PORTAL_DEMON player={controller}] tag=ZONE value=HAND"
            )
        };
        log(&mut t, &mut parser, &draw);
        if mine {
            let deck = t.deck_vm().unwrap();
            assert_eq!(deck.unknown_count, 1);
            let hand = deck.hand.unwrap();
            let drawn = hand.iter().find(|card| card.entity_id == 91).unwrap();
            assert_eq!(drawn.card_id, "PORTAL_DEMON");
            assert_eq!(drawn.acquired, Some(true));
            assert_eq!(drawn.creator_name.as_deref(), Some("卡GDB_145e"));
        } else {
            let hand = t.opp_vm().hand;
            let drawn = hand.iter().find(|card| card.entity_id == 91).unwrap();
            assert!(drawn.card_id.is_none());
            assert_eq!(drawn.origin, OppHandOrigin::Drawn);
            assert_eq!(drawn.creator_card_id.as_deref(), Some("GDB_145"));
            assert_eq!(drawn.live_creator_pool, Some(true));
            let related = t.card_related_context(
                drawn.creator_card_id.as_deref().unwrap(),
                Some(&hm_contract::types::CardQueryContext {
                    side: MatchSide::Opp,
                    entity_id: Some(91),
                    match_started_at: t.match_started_at().unwrap(),
                }),
            );
            assert_eq!(related.dynamic.unwrap().cards[0].card_id, "PORTAL_DEMON");
        }
        let side = if mine { MatchSide::Me } else { MatchSide::Opp };
        for source in ["GDB_145", "GDB_145e"] {
            let pool = t.dynamic_related_for(source, side, None).unwrap();
            assert_eq!(pool.cards.len(), 1);
            assert_eq!(pool.cards[0].card_id, "PORTAL_DEMON");
        }
    }
}

/// `player` 在自己的 PLAY 块里把手牌 `id`（伪装随从）打到 `to_side` 一侧。
/// `ctrl_first`：块内 CONTROLLER 先于 ZONE 改变（另一种顺序是 ZONE 先变）。
fn disguised_play(
    id: i64,
    card_id: &str,
    player: i64,
    to_side: i64,
    ctrl_first: bool,
) -> Vec<String> {
    let before = eref(id, "HAND", card_id, player);
    let mut v = vec![pw(&format!(
        "BLOCK_START BlockType=PLAY Entity={before} EffectCardId=System.Collections.Generic.List`1[System.String] EffectIndex=0 Target=0 SubOption=-1 "
    ))];
    let ctrl = pw(&format!(
        "    TAG_CHANGE Entity={before} tag=CONTROLLER value={to_side} "
    ));
    if ctrl_first {
        let after = eref(id, "HAND", card_id, to_side);
        v.push(ctrl);
        v.push(pw(&format!(
            "    TAG_CHANGE Entity={after} tag=ZONE value=PLAY "
        )));
    } else {
        v.push(pw(&format!(
            "    TAG_CHANGE Entity={before} tag=ZONE value=PLAY "
        )));
        v.push(ctrl);
    }
    v.push(pw("BLOCK_END"));
    v
}

/// 我方手里的伪装随从 10（身份已揭示）。
fn my_disguised_in_hand(card_id: &str) -> Vec<String> {
    let mut v = midgame_head();
    v.extend([
        pw("FULL_ENTITY - Creating ID=10 CardID="),
        pw("    tag=ZONE value=DECK"),
        pw("    tag=CONTROLLER value=1"),
        pw("    tag=CARDTYPE value=INVALID"),
        pw(&format!(
            "SHOW_ENTITY - Updating Entity={} CardID={card_id}",
            eref(10, "DECK", "", 1)
        )),
        pw("    tag=CARDTYPE value=MINION"),
        pw("    tag=ZONE value=HAND"),
    ]);
    v
}

fn assert_my_disguised_play(t: &Tracker, card_id: &str) {
    assert_eq!(
        t.cs.played.mine.get(card_id),
        Some(&1),
        "我打出的牌记在我方已打出"
    );
    assert_eq!(t.cs.played.opp.get(card_id), None, "不记成对手打出");
    assert_eq!(t.cs.history.not_in_deck_played.opp, 0);
    assert!(!t.cs.my_hand.contains_key(&10) && !t.cs.opp_hand.contains_key(&10));
    let timeline: Vec<_> =
        t.cs.play_timeline
            .iter()
            .map(|p| (p.side, p.card_id.as_str()))
            .collect();
    assert_eq!(timeline, vec![(hm_contract::types::MatchSide::Me, card_id)]);
    assert_eq!(
        t.cs.minions_in_play.get(&10).map(|m| m.controller),
        Some(2),
        "场上它站在对手一侧"
    );
}

/// CONTROLLER 先于 ZONE 时，也应只给实际出牌方记账。
#[test]
fn b2_01_disguised_ctrl_first_is_my_play() {
    let mut t = tracker(vec![named_card(2, "JAIL_461", 21, "MINION")]);
    let mut lines = my_disguised_in_hand("JAIL_461");
    lines.extend(disguised_play(10, "JAIL_461", 1, 2, true));
    replay_lines(&mut t, &lines);
    assert_my_disguised_play(&t, "JAIL_461");
}

/// ZONE 先于 CONTROLLER 时，不得漏记此次出牌。
#[test]
fn b2_01_disguised_zone_first_is_my_play() {
    let mut t = tracker(vec![named_card(2, "JAIL_461", 21, "MINION")]);
    let mut lines = my_disguised_in_hand("JAIL_461");
    lines.extend(disguised_play(10, "JAIL_461", 1, 2, false));
    replay_lines(&mut t, &lines);
    assert_my_disguised_play(&t, "JAIL_461");
}

/// 对手在自己回合把伪装随从打到我方一侧。旧实现记成我方打出，并在对手回合按「我方打出随从」
/// 排除对手的奥秘（爆炸符文 / 狙击……）。
#[test]
fn b2_01_opp_disguised_onto_my_side_keeps_opp_secrets() {
    for ctrl_first in [true, false] {
        let mut t = tracker(vec![named_card(2, "JAIL_455", 22, "MINION")])
            .with_rules(Box::new(repo_rules()));
        let mut lines = midgame_head();
        lines.extend([
            pw("TAG_CHANGE Entity=GameEntity tag=TURN value=4"),
            pw("TAG_CHANGE Entity=Opp#456 tag=CURRENT_PLAYER value=1"),
            pw("TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0"),
            pw("FULL_ENTITY - Creating ID=50 CardID="),
            pw("    tag=ZONE value=SECRET"),
            pw("    tag=CONTROLLER value=2"),
            pw("    tag=CARDTYPE value=INVALID"),
            pw("FULL_ENTITY - Creating ID=10 CardID="),
            pw("    tag=ZONE value=HAND"),
            pw("    tag=CONTROLLER value=2"),
            pw("    tag=CARDTYPE value=INVALID"),
        ]);
        lines.extend(disguised_play(10, "JAIL_455", 2, 1, ctrl_first));
        replay_lines(&mut t, &lines);
        assert!(!t.cs.game.my_turn, "前置：对手回合");
        assert_eq!(
            t.cs.played.opp.get("JAIL_455"),
            Some(&1),
            "对手打出（ctrl_first={ctrl_first}）"
        );
        assert_eq!(t.cs.played.mine.get("JAIL_455"), None);
        assert_eq!(
            t.cs.minions_in_play.get(&10).map(|m| m.controller),
            Some(1),
            "场上它站在我方一侧"
        );
        let elim = &t.cs.active_secrets[&50];
        assert!(elim.is_empty(), "对手回合的动作不排除对手奥秘：{elim:?}");
    }
}

/// 对手打出的牌是隐藏的，PLAY 块里通常先有一条 `SHOW_ENTITY` 揭示身份；换控若写在
/// 这个定义块里（`tag=CONTROLLER value=<我>`），旧实现把它当成「对手手牌被偷到我手」发成 HAND 区
/// `ControlChange`，随后的 ZONE=PLAY 照常记成对手打出，我方手牌里却留下一条幽灵条目。
/// 真实伪装随从日志行序仍待真机核实，此处只固定防御口径。
#[test]
fn ir_a_04_opp_disguised_ctrl_in_show_entity_block_leaves_no_ghost() {
    let mut t =
        tracker(vec![named_card(2, "JAIL_455", 22, "MINION")]).with_rules(Box::new(repo_rules()));
    let hidden =
        "[entityName=UNKNOWN ENTITY [cardType=INVALID] id=10 zone=HAND zonePos=1 cardId= player=2]";
    let mut lines = midgame_head();
    lines.extend([
        pw("TAG_CHANGE Entity=GameEntity tag=TURN value=4"),
        pw("TAG_CHANGE Entity=Opp#456 tag=CURRENT_PLAYER value=1"),
        pw("TAG_CHANGE Entity=Me#123 tag=CURRENT_PLAYER value=0"),
        pw("FULL_ENTITY - Creating ID=10 CardID="),
        pw("    tag=ZONE value=HAND"),
        pw("    tag=CONTROLLER value=2"),
        pw("    tag=CARDTYPE value=INVALID"),
        pw(&format!(
            "BLOCK_START BlockType=PLAY Entity={hidden} EffectCardId=System.Collections.Generic.List`1[System.String] EffectIndex=0 Target=0 SubOption=-1 "
        )),
        pw(&format!("    SHOW_ENTITY - Updating Entity={hidden} CardID=JAIL_455")),
        pw("        tag=CONTROLLER value=1"),
        pw("        tag=CARDTYPE value=MINION"),
        pw("        tag=ZONE value=HAND"),
        pw(&format!(
            "    TAG_CHANGE Entity={} tag=ZONE value=PLAY ",
            eref(10, "HAND", "JAIL_455", 1)
        )),
        pw("BLOCK_END"),
    ]);
    let mut parser = PowerLogParser::new();
    let evs = parse(&mut parser, &lines);
    assert!(
        !evs.iter()
            .any(|e| matches!(e, PowerEvent::ControlChange { entity_id: 10, .. })),
        "打出的一部分，不是偷牌：{evs:?}"
    );
    feed(&mut t, &evs);
    assert!(!t.cs.game.my_turn, "前置：对手回合");
    assert!(!t.cs.my_hand.contains_key(&10), "我方手牌不留幽灵条目");
    assert!(t.opp_vm().hand.iter().all(|card| card.entity_id != 10));
    assert!(!t.cs.my_hand_gained.contains_key(&10));
    assert_eq!(t.cs.played.opp.get("JAIL_455"), Some(&1), "记成对手打出");
    assert_eq!(t.cs.played.mine.get("JAIL_455"), None);
    assert_eq!(
        t.cs.minions_in_play.get(&10).map(|m| m.controller),
        Some(1),
        "场上它站在我方一侧"
    );
}

/* ─────────────── 备牌区类型与牌库整体变形（deckModel.json） ─────────────── */

use hm_core::tracker::deck::{DecodedDeck, SideboardCard};

fn counts(my_deck: i64) -> PowerEvent {
    PowerEvent::Counts {
        hand: IndexMap::new(),
        deck: [("1".to_string(), my_deck), ("2".to_string(), 30)]
            .into_iter()
            .collect(),
    }
}

/// 手里的 `eid` 打出（PLAY 块内进场）。
fn play(eid: i64) -> String {
    format!(">PLAY {eid} 0\n@{eid} z=PLAY\n.")
}

/// 真实 Beatrix 卡组码（`AAECAYrlBgjw…`）的形状：主牌 29 + Beatrix×1，备牌区 JAIL_328 → JAIL_397。
fn beatrix_deck() -> DecodedDeck {
    DecodedDeck {
        heroes: vec![7],
        cards: vec![(11, 29), (126621, 1)],
        sideboards: vec![SideboardCard {
            card: 126618,
            owner: 126621,
            count: 1,
        }],
        format: 2,
    }
}

fn beatrix_cards() -> Vec<CardData> {
    vec![
        named_card(2, "A", 11, "MINION"),
        named_card(2, "JAIL_397", 126621, "MINION"),
        named_card(2, "JAIL_328", 126618, "MINION"),
    ]
}

/// 真码绑定：`deck` 经生产编码器编成卡组码再交给 tracker 解（解码按单张 / 双张 / 其余分组，
/// 牌表顺序与这里写的不同；下面的断言都按 `card_id` 找行，不依赖顺序）。
fn bound(cards: Vec<CardData>, deck: DecodedDeck, deal: &str) -> (Tracker, PowerLogParser) {
    let mut t = tracker(cards).with_rules(Box::new(repo_rules()));
    t.set_active_deck(&scenario::deck_code(&deck))
        .expect("绑卡组");
    begun(t, deal)
}

/// Commander Beatrix 的 10 张复制组卡时就进牌库（共 40 张）。旧实现卡组列表没有这一行，
/// 10 张只落进「未知」；打出一张后备牌区那行显示「已用完」，牌库里其实还剩 9 张。
#[test]
fn b2_02_beatrix_copies_join_the_deck_model() {
    let (mut t, mut p) = bound(beatrix_cards(), beatrix_deck(), "10:JAIL_328:1:DECK");
    feed(&mut t, &[counts(40)]);
    let vm = t.deck_vm().expect("有卡组");
    let bruiser = vm
        .cards
        .iter()
        .find(|c| c.card_id == "JAIL_328")
        .expect("Bruiser 在卡组列表里");
    assert_eq!((bruiser.initial, bruiser.remaining), (10, 10));
    assert_eq!(vm.unknown_count, 0, "40 张全部有身份");
    assert!(vm.sideboards.is_empty(), "并入牌库的备牌区不再单列");

    log(&mut t, &mut p, "@10 z=HAND");
    feed(&mut t, &[counts(39)]);
    let vm = t.deck_vm().expect("有卡组");
    let bruiser = vm
        .cards
        .iter()
        .find(|c| c.card_id == "JAIL_328")
        .expect("Bruiser");
    assert_eq!(bruiser.remaining, 9, "抽到一张，牌库里还剩 9 张");
    assert_eq!(vm.unknown_count, 0);
    let gained =
        t.cs.my_hand_gained
            .get(&10)
            .expect("按游戏口径不算初始卡组");
    assert!(!gained.foreign, "不是异职业 / 卡组码外");

    log(&mut t, &mut p, &play(10));
    assert_eq!(
        t.cs.history.not_in_deck_played.mine, 1,
        "Techysaurus 口径：打出一张不在初始卡组的牌"
    );
    log(&mut t, &mut p, &format!("@10 z=HAND\n{}", play(10)));
    assert_eq!(
        t.cs.history.not_in_deck_played.mine, 2,
        "并入备牌回手重打仍非初始卡组牌"
    );
    let vm = t.deck_vm().expect("有卡组");
    assert_eq!(
        vm.cards
            .iter()
            .find(|c| c.card_id == "JAIL_328")
            .map(|c| c.remaining),
        Some(9)
    );
}

/// 导入对手卡组码时同口径并入。
#[test]
fn b2_02_beatrix_copies_join_imported_opp_deck() {
    // 我方不绑卡组（空的 `DecodedDeck` 编不成码，也与对手导入无关），只要规则表在
    let (mut t, _) = begun(
        tracker(beatrix_cards()).with_rules(Box::new(repo_rules())),
        "",
    );
    t.import_opponent_deck(&scenario::deck_code(&beatrix_deck()))
        .expect("导入对手卡组");
    let bruiser =
        t.cs.history
            .opp_deck
            .get(126618)
            .expect("对手卡组里有 Bruiser 这一行");
    assert_eq!((bruiser.initial, bruiser.remaining), (10, 10));
}

/// E.T.C. / King of the Underbelly 的备牌区不进牌库（仍单列一组，旧口径）。
#[test]
fn b2_02_separate_sideboards_stay_out_of_the_deck() {
    let deck = DecodedDeck {
        heroes: vec![7],
        cards: vec![(11, 29), (90749, 1)],
        sideboards: vec![SideboardCard {
            card: 55,
            owner: 90749,
            count: 1,
        }],
        format: 2,
    };
    let (mut t, _) = bound(
        vec![
            named_card(2, "A", 11, "MINION"),
            named_card(2, "ETC_080", 90749, "MINION"),
            named_card(2, "BAND", 55, "MINION"),
        ],
        deck,
        "",
    );
    feed(&mut t, &[counts(30)]);
    let vm = t.deck_vm().expect("有卡组");
    assert!(!vm.cards.iter().any(|c| c.card_id == "BAND"));
    assert_eq!(vm.sideboards.len(), 1);
    assert_eq!(vm.sideboards[0].cards[0].remaining, 1);
}

/// Zilliax Deluxe 3000 的模块不会单独「打出」，旧实现永远显示剩余 1；本体卡库费用 0，
/// 按费用排序落在 0 费。改为模块剩余跟随本体、本体费用取模块之和。
#[test]
fn b2_18_zilliax_modules_follow_owner_and_cost_is_sum() {
    let zilliax = |id: &str, dbf: i64| CardData {
        name: "Zilliax Deluxe 3000".into(),
        cost: 0,
        ..named_card(2, id, dbf, "MINION")
    };
    let module = |id: &str, dbf: i64, cost: i64| CardData {
        cost,
        collectible: false,
        ..named_card(2, id, dbf, "MINION")
    };
    let deck = DecodedDeck {
        heroes: vec![7],
        cards: vec![(11, 29), (102983, 1)],
        sideboards: vec![
            SideboardCard {
                card: 104947,
                owner: 102983,
                count: 1,
            },
            SideboardCard {
                card: 104951,
                owner: 102983,
                count: 1,
            },
            SideboardCard {
                card: 110446,
                owner: 102983,
                count: 1,
            },
        ],
        format: 1,
    };
    let (mut t, mut p) = bound(
        vec![
            named_card(2, "A", 11, "MINION"),
            zilliax("TOY_330", 102983),
            module("TOY_330t95", 104947, 3),
            module("TOY_330t99", 104951, 5),
            zilliax("TOY_330t11", 110446),
        ],
        deck,
        "10:TOY_330t11:1:DECK",
    );
    feed(&mut t, &[counts(30)]);
    let vm = t.deck_vm().expect("有卡组");
    let z = vm
        .cards
        .iter()
        .find(|c| c.card_id == "TOY_330")
        .expect("本体");
    assert_eq!(z.cost, 8, "费用 = 模块 3 + 5");
    assert!(vm.sideboards[0].cards.iter().all(|c| c.remaining == 1));

    // 抽到本体（日志里是外观款的 id）
    log(&mut t, &mut p, "@10 z=HAND");
    feed(&mut t, &[counts(29)]);
    let vm = t.deck_vm().expect("有卡组");
    assert_eq!(
        vm.cards
            .iter()
            .find(|c| c.card_id == "TOY_330")
            .map(|c| c.remaining),
        Some(0)
    );
    let left: Vec<i64> = vm.sideboards[0].cards.iter().map(|c| c.remaining).collect();
    assert_eq!(left, vec![0, 0, 0], "模块跟着本体离开牌库");
}

/// Envoy of the Glade / Irida Sinseeker 让牌库整体变形 / 送进虚空，逐张剩余不再可信：
/// 打「模型已污染」标记，界面降级而不是给错数。
#[test]
fn b2_16_deck_transform_cards_taint_my_deck_model() {
    // 卡文“Transform … in your deck”的狂野卡也会整体改变牌库，
    // （龙眠净化者 / 利亚姆王子 / 普瑞斯托女士 / 愚人套牌）同样让逐张剩余不可信
    for taint in [
        "EDR_873", "JAIL_719", "DRG_062", "GIL_694", "SW_078", "DMF_108",
    ] {
        let (mut t, mut p) = bound(
            vec![
                named_card(2, "A", 11, "MINION"),
                named_card(2, taint, 116495, "MINION"),
            ],
            DecodedDeck {
                heroes: vec![7],
                cards: vec![(11, 29), (116495, 1)],
                sideboards: Vec::new(),
                format: 2,
            },
            &format!("10:{taint}:1:DECK"),
        );
        assert_eq!(t.deck_vm().and_then(|v| v.model_tainted), None);
        log(&mut t, &mut p, &format!("@10 z=HAND\n{}", play(10)));
        assert_eq!(
            t.deck_vm().and_then(|v| v.model_tainted),
            Some(true),
            "{taint} 打出后我方卡组模型标记为已污染"
        );
    }
}

#[test]
fn neutral_only_transform_keeps_a_fully_accounted_class_deck_reliable() {
    for (source, source_dbf) in [("EDR_873", 116495), ("DRG_062", 55407)] {
        for player in [1, 2] {
            for (class, multi_class, reliable) in [
                (Some("MAGE"), false, true),
                (Some("NEUTRAL"), true, true),
                (Some("NEUTRAL"), false, false),
                (None, false, false),
            ] {
                let remaining = CardData {
                    card_class: class.map(str::to_owned),
                    classes: multi_class.then(|| vec!["MAGE".into(), "SHAMAN".into()]),
                    ..named_card(2, "REMAINING", 11, "MINION")
                };
                let source_card = CardData {
                    card_class: Some("NEUTRAL".into()),
                    ..named_card(4, source, source_dbf, "MINION")
                };
                let code = scenario::deck_code(&DecodedDeck {
                    heroes: vec![7],
                    cards: vec![(11, 29), (source_dbf, 1)],
                    sideboards: Vec::new(),
                    format: 1,
                });
                let mut t =
                    tracker(vec![remaining, source_card]).with_rules(Box::new(repo_rules()));
                if player == 1 {
                    t.set_active_deck(&code).expect("bind local deck");
                }
                let mut deal = vec![format!("10:{source}:{player}:DECK")];
                deal.extend((100..129).map(|entity| format!("{entity}::{player}:DECK")));
                let (mut t, mut p) = begun(t, &deal.join(" "));
                if player == 2 {
                    t.import_opponent_deck(&code).expect("import opponent deck");
                    log(&mut t, &mut p, &format!("~10 {source}\n:p=2\n:z=HAND"));
                } else {
                    log(&mut t, &mut p, "@10 z=HAND");
                }
                let deck_reliable = |t: &Tracker| {
                    if player == 1 {
                        t.deck_vm().expect("local deck").model_tainted.is_none()
                    } else {
                        t.opp_vm().deck_model_reliable
                    }
                };
                assert!(deck_reliable(&t), "{source}: player {player} before play");
                log(&mut t, &mut p, &play(10));
                assert_eq!(
                    deck_reliable(&t),
                    reliable,
                    "{source}: player {player}, class {class:?}, multi-class {multi_class}"
                );
            }
        }
    }
}

/// 我方牌库里的牌被变形（CHANGE_ENTITY 与离库同块）同样打标记。
#[test]
fn b2_16_identity_change_in_my_deck_taints_model() {
    let (mut t, mut p) = bound(
        vec![
            named_card(2, "A", 11, "MINION"),
            named_card(2, "DRUID_X", 77, "MINION"),
        ],
        DecodedDeck {
            heroes: vec![7],
            cards: vec![(11, 30)],
            sideboards: Vec::new(),
            format: 2,
        },
        "10:A:1:DECK",
    );
    let evs = scenario::lines(&mut p, "!10 DRUID_X\n:z=HAND\n@1 STEP=MAIN_ACTION");
    assert!(evs.iter().any(|e| matches!(
        e,
        PowerEvent::Zone {
            entity_id: 10,
            identity_changed: true,
            ..
        }
    )));
    feed(&mut t, &evs);
    assert_eq!(t.deck_vm().and_then(|v| v.model_tainted), Some(true));
}

/// Dragon Soul, Shattered 开局拆成 6 张精华，旧实现本体那行永远 1/1。过了调度即归零。
#[test]
fn b2_16_dragon_soul_is_consumed_after_mulligan() {
    let (mut t, _) = bound(
        vec![
            named_card(2, "A", 11, "MINION"),
            named_card(2, "CATA_EVENT_110", 123345, "SPELL"),
        ],
        DecodedDeck {
            heroes: vec![7],
            cards: vec![(11, 29), (123345, 1)],
            sideboards: Vec::new(),
            format: 2,
        },
        "",
    );
    feed(&mut t, &[PowerEvent::Mulligan { active: true }]);
    assert_eq!(
        t.deck.get(123345).map(|e| e.remaining),
        Some(1),
        "调度期还在"
    );
    feed(&mut t, &[PowerEvent::Mulligan { active: false }]);
    assert_eq!(t.deck.get(123345).map(|e| e.remaining), Some(0));
    assert_eq!(
        t.deck_vm().and_then(|v| v.model_tainted),
        None,
        "拆分是确定的，不降级"
    );
}

/* ─────────────── 牌库里的生成牌（created / 「?」桶） ─────────────── */

/// 场上的 39=SRC 在一个 POWER 块里把 `eids`（`eid:card`，card 可空）洗进我方牌库。
fn shuffled_in(eids: &str) -> String {
    let mut s = String::from(">POWER 39 0\n");
    for spec in eids.split_whitespace() {
        let (eid, card) = spec.split_once(':').expect("eid:card");
        s += &format!("+{eid} {card}\n:p=1\n:CREATOR=39\n:z=DECK\n");
    }
    s + "."
}

/// 直接输入同一身份的揭示，检查牌库记账的幂等性。
fn deck_reveal(entity_id: i64, card_id: &str) -> PowerEvent {
    PowerEvent::Reveal {
        deck_observation: Default::default(),
        entity_id,
        card_id: card_id.into(),
        controller: 1,
        zone: "DECK".into(),
        premium: 0,
        identity_changed: None,
        creator_dbf_id: None,
        creator_card_id: Some("SRC".into()),
    }
}

#[test]
fn unbound_original_and_generated_copies_have_separate_deck_evidence() {
    let (mut t, mut p) = begun(
        tracker(vec![named_card(2, "A", 11, "MINION")]),
        "20:A:1:DECK 21::1:DECK 39:SRC:1:PLAY",
    );
    log(&mut t, &mut p, &shuffled_in("40:A"));
    feed(&mut t, &[deck_reveal(20, "A"), deck_reveal(20, "A")]);
    assert_eq!(t.cs.created.get("A"), Some(&1));
    log(&mut t, &mut p, "@20 z=HAND");
    assert!(!t.cs.my_hand_gained.contains_key(&20));
    assert_eq!(t.cs.created.get("A"), Some(&1));
    log(&mut t, &mut p, "@20 z=DECK");
    let view = t.deck_vm().unwrap();
    assert_eq!(
        t.cs.history
            .deck_known
            .mine
            .values()
            .filter(|c| c.card_id == "A")
            .count(),
        2
    );
    assert_eq!(view.unknown_count, 1);
    assert_eq!(t.cs.created.get("A"), Some(&1));
    log(&mut t, &mut p, "@40 z=HAND");
    assert!(t.cs.my_hand_gained.contains_key(&40));
    assert_eq!(t.cs.created.get("A"), Some(&0));
    assert!(t.cs.history.deck_known.mine.contains_key(&20));
    assert!(!t.cs.history.deck_known.mine.contains_key(&40));
}

/// 已知身份的生成牌在牌库里被再次揭示（Xavius / 拼点 / 疏浚），created 被重复计数；
/// 两张都抽走后牌库面板还剩 1 张幽灵 X。
#[test]
fn b2_08_revealed_known_created_card_is_not_double_counted() {
    let (mut t, mut p) = begun(
        tracker(vec![
            named_card(2, "A", 11, "MINION"),
            named_card(2, "X", 31, "SPELL"),
        ]),
        "39:SRC:1:PLAY",
    );
    t.deck.add(11, 2);
    log(&mut t, &mut p, &shuffled_in("40:X 41:X"));
    feed(&mut t, &[deck_reveal(40, "X")]);
    assert_eq!(t.cs.created.get("X"), Some(&2), "同一实体不第二次计入");
    log(&mut t, &mut p, "@40 z=HAND\n@41 z=HAND");
    assert_eq!(t.cs.created.get("X"), Some(&0));
    let vm = t.deck_vm().expect("有卡组");
    assert!(
        !vm.created_cards.iter().any(|c| c.card_id == "X"),
        "不留幽灵"
    );
}

/// 隐藏的 CREATED→DECK 记进「?」桶；牌库内揭示时「转正」成具体卡，离库时按卡扣。
#[test]
fn b2_08_hidden_created_card_goes_to_unknown_bucket_then_converts() {
    let (mut t, mut p) = begun(
        tracker(vec![
            named_card(2, "A", 11, "MINION"),
            named_card(2, "X", 31, "SPELL"),
        ]),
        "39:SRC:1:PLAY",
    );
    t.deck.add(11, 2);
    log(&mut t, &mut p, &shuffled_in("40:"));
    assert_eq!(t.cs.created.get("?"), Some(&1), "隐藏洗入先记「?」");
    let reveal = scenario::lines(&mut p, ">POWER 39 0\n~40 X\n:z=DECK\n.");
    assert!(reveal.iter().any(|e| matches!(
        e,
        PowerEvent::Reveal { entity_id: 40, creator_card_id: Some(c), .. } if c == "SRC"
    )));
    feed(&mut t, &reveal);
    assert_eq!(t.cs.created.get("?"), Some(&0), "揭示即转正");
    assert_eq!(t.cs.created.get("X"), Some(&1));
    log(&mut t, &mut p, "@40 z=HAND");
    assert_eq!(t.cs.created.get("X"), Some(&0));
    assert_eq!(t.cs.created.get("?"), Some(&0));
}

/// 「从牌库发现」需要包括已知身份的洗入牌。
#[test]
fn b2_19_deck_gen_pool_includes_known_shuffled_cards() {
    let (mut t, mut p) = begun(
        tracker(vec![
            named_card(2, "A", 11, "MINION"),
            named_card(2, "X", 31, "MINION"),
            named_card(2, "EDR_856", 500, "MINION"),
        ])
        .with_rules(Box::new(repo_rules())),
        "39:SRC:1:PLAY",
    );
    t.deck.add(11, 2);
    log(&mut t, &mut p, &shuffled_in("40:X"));
    let related = t.dynamic_related("EDR_856").expect("有生成池");
    let ids: Vec<&str> = related.cards.iter().map(|c| c.card_id.as_str()).collect();
    assert!(ids.contains(&"A"), "卡组条目在池里：{ids:?}");
    assert!(ids.contains(&"X"), "已知身份的洗入牌也在牌库里：{ids:?}");
}

#[test]
fn held_xavius_shows_only_confirmed_deck_minions_without_a_deck_list() {
    use hm_contract::types::{CardQueryContext, MatchSide};
    let (mut t, mut p) = begun(
        tracker(vec![
            named_card(2, "EDR_856", 500, "MINION"),
            named_card(2, "M", 11, "MINION"),
            named_card(2, "S", 12, "SPELL"),
        ])
        .with_rules(Box::new(repo_rules())),
        "20:EDR_856:1:HAND 21:M:1:HAND 22:S:1:HAND 23::1:DECK",
    );
    log(&mut t, &mut p, "@21 z=DECK\n@22 z=DECK");
    let preview = |tracker: &Tracker, side, entity_id| {
        tracker
            .card_related_context(
                "EDR_856",
                Some(&CardQueryContext {
                    side,
                    entity_id,
                    match_started_at: tracker.match_started_at().unwrap(),
                }),
            )
            .dynamic
    };
    let pool = preview(&t, MatchSide::Me, Some(20)).unwrap();
    assert_eq!(
        pool.title_key.as_deref(),
        Some("pop.confirmedDeckCandidates")
    );
    assert_eq!(
        pool.cards
            .iter()
            .map(|c| c.card_id.as_str())
            .collect::<Vec<_>>(),
        ["M"]
    );
    assert_eq!(pool.unknown_count, None);
    assert!(t
        .dynamic_related_for("EDR_856", MatchSide::Me, Some(20))
        .is_none());
    assert!(preview(&t, MatchSide::Me, None).is_none());
    assert!(preview(&t, MatchSide::Opp, Some(20)).is_none());
    t.cs.deck_model_tainted.mine = true;
    assert!(preview(&t, MatchSide::Me, Some(20)).is_none());
    t.cs.deck_model_tainted.mine = false;
    log(&mut t, &mut p, "@21 z=HAND");
    assert!(preview(&t, MatchSide::Me, Some(20)).is_none());
}

/* ─────────────── 洗入的复制 / 偷来的牌从牌库抽到后打出 ─────────────── */

/// 本局洗入一张卡组内同名牌的复制，抽到后打出——游戏口径（Techysaurus）算「不在初始卡组」，
/// 旧实现只看卡组码里有没有这张，记 0。
#[test]
fn b2_13_generated_copy_drawn_from_deck_counts_as_not_in_deck() {
    let (mut t, mut p) = begun(
        tracker(vec![named_card(2, "A", 11, "MINION")]),
        "39:SRC:1:PLAY",
    );
    t.deck.add(11, 2);
    log(
        &mut t,
        &mut p,
        &format!("{}\n@40 z=HAND", shuffled_in("40:A")),
    );
    let gained =
        t.cs.my_hand_gained
            .get(&40)
            .expect("抽到的是生成牌：记「获得」");
    assert!(!gained.foreign, "卡组码里有这张，不是异职业");
    log(&mut t, &mut p, &play(40));
    assert_eq!(t.cs.history.not_in_deck_played.mine, 1);
    log(&mut t, &mut p, &format!("@40 z=HAND\n{}", play(40)));
    assert_eq!(
        t.cs.history.not_in_deck_played.mine, 2,
        "生成牌回手重打仍非初始卡组牌"
    );
    assert_eq!(t.deck.get(11).map(|e| e.remaining), Some(2), "卡组剩余不动");
}

/// 原卡组里的牌正常抽出并打出，不计作非起始卡组牌。
#[test]
fn b2_13_original_deck_card_is_not_counted() {
    let (mut t, mut p) = begun(
        tracker(vec![named_card(2, "A", 11, "MINION")]),
        "40:A:1:DECK",
    );
    t.deck.add(11, 2);
    log(
        &mut t,
        &mut p,
        "@40 z=HAND\n@40 CONTROLLER=2\n@40 CONTROLLER=1",
    );
    assert!(
        !t.cs.my_hand_gained.contains_key(&40),
        "原牌换控回来仍保留自己的牌库来源"
    );
    log(&mut t, &mut p, "@40 z=DECK");
    assert!(t.cs.history.deck_known.mine.contains_key(&40));
    let evs = scenario::lines(&mut p, "~40 A\n:p=2\n:z=DECK\n@1 STEP=MAIN_ACTION");
    assert_eq!(
        evs.iter()
            .filter(|e| matches!(e, PowerEvent::ControlChange { zone, .. } if zone == "DECK"))
            .count(),
        1,
        "{evs:?}"
    );
    feed(&mut t, &evs);
    assert!(!t.cs.history.deck_known.mine.contains_key(&40));
    assert!(t.cs.history.deck_known.opp.contains_key(&40));
    log(&mut t, &mut p, "~40 A\n:p=1\n:z=DECK\n@1 STEP=MAIN_ACTION");
    assert!(!t.cs.history.deck_known.opp.contains_key(&40));
    assert!(t.cs.history.deck_known.mine.contains_key(&40));
    assert_eq!(
        t.deck.get(11).map(|e| e.remaining),
        Some(2),
        "库中换控往返归还原始条目"
    );
    assert!(!t.cs.my_deck_generated.contains(&40));
    assert_eq!(t.cs.created.get("A").copied().unwrap_or(0), 0);
    log(&mut t, &mut p, &format!("@40 z=HAND\n{}", play(40)));
    assert_eq!(t.cs.history.not_in_deck_played.mine, 0);
    assert_eq!(t.deck.get(11).map(|e| e.remaining), Some(1));
}

/* ─────────────── 卡库尚未收录的新卡 ─────────────── */

/// 补丁日卡库落后，卡组里的新卡解析不出（`#dbf` 那行）。抽到这张时旧实现标「获得·异职业」、
/// 永不扣卡组；改为记「未知」（不标获得），卡库更新（`refresh_names`）后重算扣掉那一行。
#[test]
fn b2_09_unknown_card_draw_is_unresolved_then_reconciled_after_cards_refresh() {
    let (mut t, mut p) = begun(
        tracker(vec![named_card(2, "A", 11, "MINION")]),
        "10:NEW_X:1:DECK",
    );
    t.deck.add(11, 2);
    t.deck.add(99, 1);
    log(&mut t, &mut p, "@10 z=HAND");
    assert!(
        !t.cs.my_hand_gained.contains_key(&10),
        "卡组里还有未解析的新卡：查不到的抽牌记「未知」，不标获得 / 异职业"
    );
    assert_eq!(
        t.deck.get(99).map(|e| e.remaining),
        Some(1),
        "还扣不了（不知道是哪张）"
    );

    // 卡库刷新后收录了 NEW_X（dbf 99）
    t.set_cards(Box::new(db_of([
        named_card(2, "A", 11, "MINION"),
        named_card(2, "NEW_X", 99, "MINION"),
    ])));
    t.refresh_names();
    assert_eq!(
        t.deck.get(99).map(|e| e.remaining),
        Some(0),
        "卡库更新后补扣"
    );
    assert!(!t.cs.my_hand_gained.contains_key(&10));
}

/// 卡库更新后仍对不上卡组（确实是卡组外的牌）→ 补记「获得·异职业」。
#[test]
fn b2_09_reconciled_card_outside_the_deck_is_marked_foreign() {
    let (mut t, mut p) = begun(
        tracker(vec![named_card(2, "A", 11, "MINION")]),
        "10:NEW_Y:1:DECK",
    );
    t.deck.add(11, 2);
    t.deck.add(99, 1);
    log(&mut t, &mut p, "@10 z=HAND");
    t.set_cards(Box::new(db_of([
        named_card(2, "A", 11, "MINION"),
        named_card(2, "NEW_X", 99, "MINION"),
        named_card(2, "NEW_Y", 98, "MINION"),
    ])));
    t.refresh_names();
    assert_eq!(t.deck.get(99).map(|e| e.remaining), Some(1));
    assert!(t.cs.my_hand_gained.get(&10).is_some_and(|g| g.foreign));
}

/// 卡组全部解析得出时，查不到的抽牌仍按旧口径标「获得·异职业」。
#[test]
fn b2_09_unknown_draw_with_fully_resolved_deck_stays_foreign() {
    let (mut t, mut p) = begun(
        tracker(vec![named_card(2, "A", 11, "MINION")]),
        "10:NEW_X:1:DECK",
    );
    t.deck.add(11, 2);
    log(&mut t, &mut p, "@10 z=HAND");
    assert!(t.cs.my_hand_gained.get(&10).is_some_and(|g| g.foreign));
}

/* ─────────────── 回溯（Rewind）派生状态恢复 ─────────────── */

/// 真实日志以 GAME_RESET 恢复出牌前快照，然后在块外重新结算。
/// 原用例假定孤立 USED_REWIND 开启整回合重放，已被 2026-11 的真实输入证伪；
/// 保留各项独立预期，改为使用解析器确认的动作检查点 / 撤销协议。
#[test]
fn b2_06_rewind_does_not_double_count_plays_draws_or_deaths() {
    let (mut t, mut p) = begun(
        tracker(vec![
            named_card(2, "A", 11, "MINION"),
            named_card(2, "B", 12, "MINION"),
            named_card(2, "C", 13, "MINION"),
            named_card(2, "M", 14, "MINION"),
            named_card(2, "TIME_003", 15, "MINION"),
        ]),
        "20:A:1:DECK 21:B:1:DECK 22:C:1:DECK 30:TIME_003:1:DECK",
    );
    log(
        &mut t,
        &mut p,
        "+40 M\n:t=M\n:p=1\n:z=PLAY\n@20 z=HAND\n@30 z=HAND",
    );
    // 第一次结算：打出、抽到 B、M 阵亡
    let first = scenario::lines(
        &mut p,
        ">PLAY 30 0\n@30 z=PLAY\n@21 z=HAND\n@40 z=GRAVEYARD\n.",
    );
    assert!(first
        .iter()
        .any(|e| matches!(e, PowerEvent::ActionCheckpoint { entity_id: 30, .. })));
    feed(&mut t, &first);
    assert_eq!(t.cs.history.cards_drawn.mine, 3);
    assert_eq!(t.cs.history.minions_died.mine, 1);
    // 回溯：整局退回打出之前，GAME_RESET 内重放这次打出，块外抽到 C
    let reset = scenario::lines(
        &mut p,
        ">GAME_RESET 30 0\n>PLAY 30 0\n@30 z=PLAY\n.\n.\n@22 z=HAND",
    );
    assert!(reset
        .iter()
        .any(|e| matches!(e, PowerEvent::ActionRollback { .. })));
    feed(&mut t, &reset);
    assert_eq!(
        t.cs.played.mine.get("TIME_003"),
        Some(&1),
        "同一张牌只算一次打出"
    );
    assert_eq!(
        t.cs.play_timeline
            .iter()
            .filter(|p| p.card_id == "TIME_003")
            .count(),
        1
    );
    assert_eq!(
        t.cs.history.cards_drawn.mine, 3,
        "回滚的抽牌撤销，重放的抽牌照计（A、TIME_003、C）"
    );
    assert_eq!(t.cs.history.shuffled.mine, 0, "回滚回库不是洗入");
    assert_eq!(t.cs.history.minions_died.mine, 0, "回滚复活的随从不算阵亡");
    assert!(
        !t.cs.history.grave.mine.values().any(|g| g.card_id == "M"),
        "墓地里不留幽灵：{:?}",
        t.cs.history.grave.mine
    );
}

/// 重复记账只靠 `ActionRollback` 恢复动作检查点的快照来撤销，追踪器不按「同一实体再次打出」猜测回溯；
/// 没有撤销时，「弹回手再打出」照常计两次。
#[test]
fn b2_06_bounce_replay_without_rewind_still_counts_twice() {
    let (mut t, mut p) = begun(
        tracker(vec![named_card(2, "A", 11, "MINION")]),
        "20:A:1:DECK",
    );
    log(
        &mut t,
        &mut p,
        &format!("@20 z=HAND\n{}\n@20 z=HAND\n{}", play(20), play(20)),
    );
    assert_eq!(t.cs.played.mine.get("A"), Some(&2));
}

/// 单独的回溯标记（USED_REWIND 也出现在重新结算后的定义里）不撤销任何记账，再次打出照常计数。
#[test]
fn b2_06_lone_rewind_marker_does_not_dedupe_replays() {
    let (mut t, mut p) = begun(
        tracker(vec![named_card(2, "A", 11, "MINION")]),
        "20:A:1:DECK",
    );
    let evs = scenario::lines(
        &mut p,
        &format!(
            "@20 z=HAND\n{}\n@2 USED_REWIND=1\n@20 z=HAND\n{}",
            play(20),
            play(20)
        ),
    );
    assert!(evs
        .iter()
        .any(|e| matches!(e, PowerEvent::Rewind { source } if source == "USED_REWIND")));
    feed(&mut t, &evs);
    assert_eq!(t.cs.played.mine.get("A"), Some(&2));
}

/// 解析器识别三种回溯标记（GAME_RESET 块 / RESET_GAME 行 / USED_REWIND 标签），
/// GAME_RESET 块内的区移动带 `in_game_reset`。
#[test]
fn b2_06_parser_emits_rewind_boundaries() {
    let mut parser = PowerLogParser::new();
    let mut lines = midgame_head();
    lines.extend([
        pw("FULL_ENTITY - Creating ID=40 CardID=M"),
        pw("    tag=CARDTYPE value=MINION"),
        pw("    tag=CONTROLLER value=1"),
        pw("    tag=ZONE value=GRAVEYARD"),
        pw("BLOCK_START BlockType=GAME_RESET Entity=GameEntity EffectCardId= EffectIndex=0 Target=0 SubOption=-1 "),
        pw("    TAG_CHANGE Entity=[entityName=卡M id=40 zone=GRAVEYARD zonePos=0 cardId=M player=1] tag=ZONE value=PLAY "),
        pw("BLOCK_END"),
        pw("RESET_GAME"),
        pw("TAG_CHANGE Entity=Me#123 tag=USED_REWIND value=1"),
    ]);
    let evs = parse(&mut parser, &lines);
    let sources: Vec<&str> = evs
        .iter()
        .filter_map(|e| match e {
            PowerEvent::Rewind { source } => Some(source.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(sources, vec!["GAME_RESET", "RESET_GAME", "USED_REWIND"]);
    let back = evs
        .iter()
        .find_map(|e| match e {
            PowerEvent::Zone {
                entity_id: 40,
                from,
                block_ctx,
                ..
            } if from == "GRAVEYARD" => Some(block_ctx.clone()),
            _ => None,
        })
        .expect("GAME_RESET 块里的回滚移动");
    assert!(back.in_game_reset);
}

/// 真实 POWER 块→未知手牌来源→重连→奥秘池；重新洗入后普通抽牌不能沿用旧限制。
#[test]
fn b2_20_drawer_survives_reconnect_and_constrains_secret() {
    let mut parser = PowerLogParser::new();
    let mut lines = midgame_head();
    lines.extend([
        pw("FULL_ENTITY - Creating ID=40 CardID=FIR_929"),
        pw("    tag=CARDTYPE value=MINION"),
        pw("    tag=CONTROLLER value=2"),
        pw("    tag=ZONE value=PLAY"),
        pw("FULL_ENTITY - Creating ID=50 CardID="),
        pw("    tag=CARDTYPE value=SPELL"),
        pw("    tag=CONTROLLER value=2"),
        pw("    tag=ZONE value=DECK"),
        pw("BLOCK_START BlockType=POWER Entity=[entityName=Living Flame id=40 zone=PLAY zonePos=1 cardId=FIR_929 player=2] EffectCardId= EffectIndex=0 Target=0 SubOption=-1"),
        pw("    TAG_CHANGE Entity=[entityName=UNKNOWN ENTITY id=50 zone=DECK zonePos=0 cardId= player=2] tag=ZONE value=HAND"),
        pw("BLOCK_END"),
    ]);
    let events = parse(&mut parser, &lines);
    let secret = |id, dbf, school: &str| CardData {
        mechanics: Some(vec!["SECRET".into()]),
        spell_school: Some(school.into()),
        card_class: Some("MAGE".into()),
        ..named_card(2, id, dbf, "SPELL")
    };
    let mut t = tracker(vec![
        named_card(2, "FIR_929", 40, "MINION"),
        secret("FIRE", 50, "FIRE"),
        secret("FROST", 51, "FROST"),
    ])
    .with_rules(Box::new(hm_core::rules::RuleSet::load(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules"),
    )));
    feed(&mut t, &events);
    t.cs.hero_classes.insert(2, "MAGE".into());
    let hand = t.opp_vm().hand;
    assert_eq!(hand.len(), 1);
    assert_eq!(hand[0].drawer_card_id.as_deref(), Some("FIR_929"));
    assert_eq!(hand[0].creator_card_id, None, "抽到不是生成");
    let history = hm_core::tracker::reconnect::capture_reconnect_history(&t.cs);
    t.cs.history.entity_drawers.clear();
    hm_core::tracker::reconnect::restore_reconnect_history(&mut t.cs, &history);
    feed(&mut t, &scenario::lines(&mut parser, "@50 z=SECRET"));
    let candidates = t.secrets_vm().unwrap().candidates;
    assert!(
        candidates
            .iter()
            .find(|c| c.card_id == "FIRE")
            .unwrap()
            .possible
    );
    assert!(
        !candidates
            .iter()
            .find(|c| c.card_id == "FROST")
            .unwrap()
            .possible
    );
    feed(
        &mut t,
        &scenario::lines(&mut parser, "@50 z=DECK\n@50 z=HAND\n@50 z=SECRET"),
    );
    assert!(t
        .secrets_vm()
        .unwrap()
        .candidates
        .iter()
        .all(|c| c.possible));
    // 生成器没有 RELATED tokens 时，用现有生成池识别火焰。
    feed(&mut t, &scenario::lines(&mut parser, "@50 z=GRAVEYARD"));
    // 45 = Pyrotechnician。它的池是任意职业的火焰法术，生成的奥秘实体照真机带 CLASS（任意职业来源
    // 而实体没带 CLASS 时该格按未解析处理，不退回英雄职业猜）
    let generated = scenario::lines(
        &mut parser,
        "+45 ETC_540\n:p=2\n:z=SETASIDE\n+51\n:p=2\n:CREATOR=45\n:CLASS=MAGE\n:z=HAND\n@51 z=SECRET",
    );
    assert!(generated.iter().any(|e| matches!(
        e,
        PowerEvent::Zone { entity_id: 51, to, creator_card_id: Some(c), .. }
            if to == "SECRET" && c == "ETC_540"
    )));
    feed(&mut t, &generated);
    let candidates = t.secrets_vm().unwrap().candidates;
    assert!(
        candidates
            .iter()
            .find(|c| c.card_id == "FIRE")
            .unwrap()
            .possible
    );
    assert!(
        !candidates
            .iter()
            .find(|c| c.card_id == "FROST")
            .unwrap()
            .possible
    );
}

/// 随从实际付款与亡语召唤走不同证据；法术付款、重复/重连进场不冒充进度。
#[test]
fn f1_01_old_god_progress_uses_payment_and_summon_events() {
    let mut parser = PowerLogParser::new();
    let mut lines = midgame_head_with(vec![
        pw("FULL_ENTITY - Creating ID=60 CardID=BE_017"),
        pw("    tag=CONTROLLER value=1"),
        pw("    tag=ZONE value=DECK"),
        pw("FULL_ENTITY - Creating ID=61 CardID=BE_784"),
        pw("    tag=CONTROLLER value=1"),
        pw("    tag=ZONE value=DECK"),
    ]);
    lines.extend([
        pw("FULL_ENTITY - Creating ID=40 CardID=DR"),
        pw("    tag=CARDTYPE value=MINION"),
        pw("    tag=DEATHRATTLE value=1"),
        pw("    tag=CONTROLLER value=1"),
        pw("    tag=ZONE value=HAND"),
        pw("FULL_ENTITY - Creating ID=41 CardID=SPELL"),
        pw("    tag=CARDTYPE value=SPELL"),
        pw("    tag=CONTROLLER value=1"),
        pw("    tag=ZONE value=HAND"),
        pw("TAG_CHANGE Entity=Me#123 tag=NUM_RESOURCES_SPENT_THIS_GAME value=0"),
        pw("BLOCK_START BlockType=PLAY Entity=[entityName=DR id=40 zone=HAND zonePos=1 cardId=DR player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1"),
        pw("TAG_CHANGE Entity=Me#123 tag=418 value=2"),
        pw("TAG_CHANGE Entity=Me#123 tag=NUM_RESOURCES_SPENT_THIS_GAME value=2"),
        pw("TAG_CHANGE Entity=[entityName=DR id=40 zone=HAND zonePos=1 cardId=DR player=1] tag=ZONE value=PLAY"),
        pw("BLOCK_END"),
        pw("BLOCK_START BlockType=PLAY Entity=[entityName=SPELL id=41 zone=HAND zonePos=1 cardId=SPELL player=1] EffectCardId= EffectIndex=0 Target=0 SubOption=-1"),
        pw("TAG_CHANGE Entity=Me#123 tag=NUM_RESOURCES_SPENT_THIS_GAME value=6"),
        pw("BLOCK_END"),
        pw("FULL_ENTITY - Creating ID=50 CardID="),
        pw("    tag=CARDTYPE value=INVALID"),
        pw("    tag=CONTROLLER value=2"),
        pw("    tag=ZONE value=HAND"),
        pw("BLOCK_START BlockType=PLAY Entity=[entityName=UNKNOWN ENTITY id=50 zone=HAND zonePos=1 cardId= player=2] EffectCardId= EffectIndex=0 Target=0 SubOption=-1"),
        pw("TAG_CHANGE Entity=Opp#456 tag=NUM_RESOURCES_SPENT_THIS_GAME value=5"),
        pw("SHOW_ENTITY - Updating Entity=[entityName=UNKNOWN ENTITY id=50 zone=HAND zonePos=1 cardId= player=2] CardID=DR"),
        pw("    tag=CARDTYPE value=MINION"),
        pw("    tag=CONTROLLER value=2"),
        pw("    tag=ZONE value=PLAY"),
        pw("BLOCK_END"),
        pw("TAG_CHANGE Entity=Me#123 tag=4914 value=31"),
        pw("TAG_CHANGE Entity=Me#123 tag=BACON_OLD_GOD_HEALTH value=42"),
    ]);
    let events = parse(&mut parser, &lines);
    let deity: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            PowerEvent::PlayerTag { tag, value, .. } if tag.starts_with("BACON_OLD_GOD_") => {
                Some((tag.as_str(), *value))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        deity,
        [("BACON_OLD_GOD_ATTACK", 31), ("BACON_OLD_GOD_HEALTH", 42)]
    );
    // 两位古神的协同位从 `specialCounters.json` 的协同表读，要带仓库规则表
    let mut t = tracker(vec![
        named_card(2, "DR", 40, "MINION"),
        named_card(2, "SPELL", 41, "SPELL"),
        named_card(2, "BE_017", 17, "MINION"),
        named_card(2, "BE_784", 784, "MINION"),
    ])
    .with_rules(Box::new(repo_rules()));
    feed(&mut t, &events);
    feed(
        &mut t,
        &scenario::lines(&mut parser, "@60 z=HAND\n@61 z=HAND"),
    );
    let vm = t.counters_vm().unwrap();
    assert_eq!(vm.my_minion_mana, Some(2), "累计花费6中只有2付给随从");
    assert_eq!(
        vm.opp_minion_mana,
        Some(5),
        "对手付款后才揭示身份，不能漏计"
    );
    assert_eq!(vm.my_deathrattle_summons, Some(1));
    assert_eq!(vm.my_minion_mana_synergy, Some(true));
    assert_eq!(vm.my_deathrattle_summons_synergy, Some(true));
    let history = hm_core::tracker::reconnect::capture_reconnect_history(&t.cs);
    t.cs.history.minion_mana.mine = 0;
    t.cs.history.deathrattle_summons.mine = 0;
    hm_core::tracker::reconnect::restore_reconnect_history(&mut t.cs, &history);
    let replay = scenario::lines(
        &mut parser,
        &format!(
            "{RECONNECT_HEAD}+40 DR\n:t=M\n:p=1\n:DEATHRATTLE=1\n:z=PLAY\n@1 STEP=MAIN_ACTION"
        ),
    );
    assert!(replay.iter().any(|e| matches!(
        e,
        PowerEvent::Zone {
            entity_id: 40,
            synthesized_snapshot: true,
            deathrattle: true,
            ..
        }
    )));
    feed(&mut t, &replay);
    assert_eq!(t.cs.history.minion_mana.mine, 2);
    assert_eq!(t.cs.history.deathrattle_summons.mine, 1);
}
