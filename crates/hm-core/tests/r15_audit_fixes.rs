//! Round 15 (R15) final precision regression suite:
//! - R15-D1-01: Bashana `counter_preview` skips exhausted batch (`mana_used >= 12`), returns None when all exhausted;
//!   bounced treant (`PLAY -> HAND`) never clears `batch.left_play` or revives exhausted Bashana counter
//! - R15-D2-02: Assembled replaced carrier never poisons `suppress_drawpool_synergy` or `scoped_only`;
//!   mixed assembled `dynamic_parts` set `suppress_drawpool_synergy` independently per half
//! - R15-D3-01: Opp `hidden_in_deck` exit (`DECK -> HAND/SETASIDE/SECRET`) scrubs cached face/COST & sets `concealed_face=true`
//!   across all 4 paths (incl. subsequent `HAND -> SECRET`, `SETASIDE -> HAND`, `HAND -> DECK`, and genuine `SHOW_ENTITY REVEALED=1`)
//! - R15-D3-02: Godfrey (`JAIL_509 / JAIL_509e`) `godfrey_opp` special zone never leaks hidden returned card by set-difference
//! - R15-D3-03: Rewind same-turn reconnect clears `Tracker::action_checkpoints` so post-reconnect `GAME_RESET` never rolls back stale snapshot
//! - R15-D3-04: `finalize_pending_entity` DECK `emit_cached_cost` never leaks COST for `hidden_in_deck` / `concealed_face` opp deck entities
//! - R15-D3-05: Late `CreatorUpdate` confirms `BE_784t2` sub-option even when birth `FULL_ENTITY` had no `CREATOR` tag

use std::path::Path;

use hm_contract::counters::SpecialCounterId;
use hm_contract::types::{CardQueryContext, DynamicRelatedKind, MatchSide};
use hm_core::cards_db::CardData;
use hm_core::deckstring::{encode_deckstring, DeckDefinition};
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
// R15-D1-01: Bashana preview skips exhausted batch & bounced treant never revives
// -----------------------------------------------------------------------------
#[test]
fn r15_d1_01_bashana_preview_skips_exhausted_batch_and_bounced_treant_does_not_revive() {
    let mut nat_0 = spell("NAT_0", 95001, 0, Some("NATURE"), &[]);
    nat_0.collectible = true;
    let mut nat_4 = spell("NAT_4", 95002, 4, Some("NATURE"), &[]);
    nat_4.collectible = true;
    let mut nat_8 = spell("NAT_8", 95003, 8, Some("NATURE"), &[]);
    nat_8.collectible = true;
    let mut nat_12 = spell("NAT_12", 95004, 12, Some("NATURE"), &[]);
    nat_12.collectible = true;
    let cards = vec![
        minion("MEND_046", 95010, 5, 4, 5, &[], &[]),
        minion("MEND_046t", 95011, 1, 2, 2, &[], &[]),
        nat_0,
        nat_4,
        nat_8,
        nat_12,
    ];
    let (mut t, mut p) = started_tracker(cards);
    // Batch 1 (entity 20): 2 live treants (30, 31), 4 mana spent -> 8 mana remaining!
    // Batch 2 (entity 21): 2 live treants (32, 33), 12 mana spent -> exhausted (mana_used == 12), yet treant 33 still live in HAND!
    feed_script(
        &mut t,
        &mut p,
        "+20 MEND_046\n:p=1\n:t=MINION\n:z=HAND\n\
         +21 MEND_046\n:p=1\n:t=MINION\n:z=HAND\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=7\n@2 CURRENT_PLAYER=1\n\
         >PLAY 20 0\n@20 z=PLAY\n\
         +30 MEND_046t\n:p=1\n:t=MINION\n:z=HAND\n:CREATOR=20\n\
         +31 MEND_046t\n:p=1\n:t=MINION\n:z=HAND\n:CREATOR=20\n.\n\
         +40 NAT_4\n:p=1\n:t=SPELL\n:z=HAND\n:CREATOR=30\n>PLAY 40 0\n@40 z=PLAY\n@40 z=GRAVEYARD\n.\n\
         >PLAY 21 0\n@21 z=PLAY\n\
         +32 MEND_046t\n:p=1\n:t=MINION\n:z=HAND\n:CREATOR=21\n\
         +33 MEND_046t\n:p=1\n:t=MINION\n:z=HAND\n:CREATOR=21\n.\n\
         +41 NAT_12\n:p=1\n:t=SPELL\n:z=HAND\n:CREATOR=32\n>PLAY 41 0\n@41 z=PLAY\n@41 z=GRAVEYARD\n.",
    );
    let ms = t.match_started_at().unwrap();
    let q = CardQueryContext {
        side: MatchSide::Me,
        entity_id: None,
        match_started_at: ms,
    };
    let preview = t
        .counter_preview(SpecialCounterId::Bashana, &q)
        .expect("Batch 1 still has 8 mana remaining so preview must be Some");
    let pool_ids: Vec<String> = preview
        .dynamic
        .expect("Bashana dynamic pool")
        .cards
        .into_iter()
        .map(|c| c.card_id)
        .collect();
    assert!(
        pool_ids.contains(&"NAT_8".to_owned()) && pool_ids.contains(&"NAT_4".to_owned()),
        "preview must skip exhausted Batch 2 and use Batch 1's 8-mana remaining pool: {pool_ids:?}"
    );
    assert!(
        !pool_ids.contains(&"NAT_12".to_owned()),
        "12-cost spell exceeds Batch 1's remaining 8 mana: {pool_ids:?}"
    );

    // Exhaust Batch 1 too (spend 8 more mana via treant 31, and play treant 31 -> PLAY so left_play is set on batch 20)
    feed_script(
        &mut t,
        &mut p,
        "+42 NAT_8\n:p=1\n:t=SPELL\n:z=HAND\n:CREATOR=31\n>PLAY 42 0\n@42 z=PLAY\n@42 z=GRAVEYARD\n.\n\
         >PLAY 31 0\n@31 z=PLAY\n.\n\
         @20 z=GRAVEYARD\n@21 z=GRAVEYARD",
    );
    assert!(
        t.counter_preview(SpecialCounterId::Bashana, &q).is_none(),
        "when every Bashana batch has mana_used >= 12, counter_preview must return None (not a 0-cost spell pool)"
    );

    // Bounce played treant 31 from PLAY -> HAND (e.g. Sap/Vanish):
    // must NOT treat PLAY -> HAND as a freshly created Bashana treant, clear left_play, or revive exhausted counter!
    feed_script(&mut t, &mut p, "@31 z=HAND");
    let slot = t
        .extra_counters()
        .slots
        .get(&SpecialCounterId::Bashana)
        .map(|s| (s.mine.value, s.mine.synergy));
    assert_eq!(
        slot,
        Some((Some(0), false)),
        "bouncing an already-played treant PLAY->HAND must NOT revive exhausted Bashana counter"
    );
    assert!(
        t.counter_preview(SpecialCounterId::Bashana, &q).is_none(),
        "bounced treant must NOT revive Bashana counter_preview"
    );
}

