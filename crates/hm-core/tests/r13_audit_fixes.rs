//! Round 13 (`R13`) 全维度回归测试：
//! 覆盖 D1（计数器与光环）、D2（拼装随从半段高亮与通用机制）、
//! D3（6 项 P0 信息泄露、回溯 32 槽上限与同实体 PLAY 检查点保护、跨局奥秘窗口复位、
//! BE_784 子选项、弑君者/莱恩国王、手工探底/高弗雷池/偷来奇利亚斯）与 D4（留牌提交流存）。

use std::path::PathBuf;

use hm_contract::counters::SpecialCounterId;
use hm_contract::types::{CardQueryContext, MatchSide};
use hm_core::cards_db::CardData;
use hm_core::deckstring::{encode_deckstring, DeckDefinition, SideboardCard};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{self, card, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;

fn rules() -> RuleSet {
    RuleSet::load(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data")
            .join("rules"),
    )
}

fn started_tracker(extra_cards: Vec<CardData>) -> (Tracker, PowerLogParser) {
    let mut cards = vec![card("HERO_08", 637, "HERO"), card("HERO_09", 813, "HERO")];
    cards[0].card_class = Some("MAGE".into());
    cards[1].card_class = Some("PRIEST".into());
    cards.extend(extra_cards);
    let db = MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        gen_pool: true,
        ..MapCardsDb::from_cards(cards)
    };
    let mut t = Tracker::new(Box::new(db))
        .with_rules(Box::new(rules()))
        .with_now(Box::new(|| 36_000_000));
    let mut p = PowerLogParser::new();
    t.feed_power_events(&ranked_header(&mut p), false, true);
    assert_eq!(t.cs.my_player_id, 1);
    feed_script(
        &mut t,
        &mut p,
        "+4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
         +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5",
    );
    (t, p)
}

fn feed_script(t: &mut Tracker, p: &mut PowerLogParser, text: &str) {
    let last = text
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("");
    let closed = if last.starts_with(':') || last.starts_with(['+', '~', '!', '%']) {
        format!("{}\n@1 STEP=MAIN_ACTION\n", text.trim_end())
    } else {
        text.to_owned()
    };
    t.feed_power_events(&scenario::lines(p, &closed), false, true);
}

fn feed_raw(t: &mut Tracker, p: &mut PowerLogParser, lines: &[&str]) {
    let mut evs = Vec::new();
    for line in lines {
        p.handle_line_into(line, &mut evs);
    }
    t.feed_power_events(&evs, false, true);
}

fn minion(
    id: &str,
    dbf: i64,
    cost: i64,
    atk: i64,
    hp: i64,
    races: &[&str],
    mechs: &[&str],
) -> CardData {
    let mut c = card(id, dbf, "MINION");
    c.cost = cost;
    c.attack = Some(atk);
    c.health = Some(hp);
    c.races = (!races.is_empty()).then(|| races.iter().map(|s| (*s).to_owned()).collect());
    c.mechanics = (!mechs.is_empty()).then(|| mechs.iter().map(|s| (*s).to_owned()).collect());
    c
}

fn spell(id: &str, dbf: i64, cost: i64, school: Option<&str>, mechs: &[&str]) -> CardData {
    let mut c = card(id, dbf, "SPELL");
    c.cost = cost;
    c.spell_school = school.map(str::to_owned);
    c.mechanics = (!mechs.is_empty()).then(|| mechs.iter().map(|s| (*s).to_owned()).collect());
    c
}

// -----------------------------------------------------------------------------
// R13-D1-01: ThirstyDrifter 1-mana & 2-mana independent cancel channels
// -----------------------------------------------------------------------------
#[test]
fn r13_d1_01_thirsty_drifter_independent_one_and_two_mana_cancels() {
    let cards = vec![
        minion("M_1", 91001, 1, 1, 1, &[], &[]),
        minion("M_2", 91002, 2, 2, 2, &[], &[]),
        minion("WW_387", 91003, 6, 4, 6, &[], &["TAUNT"]),
    ];

    // 1. 1-then-2 published cancel: rolls back ONLY 2-mana; repeated CANT_PLAY stays inert.
    {
        let (mut t, mut p) = started_tracker(cards.clone());
        feed_script(
            &mut t,
            &mut p,
            "+20 M_1\n:p=1\n:t=MINION\n:z=HAND\n\
             +21 M_2\n:p=1\n:t=MINION\n:z=HAND\n\
             +22 WW_387\n:p=1\n:t=MINION\n:z=HAND\n\
             @1 STEP=MAIN_ACTION\n@1 TURN=5\n@2 NUM_RESOURCES_SPENT_THIS_GAME=0\n\
             >PLAY 20 0\n@2 NUM_RESOURCES_SPENT_THIS_GAME=1\n@20 z=PLAY\n.\n\
             >PLAY 21 0\n@2 NUM_RESOURCES_SPENT_THIS_GAME=3\n@21 z=PLAY\n.",
        );
        assert_eq!(t.cs.history.one_mana.mine, 1);
        assert_eq!(t.cs.history.two_mana.mine, 1);
        feed_script(
            &mut t,
            &mut p,
            "@2 CANT_PLAY=1\n@2 CANT_PLAY=0\n@2 CANT_PLAY=1",
        );
        assert_eq!(
            t.cs.history.two_mana.mine, 0,
            "newer 2-mana play must roll back"
        );
        assert_eq!(
            t.cs.history.one_mana.mine, 1,
            "older 1-mana play must NOT double-decrement on single or repeated CANT_PLAY"
        );
    }

    // 2. 2-then-1 published cancel: rolls back ONLY 1-mana; repeated CANT_PLAY stays inert.
    {
        let (mut t, mut p) = started_tracker(cards.clone());
        feed_script(
            &mut t,
            &mut p,
            "+20 M_2\n:p=1\n:t=MINION\n:z=HAND\n\
             +21 M_1\n:p=1\n:t=MINION\n:z=HAND\n\
             @1 STEP=MAIN_ACTION\n@1 TURN=5\n@2 NUM_RESOURCES_SPENT_THIS_GAME=0\n\
             >PLAY 20 0\n@2 NUM_RESOURCES_SPENT_THIS_GAME=2\n@20 z=PLAY\n.\n\
             >PLAY 21 0\n@2 NUM_RESOURCES_SPENT_THIS_GAME=3\n@21 z=PLAY\n.",
        );
        assert_eq!(t.cs.history.two_mana.mine, 1);
        assert_eq!(t.cs.history.one_mana.mine, 1);
        feed_script(
            &mut t,
            &mut p,
            "@2 CANT_PLAY=1\n@2 CANT_PLAY=0\n@2 CANT_PLAY=1",
        );
        assert_eq!(
            t.cs.history.one_mana.mine, 0,
            "newer 1-mana play must roll back"
        );
        assert_eq!(
            t.cs.history.two_mana.mine, 1,
            "older 2-mana play must NOT roll back on newer 1-mana cancel or repeat"
        );
    }

    // 3. Pending 1-mana cancel after published 2-mana, and pending 2-mana cancel after published 1-mana.
    for one_second in [true, false] {
        let (mut t, mut p) = started_tracker(cards.clone());
        feed_script(
            &mut t,
            &mut p,
            "+20 M_2\n:p=1\n:t=MINION\n:z=HAND\n\
             +21 M_1\n:p=1\n:t=MINION\n:z=HAND\n\
             @1 STEP=MAIN_ACTION\n@1 TURN=5\n@2 NUM_RESOURCES_SPENT_THIS_GAME=0",
        );
        if one_second {
            feed_script(
                &mut t,
                &mut p,
                ">PLAY 20 0\n@2 NUM_RESOURCES_SPENT_THIS_GAME=2\n@20 z=PLAY\n.",
            );
            let evs = scenario::lines(
                &mut p,
                ">PLAY 21 0\n@2 NUM_RESOURCES_SPENT_THIS_GAME=3\n@21 z=PLAY\n@2 CANT_PLAY=1\n.",
            );
            assert!(evs.iter().any(|e| matches!(
                e,
                PowerEvent::EntityTag {
                    entity_id: 2,
                    pending_one_mana_cancelled: true,
                    pending_two_mana_cancelled: false,
                    ..
                }
            )));
            t.feed_power_events(&evs, false, true);
            assert_eq!(t.cs.history.one_mana.mine, 0);
            assert_eq!(t.cs.history.two_mana.mine, 1);
        } else {
            feed_script(
                &mut t,
                &mut p,
                ">PLAY 21 0\n@2 NUM_RESOURCES_SPENT_THIS_GAME=1\n@21 z=PLAY\n.",
            );
            let evs = scenario::lines(
                &mut p,
                ">PLAY 20 0\n@2 NUM_RESOURCES_SPENT_THIS_GAME=3\n@20 z=PLAY\n@2 CANT_PLAY=1\n.",
            );
            assert!(evs.iter().any(|e| matches!(
                e,
                PowerEvent::EntityTag {
                    entity_id: 2,
                    pending_one_mana_cancelled: false,
                    pending_two_mana_cancelled: true,
                    ..
                }
            )));
            t.feed_power_events(&evs, false, true);
            assert_eq!(t.cs.history.two_mana.mine, 0);
            assert_eq!(t.cs.history.one_mana.mine, 1);
        }
    }
}

