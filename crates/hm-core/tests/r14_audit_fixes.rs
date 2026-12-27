//! Round 14 (R14) precision rework end-to-end regression suite:
//! - R14-D1-01: HeroPowerDamage for Reckless Apprentice (BAR_544), Sing-Along Buddy (TOY_528), triggered HP, GAME_RESET guard
//! - R14-D1-02: Bashana same-entity bounce/replay fresh batch; Anachronos MINION-only filter & mirror controller choice
//! - R14-D2-02: Explicit forward rule sets suppress_drawpool_synergy even at 0 hits; pure drawPool tutor keeps false under reverseHand; CORE_NEW1_020/NEW1_020/CORE_EX1_145/EX1_145 rules
//! - R14-D2-03: Live assemble preview KINDRED uses target carrier race rather than donor choice race
//! - R14-D3-01 (4x P0): HIDE_ENTITY HAND clears card_id; REVEALED=0 scrubs parser tags & guards local_player_id==0; PLAY->DECK clears COST; Start-of-Game conceals before entity_tags & note_setup_reveal
//! - R14-D3-02 (3x P0): ControlChange hidden DECK steal zero leak; opp Lavagorger (TID_714) cost only from armor gain; opp Kingslayers (TIME_875t1) never reveals opp's own TIME_875t
//! - R14-D3-03: Rewind 32-slot lockstep sync across repeated same-entity triggers
//! - R14-D3-04: Godfrey (JAIL_509 / JAIL_509e) opp returned hidden hand possible_cards end-to-end (1-card, 2-card, play narrowing)
//! - R14-D3-05: Late CreatorUpdate with parent card (BE_784) does not flag BE_784t2 sub-option as changed

use std::path::Path;