// -----------------------------------------------------------------------------
// R15-D2-02: Assembled replaced carrier & mixed per-part drawpool suppression
// -----------------------------------------------------------------------------
#[test]
fn r15_d2_02_assembled_replaced_carrier_and_mixed_parts_drawpool_suppression() {
    let mut tlc450 = minion("TLC_450", 117_450, 4, 3, 5, &[], &[]);
    tlc450.card_class = Some("MAGE".into());
    let mut be270 = minion("BE_270", 120_270, 4, 3, 4, &[], &[]);
    be270.card_class = Some("MAGE".into());
    let mut bt014 = spell("BT_014", 56_514, 2, Some("FIRE"), &[]);
    bt014.card_class = Some("MAGE".into());
    let mut deck_spell = spell("DECK_SP", 95020, 3, Some("ARCANE"), &[]);
    deck_spell.card_class = Some("MAGE".into());
    let mut deck_minion = minion("DECK_MIN", 95021, 3, 3, 3, &[], &[]);
    deck_minion.card_class = Some("MAGE".into());
    let mut pyro = minion("CORE_NEW1_020", 95022, 2, 3, 2, &[], &[]);
    pyro.card_class = Some("NEUTRAL".into());

    let cards = vec![tlc450, be270, bt014, deck_spell, deck_minion, pyro];
    let (mut t, mut p) = started_tracker(cards);
    let deck_code = encode_deckstring(&DeckDefinition {
        format: 2,
        heroes: vec![637],
        cards: vec![(95020, 1), (95021, 1)],
        sideboards: Vec::new(),
    })
    .expect("encode test deck");
    t.set_active_deck(&deck_code).expect("set test deck");

    // Entity 10: Carrier TLC_450 (has scoped_only temporaryCards highlight on half 2),
    // but Half 2 is REPLACED by pure drawPool tutor BT_014 (no highlights.json rule); Half 1 is own (0).
    // Entity 11: Mixed assembled card: Half 1 = BE_270 (explicit highlightHalves=[1] + printed Drawpool),
    // Half 2 = BT_014 (pure drawPool, no highlights.json rule).
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=10 CardID=TLC_450",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CRAFTABLE_FIRST_HALF_DBID value=0",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CRAFTABLE_SECOND_HALF_DBID value=56514",
            "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=11 CardID=TLC_450",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CRAFTABLE_FIRST_HALF_DBID value=120270",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CRAFTABLE_SECOND_HALF_DBID value=56514",
            "D 12:00:00.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=12 CardID=CORE_NEW1_020",
            "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
            "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:00.1300000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=DECK_SP",
            "D 12:00:00.1300000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:00.1300000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
            "D 12:00:00.1300000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1400000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=21 CardID=DECK_MIN",
            "D 12:00:00.1400000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:00.1400000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
            "D 12:00:00.1400000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            "D 12:00:00.1500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=4",
        ],
    );

    let ms = t.match_started_at().unwrap();
    // Case A: Replaced carrier TLC_450 + pure drawPool BT_014 on half 2
    let replaced = t.card_related_context(
        "TLC_450",
        Some(&CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(10),
            match_started_at: ms,
        }),
    );
    assert!(
        !replaced.suppress_drawpool_synergy,
        "replaced carrier TLC_450's own highlight rule must NOT suppress pure drawPool donor BT_014"
    );
    if let Some(hl) = &replaced.highlight {
        assert!(
            !hl.scoped_only,
            "replaced carrier TLC_450 must NOT force scoped_only=true onto pure drawPool donor BT_014"
        );
    }
    let replaced_parts = replaced
        .dynamic_parts
        .as_deref()
        .expect("assembled entity 10 must emit dynamic_parts");
    let bt_part = replaced_parts
        .iter()
        .find(|p| p.source.card_id == "BT_014" && p.dynamic.kind == DynamicRelatedKind::Drawpool)
        .expect("BT_014 Drawpool part");
    assert!(
        !bt_part.suppress_drawpool_synergy,
        "BT_014 Drawpool part must keep suppress_drawpool_synergy=false"
    );

    // Case B: Mixed assembled card (Half 1 = BE_270 explicit highlight + Drawpool; Half 2 = BT_014 pure Drawpool)
    let mixed = t.card_related_context(
        "TLC_450",
        Some(&CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(11),
            match_started_at: ms,
        }),
    );
    let mixed_parts = mixed
        .dynamic_parts
        .as_deref()
        .expect("mixed assembled entity 11 must emit dynamic_parts");
    let part_be270 = mixed_parts
        .iter()
        .find(|p| p.source.card_id == "BE_270" && p.dynamic.kind == DynamicRelatedKind::Drawpool)
        .expect("BE_270 Drawpool part on half 1");
    let part_bt014 = mixed_parts
        .iter()
        .find(|p| p.source.card_id == "BT_014" && p.dynamic.kind == DynamicRelatedKind::Drawpool)
        .expect("BT_014 Drawpool part on half 2");
    assert!(
        part_be270.suppress_drawpool_synergy,
        "BE_270 half has explicit highlight rule -> part suppress_drawpool_synergy must be true"
    );
    assert!(
        !part_bt014.suppress_drawpool_synergy,
        "BT_014 half has pure drawPool -> part suppress_drawpool_synergy must stay false"
    );
    if let Some(hl) = &mixed.highlight {
        assert!(
            !hl.scoped_only,
            "mixed assembled card with unsuppressed BT_014 Drawpool must NOT set scoped_only=true"
        );
    }
}

