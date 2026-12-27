//! Round 16 (R16) final precision regression suite:
//! - R16-D1-01: Bashana `note_bashana_zone` gates `left_play` reset/replacement on `!synthesized_snapshot && !in_game_reset`,
//!   and rejects visible `MEND_046t` copies created by non-Bashana sources (Fizzle/Zola/steal)
//! - R16-D2-01: 37.2 mixed assembled cards with `scoped_only` half 1 (`FIR_955` / `EDR_457`) and pure `Drawpool` half 2 (`BT_014`)
//!   preserve unsuppressed half-2 `dynamic_parts` for UI synergy highlighting
//! - R16-D3-01 (a): Repackaged Box (`TOY_879t`) never projects face onto hidden opp hand (`card_id == None`) and never links
//!   hidden copy (`COPIED_FROM_ENTITY_ID`) until `SHOW_ENTITY` publicly reveals the copy
//! - R16-D3-01 (b): `obfuscate_hidden_opp_move` zeroes `premium`, scrubs `PREMIUM` tag, and clears non-Kil'jaeden `creator`
//!   fields while preserving `GDB_145e` (`KILJAEDEN_PORTAL`)
//! - R16-D3-01 (c): Commander Beatrix (`JAIL_397`) never projects opp hidden drawn hand face and never deducts opp hidden
//!   `DECK -> HAND` draws from `beatrix_deck_faces` / `beatrix_highlight` (deducting only after public play/reveal/destroy)

use std::path::Path;

use hm_contract::counters::SpecialCounterId;
use hm_contract::types::{CardQueryContext, DynamicRelatedKind, MatchSide};
use hm_core::cards_db::CardData;
use hm_core::deckstring::{encode_deckstring, DeckDefinition, SideboardCard};
use hm_core::events::PowerEvent;
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{self, card, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;

fn rules() -> RuleSet {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules");
    RuleSet::load(&dir)
}

fn spell(id: &str, dbf: i64, cost: i64, school: Option<&str>, mechanics: &[&str]) -> CardData {
    let mut c = card(id, dbf, "SPELL");
    c.cost = cost;
    c.spell_school = school.map(str::to_owned);
    if !mechanics.is_empty() {
        c.mechanics = Some(mechanics.iter().map(|s| (*s).to_owned()).collect());
    }
    c
}

fn minion(
    id: &str,
    dbf: i64,
    cost: i64,
    atk: i64,
    hp: i64,
    races: &[&str],
    mechanics: &[&str],
) -> CardData {
    let mut c = card(id, dbf, "MINION");
    c.cost = cost;
    c.attack = Some(atk);
    c.health = Some(hp);
    if !races.is_empty() {
        c.races = Some(races.iter().map(|s| (*s).to_owned()).collect());
    }
    if !mechanics.is_empty() {
        c.mechanics = Some(mechanics.iter().map(|s| (*s).to_owned()).collect());
    }
    c
}

fn started_tracker(extra_cards: Vec<CardData>) -> (Tracker, PowerLogParser) {
    let mut all = vec![card("HERO_08", 637, "HERO"), card("HERO_09", 813, "HERO")];
    all[0].card_class = Some("MAGE".into());
    all[1].card_class = Some("PRIEST".into());
    all.extend(extra_cards);
    let db = MapCardsDb {
        alias_lookup: true,
        class_lookup: true,
        gen_pool: true,
        ..MapCardsDb::from_cards(all)
    };
    let mut t = Tracker::new(Box::new(db))
        .with_rules(Box::new(rules()))
        .with_now(Box::new(|| 36_000_000));
    let mut p = PowerLogParser::new();
    t.feed_power_events(&ranked_header(&mut p), false, true);
    let init = scenario::lines(
        &mut p,
        "+4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
         +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5",
    );
    t.feed_power_events(&init, false, true);
    (t, p)
}

fn feed_script(t: &mut Tracker, p: &mut PowerLogParser, script: &str) {
    let evs = scenario::lines(p, script);
    t.feed_power_events(&evs, false, true);
}

fn feed_raw(t: &mut Tracker, p: &mut PowerLogParser, lines: &[&str]) -> Vec<PowerEvent> {
    let mut evs = Vec::new();
    for line in lines {
        p.handle_line_into(line, &mut evs);
    }
    t.feed_power_events(&evs, false, true);
    evs
}

// -----------------------------------------------------------------------------
// R16-D1-01: Bashana reconnect snapshot guard & non-Bashana MEND_046t copy guard
// -----------------------------------------------------------------------------
#[test]
fn r16_d1_01_bashana_reconnect_snapshot_and_non_bashana_treant_copy() {
    let cards = vec![
        minion("MEND_046", 96001, 5, 4, 5, &[], &[]),
        minion("MEND_046t", 96002, 1, 2, 2, &[], &[]),
        spell("NAT_12", 96003, 12, Some("NATURE"), &[]),
        spell("ETC_071t", 96004, 2, None, &[]),
        minion("LOOT_516", 96005, 3, 2, 2, &[], &["BATTLECRY"]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    // Play Bashana (20), create treants (30, 31), spend all 12 mana via treant 30, then Bashana dies -> left_play = true, exhausted!
    feed_script(
        &mut t,
        &mut p,
        "+20 MEND_046\n:p=1\n:t=MINION\n:z=HAND\n\
         +50 ETC_071t\n:p=1\n:t=SPELL\n:z=HAND\n\
         +51 LOOT_516\n:p=1\n:t=MINION\n:z=HAND\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=7\n@2 CURRENT_PLAYER=1\n\
         >PLAY 20 0\n@20 z=PLAY\n\
         +30 MEND_046t\n:p=1\n:t=MINION\n:z=HAND\n:CREATOR=20\n\
         +31 MEND_046t\n:p=1\n:t=MINION\n:z=HAND\n:CREATOR=20\n.\n\
         +40 NAT_12\n:p=1\n:t=SPELL\n:z=HAND\n:CREATOR=30\n>PLAY 40 0\n@40 z=PLAY\n@40 z=GRAVEYARD\n.\n\
         @20 z=GRAVEYARD",
    );
    let slot = |t: &Tracker| {
        t.extra_counters()
            .slots
            .get(&SpecialCounterId::Bashana)
            .map(|s| (s.mine.value, s.mine.synergy))
    };
    assert_eq!(slot(&t), Some((Some(0), false)));

    // 1. Reconnect snapshot replay (`synthesized_snapshot: true`) of surviving treant 31 (`CREATED -> HAND`)
    //    must NOT wipe mana_used=12 or reset left_play on exhausted batch 20!
    let mut p_snap = PowerLogParser::new();
    let _ = ranked_header(&mut p_snap);
    let mut snap_evs = scenario::lines(
        &mut p_snap,
        "+20 MEND_046\n:p=1\n:t=MINION\n:z=GRAVEYARD\n\
         +31 MEND_046t\n:p=1\n:t=MINION\n:z=HAND\n:CREATOR=20\n\
         @1 STEP=MAIN_ACTION",
    );
    for ev in &mut snap_evs {
        if let PowerEvent::Zone {
            entity_id: 31,
            synthesized_snapshot,
            ..
        } = ev
        {
            *synthesized_snapshot = true;
        }
    }
    let treant_snap: Vec<PowerEvent> = snap_evs
        .into_iter()
        .filter(|e| matches!(e, PowerEvent::Zone { entity_id: 31, .. }))
        .collect();
    assert!(!treant_snap.is_empty());
    t.feed_power_events(&treant_snap, false, true);
    assert_eq!(
        slot(&t),
        Some((Some(0), false)),
        "synthesized_snapshot replay of treant 31 must NOT wipe mana_used or revive exhausted Bashana batch"
    );

    // 1b. Also verify treant entry inside `GAME_RESET` (`in_game_reset: true`, without rolling back batch 20)
    //     never revives exhausted batch 20!
    feed_script(
        &mut t,
        &mut p,
        ">GAME_RESET 999 0\n+32 MEND_046t\n:p=1\n:t=MINION\n:z=HAND\n:CREATOR=20\n.",
    );
    assert_eq!(
        slot(&t),
        Some((Some(0), false)),
        "GAME_RESET treant replay must NOT wipe mana_used or revive exhausted Bashana batch"
    );

    // 2. Non-Bashana copies of MEND_046t (Fizzle's Snapshot ETC_071t / Zola LOOT_516) must NOT forge a fresh 12-mana batch!
    feed_script(
        &mut t,
        &mut p,
        ">PLAY 50 0\n@50 z=PLAY\n+60 MEND_046t\n:p=1\n:t=MINION\n:z=HAND\n:CREATOR=50\n.\n\
         >PLAY 51 0\n@51 z=PLAY\n+61 MEND_046t\n:p=1\n:t=MINION\n:z=HAND\n:CREATOR=51\n.",
    );
    assert_eq!(
        slot(&t),
        Some((Some(0), false)),
        "Fizzle Snapshot / Zola copying MEND_046t must NOT forge a fresh 12-mana Bashana batch"
    );
}

// -----------------------------------------------------------------------------
// R16-D2-01: 37.2 mixed assembled cards (FIR_955 / EDR_457 half 1 + BT_014 half 2)
// -----------------------------------------------------------------------------
#[test]
fn r16_d2_01_assembled_scoped_only_half1_fir955_and_edr457_with_bt014_drawpool() {
    let mut fir955 = minion("FIR_955", 115_955, 4, 3, 4, &[], &[]);
    fir955.card_class = Some("WARLOCK".into());
    let mut edr457 = minion("EDR_457", 114_457, 3, 3, 3, &[], &["BATTLECRY"]);
    edr457.card_class = Some("WARRIOR".into());
    let mut bt014 = spell("BT_014", 56_514, 2, Some("FIRE"), &[]);
    bt014.card_class = Some("MAGE".into());
    let mut self_dmg = spell("BAR_745", 96020, 1, None, &[]);
    self_dmg.card_class = Some("WARLOCK".into());
    let mut dragon = minion("HAND_DRAGON", 96021, 5, 5, 5, &["DRAGON"], &[]);
    dragon.card_class = Some("NEUTRAL".into());
    let mut deck_spell = spell("DECK_SPELL", 96022, 3, Some("FIRE"), &[]);
    deck_spell.card_class = Some("MAGE".into());

    let (mut t, mut p) = started_tracker(vec![fir955, edr457, bt014, self_dmg, dragon, deck_spell]);
    let code = encode_deckstring(&DeckDefinition {
        format: 2,
        heroes: vec![637],
        cards: vec![(96022, 1), (96020, 1)],
        sideboards: Vec::new(),
    })
    .expect("encode deck");
    t.set_active_deck(&code).expect("set deck");

    // Entity 10: FIR_955 (half 1 scoped_only) + BT_014 (half 2 pure Drawpool)
    // Entity 11: EDR_457 (half 1 scoped_only) + BT_014 (half 2 pure Drawpool)
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=10 CardID=FIR_955",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CRAFTABLE_FIRST_HALF_DBID value=115955",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CRAFTABLE_SECOND_HALF_DBID value=56514",
            "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=11 CardID=EDR_457",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CRAFTABLE_FIRST_HALF_DBID value=114457",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CRAFTABLE_SECOND_HALF_DBID value=56514",
            "D 12:00:00.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=12 CardID=BAR_745",
            "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
            "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:00.1300000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=13 CardID=HAND_DRAGON",
            "D 12:00:00.1300000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:00.1300000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
            "D 12:00:00.1300000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:00.1500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            "D 12:00:00.1500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=4",
        ],
    );
    let ms = t.match_started_at().unwrap();
    for (eid, cid, expected_hl) in [(10, "FIR_955", "BAR_745"), (11, "EDR_457", "HAND_DRAGON")] {
        let det = t.card_related_context(
            cid,
            Some(&CardQueryContext {
                side: MatchSide::Me,
                entity_id: Some(eid),
                match_started_at: ms,
            }),
        );
        let hl = det.highlight.as_ref().expect("half 1 highlight present");
        assert!(
            hl.targets.iter().any(|t| t.card_id == expected_hl),
            "{cid} half 1 must highlight {expected_hl}: {:?}",
            hl.targets
        );
        let parts = det.dynamic_parts.as_deref().expect("dynamic_parts");
        let bt = parts
            .iter()
            .find(|p| {
                p.source.card_id == "BT_014" && p.dynamic.kind == DynamicRelatedKind::Drawpool
            })
            .expect("BT_014 Drawpool part on half 2");
        assert!(
            !bt.suppress_drawpool_synergy,
            "{cid}+BT_014 half 2 Drawpool must stay unsuppressed so UI synergy highlights DECK_SPELL"
        );
        assert!(
            bt.dynamic.cards.iter().any(|c| c.card_id == "DECK_SPELL"),
            "{cid}+BT_014 half 2 Drawpool must include DECK_SPELL"
        );
    }
}

// -----------------------------------------------------------------------------
// R16-D3-01 (a): Repackaged Box zero leak on hidden hand & hidden copy
// -----------------------------------------------------------------------------
#[test]
fn r16_d3_01a_repackaged_box_zero_leak_on_hidden_hand_and_hidden_copy() {
    let cards = vec![
        spell("TOY_879", 105_472, 7, None, &[]),
        spell("TOY_879t", 108_611, 2, None, &[]),
        minion("MIS_308", 108_980, 4, 4, 4, &[], &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    feed_script(
        &mut t,
        &mut p,
        "+21 MIS_308\n:t=M\n:p=1\n:z=PLAY\n\
         +30 TOY_879\n:t=S\n:p=1\n:z=HAND\n\
         +99\n:p=2\n:z=DECK\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=7\n@2 CURRENT_PLAYER=1\n\
         >PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n\
         +100\n:p=2\n:z=DECK\n@100 DISPLAYED_CREATOR=30\n\
         ~100 TOY_879t\n:t=S\n:p=2\n:CREATOR=30\n:z=DECK\n\
         HIDE_ENTITY - Entity=100 tag=ZONE value=DECK\n\
         +101 MIS_308\n:t=M\n:p=2\n:CREATOR=30\n:z=SETASIDE\n@101 COPIED_FROM_ENTITY_ID=21\n@21 z=REMOVEDFROMGAME\n\
         .\n@30 z=GRAVEYARD\n.\n\
         @100 z=HAND\n@1 STEP=MAIN_ACTION",
    );
    // 1. Box 100 drawn hidden into opp hand must stay card_id == None!
    let slot100 = t
        .opp_vm()
        .hand
        .into_iter()
        .find(|c| c.entity_id == 100)
        .expect("100 in opp hand");
    assert_eq!(
        slot100.card_id, None,
        "hidden Repackaged Box 100 drawn into opp hand must NOT project TOY_879t"
    );
    // R17-04: Non-top TOY_879t (100) drawn hidden into opp hand must stay in opp_vm().deck_known (no set-diff leak!)
    assert!(
        t.opp_vm()
            .deck_known
            .iter()
            .any(|k| k.card_id == "TOY_879t"),
        "non-top TOY_879t drawn hidden must stay in opp_vm().deck_known until publicly revealed/played"
    );

    // 2. Hidden copy 110 (`COPIED_FROM_ENTITY_ID=100`) must keep card_id == None and NOT link box contents while hidden!
    feed_script(
        &mut t,
        &mut p,
        "+110\n:t=S\n:p=2\n:COPIED_FROM_ENTITY_ID=100\n:z=HAND\n@1 STEP=MAIN_ACTION",
    );
    let slot110 = t
        .opp_vm()
        .hand
        .into_iter()
        .find(|c| c.entity_id == 110)
        .expect("110 in opp hand");
    assert_eq!(slot110.card_id, None);
    assert!(
        t.dynamic_related_for("TOY_879t", MatchSide::Opp, Some(110))
            .is_none(),
        "hidden copy 110 must NOT link box contents before public reveal"
    );
    // 3. Only after SHOW_ENTITY publicly reveals 110 as TOY_879t may 110 expose its linked public contents!
    feed_script(
        &mut t,
        &mut p,
        "~110 TOY_879t\n:t=S\n:p=2\n:z=HAND\n@1 STEP=MAIN_ACTION",
    );
    let box110_ids: Vec<String> = t
        .dynamic_related_for("TOY_879t", MatchSide::Opp, Some(110))
        .expect("revealed box 110 contents")
        .cards
        .into_iter()
        .map(|c| c.card_id)
        .collect();
    assert_eq!(box110_ids, vec!["MIS_308"]);

    // 4. R17-04: Once opp publicly plays/reveals 100 (`~100 TOY_879t` + PLAY), TOY_879t is deducted from opp_vm().deck_known!
    feed_script(
        &mut t,
        &mut p,
        "~100 TOY_879t\n:t=S\n:p=2\n:z=HAND\n>PLAY 100 0\n@100 z=PLAY\n@100 z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION",
    );
    assert!(
        !t.opp_vm()
            .deck_known
            .iter()
            .any(|k| k.card_id == "TOY_879t"),
        "after opponent publicly plays TOY_879t (100), it must be removed from opp_vm().deck_known"
    );
}

// -----------------------------------------------------------------------------
// R16-D3-01 (b): obfuscate_hidden_opp_move strips premium & non-portal creator
// while preserving Kil'jaeden Portal (GDB_145e)
// -----------------------------------------------------------------------------
#[test]
fn r16_d3_01b_obfuscate_hidden_opp_move_strips_premium_and_non_portal_creator_keeps_kiljaeden() {
    let mut demon = minion("PORTAL_DEMON", 96040, 4, 4, 4, &["DEMON"], &[]);
    demon.collectible = true;
    let cards = vec![
        spell("SHUFFLER", 96041, 2, None, &[]),
        spell("SHUFFLED_BOMB", 96042, 5, None, &[]),
        minion("GDB_145", 112_361, 7, 7, 7, &["DEMON"], &[]),
        card("GDB_145e", 112_362, "ENCHANTMENT"),
        demon,
    ];
    let (mut t, mut p) = started_tracker(cards);
    t.cs.meta.format_type = Some("FT_STANDARD".into());
    feed_script(
        &mut t,
        &mut p,
        "+20 SHUFFLER\n:p=1\n:t=SPELL\n:z=PLAY\n\
         +21 GDB_145e\n:p=2\n:t=ENCHANTMENT\n:z=PLAY\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=5\n@3 CURRENT_PLAYER=1",
    );

    // 1. Non-portal shuffled card 70 with PREMIUM=1 and CREATOR=20 (SHUFFLER), hidden in opp DECK, then drawn to HAND & SECRET:
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:00.9000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=69 CardID=",
            "D 12:00:00.9000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.9000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=70 CardID=SHUFFLED_BOMB",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=PREMIUM value=1",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CREATOR value=20",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CREATOR_DBID value=96041",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:01.0500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=70 tag=ZONE value=DECK",
        ],
    );
    let draw70 = feed_raw(
        &mut t,
        &mut p,
        &["D 12:00:02.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=70 tag=ZONE value=HAND"],
    );
    let slot70 = t
        .opp_vm()
        .hand
        .into_iter()
        .find(|c| c.entity_id == 70)
        .expect("70 in opp hand");
    assert_eq!(slot70.card_id, None);
    assert_eq!(
        slot70.creator_card_id, None,
        "non-portal hidden opp deck draw must NOT show creator_card_id in opp hand: {slot70:?}"
    );
    // R17-04: Non-top SHUFFLED_BOMB (70) drawn hidden must stay in opp_vm().deck_known (no set-diff leak!)
    assert!(
        t.opp_vm()
            .deck_known
            .iter()
            .any(|k| k.card_id == "SHUFFLED_BOMB"),
        "non-top SHUFFLED_BOMB (70) drawn hidden must stay in opp_vm().deck_known until publicly played/revealed"
    );
    let move70_secret = feed_raw(
        &mut t,
        &mut p,
        &["D 12:00:02.1000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=70 tag=ZONE value=SECRET"],
    );
    assert!(
        t.opp_vm()
            .deck_known
            .iter()
            .any(|k| k.card_id == "SHUFFLED_BOMB"),
        "hidden HAND->SECRET move of 70 must keep SHUFFLED_BOMB in opp_vm().deck_known"
    );
    // Once 70 publicly moves to GRAVEYARD, SHUFFLED_BOMB is deducted from opp_vm().deck_known!
    feed_raw(
        &mut t,
        &mut p,
        &["D 12:00:02.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=70 tag=ZONE value=GRAVEYARD"],
    );
    assert!(
        !t.opp_vm()
            .deck_known
            .iter()
            .any(|k| k.card_id == "SHUFFLED_BOMB"),
        "after 70 enters GRAVEYARD, SHUFFLED_BOMB must be removed from opp_vm().deck_known"
    );
    for ev in draw70.iter().chain(&move70_secret) {
        if let PowerEvent::Zone {
            entity_id: 70,
            card_id,
            premium,
            creator_card_id,
            creator_dbf_id,
            ..
        } = ev
        {
            assert!(card_id.is_empty(), "70 card_id must be empty: {ev:?}");
            assert_eq!(*premium, 0, "70 premium must be 0: {ev:?}");
            assert_eq!(
                *creator_card_id, None,
                "non-portal hidden deck exit must clear creator_card_id: {ev:?}"
            );
            assert_eq!(
                *creator_dbf_id, None,
                "non-portal hidden deck exit must clear creator_dbf_id: {ev:?}"
            );
        }
    }

    // 2. Kil'jaeden Portal (GDB_145e) hidden opp deck draw MUST preserve creator_card_id=GDB_145e while still stripping card_id & premium!
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:03.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=71 CardID=PORTAL_DEMON",
            "D 12:00:03.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:03.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
            "D 12:00:03.0000000 GameState.DebugPrintPower() -     tag=PREMIUM value=1",
            "D 12:00:03.0000000 GameState.DebugPrintPower() -     tag=CREATOR value=21",
            "D 12:00:03.0000000 GameState.DebugPrintPower() -     tag=CREATOR_DBID value=112362",
            "D 12:00:03.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:03.0500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=71 tag=ZONE value=DECK",
        ],
    );
    let draw71 = feed_raw(
        &mut t,
        &mut p,
        &["D 12:00:04.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=71 tag=ZONE value=HAND"],
    );
    assert!(
        draw71.iter().any(|ev| matches!(
            ev,
            PowerEvent::Zone {
                entity_id: 71,
                card_id,
                premium: 0,
                creator_card_id: Some(cc),
                ..
            } if card_id.is_empty() && cc == "GDB_145e"
        )),
        "Kil'jaeden portal draw must strip card_id & premium=0 while keeping creator_card_id=GDB_145e: {draw71:?}"
    );
    let slot71 = t
        .opp_vm()
        .hand
        .into_iter()
        .find(|c| c.entity_id == 71)
        .expect("71 in opp hand");
    assert_eq!(slot71.card_id, None);
    assert_eq!(slot71.creator_card_id.as_deref(), Some("GDB_145"));
}

// -----------------------------------------------------------------------------
// R16-D3-01 (c): Commander Beatrix (JAIL_397) opp hidden draw zero hand leak
// and zero deck set-difference leak
// -----------------------------------------------------------------------------
#[test]
fn r16_d3_01c_beatrix_opp_hidden_draw_zero_hand_leak_and_zero_deck_set_diff() {
    let cards = vec![
        minion("JAIL_397", 126_621, 5, 5, 5, &[], &[]),
        minion("JAIL_328", 126_618, 2, 2, 3, &[], &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    let opp_code = encode_deckstring(&DeckDefinition {
        format: 2,
        heroes: vec![813],
        cards: vec![(126_621, 1)],
        sideboards: vec![SideboardCard {
            owner: 126_621,
            card: 126_618,
            count: 1,
        }],
    })
    .expect("encode opp beatrix deck");
    t.import_opponent_deck(&opp_code).expect("import opp deck");

    // Register Beatrix copies 91, 92, 93 in opp DECK (entity 50 = JAIL_397).
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=50 CardID=JAIL_397",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
            "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=91 CardID=",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=92 CardID=",
            "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1300000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=93 CardID=",
            "D 12:00:00.1300000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1300000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            "D 12:00:00.1500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=4",
        ],
    );
    t.on_power(&PowerEvent::BeatrixDeckCopies {
        source: 50,
        controller: 2,
        copies: vec![(91, None), (92, None), (93, None)],
    });

    let ms = t.match_started_at().unwrap();
    let deck_targets = |t: &Tracker| -> Vec<i64> {
        let mut ids: Vec<i64> = t
            .card_related_context(
                "JAIL_397",
                Some(&CardQueryContext {
                    side: MatchSide::Opp,
                    entity_id: Some(50),
                    match_started_at: ms,
                }),
            )
            .highlight
            .map(|h| h.targets.into_iter().filter_map(|x| x.entity_id).collect())
            .unwrap_or_default();
        ids.sort();
        ids
    };
    assert_eq!(deck_targets(&t), vec![91, 92, 93]);

    // 1. Opp draws copy 93 HIDDEN (`DECK -> HAND` with empty card_id):
    //    - opp_vm().hand slot 93 MUST have card_id == None (no hidden hand leak!)
    //    - beatrix deck targets MUST still be [91, 92, 93] (no deck set-difference leak!)
    feed_raw(
        &mut t,
        &mut p,
        &["D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=93 tag=ZONE value=HAND"],
    );
    let slot93 = t
        .opp_vm()
        .hand
        .into_iter()
        .find(|c| c.entity_id == 93)
        .expect("93 in opp hand");
    assert_eq!(
        slot93.card_id, None,
        "hidden Beatrix copy 93 drawn into opp hand must NOT leak JAIL_328 face"
    );
    assert_eq!(
        deck_targets(&t),
        vec![91, 92, 93],
        "opp hidden DECK->HAND draw of Beatrix copy 93 must NOT drop 93 from beatrix deck targets (zero set-diff leak)"
    );

    // 2. Once opp publicly plays 93 (HAND -> PLAY with SHOW_ENTITY JAIL_328), 93 is deducted from beatrix deck targets!
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:02.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=PLAY Entity=93 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "D 12:00:02.0100000 GameState.DebugPrintPower() -     SHOW_ENTITY - Updating Entity=93 CardID=JAIL_328",
            "D 12:00:02.0100000 GameState.DebugPrintPower() -         tag=CONTROLLER value=2",
            "D 12:00:02.0100000 GameState.DebugPrintPower() -         tag=ZONE value=PLAY",
            "D 12:00:02.0200000 GameState.DebugPrintPower() - BLOCK_END",
        ],
    );
    assert_eq!(
        deck_targets(&t),
        vec![91, 92],
        "after opponent publicly plays Beatrix copy 93, deck targets deduct 93 -> [91, 92]"
    );
}

// -----------------------------------------------------------------------------
// R17-03: Assembled TIME_037 in PLAY marks half 2 Affected as suppress_drawpool_synergy
// -----------------------------------------------------------------------------
#[test]
fn r17_03_time037_in_play_assembled_affected_part_has_suppress_flag() {
    let mut time037 = minion("TIME_037", 119_037, 4, 4, 4, &[], &["BATTLECRY"]);
    time037.card_class = Some("PALADIN".into());
    let mut bt014 = spell("BT_014", 56_514, 2, Some("FIRE"), &[]);
    bt014.card_class = Some("MAGE".into());
    let mut hand_minion = minion("HAND_MIN", 96080, 2, 2, 2, &[], &[]);
    hand_minion.card_class = Some("NEUTRAL".into());
    let (mut t, mut p) = started_tracker(vec![time037, bt014, hand_minion]);
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=10 CardID=TIME_037",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CRAFTABLE_FIRST_HALF_DBID value=56514",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CRAFTABLE_SECOND_HALF_DBID value=119037",
            "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=11 CardID=HAND_MIN",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:00.1500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            "D 12:00:00.1500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=4",
        ],
    );
    let ms = t.match_started_at().unwrap();
    let det = t.card_related_context(
        "TIME_037",
        Some(&CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(10),
            match_started_at: ms,
        }),
    );
    let parts = det.dynamic_parts.as_deref().expect("dynamic_parts");
    let aff = parts
        .iter()
        .find(|p| p.source.card_id == "TIME_037" && p.dynamic.kind == DynamicRelatedKind::Affected)
        .expect("TIME_037 Affected part on half 2");
    assert!(
        aff.suppress_drawpool_synergy,
        "TIME_037 half 2 has explicit highlights.json rule so its Affected part must set suppress_drawpool_synergy=true"
    );
    assert!(
        det.highlight.as_ref().is_none_or(|h| h.targets.is_empty()),
        "TIME_037 already in PLAY must not fire beforePlay hand-minion highlight targets"
    );
}

// -----------------------------------------------------------------------------
// R17-04: deck_known.opp top-of-deck drops on draw; non-top hidden_left_deck
// stays without leaking via COPIED_FROM_ENTITY_ID or detail_entity_matches
// -----------------------------------------------------------------------------
#[test]
fn r17_04_deck_known_opp_top_drops_and_hidden_left_deck_never_leaks_to_copies() {
    let cards = vec![
        spell("TOP_CARD", 96090, 3, None, &[]),
        spell("MID_CARD", 96091, 4, None, &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    feed_script(
        &mut t,
        &mut p,
        "@1 STEP=MAIN_ACTION\n@1 TURN=4\n@3 CURRENT_PLAYER=1",
    );
    // Register two known cards in opp DECK: 80 on Top, 81 non-top (no position).
    t.note_deck_known(
        80,
        2,
        "TOP_CARD",
        hm_contract::types::DeckKnownSource::Dredge,
        Some(hm_contract::types::DeckPosition::Named(
            hm_contract::types::DeckPositionNamed::Top,
        )),
    );
    t.note_deck_known(
        81,
        2,
        "MID_CARD",
        hm_contract::types::DeckKnownSource::Reveal,
        None,
    );
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=80 CardID=",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:01.0100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
            "D 12:00:01.0100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:01.0100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:01.0200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=89 CardID=",
            "D 12:00:01.0200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:01.0200000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:01.1000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=80 tag=ZONE value=HAND",
            "D 12:00:01.1100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=ZONE value=HAND",
        ],
    );
    let known_ids: Vec<String> = t
        .opp_vm()
        .deck_known
        .into_iter()
        .map(|k| k.card_id)
        .collect();
    assert!(
        !known_ids.contains(&"TOP_CARD".to_owned()),
        "Top-of-deck card 80 MUST drop from opp_vm().deck_known when drawn: {known_ids:?}"
    );
    assert!(
        known_ids.contains(&"MID_CARD".to_owned()),
        "Non-top card 81 drawn hidden MUST stay in opp_vm().deck_known (zero set-diff leak): {known_ids:?}"
    );

    // A new opp deck card 82 with COPIED_FROM_ENTITY_ID=81 must NOT learn MID_CARD from hidden_left_deck entry 81!
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:02.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=COPIED_FROM_ENTITY_ID value=81",
            "D 12:00:02.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    assert!(
        !t.cs.history.deck_known.opp.contains_key(&82),
        "COPIED_FROM_ENTITY_ID=81 must NOT leak MID_CARD from retained hidden_left_deck entry 81"
    );

    // Publicly revealing 81 in HAND drops MID_CARD from opp_vm().deck_known!
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:03.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=81 CardID=MID_CARD",
            "D 12:00:03.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:03.0000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:03.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    assert!(
        !t.opp_vm()
            .deck_known
            .iter()
            .any(|k| k.card_id == "MID_CARD"),
        "public SHOW_ENTITY reveal of 81 in opp hand must remove MID_CARD from opp_vm().deck_known"
    );
}

const R17_1_RECONNECT_HEAD: &str = "CREATE_GAME
GameEntity EntityID=1
:STEP=MAIN_ACTION
Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
:t=PLAYER
Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
:t=PLAYER
";

/// R17.1-01 [P0]: In-client reconnect snapshot must NOT leak hidden opp hand / secret / setaside
/// identities from `deck_known.opp` / `opp_deck_origin`, and must keep non-top retained cards in
/// `opp_vm().deck_known` (both drawn before disconnect and drawn while disconnected).
#[test]
fn r17_1_01_reconnect_snapshot_zero_leak_for_hidden_opp_hand_secret_and_deck_known() {
    let mut secret = spell("EX1_287", 113, 3, Some("ARCANE"), &["SECRET"]);
    secret.card_class = Some("MAGE".into());
    let cards = vec![
        spell("TOY_879", 105_472, 7, None, &[]),
        spell("TOY_879t", 108_611, 2, None, &[]),
        spell("SHUFFLED_BOMB", 99_991, 5, None, &[]),
        secret,
        minion("MIS_308", 108_980, 4, 4, 4, &[], &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    // Setup opp deck: filler 99 + TOY_879t (100) + joust-known secret EX1_287 (101) + SHUFFLED_BOMB (102).
    feed_script(
        &mut t,
        &mut p,
        "+21 MIS_308\n:t=M\n:p=1\n:z=PLAY\n\
         +30 TOY_879\n:t=S\n:p=1\n:z=HAND\n\
         +99\n:p=2\n:z=DECK\n\
         +101\n:p=2\n:z=DECK\n\
         +102\n:p=2\n:z=DECK\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=7\n@2 CURRENT_PLAYER=1\n\
         >PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n\
         +100\n:p=2\n:z=DECK\n@100 DISPLAYED_CREATOR=30\n\
         ~100 TOY_879t\n:t=S\n:p=2\n:CREATOR=30\n:z=DECK\n\
         HIDE_ENTITY - Entity=100 tag=ZONE value=DECK\n\
         +111 MIS_308\n:t=M\n:p=2\n:CREATOR=30\n:z=SETASIDE\n@111 COPIED_FROM_ENTITY_ID=21\n@21 z=REMOVEDFROMGAME\n\
         .\n@30 z=GRAVEYARD\n.\n\
         @1 STEP=MAIN_ACTION",
    );
    // Joust-reveal 101 (EX1_287) and reveal 102 (SHUFFLED_BOMB) in opp DECK (both non-top).
    t.note_deck_known(
        101,
        2,
        "EX1_287",
        hm_contract::types::DeckKnownSource::Joust,
        None,
    );
    t.note_deck_known(
        102,
        2,
        "SHUFFLED_BOMB",
        hm_contract::types::DeckKnownSource::Reveal,
        None,
    );
    // Before disconnect: opp draws 100 (TOY_879t) hidden into HAND and moves 101 (EX1_287) hidden into SECRET.
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=100 tag=ZONE value=HAND",
            "D 12:00:01.1000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=101 tag=ZONE value=SECRET",
            "D 12:00:01.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    assert_eq!(
        t.opp_vm()
            .hand
            .iter()
            .find(|c| c.entity_id == 100)
            .and_then(|c| c.card_id.as_deref()),
        None
    );
    assert!(!t.cs.opp_known_secrets.contains_key(&101));

    // In-client reconnect snapshot:
    // - 99 still in opp DECK (so counts.deck.opp == 1 > 0)
    // - 100 still hidden in opp HAND
    // - 101 still hidden in opp SECRET
    // - 102 was drawn hidden into opp HAND *while disconnected*!
    let mut p_rec = PowerLogParser::new();
    feed_script(
        &mut t,
        &mut p_rec,
        &format!(
            "{R17_1_RECONNECT_HEAD}\
             +4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
             +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
             +99\n:p=2\n:z=DECK\n\
             +100\n:p=2\n:z=HAND\n\
             +101\n:p=2\n:z=SECRET\n\
             +102\n:p=2\n:z=HAND\n\
             @1 STEP=MAIN_ACTION"
        ),
    );

    let opp = t.opp_vm();
    assert_eq!(
        opp.hand
            .iter()
            .find(|c| c.entity_id == 100)
            .expect("100 in opp hand after reconnect")
            .card_id,
        None,
        "reconnect snapshot must NOT leak TOY_879t into hidden opp hand 100"
    );
    assert_eq!(
        opp.hand
            .iter()
            .find(|c| c.entity_id == 102)
            .expect("102 in opp hand after reconnect")
            .card_id,
        None,
        "reconnect snapshot must NOT leak disconnected-drawn SHUFFLED_BOMB into hidden opp hand 102"
    );
    assert!(
        !t.cs.opp_known_secrets.contains_key(&101),
        "reconnect snapshot must NOT leak hidden opp secret 101 from deck_known.opp: {:?}",
        t.cs.opp_known_secrets
    );
    let known_ids: Vec<&str> = opp.deck_known.iter().map(|k| k.card_id.as_str()).collect();
    assert!(
        known_ids.contains(&"TOY_879t")
            && known_ids.contains(&"EX1_287")
            && known_ids.contains(&"SHUFFLED_BOMB"),
        "reconnect snapshot must retain all hidden-left-deck entries in opp_vm().deck_known (zero set-diff leak): {known_ids:?}"
    );
}

/// R17.1-02 [P1]: Opponent dredged card shuffled or displaced from Top must NEVER receive
/// the `dredged` badge when drawn later, whereas an undisturbed Top dredge still gets `dredged == true`.
#[test]
fn r17_1_02_opp_dredge_shuffled_or_displaced_never_leaks_dredged_badge() {
    use hm_contract::types::{DeckKnownSource, DeckPosition, DeckPositionNamed};

    let cards = vec![
        spell("CS2_029", 315, 4, Some("FIRE"), &[]),
        spell("CS2_023", 555, 3, Some("ARCANE"), &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=69 CardID=",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=70 CardID=",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=71 CardID=",
            "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1300000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=72 CardID=",
            "D 12:00:00.1300000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1300000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1400000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=73 CardID=",
            "D 12:00:00.1400000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1400000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1500000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=74 CardID=",
            "D 12:00:00.1500000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1500000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );

    // Case A: Opp dredges 70 (known) and 71 (anonymous), then shuffles -> neither gets dredged badge.
    t.feed_power_events(
        &[
            PowerEvent::DeckEdge {
                entity_id: 70,
                controller: 2,
                card_id: "CS2_029".into(),
                edge: DeckPositionNamed::Top,
                observed_cost: None,
                dredged: true,
            },
            PowerEvent::DeckEdge {
                entity_id: 71,
                controller: 2,
                card_id: String::new(),
                edge: DeckPositionNamed::Top,
                observed_cost: None,
                dredged: true,
            },
            PowerEvent::DeckShuffled { player_id: 2 },
        ],
        false,
        true,
    );
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=70 tag=ZONE value=HAND",
            "D 12:00:01.0100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=71 tag=ZONE value=HAND",
        ],
    );
    for eid in [70, 71] {
        let slot = t
            .opp_vm()
            .hand
            .into_iter()
            .find(|c| c.entity_id == eid)
            .expect("drawn hand slot");
        assert_ne!(
            slot.dredged,
            Some(true),
            "shuffled opp dredged card {eid} must NOT carry dredged badge: {slot:?}"
        );
    }

    // Case B: Opp dredges 72 to Top, then 73 is placed on Top (displacing 72) -> drawing 72 must NOT get dredged badge.
    t.feed_power_events(
        &[
            PowerEvent::DeckEdge {
                entity_id: 72,
                controller: 2,
                card_id: "CS2_023".into(),
                edge: DeckPositionNamed::Top,
                observed_cost: None,
                dredged: true,
            },
            PowerEvent::DeckEdge {
                entity_id: 73,
                controller: 2,
                card_id: "CS2_029".into(),
                edge: DeckPositionNamed::Top,
                observed_cost: None,
                dredged: false,
            },
        ],
        false,
        true,
    );
    feed_raw(
        &mut t,
        &mut p,
        &["D 12:00:02.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=72 tag=ZONE value=HAND"],
    );
    let slot72 = t
        .opp_vm()
        .hand
        .into_iter()
        .find(|c| c.entity_id == 72)
        .expect("72 in opp hand");
    assert_ne!(
        slot72.dredged,
        Some(true),
        "displaced opp dredged card 72 must NOT carry dredged badge: {slot72:?}"
    );

    // Case C (control): Undisturbed Top dredge 74 drawn immediately DOES receive dredged == true.
    t.note_deck_known(
        74,
        2,
        "CS2_029",
        DeckKnownSource::Dredge,
        Some(DeckPosition::Named(DeckPositionNamed::Top)),
    );
    feed_raw(
        &mut t,
        &mut p,
        &["D 12:00:03.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=74 tag=ZONE value=HAND"],
    );
    let slot74 = t
        .opp_vm()
        .hand
        .into_iter()
        .find(|c| c.entity_id == 74)
        .expect("74 in opp hand");
    assert_eq!(
        slot74.dredged,
        Some(true),
        "undisturbed Top dredged card 74 MUST keep dredged badge: {slot74:?}"
    );
}

/// R17.1-03 [P1]: Hovering a retained `opp_vm().deck_known` Repackaged Box (`TOY_879t`) row
/// must return the EXACT same `CardRelatedContext` before and after hidden draw (0-bit hover side channel)
/// while keeping the sealed minions list intact.
#[test]
fn r17_1_03_hover_retained_deck_known_repackaged_box_zero_side_channel() {
    let cards = vec![
        spell("TOY_879", 105_472, 7, None, &[]),
        spell("TOY_879t", 108_611, 2, None, &[]),
        minion("MIS_308", 108_980, 4, 4, 4, &[], &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    feed_script(
        &mut t,
        &mut p,
        "+21 MIS_308\n:t=M\n:p=1\n:z=PLAY\n\
         +22 MIS_308\n:t=M\n:p=2\n:z=PLAY\n\
         +30 TOY_879\n:t=S\n:p=1\n:z=HAND\n\
         +99\n:p=2\n:z=DECK\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=7\n@2 CURRENT_PLAYER=1\n\
         >PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n\
         +100\n:p=2\n:z=DECK\n@100 DISPLAYED_CREATOR=30\n\
         ~100 TOY_879t\n:t=S\n:p=2\n:CREATOR=30\n:z=DECK\n\
         HIDE_ENTITY - Entity=100 tag=ZONE value=DECK\n\
         +101 MIS_308\n:t=M\n:p=2\n:CREATOR=30\n:z=SETASIDE\n@101 COPIED_FROM_ENTITY_ID=21\n@21 z=REMOVEDFROMGAME\n\
         +102 MIS_308\n:t=M\n:p=2\n:CREATOR=30\n:z=SETASIDE\n@102 COPIED_FROM_ENTITY_ID=22\n@22 z=REMOVEDFROMGAME\n\
         .\n@30 z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION",
    );
    let hover_ctx = scenario::ctx(MatchSide::Opp, Some(100));
    let before = t.card_related_context("TOY_879t", Some(&hover_ctx));
    let before_ids: Vec<&str> = before
        .dynamic
        .as_ref()
        .expect("before draw: Repackaged Box shows sealed minions")
        .cards
        .iter()
        .map(|c| c.card_id.as_str())
        .collect();
    assert_eq!(before_ids, vec!["MIS_308", "MIS_308"]);

    // Opp draws box 100 hidden into HAND (filler 99 remains in opp DECK so deck_known retains 100).
    feed_script(&mut t, &mut p, "@100 z=HAND\n@1 STEP=MAIN_ACTION");
    assert_eq!(
        t.opp_vm()
            .hand
            .into_iter()
            .find(|c| c.entity_id == 100)
            .expect("100 in opp hand")
            .card_id,
        None
    );
    assert!(t
        .opp_vm()
        .deck_known
        .iter()
        .any(|k| k.card_id == "TOY_879t" && k.entity_id == Some(100)));

    let after = t.card_related_context("TOY_879t", Some(&hover_ctx));
    assert_eq!(
        format!("{after:?}"),
        format!("{before:?}"),
        "hovering retained opp_vm().deck_known TOY_879t row must be 100% identical before & after hidden draw (0-bit side channel)"
    );
}

/// R17.1-04 [P2]: Symmetric zero-leak end-to-end verification across opp deck proofs and relative pools:
/// 2-card opp deck `[81: known spell CS2_029, 82: unknown minion]` -> drawing `81` hidden vs drawing `82` hidden
/// must yield 100% identical outputs for `opp_vm().deck_known`, Yogg-in-the-Box (`TOY_372` / `current_deck_has_minion`),
/// Deck of Lunacy (`DMF_108` / `DeckSpells`), Hipster (`ETC_103` / `confirmed_opponent_deck_spells`),
/// and opponent-deck pool queries (`TIME_432` / `related_deck_unknown`).
#[test]
fn r17_1_04_opp_deck_proofs_and_relative_pools_symmetric_zero_leak() {
    let build_pair = |draw_entity: i64| {
        let mut fireball = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fireball.card_class = Some("MAGE".into());
        fireball.collectible = true;
        let mut frostbolt = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        frostbolt.card_class = Some("MAGE".into());
        frostbolt.collectible = true;
        let mut flamestrike = spell("CS2_032", 1004, 7, Some("FIRE"), &[]);
        flamestrike.card_class = Some("MAGE".into());
        flamestrike.collectible = true;
        let mut lunacy = spell("DMF_108", 61_587, 2, Some("ARCANE"), &[]);
        lunacy.card_class = Some("MAGE".into());
        lunacy.collectible = true;
        let mut yogg_box = spell("TOY_372", 105_438, 8, None, &[]);
        yogg_box.card_class = Some("MAGE".into());
        yogg_box.collectible = true;
        let mut hipster = minion("ETC_103", 91_989, 3, 1, 3, &[], &["BATTLECRY"]);
        hipster.card_class = Some("NEUTRAL".into());
        hipster.collectible = true;
        let mut unknown_minion = minion("CS2_182", 90, 4, 4, 5, &[], &[]);
        unknown_minion.card_class = Some("NEUTRAL".into());
        unknown_minion.collectible = true;

        let (mut t, mut p) = started_tracker(vec![
            fireball,
            frostbolt,
            flamestrike,
            lunacy,
            yogg_box,
            hipster,
            unknown_minion,
        ]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(
            81,
            2,
            "CS2_029",
            hm_contract::types::DeckKnownSource::Reveal,
            None,
        );
        t.cs.entity_cost.insert(81, 4);
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!("D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={draw_entity} tag=ZONE value=HAND"),
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t
    };

    let t_known = build_pair(81);
    let t_unknown = build_pair(82);

    assert_eq!(
        t_known.opp_vm().deck_known,
        t_unknown.opp_vm().deck_known,
        "opp_vm().deck_known must be identical whether 81 or 82 was drawn"
    );
    assert_eq!(
        t_known.dynamic_related_for("DMF_108", MatchSide::Opp, None),
        None,
        "DeckSpells must NOT assume CS2_029 is guaranteed in opp deck after a hidden non-top draw"
    );
    assert_eq!(
        t_known.dynamic_related_for("DMF_108", MatchSide::Opp, None),
        t_unknown.dynamic_related_for("DMF_108", MatchSide::Opp, None),
        "DeckSpells output must be symmetric between drawing 81 vs 82"
    );
    assert_eq!(
        t_known.dynamic_related_for("TOY_372", MatchSide::Opp, None),
        t_unknown.dynamic_related_for("TOY_372", MatchSide::Opp, None),
        "current_deck_has_minion (TOY_372) must be symmetric between drawing 81 vs 82"
    );
    assert_eq!(
        t_known.dynamic_related_for("ETC_103", MatchSide::Me, None),
        t_unknown.dynamic_related_for("ETC_103", MatchSide::Me, None),
        "confirmed_opponent_deck_spells (ETC_103) must be symmetric between drawing 81 vs 82"
    );
}

/// R17.1-05 [P2]: A card promoted to visible Top by `deck_ends` (80 placed Top -> 81 placed Top ->
/// 81 drawn -> 80 promoted to `deck_ends.opp.top_card()`) MUST drop from `opp_vm().deck_known` when drawn hidden.
#[test]
fn r17_1_05_deck_ends_promoted_top_drops_on_hidden_draw() {
    use hm_contract::types::DeckPositionNamed;

    let cards = vec![
        spell("TOP_A", 99_910, 1, None, &[]),
        spell("TOP_B", 99_911, 2, None, &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=99 CardID=",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=80 CardID=",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
            "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    // 80 placed Top -> 81 placed Top (clears 80's entry.position to None, pushes 81 above 80 in deck_ends).
    t.feed_power_events(
        &[
            PowerEvent::DeckEdge {
                entity_id: 80,
                controller: 2,
                card_id: "TOP_A".into(),
                edge: DeckPositionNamed::Top,
                observed_cost: None,
                dredged: false,
            },
            PowerEvent::DeckEdge {
                entity_id: 81,
                controller: 2,
                card_id: "TOP_B".into(),
                edge: DeckPositionNamed::Top,
                observed_cost: None,
                dredged: false,
            },
        ],
        false,
        true,
    );
    assert_eq!(t.cs.history.deck_known.opp[&80].position, None);

    // Draw 81 (Top) -> 81 drops and 80 is promoted to Top by deck_ends.
    feed_raw(
        &mut t,
        &mut p,
        &["D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=ZONE value=HAND"],
    );
    let after_81 = t.opp_vm().deck_known;
    assert!(!after_81.iter().any(|k| k.card_id == "TOP_B"));
    assert!(
        after_81.iter().any(|k| {
            k.card_id == "TOP_A"
                && k.position
                    == Some(hm_contract::types::DeckPosition::Named(
                        DeckPositionNamed::Top,
                    ))
        }),
        "80 (TOP_A) should be promoted to visible Top after 81 is drawn: {after_81:?}"
    );

    // Draw 80 (hidden) -> MUST drop from opp_vm().deck_known because it was promoted Top!
    feed_raw(
        &mut t,
        &mut p,
        &["D 12:00:02.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=80 tag=ZONE value=HAND"],
    );
    assert!(
        !t.opp_vm().deck_known.iter().any(|k| k.card_id == "TOP_A"),
        "promoted Top card 80 (TOP_A) MUST drop from opp_vm().deck_known when drawn hidden: {:?}",
        t.opp_vm().deck_known
    );
}

/// R17.1-06 [P2]: Merged `Zone`+`CONTROLLER` steal (from opp HAND or opp DECK into my HAND)
/// must drop `deck_known.opp`, and retained hidden opp cards must not stay as ghosts.
#[test]
fn r17_1_06_merged_zone_controller_steal_clears_deck_known_opp() {
    let cards = vec![
        spell("SHUFFLED_A", 99_920, 3, None, &[]),
        spell("SHUFFLED_B", 99_921, 3, None, &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=99 CardID=",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=70 CardID=",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=71 CardID=",
            "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    t.note_deck_known(
        70,
        2,
        "SHUFFLED_A",
        hm_contract::types::DeckKnownSource::Reveal,
        None,
    );
    t.note_deck_known(
        71,
        2,
        "SHUFFLED_B",
        hm_contract::types::DeckKnownSource::Reveal,
        None,
    );
    // 70 drawn hidden into opp HAND -> retained in deck_known.opp.
    feed_raw(
        &mut t,
        &mut p,
        &["D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=70 tag=ZONE value=HAND"],
    );
    assert!(t
        .opp_vm()
        .deck_known
        .iter()
        .any(|k| k.card_id == "SHUFFLED_A"));

    // Merged Zone+CONTROLLER steal of 70 from opp HAND to my HAND (even with empty card_id)
    // and merged Zone+CONTROLLER steal of 71 directly from opp DECK to my HAND!
    let mut p2 = PowerLogParser::new();
    let _ = ranked_header(&mut p2);
    let mut base_zone = scenario::lines(&mut p2, "+70\n:p=1\n:z=HAND\n@1 STEP=MAIN_ACTION")
        .into_iter()
        .find(|e| matches!(e, PowerEvent::Zone { entity_id: 70, .. }))
        .expect("base Zone event");
    if let PowerEvent::Zone {
        card_id,
        controller,
        from_controller,
        from,
        to,
        ..
    } = &mut base_zone
    {
        card_id.clear();
        *controller = 1;
        *from_controller = Some(2);
        *from = "HAND".into();
        *to = "HAND".into();
    }
    let steal_70 = base_zone.clone();
    let mut steal_71 = base_zone;
    if let PowerEvent::Zone {
        entity_id, from, ..
    } = &mut steal_71
    {
        *entity_id = 71;
        *from = "DECK".into();
    }
    t.feed_power_events(&[steal_70, steal_71], false, true);

    assert!(
        !t.opp_vm()
            .deck_known
            .iter()
            .any(|k| k.card_id == "SHUFFLED_A" || k.card_id == "SHUFFLED_B"),
        "merged Zone+CONTROLLER steals from opp HAND/DECK must drop deck_known.opp: {:?}",
        t.opp_vm().deck_known
    );
}

/// R17.2-01 [P0]: Anonymous opponent dredge (`card_id == ""`) picking known 81 (World A) vs
/// unknown 82 (World B) must produce 100% identical `opp_vm().deck_known` & deck proofs both
/// right after dredging and after drawing, while preserving the `Dredged` badge on the drawn hand slot.
#[test]
fn r17_2_01_anonymous_opp_dredge_world_a_vs_b_symmetry_and_dredged_badge() {
    use hm_contract::types::{DeckKnownSource, DeckPosition, DeckPositionNamed};

    let run_world = |dredged_eid: i64, observed_cost: Option<i64>, do_dredge: bool| {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.card_class = Some("MAGE".into());
        fb.collectible = true;
        let mut top_a = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        top_a.card_class = Some("MAGE".into());
        top_a.collectible = true;
        let mut flamestrike = spell("CS2_032", 1004, 7, Some("FIRE"), &[]);
        flamestrike.card_class = Some("MAGE".into());
        flamestrike.collectible = true;
        let mut lunacy = spell("DMF_108", 61_587, 2, Some("ARCANE"), &[]);
        lunacy.card_class = Some("MAGE".into());
        lunacy.collectible = true;
        let mut hipster = minion("ETC_103", 91_989, 3, 1, 3, &[], &["BATTLECRY"]);
        hipster.card_class = Some("NEUTRAL".into());
        hipster.collectible = true;

        let (mut t, mut p) = started_tracker(vec![fb, top_a, flamestrike, lunacy, hipster]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=80 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(
            80,
            2,
            "CS2_024",
            DeckKnownSource::Reveal,
            Some(DeckPosition::Named(DeckPositionNamed::Top)),
        );
        t.note_deck_known(81, 2, "CS2_029", DeckKnownSource::Reveal, None);
        // Deck-phase cost cached on revealed entity 81 (e.g. bomb / plague / joust / FULL_ENTITY COST).
        t.cs.entity_cost.insert(81, 4);

        if do_dredge {
            t.feed_power_events(
                &[PowerEvent::DeckEdge {
                    entity_id: dredged_eid,
                    controller: 2,
                    card_id: String::new(),
                    edge: DeckPositionNamed::Top,
                    observed_cost,
                    dredged: true,
                }],
                false,
                true,
            );
        }
        let after_dredge_known = t.opp_vm().deck_known;

        // Draw the card hidden into opp HAND.
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={dredged_eid} tag=ZONE value=HAND"
                ),
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        let after_draw_known = t.opp_vm().deck_known;
        let hand_slot = t
            .opp_vm()
            .hand
            .into_iter()
            .find(|c| c.entity_id == dredged_eid)
            .expect("drawn hand slot");
        let lunacy_vm = t.dynamic_related_for("DMF_108", MatchSide::Opp, None);
        let hipster_vm = t.dynamic_related_for("ETC_103", MatchSide::Me, None);
        (
            after_dredge_known,
            after_draw_known,
            hand_slot,
            lunacy_vm,
            hipster_vm,
        )
    };

    // Case 1: Lavagorger anonymous dredge with public observed_cost = Some(4).
    let (dredge_a, draw_a, hand_a, lunacy_a, hipster_a) = run_world(81, Some(4), true);
    let (dredge_b, draw_b, hand_b, lunacy_b, hipster_b) = run_world(82, Some(4), true);

    assert_eq!(
        dredge_a, dredge_b,
        "anonymous opp dredge must produce 100% identical opp_vm().deck_known in World A vs World B"
    );
    assert!(
        dredge_a.iter().all(|k| k.position.is_none()),
        "anonymous opp dredge must symmetrically clear Top on all deck_known.opp entries: {dredge_a:?}"
    );
    assert_eq!(
        draw_a, draw_b,
        "drawing anonymously dredged 81 vs 82 must keep identical opp_vm().deck_known (zero deletion leak)"
    );
    assert!(
        draw_a.iter().any(|k| k.card_id == "CS2_029"),
        "81 must remain retained in opp_vm().deck_known after anonymous dredge draw: {draw_a:?}"
    );
    assert_eq!(hand_a.card_id, None);
    assert_eq!(hand_b.card_id, None);
    assert_eq!(
        hand_a.cost,
        Some(4),
        "public Lavagorger armor cost 4 must stay visible on World A dredged hand slot"
    );
    assert_eq!(
        hand_b.cost,
        Some(4),
        "public Lavagorger armor cost 4 must stay visible on World B dredged hand slot"
    );
    assert_eq!(
        hand_a.dredged,
        Some(true),
        "World A hidden dredged slot must still carry Dredged badge"
    );
    assert_eq!(
        hand_b.dredged,
        Some(true),
        "World B hidden dredged slot must still carry Dredged badge"
    );
    assert_eq!(lunacy_a, None);
    assert_eq!(lunacy_a, lunacy_b);
    assert_eq!(hipster_a, hipster_b);

    // Case 2 (R17.3-03 P0): Normal non-top hidden draw (NO dredge) of 81 (cached deck cost=4) vs 82.
    let (_, norm_draw_a, norm_hand_a, _, _) = run_world(81, None, false);
    let (_, norm_draw_b, norm_hand_b, _, _) = run_world(82, None, false);
    assert_eq!(norm_draw_a, norm_draw_b);
    assert_eq!(
        norm_hand_a.cost, None,
        "R17.3-03 P0: hidden non-top draw of revealed deck card 81 MUST NOT leak cached deck entity_cost=4"
    );
    assert_eq!(norm_hand_b.cost, None);
    assert_eq!(norm_hand_a.dredged, norm_hand_b.dredged);

    // Case 3 (R17.3-03 P0): Anonymous dredge with observed_cost = None (non-Lavagorger dredge)
    // MUST NOT leak stale deck entity_cost=4 from 81 while still setting Dredged badge identically.
    let (_, anon_draw_a, anon_hand_a, _, _) = run_world(81, None, true);
    let (_, anon_draw_b, anon_hand_b, _, _) = run_world(82, None, true);
    assert_eq!(anon_draw_a, anon_draw_b);
    assert_eq!(
        anon_hand_a.cost, None,
        "R17.3-03 P0: anonymous dredge (observed_cost=None) of 81 MUST NOT leak stale deck entity_cost=4"
    );
    assert_eq!(anon_hand_b.cost, None);
    assert_eq!(anon_hand_a.dredged, Some(true));
    assert_eq!(anon_hand_b.dredged, Some(true));
}

/// R17.2-02 [P1]: Known `Bottom` card in `deck_known.opp` must retain its `Bottom` badge
/// when opp performs a hidden non-top draw or hidden DECK->SECRET move (World A vs World B),
/// and drop cleanly when publicly revealed/played.
#[test]
fn r17_2_02_bottom_badge_preserved_on_hidden_non_top_draw_and_secret_world_a_vs_b() {
    use hm_contract::types::DeckPositionNamed;

    for dest in ["HAND", "SECRET"] {
        let run_world = |moved_eid: i64| {
            let mut secret = spell("EX1_287", 113, 3, Some("ARCANE"), &["SECRET"]);
            secret.card_class = Some("MAGE".into());
            let (mut t, mut p) = started_tracker(vec![secret]);
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                    "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                    "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            t.feed_power_events(
                &[PowerEvent::DeckEdge {
                    entity_id: 81,
                    controller: 2,
                    card_id: "EX1_287".into(),
                    edge: DeckPositionNamed::Bottom,
                    observed_cost: None,
                    dredged: false,
                }],
                false,
                true,
            );
            feed_raw(
                &mut t,
                &mut p,
                &[
                    &format!(
                        "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={moved_eid} tag=ZONE value={dest}"
                    ),
                    "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            (t, p)
        };

        let (mut ta, mut pa) = run_world(81);
        let (tb, _) = run_world(82);
        let ka = ta.opp_vm().deck_known;
        let kb = tb.opp_vm().deck_known;
        assert_eq!(
            ka, kb,
            "hidden DECK->{dest} of Bottom card 81 vs unknown 82 must keep identical opp_vm().deck_known"
        );
        assert!(
            ka.iter().any(|k| {
                k.card_id == "EX1_287"
                    && k.position
                        == Some(hm_contract::types::DeckPosition::Named(
                            DeckPositionNamed::Bottom,
                        ))
            }),
            "Bottom badge MUST stay visible after hidden DECK->{dest}: {ka:?}"
        );

        // Public reveal/play of 81 cleanly removes it from deck_known.opp and deck_ends.opp.
        feed_raw(
            &mut ta,
            &mut pa,
            &[
                "D 12:00:02.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=81 CardID=EX1_287",
                "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                &format!("D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=ZONE value={dest}"),
                "D 12:00:02.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        assert!(
            !ta.opp_vm()
                .deck_known
                .iter()
                .any(|k| k.card_id == "EX1_287"),
            "public reveal of 81 in {dest} must drop EX1_287 from deck_known.opp"
        );
    }
}

/// R17.2-03 [P1]: Retained Beatrix copies must have 0-bit hover side channel before vs after hidden draw,
/// and a Beatrix copy publicly known at Top must NOT resurrect into `opp_vm().deck_known` after being drawn.
#[test]
fn r17_2_03_beatrix_retained_hover_zero_leak_and_known_top_never_resurrects() {
    use hm_contract::types::DeckPositionNamed;

    let mut beatrix = minion("JAIL_397", 120_100, 6, 6, 6, &[], &[]);
    beatrix.collectible = true;
    let mut copy_minion = minion("CS2_182", 90, 2, 2, 3, &[], &["FORGE"]);
    copy_minion.collectible = true;

    let (mut t, mut p) = started_tracker(vec![beatrix, copy_minion]);
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=99 CardID=",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=201 CardID=",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=202 CardID=",
            "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    t.feed_power_events(
        &[PowerEvent::BeatrixDeckCopies {
            source: 50,
            controller: 2,
            copies: vec![(201, Some("CS2_182".into())), (202, Some("CS2_182".into()))],
        }],
        false,
        true,
    );

    // Part A: Retained non-top Beatrix copy 201 hovered before vs after hidden draw + hidden hand forge.
    let ctx201 = scenario::ctx(MatchSide::Opp, Some(201));
    let before = t.card_related_context("CS2_182", Some(&ctx201));
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=201 tag=ZONE value=HAND",
            "D 12:00:01.0200000 GameState.DebugPrintPower() - TAG_CHANGE Entity=201 tag=FORGE_REVEALED value=1",
            "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    let after = t.card_related_context("CS2_182", Some(&ctx201));
    assert_eq!(
        format!("{after:?}"),
        format!("{before:?}"),
        "hovering retained Beatrix copy 201 must be 100% identical before & after hidden draw/forge"
    );

    // Part B: Place Beatrix copy 202 on known Top -> draw 202 hidden -> MUST NOT resurrect!
    t.feed_power_events(
        &[PowerEvent::DeckEdge {
            entity_id: 202,
            controller: 2,
            card_id: "CS2_182".into(),
            edge: DeckPositionNamed::Top,
            observed_cost: None,
            dredged: false,
        }],
        false,
        true,
    );
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:02.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=202 tag=ZONE value=HAND",
            "D 12:00:02.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    assert!(
        !t.opp_vm()
            .deck_known
            .iter()
            .any(|k| k.entity_id == Some(202)),
        "known Top Beatrix copy 202 MUST drop and NEVER resurrect via beatrix_deck_faces: {:?}",
        t.opp_vm().deck_known
    );
}

/// R17.2-04 [P1] + R17.3-10 hardening: Hovering retained `deck_known.opp` rows across all 8
/// opp-hand-sensitive branches (`SCH_522`, `BOT_254`, `DEEP_003`, `MEND_300`, `CATA_585`,
/// `ETC_028` Soloist, `JAIL_986` Frantic Forger, `WW_384` Quickdraw) must return 100% identical
/// `CardRelatedContext` before and after hidden non-top draw into `opp_hand`, AND must genuinely
/// diverge once `81` is publicly revealed in `opp_hand` (non-vacuous positive control).
#[test]
fn r17_2_04_seven_opp_hand_hover_side_channels_zero_leak_before_vs_after_hidden_draw() {
    use hm_contract::types::DeckKnownSource;

    let cases: &[(&str, i64, &str)] = &[
        ("SCH_522", 59_752, "MINION"),
        ("BOT_254", 48_803, "SPELL"),
        ("DEEP_003", 102_531, "SPELL"),
        ("MEND_300", 125_300, "MINION"),
        ("CATA_585", 130_585, "SPELL"),
        ("ETC_028", 90_692, "MINION"),
        ("JAIL_986", 120_986, "MINION"),
        ("WW_384", 101_955, "MINION"),
    ];

    for &(cid, dbf, ctype) in cases {
        let mut target = if ctype == "SPELL" {
            spell(cid, dbf, 4, None, &[])
        } else {
            minion(cid, dbf, 4, 3, 4, &[], &["BATTLECRY"])
        };
        target.card_class = Some("MAGE".into());
        target.collectible = true;

        let mut filler_minion4 = minion("CS2_182", 90, 4, 4, 5, &[], &[]);
        filler_minion4.collectible = true;
        let mut filler_spell = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        filler_spell.card_class = Some("MAGE".into());
        filler_spell.collectible = true;
        let mut cost2_spell = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        cost2_spell.card_class = Some("MAGE".into());
        cost2_spell.collectible = true;
        let mut cost2_minion = minion("CS2_120", 1364, 2, 2, 3, &[], &[]);
        cost2_minion.collectible = true;
        let mut cost3_minion = minion("CS2_124", 289, 3, 3, 1, &[], &[]);
        cost3_minion.collectible = true;
        let mut beast3 = minion("CS2_125", 206, 3, 3, 3, &["BEAST"], &[]);
        beast3.collectible = true;
        let mut beast4 = minion("CS2_127", 285, 4, 4, 4, &["BEAST"], &[]);
        beast4.collectible = true;
        let mut weapon3 = card("CS2_106", 401, "WEAPON");
        weapon3.cost = 3;
        weapon3.attack = Some(3);
        weapon3.durability = Some(2);
        weapon3.collectible = true;

        let (mut t, mut p) = started_tracker(vec![
            target,
            filler_minion4,
            filler_spell,
            cost2_spell,
            cost2_minion,
            cost3_minion,
            beast3,
            beast4,
            weapon3,
        ]);
        let code = encode_deckstring(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(315, 1)],
            sideboards: vec![],
        })
        .expect("deckstring");
        t.set_active_deck(&code).expect("set_active_deck");
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0500000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=11 CardID=CS2_029",
                "D 12:00:00.0500000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0500000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.0600000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=60 CardID=CS2_106",
                "D 12:00:00.0600000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.0600000 GameState.DebugPrintPower() -     tag=CARDTYPE value=WEAPON",
                "D 12:00:00.0600000 GameState.DebugPrintPower() -     tag=ATK value=3",
                "D 12:00:00.0600000 GameState.DebugPrintPower() -     tag=DURABILITY value=2",
                "D 12:00:00.0600000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
                "D 12:00:00.0700000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=61 CardID=CS2_120",
                "D 12:00:00.0700000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.0700000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
                "D 12:00:00.0700000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=99 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1200000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=6",
                "D 12:00:00.1300000 GameState.DebugPrintPower() - TAG_CHANGE Entity=3 tag=RESOURCES value=6",
                "D 12:00:00.1400000 GameState.DebugPrintPower() - TAG_CHANGE Entity=3 tag=TEMP_RESOURCES value=0",
                "D 12:00:00.1500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=3 tag=RESOURCES_USED value=0",
                "D 12:00:00.1600000 GameState.DebugPrintPower() - TAG_CHANGE Entity=3 tag=CURRENT_SPELLPOWER value=2",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(81, 2, cid, DeckKnownSource::Reveal, None);
        t.cs.entity_cost.insert(81, 4);

        let ctx = scenario::ctx(MatchSide::Opp, Some(81));
        let before = t.card_related_context(cid, Some(&ctx));

        // Opp draws 81 hidden into HAND (and inject hand-only state that could otherwise leak).
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=ZONE value=HAND",
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.cs.stored_hand_damage.insert(81, 7);
        t.cs.hand_attack.insert(81, 9);

        let after_hidden = t.card_related_context(cid, Some(&ctx));
        assert_eq!(
            format!("{after_hidden:?}"),
            format!("{before:?}"),
            "card {cid} hover on retained deck_known.opp row MUST be identical before & after hidden draw (0-bit side channel)"
        );

        // Positive control (non-vacuous): once 81 is publicly revealed in opp HAND, the live
        // in-hand branch MUST actually activate and differ from `before`!
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:02.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=81 CardID={cid}"
                ),
                "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
                "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=COST value=4",
                "D 12:00:02.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        let control_revealed = t.card_related_context(cid, Some(&ctx));
        assert_ne!(
            format!("{control_revealed:?}"),
            format!("{before:?}"),
            "positive control failed for {cid}: publicly revealing 81 in opp HAND must activate the in-hand branch (no vacuous None==None)"
        );
    }
}

/// R17.2-05 [P1] + R17.3-10 hardening: Reconnect World A (known 81 drawn while disconnected) vs
/// World B (unknown 82 drawn while disconnected) must be 100% symmetric for `pending_deck_exit`,
/// `opp_vm().hand[slot].cost` (R17.3-03 P0), `WW_384` (`known_deck_gen_pool_for_filter` with live
/// non-empty pre-disconnect control on opp deck!), and `JAIL_384` (`starting_deck_highlight` with
/// a real Legendary card in opp deck!).
#[test]
fn r17_2_05_reconnect_world_a_vs_b_symmetry_ww384_and_jail384() {
    use hm_contract::types::DeckKnownSource;

    let run_world = |drawn_eid: i64| {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.card_class = Some("MAGE".into());
        fb.rarity = Some("LEGENDARY".into());
        fb.collectible = true;
        let mut banker = minion("WW_384", 101_955, 3, 2, 4, &[], &["BATTLECRY", "QUICKDRAW"]);
        banker.collectible = true;
        let mut hogger = minion("JAIL_384", 120_384, 5, 4, 4, &[], &[]);
        hogger.collectible = true;

        let (mut t, mut p) = started_tracker(vec![fb, banker, hogger]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1200000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                "D 12:00:00.1300000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=3",
                "D 12:00:00.1500000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=15 CardID=WW_384",
                "D 12:00:00.1500000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.1500000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(81, 2, "CS2_029", DeckKnownSource::Reveal, None);
        t.cs.history.opp_deck_origin.insert(81, "CS2_029".into());
        t.cs.entity_cost.insert(81, 4);

        // Positive controls BEFORE disconnect:
        // 1. Me-side Quickdraw WW_384 (entity 15, source=oppDeck -> Opp deck) exercises
        //    `banker_deck_related` -> `known_deck_gen_pool_for_filter` and MUST see CS2_029!
        // 2. JAIL_384 (startingDeck highlight) MUST highlight original Legendary CS2_029!
        let pre_ww384_me_qd = t.dynamic_related_for("WW_384", MatchSide::Me, Some(15));
        assert!(
            pre_ww384_me_qd
                .as_ref()
                .is_some_and(|vm| vm.cards.iter().any(|c| c.card_id == "CS2_029")),
            "pre-disconnect WW_384 (Me, Quickdraw entity 15) positive control must see CS2_029 in opp deck: {pre_ww384_me_qd:?}"
        );
        let pre_jail =
            t.card_related_context("JAIL_384", Some(&scenario::ctx(MatchSide::Opp, None)));
        assert!(
            pre_jail
                .highlight
                .as_ref()
                .is_some_and(|h| h.cards.iter().any(|c| c.card_id == "CS2_029")),
            "pre-disconnect JAIL_384 positive control must highlight Legendary CS2_029 in opp starting deck: {pre_jail:?}"
        );

        let stay_eid = if drawn_eid == 81 { 82 } else { 81 };
        let mut p_rec = PowerLogParser::new();
        feed_script(
            &mut t,
            &mut p_rec,
            &format!(
                "{R17_1_RECONNECT_HEAD}\
                 +4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
                 +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
                 +15 WW_384\n:p=1\n:t=MINION\n:z=HAND\n\
                 +{stay_eid}\n:p=2\n:z=DECK\n\
                 +{drawn_eid}\n:p=2\n:z=HAND\n\
                 @1 STEP=MAIN_ACTION"
            ),
        );
        t
    };

    let ta = run_world(81);
    let tb = run_world(82);

    assert!(
        ta.cs.pending_deck_exit.values().any(|p| p.opp)
            && tb.cs.pending_deck_exit.values().any(|p| p.opp),
        "both World A and World B must symmetrically record opp pending_deck_exit on reconnect"
    );
    assert_eq!(ta.opp_vm().deck_known, tb.opp_vm().deck_known);
    // R17.3-03 P0 on reconnect: newly hidden drawn hand card must NOT retain stale deck cost 4!
    let slot_a = ta
        .opp_vm()
        .hand
        .into_iter()
        .find(|c| c.entity_id == 81)
        .expect("reconnected hand 81");
    let slot_b = tb
        .opp_vm()
        .hand
        .into_iter()
        .find(|c| c.entity_id == 82)
        .expect("reconnected hand 82");
    assert_eq!(
        slot_a.cost, None,
        "R17.3-03 P0: reconnected hidden drawn 81 must NOT leak stale deck entity_cost=4"
    );
    assert_eq!(slot_b.cost, None);
    assert_eq!(
        ta.dynamic_related_for("WW_384", MatchSide::Opp, None),
        None,
        "after reconnect hidden draw, WW_384 (Opp) must drop CS2_029 proof"
    );
    assert_eq!(
        ta.dynamic_related_for("WW_384", MatchSide::Opp, None),
        tb.dynamic_related_for("WW_384", MatchSide::Opp, None),
        "WW_384 (Opp) known_deck_gen_pool_for_filter must be symmetric after reconnect"
    );
    assert_eq!(
        ta.dynamic_related_for("WW_384", MatchSide::Me, Some(15)),
        tb.dynamic_related_for("WW_384", MatchSide::Me, Some(15)),
        "WW_384 (Me Quickdraw) must be symmetric after reconnect"
    );
    assert_eq!(
        format!(
            "{:?}",
            ta.card_related_context("JAIL_384", Some(&scenario::ctx(MatchSide::Opp, None)))
        ),
        format!(
            "{:?}",
            tb.card_related_context("JAIL_384", Some(&scenario::ctx(MatchSide::Opp, None)))
        ),
        "JAIL_384 starting_deck_highlight must be symmetric after reconnect"
    );
}

/// R17.2-06 [P1]: Hidden `DECK -> DECK` transfer from opp deck to my deck (e.g., King Togwaggle
/// / random deck steal) must NOT leak `deck_known.opp` into my deck or drop `deck_known.opp`
/// (World A vs World B symmetry).
#[test]
fn r17_2_06_transfer_deck_entity_togwaggle_world_a_vs_b_zero_leak() {
    use hm_contract::types::DeckKnownSource;

    let run_world = |stolen_eid: i64| {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.card_class = Some("MAGE".into());
        fb.collectible = true;
        let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        frost.card_class = Some("MAGE".into());
        frost.collectible = true;
        let mut lunacy = spell("DMF_108", 61_587, 2, Some("ARCANE"), &[]);
        lunacy.collectible = true;

        let (mut t, mut p) = started_tracker(vec![fb, frost, lunacy]);
        let code = encode_deckstring(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(662, 1)],
            sideboards: vec![],
        })
        .expect("deckstring");
        t.set_active_deck(&code).expect("set_active_deck");
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=11 CardID=CS2_024",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(81, 2, "CS2_029", DeckKnownSource::Reveal, None);
        t.cs.entity_cost.insert(81, 4);

        // Hidden DECK->DECK steal of stolen_eid from opp (2) into my deck (1).
        let mut p2 = PowerLogParser::new();
        let _ = ranked_header(&mut p2);
        let mut xfer = scenario::lines(&mut p2, "+81\n:p=1\n:z=DECK\n@1 STEP=MAIN_ACTION")
            .into_iter()
            .find(|e| matches!(e, PowerEvent::Zone { entity_id: 81, .. }))
            .expect("base Zone");
        if let PowerEvent::Zone {
            entity_id,
            card_id,
            controller,
            from_controller,
            from,
            to,
            ..
        } = &mut xfer
        {
            *entity_id = stolen_eid;
            card_id.clear();
            *controller = 1;
            *from_controller = Some(2);
            *from = "DECK".into();
            *to = "DECK".into();
        }
        t.feed_power_events(&[xfer], false, true);
        t.cs.counts.deck.opp = 1;
        t.cs.counts.deck.mine = 2;
        t
    };

    let ta = run_world(81);
    let tb = run_world(82);

    assert_eq!(
        format!("{:?}", ta.deck_vm()),
        format!("{:?}", tb.deck_vm()),
        "hidden DECK->DECK transfer of 81 vs 82 must NOT leak CS2_029 into my deck_vm()"
    );
    assert!(
        !ta.cs.created.contains_key("CS2_029"),
        "my created deck bucket must NOT contain CS2_029 after hidden steal: {:?}",
        ta.cs.created
    );
    assert_eq!(
        ta.opp_vm().deck_known,
        tb.opp_vm().deck_known,
        "hidden DECK->DECK transfer of 81 vs 82 must keep identical opp_vm().deck_known"
    );
    assert_eq!(
        ta.dynamic_related_for("DMF_108", MatchSide::Opp, None),
        None
    );
    assert_eq!(
        ta.dynamic_related_for("DMF_108", MatchSide::Opp, None),
        tb.dynamic_related_for("DMF_108", MatchSide::Opp, None)
    );
}

/// R17.2-07 & R17.2-08 [P2]:
/// - (a) Royal Informant / `copied_card_id` revealing a non-collectible token (`TOY_879t`) must NOT peek
///   private `entity_id` to drop `deck_known.opp` (World A vs World B identical);
/// - (b) Anonymous opponent `ZONE_POSITION=1` (`card_id == ""`) on known 81 (World A) vs unknown 82 (World B)
///   must symmetrically clear prior Top 80 without marking 81 as Top.
#[test]
fn r17_2_07_08_copied_card_and_anon_zone_position_world_a_vs_b_symmetry() {
    use hm_contract::types::{DeckKnownSource, DeckPosition, DeckPositionNamed};

    // Part (a): R17.2-07 — duplicate non-collectible token TOY_879t (100 in deck_known.opp, 101 copy in hand).
    let run_informant_world = |rightmost_eid: i64| {
        let mut token = spell("TOY_879t", 108_611, 2, None, &[]);
        token.collectible = false;
        let (mut t, mut p) = started_tracker(vec![token]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=99 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=100 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=101 CardID=",
                "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(100, 2, "TOY_879t", DeckKnownSource::Reveal, None);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=100 tag=ZONE value=HAND",
                "D 12:00:01.0100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=101 tag=ZONE value=HAND",
                "D 12:00:01.0200000 GameState.DebugPrintPower() - TAG_CHANGE Entity=100 tag=ZONE_POSITION value=1",
                "D 12:00:01.0300000 GameState.DebugPrintPower() - TAG_CHANGE Entity=101 tag=ZONE_POSITION value=2",
            ],
        );
        if rightmost_eid == 100 {
            t.cs.entity_pos.insert(100, 2);
            t.cs.entity_pos.insert(101, 1);
        } else {
            t.cs.entity_pos.insert(100, 1);
            t.cs.entity_pos.insert(101, 2);
        }
        // Royal Informant (`TIME_036`): Discover offer with `TOY_879t` + `TIME_036t` sets `copied_card_id` on rightmost opp hand slot!
        t.feed_power_events(
            &[PowerEvent::Discover {
                choice_id: 91,
                player_id: Some(1),
                source_card_id: Some("TIME_036".into()),
                source_entity_id: Some(50),
                originating_card_id: None,
                originating_entity_id: None,
                cards: vec![
                    hm_core::events::DiscoverChoice {
                        entity_id: 301,
                        card_id: "TOY_879t".into(),
                        ..Default::default()
                    },
                    hm_core::events::DiscoverChoice {
                        entity_id: 302,
                        card_id: "TIME_036t".into(),
                        ..Default::default()
                    },
                ],
            }],
            false,
            true,
        );
        // Verify Royal Informant actually revealed `copied_card_id` on rightmost slot in opp_vm().hand!
        assert_eq!(
            t.opp_vm()
                .hand
                .iter()
                .find(|c| c.entity_id == rightmost_eid)
                .and_then(|c| c.card_id.as_deref()),
            Some("TOY_879t"),
            "Royal Informant must project TOY_879t onto rightmost opp hand slot {rightmost_eid}"
        );
        t.opp_vm().deck_known
    };

    let known_a = run_informant_world(100);
    let known_b = run_informant_world(101);
    assert_eq!(
        known_a, known_b,
        "R17.2-07: copied_card_id reveal of non-collectible TOY_879t must NOT peek private entity_id to drop deck_known.opp"
    );
    assert!(
        known_a.iter().any(|k| k.card_id == "TOY_879t"),
        "TOY_879t must remain in deck_known.opp until publicly played/discarded/deck emptied"
    );

    // Part (b): R17.2-08 — anonymous opponent ZONE_POSITION=1 on known 81 vs unknown 82.
    let run_pos_world = |pos1_eid: i64| {
        let cards = vec![
            spell("TOP_A", 99_910, 1, None, &[]),
            spell("MID_B", 99_911, 2, None, &[]),
        ];
        let (mut t, mut p) = started_tracker(cards);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=80 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(
            80,
            2,
            "TOP_A",
            DeckKnownSource::Reveal,
            Some(DeckPosition::Named(DeckPositionNamed::Top)),
        );
        t.note_deck_known(81, 2, "MID_B", DeckKnownSource::Reveal, None);

        feed_raw(
            &mut t,
            &mut p,
            &[&format!(
                "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={pos1_eid} tag=ZONE_POSITION value=1"
            )],
        );
        t.opp_vm().deck_known
    };

    let pos_a = run_pos_world(81);
    let pos_b = run_pos_world(82);
    assert_eq!(
        pos_a, pos_b,
        "R17.2-08: anonymous opp ZONE_POSITION=1 on known 81 vs unknown 82 must be 100% identical"
    );
    assert!(
        pos_a.iter().all(|k| k.position.is_none()),
        "anonymous opp ZONE_POSITION=1 must symmetrically clear Top on 80 and NOT assign Top to 81: {pos_a:?}"
    );
}

/// R17.3-01 & R17.3-02 [P1]:
/// - (a) `BAR_325` (`hand_gen_pool` + `related_hand_unknowns`): hovering retained `deck_known.opp`
///   entity 81 MUST NOT exclude hidden opp hand slot 81 from unknown count (World A == World B),
///   while publicly revealing 81 in opp HAND MUST exclude it (positive control).
/// - (b) `JAIL_313` (`relative_pools` `HandCards` with `excludeSource: true`): hovering retained
///   `deck_known.opp` entity 81 MUST NOT skip hidden opp hand slot 81 to leak `CS2_032`
///   (World A == World B == None), while publicly revealing 81 MUST produce `CS2_032` (positive control).
#[test]
fn r17_3_01_02_hand_gen_pool_and_relative_hand_cards_zero_leak() {
    use hm_contract::types::DeckKnownSource;

    // Part (a): BAR_325 (source=hand, DEATHRATTLE, MINION, maxCost=3)
    let run_bar325 = |drawn_eid: i64| {
        let mut bar = minion("BAR_325", 63_192, 3, 2, 4, &[], &["DEATHRATTLE"]);
        bar.collectible = true;
        let mut dr = minion("DR_MINION", 99_921, 3, 2, 2, &[], &["DEATHRATTLE"]);
        dr.collectible = true;
        let (mut t, mut p) = started_tracker(vec![bar, dr]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0800000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=90 CardID=DR_MINION",
                "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
                "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=COST value=3",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(81, 2, "BAR_325", DeckKnownSource::Reveal, None);
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={drawn_eid} tag=ZONE value=HAND"
                ),
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        let vm = t.dynamic_related_for("BAR_325", MatchSide::Opp, Some(81));
        (t, p, vm)
    };

    let (mut ta, mut pa, vm_a) = run_bar325(81);
    let (_, _, vm_b) = run_bar325(82);
    assert_eq!(
        vm_a, None,
        "R17.3-01: hidden opp hand slot 81 must stay in related_hand_unknowns so filtered BAR_325 returns None: {vm_a:?}"
    );
    assert_eq!(
        vm_a, vm_b,
        "R17.3-01: BAR_325 hand_gen_pool / related_hand_unknowns must be 100% identical in World A vs World B"
    );
    // Positive control: publicly revealing 81 as BAR_325 in opp HAND excludes 81 -> unknown drops to 0 -> resolves DR_MINION!
    feed_raw(
        &mut ta,
        &mut pa,
        &[
            "D 12:00:02.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=81 CardID=BAR_325",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=COST value=3",
            "D 12:00:02.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    let vm_ctrl = ta.dynamic_related_for("BAR_325", MatchSide::Opp, Some(81));
    assert!(
        vm_ctrl
            .as_ref()
            .is_some_and(|v| v.cards.iter().any(|c| c.card_id == "DR_MINION")
                && v.unknown_count.is_none()),
        "positive control: publicly revealed BAR_325 (81) must exclude itself and resolve DR_MINION: {vm_ctrl:?}"
    );

    // Part (b): JAIL_313 (relativeCost: { source: "handCards", offset: 5, excludeSource: true }, type: SPELL)
    let run_jail313 = |drawn_eid: i64| {
        let mut jail = minion("JAIL_313", 120_313, 4, 4, 4, &[], &["BATTLECRY"]);
        jail.collectible = true;
        let mut cost2 = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        cost2.collectible = true;
        let mut cost7 = spell("CS2_032", 1004, 7, Some("FIRE"), &[]);
        cost7.collectible = true;
        let (mut t, mut p) = started_tracker(vec![jail, cost2, cost7]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0800000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=90 CardID=CS2_024",
                "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
                "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=COST value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(81, 2, "JAIL_313", DeckKnownSource::Reveal, None);
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={drawn_eid} tag=ZONE value=HAND"
                ),
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        let vm = t.dynamic_related_for("JAIL_313", MatchSide::Opp, Some(81));
        (t, p, vm)
    };

    let (mut tja, mut pja, j_a) = run_jail313(81);
    let (_, _, j_b) = run_jail313(82);
    assert_eq!(
        j_a, None,
        "R17.3-02: hidden 81 must NOT self-exclude in relative_pools HandCards"
    );
    assert_eq!(j_a, j_b);
    // Positive control: publicly reveal 81 as JAIL_313 in opp HAND -> excludes itself -> finds CS2_032!
    feed_raw(
        &mut tja,
        &mut pja,
        &[
            "D 12:00:02.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=81 CardID=JAIL_313",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=COST value=4",
            "D 12:00:02.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    let j_ctrl = tja.dynamic_related_for("JAIL_313", MatchSide::Opp, Some(81));
    assert!(
        j_ctrl
            .as_ref()
            .is_some_and(|vm| vm.cards.iter().any(|c| c.card_id == "CS2_032")),
        "positive control: publicly revealed JAIL_313 (81) must exclude itself and resolve CS2_032: {j_ctrl:?}"
    );
}

/// R17.3-04 [P1]: Bidirectional hidden `DECK -> DECK` transfer symmetry (`opp -> me` AND `me -> opp`)
/// including `returning_home` and unconditional opp Top/dredge clearing across Worlds A/B/C.
#[test]
fn r17_3_04_transfer_deck_entity_bidirectional_returning_home_and_top_clear_symmetry() {
    use hm_contract::types::{DeckKnownSource, DeckPosition, DeckPositionNamed};

    let make_xfer = |eid: i64, from_ctrl: i64, to_ctrl: i64| PowerEvent::ControlChange {
        entity_id: eid,
        card_id: String::new(),
        from_controller: from_ctrl,
        to_controller: to_ctrl,
        zone: "DECK".into(),
    };

    // Direction 1: opp -> me hidden transfer where 20 is returning_home, 80 is opp Top/dredged, 82 is unknown.
    let run_opp_to_me = |stolen_eid: i64| {
        let mut my_card = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        my_card.collectible = true;
        let mut opp_top = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        opp_top.collectible = true;
        let (mut t, mut p) = started_tracker(vec![my_card, opp_top]);
        let code = encode_deckstring(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(662, 1)],
            sideboards: vec![],
        })
        .expect("deckstring");
        t.set_active_deck(&code).expect("set_active_deck");
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=80 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        // Step 1: Opp steals my card 20 hidden into opp deck (pending_deck_exit[20] = { mine: true }).
        t.feed_power_events(&[make_xfer(20, 1, 2)], false, true);
        // Opp also has known dredged Top card 80.
        t.note_deck_known(
            80,
            2,
            "CS2_029",
            DeckKnownSource::Dredge,
            Some(DeckPosition::Named(DeckPositionNamed::Top)),
        );
        // Step 2: I steal 1 hidden card from opp deck into my deck (20 returning home vs 80 Top vs 82 unknown).
        t.feed_power_events(&[make_xfer(stolen_eid, 2, 1)], false, true);
        t.cs.counts.deck.mine = 1;
        t.cs.counts.deck.opp = 2;
        t
    };

    let ta = run_opp_to_me(20);
    let tb = run_opp_to_me(80);
    let tc = run_opp_to_me(82);
    for (label, other) in [
        ("returning_home vs Top", &tb),
        ("returning_home vs unknown", &tc),
    ] {
        assert_eq!(
            format!("{:?}", ta.deck_vm()),
            format!("{:?}", other.deck_vm()),
            "R17.3-04 opp->me deck_vm() mismatch ({label})"
        );
        assert_eq!(
            ta.opp_vm().deck_known,
            other.opp_vm().deck_known,
            "R17.3-04 opp->me opp_vm().deck_known mismatch ({label})"
        );
        assert_eq!(
            ta.opp_vm().deck_model_reliable,
            other.opp_vm().deck_model_reliable,
            "R17.3-04 opp->me deck_model_reliable mismatch ({label})"
        );
    }
    assert_eq!(ta.cs.created.get("?").copied(), Some(1));
    assert!(
        ta.opp_vm().deck_known.iter().all(|k| k.position.is_none()),
        "hidden opp->me steal must symmetrically clear Top on all deck_known.opp entries"
    );

    // Direction 2: me -> opp hidden transfer where 81 is opp's card returning home vs 20 is my own card.
    let run_me_to_opp = |stolen_back_eid: i64| {
        let mut my_card = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        my_card.collectible = true;
        let mut opp_card = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        opp_card.collectible = true;
        let (mut t, mut p) = started_tracker(vec![my_card, opp_card]);
        let code = encode_deckstring(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(662, 1)],
            sideboards: vec![],
        })
        .expect("deckstring");
        t.set_active_deck(&code).expect("set_active_deck");
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.feed_power_events(
            &[PowerEvent::DeckEdge {
                entity_id: 81,
                controller: 2,
                card_id: "CS2_029".into(),
                edge: DeckPositionNamed::Bottom,
                observed_cost: None,
                dredged: false,
            }],
            false,
            true,
        );
        // Step 1: I steal 81 hidden from opp deck into my deck (pending_deck_exit[81] = { mine: false }, created["?"] == 1).
        t.feed_power_events(&[make_xfer(81, 2, 1)], false, true);
        // Step 2: Opp steals 1 hidden card from my deck into opp deck (81 returning home vs 20 my card).
        t.feed_power_events(&[make_xfer(stolen_back_eid, 1, 2)], false, true);
        t.cs.counts.deck.mine = 1;
        t.cs.counts.deck.opp = 2;
        t
    };

    let ma = run_me_to_opp(81);
    let mb = run_me_to_opp(20);
    assert_eq!(
        format!("{:?}", ma.deck_vm()),
        format!("{:?}", mb.deck_vm()),
        "R17.3-04 me->opp returning_home (81) vs my card (20) must produce identical deck_vm()"
    );
    assert_eq!(
        ma.opp_vm().deck_known,
        mb.opp_vm().deck_known,
        "R17.3-04 me->opp returning_home (81) vs my card (20) must produce identical opp_vm().deck_known"
    );
    assert!(
        ma.opp_vm()
            .deck_known
            .iter()
            .any(|k| k.card_id == "CS2_029"),
        "81 must remain retained in opp_vm().deck_known after hidden me->opp returning_home"
    );
    assert_eq!(ma.cs.created.get("?").copied(), Some(1));
}

/// R17.3-05, R17.3-06, R17.3-07 [P1/P2]:
/// - Beatrix hidden `DECK -> DECK` steal (opp->me & me->opp) keeps `opp_vm().deck_known` identical;
/// - Hidden opp hand transform (`identity_changed` with empty `card_id`) preserves retained
///   `deck_known.opp` and Beatrix copies (World A == World B);
/// - Public `SETASIDE` reveal AND opp empty deck (`deck.opp == 0`) both cleanly clear Beatrix copies.
#[test]
fn r17_3_05_06_07_beatrix_hidden_steal_hand_transform_empty_deck_and_setaside_reveal() {
    use hm_contract::types::DeckKnownSource;

    let setup_beatrix = || {
        let mut beatrix = minion("JAIL_397", 120_100, 6, 6, 6, &[], &[]);
        beatrix.collectible = true;
        let mut copy_minion = minion("CS2_182", 90, 4, 4, 5, &[], &[]);
        copy_minion.collectible = true;
        let mut known_spell = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        known_spell.collectible = true;
        let (mut t, mut p) = started_tracker(vec![beatrix, copy_minion, known_spell]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=201 CardID=",
                "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1300000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=202 CardID=",
                "D 12:00:00.1300000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1300000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(81, 2, "CS2_029", DeckKnownSource::Reveal, None);
        t.feed_power_events(
            &[PowerEvent::BeatrixDeckCopies {
                source: 50,
                controller: 2,
                copies: vec![(201, Some("CS2_182".into()))],
            }],
            false,
            true,
        );
        (t, p)
    };

    // Part A (R17.3-05): Hidden DECK->DECK ControlChange (opp->me then me->opp) on Beatrix 201 vs unknown 202.
    let run_steal = |eid: i64| {
        let (mut t, _) = setup_beatrix();
        t.feed_power_events(
            &[PowerEvent::ControlChange {
                entity_id: eid,
                card_id: String::new(),
                from_controller: 2,
                to_controller: 1,
                zone: "DECK".into(),
            }],
            false,
            true,
        );
        let after_steal = t.opp_vm().deck_known;
        t.feed_power_events(
            &[PowerEvent::ControlChange {
                entity_id: eid,
                card_id: String::new(),
                from_controller: 1,
                to_controller: 2,
                zone: "DECK".into(),
            }],
            false,
            true,
        );
        (after_steal, t.opp_vm().deck_known)
    };
    let (s_a1, s_a2) = run_steal(201);
    let (s_b1, s_b2) = run_steal(202);
    assert_eq!(
        s_a1, s_b1,
        "R17.3-05: Beatrix hidden opp->me DECK steal must not drop 201"
    );
    assert_eq!(
        s_a2, s_b2,
        "R17.3-05: Beatrix hidden me->opp DECK return must stay identical"
    );
    assert!(s_a1.iter().any(|k| k.card_id == "CS2_182"));

    // Part B (R17.3-06): Hidden opp hand transform preserves retained deck_known.opp (81) and Beatrix (201).
    let run_hand_transform = |eid: i64| {
        let (mut t, mut p) = setup_beatrix();
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={eid} tag=ZONE value=HAND"
                ),
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.feed_power_events(
            &[PowerEvent::Reveal {
                deck_observation: Default::default(),
                entity_id: eid,
                card_id: String::new(),
                controller: 2,
                zone: "HAND".into(),
                premium: 0,
                creator_dbf_id: None,
                creator_card_id: None,
                identity_changed: Some(true),
            }],
            false,
            true,
        );
        t.opp_vm().deck_known
    };
    let ht_known_a = run_hand_transform(81);
    let ht_known_b = run_hand_transform(82);
    assert_eq!(
        ht_known_a, ht_known_b,
        "R17.3-06: hidden opp hand transform of retained deck_known 81 vs unknown 82 must stay identical"
    );
    assert!(ht_known_a.iter().any(|k| k.card_id == "CS2_029"));
    let ht_beatrix_a = run_hand_transform(201);
    let ht_beatrix_b = run_hand_transform(202);
    assert_eq!(
        ht_beatrix_a, ht_beatrix_b,
        "R17.3-06: hidden opp hand transform of retained Beatrix 201 vs unknown 202 must stay identical"
    );
    assert!(ht_beatrix_a.iter().any(|k| k.card_id == "CS2_182"));

    // Part C1 (R17.3-07): Public SETASIDE reveal cleanly clears Beatrix copy 201.
    let (mut t_setaside, mut p_setaside) = setup_beatrix();
    feed_raw(
        &mut t_setaside,
        &mut p_setaside,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=201 tag=ZONE value=SETASIDE",
            "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    assert!(
        t_setaside
            .opp_vm()
            .deck_known
            .iter()
            .any(|k| k.card_id == "CS2_182"),
        "hidden DECK->SETASIDE retains Beatrix copy 201"
    );
    t_setaside.feed_power_events(
        &[PowerEvent::Reveal {
            deck_observation: Default::default(),
            entity_id: 201,
            card_id: "CS2_182".into(),
            controller: 2,
            zone: "SETASIDE".into(),
            premium: 0,
            creator_dbf_id: None,
            creator_card_id: None,
            identity_changed: None,
        }],
        false,
        true,
    );
    assert!(
        !t_setaside
            .opp_vm()
            .deck_known
            .iter()
            .any(|k| k.card_id == "CS2_182"),
        "R17.3-07: public SETASIDE reveal must cleanly clear Beatrix copy 201"
    );

    // Part C2 (R17.3-07): Opp deck reaching 0 after deck exit cleanly clears retained Beatrix copies.
    let (mut t_empty, mut p_empty) = setup_beatrix();
    feed_raw(
        &mut t_empty,
        &mut p_empty,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=201 tag=ZONE value=HAND",
            "D 12:00:01.0100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=ZONE value=HAND",
            "D 12:00:01.0200000 GameState.DebugPrintPower() - TAG_CHANGE Entity=82 tag=ZONE value=HAND",
            "D 12:00:01.0300000 GameState.DebugPrintPower() - TAG_CHANGE Entity=202 tag=ZONE value=HAND",
            "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    assert!(
        !t_empty.opp_vm().deck_known.iter().any(|k| k.card_id == "CS2_182"),
        "R17.3-07: emptying opp deck (deck.opp == 0) must cleanly clear retained Beatrix copies: {:?}",
        t_empty.opp_vm().deck_known
    );
}

/// R17.3-08 & R17.3-09 [P2]:
/// - (a) Anonymous opp `DECK` `COST` tag (`card_id == ""`) must NOT mutate `deck_known.opp[81].observed_cost`
///   or `entity_cost` (World A == World B);
/// - (b) `DisguisedKthir` (`TTN_741`) uses `publicly_guaranteed_deck_copies`: non-empty positive control
///   before opp hidden draw, and symmetrically drops unguaranteed `CS2_029` after hidden draw in World A & B.
#[test]
fn r17_3_08_09_anon_deck_cost_tag_and_disguised_kthir_world_a_vs_b_symmetry() {
    use hm_contract::types::DeckKnownSource;

    // Part (a): R17.3-08 — anonymous opp DECK COST tag ignored.
    let run_cost_tag = |target_eid: i64| {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let (mut t, mut p) = started_tracker(vec![fb]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(81, 2, "CS2_029", DeckKnownSource::Reveal, None);
        t.feed_power_events(
            &[PowerEvent::EntityTag {
                pending_one_mana_cancelled: false,
                pending_two_mana_cancelled: false,
                cached_cost: false,
                whispers_cost_blocks: Vec::new(),
                entity_id: target_eid,
                card_id: String::new(),
                controller: 2,
                tag: "COST".into(),
                value: 1,
                card_type: None,
                zone: Some("DECK".into()),
            }],
            false,
            true,
        );
        (t.opp_vm().deck_known, t.cs.entity_cost.get(&81).copied())
    };

    let (known_a, cost_a) = run_cost_tag(81);
    let (known_b, cost_b) = run_cost_tag(82);
    assert_eq!(
        known_a, known_b,
        "R17.3-08: anonymous opp DECK COST tag on 81 vs 82 must produce identical opp_vm().deck_known"
    );
    assert_eq!(
        known_a
            .iter()
            .find(|k| k.card_id == "CS2_029")
            .map(|k| k.cost),
        Some(4),
        "81 must keep printed cost 4 and ignore anonymous DECK COST=1"
    );
    assert_eq!(cost_a, None);
    assert_eq!(cost_a, cost_b);

    // Part (b): R17.3-09 — DisguisedKthir (TTN_741) uses publicly_guaranteed_deck_copies.
    let run_kthir = |drawn_eid: i64| {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut kthir = minion("TTN_741", 98_565, 3, 3, 3, &[], &[]);
        kthir.collectible = true;
        let (mut t, mut p) = started_tracker(vec![fb, kthir]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=15 CardID=TTN_741",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(81, 2, "CS2_029", DeckKnownSource::Reveal, None);
        // Positive control BEFORE hidden draw: DisguisedKthir knows CS2_029 is guaranteed in opp's 2-card deck!
        let before = t.dynamic_related_for("TTN_741", MatchSide::Me, Some(15));
        assert!(
            before
                .as_ref()
                .is_some_and(|vm| vm.cards.iter().any(|c| c.card_id == "CS2_029")
                    && vm.unknown_count == Some(1)),
            "pre-draw DisguisedKthir positive control must show CS2_029 + unknown_count=1: {before:?}"
        );
        // Opp draws 1 hidden card (81 in World A vs 82 in World B; opp deck now has 1 card).
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={drawn_eid} tag=ZONE value=HAND"
                ),
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.dynamic_related_for("TTN_741", MatchSide::Me, Some(15))
    };

    let k_a = run_kthir(81);
    let k_b = run_kthir(82);
    assert_eq!(
        k_a, k_b,
        "R17.3-09: DisguisedKthir must be 100% identical in World A vs World B after hidden draw"
    );
    assert!(
        k_a.as_ref()
            .is_none_or(|vm| vm.cards.iter().all(|c| c.card_id != "CS2_029")),
        "R17.3-09: DisguisedKthir MUST NOT falsely claim CS2_029 is still guaranteed in opp's 1-card deck: {k_a:?}"
    );
}

/// R17.4-01 [P2]: `JAIL_327` (`deck_cost_candidates`) under unmodeled opp deck must only subtract
/// publicly guaranteed entries (`seen_at_opp_hidden_exits == opp_hidden_non_top_exits`) from
/// `unknown_count` and never double-count unresolved-cost retained entries.
#[test]
fn r17_4_01_jail327_deck_cost_candidates_unknown_count_world_a_vs_b() {
    use hm_contract::types::DeckKnownSource;

    let run_world = |drawn_eid: i64, use_starship: bool| {
        let mut jail = minion("JAIL_327", 120_327, 3, 2, 3, &[], &["BATTLECRY"]);
        jail.collectible = true;
        let mut m2 = minion("CS2_120", 1364, 2, 2, 3, &[], &[]);
        m2.collectible = true;
        let mut star = minion("STAR_1", 99_931, 5, 5, 5, &[], &["STARSHIP"]);
        star.collectible = true;
        let (mut t, mut p) = started_tracker(vec![jail, m2, star]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        let known_cid = if use_starship { "STAR_1" } else { "CS2_120" };
        t.note_deck_known(81, 2, known_cid, DeckKnownSource::Reveal, None);
        // Positive control BEFORE hidden draw (deck.opp == 2, 1 guaranteed known):
        // - CS2_120: cards=[CS2_120], unknown_count = 2 - 1 = Some(1)
        // - STAR_1 (unresolved cost): unknown_count = (2 - 1) + 1 = Some(2)
        let before = t.dynamic_related_for("JAIL_327", MatchSide::Opp, None);
        if !use_starship {
            assert!(
                before
                    .as_ref()
                    .is_some_and(|v| v.cards.iter().any(|c| c.card_id == "CS2_120")
                        && v.unknown_count == Some(1)),
                "pre-draw JAIL_327 positive control must show CS2_120 + unknown_count=1: {before:?}"
            );
        } else {
            assert_eq!(
                before.as_ref().and_then(|v| v.unknown_count),
                Some(2),
                "pre-draw JAIL_327 unresolved Starship positive control must report unknown_count=2: {before:?}"
            );
        }
        // Opp draws 1 hidden card (deck.opp == 1; 81 is no longer guaranteed in deck).
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={drawn_eid} tag=ZONE value=HAND"
                ),
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.dynamic_related_for("JAIL_327", MatchSide::Opp, None)
    };

    let va = run_world(81, false);
    let vb = run_world(82, false);
    assert_eq!(
        va, vb,
        "R17.4-01: JAIL_327 must be identical in World A vs World B"
    );
    assert_eq!(
        va.as_ref().and_then(|v| v.unknown_count),
        Some(1),
        "R17.4-01: retained unguaranteed CS2_120 must NOT reduce unknown_count from 1 to 0: {va:?}"
    );

    let sa = run_world(81, true);
    let sb = run_world(82, true);
    assert_eq!(
        sa, sb,
        "R17.4-01: JAIL_327 Starship must be identical in World A vs World B"
    );
    assert_eq!(
        sa.as_ref().and_then(|v| v.unknown_count),
        Some(1),
        "R17.4-01: retained unguaranteed Starship must NOT double-count unknown_count (1, not 2): {sa:?}"
    );
}

/// R17.4-02 [P1]: Cross-side `pending_deck_exit` tainting uses a purely public gate (never
/// branching on private `entity` collision) so `deck_model_tainted` stays 100% symmetric in
/// World A vs World B, including across reconnect and mirrored draws.
#[test]
fn r17_4_02_cross_side_pending_deck_exit_taint_public_gate_and_reconnect_symmetry() {
    let make_xfer = |eid: i64, from_ctrl: i64, to_ctrl: i64| PowerEvent::ControlChange {
        entity_id: eid,
        card_id: String::new(),
        from_controller: from_ctrl,
        to_controller: to_ctrl,
        zone: "DECK".into(),
    };

    // Direction 1: me->opp steal (sets mine pending), then opp->me steal (World A: 20 returning home vs World B: 82 opp card) + reconnect.
    let run_dir1 = |stolen_eid: i64| {
        let mut my_card = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        my_card.collectible = true;
        let mut opp_card = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        opp_card.collectible = true;
        let (mut t, mut p) = started_tracker(vec![my_card, opp_card]);
        let code = encode_deckstring(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(662, 1)],
            sideboards: vec![],
        })
        .expect("deckstring");
        t.set_active_deck(&code).expect("set_active_deck");
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.feed_power_events(&[make_xfer(20, 1, 2)], false, true);
        t.feed_power_events(&[make_xfer(stolen_eid, 2, 1)], false, true);
        let pre_taint = (t.cs.deck_model_tainted.mine, t.cs.deck_model_tainted.opp);
        let opp_stays = if stolen_eid == 20 { 82 } else { 20 };
        let mut p_rec = PowerLogParser::new();
        feed_script(
            &mut t,
            &mut p_rec,
            &format!(
                "{R17_1_RECONNECT_HEAD}\
                 +4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
                 +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
                 +{stolen_eid}\n:p=1\n:z=DECK\n\
                 +{opp_stays}\n:p=2\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION"
            ),
        );
        (pre_taint, t)
    };

    let (taint_a1, ta1) = run_dir1(20);
    let (taint_b1, tb1) = run_dir1(82);
    assert_eq!(taint_a1, (true, true));
    assert_eq!(
        taint_a1, taint_b1,
        "R17.4-02: opp->me after mine pending must symmetrically taint both sides in World A & B"
    );
    assert_eq!(
        format!("{:?}", ta1.deck_vm()),
        format!("{:?}", tb1.deck_vm())
    );
    assert_eq!(ta1.opp_vm().deck_known, tb1.opp_vm().deck_known);
    assert_eq!(
        ta1.opp_vm().deck_model_reliable,
        tb1.opp_vm().deck_model_reliable
    );

    // Direction 2: opp->me steal (sets opp pending), then me->opp steal (World A: 81 returning home vs World B: 20 my card).
    let run_dir2 = |stolen_back: i64| {
        let mut my_card = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        my_card.collectible = true;
        let mut opp_card = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        opp_card.collectible = true;
        let (mut t, mut p) = started_tracker(vec![my_card, opp_card]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.feed_power_events(&[make_xfer(81, 2, 1)], false, true);
        t.feed_power_events(&[make_xfer(stolen_back, 1, 2)], false, true);
        (t.cs.deck_model_tainted.mine, t.cs.deck_model_tainted.opp)
    };
    let taint_a2 = run_dir2(81);
    let taint_b2 = run_dir2(20);
    assert_eq!(taint_a2, (true, true));
    assert_eq!(
        taint_a2, taint_b2,
        "R17.4-02: me->opp after opp pending must symmetrically taint both sides in World A & B"
    );
}

/// R17.4-03 [P1]: Hidden opp hand transform must unconditionally set `deck_model_tainted.opp`
/// (original vs generated symmetry) and record in `opp_hidden_transformed` (NOT `opp_deck_generated`)
/// so `opp_fabled_guesses` and `opp_arena_legendary_buckets` remain 100% identical in World A vs B.
#[test]
fn r17_4_03_hidden_opp_hand_transform_fabled_arena_and_taint_world_a_vs_b_symmetry() {
    use hm_contract::types::DeckKnownSource;
    use hm_core::tracker::ArenaLegendaryBucketSpec;
    use std::sync::Arc;

    // Part A: Fabled guesses (`TIME_619` -> `TIME_619t` + `TIME_619t2`) + original vs generated taint symmetry.
    let run_fabled = |drawn_eid: i64| {
        let mut f0 = minion("TIME_619", 118_619, 4, 4, 4, &[], &[]);
        f0.collectible = true;
        let mut f1 = spell("TIME_619t", 118_620, 2, None, &[]);
        f1.collectible = false;
        let mut f2 = spell("TIME_619t2", 118_621, 3, None, &[]);
        f2.collectible = false;
        let (mut t, mut p) = started_tracker(vec![f0, f1, f2]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                "D 12:00:00.2500000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=83 CardID=",
                "D 12:00:00.2500000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.2500000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(81, 2, "TIME_619", DeckKnownSource::Reveal, None);
        t.cs.history.opp_deck_origin.insert(81, "TIME_619".into());
        assert!(
            t.cs.history.opp_deck_generated.contains(&83),
            "precondition: 83 created post-setup is in opp_deck_generated"
        );
        // Positive control BEFORE draw+transform: Fabled partners TIME_619t & TIME_619t2 appear in guess!
        let pre_guess = t.opp_vm().guess.unwrap_or_default();
        assert!(
            pre_guess.iter().any(|g| g.card_id == "TIME_619t")
                && pre_guess.iter().any(|g| g.card_id == "TIME_619t2"),
            "pre-transform Fabled positive control must predict TIME_619t/t2: {pre_guess:?}"
        );
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={drawn_eid} tag=ZONE value=HAND"
                ),
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.feed_power_events(
            &[PowerEvent::Reveal {
                deck_observation: Default::default(),
                entity_id: drawn_eid,
                card_id: String::new(),
                controller: 2,
                zone: "HAND".into(),
                premium: 0,
                creator_dbf_id: None,
                creator_card_id: None,
                identity_changed: Some(true),
            }],
            false,
            true,
        );
        (t.opp_vm().guess, t.cs.deck_model_tainted.opp)
    };

    let (fa, ta) = run_fabled(81);
    let (fb, tb) = run_fabled(82);
    let (fc, tc) = run_fabled(83);
    assert_eq!(
        fa, fb,
        "R17.4-03: Fabled guesses must match after hidden hand transform (81 vs 82)"
    );
    assert_eq!(
        fa, fc,
        "R17.4-03: Fabled guesses must match after hidden hand transform (81 vs generated 83)"
    );
    assert!(
        fa.as_ref()
            .is_some_and(|g| g.iter().any(|c| c.card_id == "TIME_619t")),
        "Fabled partners must NOT vanish on hidden hand transform of 81: {fa:?}"
    );
    assert!(
        ta && tb && tc,
        "R17.4-03: deck_model_tainted.opp must be true across original (81/82) & generated (83)"
    );

    // Part B: Arena legendary buckets stay 100% identical on hidden hand transform (World A vs B).
    let run_arena = |drawn_eid: i64| {
        let mut leg = minion("LEG_FACE", 99_941, 6, 6, 6, &[], &[]);
        leg.rarity = Some("LEGENDARY".into());
        leg.collectible = true;
        let mut pkg1 = spell("PKG_A", 99_942, 2, None, &[]);
        pkg1.collectible = true;
        let mut pkg2 = spell("PKG_B", 99_943, 3, None, &[]);
        pkg2.collectible = true;
        let (mut t, mut p) = started_tracker(vec![leg, pkg1, pkg2]);
        t.cs.meta.game_type = Some("GT_UNDERGROUND_ARENA".into());
        t.set_arena_legendary_buckets(
            Arc::new(vec![]),
            Arc::new(vec![ArenaLegendaryBucketSpec {
                legendary_card_id: "LEG_FACE".into(),
                package_card_ids: vec!["PKG_A".into(), "PKG_B".into()],
                player_class: "PRIEST".into(),
                offered: 120,
            }]),
        );
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=83 CardID=",
                "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(81, 2, "LEG_FACE", DeckKnownSource::Reveal, None);
        t.cs.history.opp_deck_origin.insert(81, "LEG_FACE".into());
        let pre_buckets = t.opp_vm().arena_legendary_buckets;
        assert!(
            pre_buckets
                .as_ref()
                .is_some_and(|b| b.iter().any(|x| x.legendary_card_id == "LEG_FACE")),
            "pre-transform Arena positive control must infer LEG_FACE bucket: {pre_buckets:?}"
        );
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={drawn_eid} tag=ZONE value=HAND"
                ),
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.feed_power_events(
            &[PowerEvent::Reveal {
                deck_observation: Default::default(),
                entity_id: drawn_eid,
                card_id: String::new(),
                controller: 2,
                zone: "HAND".into(),
                premium: 0,
                creator_dbf_id: None,
                creator_card_id: None,
                identity_changed: Some(true),
            }],
            false,
            true,
        );
        t.opp_vm().arena_legendary_buckets
    };

    let ba = run_arena(81);
    let bb = run_arena(82);
    assert_eq!(
        ba, bb,
        "R17.4-03: Arena legendary buckets must stay 100% identical in World A vs World B on hidden hand transform"
    );
    assert!(
        ba.is_some(),
        "Arena LEG_FACE bucket must survive hidden hand transform"
    );
}

/// R17.4-04 [P1]: My `deck_known.mine` and my Beatrix copies (`batch.owner == my_player_id`) must
/// stay symmetrically retained across hidden `me -> opp` DECK steal, subsequent opp hidden draw,
/// and opp hidden in-hand transform (World A vs World B), dropping cleanly on public reveal/play.
#[test]
fn r17_4_04_my_beatrix_and_deck_known_mine_hidden_steal_and_opp_draw_symmetry() {
    use hm_contract::types::DeckKnownSource;

    let run_world = |stolen_eid: i64| {
        let mut beatrix = minion("JAIL_397", 120_100, 6, 6, 6, &[], &[]);
        beatrix.collectible = true;
        let mut copy_m = minion("CS2_182", 90, 4, 4, 5, &[], &[]);
        copy_m.collectible = true;
        let mut my_spell = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        my_spell.collectible = true;
        let (mut t, mut p) = started_tracker(vec![beatrix, copy_m, my_spell]);
        let code = encode_deckstring(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(315, 1), (90, 1)],
            sideboards: vec![],
        })
        .expect("deckstring");
        t.set_active_deck(&code).expect("set_active_deck");
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0800000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=50 CardID=JAIL_397",
                "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
                "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=21 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=201 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=80 CardID=",
                "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(
            20,
            1,
            "CS2_029",
            DeckKnownSource::Reveal,
            Some(hm_contract::types::DeckPosition::Named(
                hm_contract::types::DeckPositionNamed::Bottom,
            )),
        );
        t.cs.entity_cost.insert(20, 4);
        t.feed_power_events(
            &[PowerEvent::BeatrixDeckCopies {
                source: 50,
                controller: 1,
                copies: vec![(201, Some("CS2_182".into()))],
            }],
            false,
            true,
        );
        let beatrix_targets = |tracker: &Tracker| {
            tracker
                .card_related_context(
                    "JAIL_397",
                    Some(&CardQueryContext {
                        side: MatchSide::Me,
                        entity_id: Some(50),
                        match_started_at: tracker.match_started_at().unwrap(),
                    }),
                )
                .highlight
                .map(|h| h.targets)
                .unwrap_or_default()
        };
        let pre_beatrix = beatrix_targets(&t);
        assert!(
            pre_beatrix.iter().any(|k| k.entity_id == Some(201)),
            "pre-steal positive control: JAIL_397 highlight must include my Beatrix copy 201: {pre_beatrix:?}"
        );
        // Step 1: Hidden me->opp DECK steal of stolen_eid (20 known vs 201 my Beatrix vs 21 unknown) via Power.log so parser & tracker stay in sync.
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:00.5000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={stolen_eid} tag=CONTROLLER value=2"
                ),
                "D 12:00:00.5500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        let after_steal = (format!("{:?}", t.deck_vm()), beatrix_targets(&t));
        // Step 2: Opp draws stolen_eid hidden from opp's deck into opp's hand.
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={stolen_eid} tag=ZONE value=HAND"
                ),
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        let after_draw = (format!("{:?}", t.deck_vm()), beatrix_targets(&t));
        let hand_cost = t
            .opp_vm()
            .hand
            .into_iter()
            .find(|c| c.entity_id == stolen_eid)
            .and_then(|c| c.cost);
        // Step 3: Opp transforms stolen_eid hidden in hand.
        t.feed_power_events(
            &[PowerEvent::Reveal {
                deck_observation: Default::default(),
                entity_id: stolen_eid,
                card_id: String::new(),
                controller: 2,
                zone: "HAND".into(),
                premium: 0,
                creator_dbf_id: None,
                creator_card_id: None,
                identity_changed: Some(true),
            }],
            false,
            true,
        );
        let after_xform = (format!("{:?}", t.deck_vm()), beatrix_targets(&t));
        (after_steal, after_draw, after_xform, hand_cost, t)
    };

    let (s_known, d_known, x_known, c_known, mut t_known) = run_world(20);
    let (s_beatrix, d_beatrix, x_beatrix, c_beatrix, mut t_beatrix) = run_world(201);
    let (s_unk, d_unk, x_unk, c_unk, _) = run_world(21);

    assert_eq!(
        s_known, s_unk,
        "R17.4-04: deck_known.mine 20 vs unknown 21 must match after hidden me->opp steal"
    );
    assert_eq!(
        d_known, d_unk,
        "R17.4-04: deck_known.mine 20 vs unknown 21 must match after opp hidden draw"
    );
    assert_eq!(
        x_known, x_unk,
        "R17.4-04: deck_known.mine 20 vs unknown 21 must match after opp hidden hand transform"
    );
    assert_eq!(
        s_beatrix, s_unk,
        "R17.4-04: my Beatrix 201 vs unknown 21 must match after hidden me->opp steal"
    );
    assert_eq!(
        d_beatrix, d_unk,
        "R17.4-04: my Beatrix 201 vs unknown 21 must match after opp hidden draw"
    );
    assert_eq!(
        x_beatrix, x_unk,
        "R17.4-04: my Beatrix 201 vs unknown 21 must match after opp hidden hand transform"
    );
    assert!(
        s_beatrix.1.iter().any(|k| k.entity_id == Some(201))
            && d_beatrix.1.iter().any(|k| k.entity_id == Some(201))
            && x_beatrix.1.iter().any(|k| k.entity_id == Some(201)),
        "R17.5-07: JAIL_397 highlight must retain Beatrix copy 201 across steal/draw/hand-transform"
    );
    assert_eq!((c_known, c_beatrix, c_unk), (None, None, None));
    assert!(t_known.cs.history.deck_known.mine.contains_key(&20));

    // Public reveal of 20 and 201 in opp HAND cleanly drops both retained entries!
    t_known.feed_power_events(
        &[PowerEvent::Reveal {
            deck_observation: Default::default(),
            entity_id: 20,
            card_id: "CS2_029".into(),
            controller: 2,
            zone: "HAND".into(),
            premium: 0,
            creator_dbf_id: None,
            creator_card_id: None,
            identity_changed: None,
        }],
        false,
        true,
    );
    assert!(!t_known.cs.history.deck_known.mine.contains_key(&20));
    t_beatrix.feed_power_events(
        &[PowerEvent::Reveal {
            deck_observation: Default::default(),
            entity_id: 201,
            card_id: "CS2_182".into(),
            controller: 2,
            zone: "HAND".into(),
            premium: 0,
            creator_dbf_id: None,
            creator_card_id: None,
            identity_changed: None,
        }],
        false,
        true,
    );
    let post_reveal_beatrix = t_beatrix
        .card_related_context(
            "JAIL_397",
            Some(&CardQueryContext {
                side: MatchSide::Me,
                entity_id: Some(50),
                match_started_at: t_beatrix.match_started_at().unwrap(),
            }),
        )
        .highlight
        .map(|h| h.targets)
        .unwrap_or_default();
    assert!(
        !post_reveal_beatrix.iter().any(|k| k.entity_id == Some(201)),
        "R17.5-07: public reveal of stolen my Beatrix copy 201 in opp HAND must drop it from JAIL_397 highlight: {post_reveal_beatrix:?}"
    );
}

/// R17.4-05 [P1]: Opponent hidden `DeckTransformTarget` (`face_revealed: false`, e.g., `DMF_108`
/// partial spell transform or `TSC_657` total transform) must symmetrically sweep all non-exempt
/// `deck_known.opp` and opp Beatrix copies regardless of whether an entity was already hidden-drawn,
/// while keeping exempt cards and Fabled guesses 100% symmetric (World A vs World B).
#[test]
fn r17_4_05_deck_transform_target_exempt_sweep_after_hidden_draw_world_a_vs_b() {
    use hm_contract::types::DeckKnownSource;

    let seq1 = std::num::NonZeroI64::new(1).expect("nz");

    // Part A: DMF_108 (Deck of Lunacy) — spells non-exempt, minions exempt.
    let run_lunacy = |drawn_eid: i64| {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut yeti = minion("CS2_182", 90, 4, 4, 5, &[], &[]);
        yeti.collectible = true;
        let mut lunacy = spell("DMF_108", 61_587, 2, Some("ARCANE"), &[]);
        lunacy.collectible = true;
        let (mut t, mut p) = started_tracker(vec![fb, yeti, lunacy]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=83 CardID=",
                "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1300000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=201 CardID=",
                "D 12:00:00.1300000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1300000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1400000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=202 CardID=",
                "D 12:00:00.1400000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1400000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(81, 2, "CS2_029", DeckKnownSource::Reveal, None);
        t.note_deck_known(82, 2, "CS2_182", DeckKnownSource::Reveal, None);
        t.feed_power_events(
            &[
                PowerEvent::BeatrixDeckCopies {
                    source: 50,
                    controller: 2,
                    copies: vec![(201, Some("CS2_029".into()))],
                },
                PowerEvent::BeatrixDeckCopies {
                    source: 51,
                    controller: 2,
                    copies: vec![(202, Some("CS2_182".into()))],
                },
            ],
            false,
            true,
        );
        // Opp draws 1 hidden card: World A draws spell 81; World B draws unknown 83.
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={drawn_eid} tag=ZONE value=HAND"
                ),
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        // Opp casts DMF_108: DeckTransformTarget only arrives for entities still in opp deck!
        let remaining_spell = if drawn_eid == 81 { 83 } else { 81 };
        t.feed_power_events(
            &[PowerEvent::DeckTransformTarget {
                entity_id: remaining_spell,
                controller: 2,
                source: 60,
                source_card_id: "DMF_108".into(),
                play_seq: seq1,
                face_revealed: false,
            }],
            false,
            true,
        );
        t.opp_vm().deck_known
    };

    let la = run_lunacy(81);
    let lb = run_lunacy(83);
    assert_eq!(
        la, lb,
        "R17.4-05: DMF_108 after hidden draw of 81 vs 83 must produce identical opp_vm().deck_known"
    );
    assert!(
        la.iter().all(|k| k.card_id != "CS2_029"),
        "non-exempt spell CS2_029 (both deck_known 81 and Beatrix 201) must be swept symmetrically: {la:?}"
    );
    assert!(
        la.iter()
            .any(|k| k.entity_id == Some(82) && k.card_id == "CS2_182")
            && la
                .iter()
                .any(|k| k.entity_id == Some(202) && k.card_id == "CS2_182"),
        "exempt minion CS2_182 (both deck_known 82 and Beatrix 202) must be preserved: {la:?}"
    );

    // Part B: TSC_657 (Fires of Zin-Azshari) — total transform + Fabled guesses symmetry.
    let run_fires = |drawn_eid: i64| {
        let mut f0 = minion("TIME_619", 118_619, 4, 4, 4, &[], &[]);
        f0.collectible = true;
        let mut f1 = spell("TIME_619t", 118_620, 2, None, &[]);
        f1.collectible = false;
        let mut fires = spell("TSC_657", 72_657, 2, Some("FIRE"), &[]);
        fires.collectible = true;
        let (mut t, mut p) = started_tracker(vec![f0, f1, fires]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(81, 2, "TIME_619", DeckKnownSource::Reveal, None);
        t.cs.history.opp_deck_origin.insert(81, "TIME_619".into());
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={drawn_eid} tag=ZONE value=HAND"
                ),
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        let in_deck = if drawn_eid == 81 { 82 } else { 81 };
        t.feed_power_events(
            &[PowerEvent::DeckTransformTarget {
                entity_id: in_deck,
                controller: 2,
                source: 61,
                source_card_id: "TSC_657".into(),
                play_seq: seq1,
                face_revealed: false,
            }],
            false,
            true,
        );
        (t.opp_vm().deck_known, t.opp_vm().guess)
    };

    let (fk_a, fg_a) = run_fires(81);
    let (fk_b, fg_b) = run_fires(82);
    assert!(
        fk_a.is_empty() && fk_b.is_empty(),
        "TSC_657 must symmetrically clear all opp deck_known"
    );
    assert_eq!(
        fg_a, fg_b,
        "R17.4-05: Fabled guesses must remain symmetric after TSC_657"
    );
    assert!(
        fg_a.as_ref()
            .is_some_and(|g| g.iter().any(|c| c.card_id == "TIME_619t")),
        "Fabled partner TIME_619t must stay in opp_vm().guess after TSC_657: {fg_a:?}"
    );
}

/// R17.4-06 & R17.4-07 [P2]:
/// - (a) Cross-side hidden `me -> opp` `DECK -> HAND` steal (Death Grip `ICC_314t4`) clears
///   deck-phase `entity_cost`, symmetrically clears my Top, and retains `deck_known.mine` (World A == B);
/// - (b) `DECK -> DECK` `transfer_deck_entity` sets `deck_exit_pending` so emptying opp deck clears
///   all retained `deck_known.opp` and Beatrix ghost rows.
#[test]
fn r17_4_06_07_death_grip_cross_side_hidden_steal_and_empty_deck_transfer_cleanup() {
    use hm_contract::types::{DeckKnownSource, DeckPosition, DeckPositionNamed};

    // Part (a): R17.4-06 Death Grip hidden cross-side DECK -> HAND steal (from=1, to=2, card_id="").
    let run_death_grip = |stolen_eid: i64| {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        frost.collectible = true;
        let (mut t, mut p) = started_tracker(vec![fb, frost]);
        let code = encode_deckstring(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(315, 1), (662, 1)],
            sideboards: vec![],
        })
        .expect("deckstring");
        t.set_active_deck(&code).expect("set_active_deck");
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=21 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=22 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(
            20,
            1,
            "CS2_029",
            DeckKnownSource::Reveal,
            Some(hm_contract::types::DeckPosition::Named(
                hm_contract::types::DeckPositionNamed::Bottom,
            )),
        );
        t.cs.entity_cost.insert(20, 4);
        t.note_deck_known(
            22,
            1,
            "CS2_024",
            DeckKnownSource::Reveal,
            Some(DeckPosition::Named(DeckPositionNamed::Top)),
        );
        // Synthesize merged cross-side hidden DECK(1) -> HAND(2) event (Death Grip).
        let mut p2 = PowerLogParser::new();
        let _ = ranked_header(&mut p2);
        let mut steal = scenario::lines(&mut p2, "+20\n:p=2\n:z=HAND\n@1 STEP=MAIN_ACTION")
            .into_iter()
            .find(|e| matches!(e, PowerEvent::Zone { entity_id: 20, .. }))
            .expect("base Zone");
        if let PowerEvent::Zone {
            entity_id,
            card_id,
            controller,
            from_controller,
            from,
            to,
            setup_phase,
            during_mulligan,
            ..
        } = &mut steal
        {
            *entity_id = stolen_eid;
            card_id.clear();
            *controller = 2;
            *from_controller = Some(1);
            *from = "DECK".into();
            *to = "HAND".into();
            *setup_phase = false;
            *during_mulligan = false;
        }
        t.feed_power_events(&[steal], false, true);
        let slot = t
            .opp_vm()
            .hand
            .into_iter()
            .find(|c| c.entity_id == stolen_eid)
            .expect("stolen opp hand slot");
        (
            slot.cost,
            format!("{:?}", t.deck_vm()),
            t.cs.history.deck_known.mine,
        )
    };

    let (cost_a, dvm_a, known_a) = run_death_grip(20);
    let (cost_b, dvm_b, known_b) = run_death_grip(21);
    assert_eq!(
        cost_a, None,
        "R17.4-06: Death Grip hidden steal of 20 MUST NOT leak cached deck entity_cost=4 onto opp hand"
    );
    assert_eq!(cost_a, cost_b);
    assert_eq!(
        dvm_a, dvm_b,
        "R17.4-06: my deck_vm() must be 100% identical in World A vs World B"
    );
    assert!(known_a.contains_key(&20) && known_b.contains_key(&20));
    assert_eq!(
        known_a[&22].position, None,
        "R17.4-06: Death Grip hidden steal must symmetrically clear my Top on 22: {known_a:?}"
    );
    assert_eq!(
        known_a[&20].position, known_b[&20].position,
        "R17.4-06: Bottom badge on 20 must stay identical in World A vs World B"
    );

    // Part (b): R17.4-07 — DECK -> DECK transfer emptying opp deck clears all retained ghost rows.
    let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
    fb.collectible = true;
    let mut copy_m = minion("CS2_182", 90, 4, 4, 5, &[], &[]);
    copy_m.collectible = true;
    let (mut t, mut p) = started_tracker(vec![fb, copy_m]);
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=201 CardID=",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    t.note_deck_known(81, 2, "CS2_029", DeckKnownSource::Reveal, None);
    t.feed_power_events(
        &[PowerEvent::BeatrixDeckCopies {
            source: 50,
            controller: 2,
            copies: vec![(201, Some("CS2_182".into()))],
        }],
        false,
        true,
    );
    // Opp draws 201 hidden (1 card left in opp deck: 81; Beatrix 201 retained with hidden_left_deck=true).
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=201 tag=ZONE value=HAND",
            "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    assert_eq!(
        t.opp_vm().deck_known.len(),
        2,
        "precondition: both 81 and Beatrix 201 shown before emptying"
    );
    // Steal last card 81 via DECK->DECK ControlChange (2 -> 1), then report deck.opp == 0.
    let mut deck_counts = indexmap::IndexMap::new();
    deck_counts.insert("1".to_string(), 1);
    deck_counts.insert("2".to_string(), 0);
    let mut hand_counts = indexmap::IndexMap::new();
    hand_counts.insert("1".to_string(), 0);
    hand_counts.insert("2".to_string(), 1);
    t.feed_power_events(
        &[
            PowerEvent::ControlChange {
                entity_id: 81,
                card_id: String::new(),
                from_controller: 2,
                to_controller: 1,
                zone: "DECK".into(),
            },
            PowerEvent::Counts {
                hand: hand_counts,
                deck: deck_counts,
            },
        ],
        false,
        true,
    );
    assert!(
        t.opp_vm().deck_known.is_empty(),
        "R17.4-07: emptying opp deck via DECK->DECK steal must clear all retained deck_known & Beatrix ghost rows: {:?}",
        t.opp_vm().deck_known
    );
}

/// R17.5-01 [P0/P1]: Reconnecting with a hidden-stolen my card in opponent's `DECK` or `HAND`
/// must NEVER leak `my_deck_origin` into `opp_vm().deck_known` or prematurely settle `self.deck`;
/// and opponent shuffling a hidden-stolen my card back `HAND -> DECK` (e.g. Finley) must NOT
/// prematurely debit `self.deck` (World A vs World B symmetry).
#[test]
fn r17_5_01_reconnect_and_hand_to_deck_shuffle_stolen_my_card_zero_leak() {
    use hm_contract::types::DeckKnownSource;

    let setup_stolen = |stolen_eid: i64| {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        frost.collectible = true;
        let (mut t, mut p) = started_tracker(vec![fb, frost]);
        let code = encode_deckstring(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(315, 1), (662, 1)],
            sideboards: vec![],
        })
        .expect("deckstring");
        t.set_active_deck(&code).expect("set_active_deck");
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=21 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=80 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        // 20 is publicly known in my deck with non-empty my_deck_origin; 21 is completely unknown.
        t.note_deck_known(20, 1, "CS2_029", DeckKnownSource::Reveal, None);
        t.cs.my_deck_origin.insert(20, "CS2_029".into());
        // Hidden me -> opp DECK steal of stolen_eid (World A: 20, World B: 21).
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:00.5000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={stolen_eid} tag=CONTROLLER value=2"
                ),
                "D 12:00:00.5500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        (t, p)
    };

    // Part A: Reconnect with stolen card in opp DECK or opp HAND.
    for opp_zone in ["DECK", "HAND"] {
        let run_reconnect = |stolen_eid: i64| {
            let (mut t, _) = setup_stolen(stolen_eid);
            let stay_mine = if stolen_eid == 20 { 21 } else { 20 };
            let mut p_rec = PowerLogParser::new();
            feed_script(
                &mut t,
                &mut p_rec,
                &format!(
                    "{R17_1_RECONNECT_HEAD}\
                     +4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
                     +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
                     +{stay_mine}\n:p=1\n:z=DECK\n\
                     +80\n:p=2\n:z=DECK\n\
                     +{stolen_eid}\n:p=2\n:z={opp_zone}\n\
                     @1 STEP=MAIN_ACTION"
                ),
            );
            t
        };

        let ta = run_reconnect(20);
        let tb = run_reconnect(21);
        assert!(
            ta.opp_vm().deck_known.is_empty() && tb.opp_vm().deck_known.is_empty(),
            "R17.5-01 ({opp_zone}): reconnect MUST NOT leak my_deck_origin into opp_vm().deck_known: A={:?} B={:?}",
            ta.opp_vm().deck_known,
            tb.opp_vm().deck_known
        );
        assert_eq!(
            format!("{:?}", ta.deck_vm()),
            format!("{:?}", tb.deck_vm()),
            "R17.5-01 ({opp_zone}): reconnect MUST NOT settle my deck differently in World A vs B"
        );
        assert!(
            !ta.cs.my_deck_debited.contains(&20),
            "R17.5-01 ({opp_zone}): stolen 20 must remain undebited after hidden opp reconnect"
        );
        assert!(
            ta.cs.pending_deck_exit.get(&20).is_some_and(|p| p.mine)
                && tb.cs.pending_deck_exit.get(&21).is_some_and(|p| p.mine),
            "R17.5-01 ({opp_zone}): pending_deck_exit(mine=true) must be retained across reconnect"
        );
        assert!(
            ta.cs
                .history
                .deck_known
                .mine
                .get(&20)
                .is_some_and(|e| e.hidden_left_deck),
            "R17.5-01 ({opp_zone}): deck_known.mine[20] must stay hidden_left_deck=true"
        );
    }

    // Part B: Opp draws stolen card hidden into HAND, then shuffles it HAND -> DECK (e.g. Finley).
    let run_finley = |stolen_eid: i64| {
        let (mut t, mut p) = setup_stolen(stolen_eid);
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={stolen_eid} tag=ZONE value=HAND"
                ),
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                &format!(
                    "D 12:00:02.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={stolen_eid} tag=ZONE value=DECK"
                ),
                "D 12:00:02.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t
    };

    let fa = run_finley(20);
    let fb = run_finley(21);
    assert_eq!(
        format!("{:?}", fa.deck_vm()),
        format!("{:?}", fb.deck_vm()),
        "R17.5-01 (Finley HAND->DECK): World A vs World B my deck_vm() must stay 100% identical"
    );
    assert!(
        !fa.cs.my_deck_debited.contains(&20)
            && fa.cs.pending_deck_exit.get(&20).is_some_and(|p| p.mine)
            && fb.cs.pending_deck_exit.get(&21).is_some_and(|p| p.mine),
        "R17.5-01 (Finley HAND->DECK): hidden shuffle back to opp deck must NOT prematurely settle my deck"
    );
}

/// R17.5-02 [P1]:
/// - (a) Death Grip hitting my known Top card or my Beatrix Top copy must NOT branch on `was_known_my_top`:
///   clears `entity_cost`, clears Top symmetrically, retains `deck_known.mine` & Beatrix highlight (World A == B).
/// - (b) Death Grip stealing back a previously `opp -> me` stolen card vs stealing my own card must keep
///   `OppHandOrigin::Created`, `deck_model_tainted == (true, true)`, `created["?"]`, and `deck_known.opp` 100% symmetric.
#[test]
fn r17_5_02_death_grip_known_top_and_return_steal_symmetry() {
    use hm_contract::types::{DeckKnownSource, DeckPosition, DeckPositionNamed, OppHandOrigin};

    let make_death_grip_ev = |stolen_eid: i64| {
        let mut p2 = PowerLogParser::new();
        let _ = ranked_header(&mut p2);
        let mut steal = scenario::lines(&mut p2, "+20\n:p=2\n:z=HAND\n@1 STEP=MAIN_ACTION")
            .into_iter()
            .find(|e| matches!(e, PowerEvent::Zone { entity_id: 20, .. }))
            .expect("base Zone");
        if let PowerEvent::Zone {
            entity_id,
            card_id,
            controller,
            from_controller,
            from,
            to,
            setup_phase,
            during_mulligan,
            ..
        } = &mut steal
        {
            *entity_id = stolen_eid;
            card_id.clear();
            *controller = 2;
            *from_controller = Some(1);
            *from = "DECK".into();
            *to = "HAND".into();
            *setup_phase = false;
            *during_mulligan = false;
        }
        steal
    };

    // Part (a): Death Grip steals known my Top card 22 (with entity_cost=2) OR my Beatrix Top copy 201 vs unknown 21.
    let run_top_grip = |stolen_eid: i64, beatrix_on_top: bool| {
        let mut beatrix = minion("JAIL_397", 120_100, 6, 6, 6, &[], &[]);
        beatrix.collectible = true;
        let mut yeti = minion("CS2_182", 90, 4, 4, 5, &[], &[]);
        yeti.collectible = true;
        let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        frost.collectible = true;
        let (mut t, mut p) = started_tracker(vec![beatrix, yeti, frost]);
        let code = encode_deckstring(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(662, 1), (90, 1)],
            sideboards: vec![],
        })
        .expect("deckstring");
        t.set_active_deck(&code).expect("set_active_deck");
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0800000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=50 CardID=JAIL_397",
                "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
                "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=21 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=22 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=201 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.feed_power_events(
            &[PowerEvent::BeatrixDeckCopies {
                source: 50,
                controller: 1,
                copies: vec![(201, Some("CS2_182".into()))],
            }],
            false,
            true,
        );
        if beatrix_on_top {
            t.note_deck_known(
                201,
                1,
                "CS2_182",
                DeckKnownSource::Reveal,
                Some(DeckPosition::Named(DeckPositionNamed::Top)),
            );
            t.cs.entity_cost.insert(201, 4);
        } else {
            t.note_deck_known(
                22,
                1,
                "CS2_024",
                DeckKnownSource::Reveal,
                Some(DeckPosition::Named(DeckPositionNamed::Top)),
            );
            t.cs.entity_cost.insert(22, 2);
        }
        let j397_ctx = |tracker: &Tracker| CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(50),
            match_started_at: tracker.match_started_at().unwrap(),
        };
        let pre_j397 = t
            .card_related_context("JAIL_397", Some(&j397_ctx(&t)))
            .highlight
            .map(|h| h.targets)
            .unwrap_or_default();
        assert!(
            pre_j397.iter().any(|k| k.entity_id == Some(201)),
            "pre-steal positive control: JAIL_397 highlight includes 201: {pre_j397:?}"
        );
        t.feed_power_events(&[make_death_grip_ev(stolen_eid)], false, true);
        let slot = t
            .opp_vm()
            .hand
            .into_iter()
            .find(|c| c.entity_id == stolen_eid)
            .expect("stolen opp hand slot");
        let post_j397 = t
            .card_related_context("JAIL_397", Some(&j397_ctx(&t)))
            .highlight
            .map(|h| h.targets)
            .unwrap_or_default();
        (slot.cost, format!("{:?}", t.deck_vm()), post_j397, t)
    };

    let (c_top, vm_top, j_top, t_top) = run_top_grip(22, false);
    let (c_unk, vm_unk, j_unk, _) = run_top_grip(21, false);
    assert_eq!(
        c_top, None,
        "R17.5-02: Death Grip on my Top card 22 MUST clear entity_cost"
    );
    assert_eq!(c_top, c_unk);
    assert_eq!(
        vm_top, vm_unk,
        "R17.5-02: Death Grip on Top 22 vs unknown 21 must match"
    );
    assert_eq!(j_top, j_unk);
    assert!(
        t_top
            .cs
            .history
            .deck_known
            .mine
            .get(&22)
            .is_some_and(|e| e.hidden_left_deck && e.position.is_none()),
        "R17.5-02: Top 22 must be retained with hidden_left_deck=true and position=None"
    );

    let (cb_top, vmb_top, jb_top, mut tb_top) = run_top_grip(201, true);
    let (cb_unk, vmb_unk, jb_unk, _) = run_top_grip(21, true);
    assert_eq!(
        cb_top, None,
        "R17.5-02: Death Grip on Beatrix Top 201 MUST clear entity_cost"
    );
    assert_eq!(cb_top, cb_unk);
    assert_eq!(vmb_top, vmb_unk);
    assert_eq!(
        jb_top, jb_unk,
        "R17.5-02: JAIL_397 highlight must retain Beatrix Top 201 symmetrically across World A vs B"
    );
    assert!(jb_top.iter().any(|k| k.entity_id == Some(201)));
    // Public reveal of 201 drops it cleanly.
    tb_top.feed_power_events(
        &[PowerEvent::Reveal {
            deck_observation: Default::default(),
            entity_id: 201,
            card_id: "CS2_182".into(),
            controller: 2,
            zone: "HAND".into(),
            premium: 0,
            creator_dbf_id: None,
            creator_card_id: None,
            identity_changed: None,
        }],
        false,
        true,
    );
    assert!(!tb_top
        .card_related_context(
            "JAIL_397",
            Some(&CardQueryContext {
                side: MatchSide::Me,
                entity_id: Some(50),
                match_started_at: tb_top.match_started_at().unwrap(),
            }),
        )
        .highlight
        .map(|h| h.targets)
        .unwrap_or_default()
        .iter()
        .any(|k| k.entity_id == Some(201)));

    // Part (b): Prior opp -> me hidden DECK steal of 81, then Death Grip steals back 81 (World A) vs my 20 (World B).
    let run_return_grip = |stolen_eid: i64| {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        frost.collectible = true;
        let (mut t, mut p) = started_tracker(vec![fb, frost]);
        let code = encode_deckstring(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(315, 1), (662, 1)],
            sideboards: vec![],
        })
        .expect("deckstring");
        t.set_active_deck(&code).expect("set_active_deck");
        t.import_opponent_deck(&code).expect("import_opponent_deck");
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(81, 2, "CS2_029", DeckKnownSource::Reveal, None);
        t.cs.history.opp_deck_origin.insert(81, "CS2_029".into());
        // Step 1: Hidden opp -> me DECK steal of 81.
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.5000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=CONTROLLER value=1",
                "D 12:00:00.5500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        assert_eq!(t.cs.created.get("?").copied(), Some(1));
        // Step 2: Death Grip steals stolen_eid (81 return-steal vs 20 my card) into opp HAND.
        t.feed_power_events(&[make_death_grip_ev(stolen_eid)], false, true);
        let origin = t.cs.opp_hand.get(&stolen_eid).expect("opp hand rec").origin;
        (
            origin,
            (t.cs.deck_model_tainted.mine, t.cs.deck_model_tainted.opp),
            t.cs.created.get("?").copied(),
            t.opp_vm().deck_known,
            format!("{:?}", t.deck_vm()),
        )
    };

    let (orig_a, taint_a, unk_a, opp_k_a, dvm_a) = run_return_grip(81);
    let (orig_b, taint_b, unk_b, opp_k_b, dvm_b) = run_return_grip(20);
    assert_eq!(
        (orig_a, orig_b),
        (OppHandOrigin::Created, OppHandOrigin::Created),
        "R17.5-02: Death Grip return-steal of 81 MUST NOT leak OppHandOrigin::Drawn"
    );
    assert_eq!(
        (taint_a, taint_b),
        ((true, true), (true, true)),
        "R17.5-02: Death Grip with pending opp exit must symmetrically taint both sides"
    );
    assert_eq!(
        (unk_a, unk_b),
        (Some(1), Some(1)),
        "R17.5-02: Death Grip return-steal MUST NOT selectively decrement created[\"?\"]"
    );
    assert_eq!(opp_k_a, opp_k_b);
    assert!(opp_k_a.iter().any(|k| k.entity_id == Some(81)));
    assert_eq!(dvm_a, dvm_b);
}

/// R17.5-03 [P1/P2]: Dual-side public guarantee counter (`my_hidden_non_top_exits`) and
/// `!origin.is_empty()` for `MatchSide::Me` keep `DMF_108` (`note_deck_replacement` & `DeckSpells`),
/// `WW_430` (`NoninitialAboveOne`), `JAIL_384` (`public_original_deck_entity`), `JAIL_327`
/// (`deck_cost_candidates`), and `TTN_741` (`DisguisedKthir`) 100% symmetric after hidden
/// `me -> opp` steal (with pre-steal positive controls!).
#[test]
fn r17_5_03_my_side_public_guarantees_and_noninitial_above_one_symmetry() {
    use hm_contract::types::DeckKnownSource;

    // Part A: note_deck_replacement(Me, "DMF_108") + TTN_741 (DisguisedKthir) + JAIL_327 + DMF_108 DeckSpells.
    let run_guarantees = |stolen_eid: i64| {
        let mut lunacy = spell("DMF_108", 61_587, 2, Some("ARCANE"), &[]);
        lunacy.collectible = true;
        let mut yeti = minion("CS2_182", 90, 4, 4, 5, &[], &[]);
        yeti.collectible = true;
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut seven_spell = spell("CS2_032", 1004, 7, Some("FIRE"), &[]);
        seven_spell.collectible = true;
        let mut kthir = minion("TTN_741", 98_741, 4, 4, 4, &[], &[]);
        kthir.collectible = true;
        let mut jail327 = spell("JAIL_327", 126_617, 3, None, &[]);
        jail327.collectible = true;
        let (mut t, mut p) = started_tracker(vec![lunacy, yeti, fb, seven_spell, kthir, jail327]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0800000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=15 CardID=TTN_741",
                "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=21 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        let me_ctx = |tracker: &Tracker| CardQueryContext {
            side: MatchSide::Me,
            entity_id: None,
            match_started_at: tracker.match_started_at().unwrap(),
        };
        t.note_deck_known(20, 1, "CS2_182", DeckKnownSource::Reveal, None);
        t.cs.entity_cost.insert(20, 4);
        // Pre-steal positive controls: opp's TTN_741 (DisguisedKthir) & my JAIL_327 see guaranteed known minion 20!
        let pre_kthir = t.dynamic_related_for("TTN_741", MatchSide::Opp, Some(15));
        assert!(
            pre_kthir
                .as_ref()
                .is_some_and(|r| r.cards.iter().any(|c| c.card_id == "CS2_182")),
            "pre-steal TTN_741 (targeting Me deck) positive control must see CS2_182: {pre_kthir:?}"
        );
        let pre_jail327 = t.dynamic_related_for("JAIL_327", MatchSide::Me, None);
        assert_eq!(
            pre_jail327.as_ref().and_then(|r| r.unknown_count),
            Some(1),
            "pre-steal JAIL_327 (Me) positive control: 2 total - 1 guaranteed = 1 unknown: {pre_jail327:?}"
        );
        // Hidden me -> opp DECK steal of stolen_eid (20 known vs 21 unknown); my deck count is now 1.
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:00.5000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={stolen_eid} tag=CONTROLLER value=2"
                ),
                "D 12:00:00.5500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        let post_kthir = t.dynamic_related_for("TTN_741", MatchSide::Opp, Some(15));
        let post_jail327 = format!(
            "{:?}",
            t.card_related_context("JAIL_327", Some(&me_ctx(&t)))
        );
        assert_eq!(
            t.dynamic_related_for("JAIL_327", MatchSide::Me, None)
                .as_ref()
                .and_then(|r| r.unknown_count),
            Some(1),
            "post-steal JAIL_327 (Me): 1 total - 0 guaranteed = 1 unknown"
        );
        // Cast DMF_108 on my deck: 20 is NOT publicly guaranteed still in deck (seen_at_hidden_exits=0 != 1),
        // so DMF_108 MUST symmetrically set deck_model_tainted.mine = true in BOTH World A and World B!
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=40 CardID=DMF_108",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
                "D 12:00:01.1000000 GameState.DebugPrintPower() - BLOCK_START BlockType=PLAY Entity=40 EffectCardId= EffectIndex=0 Target=0",
                "D 12:00:01.1000000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=40 tag=ZONE value=PLAY",
                "D 12:00:01.2000000 GameState.DebugPrintPower() - BLOCK_END",
                "D 12:00:01.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        (post_kthir, post_jail327, t.cs.deck_model_tainted.mine)
    };

    let (ka, j327a, taint_a) = run_guarantees(20);
    let (kb, j327b, taint_b) = run_guarantees(21);
    assert_eq!(ka, kb, "R17.5-03: TTN_741 (Me) must match in World A vs B");
    assert!(
        ka.as_ref().is_none_or(|r| r.cards.is_empty()),
        "R17.5-03: TTN_741 (Me) must not claim CS2_182 is guaranteed after hidden steal: {ka:?}"
    );
    assert_eq!(
        j327a, j327b,
        "R17.5-03: JAIL_327 (Me) must match in World A vs B"
    );
    assert_eq!(
        (taint_a, taint_b),
        (true, true),
        "R17.5-03: DMF_108 note_deck_replacement(Me) must taint symmetrically in World A vs B"
    );

    // Part A2 (R17.6): DMF_108 DeckSpells (relative_pools.rs) positive control + World A vs B symmetry on Me!
    let run_deck_spells = |stolen_eid: i64| {
        let mut lunacy = spell("DMF_108", 61_587, 2, Some("ARCANE"), &[]);
        lunacy.collectible = true;
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut seven_spell = spell("CS2_032", 1004, 7, Some("FIRE"), &[]);
        seven_spell.collectible = true;
        let (mut t, mut p) = started_tracker(vec![lunacy, fb, seven_spell]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=21 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(20, 1, "CS2_029", DeckKnownSource::Reveal, None);
        t.note_deck_known(21, 1, "CS2_029", DeckKnownSource::Reveal, None);
        t.cs.entity_cost.insert(20, 4);
        t.cs.entity_cost.insert(21, 4);
        let pre_lunacy = t.dynamic_related_for("DMF_108", MatchSide::Me, None);
        assert!(
            pre_lunacy
                .as_ref()
                .is_some_and(|r| r.cards.iter().any(|c| c.card_id == "CS2_032")),
            "pre-steal DMF_108 DeckSpells (Me) positive control must resolve 7-cost CS2_032: {pre_lunacy:?}"
        );
        t.cs.history.deck_known.mine.shift_remove(&21);
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:00.5000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={stolen_eid} tag=CONTROLLER value=2"
                ),
                "D 12:00:00.5500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.dynamic_related_for("DMF_108", MatchSide::Me, None)
    };
    let ds_a = run_deck_spells(20);
    let ds_b = run_deck_spells(21);
    assert_eq!(
        (ds_a, ds_b),
        (None, None),
        "R17.5-03 / R17.6: DMF_108 DeckSpells (Me) must return None symmetrically after hidden steal"
    );

    // Part B: WW_430 (NoninitialAboveOne) + JAIL_384 (public_original_deck_entity) on MatchSide::Me.
    let run_highlights = |stolen_eid: i64| {
        let mut ww430 = minion("WW_430", 101_430, 5, 5, 5, &[], &[]);
        ww430.collectible = true;
        let mut hogger = minion("JAIL_384", 120_384, 5, 4, 4, &[], &[]);
        hogger.collectible = true;
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.rarity = Some("LEGENDARY".into());
        fb.collectible = true;
        let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        frost.rarity = Some("LEGENDARY".into());
        frost.collectible = true;
        let (mut t, mut p) = started_tracker(vec![ww430, hogger, fb, frost]);
        feed_script(
            &mut t,
            &mut p,
            "+21\n:p=1\n:z=DECK\n\
             +22\n:p=1\n:z=DECK\n\
             +23\n:p=1\n:z=DECK\n\
             +50 CS2_024\n:p=1\n:t=S\n:z=PLAY\n\
             @1 STEP=BEGIN_MULLIGAN\n\
             @1 STEP=MAIN_ACTION\n\
             >POWER 50 0\n\
             +60 CS2_029\n:p=1\n:t=S\n:z=DECK\n:COST=4\n:CREATOR=50\n\
             .\n\
             @60 COST=4\n\
             @1 STEP=MAIN_ACTION",
        );
        // Exercise the exact `entity_cost`-only NoninitialAboveOne path (`observed_cost = None`, `entity_cost[60] = 4`):
        t.cs.history
            .deck_known
            .mine
            .get_mut(&60)
            .expect("60 in deck_known.mine")
            .observed_cost = None;
        assert_eq!(t.cs.entity_cost.get(&60), Some(&4));
        t.note_deck_known(22, 1, "CS2_024", DeckKnownSource::Reveal, None);
        t.cs.my_deck_origin.insert(22, "CS2_024".into());
        t.note_deck_known(23, 1, "CS2_029", DeckKnownSource::Reveal, None);
        t.cs.my_deck_generated.shift_remove(&23);
        t.cs.my_deck_origin.shift_remove(&23);
        let me_ctx = |tracker: &Tracker| CardQueryContext {
            side: MatchSide::Me,
            entity_id: None,
            match_started_at: tracker.match_started_at().unwrap(),
        };
        // Pre-steal positive controls:
        let pre_ww430 = t
            .card_related_context("WW_430", Some(&me_ctx(&t)))
            .highlight;
        assert!(
            pre_ww430
                .as_ref()
                .is_some_and(|h| h.targets.iter().any(|k| k.entity_id == Some(60))),
            "pre-steal WW_430 positive control must highlight noninitial cost-4 entity 60: {pre_ww430:?}"
        );
        let pre_j384 = t
            .card_related_context("JAIL_384", Some(&me_ctx(&t)))
            .highlight;
        assert!(
            pre_j384
                .as_ref()
                .is_some_and(|h| h.targets.iter().any(|k| k.entity_id == Some(22))
                    && !h.targets.iter().any(|k| k.entity_id == Some(23))),
            "pre-steal JAIL_384 positive control must highlight true original 22 and NOT originless 23: {pre_j384:?}"
        );
        // Hidden me -> opp DECK steal of stolen_eid (World A: 60 or 23; World B: 21).
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:00.5000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={stolen_eid} tag=CONTROLLER value=2"
                ),
                "D 12:00:00.5500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        (
            format!("{:?}", t.card_related_context("WW_430", Some(&me_ctx(&t)))),
            format!(
                "{:?}",
                t.card_related_context("JAIL_384", Some(&me_ctx(&t)))
            ),
        )
    };

    let (w60, j60) = run_highlights(60);
    let (w23, j23) = run_highlights(23);
    let (w21, j21) = run_highlights(21);
    assert_eq!(
        w60, w21,
        "R17.5-03: WW_430 (NoninitialAboveOne) must stay 100% identical after hidden steal of 60 vs 21"
    );
    assert_eq!(w23, w21);
    assert_eq!(
        j23, j21,
        "R17.5-03: JAIL_384 MUST NOT treat empty my_deck_origin[\"\"] placeholder on stolen 23 as original deck card"
    );
    assert_eq!(j60, j21);
}

/// R17.5-04 [P1/P2]: Strict isolation of `opp_deck_generated` vs `opp_hidden_transformed`:
/// - (a) An originally generated `TIME_619` undergoing hidden transform MUST stay generated and
///   MUST NOT flip `is_opp_originally_generated` to false and falsely pop Fabled guesses;
/// - (b) An originally unknown deck card undergoing hidden transform into `TIME_619` or Arena
///   `LEG_FACE` and later revealed in hand/secret/play MUST NOT pollute `opp_deck_origin`,
///   `opp_fabled_guesses`, or `opp_arena_legendary_buckets`.
#[test]
fn r17_5_04_opp_deck_generated_vs_hidden_transformed_isolation() {
    use hm_contract::types::DeckKnownSource;
    use hm_core::tracker::ArenaLegendaryBucketSpec;
    use std::sync::Arc;

    let seq1 = std::num::NonZeroI64::new(1).expect("nz");

    // Part (a): Generated TIME_619 transformed hidden in hand or deck must NOT trigger Fabled guesses!
    let mut f0 = minion("TIME_619", 118_619, 4, 4, 4, &[], &[]);
    f0.collectible = true;
    let mut f1 = spell("TIME_619t", 118_620, 2, None, &[]);
    f1.collectible = false;
    let mut f2 = spell("TIME_619t2", 118_621, 3, None, &[]);
    f2.collectible = false;
    let mut fires = spell("TSC_657", 72_657, 2, Some("FIRE"), &[]);
    fires.collectible = true;

    let (mut t, mut p) = started_tracker(vec![f0.clone(), f1.clone(), f2.clone(), fires.clone()]);
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            // Post-setup generated TIME_619 in opp deck (in opp_deck_generated!)
            "D 12:00:00.3000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=83 CardID=TIME_619",
            "D 12:00:00.3000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.3000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.3500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    assert!(t.cs.history.opp_deck_generated.contains(&83));
    assert!(
        t.opp_vm().guess.is_none(),
        "precondition: generated TIME_619 must NOT trigger Fabled guesses"
    );
    // Opp draws 83 hidden and transforms it hidden in hand!
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=83 tag=ZONE value=HAND",
            "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    t.feed_power_events(
        &[PowerEvent::Reveal {
            deck_observation: Default::default(),
            entity_id: 83,
            card_id: String::new(),
            controller: 2,
            zone: "HAND".into(),
            premium: 0,
            creator_dbf_id: None,
            creator_card_id: None,
            identity_changed: Some(true),
        }],
        false,
        true,
    );
    assert!(
        t.cs.history.opp_deck_generated.contains(&83)
            && t.cs.history.opp_hidden_transformed.contains(&83),
        "83 remains in opp_deck_generated and is also recorded in opp_hidden_transformed"
    );
    assert!(
        t.opp_vm().guess.is_none(),
        "R17.5-04: hidden transform of generated TIME_619 MUST NOT flip it to non-generated and pop Fabled guesses: {:?}",
        t.opp_vm().guess
    );

    // Part (b): Unknown original opp deck card 84 hidden-transformed via DeckTransformTarget into
    // TIME_619 (Fabled) or Arena LEG_FACE, then revealed in HAND / PLAY / SECRET -> ZERO false pollution!
    let mut leg = minion("LEG_FACE", 99_941, 6, 6, 6, &[], &[]);
    leg.rarity = Some("LEGENDARY".into());
    leg.collectible = true;
    let mut pkg1 = spell("PKG_A", 99_942, 2, None, &[]);
    pkg1.collectible = true;
    let mut sec = spell("LEG_SEC", 99_944, 3, None, &["SECRET"]);
    sec.rarity = Some("LEGENDARY".into());
    sec.collectible = true;
    let (mut t2, mut p2) = started_tracker(vec![f0, f1, f2, fires, leg, pkg1, sec]);
    t2.cs.meta.game_type = Some("GT_UNDERGROUND_ARENA".into());
    t2.set_arena_legendary_buckets(
        Arc::new(vec![]),
        Arc::new(vec![
            ArenaLegendaryBucketSpec {
                legendary_card_id: "LEG_FACE".into(),
                package_card_ids: vec!["PKG_A".into()],
                player_class: "PRIEST".into(),
                offered: 120,
            },
            ArenaLegendaryBucketSpec {
                legendary_card_id: "LEG_SEC".into(),
                package_card_ids: vec!["PKG_A".into()],
                player_class: "PRIEST".into(),
                offered: 120,
            },
        ]),
    );
    feed_raw(
        &mut t2,
        &mut p2,
        &[
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=84 CardID=",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=85 CardID=",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=86 CardID=",
            "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    // Transform 84, 85, 86 hidden in opp deck via TSC_657.
    t2.feed_power_events(
        &[
            PowerEvent::DeckTransformTarget {
                entity_id: 84,
                controller: 2,
                source: 60,
                source_card_id: "TSC_657".into(),
                play_seq: seq1,
                face_revealed: false,
            },
            PowerEvent::DeckTransformTarget {
                entity_id: 85,
                controller: 2,
                source: 60,
                source_card_id: "TSC_657".into(),
                play_seq: seq1,
                face_revealed: false,
            },
            PowerEvent::DeckTransformTarget {
                entity_id: 86,
                controller: 2,
                source: 60,
                source_card_id: "TSC_657".into(),
                play_seq: seq1,
                face_revealed: false,
            },
        ],
        false,
        true,
    );
    assert!(
        t2.cs.history.opp_hidden_transformed.contains(&84)
            && !t2.cs.history.opp_deck_generated.contains(&84),
        "R17.5-04: DeckTransformTarget must write ONLY to opp_hidden_transformed, NOT opp_deck_generated"
    );
    // Opp draws 84 (revealed as TIME_619 in HAND, then played), draws 85 (revealed as LEG_FACE in HAND),
    // and puts 86 into SECRET revealed as LEG_SEC!
    feed_raw(
        &mut t2,
        &mut p2,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=84 tag=ZONE value=HAND",
            "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=85 tag=ZONE value=HAND",
            "D 12:00:01.1000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=86 tag=ZONE value=SECRET",
            "D 12:00:01.1500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    t2.feed_power_events(
        &[
            PowerEvent::Reveal {
                deck_observation: Default::default(),
                entity_id: 84,
                card_id: "TIME_619".into(),
                controller: 2,
                zone: "HAND".into(),
                premium: 0,
                creator_dbf_id: None,
                creator_card_id: None,
                identity_changed: None,
            },
            PowerEvent::Reveal {
                deck_observation: Default::default(),
                entity_id: 85,
                card_id: "LEG_FACE".into(),
                controller: 2,
                zone: "HAND".into(),
                premium: 0,
                creator_dbf_id: None,
                creator_card_id: None,
                identity_changed: None,
            },
            PowerEvent::Reveal {
                deck_observation: Default::default(),
                entity_id: 86,
                card_id: "LEG_SEC".into(),
                controller: 2,
                zone: "SECRET".into(),
                premium: 0,
                creator_dbf_id: None,
                creator_card_id: None,
                identity_changed: None,
            },
        ],
        false,
        true,
    );
    // Play 84 to board so settle_deck_exit runs with revealed_id="TIME_619".
    feed_raw(
        &mut t2,
        &mut p2,
        &[
            "D 12:00:02.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=PLAY Entity=84 EffectCardId= EffectIndex=0 Target=0",
            "D 12:00:02.0500000 GameState.DebugPrintPower() -     SHOW_ENTITY - Updating Entity=84 CardID=TIME_619",
            "D 12:00:02.0500000 GameState.DebugPrintPower() -         tag=CONTROLLER value=2",
            "D 12:00:02.0500000 GameState.DebugPrintPower() -         tag=ZONE value=PLAY",
            "D 12:00:02.1000000 GameState.DebugPrintPower() - BLOCK_END",
            "D 12:00:02.1500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    assert_ne!(
        t2.cs.history.opp_deck_origin.get(&84).map(String::as_str),
        Some("TIME_619"),
        "R17.5-04: settle_deck_exit must NOT write transformed face TIME_619 into opp_deck_origin"
    );
    assert!(
        t2.opp_vm().guess.is_none(),
        "R17.5-04: transformed TIME_619 in hand/play must NOT trigger Fabled guesses: {:?}",
        t2.opp_vm().guess
    );
    assert!(
        t2.opp_vm().arena_legendary_buckets.is_none(),
        "R17.5-04: transformed LEG_FACE (hand) / LEG_SEC (secret) must NOT pollute Arena legendary buckets: {:?}",
        t2.opp_vm().arena_legendary_buckets
    );
    // Positive control: a true untransformed deck_known.opp TIME_619 still triggers Fabled guesses!
    t2.note_deck_known(87, 2, "TIME_619", DeckKnownSource::Reveal, None);
    assert!(
        t2.opp_vm()
            .guess
            .as_ref()
            .is_some_and(|g| g.iter().any(|c| c.card_id == "TIME_619t")),
        "positive control: real untransformed TIME_619 must trigger Fabled guess TIME_619t"
    );
}

/// R17.5-05 [P1]: When opponent draws a card from opp deck into opp hand after a hidden `me -> opp`
/// deck steal and hidden-transforms that hand card, BOTH World A (opp drew & transformed my stolen
/// card) and World B (opp drew & transformed opp's own `Drawn` card) must symmetrically taint BOTH
/// `deck_model_tainted.mine` and `deck_model_tainted.opp`, without writing to `opp_deck_generated`.
#[test]
fn r17_5_05_opp_hidden_hand_transform_stolen_my_card_symmetric_taint() {
    let run_world = |drawn_eid: i64| {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        frost.collectible = true;
        let (mut t, mut p) = started_tracker(vec![fb, frost]);
        let code = encode_deckstring(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(315, 1), (662, 1)],
            sideboards: vec![],
        })
        .expect("deckstring");
        t.set_active_deck(&code).expect("set_active_deck");
        t.import_opponent_deck(&code).expect("import_opponent_deck");
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                // Hidden me -> opp DECK steal of my card 20 (single direction: deck_model_tainted stays false, false).
                "D 12:00:00.5000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=20 tag=CONTROLLER value=2",
                "D 12:00:00.5500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        assert_eq!(
            (t.cs.deck_model_tainted.mine, t.cs.deck_model_tainted.opp),
            (false, false),
            "precondition: single-direction hidden steal does not permanently taint either side yet"
        );
        // Opp draws drawn_eid hidden into opp HAND (World A: 20 my stolen card; World B: 81 opp's card).
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={drawn_eid} tag=ZONE value=HAND"
                ),
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        // Hidden in-hand transform on drawn_eid!
        t.feed_power_events(
            &[PowerEvent::Reveal {
                deck_observation: Default::default(),
                entity_id: drawn_eid,
                card_id: String::new(),
                controller: 2,
                zone: "HAND".into(),
                premium: 0,
                creator_dbf_id: None,
                creator_card_id: None,
                identity_changed: Some(true),
            }],
            false,
            true,
        );
        t
    };

    let ta = run_world(20);
    let tb = run_world(81);
    assert_eq!(
        (ta.cs.deck_model_tainted.mine, ta.cs.deck_model_tainted.opp),
        (true, true),
        "R17.5-05 (World A: stolen my card 20 transformed in opp hand): both sides must taint"
    );
    assert_eq!(
        (tb.cs.deck_model_tainted.mine, tb.cs.deck_model_tainted.opp),
        (true, true),
        "R17.5-05 (World B: opp's own Drawn 81 transformed while my exit pending): both sides must taint symmetrically"
    );
    assert!(
        ta.cs.my_deck_transformed.contains(&20),
        "R17.5-05: stolen my card 20 must be recorded in my_deck_transformed"
    );
    assert!(
        ta.cs.history.opp_hidden_transformed.contains(&20)
            && tb.cs.history.opp_hidden_transformed.contains(&81),
        "R17.5-05: hidden hand transforms recorded in opp_hidden_transformed"
    );
    assert!(
        !tb.cs.history.opp_deck_generated.contains(&81),
        "R17.5-04/05: hidden hand transform MUST NOT write to opp_deck_generated"
    );
}

/// R17.6-01 [P1]: Reconnecting after a disconnect-period hidden steal of my card into opp HAND
/// increments `my_hidden_non_top_exits` symmetrically so `WW_430` (`NoninitialAboveOne`) and
/// `DMF_108` (`DeckSpells`) match 100% between World A (known card stolen) and World B (unknown stolen).
#[test]
fn r17_6_01_disconnect_stolen_my_card_reconnect_ww430_and_deck_spells_symmetry() {
    use hm_contract::types::DeckKnownSource;

    let run_ww430_disconnect = |stolen_eid: i64| {
        let mut ww430 = minion("WW_430", 101_430, 5, 5, 5, &[], &[]);
        ww430.collectible = true;
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        frost.collectible = true;
        let (mut t, mut p) = started_tracker(vec![ww430, fb, frost]);
        feed_script(
            &mut t,
            &mut p,
            "+21\n:p=1\n:z=DECK\n\
             +50 CS2_024\n:p=1\n:t=S\n:z=PLAY\n\
             @1 STEP=BEGIN_MULLIGAN\n\
             @1 STEP=MAIN_ACTION\n\
             >POWER 50 0\n\
             +60 CS2_029\n:p=1\n:t=S\n:z=DECK\n:COST=4\n:CREATOR=50\n\
             .\n\
             @60 COST=4\n\
             @1 STEP=MAIN_ACTION",
        );
        t.cs.history
            .deck_known
            .mine
            .get_mut(&60)
            .expect("60 in deck_known.mine")
            .observed_cost = None;
        let me_ctx = |tracker: &Tracker| CardQueryContext {
            side: MatchSide::Me,
            entity_id: None,
            match_started_at: tracker.match_started_at().unwrap(),
        };
        assert!(
            t.card_related_context("WW_430", Some(&me_ctx(&t)))
                .highlight
                .as_ref()
                .is_some_and(|h| h.targets.iter().any(|k| k.entity_id == Some(60))),
            "pre-disconnect WW_430 positive control must highlight entity 60"
        );
        let stay_mine = if stolen_eid == 60 { 21 } else { 60 };
        let mut p_rec = PowerLogParser::new();
        feed_script(
            &mut t,
            &mut p_rec,
            &format!(
                "{R17_1_RECONNECT_HEAD}\
                 +4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
                 +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
                 +50 CS2_024\n:p=1\n:t=S\n:z=PLAY\n\
                 +{stay_mine}\n:p=1\n:z=DECK\n\
                 +{stolen_eid}\n:p=2\n:z=HAND\n\
                 @1 STEP=MAIN_ACTION"
            ),
        );
        format!("{:?}", t.card_related_context("WW_430", Some(&me_ctx(&t))))
    };

    assert_eq!(
        run_ww430_disconnect(60),
        run_ww430_disconnect(21),
        "R17.6-01: WW_430 must stay 100% identical after disconnect steal + reconnect (World A vs B)"
    );

    let run_deck_spells_disconnect = |stolen_eid: i64| {
        let mut lunacy = spell("DMF_108", 61_587, 2, Some("ARCANE"), &[]);
        lunacy.collectible = true;
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut seven = spell("CS2_032", 1004, 7, Some("FIRE"), &[]);
        seven.collectible = true;
        let (mut t, mut p) = started_tracker(vec![lunacy, fb, seven]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=21 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(20, 1, "CS2_029", DeckKnownSource::Reveal, None);
        t.note_deck_known(21, 1, "CS2_029", DeckKnownSource::Reveal, None);
        t.cs.entity_cost.insert(20, 4);
        t.cs.entity_cost.insert(21, 4);
        assert!(
            t.dynamic_related_for("DMF_108", MatchSide::Me, None)
                .as_ref()
                .is_some_and(|r| r.cards.iter().any(|c| c.card_id == "CS2_032")),
            "pre-disconnect DMF_108 positive control must resolve CS2_032"
        );
        t.cs.history.deck_known.mine.shift_remove(&21);
        let stay_mine = if stolen_eid == 20 { 21 } else { 20 };
        let mut p_rec = PowerLogParser::new();
        feed_script(
            &mut t,
            &mut p_rec,
            &format!(
                "{R17_1_RECONNECT_HEAD}\
                 +4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
                 +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
                 +{stay_mine}\n:p=1\n:z=DECK\n\
                 +{stolen_eid}\n:p=2\n:z=HAND\n\
                 @1 STEP=MAIN_ACTION"
            ),
        );
        t.dynamic_related_for("DMF_108", MatchSide::Me, None)
    };

    assert_eq!(
        (
            run_deck_spells_disconnect(20),
            run_deck_spells_disconnect(21)
        ),
        (None, None),
        "R17.6-01: DMF_108 DeckSpells must return None symmetrically after disconnect steal + reconnect"
    );
}

/// R17.6-02 [P1]: `DeckKnownEntry::observed_old_god_reduction` eliminates the 1-bit leak where
/// deleting `old_god_cost_reads` on hidden exit caused a known Old God deck row to show 10 mana in
/// World A vs 8 mana in World B after Whispers of the Old Gods (`BE_EVENT_108`).
#[test]
fn r17_6_02_old_god_known_deck_row_whispers_cost_symmetry() {
    use hm_contract::types::DeckKnownSource;

    let make_cards = || {
        let mut whispers = spell("BE_EVENT_108", 132_536, 4, None, &[]);
        whispers.collectible = true;
        let mut yogg = minion("BE_009", 132_547, 10, 7, 5, &[], &[]);
        yogg.collectible = true;
        let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        frost.collectible = true;
        let mut jail377 = minion("JAIL_377", 120_377, 3, 2, 3, &[], &["BATTLECRY"]);
        jail377.collectible = true;
        let mut jail327 = minion("JAIL_327", 120_327, 3, 2, 3, &[], &["BATTLECRY"]);
        jail327.collectible = true;
        let mut ww430 = minion("WW_430", 101_430, 5, 5, 5, &[], &[]);
        ww430.collectible = true;
        vec![whispers, yogg, frost, jail377, jail327, ww430]
    };

    // Part A: Opponent side — known Old God 81 (observed_cost=10) vs unknown 82 dark-drawn, then opp plays BE_EVENT_108.
    let run_opp = |drawn_eid: i64| {
        let (mut t, mut p) = started_tracker(make_cards());
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0800000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=40 CardID=BE_EVENT_108",
                "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.feed_power_events(
            &[PowerEvent::DeckEdge {
                entity_id: 81,
                controller: 2,
                card_id: "BE_009".into(),
                edge: hm_contract::types::DeckPositionNamed::Bottom,
                observed_cost: Some(10),
                dredged: false,
            }],
            false,
            true,
        );
        assert_eq!(
            t.opp_vm()
                .deck_known
                .iter()
                .find(|k| k.entity_id == Some(81))
                .map(|k| k.cost),
            Some(10),
            "pre-whispers positive control: 81 shows 10 mana"
        );
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={drawn_eid} tag=ZONE value=HAND"
                ),
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        feed_script(
            &mut t,
            &mut p,
            ">PLAY 40 0\n\
             @40 z=PLAY\n\
             >POWER 40 0\n\
             @81 COST=8\n\
             .\n\
             .\n\
             @1 STEP=MAIN_ACTION",
        );
        t.opp_vm()
            .deck_known
            .into_iter()
            .find(|k| k.entity_id == Some(81))
            .map(|k| k.cost)
    };

    assert_eq!(
        (run_opp(81), run_opp(82)),
        (Some(8), Some(8)),
        "R17.6-02 (Opp): known Old God deck row must display 8 mana symmetrically in World A vs World B"
    );

    // Part B: My side — known Old God 20 (observed_cost=10) vs unknown 21 hidden-stolen me -> opp, then I play BE_EVENT_108.
    let run_mine = |stolen_eid: i64| {
        let (mut t, mut p) = started_tracker(make_cards());
        let code = encode_deckstring(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(132_547, 1), (662, 1)],
            sideboards: vec![],
        })
        .expect("deckstring");
        t.set_active_deck(&code).expect("set_active_deck");
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0800000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=40 CardID=BE_EVENT_108",
                "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=21 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(20, 1, "BE_009", DeckKnownSource::Reveal, None);
        t.feed_power_events(
            &[PowerEvent::DeckEdge {
                entity_id: 20,
                controller: 1,
                card_id: "BE_009".into(),
                edge: hm_contract::types::DeckPositionNamed::Bottom,
                observed_cost: Some(10),
                dredged: false,
            }],
            false,
            true,
        );
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:00.5000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={stolen_eid} tag=CONTROLLER value=2"
                ),
                "D 12:00:00.5500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        let cost_line = if stolen_eid == 20 { "" } else { "@20 COST=8\n" };
        feed_script(
            &mut t,
            &mut p,
            &format!(
                ">PLAY 40 0\n\
                 @40 z=PLAY\n\
                 >POWER 40 0\n\
                 {cost_line}.\n\
                 .\n\
                 @1 STEP=MAIN_ACTION"
            ),
        );
        let vm = t.deck_vm().expect("deck_vm");
        let bottom_cost = vm
            .bottom_known
            .iter()
            .find(|k| k.entity_id == Some(20))
            .map(|k| k.cost);
        let live_cost = t
            .deck_live_costs()
            .into_iter()
            .find(|c| c.card_id == "BE_009")
            .map(|c| c.cost);
        let jail377_cost = t
            .highlight_related("JAIL_377", MatchSide::Me, None)
            .and_then(|vm| {
                vm.cards
                    .into_iter()
                    .find(|c| c.card_id == "BE_009")
                    .map(|c| c.cost)
            });
        let jail327_cards = t.dynamic_related_for("JAIL_327", MatchSide::Me, None);
        let me_ctx = CardQueryContext {
            side: MatchSide::Me,
            entity_id: None,
            match_started_at: t.match_started_at().unwrap(),
        };
        let ww430_ctx = format!("{:?}", t.card_related_context("WW_430", Some(&me_ctx)));
        (
            bottom_cost,
            live_cost,
            jail377_cost,
            jail327_cards,
            ww430_ctx,
        )
    };

    let mine_a = run_mine(20);
    let mine_b = run_mine(21);
    assert_eq!(
        (mine_a.0, mine_a.1, mine_a.2),
        (Some(8), Some(8), Some(8)),
        "R17.6-02 / R17.7-03 (Me): known Old God bottom_known, deck_live_costs & JAIL_377 must stay 8 mana"
    );
    assert_eq!(
        mine_a, mine_b,
        "R17.6-02 / R17.7-03 (Me): bottom_known, deck_live_costs, JAIL_377, JAIL_327 & WW_430 must match 100% in World A vs World B"
    );
}

/// R17.6-03 [P0]: Reconnecting across cross-deck hidden steals:
/// - (a) `opp -> me` (`DECK -> DECK`, both live-stolen and disconnect-period) must NOT scan
///   `opp_deck_origin` into my `created_cards` or settle opp's deck;
/// - (b) disconnect-period `me -> opp` (`DECK -> DECK`) must NOT leak `my_deck_origin` or create
///   asymmetric `pending_deck_exit` / `model_tainted` in World A vs World B.
#[test]
fn r17_6_03_reconnect_opp_to_me_and_disconnect_me_to_opp_cross_deck_symmetry() {
    use hm_contract::types::DeckKnownSource;

    let make_cards = || {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        frost.collectible = true;
        vec![fb, frost]
    };
    let deck_code = encode_deckstring(&DeckDefinition {
        format: 2,
        heroes: vec![637],
        cards: vec![(315, 1), (662, 1)],
        sideboards: vec![],
    })
    .expect("deckstring");

    for live_before_disconnect in [true, false] {
        let run_opp_to_me = |stolen_eid: i64| {
            let (mut t, mut p) = started_tracker(make_cards());
            t.set_active_deck(&deck_code).expect("set_active_deck");
            t.import_opponent_deck(&deck_code).expect("import_opp");
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                    "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                    "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                    "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                    "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            t.note_deck_known(81, 2, "CS2_029", DeckKnownSource::Reveal, None);
            t.cs.history.opp_deck_origin.insert(81, "CS2_029".into());
            if live_before_disconnect {
                feed_raw(
                    &mut t,
                    &mut p,
                    &[
                        &format!(
                            "D 12:00:00.5000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={stolen_eid} tag=CONTROLLER value=1"
                        ),
                        "D 12:00:00.5500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                    ],
                );
            }
            let stay_opp = if stolen_eid == 81 { 82 } else { 81 };
            let mut p_rec = PowerLogParser::new();
            feed_script(
                &mut t,
                &mut p_rec,
                &format!(
                    "{R17_1_RECONNECT_HEAD}\
                     +4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
                     +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
                     +20\n:p=1\n:z=DECK\n\
                     +{stolen_eid}\n:p=1\n:z=DECK\n\
                     +{stay_opp}\n:p=2\n:z=DECK\n\
                     @1 STEP=MAIN_ACTION"
                ),
            );
            t
        };

        let ta = run_opp_to_me(81);
        let tb = run_opp_to_me(82);
        let dvm_a = ta.deck_vm().expect("deck_vm A");
        let dvm_b = tb.deck_vm().expect("deck_vm B");
        assert!(
            dvm_a
                .created_cards
                .iter()
                .all(|c| c.card_id != "CS2_029"),
            "R17.6-03 (opp->me live={live_before_disconnect}): MUST NOT leak opp_deck_origin CS2_029 into my created_cards: {:?}",
            dvm_a.created_cards
        );
        assert_eq!(
            format!("{dvm_a:?}"),
            format!("{dvm_b:?}"),
            "R17.6-03 (opp->me live={live_before_disconnect}): my deck_vm must match in World A vs B"
        );
        assert_eq!(
            format!("{:?}", ta.opp_vm()),
            format!("{:?}", tb.opp_vm()),
            "R17.6-03 (opp->me live={live_before_disconnect}): opp_vm must match in World A vs B"
        );
        assert!(
            ta.cs
                .history
                .deck_known
                .opp
                .get(&81)
                .is_some_and(|e| e.hidden_left_deck),
            "R17.6-03 (opp->me live={live_before_disconnect}): deck_known.opp[81] must mark hidden_left_deck=true"
        );
    }

    let run_disconnect_me_to_opp = |stolen_eid: i64| {
        let (mut t, mut p) = started_tracker(make_cards());
        t.set_active_deck(&deck_code).expect("set_active_deck");
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=21 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=80 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(20, 1, "CS2_029", DeckKnownSource::Reveal, None);
        t.cs.my_deck_origin.insert(20, "CS2_029".into());
        let stay_mine = if stolen_eid == 20 { 21 } else { 20 };
        let mut p_rec = PowerLogParser::new();
        feed_script(
            &mut t,
            &mut p_rec,
            &format!(
                "{R17_1_RECONNECT_HEAD}\
                 +4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
                 +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
                 +{stay_mine}\n:p=1\n:z=DECK\n\
                 +80\n:p=2\n:z=DECK\n\
                 +{stolen_eid}\n:p=2\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION"
            ),
        );
        t
    };

    let ma = run_disconnect_me_to_opp(20);
    let mb = run_disconnect_me_to_opp(21);
    assert!(ma.opp_vm().deck_known.is_empty() && mb.opp_vm().deck_known.is_empty());
    assert_eq!(
        format!("{:?}", ma.deck_vm()),
        format!("{:?}", mb.deck_vm()),
        "R17.6-03 (disconnect me->opp DECK): my deck_vm() & model_tainted must be 100% identical in World A vs B"
    );
    assert!(
        !ma.cs.pending_deck_exit.contains_key(&20) && !mb.cs.pending_deck_exit.contains_key(&21),
        "R17.6-03: disconnect-period DECK->DECK reconnect must NOT create asymmetric pending_deck_exit"
    );
}

/// R17.6-04 [P0/P1]: Dual-side `PendingDeckExit { mine, opp }` keeps all three single-direction
/// `me -> opp` steal follow-up scenarios 100% symmetric (World A: stolen my card `20` vs World B:
/// opponent's own card `81`):
/// 1) Opponent dark draw; 2) Opponent Tradeable/Finley `HAND -> DECK` shuffle back;
/// 3) Disconnect-period opp dark draw + reconnect + hidden hand transform.
#[test]
fn r17_6_04_dual_side_pending_deck_exit_steal_draw_trade_reconnect_symmetry() {
    let setup = || {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        frost.collectible = true;
        let (mut t, mut p) = started_tracker(vec![fb, frost]);
        let code = encode_deckstring(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(315, 1), (662, 1)],
            sideboards: vec![],
        })
        .expect("deckstring");
        t.set_active_deck(&code).expect("set_active_deck");
        t.import_opponent_deck(&code).expect("import_opp");
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.0950000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=21 CardID=",
                "D 12:00:00.0950000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0950000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                "D 12:00:00.5000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=20 tag=CONTROLLER value=2",
                "D 12:00:00.5500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        (t, p)
    };

    let run_draw_and_trade = |drawn_eid: i64| {
        let (mut t, mut p) = setup();
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={drawn_eid} tag=ZONE value=HAND"
                ),
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        let after_draw_opp_pending = t.cs.pending_deck_exit.values().any(|p| p.opp);
        let after_draw_my_pending = t.cs.pending_deck_exit.values().any(|p| p.mine);
        let after_draw_reliable = t.opp_vm().deck_model_reliable;
        let after_draw_tainted = t.deck_vm().expect("dvm").model_tainted;
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:02.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={drawn_eid} tag=ZONE value=DECK"
                ),
                "D 12:00:02.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        let after_trade_opp_pending = t.cs.pending_deck_exit.values().any(|p| p.opp);
        let after_trade_my_pending = t.cs.pending_deck_exit.values().any(|p| p.mine);
        let after_trade_tainted = t.deck_vm().expect("dvm").model_tainted;
        (
            (
                after_draw_opp_pending,
                after_draw_my_pending,
                after_draw_reliable,
                after_draw_tainted,
            ),
            (
                after_trade_opp_pending,
                after_trade_my_pending,
                after_trade_tainted,
            ),
            t,
        )
    };

    let (draw_a, trade_a, mut ta) = run_draw_and_trade(20);
    let (draw_b, trade_b, _) = run_draw_and_trade(81);
    assert_eq!(
        draw_a,
        (true, true, false, Some(true)),
        "R17.6-04 (World A draw 20): both opp & mine pending bits must be set"
    );
    assert_eq!(
        draw_a, draw_b,
        "R17.6-04 (Scenario 1 draw): World A vs World B must be 100% symmetric"
    );
    assert_eq!(
        trade_a,
        (false, true, Some(true)),
        "R17.6-04 (World A trade 20 back to opp deck): clears opp bit while preserving mine bit"
    );
    assert_eq!(
        trade_a, trade_b,
        "R17.6-04 (Scenario 2 trade): World A vs World B must be 100% symmetric"
    );
    ta.feed_power_events(
        &[PowerEvent::Reveal {
            deck_observation: Default::default(),
            entity_id: 20,
            card_id: "CS2_029".into(),
            controller: 2,
            zone: "HAND".into(),
            premium: 0,
            creator_dbf_id: None,
            creator_card_id: None,
            identity_changed: None,
        }],
        false,
        true,
    );
    assert!(
        !ta.cs.pending_deck_exit.contains_key(&20),
        "R17.6-04: public reveal of 20 settles mine bit and removes entry"
    );

    let run_disconnect_draw_xform = |drawn_eid: i64| {
        let (mut t, _) = setup();
        let opp_deck_eids: Vec<i64> = [20, 81, 82]
            .into_iter()
            .filter(|&id| id != drawn_eid)
            .collect();
        let mut p_rec = PowerLogParser::new();
        feed_script(
            &mut t,
            &mut p_rec,
            &format!(
                "{R17_1_RECONNECT_HEAD}\
                 +4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
                 +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
                 +21\n:p=1\n:z=DECK\n\
                 +{}\n:p=2\n:z=DECK\n\
                 +{}\n:p=2\n:z=DECK\n\
                 +{drawn_eid}\n:p=2\n:z=HAND\n\
                 @1 STEP=MAIN_ACTION",
                opp_deck_eids[0], opp_deck_eids[1]
            ),
        );
        let pre_xform = (
            t.cs.pending_deck_exit.values().any(|p| p.opp),
            t.cs.pending_deck_exit.values().any(|p| p.mine),
        );
        t.feed_power_events(
            &[PowerEvent::Reveal {
                deck_observation: Default::default(),
                entity_id: drawn_eid,
                card_id: String::new(),
                controller: 2,
                zone: "HAND".into(),
                premium: 0,
                creator_dbf_id: None,
                creator_card_id: None,
                identity_changed: Some(true),
            }],
            false,
            true,
        );
        (
            pre_xform,
            (t.cs.deck_model_tainted.mine, t.cs.deck_model_tainted.opp),
        )
    };

    let (px_a, tx_a) = run_disconnect_draw_xform(20);
    let (px_b, tx_b) = run_disconnect_draw_xform(81);
    assert_eq!((px_a, px_b), ((true, true), (true, true)));
    assert_eq!(
        (tx_a, tx_b),
        ((true, true), (true, true)),
        "R17.6-04 (Scenario 3 disconnect draw + reconnect + hidden transform): 100% symmetric"
    );
}

/// R17.6-05 [P1]: When a hidden-stolen my card in opponent's deck is hit by opponent's hidden
/// `DeckTransformTarget` (e.g., `TSC_657`), `deck_model_tainted.mine` is symmetrically tainted
/// across World A vs World B, and `my_deck_transformed` prevents the transformed face from
/// mis-debiting a different card from my remaining deck when opponent later plays it!
#[test]
fn r17_6_05_stolen_my_card_hit_by_opp_tsc657_does_not_misdebit_my_deck() {
    let seq1 = std::num::NonZeroI64::new(1).expect("nz");

    let run_world = |hit_my_stolen: bool| {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut thalnos = minion("EX1_012", 749, 2, 1, 1, &[], &[]);
        thalnos.collectible = true;
        let mut fires = spell("TSC_657", 72_657, 2, Some("FIRE"), &[]);
        fires.collectible = true;
        let (mut t, mut p) = started_tracker(vec![fb, thalnos, fires]);
        let code = encode_deckstring(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(315, 1), (749, 1)],
            sideboards: vec![],
        })
        .expect("deckstring");
        t.set_active_deck(&code).expect("set_active_deck");
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=21 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                "D 12:00:00.5000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=20 tag=CONTROLLER value=2",
                "D 12:00:00.5500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        let target_eid = if hit_my_stolen { 20 } else { 81 };
        t.feed_power_events(
            &[PowerEvent::DeckTransformTarget {
                entity_id: target_eid,
                controller: 2,
                source: 60,
                source_card_id: "TSC_657".into(),
                play_seq: seq1,
                face_revealed: false,
            }],
            false,
            true,
        );
        t
    };

    let mut ta = run_world(true);
    let tb = run_world(false);
    assert_eq!(
        (ta.cs.deck_model_tainted.mine, ta.cs.deck_model_tainted.opp),
        (true, true),
        "R17.6-05 (World A): TSC_657 hitting stolen 20 must taint both sides"
    );
    assert_eq!(
        (tb.cs.deck_model_tainted.mine, tb.cs.deck_model_tainted.opp),
        (true, true),
        "R17.6-05 (World B): TSC_657 while pending mine exit exists must symmetrically taint both sides"
    );
    assert!(ta.cs.my_deck_transformed.contains(&20));

    ta.feed_power_events(
        &[PowerEvent::Reveal {
            deck_observation: Default::default(),
            entity_id: 20,
            card_id: "EX1_012".into(),
            controller: 2,
            zone: "HAND".into(),
            premium: 0,
            creator_dbf_id: None,
            creator_card_id: None,
            identity_changed: None,
        }],
        false,
        true,
    );
    assert_eq!(
        ta.deck.get(749).map(|e| e.remaining),
        Some(1),
        "R17.6-05: playing transformed stolen card 20 as EX1_012 MUST NOT mis-debit my remaining EX1_012"
    );
}

/// R17.6-06 [P2]: `DeckKnownEntry::post_transform` & guarded `returning_to_same_deck` origin write
/// prevent a hidden-transformed opponent card revealed in-deck (joust) or shuffled back `HAND -> DECK`
/// with a revealed face from polluting `opp_fabled_guesses` or `opp_arena_legendary_buckets`.
#[test]
fn r17_6_06_post_transform_joust_reveal_and_revealed_shuffle_no_fabled_or_arena_pollution() {
    use hm_contract::types::DeckKnownSource;
    use hm_core::tracker::ArenaLegendaryBucketSpec;
    use std::sync::Arc;

    let seq1 = std::num::NonZeroI64::new(1).expect("nz");
    let mut f0 = minion("TIME_619", 118_619, 4, 4, 4, &[], &[]);
    f0.collectible = true;
    let mut f1 = spell("TIME_619t", 118_620, 2, None, &[]);
    f1.collectible = false;
    let mut leg = minion("LEG_FACE", 99_941, 6, 6, 6, &[], &[]);
    leg.rarity = Some("LEGENDARY".into());
    leg.collectible = true;
    let mut pkg = spell("PKG_A", 99_942, 2, None, &[]);
    pkg.collectible = true;
    let mut fires = spell("TSC_657", 72_657, 2, Some("FIRE"), &[]);
    fires.collectible = true;

    let (mut t, mut p) = started_tracker(vec![f0, f1, leg, pkg, fires]);
    t.cs.meta.game_type = Some("GT_UNDERGROUND_ARENA".into());
    t.set_arena_legendary_buckets(
        Arc::new(vec![]),
        Arc::new(vec![ArenaLegendaryBucketSpec {
            legendary_card_id: "LEG_FACE".into(),
            package_card_ids: vec!["PKG_A".into()],
            player_class: "PRIEST".into(),
            offered: 120,
        }]),
    );
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=84 CardID=",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=85 CardID=",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=86 CardID=",
            "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1300000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=87 CardID=",
            "D 12:00:00.1300000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1300000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            // R17.7-09: extra unknown deck slots 88, 89, 90 ensure unknown_slots > 0 throughout Case A, Case B & positive controls.
            "D 12:00:00.1400000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=88 CardID=",
            "D 12:00:00.1400000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1400000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1500000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=89 CardID=",
            "D 12:00:00.1500000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1500000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1600000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=90 CardID=",
            "D 12:00:00.1600000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1600000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    t.feed_power_events(
        &[84, 85, 86, 87]
            .into_iter()
            .map(|eid| PowerEvent::DeckTransformTarget {
                entity_id: eid,
                controller: 2,
                source: 60,
                source_card_id: "TSC_657".into(),
                play_seq: seq1,
                face_revealed: false,
            })
            .collect::<Vec<_>>(),
        false,
        true,
    );

    // Case A: Joust / in-deck reveal of transformed 84 (TIME_619) & 85 (LEG_FACE).
    t.feed_power_events(
        &[
            PowerEvent::Reveal {
                deck_observation: Default::default(),
                entity_id: 84,
                card_id: "TIME_619".into(),
                controller: 2,
                zone: "DECK".into(),
                premium: 0,
                creator_dbf_id: None,
                creator_card_id: None,
                identity_changed: None,
            },
            PowerEvent::Reveal {
                deck_observation: Default::default(),
                entity_id: 85,
                card_id: "LEG_FACE".into(),
                controller: 2,
                zone: "DECK".into(),
                premium: 0,
                creator_dbf_id: None,
                creator_card_id: None,
                identity_changed: None,
            },
        ],
        false,
        true,
    );
    assert!(
        t.cs.history
            .deck_known
            .opp
            .get(&84)
            .is_some_and(|e| e.post_transform)
            && t.cs
                .history
                .deck_known
                .opp
                .get(&85)
                .is_some_and(|e| e.post_transform),
        "R17.6-06: joust-revealed post-transform entries must carry post_transform=true"
    );
    assert!(
        t.opp_vm().guess.is_none(),
        "R17.6-06: joust-revealed transformed TIME_619 must NOT trigger Fabled guesses: {:?}",
        t.opp_vm().guess
    );
    assert!(
        t.opp_vm().arena_legendary_buckets.is_none(),
        "R17.6-06: joust-revealed transformed LEG_FACE must NOT trigger Arena buckets: {:?}",
        t.opp_vm().arena_legendary_buckets
    );

    // Case B: Hidden draw 86 & 87 into opp HAND, then revealed HAND -> DECK shuffle back (returning_to_same_deck).
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=86 tag=ZONE value=HAND",
            "D 12:00:01.0100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=87 tag=ZONE value=HAND",
            "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            "D 12:00:02.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=86 CardID=TIME_619",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:02.0100000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=87 CardID=LEG_FACE",
            "D 12:00:02.0100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:02.0100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:02.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    assert_ne!(
        t.cs.history.opp_deck_origin.get(&86).map(String::as_str),
        Some("TIME_619"),
        "R17.6-06: revealed HAND->DECK shuffle of transformed 86 must NOT write TIME_619 into opp_deck_origin"
    );
    assert_ne!(
        t.cs.history.opp_deck_origin.get(&87).map(String::as_str),
        Some("LEG_FACE"),
        "R17.6-06: revealed HAND->DECK shuffle of transformed 87 must NOT write LEG_FACE into opp_deck_origin"
    );
    assert!(
        t.opp_vm().guess.is_none(),
        "R17.6-06: revealed shuffle of transformed TIME_619 must NOT trigger Fabled guesses: {:?}",
        t.opp_vm().guess
    );
    assert!(
        t.opp_vm().arena_legendary_buckets.is_none(),
        "R17.6-06: revealed shuffle of transformed LEG_FACE must NOT trigger Arena buckets: {:?}",
        t.opp_vm().arena_legendary_buckets
    );

    // Positive controls (R17.7-09): untransformed original 88 (TIME_619) & 89 (LEG_FACE) revealed in opp deck
    // still trigger BOTH Fabled guesses AND Arena legendary buckets (with entity 90 keeping unknown_slots > 0)!
    t.note_deck_known(88, 2, "TIME_619", DeckKnownSource::Reveal, None);
    assert!(
        t.opp_vm()
            .guess
            .as_ref()
            .is_some_and(|g| g.iter().any(|c| c.card_id == "TIME_619t")),
        "positive control: real untransformed TIME_619 still triggers Fabled guess TIME_619t"
    );
    t.note_deck_known(89, 2, "LEG_FACE", DeckKnownSource::Reveal, None);
    assert!(
        t.opp_vm()
            .arena_legendary_buckets
            .as_ref()
            .is_some_and(|buckets| buckets.iter().any(|b| b.legendary_card_id == "LEG_FACE")),
        "R17.7-09 positive control: real untransformed LEG_FACE with unknown_slots > 0 MUST infer Arena bucket: {:?}",
        t.opp_vm().arena_legendary_buckets
    );
}

/// R17.7-01 [P1]: Reconnect gap (`forget_deck_order_after_gap`) increments BOTH `my_hidden_non_top_exits`
/// and `opp_hidden_non_top_exits`, AND `reconcile_replayed_deck` (`keep_hidden_opp_any`) clears
/// `entity_cost` / `entity_alternate_cost` / `old_god_cost_reads` even for disconnect-period `DECK -> DECK` steals.
#[test]
fn r17_7_01_gap_increments_both_hidden_exits_and_hidden_opp_deck_clears_cost() {
    use hm_contract::types::DeckKnownSource;

    let run_world = |stolen_eid: i64| {
        let mut ww430 = minion("WW_430", 101_430, 5, 5, 5, &[], &[]);
        ww430.collectible = true;
        let mut lunacy = spell("DMF_108", 61_587, 2, Some("ARCANE"), &[]);
        lunacy.collectible = true;
        let mut kthir = minion("TTN_741", 97_741, 4, 4, 4, &[], &[]);
        kthir.collectible = true;
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut fs = spell("CS2_032", 1004, 7, Some("FIRE"), &[]);
        fs.collectible = true;
        let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        frost.collectible = true;
        let (mut t, mut p) = started_tracker(vec![ww430, lunacy, kthir, fb, fs, frost]);
        feed_script(
            &mut t,
            &mut p,
            "+21\n:p=1\n:z=DECK\n\
             +50 CS2_024\n:p=1\n:t=S\n:z=PLAY\n\
             +81\n:p=2\n:z=DECK\n\
             +82\n:p=2\n:z=DECK\n\
             @1 STEP=BEGIN_MULLIGAN\n\
             @1 STEP=MAIN_ACTION\n\
             >POWER 50 0\n\
             +90 CS2_029\n:p=1\n:t=S\n:z=DECK\n:COST=4\n:CREATOR=50\n\
             .\n\
             @90 COST=4\n\
             @1 STEP=MAIN_ACTION",
        );
        // Seed pre-gap known spells so DMF_108 (both sides) and WW_430 have positive controls before disconnect.
        t.note_deck_known(21, 1, "CS2_029", DeckKnownSource::Reveal, None);
        t.note_deck_known(81, 2, "CS2_029", DeckKnownSource::Reveal, None);
        t.note_deck_known(82, 2, "CS2_029", DeckKnownSource::Reveal, None);
        t.cs.entity_cost.insert(90, 4);
        t.cs.entity_cost.insert(21, 4);
        t.cs.entity_cost.insert(81, 4);
        t.cs.entity_cost.insert(82, 4);
        if let Some(entry) = t.cs.history.deck_known.mine.get_mut(&90) {
            entry.observed_cost = None;
        }
        let me_ctx = CardQueryContext {
            side: MatchSide::Me,
            entity_id: None,
            match_started_at: t.match_started_at().unwrap(),
        };
        assert!(
            t.card_related_context("WW_430", Some(&me_ctx))
                .highlight
                .as_ref()
                .is_some_and(|h| h.targets.iter().any(|k| k.entity_id == Some(90))),
            "pre-gap WW_430 positive control must highlight noninitial entity 90 via entity_cost fallback"
        );
        assert!(
            t.dynamic_related_for("DMF_108", MatchSide::Me, None)
                .as_ref()
                .is_some_and(|vm| vm.cards.iter().any(|c| c.card_id == "CS2_032")),
            "pre-gap DMF_108 positive control must resolve CS2_032"
        );
        assert!(
            t.dynamic_related_for("DMF_108", MatchSide::Opp, None)
                .as_ref()
                .is_some_and(|vm| vm.cards.iter().any(|c| c.card_id == "CS2_032")),
            "pre-gap Opp DMF_108 positive control must resolve CS2_032"
        );
        t.cs.history.deck_known.mine.shift_remove(&21);
        t.cs.history.deck_known.opp.shift_remove(&82);

        // Disconnect-period DECK -> DECK steal (me -> opp): stolen_eid is now anonymously in opp DECK!
        let stay_mine = if stolen_eid == 90 { 21 } else { 90 };
        let mut p_rec = PowerLogParser::new();
        feed_script(
            &mut t,
            &mut p_rec,
            &format!(
                "{R17_1_RECONNECT_HEAD}\
                 +4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
                 +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
                 +{stay_mine}\n:p=1\n:z=DECK\n\
                 +81\n:p=2\n:z=DECK\n\
                 +82\n:p=2\n:z=DECK\n\
                 +{stolen_eid}\n:p=2\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION"
            ),
        );
        assert!(
            !t.cs.entity_cost.contains_key(&stolen_eid),
            "R17.7-01: keep_hidden_opp_any must clear entity_cost for hidden opp DECK entity {stolen_eid}"
        );
        let me_ctx_after = CardQueryContext {
            side: MatchSide::Me,
            entity_id: None,
            match_started_at: t.match_started_at().unwrap(),
        };
        let dmf_me = t.dynamic_related_for("DMF_108", MatchSide::Me, None);
        let dmf_opp = t.dynamic_related_for("DMF_108", MatchSide::Opp, None);
        assert!(
            dmf_me.is_none() && dmf_opp.is_none(),
            "R17.7-01: forget_deck_order_after_gap must invalidate BOTH Me & Opp pre-gap public guarantees: me={dmf_me:?}, opp={dmf_opp:?}"
        );
        (
            format!(
                "{:?}",
                t.card_related_context("WW_430", Some(&me_ctx_after))
            ),
            dmf_me,
            dmf_opp,
            t.dynamic_related_for("TTN_741", MatchSide::Me, None),
        )
    };

    let world_a = run_world(90);
    let world_b = run_world(21);
    assert_eq!(
        world_a, world_b,
        "R17.7-01: disconnect DECK->DECK steal + reconnect must keep WW_430, DMF_108 (Me & Opp) & TTN_741 100% identical"
    );
}

/// R17.7-02 & R17.7-03 [P1]:
/// - Part A: Opp publicly visible Old God in deck refreshed inside `BE_EVENT_108` is NOT double-discounted (stays 8, not 6);
/// - Part B: My round-trip stolen Old God (`me -> opp -> me` with `hidden_left_deck == true`) refreshed inside `BE_EVENT_108`
///   is NOT double-discounted (stays 8, not 6) across deck rows & `JAIL_377`;
/// - Part C: Opp concealed/anonymous Old God in deck vs secretly drawn into opp hand (with stale pre-block `observed_cost=8`)
///   does NOT falsely bump `observed_old_god_reduction`, displaying 6 mana symmetrically in World A vs World B;
/// - Part D: `WW_430` (`NoninitialAboveOne`), `JAIL_327` (`maxCost: 2`) & `JAIL_377` (`maxCost: 2`) use `deck_known_observed_cost`
///   when a noninitial Old God crosses from 3 mana to 1 mana after `BE_EVENT_108` (World A stolen vs World B un-stolen).
#[test]
fn r17_7_02_03_whispers_opp_visible_my_roundtrip_and_highlights_symmetry() {
    use hm_contract::types::DeckKnownSource;

    let make_cards = |yogg_cost: i64| {
        let mut whispers = spell("BE_EVENT_108", 132_536, 4, None, &[]);
        whispers.collectible = true;
        let mut yogg = minion("BE_009", 132_547, yogg_cost, 7, 5, &[], &[]);
        yogg.collectible = true;
        let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        frost.collectible = true;
        let mut jail377 = minion("JAIL_377", 120_377, 3, 2, 3, &[], &["BATTLECRY"]);
        jail377.collectible = true;
        let mut jail327 = minion("JAIL_327", 120_327, 3, 2, 3, &[], &["BATTLECRY"]);
        jail327.collectible = true;
        let mut ww430 = minion("WW_430", 101_430, 5, 5, 5, &[], &[]);
        ww430.collectible = true;
        vec![whispers, yogg, frost, jail377, jail327, ww430]
    };

    // Part A: Opp publicly visible Old God (non-empty card_id) refreshed in BE_EVENT_108 must stay 8, not 6!
    {
        let (mut t, mut p) = started_tracker(make_cards(10));
        feed_script(
            &mut t,
            &mut p,
            "+40 BE_EVENT_108\n:p=2\n:t=S\n:z=HAND\n\
             +80 BE_009\n:p=2\n:t=M\n:z=DECK\n:COST=10\n:REVEALED=1\n\
             @1 STEP=MAIN_ACTION\n\
             >PLAY 40 0\n\
             @40 z=PLAY\n\
             >POWER 40 0\n\
             @80 COST=8\n\
             .\n\
             .\n\
             @1 STEP=MAIN_ACTION",
        );
        let opp_row_cost = t
            .opp_vm()
            .deck_known
            .into_iter()
            .find(|k| k.entity_id == Some(80))
            .map(|k| k.cost);
        let jail377_cost = t
            .highlight_related("JAIL_377", MatchSide::Opp, None)
            .and_then(|vm| {
                vm.cards
                    .into_iter()
                    .find(|c| c.card_id == "BE_009")
                    .map(|c| c.cost)
            });
        assert_eq!(
            (opp_row_cost, jail377_cost),
            (Some(8), Some(8)),
            "R17.7-02/03 (Part A): opp publicly visible Old God must show 8 mana (not double-discounted to 6)"
        );
    }

    // Part B: My round-trip stolen Old God (`me -> opp`, then back `opp -> me` with `hidden_left_deck == true`)
    // refreshed inside BE_EVENT_108 must show 8 mana symmetrically in World A vs World B (never double-discounted to 6)!
    {
        let run_roundtrip = |stolen_eid: i64| {
            let (mut t, mut p) = started_tracker(make_cards(10));
            let code = encode_deckstring(&DeckDefinition {
                format: 2,
                heroes: vec![637],
                cards: vec![(132_547, 1), (662, 1)],
                sideboards: vec![],
            })
            .expect("deckstring");
            t.set_active_deck(&code).expect("set_active_deck");
            feed_script(
                &mut t,
                &mut p,
                "+40 BE_EVENT_108\n:p=1\n:t=S\n:z=HAND\n\
                 +20\n:p=1\n:z=DECK\n\
                 +21\n:p=1\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION",
            );
            t.note_deck_known(20, 1, "BE_009", DeckKnownSource::Reveal, None);
            t.feed_power_events(
                &[PowerEvent::DeckEdge {
                    entity_id: 20,
                    controller: 1,
                    card_id: "BE_009".into(),
                    edge: hm_contract::types::DeckPositionNamed::Bottom,
                    observed_cost: Some(10),
                    dredged: false,
                }],
                false,
                true,
            );
            // Steal stolen_eid me -> opp, then reconnect with stolen_eid back in my DECK (preserving hidden_left_deck=true via R17.7-04).
            feed_raw(
                &mut t,
                &mut p,
                &[
                    &format!(
                        "D 12:00:00.5000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={stolen_eid} tag=CONTROLLER value=2"
                    ),
                    "D 12:00:00.5500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            let mut p_rec = PowerLogParser::new();
            feed_script(
                &mut t,
                &mut p_rec,
                &format!(
                    "{R17_1_RECONNECT_HEAD}\
                     +4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
                     +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
                     +40 BE_EVENT_108\n:p=1\n:t=S\n:z=HAND\n\
                     +20\n:p=1\n:z=DECK\n\
                     +21\n:p=1\n:z=DECK\n\
                     @1 STEP=MAIN_ACTION\n\
                     >PLAY 40 0\n\
                     @40 z=PLAY\n\
                     >POWER 40 0\n\
                     @20 COST=8\n\
                     .\n\
                     .\n\
                     @1 STEP=MAIN_ACTION"
                ),
            );
            if stolen_eid == 20 {
                assert!(
                    t.cs.history
                        .deck_known
                        .mine
                        .get(&20)
                        .is_some_and(|e| e.hidden_left_deck),
                    "precondition: entity 20 kept hidden_left_deck=true across reconnect"
                );
            }
            let live_cost = t
                .deck_live_costs()
                .into_iter()
                .find(|c| c.card_id == "BE_009")
                .map(|c| c.cost);
            let jail377_cost = t
                .highlight_related("JAIL_377", MatchSide::Me, None)
                .and_then(|vm| {
                    vm.cards
                        .into_iter()
                        .find(|c| c.card_id == "BE_009")
                        .map(|c| c.cost)
                });
            (live_cost, jail377_cost)
        };

        assert_eq!(
            (run_roundtrip(20), run_roundtrip(21)),
            ((Some(8), Some(8)), (Some(8), Some(8))),
            "R17.7-02/03 (Part B): round-trip stolen Old God with hidden_left_deck=true must NOT double-discount to 6"
        );
    }

    // Part C: Opp pre-block observed_cost=8 on concealed Old God (anonymous DECK vs hidden HAND) during BE_EVENT_108
    // must NOT falsely bump observed_old_god_reduction — both worlds display 6 mana symmetrically!
    {
        let run_opp_concealed = |drawn_eid: i64| {
            let (mut t, mut p) = started_tracker(make_cards(10));
            feed_script(
                &mut t,
                &mut p,
                "+40 BE_EVENT_108\n:p=2\n:t=S\n:z=HAND\n\
                 +81\n:p=2\n:z=DECK\n\
                 +82\n:p=2\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION",
            );
            t.feed_power_events(
                &[PowerEvent::DeckEdge {
                    entity_id: 81,
                    controller: 2,
                    card_id: "BE_009".into(),
                    edge: hm_contract::types::DeckPositionNamed::Bottom,
                    observed_cost: Some(8),
                    dredged: false,
                }],
                false,
                true,
            );
            feed_raw(
                &mut t,
                &mut p,
                &[
                    &format!(
                        "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={drawn_eid} tag=ZONE value=HAND"
                    ),
                    "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            // Inside BE_EVENT_108, @81 COST=6 arrives anonymously (in DECK for World B, in HAND for World A).
            feed_script(
                &mut t,
                &mut p,
                ">PLAY 40 0\n\
                 @40 z=PLAY\n\
                 >POWER 40 0\n\
                 @81 COST=6\n\
                 .\n\
                 .\n\
                 @1 STEP=MAIN_ACTION",
            );
            let row_cost = t
                .opp_vm()
                .deck_known
                .into_iter()
                .find(|k| k.entity_id == Some(81))
                .map(|k| k.cost);
            let jail377_cost = t
                .highlight_related("JAIL_377", MatchSide::Opp, None)
                .and_then(|vm| {
                    vm.cards
                        .into_iter()
                        .find(|c| c.card_id == "BE_009")
                        .map(|c| c.cost)
                });
            (row_cost, jail377_cost)
        };

        assert_eq!(
            (run_opp_concealed(81), run_opp_concealed(82)),
            ((Some(6), Some(6)), (Some(6), Some(6))),
            "R17.7-02/03 (Part C): anonymous opp deck vs hidden hand Old God must show 6 mana symmetrically"
        );
    }

    // Part D: Noninitial Old God crossing cost 3 -> 1 after BE_EVENT_108 must cross JAIL_327 (<=2), JAIL_377 (<=2)
    // and WW_430 (>1) identically in World A (stolen, raw observed_cost=3) vs World B (not stolen, observed_cost=1)!
    {
        let run_threshold = |stolen_eid: i64| {
            let (mut t, mut p) = started_tracker(make_cards(3));
            feed_script(
                &mut t,
                &mut p,
                "+40 BE_EVENT_108\n:p=1\n:t=S\n:z=HAND\n\
                 +21\n:p=1\n:z=DECK\n\
                 +50 CS2_024\n:p=1\n:t=S\n:z=PLAY\n\
                 @1 STEP=BEGIN_MULLIGAN\n\
                 @1 STEP=MAIN_ACTION\n\
                 >POWER 50 0\n\
                 +60\n:p=1\n:z=DECK\n:CREATOR=50\n\
                 .\n\
                 @1 STEP=MAIN_ACTION",
            );
            t.note_deck_known(60, 1, "BE_009", DeckKnownSource::Reveal, None);
            t.feed_power_events(
                &[PowerEvent::DeckEdge {
                    entity_id: 60,
                    controller: 1,
                    card_id: "BE_009".into(),
                    edge: hm_contract::types::DeckPositionNamed::Bottom,
                    observed_cost: Some(3),
                    dredged: false,
                }],
                false,
                true,
            );
            let me_ctx = CardQueryContext {
                side: MatchSide::Me,
                entity_id: None,
                match_started_at: t.match_started_at().unwrap(),
            };
            assert!(
                t.card_related_context("WW_430", Some(&me_ctx))
                    .highlight
                    .as_ref()
                    .is_some_and(|h| h.targets.iter().any(|k| k.entity_id == Some(60))),
                "pre-whispers WW_430 positive control: cost-3 noninitial BE_009 is > 1"
            );
            feed_raw(
                &mut t,
                &mut p,
                &[
                    &format!(
                        "D 12:00:00.5000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={stolen_eid} tag=CONTROLLER value=2"
                    ),
                    "D 12:00:00.5500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            let cost_line = if stolen_eid == 60 { "" } else { "@60 COST=1\n" };
            feed_script(
                &mut t,
                &mut p,
                &format!(
                    ">PLAY 40 0\n\
                     @40 z=PLAY\n\
                     >POWER 40 0\n\
                     {cost_line}.\n\
                     .\n\
                     @1 STEP=MAIN_ACTION"
                ),
            );
            let ww430_hits_60 = t
                .card_related_context("WW_430", Some(&me_ctx))
                .highlight
                .as_ref()
                .is_some_and(|h| h.targets.iter().any(|k| k.entity_id == Some(60)));
            let jail327_hits = t
                .dynamic_related_for("JAIL_327", MatchSide::Me, None)
                .map(|vm| {
                    vm.cards
                        .into_iter()
                        .map(|c| (c.card_id, c.cost))
                        .collect::<Vec<_>>()
                });
            let jail377_primary = t
                .card_related_context("JAIL_377", Some(&me_ctx))
                .highlight
                .map(|h| {
                    h.targets
                        .into_iter()
                        .filter(|k| k.card_id == "BE_009")
                        .map(|k| (k.entity_id, k.secondary))
                        .collect::<Vec<_>>()
                });
            (ww430_hits_60, jail327_hits, jail377_primary)
        };

        let world_a = run_threshold(60);
        let world_b = run_threshold(21);
        assert!(
            !world_a.0,
            "R17.7-03: cost-3 -> cost-1 BE_009 must no longer match WW_430 (>1)"
        );
        assert_eq!(
            world_a.1,
            Some(vec![("BE_009".into(), 1)]),
            "R17.7-03: cost-3 -> cost-1 BE_009 must qualify for JAIL_327 (<=2) with cost 1"
        );
        assert_eq!(
            world_a, world_b,
            "R17.7-03 (Part D): WW_430, JAIL_327 & JAIL_377 must match 100% between World A and World B"
        );
    }
}

/// R17.7-04 [P1]: Reconnect synthesized anonymous `CREATED -> DECK` for a pending-exit / hidden-left-deck
/// entity MUST NOT clear `pending_deck_exit` / `hidden_left_deck` and MUST NOT recover `my_deck_origin`
/// into `replayed_card_id` (preventing World A vs World B divergence on bidirectional cross-deck return).
#[test]
fn r17_7_04_reconnect_synthesized_created_deck_preserves_pending_and_blocks_origin_recovery() {
    use hm_contract::types::DeckKnownSource;

    let run_world = |stolen_mine: i64, returned_to_me: i64| {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut ai = spell("CS2_032", 555, 3, Some("ARCANE"), &[]);
        ai.collectible = true;
        let (mut t, mut p) = started_tracker(vec![fb, ai]);
        let code = encode_deckstring(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(315, 1), (555, 1)],
            sideboards: vec![],
        })
        .expect("deckstring");
        t.set_active_deck(&code).expect("set_active_deck");
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.0950000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=21 CardID=",
                "D 12:00:00.0950000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0950000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        // Seed known identity + my_deck_origin on 20 before hidden steal.
        t.note_deck_known(20, 1, "CS2_029", DeckKnownSource::Reveal, None);
        t.cs.my_deck_origin.insert(20, "CS2_029".into());
        // Pre-disconnect hidden steal `me -> opp` on `stolen_mine`.
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:00.5000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={stolen_mine} tag=CONTROLLER value=2"
                ),
                "D 12:00:00.5500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        // Disconnect-period hidden steal `opp -> me` returns `returned_to_me` anonymously into my DECK.
        let stay_mine = if stolen_mine == 20 { 21 } else { 20 };
        let stay_opp = if returned_to_me == stolen_mine {
            81
        } else {
            stolen_mine
        };
        let mut p_rec = PowerLogParser::new();
        feed_script(
            &mut t,
            &mut p_rec,
            &format!(
                "{R17_1_RECONNECT_HEAD}\
                 +4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
                 +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
                 +{stay_mine}\n:p=1\n:z=DECK\n\
                 +{returned_to_me}\n:p=1\n:z=DECK\n\
                 +{stay_opp}\n:p=2\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION"
            ),
        );
        let pending_mine_any = t.cs.pending_deck_exit.values().any(|p| p.mine);
        let dvm = t.deck_vm().expect("dvm");
        let created_cards: Vec<(String, i64)> = dvm
            .created_cards
            .iter()
            .map(|c| (c.card_id.clone(), c.count))
            .collect();
        let known_20_hidden =
            t.cs.history
                .deck_known
                .mine
                .get(&20)
                .map(|e| e.hidden_left_deck);
        (
            pending_mine_any,
            dvm.model_tainted,
            created_cards,
            known_20_hidden,
        )
    };

    // World A: known 20 stolen me->opp, then returned opp->me during disconnect!
    // World B: unknown 21 stolen me->opp, then opp's 81 stolen opp->me during disconnect!
    let world_a = run_world(20, 20);
    let world_b = run_world(21, 81);
    assert!(
        world_a.0 && world_a.3 == Some(true),
        "R17.7-04 (World A): synthesized CREATED->DECK MUST preserve pending_deck_exit.mine & hidden_left_deck=true: {world_a:?}"
    );
    assert_eq!(
        (world_a.0, world_a.1, world_a.2),
        (world_b.0, world_b.1, world_b.2),
        "R17.7-04: pending_mine, model_tainted & created_cards must match 100% between World A and World B"
    );
}

/// R17.7-05 [P1]: My hidden `TSC_657` (`DeckTransformTarget`, `mine == true`) hitting a secretly stolen
/// opponent card (`pending_deck_exit[eid].opp == true`) vs my own deck card symmetrically sets
/// `deck_model_tainted.opp = true` and records `opp_hidden_transformed` so playing it later never
/// mis-debits opp's original deck; plus opp in-deck `forget_transformed_entity` aligns with `constructed.rs:2228`.
#[test]
fn r17_7_05_my_hidden_tsc657_hits_stolen_opp_card_symmetric_taint_and_opp_protection() {
    let seq1 = std::num::NonZeroI64::new(1).expect("nz");
    let make_cards = || {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut ai = spell("CS2_032", 555, 3, Some("ARCANE"), &[]);
        ai.collectible = true;
        let mut fires = spell("TSC_657", 72_657, 2, Some("FIRE"), &[]);
        fires.collectible = true;
        vec![fb, ai, fires]
    };

    let run_my_tsc657 = |hit_eid: i64| {
        let (mut t, mut p) = started_tracker(make_cards());
        let code = encode_deckstring(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(315, 1)],
            sideboards: vec![],
        })
        .expect("deckstring");
        t.set_active_deck(&code).expect("set_active_deck");
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                // Hidden steal opp -> me: entity 81 enters my deck (`pending_deck_exit[81].opp = true`).
                "D 12:00:00.5000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=CONTROLLER value=1",
                "D 12:00:00.5500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        // My hidden TSC_657 transforms `hit_eid` in my deck (World A: stolen opp 81; World B: my own 20).
        t.feed_power_events(
            &[PowerEvent::DeckTransformTarget {
                entity_id: hit_eid,
                controller: 1,
                source: 60,
                source_card_id: "TSC_657".into(),
                play_seq: seq1,
                face_revealed: false,
            }],
            false,
            true,
        );
        let state = (
            t.cs.deck_model_tainted.mine,
            t.cs.deck_model_tainted.opp,
            t.deck_vm().expect("dvm").model_tainted,
            t.opp_vm().deck_model_reliable,
        );
        (state, t)
    };

    let (state_a, mut ta) = run_my_tsc657(81);
    let (state_b, _) = run_my_tsc657(20);
    assert_eq!(
        state_a,
        (true, true, Some(true), false),
        "R17.7-05 (World A): my hidden TSC_657 hitting stolen opp card 81 must taint BOTH sides symmetrically"
    );
    assert_eq!(
        state_a, state_b,
        "R17.7-05: World A (hits stolen 81) vs World B (hits own 20) must be 100% symmetric"
    );
    assert!(
        ta.cs.history.opp_hidden_transformed.contains(&81),
        "R17.7-05: stolen opp card 81 hit by my TSC_657 must be recorded in opp_hidden_transformed"
    );
    // Later public reveal of transformed 81 as CS2_032 MUST NOT write CS2_032 into opp_deck_origin!
    ta.feed_power_events(
        &[PowerEvent::Reveal {
            deck_observation: Default::default(),
            entity_id: 81,
            card_id: "CS2_032".into(),
            controller: 1,
            zone: "HAND".into(),
            premium: 0,
            creator_dbf_id: None,
            creator_card_id: None,
            identity_changed: None,
        }],
        false,
        true,
    );
    assert_ne!(
        ta.cs.history.opp_deck_origin.get(&81).map(String::as_str),
        Some("CS2_032"),
        "R17.7-05: playing transformed stolen opp card 81 must NOT pollute opp_deck_origin"
    );

    // Also verify zone_flow.rs:966 alignment: opp in-deck identity change (e.g. revealed transform in opp deck)
    // while `pending_deck_exit.values().any(|p| p.mine)` symmetrically sets `deck_model_tainted.mine = true`.
    let (mut t2, mut p2) = started_tracker(make_cards());
    feed_raw(
        &mut t2,
        &mut p2,
        &[
            "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
            "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            "D 12:00:00.5000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=20 tag=CONTROLLER value=2",
            "D 12:00:00.5500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    t2.feed_power_events(
        &[PowerEvent::DeckTransformTarget {
            entity_id: 81,
            controller: 2,
            source: 61,
            source_card_id: "TSC_657".into(),
            play_seq: seq1,
            face_revealed: true,
        }],
        false,
        true,
    );
    assert!(
        t2.cs.deck_model_tainted.mine && t2.cs.deck_model_tainted.opp,
        "R17.7-05 (zone_flow:966): opp in-deck transform while pending mine exit exists must symmetrically taint mine"
    );
}

/// R17.7-06, R17.7-07 & R17.7-08 [P2]:
/// - Part A (`R17.7-06`): Post-transform joust-revealed `deck_known.opp` (`post_transform == true`) is NOT
///   backfilled into `opp_deck_origin` across reconnect (neither via `reconcile_replayed_deck` nor synthesized `CREATED -> DECK`);
/// - Part B (`R17.7-07`): `settle_deck_exit` uses single-side `drop_deck_known_side(entity_id, mine)` so settling
///   old side `mine = true` does NOT wipe newly revealed `deck_known.opp` or opp `deck_positions`;
/// - Part C (`R17.7-08`): Second reconnect publicly revealing an origin-less `pending_deck_exit` created on
///   the first reconnect cleanly settles & removes `pending_deck_exit` instead of sticking forever.
#[test]
fn r17_7_06_07_08_reconnect_post_transform_single_side_drop_and_second_reconnect_settle() {
    use hm_contract::types::DeckKnownSource;

    let seq1 = std::num::NonZeroI64::new(1).expect("nz");

    // Part A (R17.7-06): reconnect does NOT backfill post-transform joust-revealed card into opp_deck_origin!
    {
        let mut f0 = minion("TIME_619", 118_619, 4, 4, 4, &[], &[]);
        f0.collectible = true;
        let mut f1 = spell("TIME_619t", 118_620, 2, None, &[]);
        f1.collectible = false;
        let mut fires = spell("TSC_657", 72_657, 2, Some("FIRE"), &[]);
        fires.collectible = true;
        let (mut t, mut p) = started_tracker(vec![f0, f1, fires]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=84 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=85 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.feed_power_events(
            &[
                PowerEvent::DeckTransformTarget {
                    entity_id: 84,
                    controller: 2,
                    source: 60,
                    source_card_id: "TSC_657".into(),
                    play_seq: seq1,
                    face_revealed: false,
                },
                PowerEvent::Reveal {
                    deck_observation: Default::default(),
                    entity_id: 84,
                    card_id: "TIME_619".into(),
                    controller: 2,
                    zone: "DECK".into(),
                    premium: 0,
                    creator_dbf_id: None,
                    creator_card_id: None,
                    identity_changed: None,
                },
            ],
            false,
            true,
        );
        assert!(t.cs.history.deck_known.opp[&84].post_transform);
        // Reconnect replays 84 publicly in opp DECK with CardID=TIME_619 (tests BOTH reconnect_replay:454 & deck_ledger:983).
        let mut p_rec = PowerLogParser::new();
        feed_script(
            &mut t,
            &mut p_rec,
            &format!(
                "{R17_1_RECONNECT_HEAD}\
                 +4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
                 +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
                 +84 TIME_619\n:p=2\n:t=M\n:z=DECK\n\
                 +85\n:p=2\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION"
            ),
        );
        assert_ne!(
            t.cs.history.opp_deck_origin.get(&84).map(String::as_str),
            Some("TIME_619"),
            "R17.7-06: reconnect MUST NOT backfill post_transform/opp_hidden_transformed 84 into opp_deck_origin"
        );
        assert!(
            t.opp_vm().guess.is_none(),
            "R17.7-06: transformed 84 must NOT trigger Fabled guess after reconnect: {:?}",
            t.opp_vm().guess
        );
    }

    // Part B (R17.7-07): settle_deck_exit drops only the settled side (`drop_deck_known_side`),
    // preserving newly revealed `deck_known.opp` and opp `deck_positions` for the new owner!
    {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let (mut t, mut p) = started_tracker(vec![fb]);
        let code = encode_deckstring(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(315, 1)],
            sideboards: vec![],
        })
        .expect("deckstring");
        t.set_active_deck(&code).expect("set_active_deck");
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(20, 1, "CS2_029", DeckKnownSource::Reveal, None);
        // Secretly steal 20 `me -> opp`, then publicly reveal 20 in opp's deck with opp deck position 1!
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.5000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=20 tag=CONTROLLER value=2",
                "D 12:00:00.5500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.cs.history.deck_positions.insert(20, (2, 1));
        t.feed_power_events(
            &[PowerEvent::Reveal {
                deck_observation: Default::default(),
                entity_id: 20,
                card_id: "CS2_029".into(),
                controller: 2,
                zone: "DECK".into(),
                premium: 0,
                creator_dbf_id: None,
                creator_card_id: None,
                identity_changed: None,
            }],
            false,
            true,
        );
        assert!(
            !t.cs.history.deck_known.mine.contains_key(&20),
            "R17.7-07: settling my pending exit must remove stale deck_known.mine[20]"
        );
        assert!(
            t.cs.history
                .deck_known
                .opp
                .get(&20)
                .is_some_and(|e| e.card_id == "CS2_029"),
            "R17.7-07: settling my pending exit MUST NOT wipe newly revealed deck_known.opp[20]"
        );
        assert_eq!(
            t.cs.history.deck_positions.get(&20).copied(),
            Some((2, 1)),
            "R17.7-07: settling my pending exit MUST NOT remove opp's deck_positions[20]"
        );
    }

    // Part C (R17.7-08): second reconnect publicly resolves origin-less pending_deck_exit created by first reconnect!
    {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let (mut t, mut p) = started_tracker(vec![fb]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=85 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        // Remove 85 from opp_deck_origin to simulate an unknown entity whose origin was never observed pre-disconnect.
        t.cs.history.opp_deck_origin.shift_remove(&85);
        // First reconnect: 85 is hidden in opp HAND -> creates origin-less `pending_deck_exit[85].opp = true`.
        let mut p_rec1 = PowerLogParser::new();
        feed_script(
            &mut t,
            &mut p_rec1,
            &format!(
                "{R17_1_RECONNECT_HEAD}\
                 +4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
                 +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
                 +85\n:p=2\n:z=HAND\n\
                 @1 STEP=MAIN_ACTION"
            ),
        );
        assert!(
            t.cs.pending_deck_exit.get(&85).is_some_and(|p| p.opp),
            "R17.7-08 precondition: first reconnect created origin-less pending_deck_exit[85].opp = true"
        );
        assert!(!t.cs.history.opp_deck_origin.contains_key(&85));

        // Second reconnect: 85 was publicly played/graved as CS2_029 -> MUST settle & clear pending_deck_exit!
        let mut p_rec2 = PowerLogParser::new();
        feed_script(
            &mut t,
            &mut p_rec2,
            &format!(
                "{R17_1_RECONNECT_HEAD}\
                 +4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
                 +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
                 +85 CS2_029\n:p=2\n:t=S\n:z=GRAVEYARD\n\
                 @1 STEP=MAIN_ACTION"
            ),
        );
        assert!(
            !t.cs.pending_deck_exit.contains_key(&85),
            "R17.7-08: second reconnect publicly resolving 85 in GRAVEYARD MUST settle and clear pending_deck_exit[85]"
        );
        assert!(
            t.cs.history.opp_deck_debited.contains(&85),
            "R17.7-08: entity 85 must be debited on opp side after second reconnect settlement"
        );
        assert_eq!(
            t.cs.history.opp_deck_origin.get(&85).map(String::as_str),
            Some("CS2_029"),
            "R17.7-08: revealed CS2_029 recorded into opp_deck_origin on settlement"
        );
    }
}

/// R17.8-01 & R17.8-02 [P1/P2]:
/// - Part A (`R17.8-01`): In-client reconnect mid-`BE_EVENT_108` clears stale `whispers_deck_known_writes`
///   so a subsequent `BE_EVENT_108` produces zero cost corruption and 0-bit World A/B divergence;
/// - Part B (`R17.8-02`): Nested `BE_EVENT_108` copies (`entity 40` -> nested `entity 41`) scope
///   `whispers_deck_known_writes` by active Whispers entity ID so inner `41` does NOT drain outer `40`'s
///   writes (cost stays 6, never triple-discounted to 4);
/// - Part C (`R17.8-01`): `GAME_RESET` (`in_game_reset()`) suppresses `whispers_cost_blocks`.
#[test]
fn r17_8_01_02_whispers_mid_block_reconnect_clear_and_nested_copies_no_triple_discount() {
    use hm_contract::types::DeckKnownSource;

    let make_cards = || {
        let mut whispers = spell("BE_EVENT_108", 132_536, 4, None, &[]);
        whispers.collectible = true;
        let mut yogg = minion("BE_009", 132_547, 10, 7, 5, &[], &[]);
        yogg.collectible = true;
        let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        frost.collectible = true;
        let mut jail377 = minion("JAIL_377", 120_377, 3, 2, 3, &[], &["BATTLECRY"]);
        jail377.collectible = true;
        vec![whispers, yogg, frost, jail377]
    };

    // Part A: Mid-block disconnect + in-client reconnect clears `whispers_deck_known_writes`.
    {
        let run_mid_disconnect = |stolen_eid: i64| {
            let (mut t, mut p) = started_tracker(make_cards());
            let code = encode_deckstring(&DeckDefinition {
                format: 2,
                heroes: vec![637],
                cards: vec![(132_547, 1), (662, 1)],
                sideboards: vec![],
            })
            .expect("deckstring");
            t.set_active_deck(&code).expect("set_active_deck");
            feed_script(
                &mut t,
                &mut p,
                "+40 BE_EVENT_108\n:p=1\n:t=S\n:z=HAND\n\
                 +41 BE_EVENT_108\n:p=1\n:t=S\n:z=HAND\n\
                 +20 BE_009\n:p=1\n:t=M\n:z=DECK\n\
                 +21\n:p=1\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION",
            );
            t.note_deck_known(20, 1, "BE_009", DeckKnownSource::Reveal, None);
            // Mid-block of 40: @20 COST=8 is observed BEFORE BLOCK_END arrives, then client disconnects!
            feed_script(
                &mut t,
                &mut p,
                ">PLAY 40 0\n\
                 @40 z=PLAY\n\
                 >POWER 40 0\n\
                 @20 COST=8",
            );
            assert!(
                !t.cs.whispers_deck_known_writes.is_empty(),
                "precondition: mid-block write populated whispers_deck_known_writes"
            );
            // In-client reconnect (same game, no BLOCK_END ever arrived for 40):
            let stay_mine = if stolen_eid == 20 { 21 } else { 20 };
            let mut p_rec = PowerLogParser::new();
            feed_script(
                &mut t,
                &mut p_rec,
                &format!(
                    "{R17_1_RECONNECT_HEAD}\
                     +4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
                     +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
                     +41 BE_EVENT_108\n:p=1\n:t=S\n:z=HAND\n\
                     +{stay_mine}\n:p=1\n:z=DECK\n\
                     +{stolen_eid}\n:p=2\n:z=DECK\n\
                     @1 STEP=MAIN_ACTION"
                ),
            );
            assert!(
                t.cs.whispers_deck_known_writes.is_empty(),
                "R17.8-01: in-client reconnect must clear stale whispers_deck_known_writes"
            );
            // Now play second BE_EVENT_108 (entity 41); only World B (20 still in my deck) refreshes @20 COST=6.
            let cost_line = if stolen_eid == 20 { "" } else { "@20 COST=6\n" };
            feed_script(
                &mut t,
                &mut p_rec,
                &format!(
                    ">PLAY 41 0\n\
                     @41 z=PLAY\n\
                     >POWER 41 0\n\
                     {cost_line}.\n\
                     .\n\
                     @1 STEP=MAIN_ACTION"
                ),
            );
            let live_cost = t
                .deck_live_costs()
                .into_iter()
                .find(|c| c.card_id == "BE_009")
                .map(|c| c.cost);
            let jail377_cost = t
                .highlight_related("JAIL_377", MatchSide::Me, None)
                .and_then(|vm| {
                    vm.cards
                        .into_iter()
                        .find(|c| c.card_id == "BE_009")
                        .map(|c| c.cost)
                });
            (live_cost, jail377_cost)
        };

        assert_eq!(
            (run_mid_disconnect(20), run_mid_disconnect(21)),
            ((Some(6), Some(6)), (Some(6), Some(6))),
            "R17.8-01: post-reconnect BE_EVENT_108 must show 6 mana symmetrically in World A vs World B"
        );
    }

    // Part B: Nested BE_EVENT_108 copies (entity 40 nesting entity 41) must NOT triple-discount 6 -> 4!
    {
        let (mut t, mut p) = started_tracker(make_cards());
        let code = encode_deckstring(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(132_547, 1), (662, 1)],
            sideboards: vec![],
        })
        .expect("deckstring");
        t.set_active_deck(&code).expect("set_active_deck");
        feed_script(
            &mut t,
            &mut p,
            "+40 BE_EVENT_108\n:p=1\n:t=S\n:z=HAND\n\
             +41 BE_EVENT_108\n:p=1\n:t=S\n:z=HAND\n\
             +20 BE_009\n:p=1\n:t=M\n:z=DECK\n:COST=10\n\
             +21\n:p=1\n:z=DECK\n\
             @1 STEP=MAIN_ACTION\n\
             >POWER 40 0\n\
             @20 COST=8\n\
             >POWER 41 0\n\
             @20 COST=6\n\
             .\n\
             .\n\
             @1 STEP=MAIN_ACTION",
        );
        let live_cost = t
            .deck_live_costs()
            .into_iter()
            .find(|c| c.card_id == "BE_009")
            .map(|c| c.cost);
        let jail377_cost = t
            .highlight_related("JAIL_377", MatchSide::Me, None)
            .and_then(|vm| {
                vm.cards
                    .into_iter()
                    .find(|c| c.card_id == "BE_009")
                    .map(|c| c.cost)
            });
        assert_eq!(
            (live_cost, jail377_cost),
            (Some(6), Some(6)),
            "R17.8-02: nested BE_EVENT_108 copies (40 -> 41) must stay 6 mana, NEVER triple-discounted to 4"
        );
        assert!(
            t.cs.whispers_deck_known_writes.is_empty(),
            "R17.8-02: both nested blocks drained their own scoped entries cleanly"
        );
    }

    // Part C: `GAME_RESET` block suppresses `whispers_cost_blocks` (`!self.in_game_reset()`).
    {
        let (mut t, mut p) = started_tracker(make_cards());
        feed_script(
            &mut t,
            &mut p,
            "+40 BE_EVENT_108\n:p=1\n:t=S\n:z=HAND\n\
             +20 BE_009\n:p=1\n:t=M\n:z=DECK\n:COST=10\n\
             @1 STEP=MAIN_ACTION",
        );
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:01.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=GAME_RESET Entity=1 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
                "D 12:00:01.0100000 GameState.DebugPrintPower() -     BLOCK_START BlockType=POWER Entity=40 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
                "D 12:00:01.0200000 GameState.DebugPrintPower() -         TAG_CHANGE Entity=20 tag=COST value=8",
                "D 12:00:01.0300000 GameState.DebugPrintPower() -     BLOCK_END",
                "D 12:00:01.0400000 GameState.DebugPrintPower() - BLOCK_END",
            ],
        );
        assert!(
            t.cs.whispers_deck_known_writes.is_empty(),
            "R17.8-01: GAME_RESET must suppress whispers_cost_blocks recording"
        );
    }
}

/// R17.8-03 [P0]: `TheKingslayers` (`TIME_875t1`) whiff MUST NOT pinpoint `TIME_875t` among 2+ hidden
/// opponent hand slots by private `entity_id` (100% World A vs B zero leak), while preserving single-slot
/// positive inference and clearing `opp_known_shuffled_targets` on in-hand transform (`forget_changed_identity`).
#[test]
fn r17_8_03_kingslayers_whiff_multi_hidden_hand_zero_leak_and_transform_cleanup() {
    let make_cards = || {
        let mut llane = minion("TIME_875t", 91_110, 4, 4, 4, &[], &[]);
        llane.name = "莱恩国王".into();
        let mut weapon = card("TIME_875t1", 91_111, "WEAPON");
        weapon.attack = Some(3);
        weapon.durability = Some(2);
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        vec![llane, weapon, fb]
    };

    // Part A: 2 hidden Drawn opponent hand cards (World A: 31 drawn first, 32 second; World B: 32 first, 31 second).
    let run_two_hidden = |first_draw: i64, second_draw: i64| {
        let (mut t, mut p) = started_tracker(make_cards());
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=31 CardID=TIME_875t",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.0500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=31 tag=ZONE value=DECK",
                "D 12:00:01.0600000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=32 CardID=",
                "D 12:00:01.0600000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.0600000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=40 CardID=TIME_875t1",
                "D 12:00:01.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:01.1000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
                "D 12:00:01.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=50 CardID=",
                "D 12:00:01.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:01.1200000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                "D 12:00:01.2100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=4",
                &format!(
                    "D 12:00:01.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={first_draw} tag=ZONE value=HAND"
                ),
                &format!(
                    "D 12:00:01.3100000 GameState.DebugPrintPower() - TAG_CHANGE Entity={second_draw} tag=ZONE value=HAND"
                ),
                // Kingslayers whiff!
                "D 12:00:01.4000000 GameState.DebugPrintPower() - BLOCK_START BlockType=TRIGGER Entity=40 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
                "D 12:00:01.4000000 GameState.DebugPrintPower() -     SUB_SPELL_START - SpellPrefabGUID=TIME_875t1_Kingslayers_Trigger_Super:1234 Source=40 TargetCount=0",
                "D 12:00:01.4000000 GameState.DebugPrintPower() -         TAG_CHANGE Entity=50 tag=ZONE value=HAND",
                "D 12:00:01.4000000 GameState.DebugPrintPower() -     SUB_SPELL_END",
                "D 12:00:01.4000000 GameState.DebugPrintPower() - BLOCK_END",
            ],
        );
        let vm = t.opp_vm();
        let hand_ids: Vec<Option<String>> = vm.hand.iter().map(|c| c.card_id.clone()).collect();
        let deck_known_ids: Vec<String> = vm.deck_known.iter().map(|c| c.card_id.clone()).collect();
        (hand_ids, deck_known_ids)
    };

    let world_a = run_two_hidden(31, 32);
    let world_b = run_two_hidden(32, 31);
    assert_eq!(
        world_a,
        (vec![None, None], vec![]),
        "R17.8-03 [P0]: with 2 hidden opp hand slots, Kingslayers whiff MUST NOT pinpoint TIME_875t and must clear deck_known.opp"
    );
    assert_eq!(
        world_a, world_b,
        "R17.8-03 [P0]: World A vs World B opp hand & deck_known must be 100% identical"
    );

    // Part B (Positive control): 1 eligible hidden Drawn slot + 1 publicly known hand card + 1 hidden Created card
    // -> Kingslayers whiff identifies the single eligible Drawn slot as TIME_875t!
    {
        let (mut t, mut p) = started_tracker(make_cards());
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=31 CardID=TIME_875t",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.0500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=31 tag=ZONE value=DECK",
                "D 12:00:01.0700000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=33 CardID=CS2_029",
                "D 12:00:01.0700000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.0700000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
                "D 12:00:01.0700000 GameState.DebugPrintPower() -     tag=REVEALED value=1",
                "D 12:00:01.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=40 CardID=TIME_875t1",
                "D 12:00:01.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:01.1000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
                "D 12:00:01.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=50 CardID=",
                "D 12:00:01.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:01.1200000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                "D 12:00:01.2100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=4",
                // Created hidden hand card 34 (origin = Created, NOT eligible!)
                "D 12:00:01.2500000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=34 CardID=",
                "D 12:00:01.2500000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.2500000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
                "D 12:00:01.2500000 GameState.DebugPrintPower() -     tag=CREATOR value=33",
                // Single hidden Drawn card 31
                "D 12:00:01.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=31 tag=ZONE value=HAND",
                "D 12:00:01.4000000 GameState.DebugPrintPower() - BLOCK_START BlockType=TRIGGER Entity=40 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
                "D 12:00:01.4000000 GameState.DebugPrintPower() -     SUB_SPELL_START - SpellPrefabGUID=TIME_875t1_Kingslayers_Trigger_Super:1234 Source=40 TargetCount=0",
                "D 12:00:01.4000000 GameState.DebugPrintPower() -         TAG_CHANGE Entity=50 tag=ZONE value=HAND",
                "D 12:00:01.4000000 GameState.DebugPrintPower() -     SUB_SPELL_END",
                "D 12:00:01.4000000 GameState.DebugPrintPower() - BLOCK_END",
            ],
        );
        let vm = t.opp_vm();
        let slot31 = vm.hand.iter().find(|c| c.entity_id == 31).expect("slot 31");
        assert_eq!(
            slot31.card_id.as_deref(),
            Some("TIME_875t"),
            "R17.8-03 positive control: unique eligible hidden Drawn slot must still identify TIME_875t"
        );
    }

    // Part C: In-hand transform clears `opp_known_shuffled_targets` so later Kingslayers whiff does NOT mislabel!
    {
        let (mut t, mut p) = started_tracker(make_cards());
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
                "D 12:00:01.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=50 CardID=",
                "D 12:00:01.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:01.1200000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                "D 12:00:01.2100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=4",
                "D 12:00:01.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=31 tag=ZONE value=HAND",
            ],
        );
        // Hidden in-hand transform on 31 (`identity_changed = Some(true)`).
        t.feed_power_events(
            &[PowerEvent::Reveal {
                deck_observation: Default::default(),
                entity_id: 31,
                card_id: String::new(),
                controller: 2,
                zone: "HAND".into(),
                premium: 0,
                creator_dbf_id: None,
                creator_card_id: None,
                identity_changed: Some(true),
            }],
            false,
            true,
        );
        feed_raw(
            &mut t,
            &mut p,
            &[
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
            .expect("slot 31");
        assert_eq!(
            slot31.card_id, None,
            "R17.8-03: transformed TIME_875t in opp hand MUST NOT be mislabeled after Kingslayers whiff"
        );
    }

    // Part D (R17.9-04): Mid-game (MAIN_ACTION) shuffle of TIME_875t into opp deck puts it in `opp_vm().deck_known`,
    // and Kingslayers whiff publicly removes it from `opp_vm().deck_known`!
    {
        let (mut t, mut p) = started_tracker(make_cards());
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=32 CardID=",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=40 CardID=TIME_875t1",
                "D 12:00:01.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:01.1000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
                "D 12:00:01.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=50 CardID=",
                "D 12:00:01.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:01.1200000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                "D 12:00:01.2100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=4",
                // Mid-game shuffle of TIME_875t into opp deck -> enters deck_known.opp!
                "D 12:00:01.2500000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=31 CardID=TIME_875t",
                "D 12:00:01.2500000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.2500000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.2600000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=31 tag=ZONE value=DECK",
                "D 12:00:01.2800000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        assert!(
            t.opp_vm()
                .deck_known
                .iter()
                .any(|k| k.card_id == "TIME_875t"),
            "R17.9-04 precondition: mid-game shuffled TIME_875t must appear in opp_vm().deck_known before whiff"
        );
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:01.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=31 tag=ZONE value=HAND",
                "D 12:00:01.3100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=32 tag=ZONE value=HAND",
                "D 12:00:01.4000000 GameState.DebugPrintPower() - BLOCK_START BlockType=TRIGGER Entity=40 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
                "D 12:00:01.4000000 GameState.DebugPrintPower() -     SUB_SPELL_START - SpellPrefabGUID=TIME_875t1_Kingslayers_Trigger_Super:1234 Source=40 TargetCount=0",
                "D 12:00:01.4000000 GameState.DebugPrintPower() -         TAG_CHANGE Entity=50 tag=ZONE value=HAND",
                "D 12:00:01.4000000 GameState.DebugPrintPower() -     SUB_SPELL_END",
                "D 12:00:01.4000000 GameState.DebugPrintPower() - BLOCK_END",
            ],
        );
        assert!(
            t.opp_vm().deck_known.is_empty(),
            "R17.9-04: Kingslayers whiff must publicly clear TIME_875t from opp_vm().deck_known"
        );
    }
}

/// R17.8-04 [P1]: Lobby/scene reconnect WITHOUT an active player deck (`active_code == None`)
/// unconditionally persists and restores opponent `pending_deck_exit.opp` via `ReconnectHistory`,
/// keeping `WW_384` and imported `opp_deck` remaining 100% symmetric between World A and World B!
#[test]
fn r17_8_04_lobby_reconnect_without_active_code_persists_opp_pending_exit_symmetry() {
    use hm_contract::types::DeckKnownSource;

    let run_lobby_reconnect = |drawn_eid: i64| {
        let mut ww384 = minion("WW_384", 101_384, 3, 2, 2, &[], &["BATTLECRY"]);
        ww384.collectible = true;
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut ai = spell("CS2_032", 555, 3, Some("ARCANE"), &[]);
        ai.collectible = true;
        let (mut t, mut p) = started_tracker(vec![ww384, fb, ai]);
        // Explicitly NO `t.set_active_deck(...)` (`active_code == None`)!
        let opp_code = encode_deckstring(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(315, 1), (555, 1)],
            sideboards: vec![],
        })
        .expect("opp deckstring");
        t.import_opponent_deck(&opp_code)
            .expect("import_opponent_deck");
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        // Known identity on 81 only; 82 stays unknown.
        t.note_deck_known(81, 2, "CS2_029", DeckKnownSource::Reveal, None);
        // Opp draws hidden card `drawn_eid` (`pending_deck_exit[drawn_eid].opp = true`).
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={drawn_eid} tag=ZONE value=HAND"
                ),
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        assert!(t
            .cs
            .pending_deck_exit
            .get(&drawn_eid)
            .is_some_and(|p| p.opp));
        // Transition GAMEPLAY -> HUB so Tracker genuinely captures ReconnectSnapshot (`deck: None`) and clears session!
        t.on_scene(Some("GAMEPLAY".into()));
        t.on_scene(Some("HUB".into()));
        assert!(
            !t.cs.game.in_game && t.cs.pending_deck_exit.is_empty(),
            "R17.9-04 precondition: leaving GAMEPLAY -> HUB must reset session and clear live pending_deck_exit"
        );
        // Reconnect into same game (with explicit LocalPlayer so restore_reconnect_snapshot -> restore_reconnect_history runs)!
        let stay_deck = if drawn_eid == 81 { 82 } else { 81 };
        let mut p_rec = PowerLogParser::new();
        let mut rec_events = scenario::lines(
            &mut p_rec,
            &format!(
                "{R17_1_RECONNECT_HEAD}\
                 +4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
                 +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
                 +{stay_deck}\n:p=2\n:z=DECK\n\
                 +{drawn_eid}\n:p=2\n:z=HAND\n\
                 @1 STEP=MAIN_ACTION"
            ),
        );
        // Insert LocalPlayer right after GameStart so reconnect replay resolves player 1 immediately.
        let lp_idx = rec_events
            .iter()
            .position(|e| matches!(e, PowerEvent::GameStart { .. }))
            .map_or(0, |i| i + 1);
        rec_events.insert(
            lp_idx,
            PowerEvent::LocalPlayer {
                player_id: 1,
                name: Some("Alice#111".into()),
            },
        );
        t.feed_power_events(&rec_events, false, true);
        let pending_persisted =
            t.cs.pending_deck_exit
                .get(&drawn_eid)
                .is_some_and(|p| p.opp);
        let ww384_after = t.dynamic_related_for("WW_384", MatchSide::Me, None);
        let opp_rem_before_play =
            t.cs.history
                .opp_deck
                .get(315)
                .map(|e| e.remaining)
                .unwrap_or(-1);
        // Publicly reveal `drawn_eid` in HAND as CS2_029 -> settles opp pending exit and debits 315 cleanly!
        t.feed_power_events(
            &[PowerEvent::Reveal {
                deck_observation: Default::default(),
                entity_id: drawn_eid,
                card_id: "CS2_029".into(),
                controller: 2,
                zone: "HAND".into(),
                premium: 0,
                creator_dbf_id: None,
                creator_card_id: None,
                identity_changed: None,
            }],
            false,
            true,
        );
        let pending_cleared = !t.cs.pending_deck_exit.contains_key(&drawn_eid);
        let opp_rem_after_play =
            t.cs.history
                .opp_deck
                .get(315)
                .map(|e| e.remaining)
                .unwrap_or(-1);
        (
            pending_persisted,
            ww384_after,
            opp_rem_before_play,
            pending_cleared,
            opp_rem_after_play,
        )
    };

    let world_a = run_lobby_reconnect(81);
    let world_b = run_lobby_reconnect(82);
    assert!(
        world_a.0 && world_a.3 && world_a.2 == 1 && world_a.4 == 0,
        "R17.8-04 (World A): opp pending_deck_exit must survive lobby reconnect without active_code and settle cleanly: {world_a:?}"
    );
    assert_eq!(
        world_a, world_b,
        "R17.8-04: lobby reconnect without active_code must keep pending_deck_exit, WW_384 & opp_deck debit 100% identical in World A vs World B"
    );
}

/// R17.8-05 [P1/P2]:
/// - Part A: My hidden `TSC_657` (full) & `DMF_108` (partial: minions exempt, spells swept) sweep ALL
///   non-exempt `deck_known.mine` and my Beatrix copies symmetrically after a hidden `me -> opp` steal;
/// - Part B: Opponent hidden `TSC_657` uses single-side `drop_deck_known_side(eid, false)` and never
///   wipes a card already publicly revealed in `deck_known.mine` / my `deck_positions`.
#[test]
fn r17_8_05_my_hidden_deck_transform_symmetric_sweep_and_opp_single_side_drop() {
    use hm_contract::types::DeckKnownSource;

    let seq1 = std::num::NonZeroI64::new(1).expect("nz");
    let make_cards = || {
        let mut yeti = minion("CS2_182", 90, 4, 4, 5, &[], &[]);
        yeti.collectible = true;
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut fires = spell("TSC_657", 72_657, 2, Some("FIRE"), &[]);
        fires.collectible = true;
        let mut lunacy = spell("DMF_108", 61_587, 2, Some("ARCANE"), &[]);
        lunacy.collectible = true;
        let mut jail377 = minion("JAIL_377", 120_377, 3, 2, 3, &[], &["BATTLECRY"]);
        jail377.collectible = true;
        vec![yeti, fb, fires, lunacy, jail377]
    };

    // Part A1: My hidden TSC_657 after hidden me -> opp steal sweeps non-exempt deck_known.mine & my Beatrix symmetrically!
    let run_my_transform = |source_card_id: &str, stolen_eid: i64| {
        let (mut t, mut p) = started_tracker(make_cards());
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.0950000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=21 CardID=",
                "D 12:00:00.0950000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0950000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.0980000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=22 CardID=",
                "D 12:00:00.0980000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0980000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=23 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        // Known minion 20, known spell 22, and Beatrix spell copy 23 in my deck; 21 stays unknown.
        t.note_deck_known(20, 1, "CS2_182", DeckKnownSource::Reveal, None);
        t.note_deck_known(22, 1, "CS2_029", DeckKnownSource::Reveal, None);
        t.feed_power_events(
            &[PowerEvent::BeatrixDeckCopies {
                source: 70,
                controller: 1,
                copies: vec![(23, Some("CS2_029".into()))],
            }],
            false,
            true,
        );
        assert!(
            t.highlight_related("JAIL_377", MatchSide::Me, None)
                .is_some_and(|h| h.targets.iter().any(|k| k.entity_id == Some(23))),
            "R17.8-05 positive control: my Beatrix copy 23 must be projected before deck transform"
        );
        // Hidden steal `me -> opp` on `stolen_eid`.
        feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:00.5000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={stolen_eid} tag=CONTROLLER value=2"
                ),
                "D 12:00:00.5500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        // My hidden deck transform targets ONLY entities remaining in my deck (excludes `stolen_eid`!).
        let targets: Vec<PowerEvent> = [20, 21, 22, 23]
            .into_iter()
            .filter(|&eid| eid != stolen_eid)
            .map(|eid| PowerEvent::DeckTransformTarget {
                entity_id: eid,
                controller: 1,
                source: 60,
                source_card_id: source_card_id.into(),
                play_seq: seq1,
                face_revealed: false,
            })
            .collect();
        t.feed_power_events(&targets, false, true);
        let known_ids: Vec<(i64, String)> =
            t.cs.history
                .deck_known
                .mine
                .iter()
                .map(|(&eid, e)| (eid, e.card_id.clone()))
                .collect();
        let beatrix_in_deck = t
            .highlight_related("JAIL_377", MatchSide::Me, None)
            .is_some_and(|h| h.targets.iter().any(|k| k.entity_id == Some(23)));
        (known_ids, beatrix_in_deck)
    };

    // TSC_657 (full): sweeps ALL of 20, 22 & Beatrix 23 identically whether 20, 23 or 21 was stolen!
    let tsc_a = run_my_transform("TSC_657", 20);
    let tsc_b = run_my_transform("TSC_657", 21);
    let tsc_c = run_my_transform("TSC_657", 23);
    assert_eq!(
        tsc_a,
        (vec![], false),
        "R17.8-05: my hidden TSC_657 must sweep all non-exempt deck_known.mine & my Beatrix copies"
    );
    assert_eq!(tsc_a, tsc_b);
    assert_eq!(tsc_a, tsc_c);

    // DMF_108 (partial): sweeps spells (22 & Beatrix spell 23) symmetrically while preserving EXEMPT minion 20!
    let dmf_a = run_my_transform("DMF_108", 22);
    let dmf_b = run_my_transform("DMF_108", 21);
    let dmf_c = run_my_transform("DMF_108", 23);
    assert_eq!(
        dmf_a,
        (vec![(20, "CS2_182".into())], false),
        "R17.8-05: my hidden DMF_108 must sweep spells & Beatrix spell symmetrically while keeping exempt minion 20"
    );
    assert_eq!(dmf_a, dmf_b);
    assert_eq!(dmf_a, dmf_c);

    // Part B: Opp hidden TSC_657 uses single-side drop_deck_known_side(eid, false) — preserves deck_known.mine & my deck_positions!
    {
        let (mut t, mut p) = started_tracker(make_cards());
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        // 81 was known in opp deck, hidden-stolen opp -> me (deck_known.opp[81] retained with hidden_left_deck=true),
        // then revealed in MY deck with my deck position (1, 1).
        t.note_deck_known(81, 2, "CS2_029", DeckKnownSource::Reveal, None);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.5000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=CONTROLLER value=1",
                "D 12:00:00.5500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(81, 1, "CS2_029", DeckKnownSource::Reveal, None);
        t.cs.history.deck_positions.insert(81, (1, 1));
        // Now opp casts hidden TSC_657 on opp's remaining deck card 82!
        t.feed_power_events(
            &[PowerEvent::DeckTransformTarget {
                entity_id: 82,
                controller: 2,
                source: 61,
                source_card_id: "TSC_657".into(),
                play_seq: seq1,
                face_revealed: false,
            }],
            false,
            true,
        );
        assert!(
            !t.cs.history.deck_known.opp.contains_key(&81),
            "R17.8-05: opp TSC_657 sweeps stale deck_known.opp[81]"
        );
        assert!(
            t.cs.history
                .deck_known
                .mine
                .get(&81)
                .is_some_and(|e| e.card_id == "CS2_029"),
            "R17.8-05: opp TSC_657 MUST NOT wipe my revealed deck_known.mine[81]"
        );
        assert_eq!(
            t.cs.history.deck_positions.get(&81).copied(),
            Some((1, 1)),
            "R17.8-05: opp TSC_657 MUST NOT erase my deck_positions[81]"
        );
    }
}

/// R17.8-06 [P1]: Reconnect anonymous `mine && ev.to == "DECK"` MUST exclude `reconnect_opp_hand_replay`
/// and opponent-controlled `reconnect_board_replay.{minions, effects}` so an opponent's known hand card or
/// board minion shuffled & secretly stolen into my deck during disconnect NEVER leaks into `created_cards`
/// (while my own hand/board card shuffled into my deck still resolves cleanly).
#[test]
fn r17_8_06_reconnect_hidden_mine_deck_blocks_opp_hand_and_board_replay_leak() {
    let run_reconnect_steal = |stolen_eid: i64| {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut yeti = minion("CS2_182", 90, 4, 4, 5, &[], &[]);
        yeti.collectible = true;
        let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        frost.collectible = true;
        let (mut t, mut p) = started_tracker(vec![fb, yeti, frost]);
        let code = encode_deckstring(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(662, 1)],
            sideboards: vec![],
        })
        .expect("deckstring");
        t.set_active_deck(&code).expect("set_active_deck");
        feed_raw(
            &mut t,
            &mut p,
            &[
                // Start 20 in my DECK and 81, 82, 83 in opp DECK so opp_deck_origin & my_deck_origin are genuinely populated!
                "D 12:00:00.0500000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                "D 12:00:00.0500000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0500000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.0600000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.0600000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.0600000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.0650000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.0650000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.0650000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.0700000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=83 CardID=",
                "D 12:00:00.0700000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.0700000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.0800000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                // Draw my card 20 (CS2_024) into HAND
                "D 12:00:00.0900000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=20 CardID=CS2_024",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
                // Draw opp 81 (publicly revealed CS2_029), hidden opp 82, and opp 83 (played to board as CS2_182)
                "D 12:00:00.1000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=81 CardID=CS2_029",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=REVEALED value=1",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=82 tag=ZONE value=HAND",
                "D 12:00:00.1200000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=83 CardID=CS2_182",
                "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
                "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                // R17.10-04: Generated my hand card 25 (CS2_024) NOT in my_deck_origin before disconnect,
                // so resolving 25 on reconnect genuinely proves `hand_baseline` is exercised!
                "D 12:00:00.2500000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=25 CardID=CS2_024",
                "D 12:00:00.2500000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.2500000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                "D 12:00:00.2500000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
                "D 12:00:00.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        assert_eq!(
            t.cs.history.opp_deck_origin.get(&81).map(String::as_str),
            Some("CS2_029"),
            "R17.9-04 precondition: 81 must be in opp_deck_origin before disconnect"
        );
        assert_eq!(
            t.cs.history.opp_deck_origin.get(&83).map(String::as_str),
            Some("CS2_182"),
            "R17.9-04 precondition: 83 must be in opp_deck_origin before disconnect"
        );
        assert!(
            t.cs.my_deck_origin.get(&25).is_none(),
            "R17.10-04 precondition: generated my hand card 25 must NOT be in my_deck_origin before disconnect"
        );
        // Disconnect & reconnect: `stolen_eid` appears anonymously in MY deck (`p=1, z=DECK`).
        let mut p_rec = PowerLogParser::new();
        feed_script(
            &mut t,
            &mut p_rec,
            &format!(
                "{R17_1_RECONNECT_HEAD}\
                 +4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
                 +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
                 +{stolen_eid}\n:p=1\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION"
            ),
        );
        let dvm = t.deck_vm().expect("dvm");
        let created_ids: Vec<(String, i64)> = dvm
            .created_cards
            .iter()
            .map(|c| (c.card_id.clone(), c.count))
            .collect();
        let known_ids: Vec<String> =
            t.cs.history
                .deck_known
                .mine
                .values()
                .map(|e| e.card_id.clone())
                .collect();
        let my_origin = t.cs.my_deck_origin.get(&stolen_eid).cloned();
        (created_ids, known_ids, my_origin)
    };

    let from_opp_known_hand = run_reconnect_steal(81);
    let from_opp_hidden_hand = run_reconnect_steal(82);
    let from_opp_board = run_reconnect_steal(83);
    assert!(
        from_opp_known_hand.0.iter().all(|(id, _)| id != "CS2_029")
            && from_opp_known_hand.1.is_empty()
            && from_opp_known_hand.2.is_none(),
        "R17.8-06: opp known hand card 81 stolen into my deck during disconnect MUST NOT leak CS2_029 or write my_deck_origin: {from_opp_known_hand:?}"
    );
    assert!(
        from_opp_board.0.iter().all(|(id, _)| id != "CS2_182")
            && from_opp_board.1.is_empty()
            && from_opp_board.2.is_none(),
        "R17.8-06: opp board minion 83 stolen into my deck during disconnect MUST NOT leak CS2_182 or write my_deck_origin: {from_opp_board:?}"
    );
    assert_eq!(
        from_opp_known_hand, from_opp_hidden_hand,
        "R17.8-06: stealing opp known hand 81 vs hidden hand 82 into my deck must be 100% identical"
    );
    assert_eq!(
        from_opp_board, from_opp_hidden_hand,
        "R17.8-06: stealing opp board minion 83 vs hidden hand 82 into my deck must be 100% identical"
    );

    // Positive control: generated my hand card 25 (CS2_024, absent from my_deck_origin before disconnect)
    // shuffled into my deck during disconnect genuinely resolves via `hand_baseline`!
    let from_my_hand = run_reconnect_steal(25);
    assert_eq!(
        from_my_hand.2.as_deref(),
        Some("CS2_024"),
        "R17.8-06 / R17.10-04 positive control: generated my hand card 25 returned to my deck during disconnect must resolve via hand_baseline to CS2_024: {from_my_hand:?}"
    );
}

/// R17.8-07 [P2]: `forget_transformed_entity` covers opponent opening-hand cards (`OppHandOrigin::Start`),
/// preventing a hidden-transformed opening-hand card played as `TIME_619` or `LEG_FACE` from polluting
/// `opp_fabled_guesses` or `opp_arena_legendary_buckets` (with untransformed positive controls).
#[test]
fn r17_8_07_opp_start_hand_hidden_transform_no_fabled_or_arena_pollution() {
    use hm_core::tracker::ArenaLegendaryBucketSpec;
    use std::sync::Arc;

    let mut f0 = minion("TIME_619", 118_619, 4, 4, 4, &[], &[]);
    f0.collectible = true;
    let mut f1 = spell("TIME_619t", 118_620, 2, None, &[]);
    f1.collectible = false;
    let mut leg = minion("LEG_FACE", 99_941, 6, 6, 6, &[], &[]);
    leg.rarity = Some("LEGENDARY".into());
    leg.collectible = true;
    let mut pkg = spell("PKG_A", 99_942, 2, None, &[]);
    pkg.collectible = true;
    let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
    fb.collectible = true;

    let (mut t, mut p) = started_tracker(vec![f0, f1, leg, pkg, fb]);
    t.cs.meta.game_type = Some("GT_UNDERGROUND_ARENA".into());
    t.set_arena_legendary_buckets(
        Arc::new(vec![]),
        Arc::new(vec![ArenaLegendaryBucketSpec {
            legendary_card_id: "LEG_FACE".into(),
            package_card_ids: vec!["PKG_A".into()],
            player_class: "PRIEST".into(),
            offered: 120,
        }]),
    );
    // Deal opening hand cards 81..84 from DECK -> HAND during BEGIN_MULLIGAN (`OppHandOrigin::Start`),
    // then publicly reveal 81 & 82 as ordinary `CS2_029` so `pending_deck_exit` is cleared for both —
    // ensuring `zone_flow.rs:962` (`OppHandOrigin::Start`) itself is what protects 81 & 82 when they transform!
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:00.0500000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
            "D 12:00:00.0500000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.0500000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.0550000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
            "D 12:00:00.0550000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.0550000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.0600000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=83 CardID=",
            "D 12:00:00.0600000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.0600000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.0650000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=84 CardID=",
            "D 12:00:00.0650000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.0650000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.0700000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=88 CardID=",
            "D 12:00:00.0700000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.0700000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.0750000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=89 CardID=",
            "D 12:00:00.0750000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.0750000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.0800000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=90 CardID=",
            "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=BEGIN_MULLIGAN",
            "D 12:00:00.1100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=ZONE value=HAND",
            "D 12:00:00.1150000 GameState.DebugPrintPower() - TAG_CHANGE Entity=82 tag=ZONE value=HAND",
            "D 12:00:00.1200000 GameState.DebugPrintPower() - TAG_CHANGE Entity=83 tag=ZONE value=HAND",
            "D 12:00:00.1250000 GameState.DebugPrintPower() - TAG_CHANGE Entity=84 tag=ZONE value=HAND",
            "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    // Settle 81 & 82 out of `pending_deck_exit` via ordinary Reveal as `CS2_029`.
    t.feed_power_events(
        &[81, 82]
            .into_iter()
            .map(|eid| PowerEvent::Reveal {
                deck_observation: Default::default(),
                entity_id: eid,
                card_id: "CS2_029".into(),
                controller: 2,
                zone: "HAND".into(),
                premium: 0,
                creator_dbf_id: None,
                creator_card_id: None,
                identity_changed: None,
            })
            .collect::<Vec<_>>(),
        false,
        true,
    );
    assert_eq!(
        t.cs.opp_hand.get(&81).map(|h| h.origin),
        Some(hm_contract::types::OppHandOrigin::Start),
        "precondition: 81 must have OppHandOrigin::Start"
    );
    assert!(
        !t.cs.pending_deck_exit.contains_key(&81) && !t.cs.pending_deck_exit.contains_key(&82),
        "R17.9-04 precondition: 81 & 82 must NOT be in pending_deck_exit so OppHandOrigin::Start branch is exercised"
    );

    // In-hand transform on settled Start cards 81 & 82!
    t.feed_power_events(
        &[81, 82]
            .into_iter()
            .map(|eid| PowerEvent::Reveal {
                deck_observation: Default::default(),
                entity_id: eid,
                card_id: String::new(),
                controller: 2,
                zone: "HAND".into(),
                premium: 0,
                creator_dbf_id: None,
                creator_card_id: None,
                identity_changed: Some(true),
            })
            .collect::<Vec<_>>(),
        false,
        true,
    );
    assert!(
        t.cs.history.opp_hidden_transformed.contains(&81)
            && t.cs.history.opp_hidden_transformed.contains(&82),
        "R17.8-07: transforming settled Start hand cards 81 & 82 must record opp_hidden_transformed"
    );
    // Play transformed Start cards 81 as TIME_619 and 82 as LEG_FACE -> MUST NOT pollute Fabled / Arena buckets!
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=81 CardID=TIME_619",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
            "D 12:00:01.0500000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=82 CardID=LEG_FACE",
            "D 12:00:01.0500000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:01.0500000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
            "D 12:00:01.1000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    assert!(
        t.opp_vm().guess.is_none(),
        "R17.8-07: transformed Start card 81 played as TIME_619 MUST NOT trigger Fabled guess: {:?}",
        t.opp_vm().guess
    );
    assert!(
        t.opp_vm().arena_legendary_buckets.is_none(),
        "R17.8-07: transformed Start card 82 played as LEG_FACE MUST NOT trigger Arena bucket: {:?}",
        t.opp_vm().arena_legendary_buckets
    );

    // Positive controls: untransformed Start cards 83 (TIME_619) & 84 (LEG_FACE) still trigger BOTH!
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:02.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=83 CardID=TIME_619",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
            "D 12:00:02.0500000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=84 CardID=LEG_FACE",
            "D 12:00:02.0500000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:02.0500000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
            "D 12:00:02.1000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    assert!(
        t.opp_vm()
            .guess
            .as_ref()
            .is_some_and(|g| g.iter().any(|c| c.card_id == "TIME_619t")),
        "R17.8-07 positive control: real untransformed Start card 83 (TIME_619) must trigger Fabled guess"
    );
    assert!(
        t.opp_vm()
            .arena_legendary_buckets
            .as_ref()
            .is_some_and(|b| b.iter().any(|x| x.legendary_card_id == "LEG_FACE")),
        "R17.8-07 positive control: real untransformed Start card 84 (LEG_FACE) must trigger Arena bucket"
    );
}

/// R17.9-01 & R17.9-02 [P0/P1]: Symmetric invalidation & cleanup of `opp_known_shuffled_targets`
/// eliminates private `entity_id` deletion leaks and false labeling of unrelated hidden opp hand slots:
/// - Repro A: Hidden in-hand transform (`forget_changed_identity` & Aya coin `note_aya_coin_transform`) of 1st
///   drawn card leaves 2nd hidden card `None` symmetrically in World A vs B;
/// - Repro B: Hidden opp deck transform `TSC_657` sweeps `opp_known_shuffled_targets` symmetrically (World A vs B),
///   while `DMF_108` preserves exempt minion `TIME_875t`;
/// - Repro C: Anonymous `HAND -> SETASIDE` / `REMOVEDFROMGAME` clears `opp_known_shuffled_targets` symmetrically;
/// - Repro D (`R17.9-02`): Public hand `Reveal`, `ControlChange` hand steal (public & hidden), and reconnect
///   each clear `opp_known_shuffled_targets` so a later whiff never mislabels an unrelated hidden hand slot!
#[test]
fn r17_9_01_02_opp_shuffled_targets_symmetric_invalidation_and_zero_false_label() {
    let seq1 = std::num::NonZeroI64::new(1).expect("nz");
    let make_cards = || {
        let mut llane = minion("TIME_875t", 91_110, 4, 4, 4, &[], &[]);
        llane.name = "莱恩国王".into();
        let mut weapon = card("TIME_875t1", 91_111, "WEAPON");
        weapon.attack = Some(3);
        weapon.durability = Some(2);
        let mut fires = spell("TSC_657", 72_657, 2, Some("FIRE"), &[]);
        fires.collectible = true;
        let mut lunacy = spell("DMF_108", 61_587, 2, Some("ARCANE"), &[]);
        lunacy.collectible = true;
        vec![llane, weapon, fires, lunacy]
    };

    let whiff = |t: &mut Tracker, p: &mut PowerLogParser| {
        feed_raw(
            t,
            p,
            &[
                "D 12:00:05.4000000 GameState.DebugPrintPower() - BLOCK_START BlockType=TRIGGER Entity=40 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
                "D 12:00:05.4000000 GameState.DebugPrintPower() -     SUB_SPELL_START - SpellPrefabGUID=TIME_875t1_Kingslayers_Trigger_Super:1234 Source=40 TargetCount=0",
                "D 12:00:05.4000000 GameState.DebugPrintPower() -         TAG_CHANGE Entity=50 tag=ZONE value=HAND",
                "D 12:00:05.4000000 GameState.DebugPrintPower() -     SUB_SPELL_END",
                "D 12:00:05.4000000 GameState.DebugPrintPower() - BLOCK_END",
            ],
        );
    };

    let setup_base = || {
        let (mut t, mut p) = started_tracker(make_cards());
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=31 CardID=TIME_875t",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.0500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=31 tag=ZONE value=DECK",
                "D 12:00:01.0600000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=32 CardID=",
                "D 12:00:01.0600000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.0600000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=40 CardID=TIME_875t1",
                "D 12:00:01.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:01.1000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
                "D 12:00:01.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=50 CardID=",
                "D 12:00:01.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:01.1200000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                "D 12:00:01.2100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=4",
            ],
        );
        (t, p)
    };

    // Repro A (R17.9-01 / R17.10-03 / R17.10-04): Hidden in-hand transform of `first`
    // (0 = generic hidden transform, 1 = Aya coin with real prefab + batch, 2 = Aya coin fallback `batch = None`)
    // then `first` is played out so `second` is the SOLE surviving hidden Drawn slot;
    // whiff MUST leave `second` as None in BOTH World A (31, 32) & World B (32, 31)!
    for mode in [0u8, 1, 2] {
        let run_repro_a = |first: i64, second: i64| {
            let (mut t, mut p) = setup_base();
            feed_raw(
                &mut t,
                &mut p,
                &[
                    &format!(
                        "D 12:00:01.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={first} tag=ZONE value=HAND"
                    ),
                    &format!(
                        "D 12:00:01.3100000 GameState.DebugPrintPower() - TAG_CHANGE Entity={second} tag=ZONE value=HAND"
                    ),
                ],
            );
            if mode == 0 {
                // Hidden in-hand transform on `first`, then `first` is publicly played as a transformed card!
                t.feed_power_events(
                    &[PowerEvent::Reveal {
                        deck_observation: Default::default(),
                        entity_id: first,
                        card_id: String::new(),
                        controller: 2,
                        zone: "HAND".into(),
                        premium: 0,
                        creator_dbf_id: None,
                        creator_card_id: None,
                        identity_changed: Some(true),
                    }],
                    false,
                    true,
                );
                feed_raw(
                    &mut t,
                    &mut p,
                    &[
                        &format!(
                            "D 12:00:02.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity={first} CardID=TSC_657"
                        ),
                        "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                        "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
                        "D 12:00:02.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                    ],
                );
            } else {
                // Real Aya prefab (`aya_coin_batch: Some(1)` for mode 1; `None` fallback for mode 2 / R17.10-03).
                let batch = (mode == 1).then_some(1);
                t.feed_power_events(
                    &[PowerEvent::SubSpellEnd {
                        prefab: "JAILFX_AyaLotusKingpin_CardInHand_Transform_Super".into(),
                        source_entity_id: 70,
                        source_card_id: "JAIL_504".into(),
                        controller: 2,
                        targets: vec![first],
                        result_entity_id: None,
                        aya_coin_batch: batch,
                        deck_draw_or_burn: false,
                    }],
                    false,
                    true,
                );
                let first_slot = t
                    .opp_vm()
                    .hand
                    .into_iter()
                    .find(|c| c.entity_id == first)
                    .expect("transformed first slot in opp hand");
                assert_eq!(
                    first_slot.coin,
                    Some(true),
                    "R17.10-04 (mode={mode}): real Aya prefab must mark first slot as coin=Some(true)"
                );
                if mode == 1 {
                    assert_eq!(
                        first_slot.creator_card_id.as_deref(),
                        Some("JAIL_504"),
                        "R17.10-04 (mode=1): Aya batch transform must set creator_card_id=JAIL_504"
                    );
                }
                // Play transformed Aya coin `first` out of hand so `second` is the ONLY surviving hidden slot!
                feed_raw(
                    &mut t,
                    &mut p,
                    &[
                        &format!(
                            "D 12:00:02.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity={first} CardID=JAIL_504t"
                        ),
                        "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                        "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
                        "D 12:00:02.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                    ],
                );
            }
            assert_eq!(
                t.opp_vm().hand.len(),
                1,
                "R17.10-04 precondition (mode={mode}): second must be the sole surviving opp hand slot before whiff"
            );
            whiff(&mut t, &mut p);
            t.opp_vm()
                .hand
                .into_iter()
                .find(|c| c.entity_id == second)
                .map(|c| c.card_id)
        };
        let wa = run_repro_a(31, 32);
        let wb = run_repro_a(32, 31);
        assert_eq!(
            (wa.clone(), wb.clone()),
            (Some(None), Some(None)),
            "R17.9-01 / R17.10-03 Repro A (mode={mode}): after hidden hand transform + play of 1st card, 2nd card MUST NOT leak/mislabel: wa={wa:?} wb={wb:?}"
        );
    }

    // Repro B (R17.9-01): Hidden opp deck transform `TSC_657` sweeps `opp_known_shuffled_targets` symmetrically
    // across World A (31 drawn, 32 transformed in deck) vs World B (32 drawn, 31 transformed in deck);
    // whereas `DMF_108` preserves exempt minion `TIME_875t`!
    {
        let run_repro_b = |source_cid: &str, drawn_eid: i64| {
            let (mut t, mut p) = setup_base();
            let in_deck_eid = if drawn_eid == 31 { 32 } else { 31 };
            feed_raw(
                &mut t,
                &mut p,
                &[&format!(
                    "D 12:00:01.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={drawn_eid} tag=ZONE value=HAND"
                )],
            );
            t.feed_power_events(
                &[PowerEvent::DeckTransformTarget {
                    entity_id: in_deck_eid,
                    controller: 2,
                    source: 60,
                    source_card_id: source_cid.into(),
                    play_seq: seq1,
                    face_revealed: false,
                }],
                false,
                true,
            );
            whiff(&mut t, &mut p);
            t.opp_vm()
                .hand
                .into_iter()
                .find(|c| c.entity_id == drawn_eid)
                .and_then(|c| c.card_id)
        };
        assert_eq!(
            (run_repro_b("TSC_657", 31), run_repro_b("TSC_657", 32)),
            (None, None),
            "R17.9-01 Repro B: opp hidden TSC_657 must symmetrically clear opp_known_shuffled_targets in World A vs B"
        );
        assert_eq!(
            run_repro_b("DMF_108", 31).as_deref(),
            Some("TIME_875t"),
            "R17.9-01 Repro B positive control: exempt minion TIME_875t survives opp DMF_108 and still resolves on unique slot"
        );
    }

    // Repro C (R17.9-01): Anonymous `HAND -> SETASIDE` / `REMOVEDFROMGAME` clears `opp_known_shuffled_targets` symmetrically!
    for dest in ["SETASIDE", "REMOVEDFROMGAME"] {
        let run_repro_c = |removed: i64, survivor: i64| {
            let (mut t, mut p) = setup_base();
            feed_raw(
                &mut t,
                &mut p,
                &[
                    &format!(
                        "D 12:00:01.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={removed} tag=ZONE value=HAND"
                    ),
                    &format!(
                        "D 12:00:01.3100000 GameState.DebugPrintPower() - TAG_CHANGE Entity={survivor} tag=ZONE value=HAND"
                    ),
                    &format!(
                        "D 12:00:02.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={removed} tag=ZONE value={dest}"
                    ),
                ],
            );
            whiff(&mut t, &mut p);
            t.opp_vm()
                .hand
                .into_iter()
                .find(|c| c.entity_id == survivor)
                .and_then(|c| c.card_id)
        };
        assert_eq!(
            (run_repro_c(31, 32), run_repro_c(32, 31)),
            (None, None),
            "R17.9-01 Repro C ({dest}): anonymous HAND->{dest} must clear opp_known_shuffled_targets symmetrically"
        );
    }

    // Repro D (R17.9-02): Public hand `Reveal`, `ControlChange` hand steal (public & hidden), and reconnect
    // each clear `opp_known_shuffled_targets` so unrelated hidden hand slot 32 is NEVER mislabeled!
    {
        // D1: Public hand Reveal on 31
        let (mut t, mut p) = setup_base();
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:01.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=31 tag=ZONE value=HAND",
                "D 12:00:01.3100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=32 tag=ZONE value=HAND",
            ],
        );
        t.feed_power_events(
            &[PowerEvent::Reveal {
                deck_observation: Default::default(),
                entity_id: 31,
                card_id: "TIME_875t".into(),
                controller: 2,
                zone: "HAND".into(),
                premium: 0,
                creator_dbf_id: None,
                creator_card_id: None,
                identity_changed: None,
            }],
            false,
            true,
        );
        whiff(&mut t, &mut p);
        assert_eq!(
            t.opp_vm()
                .hand
                .into_iter()
                .find(|c| c.entity_id == 32)
                .and_then(|c| c.card_id),
            None,
            "R17.9-02 D1: public hand Reveal of TIME_875t must remove opp_known_shuffled_targets so 32 is NOT mislabeled"
        );

        // D2: ControlChange hand steal of 31 (both public & hidden)
        for hidden_steal in [false, true] {
            let (mut t, mut p) = setup_base();
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:01.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=31 tag=ZONE value=HAND",
                    "D 12:00:01.3100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=32 tag=ZONE value=HAND",
                ],
            );
            t.feed_power_events(
                &[PowerEvent::ControlChange {
                    entity_id: 31,
                    card_id: if hidden_steal {
                        String::new()
                    } else {
                        "TIME_875t".into()
                    },
                    from_controller: 2,
                    to_controller: 1,
                    zone: "HAND".into(),
                }],
                false,
                true,
            );
            whiff(&mut t, &mut p);
            assert_eq!(
                t.opp_vm()
                    .hand
                    .into_iter()
                    .find(|c| c.entity_id == 32)
                    .and_then(|c| c.card_id),
                None,
                "R17.9-02 D2 (hidden={hidden_steal}): ControlChange hand steal must prevent mislabeling 32"
            );
        }

        // D3: Reconnect clears opp_known_shuffled_targets
        let (mut t, mut p) = setup_base();
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:01.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=31 tag=ZONE value=HAND",
                "D 12:00:01.3100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=32 tag=ZONE value=HAND",
            ],
        );
        let mut p_rec = PowerLogParser::new();
        feed_script(
            &mut t,
            &mut p_rec,
            &format!(
                "{R17_1_RECONNECT_HEAD}\
                 +4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
                 +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
                 +40 TIME_875t1\n:p=1\n:t=WEAPON\n:z=PLAY\n\
                 +50\n:p=1\n:z=DECK\n\
                 +32\n:p=2\n:z=HAND\n\
                 @1 STEP=MAIN_ACTION"
            ),
        );
        whiff(&mut t, &mut p_rec);
        assert_eq!(
            t.opp_vm()
                .hand
                .into_iter()
                .find(|c| c.entity_id == 32)
                .and_then(|c| c.card_id),
            None,
            "R17.9-02 D3: reconnect must clear opp_known_shuffled_targets so surviving hidden slot 32 is NOT mislabeled"
        );
    }
}

/// R17.9-03 [P2]: Partial in-place hidden deck transform (`DMF_108`) uses `drop_deck_known_side_in_place`
/// (`DeckEnds::forget`, not `DeckEnds::leave`) so transforming top spell `A` in place MUST NOT falsely
/// promote the 2nd card (exempt minion `B`) to `Top` (tested on both Me & Opp sides, plus leave-deck positive control).
#[test]
fn r17_9_03_in_place_partial_deck_transform_never_promotes_second_card_to_top() {
    use hm_contract::types::{DeckPosition, DeckPositionNamed};

    let seq1 = std::num::NonZeroI64::new(1).expect("nz");
    let make_cards = || {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut yeti = minion("CS2_182", 90, 4, 4, 5, &[], &[]);
        yeti.collectible = true;
        let mut lunacy = spell("DMF_108", 61_587, 2, Some("ARCANE"), &[]);
        lunacy.collectible = true;
        vec![fb, yeti, lunacy]
    };

    for is_mine in [true, false] {
        let ctrl = if is_mine { 1 } else { 2 };
        let (mut t, mut p) = started_tracker(make_cards());
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                &format!(
                    "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value={ctrl}"
                ),
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.0950000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=21 CardID=",
                &format!(
                    "D 12:00:00.0950000 GameState.DebugPrintPower() -     tag=CONTROLLER value={ctrl}"
                ),
                "D 12:00:00.0950000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        // Place minion 21 on Top first, then place spell 20 on Top -> 20 is #1 (Top), 21 is #2 (NOT Top)!
        t.feed_power_events(
            &[
                PowerEvent::DeckEdge {
                    entity_id: 21,
                    controller: ctrl,
                    card_id: "CS2_182".into(),
                    edge: DeckPositionNamed::Top,
                    observed_cost: None,
                    dredged: false,
                },
                PowerEvent::DeckEdge {
                    entity_id: 20,
                    controller: ctrl,
                    card_id: "CS2_029".into(),
                    edge: DeckPositionNamed::Top,
                    observed_cost: None,
                    dredged: false,
                },
            ],
            false,
            true,
        );
        let top_entities = |tracker: &Tracker| -> Vec<(Option<i64>, Option<DeckPosition>)> {
            if is_mine {
                tracker
                    .deck_vm()
                    .map(|vm| {
                        vm.top_known
                            .into_iter()
                            .map(|k| (k.entity_id, k.position))
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                tracker
                    .opp_vm()
                    .deck_known
                    .into_iter()
                    .filter(|k| {
                        matches!(
                            k.position,
                            Some(
                                DeckPosition::Named(DeckPositionNamed::Top)
                                    | DeckPosition::Index(1)
                            )
                        )
                    })
                    .map(|k| (k.entity_id, k.position))
                    .collect()
            }
        };
        assert!(
            top_entities(&t).iter().any(|(eid, _)| *eid == Some(20))
                && top_entities(&t).iter().all(|(eid, _)| *eid != Some(21)),
            "R17.9-03 precondition (is_mine={is_mine}): 20 must be Top and 21 must NOT be Top: {:?}",
            top_entities(&t)
        );
        // Cast hidden partial deck transform `DMF_108` transforming spell 20 in place (minion 21 is exempt!).
        t.feed_power_events(
            &[PowerEvent::DeckTransformTarget {
                entity_id: 20,
                controller: ctrl,
                source: 60,
                source_card_id: "DMF_108".into(),
                play_seq: seq1,
                face_revealed: false,
            }],
            false,
            true,
        );
        assert!(
            top_entities(&t).iter().all(|(eid, _)| *eid != Some(21)),
            "R17.9-03 (is_mine={is_mine}): in-place DMF_108 transform of top spell 20 MUST NOT promote 2nd card 21 to Top: {:?}",
            top_entities(&t)
        );
    }

    // Contrast positive control: when top card 20 ACTUALLY leaves deck (DECK -> HAND), 2nd card 21 IS promoted to Top!
    {
        let (mut t, mut p) = started_tracker(make_cards());
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.0950000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=21 CardID=",
                "D 12:00:00.0950000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.0950000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.feed_power_events(
            &[
                PowerEvent::DeckEdge {
                    entity_id: 21,
                    controller: 1,
                    card_id: "CS2_182".into(),
                    edge: DeckPositionNamed::Top,
                    observed_cost: None,
                    dredged: false,
                },
                PowerEvent::DeckEdge {
                    entity_id: 20,
                    controller: 1,
                    card_id: "CS2_029".into(),
                    edge: DeckPositionNamed::Top,
                    observed_cost: None,
                    dredged: false,
                },
            ],
            false,
            true,
        );
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:01.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=20 CardID=CS2_029",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        assert!(
            t.deck_vm()
                .expect("dvm")
                .top_known
                .iter()
                .any(|k| k.entity_id == Some(21)),
            "R17.9-03 positive control: drawing top card 20 out of deck MUST still promote 21 to Top"
        );
    }
}

/// R17.10-01 & R17.10-02 [P0/P1]:
/// - Part A: Hidden `ControlChange` (`card_id == ""`, `HAND`) MUST NOT drop `opp_vm().deck_known` or Beatrix
///   (World A == World B == World C); subsequent `SHOW_ENTITY` (`Reveal` in my hand) cleanly drops both!
/// - Part B: Anonymous `HAND -> REMOVEDFROMGAME` and cross-side anonymous `HAND(2) -> SETASIDE(1)`
///   MUST NOT drop `opp_vm().deck_known` or Beatrix (World A == World B == World C).
/// - Part C: Public `opp -> me` `DECK -> DECK` transfer, merged anonymous cross-side steal
///   (`HAND`/`DECK -> HAND`/`DECK`), and my-hand `Reveal` all clear `opp_known_shuffled_targets`
///   so a later Kingslayers whiff NEVER mislabels an unrelated hidden opp hand slot!
#[test]
fn r17_10_01_02_hidden_control_change_anon_removed_and_cross_side_steal_zero_leak() {
    use hm_contract::types::DeckKnownSource;

    let setup_opp_deck_and_beatrix = || {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut yeti = minion("CS2_182", 90, 4, 4, 5, &[], &[]);
        yeti.collectible = true;
        let (mut t, mut p) = started_tracker(vec![fb, yeti]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1050000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                "D 12:00:00.1050000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1050000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=89 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1150000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=201 CardID=",
                "D 12:00:00.1150000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1150000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(81, 2, "CS2_029", DeckKnownSource::Reveal, None);
        t.feed_power_events(
            &[PowerEvent::BeatrixDeckCopies {
                source: 50,
                controller: 2,
                copies: vec![(201, Some("CS2_182".into()))],
            }],
            false,
            true,
        );
        (t, p)
    };

    // Part A: Hidden ControlChange (opp HAND -> my HAND, card_id == "") must be 100% World A == B == C,
    // and subsequent SHOW_ENTITY (Reveal in my HAND) cleanly drops both deck_known & Beatrix!
    {
        let run_hidden_cc = |target_eid: i64| {
            let (mut t, mut p) = setup_opp_deck_and_beatrix();
            feed_raw(
                &mut t,
                &mut p,
                &[
                    &format!(
                        "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={target_eid} tag=ZONE value=HAND"
                    ),
                    "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            t.feed_power_events(
                &[PowerEvent::ControlChange {
                    entity_id: target_eid,
                    card_id: String::new(),
                    from_controller: 2,
                    to_controller: 1,
                    zone: "HAND".into(),
                }],
                false,
                true,
            );
            let snapshot = t.opp_vm().deck_known;
            (snapshot, t)
        };
        let (dk_81, mut t_81) = run_hidden_cc(81);
        let (dk_201, mut t_201) = run_hidden_cc(201);
        let (dk_82, _) = run_hidden_cc(82);
        assert_eq!(
            dk_81, dk_82,
            "R17.10-01 Part A: hidden ControlChange on deck_known 81 vs unknown 82 must keep identical opp_vm().deck_known"
        );
        assert_eq!(
            dk_201, dk_82,
            "R17.10-01 Part A: hidden ControlChange on Beatrix 201 vs unknown 82 must keep identical opp_vm().deck_known"
        );
        assert!(
            dk_81.iter().any(|k| k.card_id == "CS2_029")
                && dk_81.iter().any(|k| k.card_id == "CS2_182"),
            "R17.10-01 Part A: both CS2_029 and Beatrix CS2_182 must remain retained before SHOW_ENTITY: {dk_81:?}"
        );
        // Public Reveal in MY hand cleanly drops both!
        t_81.feed_power_events(
            &[PowerEvent::Reveal {
                deck_observation: Default::default(),
                entity_id: 81,
                card_id: "CS2_029".into(),
                controller: 1,
                zone: "HAND".into(),
                premium: 0,
                creator_dbf_id: None,
                creator_card_id: None,
                identity_changed: None,
            }],
            false,
            true,
        );
        assert!(
            t_81.opp_vm().deck_known.iter().all(|k| k.card_id != "CS2_029"),
            "R17.10-01 Part A: SHOW_ENTITY Reveal in my HAND must cleanly drop stolen deck_known 81"
        );
        t_201.feed_power_events(
            &[PowerEvent::Reveal {
                deck_observation: Default::default(),
                entity_id: 201,
                card_id: "CS2_182".into(),
                controller: 1,
                zone: "HAND".into(),
                premium: 0,
                creator_dbf_id: None,
                creator_card_id: None,
                identity_changed: None,
            }],
            false,
            true,
        );
        assert!(
            t_201
                .opp_vm()
                .deck_known
                .iter()
                .all(|k| k.card_id != "CS2_182"),
            "R17.10-01 Part A: SHOW_ENTITY Reveal in my HAND must cleanly drop stolen Beatrix 201"
        );
    }

    // Part B: Anonymous HAND -> REMOVEDFROMGAME (B1) and cross-side anonymous HAND(2) -> SETASIDE(1) (B2)
    // must keep opp_vm().deck_known (both deck_known 81 and Beatrix 201) 100% identical across World A/B/C!
    for cross_side_setaside in [false, true] {
        let run_anon_exit = |target_eid: i64| {
            let (mut t, mut p) = setup_opp_deck_and_beatrix();
            feed_raw(
                &mut t,
                &mut p,
                &[
                    &format!(
                        "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={target_eid} tag=ZONE value=HAND"
                    ),
                    "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            if cross_side_setaside {
                let mut p2 = PowerLogParser::new();
                let _ = ranked_header(&mut p2);
                let mut ev = scenario::lines(
                    &mut p2,
                    &format!("+{target_eid}\n:p=1\n:z=SETASIDE\n@1 STEP=MAIN_ACTION"),
                )
                .into_iter()
                .find(
                    |e| matches!(e, PowerEvent::Zone { entity_id, .. } if *entity_id == target_eid),
                )
                .expect("base Zone");
                if let PowerEvent::Zone {
                    card_id,
                    controller,
                    from_controller,
                    from,
                    to,
                    setup_phase,
                    during_mulligan,
                    ..
                } = &mut ev
                {
                    card_id.clear();
                    *controller = 1;
                    *from_controller = Some(2);
                    *from = "HAND".into();
                    *to = "SETASIDE".into();
                    *setup_phase = false;
                    *during_mulligan = false;
                }
                t.feed_power_events(&[ev], false, true);
            } else {
                feed_raw(
                    &mut t,
                    &mut p,
                    &[
                        &format!(
                            "D 12:00:02.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={target_eid} tag=ZONE value=REMOVEDFROMGAME"
                        ),
                        "D 12:00:02.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                    ],
                );
            }
            t.opp_vm().deck_known
        };
        let dk_81 = run_anon_exit(81);
        let dk_201 = run_anon_exit(201);
        let dk_82 = run_anon_exit(82);
        assert_eq!(
            dk_81, dk_82,
            "R17.10-01 Part B (cross_side_setaside={cross_side_setaside}): deck_known 81 vs unknown 82 must match"
        );
        assert_eq!(
            dk_201, dk_82,
            "R17.10-01 Part B (cross_side_setaside={cross_side_setaside}): Beatrix 201 vs unknown 82 must match"
        );
        assert!(
            dk_81.iter().any(|k| k.card_id == "CS2_029")
                && dk_81.iter().any(|k| k.card_id == "CS2_182"),
            "R17.10-01 Part B (cross_side_setaside={cross_side_setaside}): both CS2_029 & Beatrix CS2_182 retained"
        );
    }

    // Part C (R17.10-02): Public opp->me DECK->DECK transfer, merged anonymous cross-side steals,
    // and my-hand Reveal all clear `opp_known_shuffled_targets` without mislabeling unrelated hidden opp slot 32!
    let setup_kingslayers = || {
        let mut llane = minion("TIME_875t", 91_110, 4, 4, 4, &[], &[]);
        llane.name = "莱恩国王".into();
        let mut weapon = card("TIME_875t1", 91_111, "WEAPON");
        weapon.attack = Some(3);
        weapon.durability = Some(2);
        let (mut t, mut p) = started_tracker(vec![llane, weapon]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=31 CardID=TIME_875t",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.0500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=31 tag=ZONE value=DECK",
                "D 12:00:01.0600000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=32 CardID=",
                "D 12:00:01.0600000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.0600000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=40 CardID=TIME_875t1",
                "D 12:00:01.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:01.1000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
                "D 12:00:01.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=50 CardID=",
                "D 12:00:01.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:01.1200000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                "D 12:00:01.2100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=4",
            ],
        );
        (t, p)
    };
    let whiff = |t: &mut Tracker, p: &mut PowerLogParser| {
        feed_raw(
            t,
            p,
            &[
                "D 12:00:05.4000000 GameState.DebugPrintPower() - BLOCK_START BlockType=TRIGGER Entity=40 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
                "D 12:00:05.4000000 GameState.DebugPrintPower() -     SUB_SPELL_START - SpellPrefabGUID=TIME_875t1_Kingslayers_Trigger_Super:1234 Source=40 TargetCount=0",
                "D 12:00:05.4000000 GameState.DebugPrintPower() -         TAG_CHANGE Entity=50 tag=ZONE value=HAND",
                "D 12:00:05.4000000 GameState.DebugPrintPower() -     SUB_SPELL_END",
                "D 12:00:05.4000000 GameState.DebugPrintPower() - BLOCK_END",
            ],
        );
    };

    // C1: Public opp->me DECK->DECK transfer (`transfer_deck_entity` public path)
    {
        let (mut t, mut p) = setup_kingslayers();
        feed_raw(
            &mut t,
            &mut p,
            &["D 12:00:01.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=32 tag=ZONE value=HAND"],
        );
        t.feed_power_events(
            &[PowerEvent::ControlChange {
                entity_id: 31,
                card_id: "TIME_875t".into(),
                from_controller: 2,
                to_controller: 1,
                zone: "DECK".into(),
            }],
            false,
            true,
        );
        whiff(&mut t, &mut p);
        assert_eq!(
            t.opp_vm()
                .hand
                .into_iter()
                .find(|c| c.entity_id == 32)
                .and_then(|c| c.card_id),
            None,
            "R17.10-02 C1: public opp->me DECK->DECK transfer must remove TIME_875t so 32 is NOT mislabeled"
        );
    }

    // C2: Merged anonymous cross-side steals (opp DECK/HAND -> my HAND/DECK), World A vs B symmetry
    for (from_zone, to_zone) in [("DECK", "HAND"), ("HAND", "HAND"), ("HAND", "DECK")] {
        let run_merged_steal = |stolen: i64, survivor: i64| {
            let (mut t, mut p) = setup_kingslayers();
            if from_zone == "HAND" {
                feed_raw(
                    &mut t,
                    &mut p,
                    &[
                        &format!(
                            "D 12:00:01.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={stolen} tag=ZONE value=HAND"
                        ),
                        &format!(
                            "D 12:00:01.3100000 GameState.DebugPrintPower() - TAG_CHANGE Entity={survivor} tag=ZONE value=HAND"
                        ),
                    ],
                );
            } else {
                feed_raw(
                    &mut t,
                    &mut p,
                    &[&format!(
                        "D 12:00:01.3100000 GameState.DebugPrintPower() - TAG_CHANGE Entity={survivor} tag=ZONE value=HAND"
                    )],
                );
            }
            let mut p2 = PowerLogParser::new();
            let _ = ranked_header(&mut p2);
            let mut ev = scenario::lines(
                &mut p2,
                &format!("+{stolen}\n:p=1\n:z={to_zone}\n@1 STEP=MAIN_ACTION"),
            )
            .into_iter()
            .find(|e| matches!(e, PowerEvent::Zone { entity_id, .. } if *entity_id == stolen))
            .expect("base Zone");
            if let PowerEvent::Zone {
                card_id,
                controller,
                from_controller,
                from,
                to,
                setup_phase,
                during_mulligan,
                ..
            } = &mut ev
            {
                card_id.clear();
                *controller = 1;
                *from_controller = Some(2);
                *from = from_zone.into();
                *to = to_zone.into();
                *setup_phase = false;
                *during_mulligan = false;
            }
            t.feed_power_events(&[ev], false, true);
            whiff(&mut t, &mut p);
            t.opp_vm()
                .hand
                .into_iter()
                .find(|c| c.entity_id == survivor)
                .and_then(|c| c.card_id)
        };
        assert_eq!(
            (run_merged_steal(31, 32), run_merged_steal(32, 31)),
            (None, None),
            "R17.10-02 C2 ({from_zone}->{to_zone}): merged anonymous cross-side steal must clear opp_known_shuffled_targets symmetrically"
        );
    }

    // C3: Direct my-hand Reveal (`controller: 1, zone: "HAND"`) clears `opp_known_shuffled_targets`
    // so unrelated hidden opp hand slot 32 is NEVER mislabeled!
    {
        let (mut t, mut p) = setup_kingslayers();
        feed_raw(
            &mut t,
            &mut p,
            &["D 12:00:01.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=32 tag=ZONE value=HAND"],
        );
        t.feed_power_events(
            &[PowerEvent::Reveal {
                deck_observation: Default::default(),
                entity_id: 31,
                card_id: "TIME_875t".into(),
                controller: 1,
                zone: "HAND".into(),
                premium: 0,
                creator_dbf_id: None,
                creator_card_id: None,
                identity_changed: None,
            }],
            false,
            true,
        );
        whiff(&mut t, &mut p);
        assert_eq!(
            t.opp_vm()
                .hand
                .into_iter()
                .find(|c| c.entity_id == 32)
                .and_then(|c| c.card_id),
            None,
            "R17.10-01/02 C3: my-hand Reveal of TIME_875t must remove opp_known_shuffled_targets so 32 is NOT mislabeled"
        );
    }
}

/// R17.11-01, R17.11-02 & R17.11-03 [P0/P1]:
/// - Part 1 (`R17.11-01`): Direct cross-side anonymous `DECK(2) -> SETASIDE|SECRET|REMOVEDFROMGAME(1)`
///   and post-steal `DECK(1) -> SETASIDE|SECRET|REMOVEDFROMGAME(1)` preserve `deck_known.opp` & Bottom badges
///   symmetrically in World A vs World B, clear Top symmetrically, clear deck cost, and increment `opp_hidden_non_top_exits`.
/// - Part 2 (`R17.11-02`): Raw `PowerLogParser` `HIDE_ENTITY` (`hidden_in_deck = true`) followed by
///   `DECK -> REMOVEDFROMGAME` or cross-side `DECK(2) -> DECK(1)|SETASIDE(1)|REMOVEDFROMGAME(1)` emits `card_id == ""`
///   (zero leak of `TIME_875t` / `TOY_879t`), while `SHOW_ENTITY` + `REMOVEDFROMGAME` still emits `"TIME_875t"`.
/// - Part 3 (`R17.11-03`): Stolen my Beatrix copy anonymously returning to `HAND|SETASIDE|SECRET`,
///   and opp Beatrix copy moving directly cross-side `DECK(2) -> REMOVEDFROMGAME(1)`, both remain retained symmetrically.
#[test]
fn r17_11_01_02_03_cross_side_deck_exits_raw_parser_and_beatrix_zero_leak() {
    use hm_contract::types::{DeckKnownSource, DeckPosition, DeckPositionNamed};

    // Part 1A (R17.11-01): Direct cross-side anonymous DECK(2) -> SETASIDE|SECRET|REMOVEDFROMGAME(1)
    for dest in ["SETASIDE", "SECRET", "REMOVEDFROMGAME"] {
        let run_direct_cross = |target_eid: i64| {
            let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
            fb.collectible = true;
            let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
            frost.collectible = true;
            let (mut t, mut p) = started_tracker(vec![fb, frost]);
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                    "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.1050000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                    "D 12:00:00.1050000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:00.1050000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=83 CardID=",
                    "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.1150000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=89 CardID=",
                    "D 12:00:00.1150000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:00.1150000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            t.feed_power_events(
                &[
                    PowerEvent::DeckEdge {
                        entity_id: 81,
                        controller: 2,
                        card_id: "CS2_029".into(),
                        edge: DeckPositionNamed::Bottom,
                        observed_cost: Some(4),
                        dredged: false,
                    },
                    PowerEvent::DeckEdge {
                        entity_id: 83,
                        controller: 2,
                        card_id: "CS2_024".into(),
                        edge: DeckPositionNamed::Top,
                        observed_cost: None,
                        dredged: false,
                    },
                ],
                false,
                true,
            );
            t.cs.entity_cost.insert(81, 4);

            let mut p2 = PowerLogParser::new();
            let _ = ranked_header(&mut p2);
            let mut ev = scenario::lines(
                &mut p2,
                &format!("+{target_eid}\n:p=1\n:z={dest}\n@1 STEP=MAIN_ACTION"),
            )
            .into_iter()
            .find(|e| matches!(e, PowerEvent::Zone { entity_id, .. } if *entity_id == target_eid))
            .expect("base Zone");
            if let PowerEvent::Zone {
                card_id,
                controller,
                from_controller,
                from,
                to,
                setup_phase,
                during_mulligan,
                ..
            } = &mut ev
            {
                card_id.clear();
                *controller = 1;
                *from_controller = Some(2);
                *from = "DECK".into();
                *to = dest.into();
                *setup_phase = false;
                *during_mulligan = false;
            }
            t.feed_power_events(&[ev], false, true);
            assert!(
                t.cs.pending_deck_exit.get(&target_eid).is_some_and(|p| p.opp),
                "R17.11-01 ({dest}): direct cross-side anonymous opp exit must record pending_deck_exit.opp"
            );
            assert_eq!(
                t.cs.history
                    .deck_known
                    .opp
                    .get(&81)
                    .map(|e| e.hidden_left_deck),
                Some(target_eid == 81),
                "R17.11-01 ({dest}): 81 must set hidden_left_deck iff 81 left deck"
            );
            (
                t.opp_vm().deck_known,
                t.cs.entity_cost.get(&target_eid).copied(),
            )
        };
        let (dk_a, cost_a) = run_direct_cross(81);
        let (dk_b, cost_b) = run_direct_cross(82);
        assert_eq!(
            dk_a, dk_b,
            "R17.11-01 Part 1A ({dest}): direct cross-side DECK(2)->{dest}(1) of Bottom 81 vs unknown 82 must keep identical opp_vm().deck_known"
        );
        assert_eq!((cost_a, cost_b), (None, None));
        assert!(
            dk_a.iter().any(|k| {
                k.entity_id == Some(81)
                    && k.card_id == "CS2_029"
                    && k.position == Some(DeckPosition::Named(DeckPositionNamed::Bottom))
            }),
            "R17.11-01 Part 1A ({dest}): Bottom badge on 81 MUST be preserved (never leave): {dk_a:?}"
        );
        assert!(
            dk_a.iter()
                .any(|k| k.entity_id == Some(83) && k.card_id == "CS2_024" && k.position.is_none()),
            "R17.11-01 Part 1A ({dest}): Top badge on 83 must be symmetrically cleared: {dk_a:?}"
        );
    }

    // Part 1B (R17.11-01): Post-steal DECK(2)->DECK(1) followed by anonymous DECK(1)->SETASIDE|SECRET|REMOVEDFROMGAME(1)
    for dest in ["SETASIDE", "SECRET", "REMOVEDFROMGAME"] {
        let run_post_steal_exit = |target_eid: i64| {
            let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
            fb.collectible = true;
            let (mut t, mut p) = started_tracker(vec![fb]);
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                    "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.1050000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                    "D 12:00:00.1050000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:00.1050000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=89 CardID=",
                    "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            t.note_deck_known(81, 2, "CS2_029", DeckKnownSource::Reveal, None);
            // Hidden DECK(2) -> DECK(1) steal, then anonymous DECK(1) -> dest(1)
            feed_raw(
                &mut t,
                &mut p,
                &[
                    &format!(
                        "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={target_eid} tag=CONTROLLER value=1"
                    ),
                    &format!(
                        "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity={target_eid} tag=ZONE value={dest}"
                    ),
                    "D 12:00:01.1000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            t.opp_vm().deck_known
        };
        let dk_a = run_post_steal_exit(81);
        let dk_b = run_post_steal_exit(82);
        assert_eq!(
            dk_a, dk_b,
            "R17.11-01 Part 1B ({dest}): post-steal DECK(1)->{dest}(1) of 81 vs 82 must keep identical opp_vm().deck_known"
        );
        assert!(
            dk_a.iter().any(|k| k.card_id == "CS2_029"),
            "R17.11-01 Part 1B ({dest}): deck_known.opp 81 must NOT be dropped by anonymous DECK(1)->{dest}(1): {dk_a:?}"
        );
    }

    // Part 2 (R17.11-02): Real PowerLogParser raw log stream tests!
    {
        // 2A: HIDE_ENTITY in opp DECK + TAG_CHANGE ZONE=REMOVEDFROMGAME MUST emit card_id == "" (never TIME_875t),
        // AND keep opp_vm().deck_known symmetric across World A (31) vs World B (32)!
        let run_raw_removed = |removed_eid: i64| {
            let mut llane = minion("TIME_875t", 91_110, 4, 4, 4, &[], &[]);
            llane.name = "莱恩国王".into();
            let (mut t, mut p) = started_tracker(vec![llane]);
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:00.9000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=31 CardID=TIME_875t",
                    "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:01.0500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=31 tag=ZONE value=DECK",
                    "D 12:00:01.0600000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=32 CardID=",
                    "D 12:00:01.0600000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:01.0600000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:01.0700000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=33 CardID=",
                    "D 12:00:01.0700000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:01.0700000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:01.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            let mut evs = Vec::new();
            for line in [
                format!(
                    "D 12:00:02.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={removed_eid} tag=ZONE value=REMOVEDFROMGAME"
                ),
                "D 12:00:02.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION"
                    .to_string(),
            ] {
                p.handle_line_into(&line, &mut evs);
            }
            let zone_ev = evs
                .iter()
                .find(|e| matches!(e, PowerEvent::Zone { entity_id, to, .. } if *entity_id == removed_eid && to == "REMOVEDFROMGAME"))
                .expect("raw parser must emit Zone REMOVEDFROMGAME");
            if let PowerEvent::Zone { card_id, .. } = zone_ev {
                assert!(
                    card_id.is_empty(),
                    "R17.11-02 2A: raw PowerLogParser MUST hide hidden_in_deck card_id on DECK->REMOVEDFROMGAME, got {card_id:?}"
                );
            }
            t.feed_power_events(&evs, false, true);
            t.opp_vm().deck_known
        };
        let dk_31 = run_raw_removed(31);
        let dk_32 = run_raw_removed(32);
        assert_eq!(
            dk_31, dk_32,
            "R17.11-02 2A: raw DECK->REMOVEDFROMGAME of hidden TIME_875t 31 vs unknown 32 must stay identical"
        );
        assert!(
            dk_31.iter().any(|k| k.card_id == "TIME_875t"),
            "R17.11-02 2A: TIME_875t must stay retained in opp_vm().deck_known: {dk_31:?}"
        );

        // 2B: Raw PowerLogParser cross-side DECK(2)->DECK(1)->SETASIDE(1), direct merged DECK(2)->SETASIDE(1),
        // and direct merged DECK(2)->REMOVEDFROMGAME(1) on HIDE_ENTITY TOY_879t MUST emit card_id == ""!
        for case in 0u8..3 {
            let mut p = PowerLogParser::new();
            let _ = ranked_header(&mut p);
            let mut sink = Vec::new();
            for line in [
                "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=100 CardID=TOY_879t",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.0500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=100 tag=ZONE value=DECK",
                "D 12:00:01.1000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ] {
                p.handle_line_into(line, &mut sink);
            }
            let lines: Vec<&str> = match case {
                0 => vec![
                    // Cross-side DECK(2)->DECK(1) then DECK(1)->SETASIDE(1)
                    "D 12:00:02.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=100 tag=CONTROLLER value=1",
                    "D 12:00:02.0100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=100 tag=ZONE value=SETASIDE",
                    "D 12:00:02.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
                1 => vec![
                    // Direct cross-side merged SHOW_ENTITY(CardID=) DECK(2)->DECK(1) then DECK(1)->REMOVEDFROMGAME(1)
                    "D 12:00:02.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=100 CardID=",
                    "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                    "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:02.0100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=100 tag=ZONE value=REMOVEDFROMGAME",
                    "D 12:00:02.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
                _ => vec![
                    // Direct cross-side merged SHOW_ENTITY(CardID=) DECK(2)->SETASIDE(1)
                    "D 12:00:02.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=100 CardID=",
                    "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                    "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=ZONE value=SETASIDE",
                    "D 12:00:02.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            };
            let mut evs = Vec::new();
            for line in lines {
                p.handle_line_into(line, &mut evs);
            }
            let expected_zone = if case == 1 {
                "REMOVEDFROMGAME"
            } else {
                "SETASIDE"
            };
            let mut saw_zone = false;
            for e in &evs {
                match e {
                    PowerEvent::Zone {
                        entity_id: 100,
                        card_id,
                        to,
                        ..
                    } => {
                        assert!(
                            card_id.is_empty(),
                            "R17.11-02 / R17.12-03 2B (case={case}): raw PowerLogParser MUST NOT leak TOY_879t on Zone: {e:?}"
                        );
                        if to == expected_zone {
                            saw_zone = true;
                        }
                    }
                    PowerEvent::ControlChange {
                        entity_id: 100,
                        card_id,
                        ..
                    } => {
                        assert!(
                            card_id.is_empty(),
                            "R17.11-02 / R17.12-03 2B (case={case}): raw PowerLogParser MUST NOT leak TOY_879t on ControlChange: {e:?}"
                        );
                    }
                    _ => {}
                }
            }
            assert!(
                saw_zone,
                "R17.11-02 / R17.12-03 2B (case={case}): expected Zone event reaching {expected_zone} for entity 100, got: {evs:?}"
            );
        }

        // 2C positive control: SHOW_ENTITY with real CardID before REMOVEDFROMGAME STILL emits TIME_875t!
        let mut p = PowerLogParser::new();
        let _ = ranked_header(&mut p);
        let mut sink = Vec::new();
        for line in [
            "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=31 CardID=TIME_875t",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:01.0500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=31 tag=ZONE value=DECK",
            "D 12:00:01.1000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ] {
            p.handle_line_into(line, &mut sink);
        }
        let mut evs = Vec::new();
        for line in [
            "D 12:00:02.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=31 CardID=TIME_875t",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=ZONE value=REMOVEDFROMGAME",
            "D 12:00:02.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ] {
            p.handle_line_into(line, &mut evs);
        }
        assert!(
            evs.iter().any(|e| matches!(
                e,
                PowerEvent::Zone {
                    entity_id: 31,
                    card_id,
                    to,
                    ..
                } if card_id == "TIME_875t" && to == "REMOVEDFROMGAME"
            )),
            "R17.11-02 2C positive control: SHOW_ENTITY + REMOVEDFROMGAME must emit TIME_875t: {evs:?}"
        );
    }

    // Part 3A (R17.11-03): My Beatrix copy hidden-stolen DECK(1)->DECK(2), then anonymously returning
    // to my HAND|SETASIDE|SECRET remains retained symmetrically until public SHOW_ENTITY!
    for dest in ["HAND", "SETASIDE", "SECRET"] {
        let run_my_beatrix_return = |target_eid: i64| {
            let mut beatrix = minion("JAIL_397", 120_100, 6, 6, 6, &[], &[]);
            beatrix.collectible = true;
            let mut yeti = minion("CS2_182", 90, 4, 4, 5, &[], &[]);
            yeti.collectible = true;
            let (mut t, mut p) = started_tracker(vec![beatrix, yeti]);
            let code = encode_deckstring(&DeckDefinition {
                format: 2,
                heroes: vec![637],
                cards: vec![(90, 1)],
                sideboards: vec![],
            })
            .expect("deckstring");
            t.set_active_deck(&code).expect("set_active_deck");
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:00.0800000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=50 CardID=JAIL_397",
                    "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                    "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
                    "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
                    "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=21 CardID=",
                    "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                    "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.0950000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=201 CardID=",
                    "D 12:00:00.0950000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                    "D 12:00:00.0950000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            t.feed_power_events(
                &[PowerEvent::BeatrixDeckCopies {
                    source: 50,
                    controller: 1,
                    copies: vec![(201, Some("CS2_182".into()))],
                }],
                false,
                true,
            );
            // Hidden steal DECK(1) -> DECK(2)
            t.feed_power_events(
                &[PowerEvent::ControlChange {
                    entity_id: target_eid,
                    card_id: String::new(),
                    from_controller: 1,
                    to_controller: 2,
                    zone: "DECK".into(),
                }],
                false,
                true,
            );
            // Anonymous return DECK(2) -> dest(1)
            let mut p2 = PowerLogParser::new();
            let _ = ranked_header(&mut p2);
            let mut ret = scenario::lines(
                &mut p2,
                &format!("+{target_eid}\n:p=1\n:z={dest}\n@1 STEP=MAIN_ACTION"),
            )
            .into_iter()
            .find(|e| matches!(e, PowerEvent::Zone { entity_id, .. } if *entity_id == target_eid))
            .expect("base Zone");
            if let PowerEvent::Zone {
                card_id,
                controller,
                from_controller,
                from,
                to,
                setup_phase,
                during_mulligan,
                ..
            } = &mut ret
            {
                card_id.clear();
                *controller = 1;
                *from_controller = Some(2);
                *from = "DECK".into();
                *to = dest.into();
                *setup_phase = false;
                *during_mulligan = false;
            }
            t.feed_power_events(&[ret], false, true);
            let targets = t
                .card_related_context(
                    "JAIL_397",
                    Some(&CardQueryContext {
                        side: MatchSide::Me,
                        entity_id: Some(50),
                        match_started_at: t.match_started_at().unwrap(),
                    }),
                )
                .highlight
                .map(|h| h.targets)
                .unwrap_or_default();
            (targets, t)
        };
        let (hl_201, mut t_201) = run_my_beatrix_return(201);
        let (hl_21, _) = run_my_beatrix_return(21);
        assert_eq!(
            hl_201, hl_21,
            "R17.11-03 Part 3A ({dest}): anonymous return of stolen my Beatrix 201 vs unknown 21 must match"
        );
        assert!(
            hl_201.iter().any(|k| k.entity_id == Some(201)),
            "R17.11-03 Part 3A ({dest}): Beatrix 201 must stay retained before SHOW_ENTITY: {hl_201:?}"
        );
        // Public SHOW_ENTITY in dest cleanly drops Beatrix 201!
        t_201.feed_power_events(
            &[PowerEvent::Reveal {
                deck_observation: Default::default(),
                entity_id: 201,
                card_id: "CS2_182".into(),
                controller: 1,
                zone: dest.into(),
                premium: 0,
                creator_dbf_id: None,
                creator_card_id: None,
                identity_changed: None,
            }],
            false,
            true,
        );
        let after_reveal = t_201
            .card_related_context(
                "JAIL_397",
                Some(&CardQueryContext {
                    side: MatchSide::Me,
                    entity_id: Some(50),
                    match_started_at: t_201.match_started_at().unwrap(),
                }),
            )
            .highlight
            .map(|h| h.targets)
            .unwrap_or_default();
        assert!(
            after_reveal.iter().all(|k| k.entity_id != Some(201)),
            "R17.11-03 Part 3A ({dest}): public SHOW_ENTITY must drop returned Beatrix 201: {after_reveal:?}"
        );
    }

    // Part 3B (R17.11-03): Opp Beatrix copy direct cross-side DECK(2) -> REMOVEDFROMGAME(1)
    {
        let run_opp_beatrix_rfg = |target_eid: i64| {
            let mut yeti = minion("CS2_182", 90, 4, 4, 5, &[], &[]);
            yeti.collectible = true;
            let (mut t, mut p) = started_tracker(vec![yeti]);
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                    "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.1050000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=89 CardID=",
                    "D 12:00:00.1050000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:00.1050000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=201 CardID=",
                    "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            t.feed_power_events(
                &[PowerEvent::BeatrixDeckCopies {
                    source: 50,
                    controller: 2,
                    copies: vec![(201, Some("CS2_182".into()))],
                }],
                false,
                true,
            );
            let mut p2 = PowerLogParser::new();
            let _ = ranked_header(&mut p2);
            let mut ev = scenario::lines(
                &mut p2,
                &format!("+{target_eid}\n:p=1\n:z=REMOVEDFROMGAME\n@1 STEP=MAIN_ACTION"),
            )
            .into_iter()
            .find(|e| matches!(e, PowerEvent::Zone { entity_id, .. } if *entity_id == target_eid))
            .expect("base Zone");
            if let PowerEvent::Zone {
                card_id,
                controller,
                from_controller,
                from,
                to,
                setup_phase,
                during_mulligan,
                ..
            } = &mut ev
            {
                card_id.clear();
                *controller = 1;
                *from_controller = Some(2);
                *from = "DECK".into();
                *to = "REMOVEDFROMGAME".into();
                *setup_phase = false;
                *during_mulligan = false;
            }
            t.feed_power_events(&[ev], false, true);
            t.opp_vm().deck_known
        };
        let dk_201 = run_opp_beatrix_rfg(201);
        let dk_82 = run_opp_beatrix_rfg(82);
        assert_eq!(
            dk_201, dk_82,
            "R17.11-03 Part 3B: opp Beatrix 201 vs unknown 82 on direct DECK(2)->REMOVEDFROMGAME(1) must match"
        );
        assert!(
            dk_201.iter().any(|k| k.card_id == "CS2_182"),
            "R17.11-03 Part 3B: opp Beatrix 201 must stay retained: {dk_201:?}"
        );
    }
}

/// R17.11-04 & R17.11-05 [P1/P2]:
/// - Part 1 (`R17.11-04`): Hovering retained `TOY_879t` (`repackaged_box_details`) after hidden `ControlChange`,
///   cross-side anonymous `Zone`, or hidden opp in-hand transform keeps `[MIS_308, MIS_308]` in BOTH World A & B
///   (closing 1-bit hover side channel), while public `CHANGE_ENTITY` clears old box identity and public
///   my-hand `SHOW_ENTITY` refreshes `boxed.controller` to `Me`.
/// - Part 2 (`R17.11-05`): Public cross-side `HAND(2) -> DECK(1)` cleans `opp_known_shuffled_targets`
///   (so Kingslayers whiff never mislabels unrelated hidden opp hand slot) AND cleans stale `deck_known.opp`.
#[test]
fn r17_11_04_05_repackaged_box_hover_and_public_hand_to_deck_cleanup() {
    // Part 1 (R17.11-04): TOY_879t hover 1-bit side channel closure
    let setup_box = || {
        let cards = vec![
            spell("TOY_879", 105_472, 7, None, &[]),
            spell("TOY_879t", 108_611, 2, None, &[]),
            minion("MIS_308", 108_980, 4, 4, 4, &[], &[]),
            spell("CS2_029", 315, 4, Some("FIRE"), &[]),
        ];
        let (mut t, mut p) = started_tracker(cards);
        feed_script(
            &mut t,
            &mut p,
            "+21 MIS_308\n:t=M\n:p=1\n:z=PLAY\n\
             +22 MIS_308\n:t=M\n:p=2\n:z=PLAY\n\
             +30 TOY_879\n:t=S\n:p=1\n:z=HAND\n\
             +99\n:p=2\n:z=DECK\n\
             +98\n:p=2\n:z=DECK\n\
             @1 STEP=MAIN_ACTION\n@1 TURN=7\n@2 CURRENT_PLAYER=1\n\
             >PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n\
             +100\n:p=2\n:z=DECK\n@100 DISPLAYED_CREATOR=30\n\
             ~100 TOY_879t\n:t=S\n:p=2\n:CREATOR=30\n:z=DECK\n\
             HIDE_ENTITY - Entity=100 tag=ZONE value=DECK\n\
             +101 MIS_308\n:t=M\n:p=2\n:CREATOR=30\n:z=SETASIDE\n@101 COPIED_FROM_ENTITY_ID=21\n@21 z=REMOVEDFROMGAME\n\
             +102 MIS_308\n:t=M\n:p=2\n:CREATOR=30\n:z=SETASIDE\n@102 COPIED_FROM_ENTITY_ID=22\n@22 z=REMOVEDFROMGAME\n\
             .\n@30 z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION",
        );
        (t, p)
    };
    let box_cards = |t: &Tracker, side: MatchSide| -> Option<Vec<String>> {
        let ctx = scenario::ctx(side, Some(100));
        t.card_related_context("TOY_879t", Some(&ctx))
            .dynamic
            .map(|d| d.cards.into_iter().map(|c| c.card_id).collect())
    };

    // 1A: Hidden ControlChange (DECK), cross-side anonymous Zone (DECK->SETASIDE), and hidden opp hand transform
    for mode in 0u8..3 {
        let run_box_world = |target_eid: i64| {
            let (mut t, mut p) = setup_box();
            match mode {
                0 => {
                    // Hidden ControlChange in DECK (opp -> me, card_id == "")
                    t.feed_power_events(
                        &[PowerEvent::ControlChange {
                            entity_id: target_eid,
                            card_id: String::new(),
                            from_controller: 2,
                            to_controller: 1,
                            zone: "DECK".into(),
                        }],
                        false,
                        true,
                    );
                }
                1 => {
                    // Cross-side anonymous Zone DECK(2) -> SETASIDE(1)
                    let mut p2 = PowerLogParser::new();
                    let _ = ranked_header(&mut p2);
                    let mut ev = scenario::lines(
                        &mut p2,
                        &format!("+{target_eid}\n:p=1\n:z=SETASIDE\n@1 STEP=MAIN_ACTION"),
                    )
                    .into_iter()
                    .find(|e| {
                        matches!(e, PowerEvent::Zone { entity_id, .. } if *entity_id == target_eid)
                    })
                    .expect("base Zone");
                    if let PowerEvent::Zone {
                        card_id,
                        controller,
                        from_controller,
                        from,
                        to,
                        setup_phase,
                        during_mulligan,
                        ..
                    } = &mut ev
                    {
                        card_id.clear();
                        *controller = 1;
                        *from_controller = Some(2);
                        *from = "DECK".into();
                        *to = "SETASIDE".into();
                        *setup_phase = false;
                        *during_mulligan = false;
                    }
                    t.feed_power_events(&[ev], false, true);
                }
                _ => {
                    // Hidden draw into opp HAND, then hidden in-hand transform (`identity_changed: Some(true), card_id: ""`)
                    feed_script(
                        &mut t,
                        &mut p,
                        &format!("@{target_eid} z=HAND\n@1 STEP=MAIN_ACTION"),
                    );
                    t.feed_power_events(
                        &[PowerEvent::Reveal {
                            deck_observation: Default::default(),
                            entity_id: target_eid,
                            card_id: String::new(),
                            controller: 2,
                            zone: "HAND".into(),
                            premium: 0,
                            creator_dbf_id: None,
                            creator_card_id: None,
                            identity_changed: Some(true),
                        }],
                        false,
                        true,
                    );
                }
            }
            (box_cards(&t, MatchSide::Opp), t, p)
        };
        let (wa, mut t_a, mut p_a) = run_box_world(100);
        let (wb, _, _) = run_box_world(99);
        assert_eq!(
            wa, wb,
            "R17.11-04 (mode={mode}): hovering retained TOY_879t MUST be identical in World A (100) vs World B (99)"
        );
        assert_eq!(
            wa,
            Some(vec!["MIS_308".to_string(), "MIS_308".to_string()]),
            "R17.11-04 (mode={mode}): retained TOY_879t hover must still show [MIS_308, MIS_308]"
        );

        if mode == 0 {
            // Positive control: drawing stolen 100 into my HAND with public SHOW_ENTITY refreshes boxed.controller to Me!
            feed_raw(
                &mut t_a,
                &mut p_a,
                &[
                    "D 12:00:02.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=100 CardID=TOY_879t",
                    "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                    "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                    "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
                    "D 12:00:02.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            assert_eq!(
                box_cards(&t_a, MatchSide::Me),
                Some(vec!["MIS_308".to_string(), "MIS_308".to_string()]),
                "R17.11-04 positive control: public SHOW_ENTITY in my HAND refreshes boxed.controller to Me"
            );
        }
        if mode == 2 {
            // Positive control: public CHANGE_ENTITY (`identity_changed: Some(true), card_id: "CS2_029"`) clears old box!
            t_a.feed_power_events(
                &[PowerEvent::Reveal {
                    deck_observation: Default::default(),
                    entity_id: 100,
                    card_id: "CS2_029".into(),
                    controller: 2,
                    zone: "HAND".into(),
                    premium: 0,
                    creator_dbf_id: None,
                    creator_card_id: None,
                    identity_changed: Some(true),
                }],
                false,
                true,
            );
            assert_eq!(
                box_cards(&t_a, MatchSide::Opp),
                None,
                "R17.11-04 positive control: public CHANGE_ENTITY must forget old box identity"
            );
        }
    }

    // Part 2 (R17.11-05): Public cross-side HAND(2) -> DECK(1) cleans opp_known_shuffled_targets AND stale deck_known.opp
    {
        let mut llane = minion("TIME_875t", 91_110, 4, 4, 4, &[], &[]);
        llane.name = "莱恩国王".into();
        let mut weapon = card("TIME_875t1", 91_111, "WEAPON");
        weapon.attack = Some(3);
        weapon.durability = Some(2);
        let (mut t, mut p) = started_tracker(vec![llane, weapon]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.9000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                "D 12:00:00.9100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=4",
                "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=31 CardID=TIME_875t",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.0500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=31 tag=ZONE value=DECK",
                "D 12:00:01.0600000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=32 CardID=",
                "D 12:00:01.0600000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.0600000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.0700000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=33 CardID=",
                "D 12:00:01.0700000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.0700000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=40 CardID=TIME_875t1",
                "D 12:00:01.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:01.1000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
                "D 12:00:01.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=50 CardID=",
                "D 12:00:01.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:01.1200000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                // Opp draws 31 & 32 hidden into opp HAND (31 retained in deck_known.opp & opp_known_shuffled_targets)
                "D 12:00:01.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=31 tag=ZONE value=HAND",
                "D 12:00:01.3100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=32 tag=ZONE value=HAND",
                "D 12:00:01.3500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        assert!(
            t.opp_vm().deck_known.iter().any(|k| k.card_id == "TIME_875t"),
            "R17.11-05 precondition: 31 is retained in deck_known.opp before public HAND(2)->DECK(1)"
        );

        // Public cross-side HAND(2) -> DECK(1) with card_id = "TIME_875t"
        let mut p2 = PowerLogParser::new();
        let _ = ranked_header(&mut p2);
        let mut ev = scenario::lines(&mut p2, "+31 TIME_875t\n:p=1\n:z=DECK\n@1 STEP=MAIN_ACTION")
            .into_iter()
            .find(|e| matches!(e, PowerEvent::Zone { entity_id: 31, .. }))
            .expect("base Zone");
        if let PowerEvent::Zone {
            card_id,
            controller,
            from_controller,
            from,
            to,
            setup_phase,
            during_mulligan,
            ..
        } = &mut ev
        {
            *card_id = "TIME_875t".into();
            *controller = 1;
            *from_controller = Some(2);
            *from = "HAND".into();
            *to = "DECK".into();
            *setup_phase = false;
            *during_mulligan = false;
        }
        t.feed_power_events(&[ev], false, true);

        assert!(
            t.opp_vm()
                .deck_known
                .iter()
                .all(|k| k.card_id != "TIME_875t"),
            "R17.11-05: public HAND(2)->DECK(1) MUST drop stale deck_known.opp entry for 31: {:?}",
            t.opp_vm().deck_known
        );
        assert!(
            t.cs.history.deck_known.mine.contains_key(&31),
            "R17.11-05: public HAND(2)->DECK(1) must record 31 in deck_known.mine"
        );
        // Kingslayers whiff MUST NOT mislabel surviving hidden opp hand slot 32!
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:05.4000000 GameState.DebugPrintPower() - BLOCK_START BlockType=TRIGGER Entity=40 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
                "D 12:00:05.4000000 GameState.DebugPrintPower() -     SUB_SPELL_START - SpellPrefabGUID=TIME_875t1_Kingslayers_Trigger_Super:1234 Source=40 TargetCount=0",
                "D 12:00:05.4000000 GameState.DebugPrintPower() -         TAG_CHANGE Entity=50 tag=ZONE value=HAND",
                "D 12:00:05.4000000 GameState.DebugPrintPower() -     SUB_SPELL_END",
                "D 12:00:05.4000000 GameState.DebugPrintPower() - BLOCK_END",
            ],
        );
        assert_eq!(
            t.opp_vm()
                .hand
                .into_iter()
                .find(|c| c.entity_id == 32)
                .and_then(|c| c.card_id),
            None,
            "R17.11-05: public HAND(2)->DECK(1) must clear opp_known_shuffled_targets so 32 is NOT mislabeled"
        );
    }
}

/// R17.12-01..05 [P1/P2]:
/// - Part 1 (`R17.12-01`): Cross-side hidden steal of `TOY_879t` into my deck + my hidden `TSC_657`
///   deck transform MUST NOT clear `repackaged_boxes` identity (World A == World B hover `[MIS_308, MIS_308]`),
///   while later public reveal as a different face (`CS2_029`) clears it.
/// - Part 2 (`R17.12-02`): Raw `PowerLogParser` 2-step `ZONE=REMOVEDFROMGAME` + `CONTROLLER=1`
///   emits `ControlChange { zone: "REMOVEDFROMGAME", card_id: "" }` and preserves opp Beatrix copy symmetrically.
/// - Part 3 (`R17.12-04`): Same-side my anonymous non-top `DECK(1) -> SETASIDE|SECRET|REMOVEDFROMGAME(1)`
///   preserves `deck_known.mine` Bottom badge and my Beatrix highlight symmetrically (World A == B == C),
///   while known Top card leaving still drops Top.
/// - Part 4 (`R17.12-05`): (a) 2-step hidden steal + public `HAND(1) -> DECK(1)` (`from_controller: None`),
///   and (b) my `LiveDeckReveal::Confirmed` / `DeckEdge` (Dredge) / `Reveal(zone="DECK")` on stolen opp cards
///   all clean stale `deck_known.opp`, cross-side Beatrix copies, and `opp_known_shuffled_targets`.
#[test]
fn r17_12_01_to_05_micro_patches_world_a_vs_b_and_cleanup() {
    use hm_contract::types::{DeckKnownSource, DeckPosition, DeckPositionNamed};

    let seq1 = std::num::NonZeroI64::new(1).expect("nz");

    // Part 1 (R17.12-01): Cross-side steal of TOY_879t into my deck + my hidden TSC_657 transform
    {
        let run_box_tsc657 = |target_eid: i64| {
            let cards = vec![
                spell("TOY_879", 105_472, 7, None, &[]),
                spell("TOY_879t", 108_611, 2, None, &[]),
                minion("MIS_308", 108_980, 4, 4, 4, &[], &[]),
                spell("TSC_657", 72_657, 2, Some("FIRE"), &[]),
                spell("CS2_029", 315, 4, Some("FIRE"), &[]),
            ];
            let (mut t, mut p) = started_tracker(cards);
            feed_script(
                &mut t,
                &mut p,
                "+21 MIS_308\n:t=M\n:p=1\n:z=PLAY\n\
                 +22 MIS_308\n:t=M\n:p=2\n:z=PLAY\n\
                 +30 TOY_879\n:t=S\n:p=1\n:z=HAND\n\
                 +99\n:p=2\n:z=DECK\n\
                 +98\n:p=2\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION\n@1 TURN=7\n@2 CURRENT_PLAYER=1\n\
                 >PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n\
                 +100\n:p=2\n:z=DECK\n@100 DISPLAYED_CREATOR=30\n\
                 ~100 TOY_879t\n:t=S\n:p=2\n:CREATOR=30\n:z=DECK\n\
                 HIDE_ENTITY - Entity=100 tag=ZONE value=DECK\n\
                 +101 MIS_308\n:t=M\n:p=2\n:CREATOR=30\n:z=SETASIDE\n@101 COPIED_FROM_ENTITY_ID=21\n@21 z=REMOVEDFROMGAME\n\
                 +102 MIS_308\n:t=M\n:p=2\n:CREATOR=30\n:z=SETASIDE\n@102 COPIED_FROM_ENTITY_ID=22\n@22 z=REMOVEDFROMGAME\n\
                 .\n@30 z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION",
            );
            // Hidden steal target_eid from opp DECK -> my DECK, then my hidden TSC_657 transforms target_eid!
            t.feed_power_events(
                &[
                    PowerEvent::ControlChange {
                        entity_id: target_eid,
                        card_id: String::new(),
                        from_controller: 2,
                        to_controller: 1,
                        zone: "DECK".into(),
                    },
                    PowerEvent::DeckTransformTarget {
                        entity_id: target_eid,
                        controller: 1,
                        source: 60,
                        source_card_id: "TSC_657".into(),
                        play_seq: seq1,
                        face_revealed: false,
                    },
                ],
                false,
                true,
            );
            let hovered: Option<Vec<String>> = t
                .card_related_context("TOY_879t", Some(&scenario::ctx(MatchSide::Opp, Some(100))))
                .dynamic
                .map(|d| d.cards.into_iter().map(|c| c.card_id).collect());
            (hovered, t, p)
        };
        let (wa, mut t_a, mut p_a) = run_box_tsc657(100);
        let (wb, _, _) = run_box_tsc657(99);
        assert_eq!(
            wa, wb,
            "R17.12-01: my hidden TSC_657 transforming stolen 100 vs 99 MUST NOT break opp retained TOY_879t hover"
        );
        assert_eq!(
            wa,
            Some(vec!["MIS_308".to_string(), "MIS_308".to_string()]),
            "R17.12-01: retained TOY_879t hover must still show [MIS_308, MIS_308]"
        );
        // Positive control: once 100 is publicly drawn/revealed as a new face (CS2_029), move_repackaged_box marks Changed!
        feed_raw(
            &mut t_a,
            &mut p_a,
            &[
                "D 12:00:03.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=100 CardID=CS2_029",
                "D 12:00:03.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:03.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                "D 12:00:03.0000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
                "D 12:00:03.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        assert!(
            t_a.card_related_context("TOY_879t", Some(&scenario::ctx(MatchSide::Opp, Some(100))))
                .dynamic
                .is_none(),
            "R17.12-01 positive control: public reveal of 100 as CS2_029 must mark repackaged box Changed"
        );
    }

    // Part 2 (R17.12-02): Raw PowerLogParser 2-step ZONE=REMOVEDFROMGAME + CONTROLLER=1 on opp Beatrix
    {
        let run_two_step_rfg_cc = |target_eid: i64| {
            let mut yeti = minion("CS2_182", 90, 4, 4, 5, &[], &[]);
            yeti.collectible = true;
            let (mut t, mut p) = started_tracker(vec![yeti]);
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                    "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.1050000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=89 CardID=",
                    "D 12:00:00.1050000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:00.1050000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=201 CardID=",
                    "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            t.feed_power_events(
                &[PowerEvent::BeatrixDeckCopies {
                    source: 50,
                    controller: 2,
                    copies: vec![(201, Some("CS2_182".into()))],
                }],
                false,
                true,
            );
            let evs = feed_raw(
                &mut t,
                &mut p,
                &[
                    &format!(
                        "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={target_eid} tag=ZONE value=REMOVEDFROMGAME"
                    ),
                    &format!(
                        "D 12:00:01.0100000 GameState.DebugPrintPower() - TAG_CHANGE Entity={target_eid} tag=CONTROLLER value=1"
                    ),
                    "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            assert!(
                evs.iter().any(|e| matches!(
                    e,
                    PowerEvent::ControlChange {
                        entity_id,
                        card_id,
                        from_controller: 2,
                        to_controller: 1,
                        zone,
                    } if *entity_id == target_eid && card_id.is_empty() && zone == "REMOVEDFROMGAME"
                )),
                "R17.12-02 precondition: raw parser must emit anonymous ControlChange in zone=REMOVEDFROMGAME: {evs:?}"
            );
            t.opp_vm().deck_known
        };
        let dk_201 = run_two_step_rfg_cc(201);
        let dk_82 = run_two_step_rfg_cc(82);
        assert_eq!(
            dk_201, dk_82,
            "R17.12-02: 2-step anonymous REMOVEDFROMGAME + CONTROLLER=1 on Beatrix 201 vs unknown 82 must match"
        );
        assert!(
            dk_201.iter().any(|k| k.card_id == "CS2_182"),
            "R17.12-02: opp Beatrix 201 must stay retained after anonymous REMOVEDFROMGAME ControlChange: {dk_201:?}"
        );
    }

    // Part 3 (R17.12-04): Same-side my anonymous non-top DECK(1)->SETASIDE|SECRET|REMOVEDFROMGAME(1)
    for dest in ["SETASIDE", "SECRET", "REMOVEDFROMGAME"] {
        let run_my_anon_exit = |target_eid: i64| {
            let mut beatrix = minion("JAIL_397", 120_100, 6, 6, 6, &[], &[]);
            beatrix.collectible = true;
            let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
            fb.collectible = true;
            let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
            frost.collectible = true;
            let mut yeti = minion("CS2_182", 90, 4, 4, 5, &[], &[]);
            yeti.collectible = true;
            let (mut t, mut p) = started_tracker(vec![beatrix, fb, frost, yeti]);
            let code = encode_deckstring(&DeckDefinition {
                format: 2,
                heroes: vec![637],
                cards: vec![(315, 1), (662, 1), (90, 1)],
                sideboards: vec![],
            })
            .expect("deckstring");
            t.set_active_deck(&code).expect("set_active_deck");
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:00.0800000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=50 CardID=JAIL_397",
                    "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                    "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
                    "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
                    "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                    "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                    "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.0950000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=21 CardID=",
                    "D 12:00:00.0950000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                    "D 12:00:00.0950000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=22 CardID=",
                    "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                    "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.1050000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=201 CardID=",
                    "D 12:00:00.1050000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                    "D 12:00:00.1050000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            t.feed_power_events(
                &[
                    PowerEvent::DeckEdge {
                        entity_id: 20,
                        controller: 1,
                        card_id: "CS2_029".into(),
                        edge: DeckPositionNamed::Bottom,
                        observed_cost: None,
                        dredged: false,
                    },
                    PowerEvent::DeckEdge {
                        entity_id: 22,
                        controller: 1,
                        card_id: "CS2_024".into(),
                        edge: DeckPositionNamed::Top,
                        observed_cost: None,
                        dredged: false,
                    },
                    PowerEvent::BeatrixDeckCopies {
                        source: 50,
                        controller: 1,
                        copies: vec![(201, Some("CS2_182".into()))],
                    },
                ],
                false,
                true,
            );
            feed_raw(
                &mut t,
                &mut p,
                &[
                    &format!(
                        "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={target_eid} tag=ZONE value={dest}"
                    ),
                    "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            let hl = t
                .card_related_context(
                    "JAIL_397",
                    Some(&CardQueryContext {
                        side: MatchSide::Me,
                        entity_id: Some(50),
                        match_started_at: t.match_started_at().unwrap(),
                    }),
                )
                .highlight
                .map(|h| h.targets)
                .unwrap_or_default();
            let dvm = t.deck_vm().expect("dvm");
            (format!("{dvm:?}"), dvm.top_known, dvm.bottom_known, hl)
        };
        let (vm_20, top_20, bot_20, hl_20) = run_my_anon_exit(20);
        let (vm_201, _, _, hl_201) = run_my_anon_exit(201);
        let (vm_21, _, _, hl_21) = run_my_anon_exit(21);
        assert_eq!(
            vm_20, vm_21,
            "R17.12-04 ({dest}): my anonymous non-top exit of Bottom 20 vs unknown 21 must produce identical deck_vm"
        );
        assert_eq!(
            vm_201, vm_21,
            "R17.12-04 ({dest}): my anonymous non-top exit of Beatrix 201 vs unknown 21 must produce identical deck_vm"
        );
        assert_eq!(
            hl_201, hl_21,
            "R17.12-04 ({dest}): JAIL_397 Beatrix highlight must stay identical across 201 vs 21"
        );
        assert!(
            bot_20.iter().any(|k| {
                k.entity_id == Some(20)
                    && k.position == Some(DeckPosition::Named(DeckPositionNamed::Bottom))
            }),
            "R17.12-04 ({dest}): Bottom badge on 20 must stay preserved: {bot_20:?}"
        );
        assert!(
            top_20.iter().any(|k| k.entity_id == Some(22)),
            "R17.12-04 ({dest}): unaffected known Top 22 must stay Top: {top_20:?}"
        );
        assert!(
            hl_20.iter().any(|k| k.entity_id == Some(201)),
            "R17.12-04 ({dest}): Beatrix copy 201 must stay retained: {hl_20:?}"
        );
        // Contrast positive control: known Top card 22 leaving anonymously DOES drop Top 22!
        let (_, top_after_top_exit, _, _) = run_my_anon_exit(22);
        assert!(
            top_after_top_exit.iter().all(|k| k.entity_id != Some(22)),
            "R17.12-04 positive control ({dest}): known Top card 22 leaving deck must drop Top 22: {top_after_top_exit:?}"
        );
    }

    // Part 4 (R17.12-05):
    // 4A: 2-step hidden ControlChange steal into my HAND + public HAND(1)->DECK(1) (from_controller: None)
    // 4B: My LiveDeckReveal::Confirmed / DeckEdge (Dredge) / Reveal(zone="DECK") on hidden-stolen opp cards
    let setup_steal_pool = || {
        let mut llane = minion("TIME_875t", 91_110, 4, 4, 4, &[], &[]);
        llane.name = "莱恩国王".into();
        let mut weapon = card("TIME_875t1", 91_111, "WEAPON");
        weapon.attack = Some(3);
        weapon.durability = Some(2);
        let mut yeti = minion("CS2_182", 90, 4, 4, 5, &[], &[]);
        yeti.collectible = true;
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let (mut t, mut p) = started_tracker(vec![llane, weapon, yeti, fb]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.9000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                "D 12:00:00.9100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=4",
                "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=31 CardID=TIME_875t",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.0500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=31 tag=ZONE value=DECK",
                "D 12:00:01.0600000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=32 CardID=",
                "D 12:00:01.0600000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.0600000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.0650000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=34 CardID=",
                "D 12:00:01.0650000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.0650000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.0700000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=201 CardID=",
                "D 12:00:01.0700000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.0700000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.0750000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=99 CardID=",
                "D 12:00:01.0750000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.0750000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=40 CardID=TIME_875t1",
                "D 12:00:01.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:01.1000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
                "D 12:00:01.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=50 CardID=",
                "D 12:00:01.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:01.1200000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(34, 2, "CS2_029", DeckKnownSource::Reveal, None);
        t.feed_power_events(
            &[PowerEvent::BeatrixDeckCopies {
                source: 60,
                controller: 2,
                copies: vec![(201, Some("CS2_182".into()))],
            }],
            false,
            true,
        );
        (t, p)
    };
    let whiff = |t: &mut Tracker, p: &mut PowerLogParser| {
        feed_raw(
            t,
            p,
            &[
                "D 12:00:05.4000000 GameState.DebugPrintPower() - BLOCK_START BlockType=TRIGGER Entity=40 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
                "D 12:00:05.4000000 GameState.DebugPrintPower() -     SUB_SPELL_START - SpellPrefabGUID=TIME_875t1_Kingslayers_Trigger_Super:1234 Source=40 TargetCount=0",
                "D 12:00:05.4000000 GameState.DebugPrintPower() -         TAG_CHANGE Entity=50 tag=ZONE value=HAND",
                "D 12:00:05.4000000 GameState.DebugPrintPower() -     SUB_SPELL_END",
                "D 12:00:05.4000000 GameState.DebugPrintPower() - BLOCK_END",
            ],
        );
    };

    // 4A: 2-step hidden steal to my HAND + public HAND(1)->DECK(1) with from_controller=None
    {
        let (mut t, mut p) = setup_steal_pool();
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:01.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=31 tag=ZONE value=HAND",
                "D 12:00:01.3100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=201 tag=ZONE value=HAND",
                "D 12:00:01.3200000 GameState.DebugPrintPower() - TAG_CHANGE Entity=32 tag=ZONE value=HAND",
                "D 12:00:01.3500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        // Step 1: hidden ControlChange steals 31 & 201 into my HAND (both stay retained in opp_vm().deck_known!)
        t.feed_power_events(
            &[
                PowerEvent::ControlChange {
                    entity_id: 31,
                    card_id: String::new(),
                    from_controller: 2,
                    to_controller: 1,
                    zone: "HAND".into(),
                },
                PowerEvent::ControlChange {
                    entity_id: 201,
                    card_id: String::new(),
                    from_controller: 2,
                    to_controller: 1,
                    zone: "HAND".into(),
                },
            ],
            false,
            true,
        );
        assert!(
            t.opp_vm().deck_known.iter().any(|k| k.card_id == "TIME_875t")
                && t.opp_vm().deck_known.iter().any(|k| k.card_id == "CS2_182"),
            "R17.12-05 4A precondition: both 31 & Beatrix 201 retained before public HAND(1)->DECK(1)"
        );
        // Step 2: public HAND(1)->DECK(1) with from_controller = None!
        let mut p2 = PowerLogParser::new();
        let _ = ranked_header(&mut p2);
        let mut make_hand_to_deck = |eid: i64, cid: &str| {
            let mut ev = scenario::lines(
                &mut p2,
                &format!("+{eid} {cid}\n:p=1\n:z=DECK\n@1 STEP=MAIN_ACTION"),
            )
            .into_iter()
            .find(|e| matches!(e, PowerEvent::Zone { entity_id, .. } if *entity_id == eid))
            .expect("base Zone");
            if let PowerEvent::Zone {
                card_id,
                controller,
                from_controller,
                from,
                to,
                setup_phase,
                during_mulligan,
                ..
            } = &mut ev
            {
                *card_id = cid.into();
                *controller = 1;
                *from_controller = None;
                *from = "HAND".into();
                *to = "DECK".into();
                *setup_phase = false;
                *during_mulligan = false;
            }
            ev
        };
        t.feed_power_events(
            &[
                make_hand_to_deck(31, "TIME_875t"),
                make_hand_to_deck(201, "CS2_182"),
            ],
            false,
            true,
        );
        assert!(
            t.opp_vm()
                .deck_known
                .iter()
                .all(|k| k.card_id != "TIME_875t" && k.card_id != "CS2_182"),
            "R17.12-05 4A: public HAND(1)->DECK(1) with from_controller=None MUST drop stale opp ghost rows: {:?}",
            t.opp_vm().deck_known
        );
        assert!(
            t.cs.history.deck_known.mine.contains_key(&31)
                && t.cs.history.deck_known.mine.contains_key(&201),
            "R17.12-05 4A: 31 & 201 recorded in deck_known.mine"
        );
        whiff(&mut t, &mut p);
        assert_eq!(
            t.opp_vm()
                .hand
                .into_iter()
                .find(|c| c.entity_id == 32)
                .and_then(|c| c.card_id),
            None,
            "R17.12-05 4A: 32 must NOT be mislabeled after 31 publicly shuffled into my deck"
        );
    }

    // 4B: My LiveDeckReveal::Confirmed, DeckEdge (Dredge), and standard Reveal(zone="DECK") on hidden-stolen opp cards
    {
        let (mut t, mut p) = setup_steal_pool();
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:01.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=32 tag=ZONE value=HAND",
                "D 12:00:01.3500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        // Hidden-steal 31, 34, and Beatrix 201 from opp DECK -> my DECK
        t.feed_power_events(
            &[
                PowerEvent::ControlChange {
                    entity_id: 31,
                    card_id: String::new(),
                    from_controller: 2,
                    to_controller: 1,
                    zone: "DECK".into(),
                },
                PowerEvent::ControlChange {
                    entity_id: 34,
                    card_id: String::new(),
                    from_controller: 2,
                    to_controller: 1,
                    zone: "DECK".into(),
                },
                PowerEvent::ControlChange {
                    entity_id: 201,
                    card_id: String::new(),
                    from_controller: 2,
                    to_controller: 1,
                    zone: "DECK".into(),
                },
            ],
            false,
            true,
        );
        assert_eq!(
            t.opp_vm().deck_known.len(),
            3,
            "R17.12-05 4B precondition: 31, 34, and Beatrix 201 all retained before my deck reveals: {:?}",
            t.opp_vm().deck_known
        );
        // Reveal 31 via LiveDeckReveal::Confirmed, 34 via standard Reveal(zone="DECK"), 201 via DeckEdge(dredged=true)!
        t.feed_power_events(
            &[
                PowerEvent::Reveal {
                    deck_observation: hm_core::events::LiveDeckReveal::Confirmed,
                    entity_id: 31,
                    card_id: "TIME_875t".into(),
                    controller: 1,
                    zone: "DECK".into(),
                    premium: 0,
                    creator_dbf_id: None,
                    creator_card_id: None,
                    identity_changed: None,
                },
                PowerEvent::Reveal {
                    deck_observation: Default::default(),
                    entity_id: 34,
                    card_id: "CS2_029".into(),
                    controller: 1,
                    zone: "DECK".into(),
                    premium: 0,
                    creator_dbf_id: None,
                    creator_card_id: None,
                    identity_changed: None,
                },
                PowerEvent::DeckEdge {
                    entity_id: 201,
                    controller: 1,
                    card_id: "CS2_182".into(),
                    edge: DeckPositionNamed::Top,
                    observed_cost: None,
                    dredged: true,
                },
            ],
            false,
            true,
        );
        assert!(
            t.opp_vm().deck_known.is_empty(),
            "R17.12-05 4B: my deck reveals (Confirmed / Reveal / Dredge) MUST drop all 3 opp ghost rows: {:?}",
            t.opp_vm().deck_known
        );
        assert!(
            t.cs.history.deck_known.mine.contains_key(&31)
                && t.cs.history.deck_known.mine.contains_key(&34)
                && t.cs.history.deck_known.mine.contains_key(&201),
            "R17.12-05 4B: all 3 revealed cards now live in deck_known.mine"
        );
        whiff(&mut t, &mut p);
        assert_eq!(
            t.opp_vm()
                .hand
                .into_iter()
                .find(|c| c.entity_id == 32)
                .and_then(|c| c.card_id),
            None,
            "R17.12-05 4B: Kingslayers whiff MUST NOT mislabel 32 after 31 revealed in my deck"
        );
    }
}

/// R17.13-01, R17.13-02 & R17.13-03 [P1/P2]:
/// - Part 1 (`R17.13-01`): Raw `PowerLogParser` masks `card_id` on `emit_entity_tag` (`COST`, `ZONE_POSITION`)
///   and `emit_named_entity_tag` for `hidden_in_deck` on BOTH sides (stolen opp card in my deck AND my own
///   Kil'jaeden portal demon `PORTAL_DEMON` with `HIDE_ENTITY` + `COST=0`), while my drawn `HAND` card keeps `card_id`.
/// - Part 2 (`R17.13-02`): `deck_ends.{mine|opp}.origins` (`MerchSeller` / `SweetDreams` `PlacedByEffect`):
///   Repro A (cross-side steal + my `TSC_657` preserves opp origin; opp `DMF_108` sweeps `MerchSeller` spell but
///   keeps `SweetDreams` minion), Repro B (opp hidden draw + `HiddenHandTransform` / anonymous `HAND(2)->DECK(2)`
///   preserves `PlacedByEffect` identically in World A vs B, and public play cleanly removes the ghost row).
/// - Part 3 (`R17.13-03`): Sibling public in-deck reveals (`DeckTopToBottom`, `Joust`, `DeckEdge`, `ZONE_POSITION`,
///   `COST`) invoke `reconcile_revealed_deck_owner` + `move_repackaged_box` (dropping opp ghost rows & Beatrix and
///   refreshing `TOY_879t` hover to `MatchSide::Me`), and `LiveDeckReveal::Confirmed` settles cross-side
///   `pending_deck_exit` & converts `created["?"]` to the revealed card!
#[test]
fn r17_13_01_to_03_entity_tag_origins_and_deck_reveal_reconciliation() {
    use hm_contract::types::{DeckKnownSource, DeckPositionNamed};

    let seq1 = std::num::NonZeroI64::new(1).expect("nz");

    // Part 1 (R17.13-01): Raw PowerLogParser hides `hidden_in_deck` on BOTH sides in emit_entity_tag & emit_named_entity_tag
    {
        // 1A: Opp card HIDE_ENTITY -> hidden-stolen to my DECK -> COST / ZONE_POSITION / named tag World A == World B ("")
        let run_stolen_tags = |target_eid: i64| {
            let mut p = PowerLogParser::new();
            let _ = ranked_header(&mut p);
            let mut sink = Vec::new();
            for line in [
                "D 12:00:00.9000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=31 CardID=TIME_875t",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.0500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=31 tag=ZONE value=DECK",
                "D 12:00:01.0600000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=32 CardID=",
                "D 12:00:01.0600000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.0600000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                &format!(
                    "D 12:00:01.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={target_eid} tag=CONTROLLER value=1"
                ),
            ] {
                p.handle_line_into(line, &mut sink);
            }
            let mut evs = Vec::new();
            for line in [
                format!(
                    "D 12:00:02.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={target_eid} tag=COST value=3"
                ),
                format!(
                    "D 12:00:02.0100000 GameState.DebugPrintPower() - TAG_CHANGE Entity={target_eid} tag=ZONE_POSITION value=2"
                ),
                format!(
                    "D 12:00:02.0200000 GameState.DebugPrintPower() - TAG_CHANGE Entity={target_eid} tag=TITAN_ABILITY_USED_1 value=1"
                ),
                "D 12:00:02.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION"
                    .to_string(),
            ] {
                p.handle_line_into(&line, &mut evs);
            }
            let tag_faces: Vec<(String, String)> = evs
                .into_iter()
                .filter_map(|e| match e {
                    PowerEvent::EntityTag {
                        entity_id,
                        tag,
                        card_id,
                        ..
                    } if entity_id == target_eid
                        || (tag == "ZONE_POSITION" && entity_id == 0) =>
                    {
                        if tag == "ZONE_POSITION" {
                            assert_eq!(
                                entity_id, 0,
                                "R17.16-01: hidden_in_deck ZONE_POSITION must anonymize entity_id to 0"
                            );
                        }
                        Some((tag, card_id))
                    }
                    _ => None,
                })
                .collect();
            tag_faces
        };
        let fa = run_stolen_tags(31);
        let fb = run_stolen_tags(32);
        assert_eq!(
            fa, fb,
            "R17.13-01 1A: stolen hidden_in_deck COST/ZONE_POSITION/named tags must match World A vs World B"
        );
        assert!(
            fa.iter().any(|(t, _)| t == "COST")
                && fa.iter().any(|(t, _)| t == "ZONE_POSITION")
                && fa.iter().any(|(t, _)| t == "TITAN_ABILITY_USED_1")
                && fa.iter().all(|(_, cid)| cid.is_empty()),
            "R17.13-01 1A: all 3 EntityTags must be emitted with empty card_id: {fa:?}"
        );

        // 1B: My own Kil'jaeden portal demon HIDE_ENTITY in my DECK + COST=0 MUST NOT leak PORTAL_DEMON;
        // positive control: once drawn into my HAND, COST=1 DOES carry PORTAL_DEMON!
        let mut p = PowerLogParser::new();
        let _ = ranked_header(&mut p);
        let mut sink = Vec::new();
        for line in [
            "D 12:00:00.9000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=61 CardID=PORTAL_DEMON",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:01.0500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=61 tag=ZONE value=DECK",
        ] {
            p.handle_line_into(line, &mut sink);
        }
        let mut deck_evs = Vec::new();
        for line in [
            "D 12:00:02.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=61 tag=COST value=0",
            "D 12:00:02.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ] {
            p.handle_line_into(line, &mut deck_evs);
        }
        let deck_cost_face = deck_evs
            .iter()
            .find_map(|e| match e {
                PowerEvent::EntityTag {
                    entity_id: 61,
                    tag,
                    card_id,
                    ..
                } if tag == "COST" => Some(card_id.as_str()),
                _ => None,
            })
            .expect("COST tag in deck");
        assert!(
            deck_cost_face.is_empty(),
            "R17.13-01 1B: my own HIDE_ENTITY portal demon in DECK MUST NOT leak PORTAL_DEMON on COST=0, got {deck_cost_face:?}"
        );
        let mut hand_evs = Vec::new();
        for line in [
            "D 12:00:03.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=61 tag=ZONE value=HAND",
            "D 12:00:03.0100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=61 tag=COST value=1",
            "D 12:00:03.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ] {
            p.handle_line_into(line, &mut hand_evs);
        }
        let hand_cost_face = hand_evs
            .iter()
            .find_map(|e| match e {
                PowerEvent::EntityTag {
                    entity_id: 61,
                    tag,
                    card_id,
                    ..
                } if tag == "COST" => Some(card_id.as_str()),
                _ => None,
            })
            .expect("COST tag in my hand");
        assert_eq!(
            hand_cost_face, "PORTAL_DEMON",
            "R17.13-01 1B positive control: drawn card in my HAND keeps card_id on COST tag"
        );
    }

    // Part 2 (R17.13-02): deck_ends.origins (MerchSeller / SweetDreams PlacedByEffect) zero-leak & cleanup
    {
        let setup_placed_origins = || {
            let mut merch = minion("ETC_111", 90_680, 1, 1, 3, &[], &[]);
            merch.name = "周边商品摊贩".into();
            let mut dreams = spell("EDR_100t8", 115_108, 0, None, &[]);
            dreams.name = "甜美梦境".into();
            let mut fires = spell("TSC_657", 72_657, 2, Some("FIRE"), &[]);
            fires.collectible = true;
            let mut lunacy = spell("DMF_108", 61_587, 2, Some("ARCANE"), &[]);
            lunacy.collectible = true;
            let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
            fb.collectible = true;
            let (mut t, mut p) = started_tracker(vec![merch, dreams, fires, lunacy, fb]);
            feed_script(
                &mut t,
                &mut p,
                "+60 ETC_111\n:t=M\n:p=1\n:z=PLAY\n\
                 +82\n:p=2\n:z=DECK\n\
                 +89\n:p=2\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION\n@1 TURN=3\n\
                 >TRIGGER 60 0\n\
                 +81\n:p=2\n:z=DECK\n:CREATOR=60\n.\n\
                 +83\n:p=2\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION",
            );
            // Attach SweetDreams (`EDR_100t8`) to 83 (last_insert == 83), then push another card 84 on top
            // so NEITHER 81 (MerchSeller) nor 83 (SweetDreams) is Top (`was_ends_top == false`)!
            t.feed_power_events(
                &[PowerEvent::DarkGiftGranted {
                    target: 83,
                    effect: 90,
                    card_id: "EDR_100t8".into(),
                    controller: 2,
                }],
                false,
                true,
            );
            feed_script(&mut t, &mut p, "+84\n:p=2\n:z=DECK\n@1 STEP=MAIN_ACTION");
            assert!(
                t.opp_vm()
                    .deck_known
                    .iter()
                    .any(|k| k.entity_id == Some(81) && k.source == DeckKnownSource::PlacedByEffect)
                    && t.opp_vm().deck_known.iter().any(|k| {
                        k.entity_id == Some(83) && k.source == DeckKnownSource::PlacedByEffect
                    }),
                "R17.13-02 precondition: both MerchSeller (81) and SweetDreams (83) must be PlacedByEffect: {:?}",
                t.opp_vm().deck_known
            );
            (t, p)
        };

        // Repro A1: Cross-side hidden steal DECK(2)->DECK(1) + my hidden TSC_657 MUST NOT delete opp origins!
        let run_repro_a1 = |target_eid: i64| {
            let (mut t, _) = setup_placed_origins();
            t.feed_power_events(
                &[
                    PowerEvent::ControlChange {
                        entity_id: target_eid,
                        card_id: String::new(),
                        from_controller: 2,
                        to_controller: 1,
                        zone: "DECK".into(),
                    },
                    PowerEvent::DeckTransformTarget {
                        entity_id: target_eid,
                        controller: 1,
                        source: 70,
                        source_card_id: "TSC_657".into(),
                        play_seq: seq1,
                        face_revealed: false,
                    },
                ],
                false,
                true,
            );
            t.opp_vm().deck_known
        };
        let a1_81 = run_repro_a1(81);
        let a1_82 = run_repro_a1(82);
        assert_eq!(
            a1_81, a1_82,
            "R17.13-02 Repro A1: cross-side steal + my TSC_657 on 81 vs 82 must keep identical opp PlacedByEffect"
        );
        assert!(
            a1_81
                .iter()
                .any(|k| k.entity_id == Some(81) && k.source == DeckKnownSource::PlacedByEffect),
            "R17.13-02 Repro A1: MerchSeller 81 must stay retained on opp side: {a1_81:?}"
        );

        // Repro A2: Opp hidden DMF_108 sweeps MerchSeller ("SPELL") but preserves SweetDreams ("MINION") symmetrically!
        let (mut t_dmf, _) = setup_placed_origins();
        t_dmf.feed_power_events(
            &[PowerEvent::DeckTransformTarget {
                entity_id: 82,
                controller: 2,
                source: 71,
                source_card_id: "DMF_108".into(),
                play_seq: seq1,
                face_revealed: false,
            }],
            false,
            true,
        );
        let dmf_known = t_dmf.opp_vm().deck_known;
        assert!(
            dmf_known.iter().all(|k| k.entity_id != Some(81))
                && dmf_known
                    .iter()
                    .any(|k| k.entity_id == Some(83) && k.source == DeckKnownSource::PlacedByEffect),
            "R17.13-02 Repro A2: opp DMF_108 must sweep MerchSeller spell 81 and preserve SweetDreams minion 83: {dmf_known:?}"
        );

        // Repro B: Opp hidden draw of 81 vs 82 + HiddenHandTransform (mode 0) OR anonymous HAND(2)->DECK(2) (mode 1)
        // preserves PlacedByEffect identically across World A vs B, AND public play cleanly drops the ghost row!
        for mode in [0u8, 1] {
            let run_repro_b = |target_eid: i64| {
                let (mut t, mut p) = setup_placed_origins();
                feed_raw(
                    &mut t,
                    &mut p,
                    &[
                        &format!(
                            "D 12:00:02.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={target_eid} tag=ZONE value=HAND"
                        ),
                        "D 12:00:02.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                    ],
                );
                if mode == 0 {
                    t.feed_power_events(
                        &[PowerEvent::HiddenHandTransform {
                            entity_id: target_eid,
                            controller: 2,
                            cause: None,
                        }],
                        false,
                        true,
                    );
                } else {
                    feed_raw(
                        &mut t,
                        &mut p,
                        &[
                            &format!(
                                "D 12:00:02.5000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={target_eid} tag=ZONE value=DECK"
                            ),
                            "D 12:00:02.5500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                        ],
                    );
                }
                (t.opp_vm().deck_known, t, p)
            };
            let (dk_a, mut t_a, mut p_a) = run_repro_b(81);
            let (dk_b, _, _) = run_repro_b(82);
            assert_eq!(
                dk_a, dk_b,
                "R17.13-02 Repro B (mode={mode}): hidden draw + transform/shuffle-back of 81 vs 82 must stay identical"
            );
            assert!(
                dk_a.iter()
                    .any(|k| k.entity_id == Some(81) && k.source == DeckKnownSource::PlacedByEffect),
                "R17.13-02 Repro B (mode={mode}): MerchSeller 81 must stay retained before public play: {dk_a:?}"
            );
            // Publicly play 81 -> cleanly drops PlacedByEffect ghost row!
            feed_raw(
                &mut t_a,
                &mut p_a,
                &[
                    "D 12:00:03.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=81 CardID=CS2_029",
                    "D 12:00:03.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:03.0000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
                    "D 12:00:03.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            assert!(
                t_a.opp_vm().deck_known.iter().all(|k| k.entity_id != Some(81)),
                "R17.13-02 Repro B (mode={mode}): public play of 81 must cleanly remove PlacedByEffect ghost row: {:?}",
                t_a.opp_vm().deck_known
            );
        }
    }

    // Part 3 (R17.13-03): Sibling public in-deck reveals (DeckTopToBottom / Joust / DeckEdge / ZONE_POSITION / COST)
    // + LiveDeckReveal::Confirmed settling cross-side pending_deck_exit & created["?"]
    {
        // 3A: DeckTopToBottom (Wisdomball), Joust, DeckEdge, ZONE_POSITION, COST on stolen TOY_879t / Beatrix / TIME_875t
        for reveal_mode in 0u8..3 {
            let cards = vec![
                spell("TOY_879", 105_472, 7, None, &[]),
                spell("TOY_879t", 108_611, 2, None, &[]),
                minion("MIS_308", 108_980, 4, 4, 4, &[], &[]),
                minion("CS2_182", 90, 4, 4, 5, &[], &[]),
                minion("TIME_875t", 91_110, 4, 4, 4, &[], &[]),
                card("TIME_875t1", 91_111, "WEAPON"),
            ];
            let (mut t, mut p) = started_tracker(cards);
            feed_script(
                &mut t,
                &mut p,
                "+21 MIS_308\n:t=M\n:p=1\n:z=PLAY\n\
                 +22 MIS_308\n:t=M\n:p=2\n:z=PLAY\n\
                 +30 TOY_879\n:t=S\n:p=1\n:z=HAND\n\
                 +40 TIME_875t1\n:t=W\n:p=1\n:z=PLAY\n\
                 +50\n:p=1\n:z=DECK\n\
                 +52\n:p=2\n:z=DECK\n\
                 +61\n:p=2\n:z=DECK\n\
                 +99\n:p=2\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION\n@1 TURN=7\n@2 CURRENT_PLAYER=1\n\
                 >PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n\
                 +100\n:p=2\n:z=DECK\n@100 DISPLAYED_CREATOR=30\n\
                 ~100 TOY_879t\n:t=S\n:p=2\n:CREATOR=30\n:z=DECK\n\
                 HIDE_ENTITY - Entity=100 tag=ZONE value=DECK\n\
                 +101 MIS_308\n:t=M\n:p=2\n:CREATOR=30\n:z=SETASIDE\n@101 COPIED_FROM_ENTITY_ID=21\n@21 z=REMOVEDFROMGAME\n\
                 +102 MIS_308\n:t=M\n:p=2\n:CREATOR=30\n:z=SETASIDE\n@102 COPIED_FROM_ENTITY_ID=22\n@22 z=REMOVEDFROMGAME\n\
                 .\n@30 z=GRAVEYARD\n.\n\
                 +131 TIME_875t\n:t=M\n:p=2\n:z=DECK\n\
                 HIDE_ENTITY - Entity=131 tag=ZONE value=DECK\n\
                 @52 z=HAND\n\
                 @1 STEP=MAIN_ACTION",
            );
            let pre_opp_box: Option<Vec<String>> = t
                .card_related_context("TOY_879t", Some(&scenario::ctx(MatchSide::Opp, Some(100))))
                .dynamic
                .map(|d| d.cards.into_iter().map(|c| c.card_id).collect());
            assert_eq!(
                pre_opp_box,
                Some(vec!["MIS_308".to_string(), "MIS_308".to_string()]),
                "R17.13-03 3A (mode={reveal_mode}) precondition: TOY_879t box tracked under Opp"
            );
            t.feed_power_events(
                &[
                    PowerEvent::BeatrixDeckCopies {
                        source: 60,
                        controller: 2,
                        copies: vec![(61, Some("CS2_182".into()))],
                    },
                    // Hidden-steal 100 (TOY_879t), 61 (Beatrix), and 131 (TIME_875t) into my deck!
                    PowerEvent::ControlChange {
                        entity_id: 100,
                        card_id: String::new(),
                        from_controller: 2,
                        to_controller: 1,
                        zone: "DECK".into(),
                    },
                    PowerEvent::ControlChange {
                        entity_id: 61,
                        card_id: String::new(),
                        from_controller: 2,
                        to_controller: 1,
                        zone: "DECK".into(),
                    },
                    PowerEvent::ControlChange {
                        entity_id: 131,
                        card_id: String::new(),
                        from_controller: 2,
                        to_controller: 1,
                        zone: "DECK".into(),
                    },
                ],
                false,
                true,
            );
            assert_eq!(
                t.opp_vm().deck_known.len(),
                3,
                "R17.13-03 3A (mode={reveal_mode}) precondition: all 3 retained before my deck reveals"
            );
            // Reveal 100, 61, 131 via DeckTopToBottom / Joust / DeckEdge / ZONE_POSITION / COST!
            let reveal_evs = match reveal_mode {
                0 => vec![
                    PowerEvent::DeckTopToBottom {
                        controller: 1,
                        entity_id: Some(100),
                        card_id: "TOY_879t".into(),
                    },
                    PowerEvent::Joust {
                        entity_id: 61,
                        card_id: "CS2_182".into(),
                        controller: 1,
                        zone: "DECK".into(),
                    },
                    PowerEvent::EntityTag {
                        pending_one_mana_cancelled: false,
                        pending_two_mana_cancelled: false,
                        cached_cost: false,
                        whispers_cost_blocks: Vec::new(),
                        entity_id: 131,
                        controller: 1,
                        card_id: "TIME_875t".into(),
                        tag: "COST".into(),
                        value: 4,
                        card_type: Some("MINION".into()),
                        zone: Some("DECK".into()),
                    },
                ],
                1 => vec![
                    PowerEvent::DeckEdge {
                        entity_id: 100,
                        controller: 1,
                        card_id: "TOY_879t".into(),
                        edge: DeckPositionNamed::Top,
                        observed_cost: None,
                        dredged: true,
                    },
                    PowerEvent::DeckTopToBottom {
                        controller: 1,
                        entity_id: Some(61),
                        card_id: "CS2_182".into(),
                    },
                    PowerEvent::EntityTag {
                        pending_one_mana_cancelled: false,
                        pending_two_mana_cancelled: false,
                        cached_cost: false,
                        whispers_cost_blocks: Vec::new(),
                        entity_id: 131,
                        controller: 1,
                        card_id: "TIME_875t".into(),
                        tag: "ZONE_POSITION".into(),
                        value: 2,
                        card_type: Some("MINION".into()),
                        zone: Some("DECK".into()),
                    },
                ],
                _ => vec![
                    PowerEvent::Joust {
                        entity_id: 100,
                        card_id: "TOY_879t".into(),
                        controller: 1,
                        zone: "DECK".into(),
                    },
                    PowerEvent::EntityTag {
                        pending_one_mana_cancelled: false,
                        pending_two_mana_cancelled: false,
                        cached_cost: false,
                        whispers_cost_blocks: Vec::new(),
                        entity_id: 61,
                        controller: 1,
                        card_id: "CS2_182".into(),
                        tag: "ZONE_POSITION".into(),
                        value: 3,
                        card_type: Some("MINION".into()),
                        zone: Some("DECK".into()),
                    },
                    PowerEvent::DeckTopToBottom {
                        controller: 1,
                        entity_id: Some(131),
                        card_id: "TIME_875t".into(),
                    },
                ],
            };
            t.feed_power_events(&reveal_evs, false, true);
            assert!(
                t.opp_vm().deck_known.is_empty(),
                "R17.13-03 3A (mode={reveal_mode}): sibling public deck reveals MUST drop all 3 opp ghost rows: {:?}",
                t.opp_vm().deck_known
            );
            let me_box: Option<Vec<String>> = t
                .card_related_context("TOY_879t", Some(&scenario::ctx(MatchSide::Me, Some(100))))
                .dynamic
                .map(|d| d.cards.into_iter().map(|c| c.card_id).collect());
            assert_eq!(
                me_box,
                Some(vec!["MIS_308".to_string(), "MIS_308".to_string()]),
                "R17.13-03 3A (mode={reveal_mode}): sibling deck reveal of stolen TOY_879t must refresh boxed.controller to Me"
            );
            // Kingslayers whiff MUST NOT mislabel hidden opp hand slot 52!
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:05.4000000 GameState.DebugPrintPower() - BLOCK_START BlockType=TRIGGER Entity=40 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
                    "D 12:00:05.4000000 GameState.DebugPrintPower() -     SUB_SPELL_START - SpellPrefabGUID=TIME_875t1_Kingslayers_Trigger_Super:1234 Source=40 TargetCount=0",
                    "D 12:00:05.4000000 GameState.DebugPrintPower() -         TAG_CHANGE Entity=50 tag=ZONE value=HAND",
                    "D 12:00:05.4000000 GameState.DebugPrintPower() -     SUB_SPELL_END",
                    "D 12:00:05.4000000 GameState.DebugPrintPower() - BLOCK_END",
                ],
            );
            assert_eq!(
                t.opp_vm()
                    .hand
                    .into_iter()
                    .find(|c| c.entity_id == 52)
                    .and_then(|c| c.card_id),
                None,
                "R17.13-03 3A (mode={reveal_mode}): Kingslayers whiff must NOT mislabel 52"
            );
        }

        // 3B: LiveDeckReveal::Confirmed settles cross-side pending_deck_exit AND converts created["?"] -> CS2_029!
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
        frost.collectible = true;
        let (mut t, mut p) = started_tracker(vec![fb, frost]);
        let code = encode_deckstring(&DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(662, 1)],
            sideboards: vec![],
        })
        .expect("deckstring");
        t.set_active_deck(&code).expect("set_active_deck");
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1050000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1050000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1050000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=89 CardID=",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        t.note_deck_known(81, 2, "CS2_029", DeckKnownSource::Reveal, None);
        t.feed_power_events(
            &[PowerEvent::ControlChange {
                entity_id: 81,
                card_id: String::new(),
                from_controller: 2,
                to_controller: 1,
                zone: "DECK".into(),
            }],
            false,
            true,
        );
        assert!(
            t.cs.pending_deck_exit.get(&81).is_some_and(|px| px.opp)
                && t.cs.created.get("?").copied() == Some(1)
                && t.cs.created.get("CS2_029").copied().unwrap_or(0) == 0,
            "R17.13-03 3B precondition: hidden steal must leave pending_deck_exit.opp and created[\"?\"]=1"
        );
        t.feed_power_events(
            &[PowerEvent::Reveal {
                deck_observation: hm_core::events::LiveDeckReveal::Confirmed,
                entity_id: 81,
                card_id: "CS2_029".into(),
                controller: 1,
                zone: "DECK".into(),
                premium: 0,
                creator_dbf_id: None,
                creator_card_id: None,
                identity_changed: None,
            }],
            false,
            true,
        );
        assert!(
            t.cs.pending_deck_exit.get(&81).is_none(),
            "R17.13-03 3B: LiveDeckReveal::Confirmed MUST settle cross-side pending_deck_exit for 81"
        );
        assert_eq!(
            (
                t.cs.created.get("?").copied().unwrap_or(0),
                t.cs.created.get("CS2_029").copied().unwrap_or(0),
            ),
            (0, 1),
            "R17.13-03 3B: LiveDeckReveal::Confirmed MUST convert created[\"?\"] into created[\"CS2_029\"]"
        );
        assert!(
            t.opp_vm().deck_known.iter().all(|k| k.card_id != "CS2_029"),
            "R17.13-03 3B: LiveDeckReveal::Confirmed MUST drop stale opp ghost row for 81"
        );
    }
}

/// Round 17.14 (`R17.14-01..06`) final Pass 3 zero-leak & reconciliation regressions:
/// - Part 1 (`R17.14-01`): Hidden in-hand transform with `DISPLAYED_CREATOR=99`/`CREATOR=99` and post-confirm
///   in-deck `DISPLAYED_CREATOR=99` never drop confirmed `deck_ends.opp.origins` (positive control: unconfirmed
///   initial creation mismatch still drops `origins`).
/// - Part 2 (`R17.14-02`): `check_beatrix_creator` skips `hidden_left_deck`, cross-side, and non-`DECK` updates
///   (positive control: in-deck Beatrix copy still invalidated by conflicting `CREATOR`).
/// - Part 3 (`R17.14-03`): Anonymous my-deck `COST` / `ZONE_POSITION` / `DeckEdge` when `my_hidden_non_top_exits > 0`
///   are 100% symmetric in World A vs B (positive control: `my_hidden_non_top_exits == 0` still updates cost).
/// - Part 4 (`R17.14-04`): `public_card_id_of_entity` & `known_card_id_of_entity` enforce
///   `seen_at_hidden_exits == hidden_non_top_exits` so post-draw `COPIED_FROM_ENTITY_ID` in `DECK` is 100%
///   symmetric in World A vs B (positive control: pre-draw copy still copies known face).
/// - Part 5 (`R17.14-05`): All 5 sibling public in-deck reveal paths (`Joust` / `DeckTopToBottom` / `DeckEdge` /
///   `ZONE_POSITION` / `COST`) settle cross-side `pending_deck_exit` (both `opp->me` converting `created["?"]`
///   and `me->opp` debiting my remaining deck).
/// - Part 6 (`R17.14-06`): Raw `PowerLogParser` `"PREMIUM"` `EntityTag` uses `hide_entity_tag_face` so hidden
///   in-deck `PREMIUM` tag masks `card_id == ""` (positive control: drawn to my HAND unmasks `card_id`).
#[test]
fn r17_14_01_to_06_creators_my_anon_tags_copies_and_deck_reveals() {
    use hm_contract::types::{DeckKnownSource, DeckPosition, DeckPositionNamed};

    // Part 1 (R17.14-01): check_top_creator & tags.rs DISPLAYED_CREATOR zero-leak
    {
        let run_world = |drawn_eid: i64| {
            let (mut t, mut p) = started_tracker(vec![spell("BE_150", 131_500, 2, None, &[])]);
            feed_script(
                &mut t,
                &mut p,
                "+30 BE_150\n:t=S\n:p=2\n:z=HAND\n\
                 +50\n:p=2\n:z=DECK\n\
                 +51\n:p=2\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION\n@1 TURN=3\n@3 CURRENT_PLAYER=1\n\
                 >PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n\
                 +60\n:p=2\n:z=DECK\n@60 DISPLAYED_CREATOR=30\n\
                 .\n@30 z=GRAVEYARD\n.\n\
                 +61\n:p=2\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION",
            );
            assert!(
                t.opp_vm()
                    .deck_known
                    .iter()
                    .any(|r| r.entity_id == Some(60)
                        && r.source == DeckKnownSource::PlacedByEffect),
                "R17.14-01 precondition: confirmed BE_150 PlacedByEffect row exists"
            );
            // Hidden non-top draw of 60 (World A) vs 50 (World B), then hidden hand transform with DISPLAYED_CREATOR=99 & CREATOR=99
            feed_script(
                &mut t,
                &mut p,
                &format!("@{drawn_eid} z=HAND\n@1 STEP=MAIN_ACTION"),
            );
            t.feed_power_events(
                &[
                    PowerEvent::HiddenHandTransform {
                        entity_id: drawn_eid,
                        controller: 2,
                        cause: None,
                    },
                    PowerEvent::EntityTag {
                        pending_one_mana_cancelled: false,
                        pending_two_mana_cancelled: false,
                        cached_cost: false,
                        whispers_cost_blocks: Vec::new(),
                        entity_id: drawn_eid,
                        controller: 2,
                        card_id: String::new(),
                        tag: "DISPLAYED_CREATOR".into(),
                        value: 99,
                        card_type: None,
                        zone: Some("HAND".into()),
                    },
                    PowerEvent::CreatorUpdate {
                        entity_id: drawn_eid,
                        controller: 2,
                        zone: "HAND".into(),
                        creator_entity_id: Some(99),
                        creator_card_id: None,
                        creator_dbf_id: None,
                    },
                ],
                false,
                true,
            );
            // Also verify raw parser in-deck DISPLAYED_CREATOR=99 after confirmation never emits DISPLAYED_CREATOR or drops confirmed origin!
            let remaining = if drawn_eid == 60 { 50 } else { 60 };
            let deck_tag_evs = feed_raw(
                &mut t,
                &mut p,
                &[
                    &format!(
                        "D 12:00:05.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={remaining} tag=DISPLAYED_CREATOR value=99"
                    ),
                    "D 12:00:05.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            assert!(
                !deck_tag_evs.iter().any(|e| matches!(
                    e,
                    PowerEvent::EntityTag { entity_id, tag, .. }
                        if *entity_id == remaining && tag == "DISPLAYED_CREATOR"
                )),
                "R17.14-01: raw parser MUST NOT emit DISPLAYED_CREATOR in DECK based on private old creator: {deck_tag_evs:?}"
            );
            // Even a direct in-deck DISPLAYED_CREATOR=99 event must not drop an already-confirmed origin
            t.feed_power_events(
                &[PowerEvent::EntityTag {
                    pending_one_mana_cancelled: false,
                    pending_two_mana_cancelled: false,
                    cached_cost: false,
                    whispers_cost_blocks: Vec::new(),
                    entity_id: remaining,
                    controller: 2,
                    card_id: String::new(),
                    tag: "DISPLAYED_CREATOR".into(),
                    value: 99,
                    card_type: None,
                    zone: Some("DECK".into()),
                }],
                false,
                true,
            );
            t.opp_vm().deck_known
        };
        let wa = run_world(60);
        let wb = run_world(50);
        assert_eq!(
            wa, wb,
            "R17.14-01: World A (draw 60) vs World B (draw 50) MUST be identical after DISPLAYED_CREATOR=99/CREATOR=99"
        );
        assert!(
            wa.iter()
                .any(|r| r.entity_id == Some(60) && r.source == DeckKnownSource::PlacedByEffect),
            "R17.14-01: confirmed PlacedByEffect row 60 MUST remain intact: {wa:?}"
        );

        // Positive control: unconfirmed initial creation mismatch STILL drops origins
        let (mut t, mut p) = started_tracker(vec![spell("BE_150", 131_500, 2, None, &[])]);
        feed_script(
            &mut t,
            &mut p,
            "+30 BE_150\n:t=S\n:p=2\n:z=HAND\n\
             @1 STEP=MAIN_ACTION\n@1 TURN=3\n@3 CURRENT_PLAYER=1\n\
             >PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n\
             +60\n:p=2\n:z=DECK\n@60 DISPLAYED_CREATOR=99\n\
             .\n@30 z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION",
        );
        assert!(
            t.opp_vm().deck_known.is_empty(),
            "R17.14-01 positive control: unconfirmed initial DISPLAYED_CREATOR mismatch MUST drop origins"
        );
    }

    // Part 2 (R17.14-02): check_beatrix_creator skips hidden_left_deck, cross-side, and non-DECK
    {
        for mode in 0u8..2 {
            let run_world = |target_eid: i64| {
                let cards = vec![
                    minion("JAIL_397", 119_397, 5, 5, 5, &[], &[]),
                    minion("CS2_182", 90, 4, 4, 5, &[], &[]),
                    spell("CS2_029", 315, 4, Some("FIRE"), &[]),
                ];
                let (mut t, mut p) = started_tracker(cards);
                feed_script(
                    &mut t,
                    &mut p,
                    "+50 JAIL_397\n:t=M\n:p=2\n:z=PLAY\n\
                     +91\n:p=2\n:z=DECK\n\
                     +92\n:p=2\n:z=DECK\n\
                     +99\n:p=2\n:z=DECK\n\
                     @1 STEP=MAIN_ACTION\n@1 TURN=5\n@3 CURRENT_PLAYER=1",
                );
                t.feed_power_events(
                    &[PowerEvent::BeatrixDeckCopies {
                        source: 50,
                        controller: 2,
                        copies: vec![(91, Some("CS2_182".into())), (92, Some("CS2_182".into()))],
                    }],
                    false,
                    true,
                );
                let (upd_ctrl, upd_zone) = if mode == 0 {
                    feed_script(
                        &mut t,
                        &mut p,
                        &format!("@{target_eid} z=HAND\n@1 STEP=MAIN_ACTION"),
                    );
                    (2, "HAND")
                } else {
                    t.feed_power_events(
                        &[PowerEvent::ControlChange {
                            entity_id: target_eid,
                            card_id: String::new(),
                            from_controller: 2,
                            to_controller: 1,
                            zone: "DECK".into(),
                        }],
                        false,
                        true,
                    );
                    (1, "DECK")
                };
                t.feed_power_events(
                    &[PowerEvent::CreatorUpdate {
                        entity_id: target_eid,
                        controller: upd_ctrl,
                        zone: upd_zone.into(),
                        creator_entity_id: Some(301),
                        creator_card_id: None,
                        creator_dbf_id: None,
                    }],
                    false,
                    true,
                );
                let detail = t.card_related_context(
                    "JAIL_397",
                    Some(&scenario::ctx(MatchSide::Opp, Some(50))),
                );
                let hl_ids: Vec<i64> = detail
                    .highlight
                    .as_ref()
                    .map(|h| h.targets.iter().filter_map(|t| t.entity_id).collect())
                    .unwrap_or_default();
                (detail.dynamic, hl_ids, t.opp_vm().deck_known)
            };
            let (dyn_a, hl_a, known_a) = run_world(91);
            let (dyn_b, hl_b, known_b) = run_world(99);
            assert_eq!(
                dyn_a, dyn_b,
                "R17.14-02 (mode={mode}): Beatrix pool MUST be identical in World A vs World B after CreatorUpdate=301"
            );
            assert_eq!(
                hl_a, hl_b,
                "R17.14-02 (mode={mode}): Beatrix highlight targets MUST be identical in World A vs World B"
            );
            assert_eq!(
                known_a, known_b,
                "R17.14-02 (mode={mode}): opp deck_known MUST be identical in World A vs World B"
            );
            assert_eq!(
                hl_a,
                vec![91, 92],
                "R17.14-02 (mode={mode}): both Beatrix copies (91, 92) MUST stay highlighted"
            );
        }
        // Pre-draw positive control (opp_hidden_non_top_exits == 0): in-deck copy 92 receiving CreatorUpdate=301 DOES invalidate 92!
        let cards = vec![
            minion("JAIL_397", 119_397, 5, 5, 5, &[], &[]),
            minion("CS2_182", 90, 4, 4, 5, &[], &[]),
        ];
        let (mut t_pos, mut p_pos) = started_tracker(cards);
        feed_script(
            &mut t_pos,
            &mut p_pos,
            "+50 JAIL_397\n:t=M\n:p=2\n:z=PLAY\n\
             +91\n:p=2\n:z=DECK\n\
             +92\n:p=2\n:z=DECK\n\
             @1 STEP=MAIN_ACTION\n@1 TURN=5\n@3 CURRENT_PLAYER=1",
        );
        t_pos.feed_power_events(
            &[
                PowerEvent::BeatrixDeckCopies {
                    source: 50,
                    controller: 2,
                    copies: vec![(91, Some("CS2_182".into())), (92, Some("CS2_182".into()))],
                },
                PowerEvent::CreatorUpdate {
                    entity_id: 92,
                    controller: 2,
                    zone: "DECK".into(),
                    creator_entity_id: Some(301),
                    creator_card_id: None,
                    creator_dbf_id: None,
                },
            ],
            false,
            true,
        );
        let after_hl: Vec<i64> = t_pos
            .card_related_context("JAIL_397", Some(&scenario::ctx(MatchSide::Opp, Some(50))))
            .highlight
            .as_ref()
            .map(|h| h.targets.iter().filter_map(|t| t.entity_id).collect())
            .unwrap_or_default();
        assert_eq!(
            after_hl,
            vec![91],
            "R17.14-02 / R17.15-01 pre-draw positive control: in-deck copy 92 MUST be invalidated by CreatorUpdate=301 when hidden_exits == 0"
        );
    }

    // Part 3 (R17.14-03): Anonymous my-deck COST / ZONE_POSITION / DeckEdge under my_hidden_non_top_exits > 0
    {
        let make_my_deck = || {
            let cards = vec![
                spell("CS2_029", 315, 4, Some("FIRE"), &[]),
                spell("CS2_024", 662, 2, Some("FROST"), &[]),
            ];
            let (mut t, mut p) = started_tracker(cards);
            feed_script(
                &mut t,
                &mut p,
                "+20\n:p=1\n:z=DECK\n\
                 +21\n:p=1\n:z=DECK\n\
                 +22\n:p=1\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION\n@1 TURN=4\n@2 CURRENT_PLAYER=1",
            );
            t.note_deck_known(
                20,
                1,
                "CS2_029",
                DeckKnownSource::Reveal,
                Some(DeckPosition::Named(DeckPositionNamed::Bottom)),
            );
            t.note_deck_known(
                22,
                1,
                "CS2_024",
                DeckKnownSource::Reveal,
                Some(DeckPosition::Named(DeckPositionNamed::Top)),
            );
            (t, p)
        };
        // Positive control: revealed in-deck COST=2 (non-empty card_id) on 20 updates its cost
        {
            let (mut t, _) = make_my_deck();
            t.feed_power_events(
                &[PowerEvent::EntityTag {
                    pending_one_mana_cancelled: false,
                    pending_two_mana_cancelled: false,
                    cached_cost: false,
                    whispers_cost_blocks: Vec::new(),
                    entity_id: 20,
                    controller: 1,
                    card_id: "CS2_029".into(),
                    tag: "COST".into(),
                    value: 2,
                    card_type: None,
                    zone: Some("DECK".into()),
                }],
                false,
                true,
            );
            let cost_20 =
                t.cs.history
                    .deck_known
                    .mine
                    .get(&20)
                    .and_then(|k| k.observed_cost);
            assert_eq!(
                cost_20,
                Some(2),
                "R17.14-03 / R17.16-01 positive control: revealed COST update with non-empty card_id updates observed_cost"
            );
        }

        // Adversarial World A (steal 20, remaining 21) vs World B (steal 21, remaining 20)
        for tag_mode in 0u8..5 {
            let run_world = |stolen: i64| {
                let remaining = if stolen == 20 { 21 } else { 20 };
                let (mut t, _) = make_my_deck();
                t.feed_power_events(
                    &[PowerEvent::ControlChange {
                        entity_id: stolen,
                        card_id: String::new(),
                        from_controller: 1,
                        to_controller: 2,
                        zone: "DECK".into(),
                    }],
                    false,
                    true,
                );
                let ev = match tag_mode {
                    0 => PowerEvent::EntityTag {
                        pending_one_mana_cancelled: false,
                        pending_two_mana_cancelled: false,
                        cached_cost: false,
                        whispers_cost_blocks: Vec::new(),
                        entity_id: remaining,
                        controller: 1,
                        card_id: String::new(),
                        tag: "COST".into(),
                        value: 2,
                        card_type: None,
                        zone: Some("DECK".into()),
                    },
                    1 => PowerEvent::EntityTag {
                        pending_one_mana_cancelled: false,
                        pending_two_mana_cancelled: false,
                        cached_cost: false,
                        whispers_cost_blocks: Vec::new(),
                        entity_id: remaining,
                        controller: 1,
                        card_id: String::new(),
                        tag: "ZONE_POSITION".into(),
                        value: 1,
                        card_type: None,
                        zone: Some("DECK".into()),
                    },
                    2 => PowerEvent::EntityTag {
                        pending_one_mana_cancelled: false,
                        pending_two_mana_cancelled: false,
                        cached_cost: false,
                        whispers_cost_blocks: Vec::new(),
                        entity_id: remaining,
                        controller: 1,
                        card_id: String::new(),
                        tag: "ZONE_POSITION".into(),
                        value: 2,
                        card_type: None,
                        zone: Some("DECK".into()),
                    },
                    3 => PowerEvent::DeckEdge {
                        entity_id: remaining,
                        controller: 1,
                        card_id: String::new(),
                        edge: DeckPositionNamed::Top,
                        observed_cost: Some(2),
                        dredged: true,
                    },
                    _ => PowerEvent::DeckEdge {
                        entity_id: remaining,
                        controller: 1,
                        card_id: String::new(),
                        edge: DeckPositionNamed::Bottom,
                        observed_cost: Some(2),
                        dredged: false,
                    },
                };
                t.feed_power_events(&[ev], false, true);
                let vm = t.deck_vm().expect("deck_vm");
                let entry_20 =
                    t.cs.history
                        .deck_known
                        .mine
                        .get(&20)
                        .map(|e| (e.observed_cost, e.position));
                (
                    format!("{vm:?}"),
                    entry_20,
                    t.cs.entity_cost.get(&20).copied(),
                )
            };
            let (vma, e20a, ca) = run_world(20);
            let (vmb, e20b, cb) = run_world(21);
            assert_eq!(
                vma, vmb,
                "R17.14-03 (tag_mode={tag_mode}): my deck_vm MUST be identical in World A vs World B"
            );
            assert_eq!(
                e20a, e20b,
                "R17.14-03 (tag_mode={tag_mode}): deck_known.mine[20] (observed_cost, position) MUST be identical in World A vs World B"
            );
            assert_eq!(
                ca, cb,
                "R17.14-03 (tag_mode={tag_mode}): entity_cost[20] MUST be identical in World A vs World B"
            );
            if tag_mode == 0 || tag_mode == 3 || tag_mode == 4 {
                assert_eq!(
                    e20a.and_then(|(cost, _)| cost),
                    None,
                    "R17.14-03 (tag_mode={tag_mode}): retained card 20 MUST NOT absorb anon observed_cost=2"
                );
            }
        }
    }

    // Part 4 (R17.14-04): public_card_id_of_entity & known_card_id_of_entity seen_at_hidden_exits guard
    {
        for copy_ctrl in [1_i64, 2_i64] {
            let make_copy_world = |draw_first: Option<i64>, copy_target: i64| {
                let (mut t, mut p) =
                    started_tracker(vec![spell("CS2_029", 315, 4, Some("FIRE"), &[])]);
                feed_script(
                    &mut t,
                    &mut p,
                    "+81\n:p=2\n:z=DECK\n\
                     +82\n:p=2\n:z=DECK\n\
                     +83\n:p=2\n:z=DECK\n\
                     @1 STEP=MAIN_ACTION\n@1 TURN=4\n@3 CURRENT_PLAYER=1",
                );
                t.note_deck_known(81, 2, "CS2_029", DeckKnownSource::Reveal, None);
                if let Some(drawn) = draw_first {
                    feed_script(
                        &mut t,
                        &mut p,
                        &format!("@{drawn} z=HAND\n@1 STEP=MAIN_ACTION"),
                    );
                }
                t.feed_power_events(
                    &[PowerEvent::EntityTag {
                        pending_one_mana_cancelled: false,
                        pending_two_mana_cancelled: false,
                        cached_cost: false,
                        whispers_cost_blocks: Vec::new(),
                        entity_id: 95,
                        controller: copy_ctrl,
                        card_id: String::new(),
                        tag: "COPIED_FROM_ENTITY_ID".into(),
                        value: copy_target,
                        card_type: None,
                        zone: Some("DECK".into()),
                    }],
                    false,
                    true,
                );
                if copy_ctrl == 1 {
                    t.cs.history
                        .deck_known
                        .mine
                        .iter()
                        .map(|(&eid, e)| (eid, e.card_id.clone()))
                        .collect::<Vec<_>>()
                } else {
                    t.opp_vm()
                        .deck_known
                        .into_iter()
                        .filter_map(|k| k.entity_id.map(|eid| (eid, k.card_id)))
                        .collect::<Vec<_>>()
                }
            };
            // Positive control: BEFORE hidden draw (opp_hidden_non_top_exits == 0), copying 81 copies CS2_029!
            let pre = make_copy_world(None, 81);
            assert!(
                pre.iter()
                    .any(|(eid, cid)| *eid == 95 && cid == "CS2_029"),
                "R17.14-04 positive control (ctrl={copy_ctrl}): pre-draw copy of 81 MUST record CS2_029: {pre:?}"
            );
            // Adversarial World A (draw 81, copy remaining 82) vs World B (draw 82, copy remaining 81)
            let wa = make_copy_world(Some(81), 82);
            let wb = make_copy_world(Some(82), 81);
            assert_eq!(
                wa, wb,
                "R17.14-04 (ctrl={copy_ctrl}): post-draw COPIED_FROM_ENTITY_ID in DECK MUST be identical in World A vs B"
            );
            assert!(
                wa.iter().all(|(eid, _)| *eid != 95),
                "R17.14-04 (ctrl={copy_ctrl}): post-draw copy 95 MUST NOT leak CS2_029: {wa:?}"
            );
        }
    }

    // Part 5 (R17.14-05): All 5 sibling public in-deck reveal paths settle cross-side pending_deck_exit & created["?"]
    {
        for reveal_kind in 0u8..5 {
            let make_reveal_event =
                |entity_id: i64, controller: i64, card_id: &str| match reveal_kind {
                    0 => PowerEvent::Joust {
                        entity_id,
                        card_id: card_id.into(),
                        controller,
                        zone: "DECK".into(),
                    },
                    1 => PowerEvent::DeckTopToBottom {
                        controller,
                        entity_id: Some(entity_id),
                        card_id: card_id.into(),
                    },
                    2 => PowerEvent::DeckEdge {
                        entity_id,
                        controller,
                        card_id: card_id.into(),
                        edge: DeckPositionNamed::Top,
                        observed_cost: None,
                        dredged: true,
                    },
                    3 => PowerEvent::EntityTag {
                        pending_one_mana_cancelled: false,
                        pending_two_mana_cancelled: false,
                        cached_cost: false,
                        whispers_cost_blocks: Vec::new(),
                        entity_id,
                        controller,
                        card_id: card_id.into(),
                        tag: "ZONE_POSITION".into(),
                        value: 2,
                        card_type: Some("SPELL".into()),
                        zone: Some("DECK".into()),
                    },
                    _ => PowerEvent::EntityTag {
                        pending_one_mana_cancelled: false,
                        pending_two_mana_cancelled: false,
                        cached_cost: false,
                        whispers_cost_blocks: Vec::new(),
                        entity_id,
                        controller,
                        card_id: card_id.into(),
                        tag: "COST".into(),
                        value: 2,
                        card_type: Some("SPELL".into()),
                        zone: Some("DECK".into()),
                    },
                };

            // 5A Forward (opp -> me): settles opp pending_deck_exit AND converts created["?"] -> CS2_029
            {
                let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
                fb.collectible = true;
                let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
                frost.collectible = true;
                let (mut t, mut p) = started_tracker(vec![fb, frost]);
                let code = encode_deckstring(&DeckDefinition {
                    format: 2,
                    heroes: vec![637],
                    cards: vec![(662, 1)],
                    sideboards: vec![],
                })
                .expect("deckstring");
                t.set_active_deck(&code).expect("set_active_deck");
                feed_script(
                    &mut t,
                    &mut p,
                    "+20\n:p=1\n:z=DECK\n+81\n:p=2\n:z=DECK\n+89\n:p=2\n:z=DECK\n@1 STEP=MAIN_ACTION",
                );
                t.note_deck_known(81, 2, "CS2_029", DeckKnownSource::Reveal, None);
                t.feed_power_events(
                    &[PowerEvent::ControlChange {
                        entity_id: 81,
                        card_id: String::new(),
                        from_controller: 2,
                        to_controller: 1,
                        zone: "DECK".into(),
                    }],
                    false,
                    true,
                );
                assert!(
                    t.cs.pending_deck_exit.get(&81).is_some_and(|px| px.opp)
                        && t.cs.created.get("?").copied() == Some(1),
                    "R17.14-05 5A (kind={reveal_kind}) precondition"
                );
                t.feed_power_events(&[make_reveal_event(81, 1, "CS2_029")], false, true);
                assert!(
                    t.cs.pending_deck_exit.get(&81).is_none(),
                    "R17.14-05 5A (kind={reveal_kind}): MUST settle cross-side pending_deck_exit"
                );
                assert_eq!(
                    (
                        t.cs.created.get("?").copied().unwrap_or(0),
                        t.cs.created.get("CS2_029").copied().unwrap_or(0),
                    ),
                    (0, 1),
                    "R17.14-05 5A (kind={reveal_kind}): MUST convert created[\"?\"] into created[\"CS2_029\"]"
                );
                assert!(
                    t.cs
                        .history
                        .deck_known
                        .mine
                        .get(&81)
                        .is_some_and(|k| k.card_id == "CS2_029" && !k.hidden_left_deck),
                    "R17.14-05 5A (kind={reveal_kind}): MUST retain newly written my deck_known entry for 81"
                );
            }

            // 5B Reverse (me -> opp): revealing stolen my card in opp's deck settles my pending_deck_exit & debits my remaining deck
            {
                let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
                frost.collectible = true;
                let (mut t, mut p) = started_tracker(vec![frost]);
                let code = encode_deckstring(&DeckDefinition {
                    format: 2,
                    heroes: vec![637],
                    cards: vec![(662, 1)],
                    sideboards: vec![],
                })
                .expect("deckstring");
                t.set_active_deck(&code).expect("set_active_deck");
                feed_script(
                    &mut t,
                    &mut p,
                    "+20\n:p=1\n:z=DECK\n+21\n:p=1\n:z=DECK\n+89\n:p=2\n:z=DECK\n@1 STEP=MAIN_ACTION",
                );
                t.feed_power_events(
                    &[PowerEvent::ControlChange {
                        entity_id: 20,
                        card_id: String::new(),
                        from_controller: 1,
                        to_controller: 2,
                        zone: "DECK".into(),
                    }],
                    false,
                    true,
                );
                let rem_before = t
                    .deck_vm()
                    .expect("deck_vm")
                    .cards
                    .into_iter()
                    .find(|c| c.card_id == "CS2_024")
                    .map(|c| c.remaining);
                assert_eq!(
                    rem_before,
                    Some(1),
                    "R17.14-05 5B precondition: remaining=1 before reveal"
                );
                t.feed_power_events(&[make_reveal_event(20, 2, "CS2_024")], false, true);
                let rem_after = t
                    .deck_vm()
                    .expect("deck_vm")
                    .cards
                    .into_iter()
                    .find(|c| c.card_id == "CS2_024")
                    .map(|c| c.remaining);
                assert!(
                    t.cs.pending_deck_exit.get(&20).is_none(),
                    "R17.14-05 5B (kind={reveal_kind}): MUST settle my pending_deck_exit"
                );
                assert_eq!(
                    rem_after,
                    Some(0),
                    "R17.14-05 5B (kind={reveal_kind}): revealing stolen CS2_024 in opp deck MUST debit my remaining deck to 0"
                );
                assert!(
                    t.opp_vm()
                        .deck_known
                        .iter()
                        .any(|k| k.entity_id == Some(20) && k.card_id == "CS2_024"),
                    "R17.14-05 5B (kind={reveal_kind}): MUST keep newly written opp deck_known entry for 20"
                );
            }
        }
    }

    // Part 6 (R17.14-06): Raw PowerLogParser PREMIUM EntityTag masks hidden_in_deck card_id
    {
        for owner in [1_i64, 2_i64] {
            let mut p = PowerLogParser::new();
            let _ = ranked_header(&mut p);
            let _ = scenario::lines(
                &mut p,
                "+4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
                 +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
                 +10 CS2_024\n:p=1\n:t=S\n:z=HAND\n\
                 @1 STEP=MAIN_ACTION",
            );
            let mut evs = Vec::new();
            for line in [
                "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=CS2_029",
                &format!("D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value={owner}"),
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.0500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=81 tag=ZONE value=DECK",
                "D 12:00:01.1000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=PREMIUM value=1",
                "D 12:00:01.1500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ] {
                p.handle_line_into(line, &mut evs);
            }
            let prem_in_deck: Vec<&str> = evs
                .iter()
                .filter_map(|e| match e {
                    PowerEvent::EntityTag {
                        entity_id: 81,
                        tag,
                        card_id,
                        ..
                    } if tag == "PREMIUM" => Some(card_id.as_str()),
                    _ => None,
                })
                .collect();
            assert_eq!(
                prem_in_deck,
                vec![""],
                "R17.14-06 (owner={owner}): HIDE_ENTITY + TAG_CHANGE PREMIUM=1 in DECK MUST mask card_id == \"\""
            );

            // Positive control for owner=1: drawn to my HAND, PREMIUM=2 exposes CS2_029
            if owner == 1 {
                let mut hand_evs = Vec::new();
                for line in [
                    "D 12:00:02.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=ZONE value=HAND",
                    "D 12:00:02.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=PREMIUM value=2",
                    "D 12:00:02.1000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ] {
                    p.handle_line_into(line, &mut hand_evs);
                }
                let prem_in_hand: Vec<&str> = hand_evs
                    .iter()
                    .filter_map(|e| match e {
                        PowerEvent::EntityTag {
                            entity_id: 81,
                            tag,
                            card_id,
                            ..
                        } if tag == "PREMIUM" => Some(card_id.as_str()),
                        _ => None,
                    })
                    .collect();
                assert_eq!(
                    prem_in_hand,
                    vec!["CS2_029"],
                    "R17.14-06 positive control: PREMIUM=2 in my HAND MUST expose CS2_029"
                );
            }
        }
    }
}

/// Round 17.15 (`R17.15-01..06`) final Pass 3 micro-fixes:
/// - Part 1 (`R17.15-01`): Post-draw in-deck `CreatorUpdate` on remaining Beatrix copy vs non-Beatrix card is
///   100% symmetric in World A vs B (`seen_at_hidden_exits == hidden_exits`).
/// - Part 2 (`R17.15-02`): `known_card_id_of_entity` prioritizes visible hand over `deck_origin` and guards
///   `my_deck_origin` / `opp_deck_origin` fallback on `hidden_non_top_exits == 0 && !transformed`.
/// - Part 3 (`R17.15-03`): `reconcile_revealed_deck_owner` settles only `!to_mine` pending exit; same-side return
///   and `me -> opp -> me` double steal clear `pending_deck_exit` & `"?"` without misdebiting `remaining`.
/// - Part 4 (`R17.15-04`): Raw `PowerLogParser` masks `hidden_in_deck` card face when opponent dredges my deck
///   (e.g. Disarming Elemental `REV_021`, `opp_actor == true`), while my own dredge still exposes my card face.
/// - Part 5 (`R17.15-05`): `LiveDeckReveal::Confirmed` (and `combat_reveal.rs`) pass `creator_card_id` to
///   `is_azalina_copy` so `JAIL_430` copies never debit starting deck `remaining`.
/// - Part 6 (`R17.15-06`): `note_top_creation` checks all positive creators for conflict before confirming
///   (`CREATOR=30` + `DISPLAYED_CREATOR=99` rejects instead of confirming).
#[test]
fn r17_15_01_to_06_beatrix_origin_return_dredge_azalina_and_top_conflict() {
    use hm_contract::types::DeckKnownSource;

    // Part 1 (R17.15-01): Post-draw in-deck CreatorUpdate symmetry on remaining Beatrix copy vs non-Beatrix card
    {
        let run_world = |drawn_eid: i64| {
            let cards = vec![
                minion("JAIL_397", 119_397, 5, 5, 5, &[], &[]),
                minion("CS2_182", 90, 4, 4, 5, &[], &[]),
            ];
            let (mut t, mut p) = started_tracker(cards);
            feed_script(
                &mut t,
                &mut p,
                "+50 JAIL_397\n:t=M\n:p=2\n:z=PLAY\n\
                 +91\n:p=2\n:z=DECK\n\
                 +92\n:p=2\n:z=DECK\n\
                 +99\n:p=2\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION\n@1 TURN=5\n@3 CURRENT_PLAYER=1",
            );
            t.feed_power_events(
                &[PowerEvent::BeatrixDeckCopies {
                    source: 50,
                    controller: 2,
                    copies: vec![(91, Some("CS2_182".into())), (92, Some("CS2_182".into()))],
                }],
                false,
                true,
            );
            // Hidden draw: World A draws 91 (remaining {92, 99}); World B draws 99 (remaining {91, 92})
            feed_script(
                &mut t,
                &mut p,
                &format!("@{drawn_eid} z=HAND\n@1 STEP=MAIN_ACTION"),
            );
            // Single-card in-deck CREATOR rewrite hits remaining non-92 card (99 in World A, 91 in World B)
            let hit_eid = if drawn_eid == 91 { 99 } else { 91 };
            t.feed_power_events(
                &[PowerEvent::CreatorUpdate {
                    entity_id: hit_eid,
                    controller: 2,
                    zone: "DECK".into(),
                    creator_entity_id: Some(301),
                    creator_card_id: None,
                    creator_dbf_id: None,
                }],
                false,
                true,
            );
            let detail =
                t.card_related_context("JAIL_397", Some(&scenario::ctx(MatchSide::Opp, Some(50))));
            let hl_ids: Vec<i64> = detail
                .highlight
                .as_ref()
                .map(|h| h.targets.iter().filter_map(|t| t.entity_id).collect())
                .unwrap_or_default();
            (detail.dynamic, hl_ids, t.opp_vm().deck_known)
        };
        let (da, ha, ka) = run_world(91);
        let (db, hb, kb) = run_world(99);
        assert_eq!(da, db, "R17.15-01: Beatrix pool MUST match in World A vs B");
        assert_eq!(
            ha, hb,
            "R17.15-01: post-draw in-deck CreatorUpdate MUST NOT selectively drop 91 in World B"
        );
        assert_eq!(ha, vec![91, 92], "R17.15-01: both 91 & 92 stay highlighted");
        assert_eq!(
            ka, kb,
            "R17.15-01: opp deck_known MUST match in World A vs B"
        );
    }

    // Part 2 (R17.15-02): known_card_id_of_entity without deck_known guards my_deck_origin & opp_deck_origin,
    // while prioritizing visible hand cards even after hidden exits
    {
        let make_copy_case = |side_mine: bool, trigger_hidden_exit: bool, in_visible_hand: bool| {
            let cards = vec![
                spell("CS2_029", 315, 4, Some("FIRE"), &[]),
                spell("CS2_024", 662, 2, Some("FROST"), &[]),
            ];
            let (mut t, mut p) = started_tracker(cards);
            feed_script(
                &mut t,
                &mut p,
                "+20\n:p=1\n:z=DECK\n+21\n:p=1\n:z=DECK\n\
                 +81\n:p=2\n:z=DECK\n+82\n:p=2\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION",
            );
            // Seed deck_origin WITHOUT any deck_known entry!
            if side_mine {
                t.cs.my_deck_origin.insert(20, "CS2_024".into());
            } else {
                t.cs.history.opp_deck_origin.insert(81, "CS2_029".into());
            }
            if trigger_hidden_exit {
                if side_mine {
                    // Hidden-steal 21 (unrelated card) -> my_hidden_non_top_exits == 1 while 20 stays in my deck!
                    t.feed_power_events(
                        &[PowerEvent::ControlChange {
                            entity_id: 21,
                            card_id: String::new(),
                            from_controller: 1,
                            to_controller: 2,
                            zone: "DECK".into(),
                        }],
                        false,
                        true,
                    );
                } else {
                    // Opp hidden-draws 82 -> opp_hidden_non_top_exits == 1 while 81 stays in opp deck!
                    feed_script(&mut t, &mut p, "@82 z=HAND\n@1 STEP=MAIN_ACTION");
                }
            }
            let target = if side_mine { 20 } else { 81 };
            if in_visible_hand {
                if side_mine {
                    t.cs.my_hand.insert(20, "CS2_024".into());
                } else {
                    feed_script(
                        &mut t,
                        &mut p,
                        "@81 z=HAND\n~81 CS2_029\n:p=2\n:z=HAND\n@1 STEP=MAIN_ACTION",
                    );
                }
            }
            t.feed_power_events(
                &[PowerEvent::EntityTag {
                    pending_one_mana_cancelled: false,
                    pending_two_mana_cancelled: false,
                    cached_cost: false,
                    whispers_cost_blocks: Vec::new(),
                    entity_id: 95,
                    controller: 1,
                    card_id: String::new(),
                    tag: "COPIED_FROM_ENTITY_ID".into(),
                    value: target,
                    card_type: None,
                    zone: Some("DECK".into()),
                }],
                false,
                true,
            );
            t.cs.history
                .deck_known
                .mine
                .get(&95)
                .map(|e| e.card_id.clone())
        };
        for side_mine in [true, false] {
            let expected = if side_mine { "CS2_024" } else { "CS2_029" };
            assert_eq!(
                make_copy_case(side_mine, false, false).as_deref(),
                Some(expected),
                "R17.15-02 positive control (mine={side_mine}): pre-exit deck_origin resolves when hidden_exits == 0"
            );
            assert_eq!(
                make_copy_case(side_mine, true, false),
                None,
                "R17.15-02 (mine={side_mine}): post-exit deck_origin MUST NOT leak without deck_known"
            );
            assert_eq!(
                make_copy_case(side_mine, true, true).as_deref(),
                Some(expected),
                "R17.15-02 hand priority (mine={side_mine}): visible hand card MUST resolve even when hidden_exits > 0"
            );
        }
    }

    // Part 3 (R17.15-03): Same-side return & double-steal me->opp->me never misdebit my remaining deck
    {
        for (double_steal, via_reveal) in
            [(false, false), (false, true), (true, false), (true, true)]
        {
            let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
            frost.collectible = true;
            let (mut t, mut p) = started_tracker(vec![frost]);
            let code = encode_deckstring(&DeckDefinition {
                format: 2,
                heroes: vec![637],
                cards: vec![(662, 1)],
                sideboards: vec![],
            })
            .expect("deckstring");
            t.set_active_deck(&code).expect("set_active_deck");
            feed_script(
                &mut t,
                &mut p,
                "+20\n:p=1\n:z=DECK\n+21\n:p=1\n:z=DECK\n+89\n:p=2\n:z=DECK\n@1 STEP=MAIN_ACTION",
            );
            if double_steal {
                // Hidden steal me -> opp, then hidden steal back opp -> me
                t.feed_power_events(
                    &[
                        PowerEvent::ControlChange {
                            entity_id: 20,
                            card_id: String::new(),
                            from_controller: 1,
                            to_controller: 2,
                            zone: "DECK".into(),
                        },
                        PowerEvent::ControlChange {
                            entity_id: 20,
                            card_id: String::new(),
                            from_controller: 2,
                            to_controller: 1,
                            zone: "DECK".into(),
                        },
                    ],
                    false,
                    true,
                );
                assert_eq!(
                    t.cs.created.get("?").copied().unwrap_or(0),
                    1,
                    "R17.15-03 double_steal precondition: created[\"?\"] == 1"
                );
            } else {
                // Same-side pending exit (anonymous my-deck exit to SETASIDE) + reconnect snapshot returning 20 to my DECK
                // (R17.7-04 keeps pending_deck_exit[20].mine == true across synthesized snapshot!).
                feed_script(&mut t, &mut p, "@20 z=SETASIDE\n@1 STEP=MAIN_ACTION");
                let mut p_rec = PowerLogParser::new();
                feed_script(
                    &mut t,
                    &mut p_rec,
                    "CREATE_GAME\nGameEntity EntityID=1\n:TURN=4\n:STEP=MAIN_ACTION\n\
                     Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]\n:t=PLAYER\n\
                     Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]\n:t=PLAYER\n\
                     +4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
                     +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
                     +20\n:p=1\n:z=DECK\n+21\n:p=1\n:z=DECK\n+89\n:p=2\n:z=DECK\n\
                     @1 STEP=MAIN_ACTION",
                );
                assert!(
                    t.cs.pending_deck_exit.get(&20).is_some_and(|px| px.mine),
                    "R17.15-03 same-side return precondition: pending_deck_exit[20].mine == true"
                );
            }
            let reveal_ev = if via_reveal {
                PowerEvent::Reveal {
                    deck_observation: Default::default(),
                    entity_id: 20,
                    card_id: "CS2_024".into(),
                    controller: 1,
                    zone: "DECK".into(),
                    premium: 0,
                    creator_dbf_id: None,
                    creator_card_id: None,
                    identity_changed: None,
                }
            } else {
                PowerEvent::Joust {
                    entity_id: 20,
                    card_id: "CS2_024".into(),
                    controller: 1,
                    zone: "DECK".into(),
                }
            };
            t.feed_power_events(&[reveal_ev], false, true);
            let rem = t
                .deck_vm()
                .expect("deck_vm")
                .cards
                .into_iter()
                .find(|c| c.card_id == "CS2_024")
                .map(|c| c.remaining);
            assert_eq!(
                rem,
                Some(1),
                "R17.15-03 (double_steal={double_steal}, via_reveal={via_reveal}): returning home MUST NOT debit my remaining deck!"
            );
            assert!(
                t.cs.pending_deck_exit.get(&20).is_none(),
                "R17.15-03 (double_steal={double_steal}, via_reveal={via_reveal}): pending_deck_exit[20] MUST be cleared"
            );
            assert_eq!(
                (
                    t.cs.created.get("?").copied().unwrap_or(0),
                    t.cs.created.get("CS2_024").copied().unwrap_or(0),
                ),
                (0, 0),
                "R17.15-03 (double_steal={double_steal}, via_reveal={via_reveal}): MUST undo \"?\" without creating duplicate CS2_024"
            );
            assert!(
                t.cs
                    .history
                    .deck_known
                    .mine
                    .get(&20)
                    .is_some_and(|e| e.card_id == "CS2_024" && !e.hidden_left_deck),
                "R17.15-03 (double_steal={double_steal}, via_reveal={via_reveal}): deck_known.mine[20] MUST record CS2_024"
            );
        }
    }

    // Part 4 (R17.15-04): Raw PowerLogParser REV_021 opponent dredging my hidden_in_deck card masks face
    {
        for actor_owner in [2_i64, 1_i64] {
            let mut p = PowerLogParser::new();
            let _ = ranked_header(&mut p);
            let _ = scenario::lines(
                &mut p,
                &format!(
                    "+4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
                     +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
                     +10 CS2_024\n:p=1\n:t=S\n:z=HAND\n\
                     +40 REV_021\n:p={actor_owner}\n:t=M\n:z=HAND\n:DREDGE=1\n\
                     @1 STEP=MAIN_ACTION"
                ),
            );
            let mut evs = Vec::new();
            for line in [
                "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=CS2_029",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:01.0500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=20 tag=ZONE value=DECK",
                "D 12:00:02.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=PLAY Entity=40 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
                "D 12:00:02.0100000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=40 tag=ZONE value=PLAY",
                "D 12:00:02.0200000 GameState.DebugPrintPower() -     BLOCK_START BlockType=POWER Entity=40 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
                "D 12:00:02.0300000 GameState.DebugPrintPower() -         META_DATA - Meta=HISTORY_TARGET Data=0 InfoCount=1",
                "D 12:00:02.0300000 GameState.DebugPrintPower() -             Info[0] = 20",
                "D 12:00:02.0400000 GameState.DebugPrintPower() -     BLOCK_END",
                "D 12:00:02.0500000 GameState.DebugPrintPower() - BLOCK_END",
            ] {
                p.handle_line_into(line, &mut evs);
            }
            let edge_cards: Vec<&str> = evs
                .iter()
                .filter_map(|e| match e {
                    PowerEvent::DeckEdge {
                        entity_id: 20,
                        controller: 1,
                        dredged: true,
                        card_id,
                        ..
                    } => Some(card_id.as_str()),
                    _ => None,
                })
                .collect();
            let expected = if actor_owner == 2 { "" } else { "CS2_029" };
            assert_eq!(
                edge_cards,
                vec![expected],
                "R17.15-04 (actor_owner={actor_owner}): REV_021 dredge of my hidden_in_deck card 20 MUST emit card_id={expected:?}"
            );
        }
    }

    // Part 5 (R17.15-05): LiveDeckReveal::Confirmed JAIL_430 Azalina copy never debits starting deck
    {
        for stolen_to_opp in [false, true] {
            let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
            frost.collectible = true;
            let (mut t, mut p) =
                started_tracker(vec![frost, minion("JAIL_430", 119_430, 5, 5, 5, &[], &[])]);
            let code = encode_deckstring(&DeckDefinition {
                format: 2,
                heroes: vec![637],
                cards: vec![(662, 1)],
                sideboards: vec![],
            })
            .expect("deckstring");
            t.set_active_deck(&code).expect("set_active_deck");
            feed_script(
                &mut t,
                &mut p,
                "+20\n:p=1\n:z=DECK\n+21\n:p=1\n:z=DECK\n+89\n:p=2\n:z=DECK\n@1 STEP=MAIN_ACTION",
            );
            if stolen_to_opp {
                t.feed_power_events(
                    &[PowerEvent::ControlChange {
                        entity_id: 20,
                        card_id: String::new(),
                        from_controller: 1,
                        to_controller: 2,
                        zone: "DECK".into(),
                    }],
                    false,
                    true,
                );
            }
            let reveal_ctrl = if stolen_to_opp { 2 } else { 1 };
            t.feed_power_events(
                &[PowerEvent::Reveal {
                    deck_observation: hm_core::events::LiveDeckReveal::Confirmed,
                    entity_id: 20,
                    card_id: "CS2_024".into(),
                    controller: reveal_ctrl,
                    zone: "DECK".into(),
                    premium: 0,
                    creator_dbf_id: None,
                    creator_card_id: Some("JAIL_430".into()),
                    identity_changed: None,
                }],
                false,
                true,
            );
            if !stolen_to_opp {
                // Draw & play the Azalina copy — must NOT debit starting CS2_024!
                feed_script(
                    &mut t,
                    &mut p,
                    "@20 z=HAND\n~20 CS2_024\n:p=1\n:z=HAND\n@1 STEP=MAIN_ACTION",
                );
            }
            let rem = t
                .deck_vm()
                .expect("deck_vm")
                .cards
                .into_iter()
                .find(|c| c.card_id == "CS2_024")
                .map(|c| c.remaining);
            assert_eq!(
                rem,
                Some(1),
                "R17.15-05 (stolen_to_opp={stolen_to_opp}): LiveDeckReveal::Confirmed JAIL_430 copy MUST NOT debit starting deck!"
            );
        }
    }

    // Part 6 (R17.15-06): note_top_creation with conflicting CREATOR=30 + DISPLAYED_CREATOR=99 does not confirm
    {
        for (displayed, expect_present) in [(99, false), (30, true)] {
            let (mut t, mut p) = started_tracker(vec![spell("BE_150", 131_500, 2, None, &[])]);
            feed_script(
                &mut t,
                &mut p,
                &format!(
                    "+30 BE_150\n:t=S\n:p=2\n:z=HAND\n\
                     @1 STEP=MAIN_ACTION\n@1 TURN=3\n@3 CURRENT_PLAYER=1\n\
                     >PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n\
                     +60\n:p=2\n:z=DECK\n:CREATOR=30\n:DISPLAYED_CREATOR={displayed}\n\
                     .\n@30 z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION"
                ),
            );
            let has_60 =
                t.opp_vm().deck_known.iter().any(|r| {
                    r.entity_id == Some(60) && r.source == DeckKnownSource::PlacedByEffect
                });
            assert_eq!(
                has_60, expect_present,
                "R17.15-06 (displayed={displayed}): CREATOR=30 + DISPLAYED_CREATOR={displayed} expect_present={expect_present}"
            );
        }
    }
}

/// Round 17.16 (`R17.16-01..03`) final Pass 3 zero-leak & ledger accounting regressions:
/// - Part 1 (`R17.16-01`): End-to-end `PowerLogParser -> Tracker` opponent `REV_021` (Disarming Elemental)
///   World A (`20` known `CS2_029` + `HIDE_ENTITY`) vs World B (`21` unknown) with `my_hidden_non_top_exits == 0`,
///   emitting `HISTORY_TARGET` + `COST=6` + `ZONE_POSITION=1` inside `REV_021`'s block plus a subsequent `Joust`
///   revealing `21` (zero deferred leak!), plus my-side dredge positive control.
/// - Part 2 (`R17.16-02`): End-to-end `PowerLogParser -> Tracker` opponent `SCH_259` (Sphere of Sapience)
///   World A (hidden known `30` `CS2_029`, not known top) vs World B (unknown `31`) — identical `opp_vm().deck_known`,
///   never stamps `Bottom` on `30`; plus positive controls for visible Sphere (`card_id != ""`) & publicly known top card.
/// - Part 3 (`R17.16-03`): Ledger accounting across (a) hidden generated card + reconnect return + reveal + draw,
///   (b) `JAIL_430` Azalina copy with unrelated `"?"` + reconnect return + `Reveal`/`LiveDeckReveal::Confirmed` + draw,
///   (c) `JAIL_430` Azalina copy with unrelated `"?"` + `me->opp->me` double steal + `Reveal`/`LiveDeckReveal::Confirmed` + draw,
///   (d) hidden generated card + `me->opp->me` double steal + reveal (and revealed `Zone -> DECK`) + draw.
#[test]
fn r17_16_01_to_03_rev021_sphere_and_double_steal_ledger() {
    use hm_contract::types::{DeckKnownSource, DeckPosition, DeckPositionNamed};

    // Part 1 (R17.16-01): End-to-end PowerLogParser -> Tracker REV_021 World A vs World B (my_hidden_non_top_exits == 0)
    {
        let run_rev021 = |picked: i64| {
            let cards = vec![
                minion("REV_021", 79_021, 6, 5, 5, &[], &["DREDGE"]),
                spell("CS2_029", 315, 4, Some("FIRE"), &[]),
                spell("CS2_024", 662, 2, Some("FROST"), &[]),
            ];
            let (mut t, mut p) = started_tracker(cards);
            feed_script(
                &mut t,
                &mut p,
                "+10 CS2_024\n:p=1\n:t=S\n:z=HAND\n\
                 +40 REV_021\n:p=2\n:t=M\n:z=HAND\n:DREDGE=1\n\
                 +21\n:p=1\n:z=DECK\n\
                 +22\n:p=1\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION\n@1 TURN=6\n@3 CURRENT_PLAYER=1",
            );
            // Known card 20 (CS2_029) previously revealed + HIDE_ENTITY in my deck, and 22 known Top before REV_021.
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=CS2_029",
                    "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                    "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                    "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:01.0500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=20 tag=ZONE value=DECK",
                    "D 12:00:01.1000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            t.note_deck_known(
                22,
                1,
                "CS2_024",
                DeckKnownSource::Reveal,
                Some(DeckPosition::Named(DeckPositionNamed::Top)),
            );
            // Opponent plays REV_021 dredging my deck: HISTORY_TARGET + COST=6 + ZONE_POSITION=1 on `picked` (20 vs 21)
            let rev_evs = feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:02.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=PLAY Entity=40 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
                    "D 12:00:02.0100000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=40 tag=ZONE value=PLAY",
                    "D 12:00:02.0200000 GameState.DebugPrintPower() -     BLOCK_START BlockType=POWER Entity=40 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
                    "D 12:00:02.0300000 GameState.DebugPrintPower() -         META_DATA - Meta=HISTORY_TARGET Data=0 InfoCount=1",
                    &format!("D 12:00:02.0300000 GameState.DebugPrintPower() -             Info[0] = {picked}"),
                    &format!("D 12:00:02.0350000 GameState.DebugPrintPower() -         TAG_CHANGE Entity={picked} tag=COST value=6"),
                    &format!("D 12:00:02.0380000 GameState.DebugPrintPower() -         TAG_CHANGE Entity={picked} tag=ZONE_POSITION value=1"),
                    "D 12:00:02.0400000 GameState.DebugPrintPower() -     BLOCK_END",
                    "D 12:00:02.0500000 GameState.DebugPrintPower() - BLOCK_END",
                    "D 12:00:02.0600000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            assert!(
                rev_evs.iter().any(|e| matches!(
                    e,
                    PowerEvent::DeckEdge {
                        controller: 1,
                        card_id,
                        edge: DeckPositionNamed::Top,
                        ..
                    } if card_id.is_empty()
                )),
                "R17.16-01: REV_021 block MUST emit anonymous DeckEdge(Top) on my deck: {rev_evs:?}"
            );
            assert!(
                rev_evs.iter().any(|e| matches!(
                    e,
                    PowerEvent::EntityTag {
                        entity_id: 0,
                        controller: 1,
                        tag,
                        value: 1,
                        card_id,
                        ..
                    } if tag == "ZONE_POSITION" && card_id.is_empty()
                )),
                "R17.16-01: REV_021 block MUST emit anonymized EntityTag(entity_id=0, ZONE_POSITION=1): {rev_evs:?}"
            );
            assert!(
                rev_evs.iter().any(|e| matches!(
                    e,
                    PowerEvent::EntityTag {
                        controller: 1,
                        tag,
                        value: 6,
                        card_id,
                        ..
                    } if tag == "COST" && card_id.is_empty()
                )),
                "R17.16-01: REV_021 block MUST emit anonymous EntityTag(COST=6): {rev_evs:?}"
            );
            let top_after_rev = t.deck_vm().expect("deck_vm").top_known;
            let entry_20 =
                t.cs.history
                    .deck_known
                    .mine
                    .get(&20)
                    .map(|e| (e.position, e.observed_cost));
            // Deferred World B leak check: Joust subsequently reveals unknown 21 -> MUST NOT inherit stale ZONE_POSITION=1!
            t.feed_power_events(
                &[PowerEvent::Joust {
                    entity_id: 21,
                    card_id: "CS2_024".into(),
                    controller: 1,
                    zone: "DECK".into(),
                }],
                false,
                true,
            );
            let top_after_joust = t.deck_vm().expect("deck_vm").top_known;
            let entry_21_pos =
                t.cs.history
                    .deck_known
                    .mine
                    .get(&21)
                    .and_then(|e| e.position);
            (top_after_rev, entry_20, top_after_joust, entry_21_pos)
        };
        let (top_a, e20_a, jtop_a, e21_a) = run_rev021(20);
        let (top_b, e20_b, jtop_b, e21_b) = run_rev021(21);
        assert_eq!(
            top_a, top_b,
            "R17.16-01: REV_021 top_known MUST be identical in World A (20) vs World B (21)"
        );
        assert!(
            top_a.is_empty(),
            "R17.16-01: REV_021 MUST symmetrically clear prior top_known without promoting 20: {top_a:?}"
        );
        assert_eq!(
            e20_a, e20_b,
            "R17.16-01: deck_known.mine[20] (position, observed_cost) MUST be identical in World A vs B"
        );
        assert_eq!(
            e20_a,
            Some((None, None)),
            "R17.16-01: 20 MUST NOT receive Top or observed_cost=6 from opp REV_021"
        );
        assert_eq!(
            (jtop_a, e21_a),
            (jtop_b, e21_b),
            "R17.16-01: deferred Joust reveal of 21 MUST NOT leak stale ZONE_POSITION=1 in World B"
        );
        assert_eq!(
            e21_b, None,
            "R17.16-01: 21 MUST have position=None after Joust in World B"
        );

        // Positive control: my own dredge on my deck (actor_owner=1) DOES set 20 as Top!
        let (mut t, mut p) = started_tracker(vec![
            minion("REV_021", 79_021, 6, 5, 5, &[], &["DREDGE"]),
            spell("CS2_029", 315, 4, Some("FIRE"), &[]),
            spell("CS2_024", 662, 2, Some("FROST"), &[]),
        ]);
        feed_script(
            &mut t,
            &mut p,
            "+10 CS2_024\n:p=1\n:t=S\n:z=HAND\n\
             +40 REV_021\n:p=1\n:t=M\n:z=HAND\n:DREDGE=1\n\
             +20 CS2_029\n:p=1\n:t=S\n:z=DECK\n\
             +21\n:p=1\n:z=DECK\n\
             @1 STEP=MAIN_ACTION\n@1 TURN=6\n@2 CURRENT_PLAYER=1",
        );
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:02.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=PLAY Entity=40 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
                "D 12:00:02.0100000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=40 tag=ZONE value=PLAY",
                "D 12:00:02.0200000 GameState.DebugPrintPower() -     BLOCK_START BlockType=POWER Entity=40 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
                "D 12:00:02.0300000 GameState.DebugPrintPower() -         META_DATA - Meta=HISTORY_TARGET Data=0 InfoCount=1",
                "D 12:00:02.0300000 GameState.DebugPrintPower() -             Info[0] = 20",
                "D 12:00:02.0400000 GameState.DebugPrintPower() -     BLOCK_END",
                "D 12:00:02.0500000 GameState.DebugPrintPower() - BLOCK_END",
                "D 12:00:02.0600000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        assert!(
            t.deck_vm()
                .expect("deck_vm")
                .top_known
                .iter()
                .any(|k| k.entity_id == Some(20) && k.card_id == "CS2_029"),
            "R17.16-01 positive control: my own dredge MUST mark 20 as Top"
        );
    }

    // Part 2 (R17.16-02): End-to-end PowerLogParser -> Tracker opp Sphere of Sapience (SCH_259) World A vs B
    {
        let run_sphere = |linked_eid: i64, publicly_known_top: bool, reveal_face: bool| {
            let cards = vec![
                card("SCH_259", 59_151, "WEAPON"),
                spell("SCH_259t", 59_152, 0, None, &[]),
                spell("CS2_029", 315, 4, Some("FIRE"), &[]),
            ];
            let (mut t, mut p) = started_tracker(cards);
            // Register opponent player name so DebugPrintEntityChoices resolves Player=Bob#222 -> controller 2
            feed_raw(
                &mut t,
                &mut p,
                &["D 12:00:00.1000000 GameState.DebugPrintGame() - PlayerID=2, PlayerName=Bob#222"],
            );
            feed_script(
                &mut t,
                &mut p,
                "+10 CS2_029\n:p=1\n:t=S\n:z=HAND\n\
                 +42 SCH_259\n:p=2\n:t=W\n:z=PLAY\n\
                 +30\n:p=2\n:z=DECK\n\
                 +31\n:p=2\n:z=DECK\n\
                 +32\n:p=2\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION\n@1 TURN=4\n@3 CURRENT_PLAYER=1",
            );
            // Reveal 30 (CS2_029) in opp deck; hide it unless testing visible Sphere (`reveal_face == true`).
            let mut reveal_lines = vec![
                "D 12:00:00.5000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=30 CardID=CS2_029",
                "D 12:00:00.5000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.5000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                "D 12:00:00.5000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            ];
            if !reveal_face {
                reveal_lines.push(
                    "D 12:00:00.5500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=30 tag=ZONE value=DECK",
                );
            }
            reveal_lines.push(
                "D 12:00:00.6000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            );
            feed_raw(&mut t, &mut p, &reveal_lines);
            if publicly_known_top {
                t.note_deck_known(
                    30,
                    2,
                    "CS2_029",
                    DeckKnownSource::Reveal,
                    Some(DeckPosition::Named(DeckPositionNamed::Top)),
                );
            }
            feed_script(
                &mut t,
                &mut p,
                ">TRIGGER 42 0 TRIGGER_VISUAL\n+51\n:p=2\n:z=SETASIDE\n+52\n:p=2\n:z=SETASIDE\n.",
            );
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:01.0000000 GameState.DebugPrintEntityChoices() - id=13 Player=Bob#222 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1",
                    "D 12:00:01.0000000 GameState.DebugPrintEntityChoices() - Source=[entityName=Sphere id=42 zone=PLAY zonePos=0 cardId=SCH_259 player=2]",
                    "D 12:00:01.0000000 GameState.DebugPrintEntityChoices() - Entities[0]=[entityName=UNKNOWN ENTITY id=51 zone=SETASIDE zonePos=0 cardId= player=2]",
                    "D 12:00:01.0000000 GameState.DebugPrintEntityChoices() - Entities[1]=[entityName=UNKNOWN ENTITY id=52 zone=SETASIDE zonePos=0 cardId= player=2]",
                    "D 12:00:02.0000000 GameState.DebugPrintEntitiesChosen() - id=13 Player=Bob#222 EntitiesCount=1",
                    "D 12:00:02.0000000 GameState.DebugPrintEntitiesChosen() - Entities[0]=[entityName=UNKNOWN ENTITY id=52 zone=SETASIDE zonePos=0 cardId= player=2]",
                ],
            );
            let show_51 = if reveal_face {
                format!(
                    "~51 CS2_029\n:p=2\n:t=S\n:z=GRAVEYARD\n:CREATOR=42\n:LINKED_ENTITY={linked_eid}\n:COPIED_FROM_ENTITY_ID={linked_eid}"
                )
            } else {
                format!(
                    "@51 z=GRAVEYARD\n@51 CREATOR=42\n@51 LINKED_ENTITY={linked_eid}\n@51 COPIED_FROM_ENTITY_ID={linked_eid}"
                )
            };
            let sphere_evs = scenario::lines(
                &mut p,
                &format!(
                    "~52 SCH_259t\n:p=2\n:t=S\n:z=GRAVEYARD\n:CREATOR=42\n{show_51}\n@42 DAMAGE=1\n@1 STEP=MAIN_ACTION"
                ),
            );
            assert!(
                sphere_evs.iter().any(|e| matches!(
                    e,
                    PowerEvent::DeckTopToBottom {
                        controller: 2,
                        entity_id,
                        card_id,
                    } if *entity_id == Some(linked_eid)
                        && (if reveal_face { card_id == "CS2_029" } else { card_id.is_empty() })
                )),
                "R17.16-02: Sphere resolution MUST emit DeckTopToBottom(linked={linked_eid}, reveal={reveal_face}): {sphere_evs:?}"
            );
            t.feed_power_events(&sphere_evs, false, true);
            t.opp_vm().deck_known
        };
        let wa = run_sphere(30, false, false);
        let wb = run_sphere(31, false, false);
        assert_eq!(
            wa, wb,
            "R17.16-02: hidden opp Sphere of Sapience MUST produce identical opp deck_known in World A (30) vs World B (31)"
        );
        assert_eq!(
            wa.iter()
                .find(|k| k.entity_id == Some(30))
                .and_then(|k| k.position),
            None,
            "R17.16-02: hidden Sphere MUST NOT stamp Bottom on previously revealed CS2_029: {wa:?}"
        );
        // Positive control 1: publicly known top card 30 moved to bottom by hidden Sphere DOES stamp Bottom!
        let pos_top = run_sphere(30, true, false);
        assert_eq!(
            pos_top
                .iter()
                .find(|k| k.entity_id == Some(30))
                .and_then(|k| k.position),
            Some(DeckPosition::Named(DeckPositionNamed::Bottom)),
            "R17.16-02 positive control: publicly known top 30 moved by Sphere MUST become Bottom"
        );
        // Positive control 2: visible Sphere choice (`card_id == "CS2_029"`) DOES stamp Bottom!
        let pos_vis = run_sphere(30, false, true);
        assert_eq!(
            pos_vis
                .iter()
                .find(|k| k.entity_id == Some(30))
                .and_then(|k| k.position),
            Some(DeckPosition::Named(DeckPositionNamed::Bottom)),
            "R17.16-02 positive control: visible Sphere (`card_id != \"\"`) MUST stamp Bottom"
        );
    }

    // Part 3 (R17.16-03): Ledger accounting for reconnect return & me->opp->me double steal (hidden gen & JAIL_430 Azalina)
    {
        let make_tracker = || {
            let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
            frost.collectible = true;
            let (mut t, mut p) =
                started_tracker(vec![frost, minion("JAIL_430", 119_430, 5, 5, 5, &[], &[])]);
            let code = encode_deckstring(&DeckDefinition {
                format: 2,
                heroes: vec![637],
                cards: vec![(662, 1)],
                sideboards: vec![],
            })
            .expect("deckstring");
            t.set_active_deck(&code).expect("set_active_deck");
            feed_script(
                &mut t,
                &mut p,
                "+20\n:p=1\n:z=DECK\n+21\n:p=1\n:z=DECK\n+89\n:p=2\n:z=DECK\n@1 STEP=MAIN_ACTION",
            );
            (t, p)
        };
        let rem_frost = |t: &Tracker| {
            t.deck_vm()
                .expect("deck_vm")
                .cards
                .into_iter()
                .find(|c| c.card_id == "CS2_024")
                .map(|c| c.remaining)
        };
        let reconnect_with_deck = |t: &mut Tracker, extra_deck: &str| {
            let mut p_rec = PowerLogParser::new();
            feed_script(
                t,
                &mut p_rec,
                &format!(
                    "CREATE_GAME\nGameEntity EntityID=1\n:TURN=4\n:STEP=MAIN_ACTION\n\
                     Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]\n:t=PLAYER\n\
                     Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]\n:t=PLAYER\n\
                     +4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
                     +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
                     +20\n:p=1\n:z=DECK\n+21\n:p=1\n:z=DECK\n{extra_deck}+89\n:p=2\n:z=DECK\n\
                     @1 STEP=MAIN_ACTION"
                ),
            );
            p_rec
        };

        // 3a: Hidden generated card 60 (created["?"] == 1) + reconnect return + reveal + draw
        {
            let (mut t, mut p) = make_tracker();
            feed_script(
                &mut t,
                &mut p,
                "+60\n:p=1\n:z=DECK\n@60 z=SETASIDE\n@1 STEP=MAIN_ACTION",
            );
            assert_eq!(t.cs.created.get("?").copied().unwrap_or(0), 1);
            let mut p_rec = reconnect_with_deck(&mut t, "+60\n:p=1\n:z=DECK\n");
            t.feed_power_events(
                &[PowerEvent::Joust {
                    entity_id: 60,
                    card_id: "CS2_024".into(),
                    controller: 1,
                    zone: "DECK".into(),
                }],
                false,
                true,
            );
            assert_eq!(
                (
                    t.cs.created.get("?").copied().unwrap_or(0),
                    t.cs.created.get("CS2_024").copied().unwrap_or(0),
                    rem_frost(&t),
                ),
                (0, 1, Some(1)),
                "R17.16-03 3a: hidden gen reconnect return reveal MUST convert ? -> CS2_024 without losing generated flag"
            );
            feed_script(
                &mut t,
                &mut p_rec,
                "@60 z=HAND\n~60 CS2_024\n:p=1\n:z=HAND\n@1 STEP=MAIN_ACTION",
            );
            assert_eq!(
                (
                    t.cs.created.get("?").copied().unwrap_or(0),
                    t.cs.created.get("CS2_024").copied().unwrap_or(0),
                    rem_frost(&t),
                ),
                (0, 0, Some(1)),
                "R17.16-03 3a: drawing returned hidden gen MUST debit created[CS2_024] -> 0 and keep starting remaining=1"
            );
        }

        // 3b & 3c: JAIL_430 Azalina copy (20) with unrelated hidden gen 70 (created["?"] == 1),
        // tested for BOTH reconnect return (3b) and me->opp->me double steal (3c), via both Reveal and LiveDeckReveal::Confirmed!
        for double_steal in [false, true] {
            for confirmed_variant in [false, true] {
                let (mut t, mut p) = make_tracker();
                // Unrelated hidden generated card 70 keeps created["?"] == 1
                feed_script(&mut t, &mut p, "+70\n:p=1\n:z=DECK\n@1 STEP=MAIN_ACTION");
                assert_eq!(t.cs.created.get("?").copied().unwrap_or(0), 1);
                let mut p_active = if double_steal {
                    t.feed_power_events(
                        &[
                            PowerEvent::ControlChange {
                                entity_id: 20,
                                card_id: String::new(),
                                from_controller: 1,
                                to_controller: 2,
                                zone: "DECK".into(),
                            },
                            PowerEvent::ControlChange {
                                entity_id: 20,
                                card_id: String::new(),
                                from_controller: 2,
                                to_controller: 1,
                                zone: "DECK".into(),
                            },
                        ],
                        false,
                        true,
                    );
                    p
                } else {
                    feed_script(&mut t, &mut p, "@20 z=SETASIDE\n@1 STEP=MAIN_ACTION");
                    reconnect_with_deck(&mut t, "+70\n:p=1\n:z=DECK\n")
                };
                let obs = if confirmed_variant {
                    hm_core::events::LiveDeckReveal::Confirmed
                } else {
                    Default::default()
                };
                t.feed_power_events(
                    &[PowerEvent::Reveal {
                        deck_observation: obs,
                        entity_id: 20,
                        card_id: "CS2_024".into(),
                        controller: 1,
                        zone: "DECK".into(),
                        premium: 0,
                        creator_dbf_id: None,
                        creator_card_id: Some("JAIL_430".into()),
                        identity_changed: None,
                    }],
                    false,
                    true,
                );
                assert_eq!(
                    (
                        t.cs.created.get("?").copied().unwrap_or(0),
                        t.cs.created.get("CS2_024").copied().unwrap_or(0),
                        rem_frost(&t),
                    ),
                    (1, 1, Some(1)),
                    "R17.16-03 3b/3c (double={double_steal}, conf={confirmed_variant}): JAIL_430 reveal MUST keep unrelated ?=1, set created[CS2_024]=1, remaining=1"
                );
                feed_script(
                    &mut t,
                    &mut p_active,
                    "@20 z=HAND\n~20 CS2_024\n:p=1\n:z=HAND\n@1 STEP=MAIN_ACTION",
                );
                assert_eq!(
                    (
                        t.cs.created.get("?").copied().unwrap_or(0),
                        t.cs.created.get("CS2_024").copied().unwrap_or(0),
                        rem_frost(&t),
                    ),
                    (1, 0, Some(1)),
                    "R17.16-03 3b/3c (double={double_steal}, conf={confirmed_variant}): drawing JAIL_430 MUST debit created[CS2_024] -> 0 and keep starting remaining=1"
                );
            }
        }

        // 3d: Hidden generated card 60 (created["?"] == 1) + me->opp->me double steal + reveal (Joust & Zone->DECK) + draw
        for via_zone_return in [false, true] {
            let (mut t, mut p) = make_tracker();
            feed_script(&mut t, &mut p, "+60\n:p=1\n:z=DECK\n@1 STEP=MAIN_ACTION");
            assert_eq!(t.cs.created.get("?").copied().unwrap_or(0), 1);
            t.feed_power_events(
                &[
                    PowerEvent::ControlChange {
                        entity_id: 60,
                        card_id: String::new(),
                        from_controller: 1,
                        to_controller: 2,
                        zone: "DECK".into(),
                    },
                    PowerEvent::ControlChange {
                        entity_id: 60,
                        card_id: String::new(),
                        from_controller: 2,
                        to_controller: 1,
                        zone: "DECK".into(),
                    },
                ],
                false,
                true,
            );
            assert_eq!(t.cs.created.get("?").copied().unwrap_or(0), 2);
            if via_zone_return {
                // Revealed ZoneChange return to my DECK after double steal (exercises apply_deck_zone mirror!)
                feed_script(
                    &mut t,
                    &mut p,
                    "@60 z=SETASIDE\n~60 CS2_024\n:p=1\n:t=S\n:z=DECK\n@1 STEP=MAIN_ACTION",
                );
            } else {
                t.feed_power_events(
                    &[PowerEvent::Joust {
                        entity_id: 60,
                        card_id: "CS2_024".into(),
                        controller: 1,
                        zone: "DECK".into(),
                    }],
                    false,
                    true,
                );
            }
            assert_eq!(
                (
                    t.cs.created.get("?").copied().unwrap_or(0),
                    t.cs.created.get("CS2_024").copied().unwrap_or(0),
                    rem_frost(&t),
                ),
                (0, 1, Some(1)),
                "R17.16-03 3d (via_zone={via_zone_return}): double-stolen hidden gen reveal MUST undo synthetic ? and convert original ? -> CS2_024"
            );
            feed_script(
                &mut t,
                &mut p,
                "@60 z=HAND\n~60 CS2_024\n:p=1\n:z=HAND\n@1 STEP=MAIN_ACTION",
            );
            assert_eq!(
                (
                    t.cs.created.get("?").copied().unwrap_or(0),
                    t.cs.created.get("CS2_024").copied().unwrap_or(0),
                    rem_frost(&t),
                ),
                (0, 0, Some(1)),
                "R17.16-03 3d (via_zone={via_zone_return}): drawing double-stolen hidden gen MUST leave ?=0, created[CS2_024]=0, remaining=1"
            );
        }
    }
}

/// Round 17.17 (`R17.17-01`) parser zero-leak suite:
/// Face-up created-in-deck (`FULL_ENTITY CardID=CS2_029 ZONE=DECK`, NO `HIDE_ENTITY`) across
/// (1a) opp `REV_021` `HISTORY_TARGET` + `COST=6` + `ZONE_POSITION=1`, (1b) opp `DREDGE` on opp deck,
/// (1c) opp `SCH_259` Sphere of Sapience, (1d) opp `TID_714` Lavagorger, and (1e) definition-block
/// `ControlChange` (`game_over.rs:474`) setting `hidden_in_deck = true` — World A vs World B identical + positive controls.
#[test]
fn r17_17_01_faceup_deck_parser_zero_leak() {
    use hm_contract::types::{DeckKnownSource, DeckPosition, DeckPositionNamed};

    // Part 1 (R17.17-01): Face-up created-in-deck & JOUST-revealed zero-leak across all 5 parser sites
    {
        // 1a: Opp REV_021 on my deck with face-up created card (NO HIDE_ENTITY) vs unknown
        let run_rev021_faceup = |picked: i64| {
            let cards = vec![
                minion("REV_021", 79_021, 6, 5, 5, &[], &["DREDGE"]),
                spell("CS2_029", 315, 4, Some("FIRE"), &[]),
                spell("CS2_024", 662, 2, Some("FROST"), &[]),
            ];
            let (mut t, mut p) = started_tracker(cards);
            feed_script(
                &mut t,
                &mut p,
                "+10 CS2_024\n:p=1\n:t=S\n:z=HAND\n\
                 +40 REV_021\n:p=2\n:t=M\n:z=HAND\n:DREDGE=1\n\
                 +21\n:p=1\n:z=DECK\n\
                 +22\n:p=1\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION\n@1 TURN=6\n@3 CURRENT_PLAYER=1",
            );
            // Face-up created in my deck (e.g. Plague/Bomb): NO HIDE_ENTITY, NO REVEALED=1!
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=CS2_029",
                    "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                    "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                    "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:01.1000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            t.note_deck_known(
                22,
                1,
                "CS2_024",
                DeckKnownSource::Reveal,
                Some(DeckPosition::Named(DeckPositionNamed::Top)),
            );
            let rev_evs = feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:02.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=PLAY Entity=40 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
                    "D 12:00:02.0100000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=40 tag=ZONE value=PLAY",
                    "D 12:00:02.0200000 GameState.DebugPrintPower() -     BLOCK_START BlockType=POWER Entity=40 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
                    "D 12:00:02.0300000 GameState.DebugPrintPower() -         META_DATA - Meta=HISTORY_TARGET Data=0 InfoCount=1",
                    &format!("D 12:00:02.0300000 GameState.DebugPrintPower() -             Info[0] = {picked}"),
                    &format!("D 12:00:02.0350000 GameState.DebugPrintPower() -         TAG_CHANGE Entity={picked} tag=COST value=6"),
                    &format!("D 12:00:02.0380000 GameState.DebugPrintPower() -         TAG_CHANGE Entity={picked} tag=ZONE_POSITION value=1"),
                    "D 12:00:02.0400000 GameState.DebugPrintPower() -     BLOCK_END",
                    "D 12:00:02.0500000 GameState.DebugPrintPower() - BLOCK_END",
                    "D 12:00:02.0600000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            assert!(
                rev_evs.iter().any(|e| matches!(
                    e,
                    PowerEvent::DeckEdge {
                        controller: 1,
                        card_id,
                        edge: DeckPositionNamed::Top,
                        ..
                    } if card_id.is_empty()
                )),
                "R17.17-01 1a: opp REV_021 on face-up created card MUST emit empty-face DeckEdge: {rev_evs:?}"
            );
            assert!(
                rev_evs.iter().any(|e| matches!(
                    e,
                    PowerEvent::EntityTag {
                        controller: 1,
                        tag,
                        value: 6,
                        card_id,
                        ..
                    } if tag == "COST" && card_id.is_empty()
                )),
                "R17.17-01 1a: opp REV_021 on face-up created card MUST mask COST card_id to empty: {rev_evs:?}"
            );
            assert!(
                rev_evs.iter().any(|e| matches!(
                    e,
                    PowerEvent::EntityTag {
                        entity_id: 0,
                        controller: 1,
                        tag,
                        value: 1,
                        card_id,
                        ..
                    } if tag == "ZONE_POSITION" && card_id.is_empty()
                )),
                "R17.17-01 1a: opp REV_021 MUST anonymize ZONE_POSITION to entity_id=0: {rev_evs:?}"
            );
            let top = t.deck_vm().expect("deck_vm").top_known;
            let e20 =
                t.cs.history
                    .deck_known
                    .mine
                    .get(&20)
                    .map(|e| (e.position, e.observed_cost));
            (top, e20)
        };
        let (ta, e20_a) = run_rev021_faceup(20);
        let (tb, e20_b) = run_rev021_faceup(21);
        assert_eq!(
            (ta.clone(), e20_a),
            (tb, e20_b),
            "R17.17-01 1a: face-up created card MUST NOT leak in World A vs World B during opp REV_021"
        );
        assert!(ta.is_empty() && e20_a == Some((None, None)));

        // 1b: Opp DREDGE on opp deck with face-up created card (30) vs unknown (31), plus REVEALED=1 positive control
        let run_opp_dredge = |picked: i64, revealed_tag: bool| {
            let cards = vec![
                minion("REV_021", 79_021, 6, 5, 5, &[], &["DREDGE"]),
                spell("CS2_029", 315, 4, Some("FIRE"), &[]),
                spell("CS2_024", 662, 2, Some("FROST"), &[]),
            ];
            let (mut t, mut p) = started_tracker(cards);
            feed_script(
                &mut t,
                &mut p,
                "+10 CS2_024\n:p=1\n:t=S\n:z=HAND\n\
                 +40 REV_021\n:p=2\n:t=M\n:z=HAND\n:DREDGE=1\n\
                 +31\n:p=2\n:z=DECK\n\
                 +32\n:p=2\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION\n@1 TURN=6\n@3 CURRENT_PLAYER=1",
            );
            let mut create_30 = vec![
                "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=30 CardID=CS2_029",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            ];
            if revealed_tag {
                create_30.push(
                    "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=REVEALED value=1",
                );
            }
            create_30.push(
                "D 12:00:01.1000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            );
            feed_raw(&mut t, &mut p, &create_30);
            t.note_deck_known(
                32,
                2,
                "CS2_024",
                DeckKnownSource::Reveal,
                Some(DeckPosition::Named(DeckPositionNamed::Top)),
            );
            let evs = feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:02.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=PLAY Entity=40 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
                    "D 12:00:02.0100000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=40 tag=ZONE value=PLAY",
                    "D 12:00:02.0200000 GameState.DebugPrintPower() -     BLOCK_START BlockType=POWER Entity=40 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
                    "D 12:00:02.0300000 GameState.DebugPrintPower() -         META_DATA - Meta=HISTORY_TARGET Data=0 InfoCount=1",
                    &format!("D 12:00:02.0300000 GameState.DebugPrintPower() -             Info[0] = {picked}"),
                    "D 12:00:02.0400000 GameState.DebugPrintPower() -     BLOCK_END",
                    "D 12:00:02.0500000 GameState.DebugPrintPower() - BLOCK_END",
                    "D 12:00:02.0600000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            assert!(
                evs.iter().any(|e| matches!(
                    e,
                    PowerEvent::DeckEdge {
                        controller: 2,
                        card_id,
                        edge: DeckPositionNamed::Top,
                        dredged: true,
                        ..
                    } if (revealed_tag && card_id == "CS2_029") || (!revealed_tag && card_id.is_empty())
                )),
                "R17.17-01 1b: unexpected DeckEdge event (revealed={revealed_tag}): {evs:?}"
            );
            t.opp_vm().deck_known
        };
        let da = run_opp_dredge(30, false);
        let db = run_opp_dredge(31, false);
        assert_eq!(
            da, db,
            "R17.17-01 1b: opp DREDGE on face-up created opp card MUST be identical in World A vs World B"
        );
        assert_eq!(
            da.iter()
                .find(|k| k.entity_id == Some(30))
                .and_then(|k| k.position),
            None
        );
        let d_pos = run_opp_dredge(30, true);
        assert_eq!(
            d_pos
                .iter()
                .find(|k| k.entity_id == Some(30))
                .and_then(|k| k.position),
            Some(DeckPosition::Named(DeckPositionNamed::Top)),
            "R17.17-01 1b positive control: REVEALED=1 opp dredge MUST mark 30 as Top"
        );

        // 1c: Opp SCH_259 (Sphere of Sapience) on face-up created opp card (NO HIDE_ENTITY) vs unknown
        let run_sphere_faceup = |linked_eid: i64, reveal_option: bool| {
            let cards = vec![
                card("SCH_259", 59_151, "WEAPON"),
                spell("SCH_259t", 59_152, 0, None, &[]),
                spell("CS2_029", 315, 4, Some("FIRE"), &[]),
            ];
            let (mut t, mut p) = started_tracker(cards);
            feed_raw(
                &mut t,
                &mut p,
                &["D 12:00:00.1000000 GameState.DebugPrintGame() - PlayerID=2, PlayerName=Bob#222"],
            );
            feed_script(
                &mut t,
                &mut p,
                "+10 CS2_029\n:p=1\n:t=S\n:z=HAND\n\
                 +42 SCH_259\n:p=2\n:t=W\n:z=PLAY\n\
                 +31\n:p=2\n:z=DECK\n\
                 +32\n:p=2\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION\n@1 TURN=4\n@3 CURRENT_PLAYER=1",
            );
            // Face-up created in opp deck (NO HIDE_ENTITY!)
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:00.5000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=30 CardID=CS2_029",
                    "D 12:00:00.5000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:00.5000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                    "D 12:00:00.5000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.6000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            feed_script(
                &mut t,
                &mut p,
                ">TRIGGER 42 0 TRIGGER_VISUAL\n+51\n:p=2\n:z=SETASIDE\n+52\n:p=2\n:z=SETASIDE\n.",
            );
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:01.0000000 GameState.DebugPrintEntityChoices() - id=13 Player=Bob#222 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1",
                    "D 12:00:01.0000000 GameState.DebugPrintEntityChoices() - Source=[entityName=Sphere id=42 zone=PLAY zonePos=0 cardId=SCH_259 player=2]",
                    "D 12:00:01.0000000 GameState.DebugPrintEntityChoices() - Entities[0]=[entityName=UNKNOWN ENTITY id=51 zone=SETASIDE zonePos=0 cardId= player=2]",
                    "D 12:00:01.0000000 GameState.DebugPrintEntityChoices() - Entities[1]=[entityName=UNKNOWN ENTITY id=52 zone=SETASIDE zonePos=0 cardId= player=2]",
                    "D 12:00:02.0000000 GameState.DebugPrintEntitiesChosen() - id=13 Player=Bob#222 EntitiesCount=1",
                    "D 12:00:02.0000000 GameState.DebugPrintEntitiesChosen() - Entities[0]=[entityName=UNKNOWN ENTITY id=52 zone=SETASIDE zonePos=0 cardId= player=2]",
                ],
            );
            let opt_51 = if reveal_option {
                format!(
                    "~51 CS2_029\n:p=2\n:t=S\n:z=GRAVEYARD\n:CREATOR=42\n:LINKED_ENTITY={linked_eid}\n:COPIED_FROM_ENTITY_ID={linked_eid}"
                )
            } else {
                format!(
                    "@51 z=GRAVEYARD\n@51 CREATOR=42\n@51 LINKED_ENTITY={linked_eid}\n@51 COPIED_FROM_ENTITY_ID={linked_eid}"
                )
            };
            let evs = scenario::lines(
                &mut p,
                &format!(
                    "~52 SCH_259t\n:p=2\n:t=S\n:z=GRAVEYARD\n:CREATOR=42\n{opt_51}\n@42 DAMAGE=1\n@1 STEP=MAIN_ACTION"
                ),
            );
            assert!(
                evs.iter().any(|e| matches!(
                    e,
                    PowerEvent::DeckTopToBottom {
                        controller: 2,
                        entity_id,
                        card_id,
                    } if *entity_id == Some(linked_eid)
                        && ((reveal_option && card_id == "CS2_029") || (!reveal_option && card_id.is_empty()))
                )),
                "R17.17-01 1c: unexpected Sphere DeckTopToBottom (reveal_option={reveal_option}): {evs:?}"
            );
            t.feed_power_events(&evs, false, true);
            t.opp_vm().deck_known
        };
        let sa = run_sphere_faceup(30, false);
        let sb = run_sphere_faceup(31, false);
        assert_eq!(
            sa, sb,
            "R17.17-01 1c: opp SCH_259 on face-up created opp card MUST be identical in World A vs World B"
        );
        assert_eq!(
            sa.iter()
                .find(|k| k.entity_id == Some(30))
                .and_then(|k| k.position),
            None
        );
        let s_pos = run_sphere_faceup(30, true);
        assert_eq!(
            s_pos
                .iter()
                .find(|k| k.entity_id == Some(30))
                .and_then(|k| k.position),
            Some(DeckPosition::Named(DeckPositionNamed::Bottom)),
            "R17.17-01 1c positive control: revealed Sphere choice option MUST mark 30 Bottom"
        );

        // 1d: Opp TID_714 (Lavagorger) on face-up created opp card (COST=4, NO HIDE_ENTITY) vs unknown
        let run_lavagorger_faceup = |linked_eid: i64, reveal_option: bool| {
            let cards = vec![
                minion("TID_714", 75_714, 4, 3, 4, &["ELEMENTAL"], &["DREDGE"]),
                card("HERO_01ag", 90_001, "HERO"),
                spell("CS2_029", 315, 4, Some("FIRE"), &[]),
            ];
            let (mut t, mut p) = started_tracker(cards);
            feed_raw(
                &mut t,
                &mut p,
                &["D 12:00:00.1000000 GameState.DebugPrintGame() - PlayerID=2, PlayerName=Bob#222"],
            );
            feed_script(
                &mut t,
                &mut p,
                "+85 HERO_01ag\n:p=2\n:t=H\n:z=PLAY\n:ARMOR=2\n@3 HERO_ENTITY=85\n\
                 +43 TID_714\n:p=2\n:t=M\n:z=HAND\n\
                 +31\n:p=2\n:z=DECK\n\
                 +32\n:p=2\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION\n@1 TURN=5\n@3 CURRENT_PLAYER=1",
            );
            // Face-up created in opp deck with COST=4 (NO HIDE_ENTITY!)
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:00.5000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=30 CardID=CS2_029",
                    "D 12:00:00.5000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:00.5000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                    "D 12:00:00.5000000 GameState.DebugPrintPower() -     tag=COST value=4",
                    "D 12:00:00.5000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.6000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            feed_script(
                &mut t,
                &mut p,
                ">PLAY 43 0\n@43 z=PLAY\n>POWER 43 0\n+71\n:p=2\n:z=SETASIDE\n+72\n:p=2\n:z=SETASIDE",
            );
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:01.0000000 GameState.DebugPrintEntityChoices() - id=14 Player=Bob#222 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1",
                    "D 12:00:01.0000000 GameState.DebugPrintEntityChoices() - Source=43",
                    "D 12:00:01.0000000 GameState.DebugPrintEntityChoices() - Entities[0]=71",
                    "D 12:00:01.0000000 GameState.DebugPrintEntityChoices() - Entities[1]=72",
                    "D 12:00:02.0000000 GameState.DebugPrintEntitiesChosen() - id=14 Player=Bob#222 EntitiesCount=1",
                    "D 12:00:02.0000000 GameState.DebugPrintEntitiesChosen() - Entities[0]=72",
                ],
            );
            let opt_72 = if reveal_option {
                format!("~72 CS2_029\n:p=2\n:t=S\n:z=SETASIDE\n:1565={linked_eid}\n:COST=3")
            } else {
                format!("@72 1565={linked_eid}")
            };
            let evs = scenario::lines(
                &mut p,
                &format!(
                    "{opt_72}\nMETA_DATA - Meta=HISTORY_TARGET Data=0 InfoCount=1\nInfo[0] = {linked_eid}\n\
                     SUB_SPELL_START - SpellPrefabGUID=ReuseFX_Physical_BuffImpact_Armor_Super_Midair:29b87804598da434c835e91af43d9e60 Source=43 TargetCount=1\n\
                     Targets[0] = 85\n@85 ARMOR=5\nSUB_SPELL_END\n.\n.\n@1 STEP=MAIN_ACTION"
                ),
            );
            assert!(
                evs.iter().any(|e| matches!(
                    e,
                    PowerEvent::DeckEdge {
                        controller: 2,
                        entity_id,
                        card_id,
                        edge: DeckPositionNamed::Top,
                        observed_cost: Some(3),
                        dredged: true,
                    } if *entity_id == linked_eid
                        && ((reveal_option && card_id == "CS2_029") || (!reveal_option && card_id.is_empty()))
                )),
                "R17.17-01 1d: unexpected Lavagorger DeckEdge (reveal_option={reveal_option}): {evs:?}"
            );
            t.feed_power_events(&evs, false, true);
            t.opp_vm().deck_known
        };
        let la = run_lavagorger_faceup(30, false);
        let lb = run_lavagorger_faceup(31, false);
        assert_eq!(
            la, lb,
            "R17.17-01 1d: opp TID_714 on face-up created opp card MUST NOT leak face or cached COST=4"
        );
        assert_eq!(
            la.iter()
                .find(|k| k.entity_id == Some(30))
                .and_then(|k| k.position),
            None
        );
        let l_pos = run_lavagorger_faceup(30, true);
        assert_eq!(
            l_pos
                .iter()
                .find(|k| k.entity_id == Some(30))
                .and_then(|k| k.position),
            Some(DeckPosition::Named(DeckPositionNamed::Top)),
            "R17.17-01 1d positive control: revealed Lavagorger choice option MUST mark 30 Top"
        );

        // 1e: Definition-block ControlChange (`game_over.rs:474`) sets `hidden_in_deck = true`
        let run_def_ctrl_change = |reveal_first: bool| {
            let (mut t, mut p) = started_tracker(vec![spell("CS2_029", 315, 4, Some("FIRE"), &[])]);
            if reveal_first {
                feed_raw(
                    &mut t,
                    &mut p,
                    &[
                        "D 12:00:00.2000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=30 CardID=CS2_029",
                        "D 12:00:00.2000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                        "D 12:00:00.2000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                        "D 12:00:00.2000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                        "D 12:00:00.2500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=30 tag=ZONE value=DECK",
                        "D 12:00:00.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                    ],
                );
            } else {
                feed_raw(
                    &mut t,
                    &mut p,
                    &[
                        "D 12:00:00.2000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=30 CardID=",
                        "D 12:00:00.2000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                        "D 12:00:00.2000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                        "D 12:00:00.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                    ],
                );
            }
            // Definition-block anonymous ControlChange (`FULL_ENTITY - Updating` with `tag=CONTROLLER value=2` while in DECK)
            let evs = feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Updating Entity=30 CardID=",
                    "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=30 tag=ZONE_POSITION value=1",
                    "D 12:00:01.1000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            assert!(
                evs.iter().any(|e| matches!(
                    e,
                    PowerEvent::ControlChange {
                        entity_id: 30,
                        from_controller: 1,
                        to_controller: 2,
                        card_id,
                        zone,
                    } if card_id.is_empty() && zone == "DECK"
                )),
                "R17.17-01 1e: MUST emit definition-block anonymous ControlChange: {evs:?}"
            );
            evs.into_iter()
                .find(|e| matches!(e, PowerEvent::EntityTag { tag, .. } if tag == "ZONE_POSITION"))
                .expect("ZONE_POSITION event")
        };
        let zp_a = run_def_ctrl_change(true);
        let zp_b = run_def_ctrl_change(false);
        assert_eq!(
            zp_a, zp_b,
            "R17.17-01 1e: definition-block ControlChange MUST produce identical anonymized ZONE_POSITION"
        );
        assert!(matches!(
            zp_a,
            PowerEvent::EntityTag {
                entity_id: 0,
                card_id,
                ..
            } if card_id.is_empty()
        ));
    }
}

/// Round 17.17 (`R17.17-02`) `DeckEnds` hidden-exit epoch invariant:
/// (2a) Depth-2 promotion (`{30: 2, 31: 1}`) -> hidden non-top exit -> draw `31` -> hidden `SCH_259` AND normal draw;
/// (2b) `Bottom` `30` -> hidden non-top exit -> `TIME_061` reverse -> hidden `SCH_259`;
/// plus pre-exit-free positive controls.
#[test]
fn r17_17_02_deck_ends_epoch_depth2_and_time061() {
    use hm_contract::types::{DeckPosition, DeckPositionNamed};

    // Part 2 (R17.17-02): DeckEnds hidden-exit epoch invariant (Depth-2 promotion & TIME_061 reverse)
    {
        // 2a: Depth-2 promotion (`{30: 2, 31: 1}`) -> hidden non-top exit -> draw `31` -> hidden `SCH_259` & normal draw
        let run_depth2 = |hidden_exit: Option<i64>, sphere_linked: i64, then_draw: i64| {
            let cards = vec![
                card("SCH_259", 59_151, "WEAPON"),
                spell("SCH_259t", 59_152, 0, None, &[]),
                spell("CS2_029", 315, 4, Some("FIRE"), &[]),
                spell("CS2_024", 662, 2, Some("FROST"), &[]),
            ];
            let (mut t, mut p) = started_tracker(cards);
            feed_raw(
                &mut t,
                &mut p,
                &["D 12:00:00.1000000 GameState.DebugPrintGame() - PlayerID=2, PlayerName=Bob#222"],
            );
            feed_script(
                &mut t,
                &mut p,
                "+42 SCH_259\n:p=2\n:t=W\n:z=PLAY\n\
                 +30\n:p=2\n:z=DECK\n\
                 +31\n:p=2\n:z=DECK\n\
                 +32\n:p=2\n:z=DECK\n\
                 +33\n:p=2\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n\
                 ~31 CS2_024\n:p=2\n:t=S\n:z=DECK\n:ZONE_POSITION=1\n\
                 ~30 CS2_029\n:p=2\n:t=S\n:z=DECK\n:ZONE_POSITION=2",
            );
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:00.5500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=30 tag=ZONE value=DECK",
                    "D 12:00:00.6000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            if let Some(exit_eid) = hidden_exit {
                feed_script(
                    &mut t,
                    &mut p,
                    &format!("@{exit_eid} z=HAND\n@1 STEP=MAIN_ACTION"),
                );
            }
            // Opponent draws known top card `31` (publicly revealed on play/draw)
            feed_script(
                &mut t,
                &mut p,
                "@31 z=HAND\n~31 CS2_024\n:p=2\n:t=S\n:z=PLAY\n@1 STEP=MAIN_ACTION",
            );
            let top_after_31 = t
                .opp_vm()
                .deck_known
                .iter()
                .find(|k| k.entity_id == Some(30))
                .and_then(|k| k.position);
            // Hidden Sphere of Sapience trigger on remaining deck
            feed_script(
                &mut t,
                &mut p,
                ">TRIGGER 42 0 TRIGGER_VISUAL\n+51\n:p=2\n:z=SETASIDE\n+52\n:p=2\n:z=SETASIDE\n.",
            );
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:01.0000000 GameState.DebugPrintEntityChoices() - id=13 Player=Bob#222 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1",
                    "D 12:00:01.0000000 GameState.DebugPrintEntityChoices() - Source=[entityName=Sphere id=42 zone=PLAY zonePos=0 cardId=SCH_259 player=2]",
                    "D 12:00:01.0000000 GameState.DebugPrintEntityChoices() - Entities[0]=[entityName=UNKNOWN ENTITY id=51 zone=SETASIDE zonePos=0 cardId= player=2]",
                    "D 12:00:01.0000000 GameState.DebugPrintEntityChoices() - Entities[1]=[entityName=UNKNOWN ENTITY id=52 zone=SETASIDE zonePos=0 cardId= player=2]",
                    "D 12:00:02.0000000 GameState.DebugPrintEntitiesChosen() - id=13 Player=Bob#222 EntitiesCount=1",
                    "D 12:00:02.0000000 GameState.DebugPrintEntitiesChosen() - Entities[0]=[entityName=UNKNOWN ENTITY id=52 zone=SETASIDE zonePos=0 cardId= player=2]",
                ],
            );
            let sphere_evs = scenario::lines(
                &mut p,
                &format!(
                    "~52 SCH_259t\n:p=2\n:t=S\n:z=GRAVEYARD\n:CREATOR=42\n\
                     @51 z=GRAVEYARD\n@51 CREATOR=42\n@51 LINKED_ENTITY={sphere_linked}\n@51 COPIED_FROM_ENTITY_ID={sphere_linked}\n\
                     @42 DAMAGE=1\n@1 STEP=MAIN_ACTION"
                ),
            );
            assert!(
                sphere_evs.iter().any(|e| matches!(
                    e,
                    PowerEvent::DeckTopToBottom {
                        controller: 2,
                        entity_id,
                        card_id,
                    } if *entity_id == Some(sphere_linked) && card_id.is_empty()
                )),
                "R17.17-02 2a: Sphere MUST emit DeckTopToBottom: {sphere_evs:?}"
            );
            t.feed_power_events(&sphere_evs, false, true);
            let after_sphere = t.opp_vm().deck_known;
            // Follow-up anonymous draw
            feed_script(
                &mut t,
                &mut p,
                &format!("@{then_draw} z=HAND\n@1 STEP=MAIN_ACTION"),
            );
            let after_draw = t.opp_vm().deck_known;
            let opp_hand_count = t.opp_vm().hand.len();
            (top_after_31, after_sphere, after_draw, opp_hand_count)
        };
        let (t_a, s_a, d_a, ex_a) = run_depth2(Some(30), 32, 33);
        let (t_b, s_b, d_b, ex_b) = run_depth2(Some(32), 30, 30);
        assert_eq!(
            (s_a.clone(), d_a, ex_a),
            (s_b, d_b, ex_b),
            "R17.17-02 2a: Depth-2 promotion MUST NOT leak across hidden non-top exit + draw 31 + Sphere/draw (t_a={t_a:?}, t_b={t_b:?})"
        );
        assert_eq!(
            s_a.iter()
                .find(|k| k.entity_id == Some(30))
                .and_then(|k| k.position),
            None
        );
        // Positive control (NO hidden non-top exit): depth-2 `30` DOES promote to Top on draw `31` and move to Bottom on hidden Sphere!
        let (_, s_pos, _, _) = run_depth2(None, 30, 32);
        assert_eq!(
            s_pos
                .iter()
                .find(|k| k.entity_id == Some(30))
                .and_then(|k| k.position),
            Some(DeckPosition::Named(DeckPositionNamed::Bottom)),
            "R17.17-02 2a positive control: without hidden non-top exit, depth-2 30 MUST promote to Top and then Bottom via Sphere"
        );

        // 2b: `Bottom` `30` -> hidden non-top exit -> `TIME_061` reverse -> hidden `SCH_259`
        let run_time061 = |hidden_exit: Option<i64>, sphere_linked: i64| {
            let cards = vec![
                card("SCH_259", 59_151, "WEAPON"),
                spell("SCH_259t", 59_152, 0, None, &[]),
                minion("TIME_061", 120_977, 4, 4, 4, &[], &["BATTLECRY"]),
                spell("CS2_029", 315, 4, Some("FIRE"), &[]),
            ];
            let (mut t, mut p) = started_tracker(cards);
            feed_raw(
                &mut t,
                &mut p,
                &["D 12:00:00.1000000 GameState.DebugPrintGame() - PlayerID=2, PlayerName=Bob#222"],
            );
            feed_script(
                &mut t,
                &mut p,
                "+42 SCH_259\n:p=2\n:t=W\n:z=PLAY\n\
                 +44 TIME_061\n:p=2\n:t=M\n:z=HAND\n\
                 +30\n:p=2\n:z=DECK\n\
                 +31\n:p=2\n:z=DECK\n\
                 +32\n:p=2\n:z=DECK\n\
                 @1 STEP=MAIN_ACTION\n@1 TURN=5\n@3 CURRENT_PLAYER=1",
            );
            t.feed_power_events(
                &[PowerEvent::DeckEdge {
                    entity_id: 30,
                    controller: 2,
                    card_id: "CS2_029".into(),
                    edge: DeckPositionNamed::Bottom,
                    observed_cost: None,
                    dredged: false,
                }],
                false,
                true,
            );
            if let Some(exit_eid) = hidden_exit {
                feed_script(
                    &mut t,
                    &mut p,
                    &format!("@{exit_eid} z=HAND\n@1 STEP=MAIN_ACTION"),
                );
            }
            // Opponent plays TIME_061 (Timeless Causality) reversing opp deck
            feed_script(
                &mut t,
                &mut p,
                ">PLAY 44 0\n@44 z=PLAY\n>POWER 44 0\n.\n.\n@1 STEP=MAIN_ACTION",
            );
            let pos_after_reverse = t
                .opp_vm()
                .deck_known
                .iter()
                .find(|k| k.entity_id == Some(30))
                .and_then(|k| k.position);
            // Hidden Sphere of Sapience trigger
            feed_script(
                &mut t,
                &mut p,
                ">TRIGGER 42 0 TRIGGER_VISUAL\n+51\n:p=2\n:z=SETASIDE\n+52\n:p=2\n:z=SETASIDE\n.",
            );
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:01.0000000 GameState.DebugPrintEntityChoices() - id=13 Player=Bob#222 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1",
                    "D 12:00:01.0000000 GameState.DebugPrintEntityChoices() - Source=[entityName=Sphere id=42 zone=PLAY zonePos=0 cardId=SCH_259 player=2]",
                    "D 12:00:01.0000000 GameState.DebugPrintEntityChoices() - Entities[0]=[entityName=UNKNOWN ENTITY id=51 zone=SETASIDE zonePos=0 cardId= player=2]",
                    "D 12:00:01.0000000 GameState.DebugPrintEntityChoices() - Entities[1]=[entityName=UNKNOWN ENTITY id=52 zone=SETASIDE zonePos=0 cardId= player=2]",
                    "D 12:00:02.0000000 GameState.DebugPrintEntitiesChosen() - id=13 Player=Bob#222 EntitiesCount=1",
                    "D 12:00:02.0000000 GameState.DebugPrintEntitiesChosen() - Entities[0]=[entityName=UNKNOWN ENTITY id=52 zone=SETASIDE zonePos=0 cardId= player=2]",
                ],
            );
            feed_script(
                &mut t,
                &mut p,
                &format!(
                    "~52 SCH_259t\n:p=2\n:t=S\n:z=GRAVEYARD\n:CREATOR=42\n\
                     @51 z=GRAVEYARD\n@51 CREATOR=42\n@51 LINKED_ENTITY={sphere_linked}\n@51 COPIED_FROM_ENTITY_ID={sphere_linked}\n\
                     @42 DAMAGE=1\n@1 STEP=MAIN_ACTION"
                ),
            );
            (pos_after_reverse, t.opp_vm().deck_known)
        };
        let (rev_a, sp_a) = run_time061(Some(30), 31);
        let (rev_b, sp_b) = run_time061(Some(31), 30);
        assert_eq!(
            rev_a, None,
            "R17.17-02 2b: stale Bottom 30 MUST NOT flip to Top after hidden non-top exit"
        );
        assert_eq!(
            (rev_a, sp_a),
            (rev_b, sp_b),
            "R17.17-02 2b: TIME_061 reverse + hidden Sphere after hidden non-top exit MUST be identical in World A vs World B"
        );
        // Positive control (NO hidden non-top exit): Bottom 30 flips to Top, then Sphere moves it back to Bottom!
        let (rev_pos, sp_pos) = run_time061(None, 30);
        assert_eq!(
            rev_pos,
            Some(DeckPosition::Named(DeckPositionNamed::Top)),
            "R17.17-02 2b positive control: fresh Bottom 30 MUST flip to Top on TIME_061"
        );
        assert_eq!(
            sp_pos
                .iter()
                .find(|k| k.entity_id == Some(30))
                .and_then(|k| k.position),
            Some(DeckPosition::Named(DeckPositionNamed::Bottom)),
            "R17.17-02 2b positive control: Sphere MUST move flipped Top 30 back to Bottom"
        );
    }
}

/// Round 17.17 (`R17.17-03`) exact `PendingDeckExit` placeholder counter + origin accounting:
/// (3a) Direct draw (`DECK->HAND`), burn (`GRAVEYARD`), and hidden draw + `Reveal` after `me->opp->me`
/// for StartingDeck, GeneratedUnknown, and GeneratedKnown; (3b) `opp->me->opp->me` on opp's card `89`;
/// (3c) `me->opp->me->opp->me` and revealed `ControlChange` return; (3d) `JAIL_430` Azalina setup copy
/// stolen `me->opp` with unrelated `"?"` `70` revealed in OPP deck or played/revealed outside deck.
#[test]
fn r17_17_03_multi_bounce_direct_exit_and_azalina_ledger() {
    // Part 3 (R17.17-03): Exact PendingDeckExit placeholder counter + origin model
    {
        let make_tracker = || {
            let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
            frost.collectible = true;
            let (mut t, mut p) =
                started_tracker(vec![frost, minion("JAIL_430", 119_430, 5, 5, 5, &[], &[])]);
            let code = encode_deckstring(&DeckDefinition {
                format: 2,
                heroes: vec![637],
                cards: vec![(662, 1)],
                sideboards: vec![],
            })
            .expect("deckstring");
            t.set_active_deck(&code).expect("set_active_deck");
            feed_script(
                &mut t,
                &mut p,
                "+20\n:p=1\n:z=DECK\n+21\n:p=1\n:z=DECK\n+89\n:p=2\n:z=DECK\n@1 STEP=MAIN_ACTION",
            );
            (t, p)
        };
        let rem_frost = |t: &Tracker| {
            t.deck_vm()
                .expect("deck_vm")
                .cards
                .into_iter()
                .find(|c| c.card_id == "CS2_024")
                .map(|c| c.remaining)
        };
        let anon_steal = |t: &mut Tracker, p: &mut PowerLogParser, eid: i64, to: i64| {
            feed_script(t, p, &format!("@{eid} p={to}\n@1 STEP=MAIN_ACTION"));
        };

        // 3a: Direct exit after me->opp->me across 3 exit modes (draw, burn, hidden draw + Reveal) x 3 origins
        for exit_mode in ["draw", "burn", "hidden_draw_reveal"] {
            for origin_kind in ["starting", "gen_unknown", "gen_known"] {
                let (mut t, mut p) = make_tracker();
                let eid = match origin_kind {
                    "starting" => 20,
                    "gen_unknown" => {
                        feed_script(&mut t, &mut p, "+60\n:p=1\n:z=DECK\n@1 STEP=MAIN_ACTION");
                        assert_eq!(t.cs.created.get("?").copied().unwrap_or(0), 1);
                        60
                    }
                    "gen_known" => {
                        feed_script(
                            &mut t,
                            &mut p,
                            "+60 CS2_024\n:p=1\n:t=S\n:z=DECK\n@1 STEP=MAIN_ACTION",
                        );
                        feed_raw(
                            &mut t,
                            &mut p,
                            &[
                                "D 12:00:00.5000000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=60 tag=ZONE value=DECK",
                                "D 12:00:00.5500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                            ],
                        );
                        assert_eq!(t.cs.created.get("CS2_024").copied().unwrap_or(0), 1);
                        60
                    }
                    _ => unreachable!(),
                };
                anon_steal(&mut t, &mut p, eid, 2);
                anon_steal(&mut t, &mut p, eid, 1);
                let expected_pre_exit_unk = if origin_kind == "gen_unknown" { 2 } else { 1 };
                assert_eq!(
                    t.cs.created.get("?").copied().unwrap_or(0),
                    expected_pre_exit_unk,
                    "R17.17-03 3a ({exit_mode}/{origin_kind}): anon me->opp->me MUST add synthetic ? placeholder before exit"
                );
                match exit_mode {
                    "draw" => {
                        feed_script(
                            &mut t,
                            &mut p,
                            &format!("~{eid} CS2_024\n:p=1\n:t=S\n:z=HAND\n@1 STEP=MAIN_ACTION"),
                        );
                    }
                    "burn" => {
                        feed_script(
                            &mut t,
                            &mut p,
                            &format!(
                                "~{eid} CS2_024\n:p=1\n:t=S\n:z=GRAVEYARD\n@1 STEP=MAIN_ACTION"
                            ),
                        );
                    }
                    "hidden_draw_reveal" => {
                        feed_script(
                            &mut t,
                            &mut p,
                            &format!("@{eid} z=HAND\n@1 STEP=MAIN_ACTION"),
                        );
                        t.feed_power_events(
                            &[PowerEvent::Reveal {
                                deck_observation: Default::default(),
                                entity_id: eid,
                                card_id: "CS2_024".into(),
                                controller: 1,
                                zone: "HAND".into(),
                                premium: 0,
                                creator_dbf_id: None,
                                creator_card_id: None,
                                identity_changed: None,
                            }],
                            false,
                            true,
                        );
                    }
                    _ => unreachable!(),
                }
                let expected_rem = if origin_kind == "starting" {
                    Some(0)
                } else {
                    Some(1)
                };
                assert_eq!(
                    (
                        t.cs.created.get("?").copied().unwrap_or(0),
                        t.cs.created.get("CS2_024").copied().unwrap_or(0),
                        rem_frost(&t),
                    ),
                    (0, 0, expected_rem),
                    "R17.17-03 3a ({exit_mode}/{origin_kind}): direct exit after me->opp->me MUST reconcile exact ledger"
                );
                if exit_mode != "burn" {
                    let expected_gained = origin_kind != "starting";
                    assert_eq!(
                        t.cs.my_hand_gained.contains_key(&eid),
                        expected_gained,
                        "R17.17-03 3a ({exit_mode}/{origin_kind}): my_hand_gained mismatch"
                    );
                }
            }
        }

        // 3b: opp->me->opp->me on opp's card 89 (in-deck reveal + draw AND direct draw)
        for direct_draw in [false, true] {
            let (mut t, mut p) = make_tracker();
            let opp_code = encode_deckstring(&DeckDefinition {
                format: 2,
                heroes: vec![813],
                cards: vec![(662, 1)],
                sideboards: vec![],
            })
            .expect("opp deckstring");
            t.import_opponent_deck(&opp_code)
                .expect("import_opponent_deck");
            anon_steal(&mut t, &mut p, 89, 1);
            anon_steal(&mut t, &mut p, 89, 2);
            anon_steal(&mut t, &mut p, 89, 1);
            assert_eq!(t.cs.created.get("?").copied().unwrap_or(0), 2);
            if !direct_draw {
                t.feed_power_events(
                    &[PowerEvent::Joust {
                        entity_id: 89,
                        card_id: "CS2_024".into(),
                        controller: 1,
                        zone: "DECK".into(),
                    }],
                    false,
                    true,
                );
                assert_eq!(
                    (
                        t.cs.created.get("?").copied().unwrap_or(0),
                        t.cs.created.get("CS2_024").copied().unwrap_or(0),
                        rem_frost(&t),
                        t.cs.history.opp_deck.get(662).map(|e| e.remaining),
                    ),
                    (0, 1, Some(1), Some(0)),
                    "R17.17-03 3b (in-deck reveal): opp->me->opp->me MUST undo extra ?, convert 1 ?->CS2_024, debit opp, keep my remaining=1"
                );
            }
            feed_script(
                &mut t,
                &mut p,
                "~89 CS2_024\n:p=1\n:t=S\n:z=HAND\n@1 STEP=MAIN_ACTION",
            );
            assert_eq!(
                (
                    t.cs.created.get("?").copied().unwrap_or(0),
                    t.cs.created.get("CS2_024").copied().unwrap_or(0),
                    rem_frost(&t),
                    t.cs.history.opp_deck.get(662).map(|e| e.remaining),
                    t.cs.my_hand_gained.contains_key(&89),
                ),
                (0, 0, Some(1), Some(0), true),
                "R17.17-03 3b (direct={direct_draw}): drawing opp's bounced card MUST leave ?=0, created=0, my remaining=1, opp remaining=0, gained=true"
            );
        }

        // 3c: me->opp->me->opp->me (2 synthetic `?` undone) & revealed ControlChange return
        for revealed_ctrl_return in [false, true] {
            let (mut t, mut p) = make_tracker();
            anon_steal(&mut t, &mut p, 20, 2);
            anon_steal(&mut t, &mut p, 20, 1);
            anon_steal(&mut t, &mut p, 20, 2);
            if revealed_ctrl_return {
                assert_eq!(t.cs.created.get("?").copied().unwrap_or(0), 1);
                feed_script(
                    &mut t,
                    &mut p,
                    "~20 CS2_024\n:p=1\n:t=S\n:z=DECK\n@1 STEP=MAIN_ACTION",
                );
            } else {
                anon_steal(&mut t, &mut p, 20, 1);
                assert_eq!(t.cs.created.get("?").copied().unwrap_or(0), 2);
                t.feed_power_events(
                    &[PowerEvent::Joust {
                        entity_id: 20,
                        card_id: "CS2_024".into(),
                        controller: 1,
                        zone: "DECK".into(),
                    }],
                    false,
                    true,
                );
            }
            assert_eq!(
                (
                    t.cs.created.get("?").copied().unwrap_or(0),
                    t.cs.created.get("CS2_024").copied().unwrap_or(0),
                    rem_frost(&t),
                    t.cs.pending_deck_exit.contains_key(&20),
                ),
                (0, 0, Some(1), false),
                "R17.17-03 3c (revealed_ctrl={revealed_ctrl_return}): multi-bounce return MUST undo all synthetic ? and restore StartingDeck"
            );
            feed_script(
                &mut t,
                &mut p,
                "~20 CS2_024\n:p=1\n:t=S\n:z=HAND\n@1 STEP=MAIN_ACTION",
            );
            assert_eq!(
                (
                    t.cs.created.get("?").copied().unwrap_or(0),
                    rem_frost(&t),
                    t.cs.my_hand_gained.contains_key(&20),
                ),
                (0, Some(0), false),
                "R17.17-03 3c (revealed_ctrl={revealed_ctrl_return}): drawing restored StartingDeck MUST debit remaining 1->0 without gained flag"
            );
        }

        // 3d: JAIL_430 Azalina setup copy 20 stolen me->opp with unrelated `?` (70):
        // revealed in OPP deck (Reveal & Confirmed) AND played/revealed outside deck — MUST keep `?=1` & `remaining=1`!
        for mode in [
            "opp_deck_reveal",
            "opp_deck_confirmed",
            "opp_hand_reveal",
            "opp_play",
        ] {
            let (mut t, mut p) = make_tracker();
            // Unrelated hidden generated card 70 keeps created["?"] == 1
            feed_script(&mut t, &mut p, "+70\n:p=1\n:z=DECK\n@1 STEP=MAIN_ACTION");
            assert_eq!(t.cs.created.get("?").copied().unwrap_or(0), 1);
            anon_steal(&mut t, &mut p, 20, 2);
            match mode {
                "opp_deck_reveal" | "opp_deck_confirmed" => {
                    let obs = if mode == "opp_deck_confirmed" {
                        hm_core::events::LiveDeckReveal::Confirmed
                    } else {
                        Default::default()
                    };
                    t.feed_power_events(
                        &[PowerEvent::Reveal {
                            deck_observation: obs,
                            entity_id: 20,
                            card_id: "CS2_024".into(),
                            controller: 2,
                            zone: "DECK".into(),
                            premium: 0,
                            creator_dbf_id: None,
                            creator_card_id: Some("JAIL_430".into()),
                            identity_changed: None,
                        }],
                        false,
                        true,
                    );
                }
                "opp_hand_reveal" => {
                    feed_script(&mut t, &mut p, "@20 z=HAND\n@1 STEP=MAIN_ACTION");
                    t.feed_power_events(
                        &[PowerEvent::Reveal {
                            deck_observation: Default::default(),
                            entity_id: 20,
                            card_id: "CS2_024".into(),
                            controller: 2,
                            zone: "HAND".into(),
                            premium: 0,
                            creator_dbf_id: None,
                            creator_card_id: Some("JAIL_430".into()),
                            identity_changed: None,
                        }],
                        false,
                        true,
                    );
                }
                "opp_play" => {
                    feed_script(&mut t, &mut p, "@20 z=HAND\n@1 STEP=MAIN_ACTION");
                    feed_raw(
                        &mut t,
                        &mut p,
                        &[
                            "D 12:00:02.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=99 CardID=JAIL_430",
                            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=ZONE value=GRAVEYARD",
                            "D 12:00:02.1000000 GameState.DebugPrintPower() - BLOCK_START BlockType=PLAY Entity=20 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
                            "D 12:00:02.1100000 GameState.DebugPrintPower() -     SHOW_ENTITY - Updating Entity=20 CardID=CS2_024",
                            "D 12:00:02.1100000 GameState.DebugPrintPower() -         tag=CONTROLLER value=2",
                            "D 12:00:02.1100000 GameState.DebugPrintPower() -         tag=CARDTYPE value=SPELL",
                            "D 12:00:02.1100000 GameState.DebugPrintPower() -         tag=CREATOR value=99",
                            "D 12:00:02.1100000 GameState.DebugPrintPower() -         tag=ZONE value=PLAY",
                            "D 12:00:02.1200000 GameState.DebugPrintPower() - BLOCK_END",
                            "D 12:00:02.1300000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                        ],
                    );
                }
                _ => unreachable!(),
            }
            assert_eq!(
                (
                    t.cs.created.get("?").copied().unwrap_or(0),
                    t.cs.created.get("CS2_024").copied().unwrap_or(0),
                    rem_frost(&t),
                    t.cs.pending_deck_exit.contains_key(&20),
                ),
                (1, 0, Some(1), false),
                "R17.17-03 3d ({mode}): JAIL_430 stolen me->opp MUST preserve unrelated ?=1 and starting remaining=1"
            );
        }
    }
}

fn check_r17_18_01_deck_moves() {
    let cards = || {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut cs = spell("EX1_287", 113, 3, Some("ARCANE"), &["SECRET"]);
        cs.collectible = true;
        let mut plague = spell("TTN_450t", 97_642, 1, Some("UNHOLY"), &["CASTS_WHEN_DRAWN"]);
        plague.collectible = false;
        vec![fb, cs, plague]
    };
    let setup = |mode: &str| {
        let (mut t, mut p) = started_tracker(cards());
        // Base deck has unknown card 80; after STEP=MAIN_ACTION, 81 enters face-up (Plague/Bomb) or is revealed via JOUST.
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=80 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        if mode == "faceup_create" {
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:00.2500000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=CS2_029",
                    "D 12:00:00.2500000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:00.2500000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                    "D 12:00:00.2500000 GameState.DebugPrintPower() -     tag=COST value=4",
                    "D 12:00:00.2500000 GameState.DebugPrintPower() -     tag=ATK value=0",
                    "D 12:00:00.2500000 GameState.DebugPrintPower() -     tag=HEALTH value=0",
                    "D 12:00:00.2500000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:00.2600000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
        } else {
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:00.2500000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                    "D 12:00:00.2500000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:00.2500000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                ],
            );
            let joust_evs = feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:00.3000000 GameState.DebugPrintPower() - META_DATA - Meta=JOUST Data=0 InfoCount=1",
                    "D 12:00:00.3000000 GameState.DebugPrintPower() - Info[0] = [entityName=Fireball id=81 zone=DECK zonePos=0 cardId=CS2_029 player=2]",
                ],
            );
            assert!(
                joust_evs
                    .iter()
                    .any(|e| matches!(e, PowerEvent::Joust { entity_id: 81, card_id, .. } if card_id == "CS2_029")),
                "R17.18-01 precondition: JOUST must record CS2_029 on entity 81: {joust_evs:?}"
            );
        }
        assert_eq!(
            t.opp_vm().deck_known.len(),
            1,
            "R17.18-01 ({mode}) precondition: 81 must be in opp deck_known before draw"
        );
        (t, p)
    };

    for mode in ["faceup_create", "joust"] {
        // World A draws face-up/jousted 81; World B draws unknown 80.
        let run_draw = |drawn_eid: i64| {
            let (mut t, mut p) = setup(mode);
            let line = format!(
                "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={drawn_eid} tag=ZONE value=HAND"
            );
            let evs = feed_raw(
                &mut t,
                &mut p,
                &[
                    &line,
                    "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            );
            let zone_ev = evs
                .iter()
                .find_map(|e| match e {
                    PowerEvent::Zone {
                        entity_id,
                        card_id,
                        card_type,
                        to,
                        ..
                    } if *entity_id == drawn_eid && to == "HAND" => {
                        Some((card_id.clone(), card_type.clone()))
                    }
                    _ => None,
                })
                .expect("Zone DECK->HAND");
            let leaked_hand_tag = evs.iter().any(|e| {
                matches!(
                    e,
                    PowerEvent::EntityTag { entity_id, tag, .. }
                        if *entity_id == drawn_eid && matches!(tag.as_str(), "COST" | "ATK" | "HEALTH")
                )
            });
            let hand_public: Vec<_> = t
                .opp_vm()
                .hand
                .into_iter()
                .map(|h| (h.card_id, h.name, h.cost, h.known, h.source_kind))
                .collect();
            (zone_ev, leaked_hand_tag, hand_public, t.opp_vm().deck_known)
        };
        let (za, la, ha, da) = run_draw(81);
        let (zb, lb, hb, db) = run_draw(80);
        assert_eq!(
            za,
            (String::new(), None),
            "R17.18-01 ({mode}): private DECK->HAND must hide face & card_type"
        );
        assert_eq!(
            za, zb,
            "R17.18-01 ({mode}): Zone event must match World A vs B"
        );
        assert!(
            !la && !lb,
            "R17.18-01 ({mode}): cached COST/ATK/HEALTH must not leak on private DECK->HAND"
        );
        assert_eq!(
            ha, hb,
            "R17.18-01 ({mode}): opp_vm().hand must match World A vs B"
        );
        assert_eq!(
            da, db,
            "R17.18-01 ({mode}): opp_vm().deck_known must match World A vs B"
        );
        assert_eq!(
            da.len(),
            1,
            "R17.18-01 ({mode}): deck_known must retain face-up/joust card symmetrically after hidden draw"
        );

        // Positive control: genuine SHOW_ENTITY draw reveals CS2_029 in opp hand.
        let (mut t_pos, mut p_pos) = setup(mode);
        let pos_evs = feed_raw(
            &mut t_pos,
            &mut p_pos,
            &[
                "D 12:00:01.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=81 CardID=CS2_029",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=COST value=4",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        assert!(
            pos_evs.iter().any(|e| matches!(
                e,
                PowerEvent::Zone { entity_id: 81, card_id, to, .. } if to == "HAND" && card_id == "CS2_029"
            )),
            "R17.18-01 ({mode}) positive control: SHOW_ENTITY draw must emit CS2_029: {pos_evs:?}"
        );
        assert!(
            t_pos
                .opp_vm()
                .hand
                .iter()
                .any(|h| h.entity_id == 81 && h.card_id.as_deref() == Some("CS2_029")),
            "R17.18-01 ({mode}) positive control: SHOW_ENTITY draw must show CS2_029 in opp hand"
        );
    }

    // DECK -> SECRET on face-up created-in-deck secret hides card_id; CASTS_WHEN_DRAWN=1 preserves card_id.
    let (mut t, mut p) = started_tracker(cards());
    let evs = feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=EX1_287",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=SECRET value=1",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=83 CardID=TTN_450t",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CASTS_WHEN_DRAWN value=1",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=82 tag=ZONE value=SECRET",
            "D 12:00:01.0100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=83 tag=ZONE value=HAND",
            "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    assert!(
        evs.iter().any(|e| matches!(
            e,
            PowerEvent::Zone { entity_id: 82, card_id, to, .. } if to == "SECRET" && card_id.is_empty()
        )),
        "R17.18-01: private DECK->SECRET on face-up created-in-deck secret must hide card_id: {evs:?}"
    );
    assert!(
        evs.iter().any(|e| matches!(
            e,
            PowerEvent::Zone { entity_id: 83, card_id, to, .. } if to == "HAND" && card_id == "TTN_450t"
        )),
        "R17.18-01 positive control: CASTS_WHEN_DRAWN=1 must keep TTN_450t: {evs:?}"
    );
}

fn check_r17_18_01_control_change() {
    let run_ctrl = |via_full_update: bool, known: bool| {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let (mut t, mut p) = started_tracker(vec![fb]);
        let create = if known {
            vec![
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=CS2_029",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ]
        } else {
            vec![
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ]
        };
        feed_raw(&mut t, &mut p, &create);
        let evs = if via_full_update {
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Updating [entityName=UNKNOWN ENTITY id=81 zone=DECK zonePos=0 cardId= player=2] CardID=",
                    "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
                    "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                    "D 12:00:01.0100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=ZONE_POSITION value=1",
                    "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            )
        } else {
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=CONTROLLER value=1",
                    "D 12:00:01.0100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=ZONE_POSITION value=1",
                    "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            )
        };
        let cc = evs
            .iter()
            .find_map(|e| match e {
                PowerEvent::ControlChange {
                    entity_id: 81,
                    card_id,
                    from_controller: 2,
                    to_controller: 1,
                    ..
                } => Some(card_id.clone()),
                _ => None,
            })
            .expect("ControlChange 2->1");
        let zp = evs
            .iter()
            .find_map(|e| match e {
                PowerEvent::EntityTag {
                    entity_id,
                    card_id,
                    card_type,
                    tag,
                    value: 1,
                    ..
                } if tag == "ZONE_POSITION" => {
                    Some((*entity_id, card_id.clone(), card_type.clone()))
                }
                _ => None,
            })
            .expect("ZONE_POSITION=1");
        (cc, zp)
    };

    for via_full_update in [false, true] {
        let a = run_ctrl(via_full_update, true);
        let b = run_ctrl(via_full_update, false);
        assert_eq!(
            a,
            (String::new(), (0, String::new(), None)),
            "R17.18-01 (full_update={via_full_update}): anon DECK ControlChange must hide face & anonymize subsequent ZONE_POSITION"
        );
        assert_eq!(
            a, b,
            "R17.18-01 (full_update={via_full_update}): World A vs B must match"
        );
    }

    // Positive control: SHOW_ENTITY CardID=CS2_029 ControlChange reveals CS2_029.
    let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
    fb.collectible = true;
    let (mut t, mut p) = started_tracker(vec![fb]);
    let pos_evs = feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=CS2_029",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            "D 12:00:01.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=81 CardID=CS2_029",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    assert!(
        pos_evs.iter().any(|e| matches!(
            e,
            PowerEvent::ControlChange {
                entity_id: 81,
                card_id,
                from_controller: 2,
                to_controller: 1,
                ..
            } if card_id == "CS2_029"
        )),
        "R17.18-01 positive control: SHOW_ENTITY ControlChange must emit CS2_029: {pos_evs:?}"
    );
}

fn check_r17_18_01_deck_tags() {
    let run_tags = |known: bool| {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let (mut t, mut p) = started_tracker(vec![fb]);
        let create = if known {
            vec![
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=CS2_029",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ]
        } else {
            vec![
                "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ]
        };
        feed_raw(&mut t, &mut p, &create);
        // Top-level (outside any block!) opp-deck tags: ZONE_POSITION, COST, TITAN_ABILITY_USED_1 (named & numeric 3140).
        let evs = feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=ZONE_POSITION value=1",
                "D 12:00:01.0100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=COST value=6",
                "D 12:00:01.0200000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=3140 value=1",
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        let extract = |want: &str| {
            evs.iter()
                .find_map(|e| match e {
                    PowerEvent::EntityTag {
                        entity_id,
                        card_id,
                        card_type,
                        tag,
                        value,
                        ..
                    } if tag == want => {
                        Some((*entity_id, card_id.clone(), card_type.clone(), *value))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing EntityTag {want}: {evs:?}"))
        };
        (
            extract("ZONE_POSITION"),
            extract("COST"),
            extract("TITAN_ABILITY_USED_1"),
            t,
            p,
        )
    };

    let (zpa, ca, ta, mut t_pos, mut p_pos) = run_tags(true);
    let (zpb, cb, tb, _, _) = run_tags(false);
    assert_eq!(zpa, (0, String::new(), None, 1));
    assert_eq!(ca, (81, String::new(), None, 6));
    assert_eq!(ta, (81, String::new(), None, 1));
    assert_eq!(
        (zpa, ca, ta),
        (zpb, cb, tb),
        "R17.18-01: top-level opp-deck tags must match World A vs B"
    );

    // Positive control: REVEALED=1 lifts masking on ZONE_POSITION, COST, and TITAN_ABILITY_USED_2.
    let pos_evs = feed_raw(
        &mut t_pos,
        &mut p_pos,
        &[
            "D 12:00:02.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=REVEALED value=1",
            "D 12:00:02.0100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=ZONE_POSITION value=2",
            "D 12:00:02.0200000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=COST value=5",
            "D 12:00:02.0300000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=TITAN_ABILITY_USED_2 value=1",
        ],
    );
    assert!(
        pos_evs.iter().any(|e| matches!(
            e,
            PowerEvent::EntityTag { entity_id: 81, card_id, tag, value: 2, .. }
                if tag == "ZONE_POSITION" && card_id == "CS2_029"
        )),
        "R17.18-01 positive control: REVEALED=1 ZONE_POSITION must preserve entity 81 & CS2_029: {pos_evs:?}"
    );
    assert!(
        pos_evs.iter().any(|e| matches!(
            e,
            PowerEvent::EntityTag { entity_id: 81, card_id, tag, value: 5, .. }
                if tag == "COST" && card_id == "CS2_029"
        )),
        "R17.18-01 positive control: REVEALED=1 COST must preserve CS2_029: {pos_evs:?}"
    );
    assert!(
        pos_evs.iter().any(|e| matches!(
            e,
            PowerEvent::EntityTag { entity_id: 81, card_id, tag, value: 1, .. }
                if tag == "TITAN_ABILITY_USED_2" && card_id == "CS2_029"
        )),
        "R17.18-01 positive control: REVEALED=1 TITAN_ABILITY_USED_2 must preserve CS2_029: {pos_evs:?}"
    );
}

fn check_r17_18_01_deck_discover() {
    use hm_core::events::HandDiscoveryKind;
    use hm_core::test_support::scenario::parse;

    let run_moonlit = |known: bool| {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let mut moonlit = spell("DED_002", 65_583, 2, Some("NATURE"), &[]);
        moonlit.collectible = true;
        let (mut t, mut p) = started_tracker(vec![fb, moonlit]);
        let mut meta = Vec::new();
        for line in [
            "PlayerID=1, PlayerName=Alice#111",
            "PlayerID=2, PlayerName=Bob#222",
        ] {
            parse(&mut p, &mut meta, "Game", line);
        }
        t.feed_power_events(&meta, false, true);
        let deck_card = if known {
            "+21 CS2_029\n:p=2\n:t=S\n:z=DECK\n"
        } else {
            "+21\n:p=2\n:z=DECK\n"
        };
        feed_script(
            &mut t,
            &mut p,
            &format!(
                "{deck_card}\
                 +80 DED_002\n:p=2\n:t=S\n:z=HAND\n\
                 @1 STEP=MAIN_ACTION\n@1 TURN=4\n@2 CURRENT_PLAYER=0\n@3 CURRENT_PLAYER=1\n\
                 >PLAY 80 0\n@80 z=PLAY\n>POWER 80 0\n+91\n:p=2\n:z=SETASIDE\n"
            ),
        );
        let option =
            "Entities[0]=[entityName=UNKNOWN ENTITY id=91 zone=SETASIDE zonePos=0 cardId= player=2]";
        let mut choices = Vec::new();
        for (channel, line) in [
            ("EntityChoices", "id=3 Player=Bob#222 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1"),
            ("EntityChoices", "Source=[entityName=Moonlit Guidance id=80 zone=PLAY zonePos=0 cardId=DED_002 player=2]"),
            ("EntityChoices", option),
            ("EntitiesChosen", "id=3 Player=Bob#222 EntitiesCount=1"),
            ("EntitiesChosen", option),
        ] {
            parse(&mut p, &mut choices, channel, line);
        }
        t.feed_power_events(&choices, false, true);
        feed_script(
            &mut t,
            &mut p,
            "@91 z=HAND\n@91 385=80\n+93 DED_002e\n:p=2\n:t=ENCHANTMENT\n:z=SETASIDE\n:ATTACHED=3\n:CREATOR=80\n:TAG_ONE_TURN_EFFECT=1\n@93 z=PLAY\n@93 TAG_SCRIPT_DATA_NUM_1=91\n@93 TAG_SCRIPT_DATA_NUM_2=21\n.\n@80 z=GRAVEYARD\n.\n",
        );
        let draw_evs = scenario::lines(
            &mut p,
            ">PLAY 91 0\n~91 CS2_029\n:p=2\n:t=S\n:z=HAND\n@91 z=PLAY\n>TRIGGER 93 0\n@21 z=HAND\n@93 z=GRAVEYARD\n.\n.\n",
        );
        t.feed_power_events(&draw_evs, false, true);
        draw_evs
            .into_iter()
            .find_map(|e| match e {
                PowerEvent::HandDiscoveryResult {
                    source: 80,
                    controller: 2,
                    cards,
                    ..
                } => Some(cards),
                _ => None,
            })
            .expect("Moonlit Guidance DrawnOriginal HandDiscoveryResult must be emitted")
    };

    let ma = run_moonlit(true);
    let mb = run_moonlit(false);
    assert_eq!(
        ma, mb,
        "R17.18-01: Moonlit Guidance DrawnOriginal must match World A vs B"
    );
    assert!(
        ma.len() == 1
            && ma[0].entity_id == 21
            && ma[0].kind == HandDiscoveryKind::DrawnOriginal
            && ma[0].card_id.is_none(),
        "R17.18-01: Moonlit Guidance DrawnOriginal must emit card_id=None on face-up created-in-deck card: {ma:?}"
    );
}

/// R17.18-01 [P0]: Zero-leak across all 5 immediate parser neighbors for face-up created-in-deck
/// and `JOUST`-revealed opponent cards (`hidden_in_deck == false`, `REVEALED != 1`):
/// (a) private `DECK -> HAND` / `DECK -> SECRET` moves & cached tags (+ `SHOW_ENTITY` & `CASTS_WHEN_DRAWN=1` positive controls),
/// (b) anonymous `DECK` `ControlChange` via both `TAG_CHANGE CONTROLLER` and `FULL_ENTITY - Updating CardID=` (+ `SHOW_ENTITY` positive control),
/// (c) top-level opp-deck `ZONE_POSITION` / `COST` / `TITAN_ABILITY_USED_1` (`emit_named_entity_tag`) (+ `REVEALED=1` positive control),
/// (d) opp deck-discover (`DED_002` Moonlit Guidance `DrawnOriginal`) emitting `HandDiscoveryResult(card_id: None)` identically in World A vs B.
#[test]
fn r17_18_01_faceup_joust_neighbors_zero_leak() {
    check_r17_18_01_deck_moves();
    check_r17_18_01_control_change();
    check_r17_18_01_deck_tags();
    check_r17_18_01_deck_discover();
}

fn r17_18_02_setup() -> (Tracker, PowerLogParser) {
    let mut frost = spell("CS2_024", 662, 2, Some("FROST"), &[]);
    frost.collectible = true;
    let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
    fb.collectible = true;
    let (mut t, mut p) = started_tracker(vec![frost, fb]);
    let my_code = encode_deckstring(&DeckDefinition {
        format: 2,
        heroes: vec![637],
        cards: vec![(662, 1), (315, 1)],
        sideboards: vec![],
    })
    .expect("my deckstring");
    t.set_active_deck(&my_code).expect("set_active_deck");
    let opp_code = encode_deckstring(&DeckDefinition {
        format: 2,
        heroes: vec![813],
        cards: vec![(662, 1)],
        sideboards: vec![],
    })
    .expect("opp deckstring");
    t.import_opponent_deck(&opp_code)
        .expect("import_opponent_deck");
    feed_script(
        &mut t,
        &mut p,
        "+20\n:p=1\n:z=DECK\n+21\n:p=1\n:z=DECK\n+89\n:p=2\n:z=DECK\n@1 STEP=MAIN_ACTION",
    );
    (t, p)
}

fn r17_18_02_rem_frost(t: &Tracker) -> Option<i64> {
    t.deck_vm()
        .expect("deck_vm")
        .cards
        .into_iter()
        .find(|c| c.card_id == "CS2_024")
        .map(|c| c.remaining)
}

fn r17_18_02_reconnect_opp_deck(t: &mut Tracker, opp_zone: &str) -> PowerLogParser {
    let mut p_rec = PowerLogParser::new();
    feed_script(
        t,
        &mut p_rec,
        &format!(
            "{R17_1_RECONNECT_HEAD}\
             +4 HERO_08\n:p=1\n:t=HERO\n:z=PLAY\n@2 HERO_ENTITY=4\n\
             +5 HERO_09\n:p=2\n:t=HERO\n:z=PLAY\n@3 HERO_ENTITY=5\n\
             +20\n:p=1\n:z=DECK\n\
             +21\n:p=1\n:z=DECK\n\
             +89\n:p=2\n:z={opp_zone}\n\
             @1 STEP=MAIN_ACTION"
        ),
    );
    p_rec
}

fn check_r17_18_02_failure_a() {
    let (mut t, mut p) = r17_18_02_setup();
    feed_script(&mut t, &mut p, "@89 p=1\n@1 STEP=MAIN_ACTION");
    assert_eq!(t.cs.created.get("?").copied().unwrap_or(0), 1);
    let _p_rec = r17_18_02_reconnect_opp_deck(&mut t, "DECK");
    // In-deck Reveal of 89 back in opp DECK must clear pending opp & settle mine accounting (`?` 1 -> 0).
    t.feed_power_events(
        &[PowerEvent::Reveal {
            deck_observation: Default::default(),
            entity_id: 89,
            card_id: "CS2_024".into(),
            controller: 2,
            zone: "DECK".into(),
            premium: 0,
            creator_dbf_id: None,
            creator_card_id: None,
            identity_changed: None,
        }],
        false,
        true,
    );
    assert_eq!(
        (
            t.cs.created.get("?").copied().unwrap_or(0),
            t.cs.created.get("CS2_024").copied().unwrap_or(0),
            r17_18_02_rem_frost(&t),
            t.cs.history.opp_deck.get(662).map(|e| e.remaining),
            t.cs.pending_deck_exit.contains_key(&89),
        ),
        (0, 0, Some(1), Some(1), false),
        "R17.18-02 Failure A: in-deck opp Reveal after opp->me anon + reconnect must undo ? and clear pending_deck_exit"
    );
}

fn check_r17_18_02_failure_b() {
    let (mut t, mut p) = r17_18_02_setup();
    feed_script(&mut t, &mut p, "@89 p=1\n@1 STEP=MAIN_ACTION");
    assert_eq!(t.cs.created.get("?").copied().unwrap_or(0), 1);
    let mut p_rec = r17_18_02_reconnect_opp_deck(&mut t, "DECK");
    // Revealed ControlChange (opp -> me) on 89 must convert ? -> CS2_024, debit opp, and clear pending_deck_exit.
    feed_script(
        &mut t,
        &mut p_rec,
        "~89 CS2_024\n:p=1\n:t=S\n:z=DECK\n@1 STEP=MAIN_ACTION",
    );
    assert_eq!(
        (
            t.cs.created.get("?").copied().unwrap_or(0),
            t.cs.created.get("CS2_024").copied().unwrap_or(0),
            t.cs.history.opp_deck.get(662).map(|e| e.remaining),
            t.cs.pending_deck_exit.contains_key(&89),
        ),
        (0, 1, Some(0), false),
        "R17.18-02 Failure B: revealed ControlChange opp->me after reconnect must convert ?->CS2_024 and debit opp"
    );
    feed_script(
        &mut t,
        &mut p_rec,
        "~89 CS2_024\n:p=1\n:t=S\n:z=HAND\n@1 STEP=MAIN_ACTION",
    );
    assert_eq!(
        (
            t.cs.created.get("?").copied().unwrap_or(0),
            t.cs.created.get("CS2_024").copied().unwrap_or(0),
            r17_18_02_rem_frost(&t),
            t.cs.my_hand_gained.contains_key(&89),
        ),
        (0, 0, Some(1), true),
        "R17.18-02 Failure B: drawing 89 must consume created[CS2_024], keep my remaining=1, and mark gained=true"
    );
}

fn check_r17_18_02_failure_c() {
    for origin_kind in ["starting", "gen_unknown"] {
        for reveal_mode in ["zone_to_deck", "joust", "direct_draw"] {
            let (mut t, mut p) = r17_18_02_setup();
            let eid = if origin_kind == "starting" {
                20
            } else {
                feed_script(&mut t, &mut p, "+60\n:p=1\n:z=DECK\n@1 STEP=MAIN_ACTION");
                assert_eq!(t.cs.created.get("?").copied().unwrap_or(0), 1);
                60
            };
            // Non-reconnect me -> opp -> me anon, then anon DECK -> SETASIDE -> DECK round-trip
            // (clears pending.mine while keeping opp_to_me_placeholders=1 and mine_origin_saved=true).
            feed_script(
                &mut t,
                &mut p,
                &format!(
                    "@{eid} p=2\n@1 STEP=MAIN_ACTION\n\
                     @{eid} p=1\n@1 STEP=MAIN_ACTION\n\
                     @{eid} z=SETASIDE\n@1 STEP=MAIN_ACTION\n\
                     @{eid} z=DECK\n@1 STEP=MAIN_ACTION"
                ),
            );
            let pending =
                t.cs.pending_deck_exit
                    .get(&eid)
                    .copied()
                    .expect("pending survives roundtrip");
            assert!(
                !pending.mine && pending.opp_to_me_placeholders == 1 && pending.mine_origin_saved,
                "R17.18-02 Failure C precondition ({origin_kind}/{reveal_mode}): pending.mine=false, opp_to_me_placeholders=1, mine_origin_saved=true: {pending:?}"
            );
            match reveal_mode {
                "zone_to_deck" => {
                    // Bounce anon DECK -> SETASIDE, then reconnect-style or revealed SETASIDE -> DECK via Zone!
                    // Also test direct revealed Zone -> DECK from SETASIDE without re-setting mine by using opp->me reconnect in opp HAND below.
                    feed_script(
                        &mut t,
                        &mut p,
                        &format!(
                            "@{eid} z=SETASIDE\n@1 STEP=MAIN_ACTION\n\
                             ~{eid} CS2_024\n:p=1\n:t=S\n:z=DECK\n@1 STEP=MAIN_ACTION"
                        ),
                    );
                }
                "joust" => {
                    t.feed_power_events(
                        &[PowerEvent::Joust {
                            entity_id: eid,
                            card_id: "CS2_024".into(),
                            controller: 1,
                            zone: "DECK".into(),
                        }],
                        false,
                        true,
                    );
                }
                "direct_draw" => {
                    feed_script(
                        &mut t,
                        &mut p,
                        &format!("~{eid} CS2_024\n:p=1\n:t=S\n:z=HAND\n@1 STEP=MAIN_ACTION"),
                    );
                }
                _ => unreachable!(),
            }
            if reveal_mode != "direct_draw" {
                let expected_created = if origin_kind == "starting" { 0 } else { 1 };
                assert_eq!(
                    (
                        t.cs.created.get("?").copied().unwrap_or(0),
                        t.cs.created.get("CS2_024").copied().unwrap_or(0),
                        r17_18_02_rem_frost(&t),
                        t.cs.pending_deck_exit.contains_key(&eid),
                    ),
                    (0, expected_created, Some(1), false),
                    "R17.18-02 Failure C ({origin_kind}/{reveal_mode}): in-deck reveal after round-trip must undo ghost ? and clear pending"
                );
                feed_script(
                    &mut t,
                    &mut p,
                    &format!("~{eid} CS2_024\n:p=1\n:t=S\n:z=HAND\n@1 STEP=MAIN_ACTION"),
                );
            }
            let expected_rem = if origin_kind == "starting" {
                Some(0)
            } else {
                Some(1)
            };
            let expected_gained = origin_kind != "starting";
            assert_eq!(
                (
                    t.cs.created.get("?").copied().unwrap_or(0),
                    t.cs.created.get("CS2_024").copied().unwrap_or(0),
                    r17_18_02_rem_frost(&t),
                    t.cs.pending_deck_exit.contains_key(&eid),
                    t.cs.my_hand_gained.contains_key(&eid),
                ),
                (0, 0, expected_rem, false, expected_gained),
                "R17.18-02 Failure C ({origin_kind}/{reveal_mode}): final draw must leave exact ledger with zero ghost ?"
            );
        }
    }

    // Bonus revealed Zone(HAND -> DECK) with pending.mine == false && pending.has_mine_accounting() == true (opp 89 reconnected in opp HAND, shuffled revealed into my DECK).
    let (mut t, mut p) = r17_18_02_setup();
    feed_script(&mut t, &mut p, "@89 p=1\n@1 STEP=MAIN_ACTION");
    let mut p_rec = r17_18_02_reconnect_opp_deck(&mut t, "HAND");
    let pending =
        t.cs.pending_deck_exit
            .get(&89)
            .copied()
            .expect("pending 89");
    assert!(!pending.mine && pending.opp && pending.opp_to_me_placeholders == 1);
    feed_script(
        &mut t,
        &mut p_rec,
        "~89 CS2_024\n:p=1\n:t=S\n:z=DECK\n@1 STEP=MAIN_ACTION",
    );
    assert_eq!(
        (
            t.cs.created.get("?").copied().unwrap_or(0),
            t.cs.created.get("CS2_024").copied().unwrap_or(0),
            t.cs.history.opp_deck.get(662).map(|e| e.remaining),
            t.cs.pending_deck_exit.contains_key(&89),
        ),
        (0, 1, Some(0), false),
        "R17.18-02 Failure C (revealed Zone HAND->DECK): must convert ?->CS2_024, debit opp, and clear pending"
    );
}

/// R17.18-02 [P1]: Every revealed (`!card_id.is_empty()`) `PendingDeckExit` mine-side check uses
/// `p.has_mine_accounting()` rather than `p.mine`, closing all 3 failure modes where `pending.mine`
/// is `false` while `opp_to_me_placeholders > 0` or `mine_origin_saved == true` (while keeping
/// hidden `card_id.is_empty()` paths strictly on `p.has(to_mine)` for 0-bit zero-leak).
#[test]
fn r17_18_02_pending_mine_accounting_after_reconnect_and_roundtrip() {
    check_r17_18_02_failure_a();
    check_r17_18_02_failure_b();
    check_r17_18_02_failure_c();
}

fn check_r17_19_01_deck_tag_card_type_and_board() {
    let run_world = |card_id: &str, card_type: &str| {
        let mut yeti = minion("CS2_182", 90, 4, 4, 5, &[], &[]);
        yeti.collectible = true;
        let (mut t, mut p) = started_tracker(vec![yeti]);
        let head = format!(
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID={card_id}"
        );
        let ct_line = format!(
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CARDTYPE value={card_type}"
        );
        feed_raw(
            &mut t,
            &mut p,
            &[
                &head,
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                &ct_line,
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        // Feed top-level opp-deck tags across emit_entity_tag_inner (COST, COPIED_FROM_ENTITY_ID, ATK)
        // and emit_named_entity_tag (3140 / TITAN_ABILITY_USED_1).
        let evs = feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=COST value=6",
                "D 12:00:01.0100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=COPIED_FROM_ENTITY_ID value=60",
                "D 12:00:01.0200000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=ATK value=9",
                "D 12:00:01.0300000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=3140 value=1",
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        let tags: Vec<_> = evs
            .into_iter()
            .filter_map(|e| match e {
                PowerEvent::EntityTag {
                    entity_id,
                    card_id,
                    card_type,
                    tag,
                    value,
                    ..
                } if matches!(
                    tag.as_str(),
                    "COST" | "COPIED_FROM_ENTITY_ID" | "ATK" | "TITAN_ABILITY_USED_1"
                ) =>
                {
                    Some((entity_id, card_id, card_type, tag, value))
                }
                _ => None,
            })
            .collect();
        (tags, t.cs.board.clone())
    };

    let (tags_a, board_a) = run_world("CS2_182", "MINION");
    let (tags_b_inv, board_b_inv) = run_world("", "INVALID");
    let (tags_b_min, board_b_min) = run_world("", "MINION");
    assert_eq!(
        tags_a, tags_b_inv,
        "R17.19-01: World A (CS2_182/MINION) must match World B (empty/INVALID)"
    );
    assert_eq!(
        tags_a, tags_b_min,
        "R17.19-01: World A (CS2_182/MINION) must match World B (empty/MINION)"
    );
    assert!(
        tags_a
            .iter()
            .any(|(_, _, _, tag, _)| tag == "COST")
            && tags_a
                .iter()
                .any(|(_, _, _, tag, _)| tag == "COPIED_FROM_ENTITY_ID")
            && tags_a
                .iter()
                .any(|(_, _, _, tag, _)| tag == "TITAN_ABILITY_USED_1"),
        "R17.19-01 non-vacuous: expected COST, COPIED_FROM_ENTITY_ID, and TITAN_ABILITY_USED_1 tags: {tags_a:?}"
    );
    assert!(
        tags_a
            .iter()
            .all(|(_, cid, ct, _, _)| cid.is_empty() && ct.is_none()),
        "R17.19-01: every masked deck EntityTag must emit card_id=\"\" and card_type=None: {tags_a:?}"
    );
    assert!(
        board_a.is_empty() && board_b_inv.is_empty() && board_b_min.is_empty(),
        "R17.19-01: deck ATK buff must never write self.cs.board"
    );
}

fn check_r17_19_02_unrevealed_deck_exit_scrubs_cost_and_cardtype() {
    let run_draw = |mode: &str, reveal_draw: bool| {
        let mut fb = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        fb.collectible = true;
        let (mut t, mut p) = started_tracker(vec![fb]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=80 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CARDTYPE value=INVALID",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        match mode {
            "faceup" => {
                feed_raw(
                    &mut t,
                    &mut p,
                    &[
                        "D 12:00:00.2500000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=CS2_029",
                        "D 12:00:00.2500000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                        "D 12:00:00.2500000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                        "D 12:00:00.2500000 GameState.DebugPrintPower() -     tag=COST value=6",
                        "D 12:00:00.2500000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                        "D 12:00:00.2600000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                    ],
                );
            }
            "joust" => {
                feed_raw(
                    &mut t,
                    &mut p,
                    &[
                        "D 12:00:00.2500000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                        "D 12:00:00.2500000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                        "D 12:00:00.2500000 GameState.DebugPrintPower() -     tag=CARDTYPE value=INVALID",
                        "D 12:00:00.2500000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                        "D 12:00:00.2600000 GameState.DebugPrintPower() - META_DATA - Meta=JOUST Data=0 InfoCount=1",
                        "D 12:00:00.2600000 GameState.DebugPrintPower() - Info[0] = [entityName=Fireball id=81 zone=DECK zonePos=0 cardId=CS2_029 player=2]",
                        "D 12:00:00.2700000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=COST value=6",
                    ],
                );
            }
            "empty_invalid" => {
                feed_raw(
                    &mut t,
                    &mut p,
                    &[
                        "D 12:00:00.2500000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=",
                        "D 12:00:00.2500000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                        "D 12:00:00.2500000 GameState.DebugPrintPower() -     tag=CARDTYPE value=INVALID",
                        "D 12:00:00.2500000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                        "D 12:00:00.2700000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=COST value=6",
                    ],
                );
            }
            _ => unreachable!(),
        }
        let evs = if reveal_draw {
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=81 CardID=CS2_029",
                    "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                    "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                    "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=COST value=6",
                    "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
                    "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            )
        } else {
            feed_raw(
                &mut t,
                &mut p,
                &[
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=ZONE value=HAND",
                    "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                ],
            )
        };
        let zone = evs
            .iter()
            .find_map(|e| match e {
                PowerEvent::Zone {
                    entity_id: 81,
                    card_id,
                    card_type,
                    to,
                    ..
                } if to == "HAND" => Some((card_id.clone(), card_type.clone())),
                _ => None,
            })
            .expect("Zone DECK->HAND");
        let opp = t.opp_vm();
        let game = t.game_vm();
        let deck = t.deck_vm();
        let hs = hm_contract::types::HsVM::default();
        let ovl = hm_core::overlay_vm::overlay_vm(&hm_core::overlay_vm::OverlayInput {
            game: &game,
            hs: &hs,
            deck: deck.as_ref(),
            opp: &opp,
            has_bg: false,
            arena_draft_ui: false,
            client_table: hm_core::overlay_vm::ClientTable::Ready,
            trackers_in_background: false,
            flags: hm_core::overlay_vm::OverlayFlags {
                overlay_enabled: true,
                show_opp_hand_markers: true,
                ..Default::default()
            },
        });
        let hand_cost = opp.hand[0].cost;
        let chip_cost = ovl.hand_markers.expect("hand_markers").chips[0].cost;
        (zone, hand_cost, chip_cost)
    };

    let wa = run_draw("faceup", false);
    let wj = run_draw("joust", false);
    let wb = run_draw("empty_invalid", false);
    assert_eq!(
        wa,
        ((String::new(), None), None, None),
        "R17.19-02: unrevealed DECK->HAND must emit card_id=\"\", card_type=None, hand.cost=None, chip.cost=None"
    );
    assert_eq!(wa, wj, "R17.19-02: faceup vs joust must match");
    assert_eq!(
        wa, wb,
        "R17.19-02: faceup/joust (World A) vs empty-face with deck COST=6 & CARDTYPE=INVALID (World B) must match"
    );

    // Positive control: genuine SHOW_ENTITY draw reveals CS2_029 & cost 6 in both opp_vm().hand and hand_markers.chips.
    let pos = run_draw("empty_invalid", true);
    assert_eq!(
        pos,
        (("CS2_029".into(), Some("SPELL".into())), Some(6), Some(6)),
        "R17.19-02 positive control: SHOW_ENTITY draw must preserve card_id, card_type, and cost=6"
    );
}

fn check_r17_19_03_faceup_deck_repackaged_box_copy_zero_leak() {
    let run_copy = |copy_source: i64| {
        let cards = vec![
            spell("TOY_879", 105_472, 7, None, &[]),
            spell("TOY_879t", 108_611, 2, None, &[]),
            minion("MIS_308", 108_980, 4, 4, 4, &[], &[]),
        ];
        let (mut t, mut p) = started_tracker(cards);
        // Box 100 is created face-up in opp DECK (NO HIDE_ENTITY -> hidden_in_deck == false, REVEALED != 1).
        feed_script(
            &mut t,
            &mut p,
            "+21 MIS_308\n:t=M\n:p=1\n:z=PLAY\n\
             +30 TOY_879\n:t=S\n:p=1\n:z=HAND\n\
             +99\n:p=2\n:z=DECK\n\
             @1 STEP=MAIN_ACTION\n@1 TURN=7\n@2 CURRENT_PLAYER=1\n\
             >PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n\
             +100 TOY_879t\n:t=S\n:p=2\n:CREATOR=30\n:DISPLAYED_CREATOR=30\n:z=DECK\n\
             +101 MIS_308\n:t=M\n:p=2\n:CREATOR=30\n:z=SETASIDE\n@101 COPIED_FROM_ENTITY_ID=21\n@21 z=REMOVEDFROMGAME\n\
             .\n@30 z=GRAVEYARD\n.\n@1 STEP=MAIN_ACTION",
        );
        let copy_evs = scenario::lines(
            &mut p,
            &format!(
                "+110\n:t=S\n:p=2\n:COPIED_FROM_ENTITY_ID={copy_source}\n:z=HAND\n@1 STEP=MAIN_ACTION"
            ),
        );
        t.feed_power_events(&copy_evs, false, true);
        let copy_ctx_dbg = copy_evs
            .iter()
            .find_map(|e| match e {
                PowerEvent::Zone {
                    entity_id: 110,
                    block_ctx,
                    ..
                } => Some(format!("{block_ctx:?}")),
                _ => None,
            })
            .expect("Zone CREATED->HAND for copy 110");
        let hidden_dyn = t.dynamic_related_for("TOY_879t", MatchSide::Opp, Some(110));
        (copy_ctx_dbg, hidden_dyn, t, p)
    };

    let (dbg_a, dyn_a, mut t_a, mut p_a) = run_copy(100);
    let (dbg_b, dyn_b, _, _) = run_copy(99);
    assert!(
        dbg_a.contains("repackaged_copy_source: None"),
        "R17.19-03: unrevealed face-up deck TOY_879t (100) must emit repackaged_copy_source: None while copy 110 is hidden: {dbg_a}"
    );
    assert!(
        dbg_b.contains("repackaged_copy_source: None"),
        "R17.19-03: non-box copy source 99 must emit repackaged_copy_source: None: {dbg_b}"
    );
    assert!(
        dyn_a.is_none() && dyn_b.is_none(),
        "R17.19-03: dynamic_related_for(TOY_879t, Opp, Some(110)) must be None while copy 110 is hidden"
    );

    // Positive control 1: once SHOW_ENTITY reveals 110 as TOY_879t, post-reveal linkage exposes ["MIS_308"].
    feed_script(
        &mut t_a,
        &mut p_a,
        "~110 TOY_879t\n:t=S\n:p=2\n:z=HAND\n@1 STEP=MAIN_ACTION",
    );
    let revealed_ids: Vec<String> = t_a
        .dynamic_related_for("TOY_879t", MatchSide::Opp, Some(110))
        .expect("R17.19-03 positive control: revealed copy 110 must link box contents")
        .cards
        .into_iter()
        .map(|c| c.card_id)
        .collect();
    assert_eq!(revealed_ids, vec!["MIS_308"]);

    // Positive control 2 (non-vacuous Debug check): once 100 is publicly revealed in HAND, a local copy emits Some(100).
    let pos_evs = scenario::lines(
        &mut p_a,
        "~100 TOY_879t\n:t=S\n:p=2\n:z=HAND\n\
         +111 TOY_879t\n:t=S\n:p=1\n:COPIED_FROM_ENTITY_ID=100\n:z=HAND\n@1 STEP=MAIN_ACTION",
    );
    let pos_dbg = pos_evs
        .iter()
        .find_map(|e| match e {
            PowerEvent::Zone {
                entity_id: 111,
                block_ctx,
                ..
            } => Some(format!("{block_ctx:?}")),
            _ => None,
        })
        .expect("Zone CREATED->HAND for positive-control copy 111");
    assert!(
        pos_dbg.contains("repackaged_copy_source: Some(100)"),
        "R17.19-03 positive control: revealed source + local copy must emit repackaged_copy_source: Some(100): {pos_dbg}"
    );
}

/// R17.19-01..03 [P0]: Final 3 one-line zero-leak closures:
/// (1) masked deck `EntityTag` (`emit_entity_tag_inner` & `emit_named_entity_tag`) unconditionally emits `card_type: None`
///     across World A (`CS2_182`/`MINION`) vs World B (empty/`INVALID` & empty/`MINION`), and never writes `self.cs.board`;
/// (2) unrevealed opp `DECK -> HAND` unconditionally scrubs deck-phase `COST` & `CARDTYPE` on empty-face cards too,
///     emitting identical `card_type: None`, `opp_vm().hand[0].cost == None`, and `hand_markers.chips[0].cost == None`;
/// (3) face-up created-in-deck `TOY_879t` (`hidden_in_deck == false`, `REVEALED != 1`) suppresses `repackaged_copy_source`
///     while copy is hidden, preserving post-reveal `SHOW_ENTITY` linkage to `["MIS_308"]`.
#[test]
fn r17_19_01_to_03_cardtype_cached_cost_and_repackaged_deck_zero_leak() {
    check_r17_19_01_deck_tag_card_type_and_board();
    check_r17_19_02_unrevealed_deck_exit_scrubs_cost_and_cardtype();
    check_r17_19_03_faceup_deck_repackaged_box_copy_zero_leak();
}

fn check_r17_20_01_unconditional_creator_strip_and_positive_controls() {
    // Subcase (a) & (b): Unrevealed opp DECK->HAND unconditionally strips non-portal creator_card_id,
    // creator_dbf_id, and block_ctx.creator_entity_id across:
    //   - Jousted/face-up created card (81 with CREATOR=30)
    //   - Empty-face shuffled created card (82 with CREATOR=30)
    //   - Ordinary starting deck card (80 with no CREATOR)
    let run_draw = |mode: &str| {
        let mut src = spell("CS2_029", 315, 4, Some("FIRE"), &[]);
        src.collectible = true;
        let mut yeti = minion("CS2_182", 90, 4, 4, 5, &[], &[]);
        yeti.collectible = true;
        let (mut t, mut p) = started_tracker(vec![src, yeti]);
        feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:00.0800000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=30 CardID=CS2_029",
                "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=ZONE value=GRAVEYARD",
                "D 12:00:00.0900000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=80 CardID=",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:00.0900000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        let draw_eid = match mode {
            "faceup_created" => {
                feed_raw(
                    &mut t,
                    &mut p,
                    &[
                        "D 12:00:00.3000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID=CS2_182",
                        "D 12:00:00.3000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                        "D 12:00:00.3000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
                        "D 12:00:00.3000000 GameState.DebugPrintPower() -     tag=CREATOR value=30",
                        "D 12:00:00.3000000 GameState.DebugPrintPower() -     tag=CREATOR_DBID value=315",
                        "D 12:00:00.3000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                        "D 12:00:00.3500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                    ],
                );
                81
            }
            "empty_created" => {
                feed_raw(
                    &mut t,
                    &mut p,
                    &[
                        "D 12:00:00.3000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=82 CardID=",
                        "D 12:00:00.3000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                        "D 12:00:00.3000000 GameState.DebugPrintPower() -     tag=CREATOR value=30",
                        "D 12:00:00.3000000 GameState.DebugPrintPower() -     tag=CREATOR_DBID value=315",
                        "D 12:00:00.3000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                        "D 12:00:00.3500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
                    ],
                );
                82
            }
            "ordinary_start" => 80,
            _ => unreachable!(),
        };
        let evs = feed_raw(
            &mut t,
            &mut p,
            &[
                &format!(
                    "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity={draw_eid} tag=ZONE value=HAND"
                ),
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        let zone_creator = evs
            .iter()
            .find_map(|e| match e {
                PowerEvent::Zone {
                    entity_id,
                    to,
                    creator_card_id,
                    creator_dbf_id,
                    block_ctx,
                    ..
                } if *entity_id == draw_eid && to == "HAND" => {
                    let dbg = format!("{block_ctx:?}");
                    assert!(
                        dbg.contains("creator_entity_id: None"),
                        "R17.20-01 ({mode}): block_ctx.creator_entity_id must be None: {dbg}"
                    );
                    Some((creator_card_id.clone(), *creator_dbf_id))
                }
                _ => None,
            })
            .expect("Zone DECK->HAND");
        let hand = &t.opp_vm().hand[0];
        (
            zone_creator,
            hand.creator_card_id.clone(),
            hand.creator_name.clone(),
        )
    };

    let faceup = run_draw("faceup_created");
    let empty_created = run_draw("empty_created");
    let ordinary = run_draw("ordinary_start");
    assert_eq!(
        faceup,
        ((None, None), None, None),
        "R17.20-01: face-up created deck card drawn unrevealed must strip all creator fields"
    );
    assert_eq!(
        empty_created, ordinary,
        "R17.20-01: empty-face shuffled card (CREATOR=30) must match ordinary starting deck card"
    );
    assert_eq!(faceup, empty_created);

    // Positive control 1: Kil'jaeden Portal (GDB_145e) preserves public portal creator AND block_ctx.creator_entity_id=Some(40) on unrevealed DECK->HAND.
    let mut portal = spell("GDB_145e", 112_361, 0, None, &[]);
    portal.name = "Endless Portal".into();
    let (mut t_kj, mut p_kj) = started_tracker(vec![portal]);
    let kj_evs = feed_raw(
        &mut t_kj,
        &mut p_kj,
        &[
            "D 12:00:00.0800000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=40 CardID=GDB_145e",
            "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=CARDTYPE value=ENCHANTMENT",
            "D 12:00:00.0800000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=85 CardID=",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CREATOR value=40",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=85 tag=ZONE value=HAND",
            "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    let kj_ctx_dbg = kj_evs
        .iter()
        .find_map(|e| match e {
            PowerEvent::Zone {
                entity_id: 85,
                to,
                block_ctx,
                ..
            } if to == "HAND" => Some(format!("{block_ctx:?}")),
            _ => None,
        })
        .expect("Zone DECK->HAND for Kil'jaeden draw 85");
    assert!(
        kj_ctx_dbg.contains("creator_entity_id: Some(40)"),
        "R17.20-01 positive control: Kil'jaeden Portal draw must preserve block_ctx.creator_entity_id=Some(40): {kj_ctx_dbg}"
    );
    assert_eq!(
        t_kj.opp_vm().hand[0].creator_card_id.as_deref(),
        Some("GDB_145e"),
        "R17.20-01 positive control: Kil'jaeden Portal creator must remain preserved on unrevealed DECK->HAND"
    );

    // Positive control 2: Ambassador Faelin (TSC_067) confirmed deck birth still attributes creator on unrevealed DECK->HAND.
    let mut faelin = minion("TSC_067", 74_907, 4, 4, 5, &[], &["BATTLECRY"]);
    faelin.collectible = true;
    faelin.name = "Ambassador Faelin".into();
    let (mut t_f, mut p_f) = started_tracker(vec![faelin]);
    feed_script(
        &mut t_f,
        &mut p_f,
        "+70 TSC_067\n:t=M\n:p=2\n:z=HAND\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=4\n@3 CURRENT_PLAYER=1\n\
         >PLAY 70 0\n@70 z=PLAY\n>POWER 70 0\n\
         +86\n:p=2\n:CREATOR=70\n:DISPLAYED_CREATOR=70\n:z=DECK\n\
         .\n.\n@1 STEP=MAIN_ACTION\n\
         @86 z=HAND\n@1 STEP=MAIN_ACTION",
    );
    assert_eq!(
        t_f.opp_vm().hand[0].creator_card_id.as_deref(),
        Some("TSC_067"),
        "R17.20-01 positive control: confirmed Faelin deck birth must preserve TSC_067 creator on unrevealed DECK->HAND"
    );
}

fn check_r17_20_02_hidden_opp_copy_of_public_repackaged_box_zero_leak() {
    // Subcase (a): Cross-side secret copy of MY TOY_879t (p=1 HAND box 100 vs non-box 99) -> opp hidden HAND copy 110.
    let run_cross_side = |copy_source: i64| {
        let cards = vec![
            spell("TOY_879", 105_472, 7, None, &[]),
            spell("TOY_879t", 108_611, 2, None, &[]),
            minion("MIS_308", 108_980, 4, 4, 4, &[], &[]),
        ];
        let (mut t, mut p) = started_tracker(cards);
        feed_script(
            &mut t,
            &mut p,
            "+21 MIS_308\n:t=M\n:p=2\n:z=PLAY\n\
             +30 TOY_879\n:t=S\n:p=2\n:z=HAND\n\
             +99 MIS_308\n:t=M\n:p=1\n:z=HAND\n\
             @1 STEP=MAIN_ACTION\n@1 TURN=7\n@3 CURRENT_PLAYER=1\n\
             >PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n\
             +100 TOY_879t\n:t=S\n:p=1\n:CREATOR=30\n:DISPLAYED_CREATOR=30\n:z=DECK\n\
             +101 MIS_308\n:t=M\n:p=1\n:CREATOR=30\n:z=SETASIDE\n@101 COPIED_FROM_ENTITY_ID=21\n@21 z=REMOVEDFROMGAME\n\
             .\n@30 z=GRAVEYARD\n.\n\
             ~100 TOY_879t\n:t=S\n:p=1\n:z=HAND\n@1 STEP=MAIN_ACTION",
        );
        let copy_evs = scenario::lines(
            &mut p,
            &format!(
                "+110\n:t=S\n:p=2\n:COPIED_FROM_ENTITY_ID={copy_source}\n:z=HAND\n@1 STEP=MAIN_ACTION"
            ),
        );
        t.feed_power_events(&copy_evs, false, true);
        let copy_ctx_dbg = copy_evs
            .iter()
            .find_map(|e| match e {
                PowerEvent::Zone {
                    entity_id: 110,
                    block_ctx,
                    ..
                } => Some(format!("{block_ctx:?}")),
                _ => None,
            })
            .expect("Zone CREATED->HAND for copy 110");
        let hidden_dyn = t.dynamic_related_for("TOY_879t", MatchSide::Opp, Some(110));
        (copy_ctx_dbg, hidden_dyn, t, p)
    };

    let (ca, da, mut ta, mut pa) = run_cross_side(100);
    let (cb, db, _, _) = run_cross_side(99);
    assert!(
        ca.contains("repackaged_copy_source: None"),
        "R17.20-02(a): hidden opp copy of MY TOY_879t must emit repackaged_copy_source: None: {ca}"
    );
    assert!(
        cb.contains("repackaged_copy_source: None"),
        "R17.20-02(a): non-box copy source 99 must emit repackaged_copy_source: None: {cb}"
    );
    assert!(
        da.is_none() && db.is_none(),
        "R17.20-02(a): hidden opp copy of MY TOY_879t must return None for dynamic_related_for"
    );
    // Positive control (non-vacuous Debug check): local copy of MY TOY_879t (p=1) emits repackaged_copy_source: Some(100).
    let pos_a_evs = scenario::lines(
        &mut pa,
        "+111 TOY_879t\n:t=S\n:p=1\n:COPIED_FROM_ENTITY_ID=100\n:z=HAND\n@1 STEP=MAIN_ACTION",
    );
    let pos_a_dbg = pos_a_evs
        .iter()
        .find_map(|e| match e {
            PowerEvent::Zone {
                entity_id: 111,
                block_ctx,
                ..
            } => Some(format!("{block_ctx:?}")),
            _ => None,
        })
        .expect("Zone CREATED->HAND for local copy 111");
    assert!(
        pos_a_dbg.contains("repackaged_copy_source: Some(100)"),
        "R17.20-02(a) positive control: local copy of MY TOY_879t must emit repackaged_copy_source: Some(100): {pos_a_dbg}"
    );
    feed_script(
        &mut ta,
        &mut pa,
        "~110 TOY_879t\n:t=S\n:p=2\n:z=HAND\n@1 STEP=MAIN_ACTION",
    );
    let rev_a: Vec<String> = ta
        .dynamic_related_for("TOY_879t", MatchSide::Opp, Some(110))
        .expect("R17.20-02(a) positive control: revealed opp copy must link [MIS_308]")
        .cards
        .into_iter()
        .map(|c| c.card_id)
        .collect();
    assert_eq!(rev_a, vec!["MIS_308"]);

    // Subcase (b): Same-side secret copy of revealed opp TOY_879t (p=2 HAND box 100 vs non-box 99) -> opp hidden HAND copy 110.
    let run_same_side = |copy_source: i64| {
        let cards = vec![
            spell("TOY_879", 105_472, 7, None, &[]),
            spell("TOY_879t", 108_611, 2, None, &[]),
            minion("MIS_308", 108_980, 4, 4, 4, &[], &[]),
        ];
        let (mut t, mut p) = started_tracker(cards);
        feed_script(
            &mut t,
            &mut p,
            "+21 MIS_308\n:t=M\n:p=1\n:z=PLAY\n\
             +30 TOY_879\n:t=S\n:p=1\n:z=HAND\n\
             +99 MIS_308\n:t=M\n:p=2\n:z=HAND\n\
             @1 STEP=MAIN_ACTION\n@1 TURN=7\n@2 CURRENT_PLAYER=1\n\
             >PLAY 30 0\n@30 z=PLAY\n>POWER 30 0\n\
             +100 TOY_879t\n:t=S\n:p=2\n:CREATOR=30\n:DISPLAYED_CREATOR=30\n:z=DECK\n\
             +101 MIS_308\n:t=M\n:p=2\n:CREATOR=30\n:z=SETASIDE\n@101 COPIED_FROM_ENTITY_ID=21\n@21 z=REMOVEDFROMGAME\n\
             .\n@30 z=GRAVEYARD\n.\n\
             ~100 TOY_879t\n:t=S\n:p=2\n:z=HAND\n@1 STEP=MAIN_ACTION",
        );
        let copy_evs = scenario::lines(
            &mut p,
            &format!(
                "+110\n:t=S\n:p=2\n:COPIED_FROM_ENTITY_ID={copy_source}\n:z=HAND\n@1 STEP=MAIN_ACTION"
            ),
        );
        t.feed_power_events(&copy_evs, false, true);
        let copy_ctx_dbg = copy_evs
            .iter()
            .find_map(|e| match e {
                PowerEvent::Zone {
                    entity_id: 110,
                    block_ctx,
                    ..
                } => Some(format!("{block_ctx:?}")),
                _ => None,
            })
            .expect("Zone CREATED->HAND for copy 110");
        let hidden_dyn = t.dynamic_related_for("TOY_879t", MatchSide::Opp, Some(110));
        (copy_ctx_dbg, hidden_dyn, t, p)
    };

    let (sa, sda, mut sta, mut spa) = run_same_side(100);
    let (sb, sdb, _, _) = run_same_side(99);
    assert!(
        sa.contains("repackaged_copy_source: None"),
        "R17.20-02(b): hidden opp copy of revealed opp TOY_879t must emit repackaged_copy_source: None: {sa}"
    );
    assert!(
        sb.contains("repackaged_copy_source: None"),
        "R17.20-02(b): non-box copy source 99 must emit repackaged_copy_source: None: {sb}"
    );
    assert!(
        sda.is_none() && sdb.is_none(),
        "R17.20-02(b): hidden opp copy of revealed opp TOY_879t must return None for dynamic_related_for"
    );
    // Positive control (non-vacuous Debug check): publicly revealed opp copy of revealed opp TOY_879t emits repackaged_copy_source: Some(100).
    let pos_b_evs = scenario::lines(
        &mut spa,
        "+111 TOY_879t\n:t=S\n:p=2\n:COPIED_FROM_ENTITY_ID=100\n:z=HAND\n@1 STEP=MAIN_ACTION",
    );
    let pos_b_dbg = pos_b_evs
        .iter()
        .find_map(|e| match e {
            PowerEvent::Zone {
                entity_id: 111,
                block_ctx,
                ..
            } => Some(format!("{block_ctx:?}")),
            _ => None,
        })
        .expect("Zone CREATED->HAND for revealed opp copy 111");
    assert!(
        pos_b_dbg.contains("repackaged_copy_source: Some(100)"),
        "R17.20-02(b) positive control: revealed opp copy of revealed opp TOY_879t must emit repackaged_copy_source: Some(100): {pos_b_dbg}"
    );
    feed_script(
        &mut sta,
        &mut spa,
        "~110 TOY_879t\n:t=S\n:p=2\n:z=HAND\n@1 STEP=MAIN_ACTION",
    );
    let rev_b: Vec<String> = sta
        .dynamic_related_for("TOY_879t", MatchSide::Opp, Some(110))
        .expect("R17.20-02(b) positive control: revealed opp copy must link [MIS_308]")
        .cards
        .into_iter()
        .map(|c| c.card_id)
        .collect();
    assert_eq!(rev_b, vec!["MIS_308"]);
}

fn check_r17_20_03_premium_tag_masking_parity_and_positive_control() {
    let run_world = |card_id: &str, card_type: &str, revealed: bool| {
        let mut yeti = minion("CS2_182", 90, 4, 4, 5, &[], &[]);
        yeti.collectible = true;
        let (mut t, mut p) = started_tracker(vec![yeti]);
        let head = format!(
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=81 CardID={card_id}"
        );
        let ct_line = format!(
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CARDTYPE value={card_type}"
        );
        let rev_line = if revealed {
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=REVEALED value=1"
        } else {
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=REVEALED value=0"
        };
        feed_raw(
            &mut t,
            &mut p,
            &[
                &head,
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                &ct_line,
                rev_line,
                "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
                "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        let evs = feed_raw(
            &mut t,
            &mut p,
            &[
                "D 12:00:01.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=PREMIUM value=1",
                "D 12:00:01.0100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=81 tag=COST value=5",
                "D 12:00:01.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            ],
        );
        let premium = evs
            .iter()
            .find_map(|e| match e {
                PowerEvent::EntityTag {
                    entity_id: 81,
                    card_id,
                    tag,
                    value,
                    card_type,
                    zone,
                    ..
                } if tag == "PREMIUM" => {
                    Some((card_id.clone(), *value, card_type.clone(), zone.clone()))
                }
                _ => None,
            })
            .expect("PREMIUM EntityTag");
        let cost = evs
            .iter()
            .find_map(|e| match e {
                PowerEvent::EntityTag {
                    entity_id: 81,
                    card_id,
                    tag,
                    card_type,
                    ..
                } if tag == "COST" => Some((card_id.clone(), card_type.clone())),
                _ => None,
            })
            .expect("COST EntityTag");
        (premium, cost)
    };

    let (prem_a, cost_a) = run_world("CS2_182", "MINION", false);
    let (prem_b, cost_b) = run_world("", "INVALID", false);
    assert_eq!(
        prem_a,
        (String::new(), 1, None, None),
        "R17.20-03: top-level PREMIUM on unrevealed face-up opp deck card must mask card_id to empty"
    );
    assert_eq!(
        prem_a, prem_b,
        "R17.20-03: World A (CS2_182/MINION) vs World B (empty/INVALID) PREMIUM tag must match"
    );
    assert_eq!(
        cost_a, cost_b,
        "R17.20-03: World A vs World B COST tag parity check"
    );

    // Positive control: REVEALED=1 exposes card_id on PREMIUM (and card_id + card_type on COST).
    let (prem_rev, cost_rev) = run_world("CS2_182", "MINION", true);
    assert_eq!(
        prem_rev,
        ("CS2_182".into(), 1, None, None),
        "R17.20-03 positive control: REVEALED=1 opp deck PREMIUM must preserve CS2_182"
    );
    assert_eq!(
        cost_rev,
        ("CS2_182".into(), Some("MINION".into())),
        "R17.20-03 positive control: REVEALED=1 opp deck COST must preserve CS2_182 & MINION"
    );
}

/// R17.20-01..03 [P0/P2]: Final 3 surgical zero-leak closures:
/// (1) unrevealed opp `DECK -> HAND` unconditionally strips non-portal `creator_card_id`, `creator_dbf_id`,
///     and `block_ctx.creator_entity_id` across face-up/Jousted, empty-face shuffled, and ordinary deck cards
///     while preserving Kil'jaeden Portal (`GDB_145e`) and confirmed Faelin (`TSC_067`) positive controls;
/// (2) `repackaged_copy_source` suppresses linkage whenever the copy entity `id` itself is an unrevealed opp
///     entity (both cross-side copies of my `TOY_879t` and same-side copies of revealed opp `TOY_879t`),
///     preserving post-reveal `SHOW_ENTITY` linkage to `["MIS_308"]`;
/// (3) top-level `"PREMIUM"` tag masking aligns with `emit_named_entity_tag` via `hide_unrevealed_deck_tag`
///     (preserving `REVEALED=1` positive control).
#[test]
fn r17_20_01_to_03_creator_repackaged_copy_and_premium_zero_leak() {
    check_r17_20_01_unconditional_creator_strip_and_positive_controls();
    check_r17_20_02_hidden_opp_copy_of_public_repackaged_box_zero_leak();
    check_r17_20_03_premium_tag_masking_parity_and_positive_control();
}