// -----------------------------------------------------------------------------
// R13-D1-02: set_mana_spent before seal + opp SHOW_ENTITY CARD_ALTERNATE_COST=1
// -----------------------------------------------------------------------------
#[test]
fn r13_d1_02_set_mana_spent_before_seal_and_opp_show_entity_alternate_cost() {
    let cards = vec![
        spell("HOLY_5", 91020, 5, Some("HOLY"), &[]),
        spell("FIRE_4", 91021, 2, Some("FIRE"), &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    feed_script(
        &mut t,
        &mut p,
        "+20 FIRE_4\n:p=1\n:t=SPELL\n:z=HAND\n\
         +30\n:p=2\n:z=HAND\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=5\n@2 NUM_RESOURCES_SPENT_THIS_GAME=0",
    );

    // 1. Play FIRE_4 (printed cost 2, actually spends 4 mana via NUM_RESOURCES_SPENT_THIS_GAME):
    //    set_mana_spent(4) must run BEFORE seal so spell_mana records actual spent 4 (not 2).
    let evs = scenario::lines(
        &mut p,
        ">PLAY 20 0\n@2 NUM_RESOURCES_SPENT_THIS_GAME=4\n@20 z=PLAY\n@20 z=GRAVEYARD\n.",
    );
    t.feed_power_events(&evs, false, true);
    assert_eq!(
        t.cs.history.spell_mana.mine, 4,
        "set_mana_spent must run before seal so actual spent mana (4) is recorded on pending spell"
    );

    // 2. Opponent plays hidden spell revealed in PLAY with CARD_ALTERNATE_COST=1 (paid health/corpses).
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=PLAY Entity=30 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     SHOW_ENTITY - Updating Entity=30 CardID=HOLY_5",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -         tag=CONTROLLER value=2",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -         tag=CARDTYPE value=SPELL",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -         tag=ZONE value=PLAY",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -         tag=COST value=5",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -         tag=CARD_ALTERNATE_COST value=1",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=30 tag=ZONE value=GRAVEYARD",
            "D 12:00:01.0000000 GameState.DebugPrintPower() - BLOCK_END",
        ],
    );
    assert_eq!(
        t.cs.history.spell_mana.opp, 0,
        "opponent SHOW_ENTITY CARD_ALTERNATE_COST=1 must record 0 spell_mana"
    );
    assert_eq!(
        t.cs.history.holy_spell_mana.opp, 0,
        "opponent SHOW_ENTITY CARD_ALTERNATE_COST=1 must record 0 holy_spell_mana"
    );
}

// -----------------------------------------------------------------------------
// R13-D1-03: Bashana opp hidden treants, full-hand burn -> 0, double Bashana
// -----------------------------------------------------------------------------
#[test]
fn r13_d1_03_bashana_opp_hidden_treants_full_hand_burn_and_double_bashana() {
    let cards = vec![
        minion("MEND_046", 91030, 4, 3, 4, &[], &["BATTLECRY"]),
        minion("MEND_046t", 91031, 3, 2, 2, &[], &[]),
        spell("SP_4", 91032, 4, None, &[]),
        spell("SP_5", 91033, 5, None, &[]),
    ];

    // 1. Full-hand burn (0 treants enter hand): must settle to (Some(0), false), never stuck at 12.
    {
        let (mut t, mut p) = started_tracker(cards.clone());
        feed_script(
            &mut t,
            &mut p,
            "+20 MEND_046\n:p=1\n:t=MINION\n:z=HAND\n@1 STEP=MAIN_ACTION\n@1 TURN=5\n\
             >PLAY 20 0\n@20 z=PLAY\n.",
        );
        let slot = t
            .extra_counters()
            .slots
            .get(&SpecialCounterId::Bashana)
            .map(|s| (s.mine.value, s.mine.synergy));
        assert_eq!(
            slot,
            Some((Some(0), false)),
            "full-hand burn of all 3 Bashana treants must settle to 0, not 12"
        );
    }

    // 2. Opponent plays Bashana -> hidden treant entities (card_id="") enter opp hand -> spell deducts -> all leave -> 0.
    {
        let (mut t, mut p) = started_tracker(cards.clone());
        feed_script(
            &mut t,
            &mut p,
            "+20 MEND_046\n:p=2\n:t=MINION\n:z=HAND\n\
             @1 STEP=MAIN_ACTION\n@1 TURN=5\n\
             >PLAY 20 0\n@20 z=PLAY\n\
             +30\n:p=2\n:z=HAND\n:CREATOR=20\n\
             +31\n:p=2\n:z=HAND\n:CREATOR=20\n.",
        );
        let opp_slot = |t: &Tracker| {
            t.extra_counters()
                .slots
                .get(&SpecialCounterId::Bashana)
                .map(|s| (s.opp.value, s.opp.synergy))
        };
        assert_eq!(opp_slot(&t), Some((Some(12), true)));
        // Opp casts a 4-mana spell generated by Bashana's treant -> deducts 4 mana -> 8 remaining.
        feed_script(
            &mut t,
            &mut p,
            "+21 SP_4\n:p=2\n:t=SPELL\n:z=HAND\n:CREATOR=30\n>PLAY 21 0\n@21 z=PLAY\n@21 z=GRAVEYARD\n.",
        );
        assert_eq!(opp_slot(&t), Some((Some(8), true)));
        // Both hidden treant entities leave opp hand -> batch exhausted -> (Some(0), false).
        feed_script(&mut t, &mut p, "@30 z=PLAY\n@31 z=GRAVEYARD");
        assert_eq!(opp_slot(&t), Some((Some(0), false)));
    }

    // 3. Double Bashana: 1st batch discounted to 7, 2nd batch starts at 12; when 1st treant leaves, 2nd keeps 12.
    {
        let (mut t, mut p) = started_tracker(cards);
        feed_script(
            &mut t,
            &mut p,
            "+20 MEND_046\n:p=1\n:t=MINION\n:z=HAND\n\
             +21 MEND_046\n:p=1\n:t=MINION\n:z=HAND\n\
             @1 STEP=MAIN_ACTION\n@1 TURN=7\n\
             >PLAY 20 0\n@20 z=PLAY\n+30 MEND_046t\n:p=1\n:t=MINION\n:z=HAND\n:CREATOR=20\n.\n\
             +22 SP_5\n:p=1\n:t=SPELL\n:z=HAND\n:CREATOR=30\n>PLAY 22 0\n@22 z=PLAY\n@22 z=GRAVEYARD\n.\n\
             >PLAY 21 0\n@21 z=PLAY\n+31 MEND_046t\n:p=1\n:t=MINION\n:z=HAND\n:CREATOR=21\n.",
        );
        let mine_slot = |t: &Tracker| {
            t.extra_counters()
                .slots
                .get(&SpecialCounterId::Bashana)
                .map(|s| (s.mine.value, s.mine.synergy))
        };
        // Latest active batch (2nd Bashana, id=21) shows 12; when its treant 31 leaves,
        // falls back to 1st Bashana (id=20) which still has 12 - 5 = 7 remaining!
        assert_eq!(mine_slot(&t), Some((Some(12), true)));
        feed_script(&mut t, &mut p, ">PLAY 31 0\n@31 z=PLAY\n.");
        assert_eq!(mine_slot(&t), Some((Some(7), true)));
        feed_script(&mut t, &mut p, ">PLAY 30 0\n@30 z=PLAY\n.");
        assert_eq!(mine_slot(&t), Some((Some(0), false)));
    }
}