// -----------------------------------------------------------------------------
// R15-D3-01: Opp hidden_in_deck exit scrubs cached face & sets concealed_face
// across all 4 transition paths
// -----------------------------------------------------------------------------
#[test]
fn r15_d3_01_hidden_in_deck_exit_scrubs_and_conceals_all_four_paths() {
    let cards = vec![
        spell("SECRET_A", 95030, 3, None, &["SECRET"]),
        spell("SECRET_B", 95031, 4, None, &[]),
        spell("SECRET_C", 95032, 5, None, &[]),
        spell("SECRET_D", 95033, 6, None, &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);

    // Helper: create an opp entity in PLAY with known CardID + COST, then HIDE_ENTITY into DECK (hidden_in_deck=true with cached face).
    let make_hidden_in_deck = |t: &mut Tracker,
                               p: &mut PowerLogParser,
                               eid: i64,
                               cid: &str,
                               cost: i64| {
        feed_raw(
            t,
            p,
            &[
                &format!("D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID={eid} CardID={cid}"),
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
                &format!("D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=COST value={cost}"),
                "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
                &format!("D 12:00:01.0500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity={eid} tag=ZONE value=DECK"),
                &format!("D 12:00:01.0600000 GameState.DebugPrintPower() - TAG_CHANGE Entity={eid} tag=ZONE value=DECK"),
            ],
        );
    };
    feed_script(
        &mut t,
        &mut p,
        "@1 STEP=MAIN_ACTION\n@1 TURN=4\n@3 CURRENT_PLAYER=1",
    );

    // Path 1: DECK -> HAND, then HAND -> SECRET -> zero card_id leak on either Zone event!
    make_hidden_in_deck(&mut t, &mut p, 51, "SECRET_A", 3);
    let ev1 = feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:02.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=51 tag=ZONE value=HAND",
            "D 12:00:02.1000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=51 tag=ZONE value=SECRET",
        ],
    );
    assert!(
        ev1.iter().all(|e| match e {
            PowerEvent::Zone {
                entity_id: 51,
                card_id,
                ..
            } => card_id.is_empty(),
            PowerEvent::EntityTag {
                entity_id: 51, tag, ..
            } => tag != "COST",
            _ => true,
        }),
        "Path 1 (DECK->HAND->SECRET) must never leak card_id or COST: {ev1:?}"
    );

    // Path 2: DECK -> SETASIDE, then SETASIDE -> HAND -> zero card_id leak on either move!
    make_hidden_in_deck(&mut t, &mut p, 52, "SECRET_B", 4);
    let ev2 = feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:03.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=52 tag=ZONE value=SETASIDE",
            "D 12:00:03.1000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=52 tag=ZONE value=HAND",
        ],
    );
    assert!(
        ev2.iter().all(|e| match e {
            PowerEvent::Zone {
                entity_id: 52,
                card_id,
                ..
            } => card_id.is_empty(),
            PowerEvent::EntityTag {
                entity_id: 52, tag, ..
            } => tag != "COST",
            _ => true,
        }),
        "Path 2 (DECK->SETASIDE->HAND) must never leak card_id or COST: {ev2:?}"
    );
    let slot52 = t
        .opp_vm()
        .hand
        .into_iter()
        .find(|c| c.entity_id == 52)
        .expect("52 in opp hand");
    assert_eq!(slot52.card_id, None, "52 in opp hand must stay hidden");

    // Path 3: DECK -> HAND, then HAND -> DECK -> zero card_id leak!
    make_hidden_in_deck(&mut t, &mut p, 53, "SECRET_C", 5);
    let ev3 = feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:04.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=53 tag=ZONE value=HAND",
            "D 12:00:04.1000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=53 tag=ZONE value=DECK",
        ],
    );
    assert!(
        ev3.iter().all(|e| match e {
            PowerEvent::Zone {
                entity_id: 53,
                card_id,
                ..
            } => card_id.is_empty(),
            PowerEvent::EntityTag {
                entity_id: 53, tag, ..
            } => tag != "COST",
            _ => true,
        }),
        "Path 3 (DECK->HAND->DECK) must never leak card_id or COST: {ev3:?}"
    );

    // Path 4: DECK -> HAND (concealed), then genuine SHOW_ENTITY CardID=SECRET_D REVEALED=1 -> properly reveals!
    make_hidden_in_deck(&mut t, &mut p, 54, "SECRET_D", 6);
    let ev4a = feed_raw(
        &mut t,
        &mut p,
        &["D 12:00:05.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=54 tag=ZONE value=HAND"],
    );
    assert!(
        ev4a.iter().all(|e| match e {
            PowerEvent::Zone {
                entity_id: 54,
                card_id,
                ..
            } => card_id.is_empty(),
            _ => true,
        }),
        "Path 4 draw must conceal card_id before reveal: {ev4a:?}"
    );
    let ev4b = feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:05.2000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=54 CardID=SECRET_D",
            "D 12:00:05.2000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:05.2000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:05.2000000 GameState.DebugPrintPower() -     tag=REVEALED value=1",
            "D 12:00:05.2000000 GameState.DebugPrintPower() -     tag=COST value=6",
            "D 12:00:05.2500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    assert!(
        ev4b.iter().any(|e| matches!(
            e,
            PowerEvent::Reveal { entity_id: 54, card_id, .. } if card_id == "SECRET_D"
        )),
        "Path 4 genuine SHOW_ENTITY REVEALED=1 must emit Reveal(SECRET_D): {ev4b:?}"
    );
    let slot54 = t
        .opp_vm()
        .hand
        .into_iter()
        .find(|c| c.entity_id == 54)
        .expect("54 in opp hand");
    assert_eq!(slot54.card_id.as_deref(), Some("SECRET_D"));
}