use hm_contract::counters::SpecialCounterId;
use hm_contract::types::{CardQueryContext, MatchSide};
use hm_core::cards_db::CardData;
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
// R14-D1-01: HeroPowerDamage for manual, Sing-Along Buddy (TOY_528), Reckless
// Apprentice (BAR_544), passive/triggered HP, and GAME_RESET guard
// -----------------------------------------------------------------------------
#[test]
fn r14_d1_01_hero_power_damage_tracks_apprentice_sing_along_and_triggers() {
    let cards = vec![
        card("HERO_08bp", 94001, "HERO_POWER"),
        minion("BAR_544", 94002, 4, 3, 5, &[], &["BATTLECRY"]),
        minion("TOY_528", 94003, 2, 1, 4, &[], &[]),
        minion("ENEMY_M", 94004, 2, 2, 5, &[], &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    feed_script(
        &mut t,
        &mut p,
        "+10 HERO_08bp\n:p=1\n:t=HERO_POWER\n:z=PLAY\n\
         +20 BAR_544\n:p=1\n:t=MINION\n:z=HAND\n\
         +30 ENEMY_M\n:p=2\n:t=MINION\n:z=PLAY\n:HEALTH=5\n\
         +31 ENEMY_M\n:p=2\n:t=MINION\n:z=PLAY\n:HEALTH=5\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=5\n@2 CURRENT_PLAYER=1",
    );

    // 1. Sing-Along Buddy (TOY_528): single PLAY(10) fires TWO POWER(10) blocks (1 dmg each),
    //    NUM_TIMES_HERO_POWER_USED_THIS_GAME only increments once -> both damages counted (= 2)!
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=PLAY Entity=10 EffectCardId= EffectIndex=0 Target=5 SubOption=-1",
            "D 12:00:01.0100000 GameState.DebugPrintPower() -     BLOCK_START BlockType=POWER Entity=10 EffectCardId= EffectIndex=0 Target=5 SubOption=-1",
            "D 12:00:01.0200000 GameState.DebugPrintPower() -         META_DATA - Meta=DAMAGE Data=1 InfoCount=1",
            "D 12:00:01.0200000 GameState.DebugPrintPower() -             Info[0] = 5",
            "D 12:00:01.0300000 GameState.DebugPrintPower() -     BLOCK_END",
            "D 12:00:01.0400000 GameState.DebugPrintPower() -     BLOCK_START BlockType=POWER Entity=10 EffectCardId= EffectIndex=0 Target=5 SubOption=-1",
            "D 12:00:01.0500000 GameState.DebugPrintPower() -         META_DATA - Meta=DAMAGE Data=1 InfoCount=1",
            "D 12:00:01.0500000 GameState.DebugPrintPower() -             Info[0] = 5",
            "D 12:00:01.0600000 GameState.DebugPrintPower() -     BLOCK_END",
            "D 12:00:01.0700000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=2 tag=NUM_TIMES_HERO_POWER_USED_THIS_GAME value=1",
            "D 12:00:01.0800000 GameState.DebugPrintPower() - BLOCK_END",
        ],
    );
    assert_eq!(t.cs.history.hero_power_damage.mine, 2);

    // 2. Reckless Apprentice (BAR_544): nested POWER(10) inside POWER(20) hits enemy hero + 2 enemy minions (3 dmg total),
    //    NO NUM_TIMES_HERO_POWER_USED_THIS_GAME bump -> all 3 dmg counted (= 5)!
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:02.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=PLAY Entity=20 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "D 12:00:02.0100000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=20 tag=ZONE value=PLAY",
            "D 12:00:02.0200000 GameState.DebugPrintPower() -     BLOCK_START BlockType=POWER Entity=20 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "D 12:00:02.0300000 GameState.DebugPrintPower() -         BLOCK_START BlockType=POWER Entity=10 EffectCardId= EffectIndex=0 Target=5 SubOption=-1",
            "D 12:00:02.0400000 GameState.DebugPrintPower() -             META_DATA - Meta=DAMAGE Data=1 InfoCount=1",
            "D 12:00:02.0400000 GameState.DebugPrintPower() -                 Info[0] = 5",
            "D 12:00:02.0500000 GameState.DebugPrintPower() -         BLOCK_END",
            "D 12:00:02.0600000 GameState.DebugPrintPower() -         BLOCK_START BlockType=POWER Entity=10 EffectCardId= EffectIndex=0 Target=30 SubOption=-1",
            "D 12:00:02.0700000 GameState.DebugPrintPower() -             META_DATA - Meta=DAMAGE Data=1 InfoCount=1",
            "D 12:00:02.0700000 GameState.DebugPrintPower() -                 Info[0] = 30",
            "D 12:00:02.0800000 GameState.DebugPrintPower() -         BLOCK_END",
            "D 12:00:02.0900000 GameState.DebugPrintPower() -         BLOCK_START BlockType=POWER Entity=10 EffectCardId= EffectIndex=0 Target=31 SubOption=-1",
            "D 12:00:02.1000000 GameState.DebugPrintPower() -             META_DATA - Meta=DAMAGE Data=1 InfoCount=1",
            "D 12:00:02.1000000 GameState.DebugPrintPower() -                 Info[0] = 31",
            "D 12:00:02.1100000 GameState.DebugPrintPower() -         BLOCK_END",
            "D 12:00:02.1200000 GameState.DebugPrintPower() -     BLOCK_END",
            "D 12:00:02.1300000 GameState.DebugPrintPower() - BLOCK_END",
        ],
    );
    assert_eq!(
        t.cs.history.hero_power_damage.mine, 5,
        "Reckless Apprentice nested HERO_POWER damage (hero + minions) must be counted immediately"
    );

    // 3. Triggered / passive HERO_POWER damage (TRIGGER block, 2 dmg) -> counted (= 7)!
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:03.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=TRIGGER Entity=10 EffectCardId= EffectIndex=0 Target=30 SubOption=-1",
            "D 12:00:03.0100000 GameState.DebugPrintPower() -     META_DATA - Meta=DAMAGE Data=2 InfoCount=1",
            "D 12:00:03.0100000 GameState.DebugPrintPower() -         Info[0] = 30",
            "D 12:00:03.0200000 GameState.DebugPrintPower() - BLOCK_END",
        ],
    );
    assert_eq!(t.cs.history.hero_power_damage.mine, 7);

    // 4. Damage inside GAME_RESET must NOT be counted (rewind to a fresh checkpoint at 7, not back to 0)!
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:03.9000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=99 CardID=RECKLESS",
            "D 12:00:03.9000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:03.9000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
            "D 12:00:03.9000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:03.9500000 GameState.DebugPrintPower() - BLOCK_START BlockType=PLAY Entity=99 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "D 12:00:03.9600000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=99 tag=ZONE value=PLAY",
            "D 12:00:03.9700000 GameState.DebugPrintPower() - BLOCK_END",
            "D 12:00:04.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=GAME_RESET Entity=99 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "D 12:00:04.0100000 GameState.DebugPrintPower() -     BLOCK_START BlockType=POWER Entity=10 EffectCardId= EffectIndex=0 Target=5 SubOption=-1",
            "D 12:00:04.0200000 GameState.DebugPrintPower() -         META_DATA - Meta=DAMAGE Data=4 InfoCount=1",
            "D 12:00:04.0200000 GameState.DebugPrintPower() -             Info[0] = 5",
            "D 12:00:04.0300000 GameState.DebugPrintPower() -     BLOCK_END",
            "D 12:00:04.0400000 GameState.DebugPrintPower() - BLOCK_END",
        ],
    );
    assert_eq!(
        t.cs.history.hero_power_damage.mine, 7,
        "HERO_POWER damage inside GAME_RESET must be ignored"
    );
}