// -----------------------------------------------------------------------------
// R13-D1-04: Leyline preview discounts ARCANOMICON_LEYLINES without LEYLINE mechanic
// -----------------------------------------------------------------------------
#[test]
fn r13_d1_04_leyline_preview_discounts_arcanomicon_leylines() {
    let cards = vec![
        spell("MEND_500", 91040, 5, Some("ARCANE"), &[]),
        spell("MEND_502", 91041, 4, Some("FROST"), &[]),
        spell("MEND_504", 91042, 6, Some("FIRE"), &[]),
        card("MEND_501t2e", 91043, "ENCHANTMENT"),
    ];
    let (mut t, mut p) = started_tracker(cards);
    feed_script(
        &mut t,
        &mut p,
        "+20 MEND_501t2e\n:p=1\n:t=ENCHANTMENT\n:z=PLAY\n:ATTACHED=2\n\
         +21 MEND_501t2e\n:p=1\n:t=ENCHANTMENT\n:z=PLAY\n:ATTACHED=2\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=5",
    );
    let q = CardQueryContext {
        side: MatchSide::Me,
        entity_id: None,
        match_started_at: t.match_started_at().unwrap(),
    };
    let preview = t
        .counter_preview(SpecialCounterId::Leyline, &q)
        .expect("Leyline preview");
    let pool = preview.dynamic.expect("Leyline dynamic pool");
    let m504 = pool
        .cards
        .iter()
        .find(|c| c.card_id == "MEND_504")
        .expect("MEND_504 in Leyline preview");
    assert_eq!(
        m504.cost, 4,
        "2 leylines played must discount MEND_504 from 6 to 4"
    );
    assert_eq!(m504.generation_discount, Some(-2));
}