// -----------------------------------------------------------------------------
// R15-D3-02: Godfrey opp special zone must never leak hidden returned card by set diff
// -----------------------------------------------------------------------------
#[test]
fn r15_d3_02_godfrey_opp_zone_never_leaks_hidden_returned_card_by_set_diff() {
    let mut burn_a = spell("BURN_A", 95040, 3, None, &[]);
    burn_a.name = "烧毁甲".into();
    let mut burn_b = spell("BURN_B", 95041, 4, None, &[]);
    burn_b.name = "烧毁乙".into();
    let cards = vec![card("JAIL_509e", 95042, "ENCHANTMENT"), burn_a, burn_b];
    let (mut t, mut p) = started_tracker(cards);

    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=99 CardID=JAIL_509e",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=ENCHANTMENT",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
            "D 12:00:00.1500000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=",
            "D 12:00:00.1500000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1500000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.1600000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=21 CardID=",
            "D 12:00:00.1600000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:00.1600000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=4",
            // Burn #1 (BURN_A)
            "D 12:00:01.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=20 CardID=BURN_A",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=GRAVEYARD",
            "D 12:00:01.0500000 GameState.DebugPrintPower() - BLOCK_START BlockType=TRIGGER Entity=99 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "D 12:00:01.0600000 GameState.DebugPrintPower() -     FULL_ENTITY - Creating ID=120 CardID=",
            "D 12:00:01.0600000 GameState.DebugPrintPower() -         tag=CONTROLLER value=2",
            "D 12:00:01.0600000 GameState.DebugPrintPower() -         tag=ZONE value=SETASIDE",
            "D 12:00:01.0600000 GameState.DebugPrintPower() -         tag=CREATOR value=99",
            "D 12:00:01.0600000 GameState.DebugPrintPower() -         tag=COPIED_FROM_ENTITY_ID value=20",
            "D 12:00:01.0700000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=99 tag=TAG_SCRIPT_DATA_NUM_2 value=1",
            "D 12:00:01.0800000 GameState.DebugPrintPower() - BLOCK_END",
            // Burn #2 (BURN_B)
            "D 12:00:02.0000000 GameState.DebugPrintPower() - SHOW_ENTITY - Updating Entity=21 CardID=BURN_B",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=ZONE value=GRAVEYARD",
            "D 12:00:02.0500000 GameState.DebugPrintPower() - BLOCK_START BlockType=TRIGGER Entity=99 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "D 12:00:02.0600000 GameState.DebugPrintPower() -     FULL_ENTITY - Creating ID=121 CardID=",
            "D 12:00:02.0600000 GameState.DebugPrintPower() -         tag=CONTROLLER value=2",
            "D 12:00:02.0600000 GameState.DebugPrintPower() -         tag=ZONE value=SETASIDE",
            "D 12:00:02.0600000 GameState.DebugPrintPower() -         tag=CREATOR value=99",
            "D 12:00:02.0600000 GameState.DebugPrintPower() -         tag=COPIED_FROM_ENTITY_ID value=21",
            "D 12:00:02.0700000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=99 tag=TAG_SCRIPT_DATA_NUM_2 value=2",
            "D 12:00:02.0800000 GameState.DebugPrintPower() - BLOCK_END",
            // Return #1 (120 = BURN_A) hidden to opp HAND -> Atlas queue shrinks to [BURN_B]
            "D 12:00:03.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=TRIGGER Entity=99 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "D 12:00:03.0100000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=120 tag=ZONE value=HAND",
            "D 12:00:03.0200000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=99 tag=TAG_SCRIPT_DATA_NUM_2 value=1",
            "D 12:00:03.0300000 GameState.DebugPrintPower() - BLOCK_END",
        ],
    );

    let opp_godfrey_ids = |t: &Tracker| -> Vec<String> {
        let mut ids: Vec<String> = t
            .effects_vm()
            .and_then(|z| z.godfrey_opp)
            .map(|g| g.cards.into_iter().map(|c| c.card_id).collect())
            .unwrap_or_default();
        ids.sort();
        ids
    };
    assert_eq!(
        opp_godfrey_ids(&t),
        vec!["BURN_A", "BURN_B"],
        "godfrey_opp MUST keep both BURN_A and BURN_B while 120 is hidden in opp hand (no set-difference leak!)"
    );

    // Only after opponent publicly plays 120 revealing BURN_A may godfrey_opp narrow to [BURN_B]!
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:04.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=PLAY Entity=120 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "D 12:00:04.0100000 GameState.DebugPrintPower() -     SHOW_ENTITY - Updating Entity=120 CardID=BURN_A",
            "D 12:00:04.0100000 GameState.DebugPrintPower() -         tag=CONTROLLER value=2",
            "D 12:00:04.0100000 GameState.DebugPrintPower() -         tag=ZONE value=PLAY",
            "D 12:00:04.0200000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=120 tag=ZONE value=GRAVEYARD",
            "D 12:00:04.0300000 GameState.DebugPrintPower() - BLOCK_END",
        ],
    );
    assert_eq!(
        opp_godfrey_ids(&t),
        vec!["BURN_B"],
        "after opponent publicly plays BURN_A, godfrey_opp narrows to [BURN_B]"
    );
}