// -----------------------------------------------------------------------------
// R14-D1-02: Bashana same-entity bounce/replay + Anachronos MINION filter & mirror
// -----------------------------------------------------------------------------
#[test]
fn r14_d1_02_bashana_same_entity_replay_and_anachronos_mirror_minion_filter() {
    let cards = vec![
        minion("MEND_046", 94010, 5, 4, 5, &[], &[]),
        minion("MEND_046t", 94011, 1, 2, 2, &[], &[]),
        spell("SP_12", 94012, 12, Some("NATURE"), &[]),
        minion("RLK_919", 94013, 7, 8, 8, &["DRAGON"], &[]),
        card("RLK_919e", 94014, "ENCHANTMENT"),
        minion("MY_MINION", 94015, 3, 3, 3, &[], &[]),
        minion("OPP_MINION", 94016, 4, 4, 4, &[], &[]),
        card("BUFF_ENCH", 94017, "ENCHANTMENT"),
    ];
    let (mut t, mut p) = started_tracker(cards);
    feed_script(
        &mut t,
        &mut p,
        "+20 MEND_046\n:p=1\n:t=MINION\n:z=HAND\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=7\n@2 CURRENT_PLAYER=1\n\
         >PLAY 20 0\n@20 z=PLAY\n+30 MEND_046t\n:p=1\n:t=MINION\n:z=HAND\n:CREATOR=20\n.\n\
         +25 SP_12\n:p=1\n:t=SPELL\n:z=HAND\n:CREATOR=30\n>PLAY 25 0\n@25 z=PLAY\n@25 z=GRAVEYARD\n.",
    );
    let slot = |t: &Tracker| {
        t.extra_counters()
            .slots
            .get(&SpecialCounterId::Bashana)
            .map(|s| (s.mine.value, s.mine.synergy))
    };
    assert_eq!(slot(&t), Some((Some(0), false)));
    // Bounce same Bashana entity 20 back to hand and replay it with a new treant 31:
    // must create a fresh batch (mana_used = 0 -> remaining = 12, synergy = true)!
    feed_script(
        &mut t,
        &mut p,
        "@20 z=HAND\n>PLAY 20 0\n@20 z=PLAY\n+31 MEND_046t\n:p=1\n:t=MINION\n:z=HAND\n:CREATOR=20\n.",
    );
    assert_eq!(
        slot(&t),
        Some((Some(12), true)),
        "bounced and replayed same entity_id Bashana must reset to a fresh 12-mana batch"
    );

    // Anachronos mirror: Opp plays RLK_919 first (banishes MY_MINION + BUFF_ENCH),
    // then Me plays RLK_919 (banishes OPP_MINION + BUFF_ENCH).
    feed_script(
        &mut t,
        &mut p,
        "+40 RLK_919\n:p=2\n:t=MINION\n:z=HAND\n\
         +41 RLK_919\n:p=1\n:t=MINION\n:z=HAND\n\
         +50 MY_MINION\n:p=1\n:t=MINION\n:z=PLAY\n\
         +51 BUFF_ENCH\n:p=1\n:t=ENCHANTMENT\n:z=PLAY\n:ATTACHED=50\n\
         +52 OPP_MINION\n:p=2\n:t=MINION\n:z=PLAY\n\
         +53 BUFF_ENCH\n:p=2\n:t=ENCHANTMENT\n:z=PLAY\n:ATTACHED=52\n\
         >PLAY 40 0\n@40 z=PLAY\n>POWER 40 0\n@50 z=SETASIDE\n@51 z=SETASIDE\n+60 RLK_919e\n:p=2\n:t=ENCHANTMENT\n:z=PLAY\n.\n.\n\
         >PLAY 41 0\n@41 z=PLAY\n>POWER 41 0\n@52 z=SETASIDE\n@53 z=SETASIDE\n+61 RLK_919e\n:p=1\n:t=ENCHANTMENT\n:z=PLAY\n.\n.",
    );
    let ms = t.match_started_at().unwrap();
    let my_ctx = t.card_related_context(
        "RLK_919",
        Some(&CardQueryContext {
            side: MatchSide::Me,
            entity_id: None,
            match_started_at: ms,
        }),
    );
    let my_ids: Vec<&str> = my_ctx
        .dynamic
        .as_ref()
        .map(|d| d.cards.iter().map(|c| c.card_id.as_str()).collect())
        .unwrap_or_default();
    assert_eq!(
        my_ids,
        vec!["OPP_MINION"],
        "Me Anachronos preview must pick Me's RLK_919e and exclude ENCHANTMENT BUFF_ENCH: {my_ids:?}"
    );
    let opp_ctx = t.card_related_context(
        "RLK_919",
        Some(&CardQueryContext {
            side: MatchSide::Opp,
            entity_id: None,
            match_started_at: ms,
        }),
    );
    let opp_ids: Vec<&str> = opp_ctx
        .dynamic
        .as_ref()
        .map(|d| d.cards.iter().map(|c| c.card_id.as_str()).collect())
        .unwrap_or_default();
    assert_eq!(
        opp_ids,
        vec!["MY_MINION"],
        "Opp Anachronos preview must pick Opp's RLK_919e and exclude ENCHANTMENT BUFF_ENCH: {opp_ids:?}"
    );
}

// -----------------------------------------------------------------------------
// R14-D2-02: Explicit forward rule sets suppress_drawpool_synergy at 0 hits;
// pure drawPool tutor keeps false under reverseHand; CORE_NEW1_020 / CORE_EX1_145
// -----------------------------------------------------------------------------
#[test]
fn r14_d2_02_suppress_drawpool_flag_and_pyro_prep_highlight_rules() {
    let r = rules();
    for id in ["CORE_NEW1_020", "NEW1_020", "CORE_EX1_145", "EX1_145"] {
        assert!(
            r.highlight_of(id).is_some(),
            "{id} must be registered in highlights.json"
        );
    }

    let cards = vec![
        minion("BE_270", 94020, 4, 3, 4, &[], &[]),
        minion("CS2_182", 94021, 4, 4, 5, &[], &[]),
        spell("BAR_551", 94022, 2, Some("FIRE"), &[]),
        minion("CORE_NEW1_020", 94023, 2, 3, 2, &[], &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    // Deck has ONLY minion CS2_182 (0 spell matches for BE_270), hand has CORE_NEW1_020 (triggers reverseHand on spells like BAR_551).
    feed_script(
        &mut t,
        &mut p,
        "+10 BE_270\n:p=1\n:t=MINION\n:z=HAND\n\
         +11 BAR_551\n:p=1\n:t=SPELL\n:z=HAND\n\
         +12 CORE_NEW1_020\n:p=1\n:t=MINION\n:z=HAND\n\
         +20 CS2_182\n:p=1\n:t=MINION\n:z=DECK\n\
         @1 STEP=MAIN_ACTION\n@1 TURN=4\n@2 CURRENT_PLAYER=1",
    );
    let ms = t.match_started_at().unwrap();
    let be270 = t.card_related_context(
        "BE_270",
        Some(&CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(10),
            match_started_at: ms,
        }),
    );
    assert!(
        be270.highlight.is_none(),
        "BE_270 with only a minion in deck has 0 spell highlight matches"
    );
    assert!(
        be270.suppress_drawpool_synergy,
        "BE_270 has explicit forward highlights.json rule so suppress_drawpool_synergy MUST be true even at 0 hits"
    );

    // BAR_551 has NO forward highlights.json rule (pure drawPool tutor), yet reverseHand lights CORE_NEW1_020!
    assert!(
        r.highlight_of("BAR_551").is_none(),
        "BAR_551 is a pure drawPool tutor with no forward highlights.json rule"
    );
    let bar551 = t.card_related_context(
        "BAR_551",
        Some(&CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(11),
            match_started_at: ms,
        }),
    );
    assert!(
        !bar551.suppress_drawpool_synergy,
        "Pure drawPool tutor without forward highlights.json rule must keep suppress_drawpool_synergy=false even when reverseHand fires"
    );
}