// -----------------------------------------------------------------------------
// R13-D1-05: LocationsUsed & NotInDeck discounted payoffs + windfury atk + VoidSoul guard
// -----------------------------------------------------------------------------
#[test]
fn r13_d1_05_locations_not_in_deck_payoffs_windfury_atk_and_void_soul_guard() {
    let mut loc = card("LOC_1", 91050, "LOCATION");
    loc.cost = 3;
    let mut vac439 = minion("VAC_439", 91051, 8, 8, 8, &[], &[]);
    vac439.name = "海滨巨人".into();
    let mut wpn = card("WPN_3_1", 91052, "WEAPON");
    wpn.attack = Some(3);
    wpn.durability = Some(1);
    let cards = vec![
        loc,
        vac439,
        wpn,
        minion("WF_M", 91053, 4, 4, 4, &[], &["WINDFURY"]),
        minion("MWF_M", 91054, 6, 3, 5, &[], &["MEGA_WINDFURY"]),
        minion("EX_M", 91055, 2, 2, 2, &[], &[]),
        minion("JAIL_732", 91056, 3, 3, 3, &[], &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    feed_script(
        &mut t,
        &mut p,
        "+20 LOC_1\n:p=1\n:t=LOCATION\n:z=PLAY\n\
         +21 WF_M\n:p=1\n:t=MINION\n:z=PLAY\n:ATK=4\n:WINDFURY=1\n\
         +22 MWF_M\n:p=1\n:t=MINION\n:z=PLAY\n:ATK=3\n:MEGA_WINDFURY=1\n\
         +23 EX_M\n:p=1\n:t=MINION\n:z=PLAY\n:ATK=2\n\
         +24 WPN_3_1\n:p=1\n:t=WEAPON\n:z=PLAY\n:ATK=3\n:DURABILITY=1\n\
         @4 WINDFURY=1\n@4 ATK=3\n\
         +25 JAIL_732\n:p=1\n:t=MINION\n:z=PLAY\n\
         +26 JAIL_732\n:p=1\n:t=MINION\n:z=PLAY\n:COUNTER=1\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=6\n@2 CURRENT_PLAYER=1\n\
         @23 EXTRA_ATTACKS_THIS_TURN=1",
    );

    // 1. LocationsUsed (2 uses) -> VAC_439 payoff discounted by -4 (8 -> 4) in outcome_groups.
    feed_script(
        &mut t,
        &mut p,
        ">POWER 20 0\n@20 LOCATION_ACTION_COOLDOWN=1\n.\n\
         @20 LOCATION_ACTION_COOLDOWN=0\n\
         >POWER 20 0\n@20 LOCATION_ACTION_COOLDOWN=1\n.",
    );
    let q = CardQueryContext {
        side: MatchSide::Me,
        entity_id: None,
        match_started_at: t.match_started_at().unwrap(),
    };
    let loc_prev = t
        .counter_preview(SpecialCounterId::LocationsUsed, &q)
        .expect("LocationsUsed preview");
    let giant = loc_prev
        .outcome_groups
        .iter()
        .flat_map(|g| g.cards.iter())
        .find(|c| c.card_id == "VAC_439")
        .expect("VAC_439 in LocationsUsed outcome_groups");
    assert_eq!(giant.cost, 4, "2 location uses must discount VAC_439 by 4");
    assert_eq!(giant.generation_discount, Some(-4));

    // 2. effective_board_atk: WF_M (4*2=8) + MWF_M (3*4=12) + EX_M (2*2=4) + Hero(3*1=3, capped by 1-dur weapon) = 27.
    let cvm = t.counters_vm().expect("counters vm");
    assert_eq!(
        cvm.my_board_atk, 27,
        "windfury(8) + mega-windfury(12) + extra-attack(4) + 1-durability weapon hero(3) == 27"
    );

    // 3. VoidSoul (JAIL_732) countered / GAME_RESET guard + normal un-countered trigger!
    feed_script(&mut t, &mut p, ">GAME_RESET 25 0\n>POWER 25 0\n.\n.");
    assert_eq!(
        t.cs.history.void_soul_triggers.mine, 0,
        "JAIL_732 POWER block inside GAME_RESET must not increment void_soul_triggers"
    );
    feed_script(&mut t, &mut p, ">POWER 26 0\n.");
    assert_eq!(
        t.cs.history.void_soul_triggers.mine, 0,
        "Countered JAIL_732 POWER block must not increment void_soul_triggers"
    );
    feed_script(&mut t, &mut p, ">POWER 25 0\n.");
    assert_eq!(
        t.cs.history.void_soul_triggers.mine, 1,
        "Un-countered JAIL_732 POWER block must increment void_soul_triggers to 1"
    );
}

// -----------------------------------------------------------------------------
// R13-D2-02: Assembled half-1 vs half-2 SPELLPOWER & KINDRED carrier race
// -----------------------------------------------------------------------------
#[test]
fn r13_d2_02_assembled_half1_spellpower_and_kindred_use_carrier_races() {
    let cata483 = minion("CATA_483", 132_483, 3, 2, 3, &[], &["SPELLPOWER"]);
    let dino138 = minion(
        "DINO_138",
        118_138,
        3,
        3,
        3,
        &["DEMON", "BEAST"],
        &["KINDRED"],
    );
    let murloc_carrier = minion("CARRIER_MURLOC", 91060, 4, 4, 4, &["MURLOC"], &[]);
    let plain_half = minion("PLAIN_HALF", 91061, 2, 2, 2, &[], &[]);
    let dmg_spell = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
    let ally_murloc = minion("ALLY_MURLOC", 91063, 1, 1, 1, &["MURLOC"], &[]);
    let ally_demon = minion("ALLY_DEMON", 91064, 1, 1, 1, &["DEMON"], &[]);

    let mut all_cards = vec![card("HERO_08", 637, "HERO"), card("HERO_09", 813, "HERO")];
    all_cards[0].card_class = Some("MAGE".into());
    all_cards[1].card_class = Some("PRIEST".into());
    all_cards.extend([
        cata483,
        dino138,
        murloc_carrier,
        plain_half,
        dmg_spell,
        ally_murloc,
        ally_demon,
    ]);
    let mut db = MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        gen_pool: true,
        ..MapCardsDb::from_cards(all_cards)
    };
    db.highlight_tags
        .insert("CS2_029".into(), vec!["DEAL_DAMAGE".into()]);
    let mut t = Tracker::new(Box::new(db))
        .with_rules(Box::new(rules()))
        .with_now(Box::new(|| 36_000_000));
    let mut p = PowerLogParser::new();
    t.feed_power_events(&ranked_header(&mut p), false, true);
    feed_script(
        &mut t,
        &mut p,
        "+4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
         +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5",
    );
    feed_script(
        &mut t,
        &mut p,
        "+10 CARRIER_MURLOC\n:p=1\n:t=MINION\n:z=HAND\n:CRAFTABLE_FIRST_HALF_DBID=132483\n:CRAFTABLE_SECOND_HALF_DBID=91061\n\
         +11 CARRIER_MURLOC\n:p=1\n:t=MINION\n:z=HAND\n:CRAFTABLE_FIRST_HALF_DBID=91061\n:CRAFTABLE_SECOND_HALF_DBID=132483\n\
         +12 CARRIER_MURLOC\n:p=1\n:t=MINION\n:z=HAND\n:CRAFTABLE_FIRST_HALF_DBID=118138\n:CRAFTABLE_SECOND_HALF_DBID=91061\n\
         +13 CARRIER_MURLOC\n:p=1\n:t=MINION\n:z=HAND\n:CRAFTABLE_FIRST_HALF_DBID=91061\n:CRAFTABLE_SECOND_HALF_DBID=118138\n\
         +20 CS2_029\n:p=1\n:t=SPELL\n:z=HAND\n\
         +21 ALLY_MURLOC\n:p=1\n:t=MINION\n:z=HAND\n\
         +22 ALLY_DEMON\n:p=1\n:t=MINION\n:z=HAND\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=4\n@2 CURRENT_PLAYER=1",
    );
    let ms = t.match_started_at().unwrap();
    let hl_ids = |eid: i64| -> Vec<String> {
        let q = CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(eid),
            match_started_at: ms,
        };
        t.card_related_context("CARRIER_MURLOC", Some(&q))
            .highlight
            .map(|h| h.cards.into_iter().map(|c| c.card_id).collect())
            .unwrap_or_default()
    };

    assert!(
        hl_ids(10).contains(&"CS2_029".to_owned()),
        "half-1 CATA_483 (SPELLPOWER) must highlight DEAL_DAMAGE spells"
    );
    assert!(
        !hl_ids(11).contains(&"CS2_029".to_owned()),
        "half-2 CATA_483 must NOT highlight DEAL_DAMAGE spells"
    );
    let kindred_h1 = hl_ids(12);
    assert!(
        kindred_h1.contains(&"ALLY_MURLOC".to_owned()),
        "half-1 DINO_138 on Murloc carrier must highlight carrier race (MURLOC): {kindred_h1:?}"
    );
    assert!(
        !kindred_h1.contains(&"ALLY_DEMON".to_owned()),
        "half-1 DINO_138 on Murloc carrier must NOT highlight DINO_138 native DEMON race: {kindred_h1:?}"
    );
    assert!(
        hl_ids(13).is_empty(),
        "half-2 DINO_138 must NOT trigger KINDRED highlight"
    );
}