// -----------------------------------------------------------------------------
// R15-D3-03: Rewind same-turn reconnect clears Tracker::action_checkpoints
// -----------------------------------------------------------------------------
#[test]
fn r15_d3_03_rewind_same_turn_reconnect_clears_action_checkpoints() {
    let cards = vec![minion("REW_A", 95050, 1, 1, 1, &[], &[])];
    let (mut t, mut p) = started_tracker(cards);
    feed_script(
        &mut t,
        &mut p,
        "@1 STEP=MAIN_ACTION\n@1 TURN=5\n@2 CURRENT_PLAYER=1\n\
         +20 REW_A\n:p=1\n:t=MINION\n:z=HAND\n\
         >PLAY 20 0\n@20 z=PLAY\n.",
    );
    assert_eq!(t.cs.minions_in_play.len(), 1);

    // Same-game reconnect on the SAME turn: parser clears action_checkpoints on CREATE_GAME,
    // and Tracker::on_game_start(reconnect=Some(true)) must ALSO clear action_checkpoints!
    t.feed_power_events(
        &[PowerEvent::GameStart {
            synthesized: None,
            reconnect: Some(true),
            log_time: Some("12:05:00".into()),
        }],
        false,
        true,
    );
    // Post-reconnect full snapshot (fresh parser state matching CREATE_GAME) replays entity 20 + adds minion 21 on turn 5.
    let mut p2 = PowerLogParser::new();
    let _ = ranked_header(&mut p2);
    feed_script(
        &mut t,
        &mut p2,
        "+20 REW_A\n:p=1\n:t=MINION\n:z=PLAY\n\
         +21 REW_A\n:p=1\n:t=MINION\n:z=PLAY\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=5",
    );
    assert_eq!(t.cs.minions_in_play.len(), 2);

    // If a GAME_RESET referencing pre-reconnect entity 20 arrives, Tracker must NOT rewind to stale pre-reconnect snapshot!
    feed_script(&mut t, &mut p2, ">GAME_RESET 20 0\n.");
    assert_eq!(
        t.cs.minions_in_play.len(),
        2,
        "stale pre-reconnect action_checkpoint for entity 20 must have been cleared on reconnect"
    );
}