// -----------------------------------------------------------------------------
// R14-D2-03: Live assemble preview KINDRED uses target carrier race
// -----------------------------------------------------------------------------
#[test]
fn r14_d2_03_live_assemble_preview_kindred_uses_target_carrier_race() {
    let cards = vec![
        minion("TARGET_MURLOC", 94030, 4, 4, 4, &["MURLOC"], &[]),
        minion(
            "DINO_138",
            118_138,
            3,
            3,
            3,
            &["DEMON", "BEAST"],
            &["KINDRED"],
        ),
        minion("ALLY_MURLOC", 94031, 1, 1, 1, &["MURLOC"], &[]),
        minion("ALLY_DEMON", 94032, 1, 1, 1, &["DEMON"], &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);
    // Target entity 10 is TARGET_MURLOC (MURLOC race, first half open=1, second half own=0);
    // Discover choice entity 60 offers DINO_138 (DEMON/BEAST, KINDRED on half 1) to attach onto target 10!
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=10 CardID=TARGET_MURLOC",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CRAFTABLE_FIRST_HALF_DBID value=1",
            "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CRAFTABLE_SECOND_HALF_DBID value=94030",
            "D 12:00:00.1100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=ALLY_MURLOC",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
            "D 12:00:00.1100000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:00.1200000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=21 CardID=ALLY_DEMON",
            "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
            "D 12:00:00.1200000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:00.1500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            "D 12:00:00.1500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=4",
            "D 12:00:00.2000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=60 CardID=DINO_138",
            "D 12:00:00.2000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:00.2000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
            "D 12:00:00.2000000 GameState.DebugPrintPower() -     tag=ZONE value=SETASIDE",
            "D 12:00:00.2000000 GameState.DebugPrintPower() -     tag=CRAFTABLE_FIRST_HALF_DBID value=118138",
            "D 12:00:00.2000000 GameState.DebugPrintPower() -     tag=CRAFTABLE_SECOND_HALF_DBID value=1",
            "D 12:00:00.2100000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            "D 12:00:00.2500000 GameState.DebugPrintEntityChoices() - id=5 Player=Alice#111 TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1",
            "D 12:00:00.2500000 GameState.DebugPrintEntityChoices() -   Source=10",
            "D 12:00:00.2500000 GameState.DebugPrintEntityChoices() -   Entities[0]=60",
        ],
    );
    let ms = t.match_started_at().unwrap();
    assert!(
        t.set_live_assembly(Some(hm_core::tracker::live_assemble::LiveAssembly {
            match_started_at: ms,
            generation: t.assembly_generation(),
            choice_id: 5,
            source_entity_id: 10,
            target: hm_core::tracker::live_assemble::LiveAssembleEntity {
                entity_id: 10,
                controller: 1,
                card_id: "TARGET_MURLOC".into(),
                halves: [1, 0],
                target_id: 0,
            },
            choices: vec![hm_core::tracker::live_assemble::LiveAssembleEntity {
                entity_id: 60,
                controller: 1,
                card_id: "DINO_138".into(),
                halves: [118_138, 1],
                target_id: 10,
            }],
            selected_entity_id: Some(60),
            hovered: None,
        }))
    );
    let ctx = t.card_related_context(
        "DINO_138",
        Some(&CardQueryContext {
            side: MatchSide::Me,
            entity_id: Some(60),
            match_started_at: ms,
        }),
    );
    assert_eq!(
        ctx.assembled_carrier_id.as_deref(),
        Some("TARGET_MURLOC"),
        "live assemble preview must resolve assembled_carrier_id to state.target.card_id"
    );
    let hl: Vec<String> = ctx
        .highlight
        .map(|h| h.cards.into_iter().map(|c| c.card_id).collect())
        .unwrap_or_default();
    assert!(
        hl.contains(&"ALLY_MURLOC".to_owned()),
        "KINDRED live assemble preview must highlight target carrier's MURLOC race: {hl:?}"
    );
    assert!(
        !hl.contains(&"ALLY_DEMON".to_owned()),
        "KINDRED live assemble preview must NOT highlight donor DINO_138's native DEMON race: {hl:?}"
    );
}