// -----------------------------------------------------------------------------
// R13-D3-01 (P0 x3): Start-of-Game conceal + global aura, HIDE_ENTITY cleanup, local_pid==0 guard
// -----------------------------------------------------------------------------
#[test]
fn r13_d3_01_p0_start_of_game_keyword_and_hide_entity_zero_leaks() {
    let mut jail504 = minion("JAIL_504", 91070, 5, 6, 7, &[], &["TAUNT"]);
    jail504.name = "开局光环卡".into();
    let mut revealed_card = minion("REV_M", 91071, 4, 5, 6, &[], &["TAUNT"]);
    revealed_card.name = "临时揭示牌".into();
    let (mut t, mut p) = started_tracker(vec![jail504, revealed_card]);

    // P0-A: Opponent Start-of-Game trigger in hand with SHOW_ENTITY -> conceal hand face/stats, keep global aura!
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=40 CardID=",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:00.1000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN",
            "D 12:00:00.2000000 GameState.DebugPrintPower() - BLOCK_START BlockType=TRIGGER Entity=[entityName=JAIL_504 id=40 zone=HAND zonePos=1 cardId=JAIL_504 player=2] EffectCardId= EffectIndex=0 Target=0 SubOption=-1 TriggerKeyword=START_OF_GAME_KEYWORD",
            "D 12:00:00.2000000 GameState.DebugPrintPower() -     SHOW_ENTITY - Updating Entity=40 CardID=JAIL_504",
            "D 12:00:00.2000000 GameState.DebugPrintPower() -         tag=CONTROLLER value=2",
            "D 12:00:00.2000000 GameState.DebugPrintPower() -         tag=ZONE value=HAND",
            "D 12:00:00.2000000 GameState.DebugPrintPower() -         tag=ATK value=6",
            "D 12:00:00.2000000 GameState.DebugPrintPower() -         tag=HEALTH value=7",
            "D 12:00:00.2000000 GameState.DebugPrintPower() -         tag=TAUNT value=1",
            "D 12:00:00.2000000 GameState.DebugPrintPower() - BLOCK_END",
            "D 12:00:00.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    let opp = t.opp_vm();
    let slot40 = opp
        .hand
        .iter()
        .find(|c| c.entity_id == 40)
        .expect("40 in opp hand");
    assert_eq!(
        slot40.card_id, None,
        "Start-of-Game hand trigger must NOT leak card_id into opp hand slot 40: {slot40:?}"
    );
    assert_ne!(slot40.known, Some(true));
    assert!(
        !t.cs.hand_attack.contains_key(&40)
            && !t.cs.hand_health.contains_key(&40)
            && !t.cs.entity_keywords.contains_key(&40),
        "Start-of-Game concealed hand slot must NOT leak ATK/HEALTH/keywords"
    );
    let effects = t.effects_vm().expect("effects vm");
    assert!(
        effects.opp.iter().any(|e| e.card_id == "JAIL_504"),
        "Start-of-Game global aura JAIL_504 must still appear in opponent effects_vm(): {:?}",
        effects.opp
    );

    // P0-B: HIDE_ENTITY on revealed opp hand card 41 clears REVEALED, cost, stats, keywords, immolate.
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=41 CardID=REV_M",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=REVEALED value=1",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=COST value=2",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ATK value=5",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=HEALTH value=6",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=TAUNT value=1",
            "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=41 tag=2505 value=1",
            "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=41 tag=2600 value=2",
            "D 12:00:02.0000000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=41 tag=ZONE value=HAND",
        ],
    );
    let slot41 = t
        .opp_vm()
        .hand
        .into_iter()
        .find(|c| c.entity_id == 41)
        .expect("41 still in opp hand");
    assert_eq!(slot41.card_id, None, "HIDE_ENTITY must clear card_id");
    assert_eq!(
        slot41.immolate_turns, None,
        "HIDE_ENTITY must clear immolate"
    );
    assert!(
        !t.cs.entity_cost.contains_key(&41),
        "HIDE_ENTITY must clear entity_cost"
    );
    assert!(
        !t.cs.hand_attack.contains_key(&41),
        "HIDE_ENTITY must clear hand_attack"
    );
    assert!(
        !t.cs.hand_health.contains_key(&41),
        "HIDE_ENTITY must clear hand_health"
    );
    assert!(
        !t.cs.entity_keywords.contains_key(&41),
        "HIDE_ENTITY must clear entity_keywords"
    );

    // P0-C: Before local_player_id resolves (== 0), HIDE_ENTITY must NOT conceal local hand cards.
    let mut p2 = PowerLogParser::new();
    let mut evs = Vec::new();
    for line in [
        "D 12:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME",
        "D 12:00:00.0000000 GameState.DebugPrintPower() - GameEntity EntityID=1",
        "D 12:00:00.0000000 GameState.DebugPrintPower() - Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=1]",
        "D 12:00:00.0000000 GameState.DebugPrintPower() - Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=2]",
        "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=50 CardID=REV_M",
        "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
        "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
        "D 12:00:00.2000000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=50 tag=ZONE value=HAND",
        "D 12:00:00.3000000 GameState.DebugPrintGame() - PlayerID=1, PlayerName=Alice#111",
        "D 12:00:00.3000000 GameState.DebugPrintGame() - PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER",
        "D 12:00:00.4000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=50 tag=ZONE value=PLAY",
    ] {
        p2.handle_line_into(line, &mut evs);
    }
    assert!(
        evs.iter().any(|e| matches!(
            e,
            PowerEvent::Zone {
                entity_id: 50,
                to,
                card_id,
                ..
            } if to == "PLAY" && card_id == "REV_M"
        )),
        "HIDE_ENTITY while local_player_id==0 must NOT permanently blank our own card face"
    );
}