// -----------------------------------------------------------------------------
// R15-D3-04: finalize_pending_entity DECK emit_cached_cost guards hidden opp deck
// -----------------------------------------------------------------------------
#[test]
fn r15_d3_04_finalize_pending_entity_deck_hidden_cost_never_leaks() {
    let cards = vec![spell("HID_SPELL", 95060, 9, None, &[])];
    let (mut t, mut p) = started_tracker(cards);
    feed_script(
        &mut t,
        &mut p,
        "@1 STEP=MAIN_ACTION\n@1 TURN=4\n@3 CURRENT_PLAYER=1",
    );

    // Put opp entity 70 in PLAY with CardID=HID_SPELL, then HIDE_ENTITY into DECK (hidden_in_deck=true).
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=70 CardID=HID_SPELL",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=SPELL",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
            "D 12:00:01.0500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=70 tag=ZONE value=DECK",
            "D 12:00:01.0600000 GameState.DebugPrintPower() - TAG_CHANGE Entity=70 tag=ZONE value=DECK",
        ],
    );

    // Pending entity update (CHANGE_ENTITY with empty CardID, ZONE=DECK, COST=9) finalized by next line:
    // finalize_pending_entity MUST NOT emit cached COST=9 for a hidden_in_deck entity!
    let evs = feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:02.0000000 GameState.DebugPrintPower() - CHANGE_ENTITY - Updating Entity=70 CardID=",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=COST value=9",
            "D 12:00:02.0500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
        ],
    );
    assert!(
        !evs.iter().any(|e| matches!(
            e,
            PowerEvent::EntityTag { entity_id: 70, tag, .. } if tag == "COST"
        )),
        "finalize_pending_entity must NOT emit cached COST for hidden_in_deck/concealed_face DECK entity: {evs:?}"
    );
}