// -----------------------------------------------------------------------------
// R14-D3-01 (4x P0): HIDE_ENTITY HAND clears card_id; REVEALED=0 scrubs parser
// tags & guards local_player_id==0; PLAY->DECK clears COST; Start-of-Game
// conceals before entity_tags and note_setup_reveal
// -----------------------------------------------------------------------------
#[test]
fn r14_d3_01_all_four_p0_hide_revealed_cost_and_sog_ordering() {
    let cards = vec![
        minion("REV_M", 94040, 6, 5, 5, &[], &["TAUNT"]),
        minion("JAIL_504", 94041, 5, 6, 7, &[], &["TAUNT"]),
    ];
    let (mut t, mut p) = started_tracker(cards);

    // P0-1: HIDE_ENTITY ZONE=HAND clears entity.card_id so following HAND->DECK & TEMPORARY emit empty card_id!
    let evs1 = feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=40 CardID=REV_M",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=REVEALED value=1",
            "D 12:00:01.1000000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=40 tag=ZONE value=HAND",
            "D 12:00:01.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=40 tag=3630 value=1",
            "D 12:00:01.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=40 tag=ZONE value=DECK",
        ],
    );
    assert!(
        evs1.iter().all(|e| !matches!(
            e,
            PowerEvent::Zone { entity_id: 40, from, to, card_id, .. }
                if from == "HAND" && to == "DECK" && !card_id.is_empty()
        )),
        "HAND->DECK after HIDE_ENTITY ZONE=HAND must NOT leak old card_id: {evs1:?}"
    );
    assert!(
        evs1.iter().all(|e| !matches!(
            e,
            PowerEvent::EntityTag { entity_id: 40, tag, card_id, .. }
                if tag == "TEMPORARY" && !card_id.is_empty()
        )),
        "TEMPORARY tag after HIDE_ENTITY ZONE=HAND must NOT leak old card_id: {evs1:?}"
    );

    // P0-2a: TAG_CHANGE REVEALED=0 on opp hand scrubs parser entity card_id, COST, stats, keywords!
    let evs2 = feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:02.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=41 CardID=REV_M",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=REVEALED value=1",
            "D 12:00:02.0000000 GameState.DebugPrintPower() -     tag=COST value=3",
            "D 12:00:02.1000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=41 tag=REVEALED value=0",
            "D 12:00:02.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=41 tag=ZONE value=DECK",
        ],
    );
    assert!(
        evs2.iter().all(|e| !matches!(
            e,
            PowerEvent::Zone { entity_id: 41, from, to, card_id, .. }
                if from == "HAND" && to == "DECK" && !card_id.is_empty()
        )),
        "HAND->DECK after TAG_CHANGE REVEALED=0 must NOT leak old card_id: {evs2:?}"
    );

    // P0-2b: REVEALED=0 while local_player_id == 0 must NOT conceal our own hand card!
    let mut p_unres = PowerLogParser::new();
    let mut u_evs = Vec::new();
    for line in [
        "D 12:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME",
        "D 12:00:00.0000000 GameState.DebugPrintPower() - GameEntity EntityID=1",
        "D 12:00:00.0000000 GameState.DebugPrintPower() - Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=1]",
        "D 12:00:00.0000000 GameState.DebugPrintPower() - Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=2]",
        "D 12:00:00.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=50 CardID=REV_M",
        "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
        "D 12:00:00.1000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
        "D 12:00:00.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=50 tag=REVEALED value=0",
        "D 12:00:00.3000000 GameState.DebugPrintGame() - PlayerID=1, PlayerName=Alice#111",
        "D 12:00:00.3000000 GameState.DebugPrintGame() - PlayerID=2, PlayerName=UNKNOWN HUMAN PLAYER",
        "D 12:00:00.4000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=50 tag=ZONE value=PLAY",
    ] {
        p_unres.handle_line_into(line, &mut u_evs);
    }
    assert!(
        u_evs.iter().any(|e| matches!(
            e,
            PowerEvent::Zone { entity_id: 50, to, card_id, .. } if to == "PLAY" && card_id == "REV_M"
        )),
        "TAG_CHANGE REVEALED=0 while local_player_id==0 must NOT permanently blank our own card: {u_evs:?}"
    );

    // P0-3: Minion shuffled PLAY -> DECK via HIDE_ENTITY (Psychic Scream / Typhoon) clears cached COST
    // so later opp draw DECK -> HAND does NOT leak exact display_cost!
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:03.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=42 CardID=REV_M",
            "D 12:00:03.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:03.0000000 GameState.DebugPrintPower() -     tag=CARDTYPE value=MINION",
            "D 12:00:03.0000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
            "D 12:00:03.0000000 GameState.DebugPrintPower() -     tag=COST value=6",
            "D 12:00:03.1000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=42 tag=CONTROLLER value=2",
            "D 12:00:03.2000000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=42 tag=ZONE value=DECK",
            "D 12:00:03.3000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=42 tag=ZONE value=HAND",
        ],
    );
    let slot42 = t
        .opp_vm()
        .hand
        .into_iter()
        .find(|c| c.entity_id == 42)
        .expect("42 drawn into opp hand");
    assert_eq!(slot42.card_id, None);
    assert_eq!(
        slot42.cost, None,
        "PLAY->DECK via HIDE_ENTITY must clear cached COST so opp draw leaks no cost: {slot42:?}"
    );
    assert!(
        !t.cs.entity_cost.contains_key(&42),
        "entity_cost must be cleared on PLAY->DECK via HIDE_ENTITY"
    );

    // P0-4: Start-of-Game opp hand SHOW_ENTITY with entity_tags (TAG_SCRIPT_DATA_NUM_1, COIN_CARD)
    // must conceal BEFORE forward_constructed_entity_tag and note_setup_reveal!
    let evs4 = feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:04.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=43 CardID=",
            "D 12:00:04.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:04.0000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:04.0500000 GameState.DebugPrintPower() - BLOCK_START BlockType=TRIGGER Entity=[entityName=JAIL_504 id=43 zone=HAND zonePos=1 cardId=JAIL_504 player=2] EffectCardId= EffectIndex=0 Target=0 SubOption=-1 TriggerKeyword=START_OF_GAME_KEYWORD",
            "D 12:00:04.0600000 GameState.DebugPrintPower() -     SHOW_ENTITY - Updating Entity=43 CardID=JAIL_504",
            "D 12:00:04.0600000 GameState.DebugPrintPower() -         tag=CONTROLLER value=2",
            "D 12:00:04.0600000 GameState.DebugPrintPower() -         tag=ZONE value=HAND",
            "D 12:00:04.0600000 GameState.DebugPrintPower() -         tag=TAG_SCRIPT_DATA_NUM_1 value=3",
            "D 12:00:04.0600000 GameState.DebugPrintPower() -         tag=COIN_CARD value=1",
            "D 12:00:04.0700000 GameState.DebugPrintPower() - BLOCK_END",
        ],
    );
    assert!(
        evs4.iter().all(|e| !matches!(
            e,
            PowerEvent::EntityTag { entity_id: 43, card_id, .. } if !card_id.is_empty()
        )),
        "Start-of-Game SHOW_ENTITY entity_tags must NOT emit card_id before concealment: {evs4:?}"
    );
    assert!(
        evs4.iter().all(|e| !matches!(
            e,
            PowerEvent::EntityTag { entity_id: 43, tag, .. } if tag == "TAG_SCRIPT_DATA_NUM_1" || tag == "COIN_CARD"
        )),
        "Start-of-Game SHOW_ENTITY must drop leaked entity_tags on concealed opp hand card: {evs4:?}"
    );
    assert!(
        evs4.iter().any(|e| matches!(
            e,
            PowerEvent::StartOfGameAura { controller: 2, card_id } if card_id == "JAIL_504"
        )),
        "Start-of-Game global aura must still be emitted"
    );
}