// -----------------------------------------------------------------------------
// R13-D3-02 (P0 x3): hidden deck steal, opp Lavagorger dredge, opp Sphere of Sapience
// -----------------------------------------------------------------------------
#[test]
fn r13_d3_02_p0_hidden_deck_steal_lavagorger_and_sphere_zero_leaks() {
    let cards = vec![
        spell("MY_DECK_SECRET", 91080, 3, None, &[]),
        minion("TID_714", 91081, 4, 2, 5, &[], &["TAUNT"]),
        card("SCH_259", 91082, "WEAPON"),
        spell("OPP_HIDDEN_CARD", 91083, 4, None, &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);

    // 1. Stealing a hidden_in_deck card from our own deck (controller 1 -> 2, DECK -> HAND) must NOT leak face.
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=MY_DECK_SECRET",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:01.1000000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=20 tag=ZONE value=DECK",
            "D 12:00:01.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=20 tag=CONTROLLER value=2",
            "D 12:00:01.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=20 tag=ZONE value=HAND",
        ],
    );
    let slot20 = t
        .opp_vm()
        .hand
        .into_iter()
        .find(|c| c.entity_id == 20)
        .expect("20 stolen into opp hand");
    assert_eq!(
        slot20.card_id, None,
        "hidden_in_deck card stolen from our deck into opp hand must NOT leak card_id: {slot20:?}"
    );

    // 2. Opp Igneous Lavagorger (TID_714) dredging a hidden deck entity must NOT leak cached card_id or cached COST.
    let mut evs = Vec::new();
    for line in [
        "D 12:00:02.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=30 CardID=OPP_HIDDEN_CARD",
        "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
        "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
        "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=COST value=9",
        "D 12:00:02.1000000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=30 tag=ZONE value=DECK",
        "D 12:00:02.2000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=31 CardID=TID_714",
        "D 12:00:02.2000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
        "D 12:00:02.2000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
        "D 12:00:02.3000000 GameState.DebugPrintPower() - BLOCK_START BlockType=POWER Entity=31 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
        "D 12:00:02.3100000 GameState.DebugPrintPower() -     FULL_ENTITY - Creating ID=34 CardID=",
        "D 12:00:02.3100000 GameState.DebugPrintPower() -         tag=CONTROLLER value=2",
        "D 12:00:02.3100000 GameState.DebugPrintPower() -         tag=ZONE value=SETASIDE",
        "D 12:00:02.3100000 GameState.DebugPrintPower() -         tag=COPIED_FROM_ENTITY_ID value=30",
        "D 12:00:02.3100000 GameState.DebugPrintPower() -         tag=COST value=9",
        "D 12:00:02.3150000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        "D 12:00:02.3200000 GameState.DebugPrintEntityChoices() - id=7 Player=UNKNOWN HUMAN PLAYER TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1",
        "D 12:00:02.3200000 GameState.DebugPrintEntityChoices() -   Source=31",
        "D 12:00:02.3200000 GameState.DebugPrintEntityChoices() -   Entities[0]=34",
        "D 12:00:02.3300000 GameState.DebugPrintEntitiesChosen() - id=7 Player=UNKNOWN HUMAN PLAYER EntitiesCount=1",
        "D 12:00:02.3300000 GameState.DebugPrintEntitiesChosen() -   Entities[0]=34",
        "D 12:00:02.3400000 GameState.DebugPrintPower() -     META_DATA - Meta=HISTORY_TARGET Data=0 InfoCount=1",
        "D 12:00:02.3400000 GameState.DebugPrintPower() -         Info[0] = 30",
        "D 12:00:02.3500000 GameState.DebugPrintPower() - BLOCK_END",
    ] {
        p.handle_line_into(line, &mut evs);
    }
    assert!(
        evs.iter().any(|e| matches!(
            e,
            PowerEvent::DeckEdge {
                entity_id: 30,
                card_id,
                observed_cost: None,
                dredged: true,
                ..
            } if card_id.is_empty()
        )),
        "opp Lavagorger (TID_714) must emit DeckEdge with empty card_id and observed_cost=None (no leak): {evs:?}"
    );

    // 3. Opp Sphere of Sapience (SCH_259) inspecting a hidden deck entity must NOT leak cached card_id.
    let mut sphere_evs = Vec::new();
    for line in [
        "D 12:00:03.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=32 CardID=SCH_259",
        "D 12:00:03.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
        "D 12:00:03.0000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
        "D 12:00:03.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=TRIGGER Entity=32 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
        "D 12:00:03.0500000 GameState.DebugPrintPower() -     FULL_ENTITY - Creating ID=35 CardID=",
        "D 12:00:03.0500000 GameState.DebugPrintPower() -         tag=CONTROLLER value=2",
        "D 12:00:03.0500000 GameState.DebugPrintPower() -         tag=ZONE value=SETASIDE",
        "D 12:00:03.0500000 GameState.DebugPrintPower() -         tag=CREATOR value=32",
        "D 12:00:03.0500000 GameState.DebugPrintPower() -         tag=LINKED_ENTITY value=30",
        "D 12:00:03.0500000 GameState.DebugPrintPower() -         tag=COPIED_FROM_ENTITY_ID value=30",
        "D 12:00:03.0600000 GameState.DebugPrintPower() -     FULL_ENTITY - Creating ID=36 CardID=SCH_259t",
        "D 12:00:03.0600000 GameState.DebugPrintPower() -         tag=CONTROLLER value=2",
        "D 12:00:03.0600000 GameState.DebugPrintPower() -         tag=ZONE value=SETASIDE",
        "D 12:00:03.0600000 GameState.DebugPrintPower() -         tag=CREATOR value=32",
        "D 12:00:03.0900000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        "D 12:00:03.1000000 GameState.DebugPrintEntityChoices() - id=9 Player=UNKNOWN HUMAN PLAYER TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1",
        "D 12:00:03.1000000 GameState.DebugPrintEntityChoices() -   Source=[entityName=Sphere of Sapience id=32 zone=PLAY zonePos=0 cardId=SCH_259 player=2]",
        "D 12:00:03.1000000 GameState.DebugPrintEntityChoices() -   Entities[0]=[entityName=UNKNOWN ENTITY [cardType=INVALID] id=35 zone=SETASIDE zonePos=0 cardId= player=2]",
        "D 12:00:03.1000000 GameState.DebugPrintEntityChoices() -   Entities[1]=[entityName=New Fate id=36 zone=SETASIDE zonePos=0 cardId=SCH_259t player=2]",
        "D 12:00:03.2000000 GameState.DebugPrintEntitiesChosen() - id=9 Player=UNKNOWN HUMAN PLAYER EntitiesCount=1",
        "D 12:00:03.2000000 GameState.DebugPrintEntitiesChosen() -   Entities[0]=36",
        "D 12:00:03.2500000 GameState.DebugPrintPower() -     SHOW_ENTITY - Updating Entity=36 CardID=SCH_259t",
        "D 12:00:03.2500000 GameState.DebugPrintPower() -         tag=CONTROLLER value=2",
        "D 12:00:03.2500000 GameState.DebugPrintPower() -         tag=ZONE value=SETASIDE",
        "D 12:00:03.2500000 GameState.DebugPrintPower() -         tag=CREATOR value=32",
        "D 12:00:03.3000000 GameState.DebugPrintPower() - BLOCK_END",
    ] {
        p.handle_line_into(line, &mut sphere_evs);
    }
    assert!(
        sphere_evs.iter().any(|e| matches!(
            e,
            PowerEvent::DeckTopToBottom {
                controller: 2,
                entity_id: Some(30),
                card_id,
            } if card_id.is_empty()
        )),
        "opp Sphere of Sapience must hit resolve_sphere_choice and emit DeckTopToBottom with empty card_id: {sphere_evs:?}"
    );
}