// -----------------------------------------------------------------------------
// R15-D3-05: Late CreatorUpdate confirms BE_784t2 even without birth CREATOR tag
// -----------------------------------------------------------------------------
#[test]
fn r15_d3_05_late_creator_update_confirms_be784t2_without_birth_creator() {
    let mut big_8 = minion("BIG_8", 95073, 8, 8, 8, &[], &[]);
    big_8.collectible = true;
    big_8.card_class = Some("NEUTRAL".into());
    let cards = vec![
        minion("BE_784", 95070, 9, 8, 8, &[], &["BATTLECRY"]),
        spell("BE_784t", 95071, 3, None, &[]),
        spell("BE_784t2", 95072, 3, None, &[]),
        big_8,
    ];
    let (mut t, mut p) = started_tracker(cards);
    t.cs.meta.format_type = Some("FT_STANDARD".into());
    feed_script(
        &mut t,
        &mut p,
        "+20 BE_784\n:p=2\n:t=MINION\n:z=HAND\n\
         +21 BE_784t\n:p=2\n:t=SPELL\n:z=SETASIDE\n:PARENT_CARD=20\n\
         +22 BE_784t2\n:p=2\n:t=SPELL\n:z=SETASIDE\n:PARENT_CARD=20\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=4\n@3 CURRENT_PLAYER=1",
    );
    // Birth FULL_ENTITY has NO CREATOR and NO DISPLAYED_CREATOR tag — only block actor (entity 20, SubOption=1 -> BE_784t2)!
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
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     BLOCK_END",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=20 tag=ZONE value=GRAVEYARD",
            "D 12:00:01.0000000 GameState.DebugPrintPower() - BLOCK_END",
        ],
    );
    let ms = t.match_started_at().unwrap();

    // Late CreatorUpdate resolving parent BE_784 (entity 20) must confirm BE_784t2 (confirmed_by_creator=true),
    // preserving BE_784t2's 8+ cost minion pool without flagging creator_transformed!
    t.feed_power_events(
        &[PowerEvent::CreatorUpdate {
            entity_id: 60,
            controller: 2,
            zone: "HAND".into(),
            creator_entity_id: Some(20),
            creator_card_id: Some("BE_784".into()),
            creator_dbf_id: None,
        }],
        false,
        true,
    );
    let slot60 = t
        .opp_vm()
        .hand
        .into_iter()
        .find(|c| c.entity_id == 60)
        .expect("60 in opp hand");
    assert_eq!(slot60.creator_card_id.as_deref(), Some("BE_784t2"));
    assert_ne!(slot60.creator_transformed, Some(true));
    let pool_ids: Vec<String> = t
        .card_related_context(
            "BE_784t2",
            Some(&CardQueryContext {
                side: MatchSide::Opp,
                entity_id: Some(60),
                match_started_at: ms,
            }),
        )
        .dynamic
        .map(|d| d.cards.into_iter().map(|c| c.card_id).collect())
        .unwrap_or_default();
    assert!(
        pool_ids.contains(&"BIG_8".to_owned()),
        "BE_784t2 must keep its opp-hand creator pool after late parent CreatorUpdate: {pool_ids:?}"
    );
}