// -----------------------------------------------------------------------------
// R14-D3-02 (3x P0): ControlChange hidden DECK steal zero leak; Lavagorger
// cost only from armor gain; opp Kingslayers never reveals opp's TIME_875t
// -----------------------------------------------------------------------------
#[test]
fn r14_d3_02_control_change_deck_steal_lavagorger_armor_cost_and_opp_kingslayers() {
    let cards = vec![
        spell("MY_DECK_SECRET", 94050, 3, None, &[]),
        minion("TID_714", 94051, 4, 2, 5, &[], &["TAUNT"]),
        minion("TIME_875t", 94052, 4, 4, 4, &[], &[]),
        card("TIME_875t1", 94053, "WEAPON"),
        spell("OPP_HIDDEN_CARD", 94054, 9, None, &[]),
    ];
    let (mut t, mut p) = started_tracker(cards);

    // 1. ControlChange (1 -> 2) in DECK on a hidden_in_deck card emits empty card_id & does NOT populate deck_known.opp!
    let steal_evs = feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:01.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=20 CardID=MY_DECK_SECRET",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=1",
            "D 12:00:01.0000000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:01.1000000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=20 tag=ZONE value=DECK",
            "D 12:00:01.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=20 tag=CONTROLLER value=2",
        ],
    );
    assert!(
        steal_evs.iter().any(|e| matches!(
            e,
            PowerEvent::ControlChange { entity_id: 20, card_id, from_controller: 1, to_controller: 2, zone }
                if zone == "DECK" && card_id.is_empty()
        )),
        "ControlChange on hidden_in_deck card must emit empty card_id: {steal_evs:?}"
    );
    assert!(
        !t.cs.history.deck_known.opp.contains_key(&20),
        "hidden_in_deck card stolen via ControlChange must NOT leak into deck_known.opp"
    );

    // 2. Opp Lavagorger (TID_714) dredging hidden entity 30 (cached COST=9) with ARMOR +4:
    //    observed_cost MUST be Some(4) (from public armor gain), NEVER Some(9) from reported_cost!
    let lava_evs = feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:02.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=5 tag=ARMOR value=0",
            "D 12:00:02.0100000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=30 CardID=OPP_HIDDEN_CARD",
            "D 12:00:02.0100000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:02.0100000 GameState.DebugPrintPower() -     tag=ZONE value=HAND",
            "D 12:00:02.0100000 GameState.DebugPrintPower() -     tag=COST value=9",
            "D 12:00:02.0500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=30 tag=ZONE value=DECK",
            "D 12:00:02.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=31 CardID=TID_714",
            "D 12:00:02.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:02.1000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
            "D 12:00:02.2000000 GameState.DebugPrintPower() - BLOCK_START BlockType=POWER Entity=31 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "D 12:00:02.2100000 GameState.DebugPrintPower() -     FULL_ENTITY - Creating ID=34 CardID=",
            "D 12:00:02.2100000 GameState.DebugPrintPower() -         tag=CONTROLLER value=2",
            "D 12:00:02.2100000 GameState.DebugPrintPower() -         tag=ZONE value=SETASIDE",
            "D 12:00:02.2100000 GameState.DebugPrintPower() -         tag=COPIED_FROM_ENTITY_ID value=30",
            "D 12:00:02.2100000 GameState.DebugPrintPower() -         tag=COST value=9",
            "D 12:00:02.2150000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            "D 12:00:02.2200000 GameState.DebugPrintEntityChoices() - id=11 Player=UNKNOWN HUMAN PLAYER TaskList=1 ChoiceType=GENERAL CountMin=1 CountMax=1",
            "D 12:00:02.2200000 GameState.DebugPrintEntityChoices() -   Source=31",
            "D 12:00:02.2200000 GameState.DebugPrintEntityChoices() -   Entities[0]=34",
            "D 12:00:02.2300000 GameState.DebugPrintEntitiesChosen() - id=11 Player=UNKNOWN HUMAN PLAYER EntitiesCount=1",
            "D 12:00:02.2300000 GameState.DebugPrintEntitiesChosen() -   Entities[0]=34",
            "D 12:00:02.2400000 GameState.DebugPrintPower() -     META_DATA - Meta=HISTORY_TARGET Data=0 InfoCount=1",
            "D 12:00:02.2400000 GameState.DebugPrintPower() -         Info[0] = 30",
            "D 12:00:02.2500000 GameState.DebugPrintPower() -     SUB_SPELL_START - SpellPrefabGUID=ReuseFX_Physical_BuffImpact_Armor_Super_Midair:29b87804598da434c835e91af43d9e60 Source=31 TargetCount=1",
            "D 12:00:02.2500000 GameState.DebugPrintPower() -         Targets[0] = 5",
            "D 12:00:02.2600000 GameState.DebugPrintPower() -         TAG_CHANGE Entity=5 tag=ARMOR value=4",
            "D 12:00:02.2700000 GameState.DebugPrintPower() -     SUB_SPELL_END",
            "D 12:00:02.2800000 GameState.DebugPrintPower() - BLOCK_END",
        ],
    );
    assert!(
        lava_evs.iter().any(|e| matches!(
            e,
            PowerEvent::DeckEdge {
                entity_id: 30,
                card_id,
                observed_cost: Some(4),
                dredged: true,
                ..
            } if card_id.is_empty()
        )),
        "opp Lavagorger observed_cost must come ONLY from armor gain (4), never cached COST (9): {lava_evs:?}"
    );

    // 3. Opp swinging stolen Kingslayers (TIME_875t1, controller=2) whiffing against OUR deck
    //    must NOT reveal opponent's own hidden TIME_875t in opponent's hand!
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:03.0000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=60 CardID=TIME_875t",
            "D 12:00:03.0000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:03.0000000 GameState.DebugPrintPower() -     tag=ZONE value=DECK",
            "D 12:00:03.0500000 GameState.DebugPrintPower() - HIDE_ENTITY - Entity=60 tag=ZONE value=DECK",
            "D 12:00:03.1000000 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=61 CardID=TIME_875t1",
            "D 12:00:03.1000000 GameState.DebugPrintPower() -     tag=CONTROLLER value=2",
            "D 12:00:03.1000000 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
            "D 12:00:03.1500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            "D 12:00:03.1500000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=4",
            "D 12:00:03.2000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=60 tag=ZONE value=HAND",
            "D 12:00:03.3000000 GameState.DebugPrintPower() - BLOCK_START BlockType=TRIGGER Entity=61 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "D 12:00:03.3100000 GameState.DebugPrintPower() -     SUB_SPELL_START - SpellPrefabGUID=TIME_875t1_Kingslayers_Trigger_Super:1234 Source=61 TargetCount=0",
            "D 12:00:03.3200000 GameState.DebugPrintPower() -     SUB_SPELL_END",
            "D 12:00:03.3300000 GameState.DebugPrintPower() - BLOCK_END",
        ],
    );
    let slot60 = t
        .opp_vm()
        .hand
        .into_iter()
        .find(|c| c.entity_id == 60)
        .expect("60 in opp hand");
    assert_eq!(
        slot60.card_id, None,
        "opponent's own Kingslayers whiffing must NOT leak TIME_875t in opponent's hand: {slot60:?}"
    );
}