// -----------------------------------------------------------------------------
// R13-D3-03: Rewind 32-slot cap + same-entity Play checkpoint not overwritten by Trigger
// -----------------------------------------------------------------------------
#[test]
fn r13_d3_03_rewind_cap_32_and_same_entity_play_checkpoint_preserved() {
    let cards = vec![
        minion("REW_M", 91090, 1, 1, 1, &[], &[]),
        minion("TEMP_TK", 91091, 1, 1, 1, &[], &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    feed_script(
        &mut t,
        &mut p,
        "@1 STEP=MAIN_ACTION\n@1 TURN=5\n@2 CURRENT_PLAYER=1",
    );

    // 1. Push 35 distinct root PLAY actions: oldest 3 evicted, newest 32 retained in sync.
    for i in 0..35 {
        let eid = 100 + i;
        feed_script(
            &mut t,
            &mut p,
            &format!("+{eid} REW_M\n:p=1\n:t=MINION\n:z=HAND\n>PLAY {eid} 0\n@{eid} z=PLAY\n."),
        );
    }
    // Evicted entity 100 cannot rewind; entity 103 (32nd from end) CAN rewind!
    let ev_old = scenario::lines(&mut p, ">GAME_RESET 100 0\n.");
    t.feed_power_events(&ev_old, false, true);
    assert_eq!(
        t.cs.minions_in_play.len(),
        35,
        "evicted slot 100 must not rewind"
    );

    let ev_kept = scenario::lines(&mut p, ">GAME_RESET 103 0\n.");
    t.feed_power_events(&ev_kept, false, true);
    assert_eq!(
        t.cs.minions_in_play.len(),
        3,
        "entity 103 (within 32-slot cap) must rewind cleanly back to 3 minions"
    );

    // 2. Root PLAY checkpoint on entity 200 followed by root TRIGGER on entity 200:
    //    TRIGGER must NOT overwrite the un-rewound PLAY checkpoint!
    feed_script(
        &mut t,
        &mut p,
        "+200 REW_M\n:p=1\n:t=MINION\n:z=HAND\n\
         >PLAY 200 0\n@200 z=PLAY\n.\n\
         >TRIGGER 200 0\n+201 TEMP_TK\n:p=1\n:t=MINION\n:z=PLAY\n.\n\
         >GAME_RESET 200 0\n.",
    );
    assert!(
        !t.cs.minions_in_play.contains_key(&200) && !t.cs.minions_in_play.contains_key(&201),
        "GAME_RESET 200 must restore the PLAY checkpoint (rolling back both 200 and 201)"
    );
}

// -----------------------------------------------------------------------------
// R13-D3-04: reset_game clears in_secret_turn_start_window across games
// -----------------------------------------------------------------------------
#[test]
fn r13_d3_04_reset_game_clears_secret_turn_start_window() {
    let mut p = PowerLogParser::new();
    let _ = ranked_header(&mut p);
    // Game 1 has an active secret in SECRET zone and enters MAIN_START_TRIGGERS
    // (setting in_secret_turn_start_window=true), then ends before leaving the window.
    let g1 = scenario::lines(
        &mut p,
        "+20\n:p=2\n:t=SPELL\n:z=SECRET\n:CLASS=MAGE\n@1 STEP=MAIN_START_TRIGGERS",
    );
    assert!(
        g1.iter().any(|e| matches!(
            e,
            PowerEvent::PlayerTag { tag, value: 0, .. }
                if tag == "HM_MAIN_START_STEP"
        )),
        "Game 1 must enter secret turn-start window"
    );
    // Game 2 starts cleanly via ranked_header (CREATE_GAME -> reset_game).
    let _ = ranked_header(&mut p);
    // In Game 2, transitioning to MAIN_ACTION must NOT emit a stale HM_MAIN_START_STEP=1 from Game 1!
    let follow = scenario::lines(&mut p, "@1 STEP=MAIN_ACTION");
    assert!(
        !follow.iter().any(|e| matches!(
            e,
            PowerEvent::PlayerTag { tag, value: 1, .. }
                if tag == "HM_MAIN_START_STEP"
        )),
        "Game 2 must NOT emit stale HM_MAIN_START_STEP=1 from Game 1's leaked window: {follow:?}"
    );
}

// -----------------------------------------------------------------------------
// R13-D3-05: BE_784 + PARENT_CARD + SubOption=1 -> opp hand BE_784t2 pool
// -----------------------------------------------------------------------------
#[test]
fn r13_d3_05_be784_sub_option_be784t2_end_to_end_opp_hand_pool() {
    let cards = vec![
        minion("BE_784", 91100, 9, 8, 8, &[], &["BATTLECRY"]),
        spell("BE_784t", 91101, 3, None, &[]),
        spell("BE_784t2", 91102, 3, None, &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    feed_script(
        &mut t,
        &mut p,
        "+20 BE_784\n:p=2\n:t=MINION\n:z=HAND\n\
         +21 BE_784t\n:p=2\n:t=SPELL\n:z=SETASIDE\n:PARENT_CARD=20\n\
         +22 BE_784t2\n:p=2\n:t=SPELL\n:z=SETASIDE\n:PARENT_CARD=20\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=4\n@3 CURRENT_PLAYER=1",
    );
    // Opp plays BE_784 with SubOption=1 (2nd child = BE_784t2) creating hidden hand entity 60.
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=PLAY Entity=20 EffectCardId= EffectIndex=0 Target=0 SubOption=1",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=20 tag=ZONE value=PLAY",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     BLOCK_START BlockType=POWER Entity=20 EffectCardId= EffectIndex=0 Target=0 SubOption=1",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -         FULL_ENTITY - Creating ID=60 CardID=",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -             tag=CONTROLLER value=2",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -             tag=ZONE value=HAND",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -             tag=CREATOR value=20",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     BLOCK_END",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=20 tag=ZONE value=GRAVEYARD",
            "D 12:00:01.0000000 GameState.DebugPrintPower() - BLOCK_END",
        ],
    );
    let slot60 = t
        .opp_vm()
        .hand
        .into_iter()
        .find(|c| c.entity_id == 60)
        .expect("60 in opp hand");
    assert_eq!(
        slot60.creator_card_id.as_deref(),
        Some("BE_784t2"),
        "SubOption=1 on BE_784 must attribute hidden hand card 60 to BE_784t2: {slot60:?}"
    );
}

// -----------------------------------------------------------------------------
// R13-D3-06: Kingslayers (TIME_875t1) & King Llane (TIME_875t) end-to-end
// -----------------------------------------------------------------------------
#[test]
fn r13_d3_06_kingslayers_and_king_llane_end_to_end() {
    let mut llane = minion("TIME_875t", 91110, 4, 4, 4, &[], &[]);
    llane.name = "莱恩国王".into();
    let mut weapon = card("TIME_875t1", 91111, "WEAPON");
    weapon.attack = Some(3);
    weapon.durability = Some(2);
    let (mut t, mut p) = started_tracker(vec![llane, weapon]);

    // 1. Start-of-Game self-removal of TIME_875t (DECK -> REMOVEDFROMGAME) must NOT be counted as milled!
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=30 CardID=TIME_875t",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.2000000 GameState.DebugPrintPower() - BLOCK_START BlockType=TRIGGER Entity=30 EffectCardId= EffectIndex=0 Target=0 SubOption=-1 TriggerKeyword=START_OF_GAME_KEYWORD",
            "D 12:00:00.2000000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=30 tag=ZONE value=REMOVEDFROMGAME",
            "D 12:00:00.2000000 GameState.DebugPrintPower() - BLOCK_END",
        ],
    );
    assert!(
        t.cs.history
            .grave
            .mine
            .values()
            .all(|g| g.card_id != "TIME_875t"),
        "TIME_875t Start-of-Game self-removal must NOT enter milled graveyard"
    );

    // 2. Copy 31 (TIME_875t) is shuffled into opp deck, drawn into opp hand (hidden),
    //    then OUR TIME_875t1 attacks while OUR own deck draws entity 50 (opp deck does NOT draw!) ->
    //    Kingslayers whiff reveals TIME_875t in opp hand!
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=31 CardID=TIME_875t",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:01.0500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=31 tag=ZONE value=DECK",
            "D 12:00:01.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=40 CardID=TIME_875t1",
            "D 12:00:01.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:01.1000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
            "D 12:00:01.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=50 CardID=",
            "D 12:00:01.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:01.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:01.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            "D 12:00:01.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=4",
            "D 12:00:01.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=31 tag=ZONE value=HAND",
            "D 12:00:01.4000000 GameState.DebugPrintPower() - BLOCK_START BlockType=TRIGGER Entity=40 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "D 12:00:01.4000000 GameState.DebugPrintPower() -     SUB_SPELL_START - SpellPrefabGUID=TIME_875t1_Kingslayers_Trigger_Super:1234 Source=40 TargetCount=0",
            "D 12:00:01.4000000 GameState.DebugPrintPower() -         TAG_CHANGE Entity=50 tag=ZONE value=HAND",
            "D 12:00:01.4000000 GameState.DebugPrintPower() -     SUB_SPELL_END",
            "D 12:00:01.4000000 GameState.DebugPrintPower() - BLOCK_END",
        ],
    );
    let slot31 = t
        .opp_vm()
        .hand
        .into_iter()
        .find(|c| c.entity_id == 31)
        .expect("31 in opp hand");
    assert_eq!(
        slot31.card_id.as_deref(),
        Some("TIME_875t"),
        "Kingslayers whiff (even when OUR own deck draws) must reveal TIME_875t in opp hand: {slot31:?}"
    );
}

// -----------------------------------------------------------------------------
// R13-D3-07: Manual dredge (TIME_701), Godfrey hidden pool, stolen Zilliax sideboard
// -----------------------------------------------------------------------------
#[test]
fn godfrey_public_returns_to_deck_reduce_the_pool_without_identifying_a_hidden_card() {
    let (mut t, mut p) = started_tracker(vec![
        spell("GF_A", 91123, 3, None, &[]),
        spell("GF_B", 91124, 4, None, &[]),
    ]);
    feed_script(
        &mut t,
        &mut p,
        "+30\n:p=2\n:z=HAND\n+31 GF_A\n:p=2\n:z=HAND\n+32 GF_A\n:p=2\n:z=HAND\n+33\n:p=2\n:z=HAND",
    );
    for entity in 30..=33 {
        t.cs.history
            .entity_drawers
            .insert(entity, "JAIL_509e".to_owned());
    }
    t.on_power(&PowerEvent::GodfreyQueue {
        atlas_entity_id: 99,
        controller: 2,
        count: 3,
        known_cards: vec![
            (40, "GF_A".into()),
            (41, "GF_A".into()),
            (42, "GF_B".into()),
        ],
    });
    let remaining = |tracker: &Tracker| {
        let slot = tracker
            .opp_vm()
            .hand
            .into_iter()
            .find(|c| c.entity_id == 30)
            .unwrap();
        assert!(slot.card_id.is_none() && slot.name.is_none());
        slot.possible_cards
            .unwrap()
            .into_iter()
            .map(|c| c.card_id)
            .collect::<Vec<_>>()
    };
    assert_eq!(remaining(&t), ["GF_A", "GF_B"]);
    feed_script(&mut t, &mut p, "@33 z=DECK\n@31 z=DECK");
    assert_eq!(remaining(&t), ["GF_A", "GF_B"]);
    feed_script(&mut t, &mut p, "@32 z=DECK");
    assert_eq!(remaining(&t), ["GF_B"]);
}

#[test]
fn r13_d3_07_manual_dredge_godfrey_pool_and_stolen_zilliax() {
    let mut time701 = spell("TIME_701", 91120, 2, None, &[]);
    time701.name = "手工探底".into();
    let mut zilliax = minion("TOY_330", 102_983, 0, 0, 0, &["MECHANICAL"], &[]);
    zilliax.name = "奇利亚斯豪华版3000型".into();
    let mut mod_a = minion("TOY_330t5", 104_832, 4, 3, 2, &["MECHANICAL"], &[]);
    mod_a.name = "模块甲".into();
    let mut mod_b = minion("TOY_330t92", 104_833, 5, 3, 3, &["MECHANICAL"], &[]);
    mod_b.name = "模块乙".into();
    let mut godfrey_cand = spell("GF_CAND", 91121, 3, None, &[]);
    godfrey_cand.name = "高弗雷候选".into();

    let (mut t, mut p) = started_tracker(vec![time701, zilliax, mod_a, mod_b, godfrey_cand]);
    let code = encode_deckstring(&DeckDefinition {
        format: 1,
        heroes: vec![637],
        cards: vec![(102_983, 1)],
        sideboards: vec![
            SideboardCard {
                card: 104_832,
                owner: 102_983,
                count: 1,
            },
            SideboardCard {
                card: 104_833,
                owner: 102_983,
                count: 1,
            },
        ],
    })
    .expect("encode Zilliax deck");
    t.set_active_deck(&code).expect("set Zilliax deck");

    // 1. TIME_701 manual dredge WITHOUT DREDGE(2332)=1 tag marks opp hand dredged=true!
    //    Also place our starting-deck TOY_330 (entity 40) in DECK during setup_phase before MAIN_ACTION.
    feed_script(
        &mut t,
        &mut p,
        "+40 TOY_330\n:p=1\n:t=MINION\n:z=DECK\n\
         +20\n:p=2\n:z=DECK\n+21 TIME_701\n:p=2\n:t=SPELL\n:z=HAND\n@1 STEP=MAIN_ACTION\n@1 TURN=4",
    );
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=POWER Entity=21 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     META_DATA - Meta=HISTORY_TARGET Data=0 InfoCount=1",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -         Info[0] = 20",
            "D 12:00:01.0000000 GameState.DebugPrintPower() - BLOCK_END",
            "D 12:00:01.1000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=20 tag=ZONE value=HAND",
        ],
    );
    let card20 = t
        .opp_vm()
        .hand
        .into_iter()
        .find(|c| c.entity_id == 20)
        .expect("20 in opp hand");
    assert_eq!(
        card20.dredged,
        Some(true),
        "TIME_701 (manualDredge) must mark opp hand dredged=true even without DREDGE=1 tag"
    );

    // 2. Godfrey JAIL_509e hidden opp hand entity exposes possible_cards from public godfrey_queues without leaking 1:1 card_id.
    feed_script(&mut t, &mut p, "+30\n:p=2\n:z=HAND");
    t.cs.history
        .entity_drawers
        .insert(30, "JAIL_509e".to_owned());
    t.feed_power_events(
        &[PowerEvent::GodfreyQueue {
            atlas_entity_id: 99,
            controller: 2,
            count: 1,
            known_cards: vec![(30, "GF_CAND".to_owned())],
        }],
        false,
        true,
    );
    let slot30 = t
        .opp_vm()
        .hand
        .into_iter()
        .find(|c| c.entity_id == 30)
        .expect("30 in opp hand");
    assert_eq!(
        slot30.card_id, None,
        "Godfrey pool must NOT leak 1:1 card_id"
    );
    assert!(
        slot30
            .possible_cards
            .as_deref()
            .unwrap_or_default()
            .iter()
            .any(|c| c.card_id == "GF_CAND"),
        "Godfrey JAIL_509e hidden hand slot must surface public possible_cards: {slot30:?}"
    );

    // 3. Own starting-deck TOY_330 (drawn DECK->HAND) uses sideboard baseline (6/5): 7/6 -> +1/+1;
    //    stolen/created TOY_330 (CREATOR=88) ignores our sideboard!
    feed_script(
        &mut t,
        &mut p,
        "@40 z=HAND\n@40 COST=9\n@40 ATK=7\n@40 HEALTH=6\n\
         +41 TOY_330\n:p=1\n:t=MINION\n:z=HAND\n:CREATOR=88\n:COST=5\n:ATK=4\n:HEALTH=4",
    );
    let hand = t.deck_vm().and_then(|d| d.hand).unwrap_or_default();
    let own40 = hand.iter().find(|c| c.entity_id == 40).expect("own 40");
    let stolen41 = hand.iter().find(|c| c.entity_id == 41).expect("stolen 41");
    assert_eq!(
        own40.stat_change,
        Some([1, 1]),
        "own Zilliax buffed 7/6 over sideboard baseline (6/5) must show [+1, +1]"
    );
    assert_eq!(
        stolen41.stat_change, None,
        "stolen/created Zilliax must NOT diff stats against our own sideboard (6/5)"
    );
}

// -----------------------------------------------------------------------------
// R13-D4-01: Mulligan stays submitted after STEP=MAIN_READY for linger window
// -----------------------------------------------------------------------------
#[test]
fn r13_d4_01_mulligan_stays_submitted_after_step_main_ready() {
    let cards = vec![
        spell("CS2_029", 315, 4, Some("FIRE"), &[]),
        spell("CS2_023", 555, 3, Some("ARCANE"), &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=CS2_029",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=21 CardID=CS2_023",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN",
            "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=2 tag=MULLIGAN_STATE value=INPUT",
            "D 12:00:00.2500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=20 tag=ZONE value=HAND",
            "D 12:00:00.2500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=20 tag=ZONE_POSITION value=1",
            "D 12:00:00.2500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=21 tag=ZONE value=HAND",
            "D 12:00:00.2500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=21 tag=ZONE_POSITION value=2",
            "D 12:00:00.3000000 GameState.SendChoices() - id=1 ChoiceType=MULLIGAN",
            "D 12:00:00.3000000 GameState.SendChoices() -   m_chosenEntities[0]=20",
            "D 12:00:00.4000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=2 tag=MULLIGAN_STATE value=DONE",
            "D 12:00:00.5000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY",
        ],
    );
    let linger = t
        .mulligan_linger_hand()
        .expect("post-STEP=MAIN_READY must retain mulligan_linger_hand for linger window");
    assert_eq!(t.cs.game.during_mulligan, Some(false));
    assert_eq!(
        t.cs.game.mulligan_submitted, None,
        "GameVM.mulligan_submitted clears on STEP=MAIN_READY for golden compatibility"
    );
    let ids: Vec<&str> = linger.iter().map(|c| c.card_id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["CS2_029", "CS2_023"],
        "mulligan_linger_hand must retain initial mulligan hand across STEP=MAIN_READY"
    );
}