// -----------------------------------------------------------------------------
// R14-D3-03: Rewind 32-slot lockstep sync across repeated same-entity triggers
// -----------------------------------------------------------------------------
#[test]
fn r14_d3_03_rewind_32_slots_stay_in_lockstep_across_repeated_triggers() {
    let cards = vec![minion("REW_M", 94060, 1, 1, 1, &[], &[])];
    let (mut t, mut p) = started_tracker(cards);
    feed_script(
        &mut t,
        &mut p,
        "@1 STEP=MAIN_ACTION\n@1 TURN=5\n@2 CURRENT_PLAYER=1",
    );

    // Push 32 distinct PLAY actions (entities 100..131) -> fills all 32 slots.
    for i in 0..32 {
        let eid = 100 + i;
        feed_script(
            &mut t,
            &mut p,
            &format!("+{eid} REW_M\n:p=1\n:t=MINION\n:z=HAND\n>PLAY {eid} 0\n@{eid} z=PLAY\n."),
        );
    }
    // Now fire 10 root TRIGGER blocks on entity 100 (same turn):
    // Neither parser nor tracker may overwrite entity 100's PLAY checkpoint or evict any of the 32 slots!
    for _ in 0..10 {
        feed_script(&mut t, &mut p, ">TRIGGER 100 0\n.");
    }
    // Rewinding entity 100 MUST succeed in BOTH parser and tracker, rolling back all 32 minions!
    feed_script(&mut t, &mut p, ">GAME_RESET 100 0\n.");
    assert_eq!(
        t.cs.minions_in_play.len(),
        0,
        "Tracker and Parser 32 slots must stay strictly in lockstep across repeated same-entity triggers"
    );
}

// -----------------------------------------------------------------------------
// R14-D3-04: Godfrey (JAIL_509 / JAIL_509e) opp returned hidden hand possible_cards end-to-end
// -----------------------------------------------------------------------------
#[test]
fn r14_d3_04_godfrey_opp_returned_hand_possible_cards_end_to_end() {
    let mut burn_a = spell("BURN_A", 94070, 3, None, &[]);
    burn_a.name = "烧毁牌甲".into();
    let mut burn_b = spell("BURN_B", 94071, 4, None, &[]);
    burn_b.name = "烧毁牌乙".into();
    let cards = vec![card("JAIL_509e", 94072, "ENCHANTMENT"), burn_a, burn_b];
    let (mut t, mut p) = started_tracker(cards);

    // Real Power.log sequence:
    // 1. Opp has Godfrey's Atlas (entity 99, JAIL_509e) in PLAY.
    // 2. Burned originals 20 (BURN_A) and 21 (BURN_B) enter GRAVEYARD from DECK;
    //    Atlas creates SETASIDE copies 120 & 121 and increments TAG_SCRIPT_DATA_NUM_2 = 1 -> 2.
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
        ],
    );

    // 3. First hidden copy (120) moves SETASIDE -> HAND, Atlas count drops 2 -> 1!
    //    Slot 120 must show BOTH [BURN_A, BURN_B] (NOT only [BURN_B]!).
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:03.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=TRIGGER Entity=99 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "D 12:00:03.0100000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=120 tag=ZONE value=HAND",
            "D 12:00:03.0200000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=99 tag=TAG_SCRIPT_DATA_NUM_2 value=1",
            "D 12:00:03.0300000 GameState.DebugPrintPower() - BLOCK_END",
        ],
    );
    let possible_ids = |t: &Tracker, eid: i64| -> Vec<String> {
        t.opp_vm()
            .hand
            .into_iter()
            .find(|c| c.entity_id == eid)
            .and_then(|c| c.possible_cards)
            .unwrap_or_default()
            .into_iter()
            .map(|c| c.card_id)
            .collect()
    };
    assert_eq!(
        possible_ids(&t, 120),
        vec!["BURN_A", "BURN_B"],
        "1st returned card must show both burned candidates (not just the still-queued BURN_B)"
    );

    // 4. Second hidden copy (121) moves SETASIDE -> HAND, Atlas count drops 1 -> 0 (queue empties!).
    //    BOTH 120 and 121 must STILL show [BURN_A, BURN_B] (NOT empty)!
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:04.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=TRIGGER Entity=99 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "D 12:00:04.0100000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=121 tag=ZONE value=HAND",
            "D 12:00:04.0200000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=99 tag=TAG_SCRIPT_DATA_NUM_2 value=0",
            "D 12:00:04.0300000 GameState.DebugPrintPower() - BLOCK_END",
        ],
    );
    assert_eq!(possible_ids(&t, 120), vec!["BURN_A", "BURN_B"]);
    assert_eq!(possible_ids(&t, 121), vec!["BURN_A", "BURN_B"]);

    // 5. Opponent plays 120 revealing BURN_A: remaining hidden card 121 narrows to [BURN_B]!
    feed_raw(
        &mut t,
        &mut p,
        &[
            "D 12:00:05.0000000 GameState.DebugPrintPower() - BLOCK_START BlockType=PLAY Entity=120 EffectCardId= EffectIndex=0 Target=0 SubOption=-1",
            "D 12:00:05.0100000 GameState.DebugPrintPower() -     SHOW_ENTITY - Updating Entity=120 CardID=BURN_A",
            "D 12:00:05.0100000 GameState.DebugPrintPower() -         tag=CONTROLLER value=2",
            "D 12:00:05.0100000 GameState.DebugPrintPower() -         tag=ZONE value=PLAY",
            "D 12:00:05.0200000 GameState.DebugPrintPower() -     TAG_CHANGE Entity=120 tag=ZONE value=GRAVEYARD",
            "D 12:00:05.0300000 GameState.DebugPrintPower() - BLOCK_END",
        ],
    );
    assert_eq!(
        possible_ids(&t, 121),
        vec!["BURN_B"],
        "after opponent plays BURN_A from Atlas, remaining hidden hand card 121 must narrow to [BURN_B]"
    );
}

// -----------------------------------------------------------------------------
// R14-D3-05: Late CreatorUpdate with parent card (BE_784) must not flag
// sub-option BE_784t2 as creator_identity_changed
// -----------------------------------------------------------------------------
#[test]
fn r14_d3_05_late_creator_update_parent_does_not_flag_sub_option_changed() {
    let cards = vec![
        minion("BE_784", 94080, 9, 8, 8, &[], &["BATTLECRY"]),
        spell("BE_784t", 94081, 3, None, &[]),
        spell("BE_784t2", 94082, 3, None, &[]),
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
    // Late CreatorUpdate reporting parent card BE_784 on entity 60 must confirm (NOT invalidate) BE_784t2!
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
    assert_eq!(
        slot60.creator_card_id.as_deref(),
        Some("BE_784t2"),
        "late CreatorUpdate reporting parent BE_784 must preserve sub-option BE_784t2: {slot60:?}"
    );
    assert_ne!(
        slot60.creator_transformed,
        Some(true),
        "late parent CreatorUpdate must NOT mark sub-option BE_784t2 as creator_transformed"
    );
}
