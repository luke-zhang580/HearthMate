//! 第二轮计数器视觉升级、前瞻核销池、33 项标准/竞技场/狂野计数器与持续物预览回归测试。

use std::path::Path;
use std::sync::OnceLock;

use hm_contract::counters::{
    CounterModes, CounterSide, CounterSideModes, CounterVis, SpecialCounterId,
};
use hm_contract::presentation::UiText;
use hm_contract::types::{CardQueryContext, EffectKind, MatchSide};
use hm_core::cards_db::CardData;
use hm_core::counters::badges::{counter_badges, BadgeInput, BadgeSettings};
use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::test_support::scenario::{lines, named_card, ranked_header};
use hm_core::test_support::MapCardsDb;
use hm_core::tracker::Tracker;

fn shared_rules() -> &'static RuleSet {
    static RULES: OnceLock<RuleSet> = OnceLock::new();
    RULES.get_or_init(|| {
        let rules = RuleSet::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules"));
        assert!(rules.rule_data_issues().is_empty());
        rules
    })
}

fn build_cards() -> Vec<CardData> {
    let mut totem = named_card(1, "CS2_050", 5001, "MINION");
    totem.races = Some(vec!["TOTEM".into()]);
    let mut outcast = named_card(1, "BT_495", 5002, "MINION");
    outcast.mechanics = Some(vec!["OUTCAST".into()]);
    outcast.card_class = Some("DEMONHUNTER".into());
    let mut frost = named_card(2, "CS2_024", 5003, "SPELL");
    frost.spell_school = Some("FROST".into());
    frost.card_class = Some("MAGE".into());
    let mut holy_pal = named_card(2, "EX1_360", 5004, "SPELL");
    holy_pal.spell_school = Some("HOLY".into());
    holy_pal.card_class = Some("PALADIN".into());
    let mut overload_card = named_card(1, "EX1_238", 5005, "SPELL");
    overload_card.mechanics = Some(vec!["OVERLOAD".into()]);
    overload_card.card_class = Some("SHAMAN".into());
    let mut battlecry = named_card(2, "EX1_066", 5006, "MINION");
    battlecry.mechanics = Some(vec!["BATTLECRY".into()]);
    let mut tendril_spell = named_card(1, "CS2_025", 5007, "SPELL");
    tendril_spell.collectible = true;
    tendril_spell.set = Some("CORE".into());
    let mut void_demon = named_card(1, "EX1_301", 5008, "MINION");
    void_demon.races = Some(vec!["DEMON".into()]);
    void_demon.collectible = true;
    void_demon.set = Some("CORE".into());
    let mut rogue_foreign = named_card(1, "CS2_029", 5009, "SPELL");
    rogue_foreign.card_class = Some("MAGE".into());

    let mut list = vec![
        totem,
        outcast,
        frost,
        holy_pal,
        overload_card,
        battlecry,
        tendril_spell,
        void_demon,
        rogue_foreign,
        named_card(2, "NEW1_032", 5010, "MINION"),
        named_card(2, "NEW1_033", 5011, "MINION"),
        named_card(2, "NEW1_034", 5012, "MINION"),
        named_card(1, "CS2_082", 5013, "WEAPON"),
        named_card(4, "JAIL_735", 5014, "SPELL"),
        named_card(3, "TTN_855", 5015, "SPELL"),
        named_card(10, "SCH_140", 5016, "MINION"),
        named_card(10, "TSC_061", 5017, "SPELL"),
        named_card(25, "TRL_300", 5018, "MINION"),
        named_card(9, "TID_077", 5019, "MINION"),
        named_card(6, "ULD_135", 5020, "MINION"),
        named_card(1, "SW_114", 5021, "SPELL"),
        named_card(2, "SW_446", 5022, "MINION"),
        named_card(8, "AV_146", 5023, "MINION"),
        named_card(5, "TTN_085", 5024, "SPELL"),
        named_card(2, "DED_002", 5025, "MINION"),
        named_card(6, "RLK_591", 5026, "MINION"),
        named_card(8, "TTN_452", 5027, "MINION"),
        named_card(4, "ETC_336", 5028, "MINION"),
        named_card(6, "BT_255", 5029, "MINION"),
        named_card(5, "TTN_502", 5030, "SPELL"),
        named_card(4, "TOY_883", 5031, "SPELL"),
        named_card(4, "EDR_489", 5032, "MINION"),
        named_card(3, "TTN_450", 5033, "MINION"),
        named_card(7, "RLK_919", 5034, "MINION"),
        named_card(4, "VAC_426", 5035, "MINION"),
        named_card(7, "JAIL_430", 5036, "MINION"),
        named_card(5, "HERO_08", 5037, "HERO"),
        named_card(5, "HERO_03", 5038, "HERO"),
    ];
    for (idx, id) in [
        "TIME_005",
        "TIME_005t1",
        "TIME_005t2",
        "TIME_005t3",
        "TIME_005t4",
        "TIME_005t5",
        "TIME_005t6",
        "TIME_005t7",
        "TIME_005t8",
        "TIME_005t9",
        "TIME_609",
        "TIME_609t1",
        "TIME_609t2",
    ]
    .into_iter()
    .enumerate()
    {
        list.push(named_card(3, id, 5100 + idx as i64, "MINION"));
    }
    list
}

fn new_tracker() -> (Tracker, PowerLogParser) {
    let mut db = MapCardsDb::from_cards(build_cards());
    db.gen_pool = true;
    db.alias_lookup = true;
    db.class_lookup = true;
    let mut tracker = Tracker::new(Box::new(db))
        .with_rules(Box::new(shared_rules().clone()))
        .with_now(Box::new(|| 1_750_000_000_000));
    let mut parser = PowerLogParser::new();
    let header = ranked_header(&mut parser);
    tracker.feed_power_events(&header, false, true);
    let boot = lines(
        &mut parser,
        "@1 STEP=MAIN_READY\n@1 TURN=4\n@2 CURRENT_PLAYER=1\n@1 STEP=MAIN_ACTION\n\
         +10 HERO_03\n:p=1\n:t=HERO\n:CLASS=ROGUE\n:HEALTH=30\n:z=PLAY\n\
         @2 HERO_ENTITY=10\n\
         +20 HERO_08\n:p=2\n:t=HERO\n:CLASS=MAGE\n:HEALTH=30\n:z=PLAY\n\
         @3 HERO_ENTITY=20",
    );
    tracker.feed_power_events(&boot, false, true);
    (tracker, parser)
}

fn all_always_modes() -> CounterModes {
    hm_contract::counters::SPECIAL_COUNTER_IDS
        .iter()
        .map(|&id| {
            (
                id,
                CounterSideModes {
                    mine: CounterVis::Always,
                    opp: CounterVis::Always,
                },
            )
        })
        .collect()
}

fn render_badges(
    tracker: &Tracker,
    modes: &CounterModes,
) -> Vec<hm_contract::badges::CounterBadgeVM> {
    let counters = tracker.counters_vm();
    let extra = tracker.extra_counters();
    let settings = BadgeSettings {
        show_counters: true,
        click_through_locked: false,
        counter_modes: modes.clone(),
    };
    counter_badges(&BadgeInput {
        counters: counters.as_ref(),
        settings: &settings,
        in_game: true,
        game_type: Some("GT_RANKED"),
        my_class: Some("ROGUE"),
        opp_class: Some("MAGE"),
        my_deck_left: Some(20),
        opp_deck_left: 20,
        my_spell_results_lost: false,
        opp_spell_results_lost: false,
        history_gap: None,
        turn: 4,
        unknown: &[],
        unreachable: &[],
        my_starship_pool: tracker.has_starship_pool(true),
        opp_starship_pool: tracker.has_starship_pool(false),
        extra: Some(&extra),
    })
}

#[test]
fn semantic_zero_and_icon_card_ids_cover_formatted_and_new_counters() {
    let (tracker, _parser) = new_tracker();
    let badges = render_badges(&tracker, &all_always_modes());

    for id in [
        SpecialCounterId::Excavate,
        SpecialCounterId::Spells,
        SpecialCounterId::Menagerie,
        SpecialCounterId::Cthun,
        SpecialCounterId::Jade,
        SpecialCounterId::Ceaseless,
        SpecialCounterId::Rafaam,
        SpecialCounterId::RecruitBuff,
        SpecialCounterId::Asteroid,
        SpecialCounterId::TwoMana,
        SpecialCounterId::WindrunnerSisters,
        SpecialCounterId::TableFlip,
    ] {
        let b = badges
            .iter()
            .find(|b| b.side == CounterSide::Mine && b.id == id)
            .unwrap_or_else(|| panic!("missing badge {id:?}"));
        assert_eq!(
            b.zero,
            Some(true),
            "{id:?} at zero must report zero=Some(true)"
        );
        assert!(
            b.icon_card_id.as_deref().is_some_and(|s| !s.is_empty()),
            "{id:?} must provide icon_card_id"
        );
    }

    assert!(!SpecialCounterId::Died.has_card_preview(true));
    assert!(SpecialCounterId::Died.has_card_preview(false));
    assert!(SpecialCounterId::ChaoticTendril.has_card_preview(true));
    assert!(SpecialCounterId::Rafaam.has_card_preview(true));
    assert!(SpecialCounterId::WindrunnerSisters.has_card_preview(true));
}

#[test]
fn rafaam_and_windrunner_checkoff_groups_split_played_and_remaining() {
    let (mut tracker, mut parser) = new_tracker();
    let evs = lines(
        &mut parser,
        "+101 TIME_005t1\n:p=1\n:t=M\n:z=HAND\n\
         +102 TIME_005t1\n:p=1\n:t=M\n:z=HAND\n\
         +103 TIME_005t2\n:p=1\n:t=M\n:z=HAND\n\
         +104 TIME_609\n:p=1\n:t=M\n:z=HAND\n\
         >PLAY 101 0\n@101 z=PLAY\n.\n\
         >PLAY 102 0\n@102 z=PLAY\n.\n\
         >PLAY 103 0\n@103 z=PLAY\n.\n\
         >PLAY 104 0\n@104 z=PLAY\n.",
    );
    tracker.feed_power_events(&evs, false, true);

    let badges = render_badges(&tracker, &all_always_modes());
    let rafaam = badges
        .iter()
        .find(|b| b.side == CounterSide::Mine && b.id == SpecialCounterId::Rafaam)
        .expect("rafaam badge");
    assert_eq!(rafaam.text, UiText::raw("2/9 (3)"));
    assert_eq!(rafaam.zero, None);

    let sisters = badges
        .iter()
        .find(|b| b.side == CounterSide::Mine && b.id == SpecialCounterId::WindrunnerSisters)
        .expect("sisters badge");
    assert_eq!(sisters.text, UiText::raw("1/3"));

    let query = CardQueryContext {
        side: MatchSide::Me,
        entity_id: None,
        match_started_at: tracker.match_started_at().unwrap(),
    };
    let rafaam_detail = tracker
        .counter_preview(SpecialCounterId::Rafaam, &query)
        .expect("rafaam preview");
    assert_eq!(rafaam_detail.outcome_groups.len(), 2);
    assert_eq!(rafaam_detail.outcome_groups[0].checked, Some(true));
    assert_eq!(rafaam_detail.outcome_groups[0].cards.len(), 2);
    assert_eq!(rafaam_detail.outcome_groups[1].checked, Some(false));
    assert_eq!(
        rafaam_detail.outcome_groups[1].label_key,
        "pop.remainingUnplayed"
    );
    assert_eq!(rafaam_detail.outcome_groups[1].cards.len(), 7);

    let sisters_detail = tracker
        .counter_preview(SpecialCounterId::WindrunnerSisters, &query)
        .expect("sisters preview");
    assert_eq!(sisters_detail.outcome_groups.len(), 2);
    assert_eq!(sisters_detail.outcome_groups[0].checked, Some(true));
    assert_eq!(sisters_detail.outcome_groups[0].cards.len(), 1);
    assert_eq!(sisters_detail.outcome_groups[1].checked, Some(false));
    assert_eq!(sisters_detail.outcome_groups[1].cards.len(), 2);
}

#[test]
fn prospective_pools_resolve_tendril_void_soul_and_companion_aura() {
    let (mut tracker, mut parser) = new_tracker();
    let evs = lines(&mut parser, "+120 EDR_489\n:p=1\n:t=M\n:z=PLAY\n");
    tracker.feed_power_events(&evs, false, true);

    let query = CardQueryContext {
        side: MatchSide::Me,
        entity_id: None,
        match_started_at: tracker.match_started_at().unwrap(),
    };
    let tendril = tracker
        .counter_preview(SpecialCounterId::ChaoticTendril, &query)
        .expect("tendril prospective pool at 0->1 mana");
    assert!(
        tendril
            .dynamic
            .as_ref()
            .is_some_and(|d| d.cards.iter().any(|c| c.card_id == "CS2_025")),
        "1-cost spell pool should contain CS2_025"
    );

    let void_soul = tracker
        .counter_preview(SpecialCounterId::VoidSoul, &query)
        .expect("void soul prospective pool at 1 mana");
    assert!(
        void_soul
            .dynamic
            .as_ref()
            .is_some_and(|d| d.cards.iter().any(|c| c.card_id == "EX1_301")),
        "1-cost demon pool should contain EX1_301"
    );

    let companions = tracker
        .counter_preview(SpecialCounterId::AnimalCompanionAura, &query)
        .expect("animal companion aura pool");
    assert_eq!(companions.dynamic.as_ref().map(|d| d.cards.len()), Some(3));
}

#[test]
fn round2_standard_and_wild_counters_track_combat_spells_and_synergies() {
    let (mut tracker, mut parser) = new_tracker();
    let evs = lines(
        &mut parser,
        "+201 BT_495\n:p=1\n:t=M\n:z=HAND\n\
         +202 CS2_050\n:p=1\n:t=M\n:z=HAND\n\
         +203 CS2_082\n:p=1\n:t=WEAPON\n:z=HAND\n\
         +204 CS2_024\n:p=1\n:t=S\n:COST=2\n:z=HAND\n\
         +205 EX1_238\n:p=1\n:t=S\n:COST=1\n:z=HAND\n\
         +206 EX1_066\n:p=1\n:t=M\n:z=HAND\n\
         +207 DED_002\n:p=1\n:t=M\n:z=HAND\n\
         +208 JAIL_735\n:p=1\n:t=S\n:COST=4\n:z=HAND\n\
         +209 CS2_029\n:p=1\n:t=S\n:CREATOR=208\n:z=SETASIDE\n\
         @209 z=HAND\n\
         >PLAY 201 0\n@201 z=PLAY\n.\n\
         >PLAY 202 0\n@202 z=PLAY\n.\n\
         >PLAY 203 0\n@203 z=PLAY\n.\n\
         >PLAY 204 20\n>POWER 204 20\nMETA_DATA - Meta=DAMAGE Data=3 InfoCount=1\nInfo[0] = 20\n@20 DAMAGE=3\n.\n@204 z=GRAVEYARD\n.\n\
         >PLAY 205 20\n>POWER 205 20\nMETA_DATA - Meta=DAMAGE Data=3 InfoCount=1\nInfo[0] = 20\n@20 DAMAGE=6\n.\n@205 z=GRAVEYARD\n.\n\
         >PLAY 206 0\n@206 z=PLAY\n.\n\
         META_DATA - Meta=DAMAGE Data=2 InfoCount=1\nInfo[0] = 10\n@10 DAMAGE=2",
    );
    tracker.feed_power_events(&evs, false, true);

    let badges = render_badges(&tracker, &all_always_modes());
    let text_of = |id: SpecialCounterId| -> String {
        let b = badges
            .iter()
            .find(|b| b.side == CounterSide::Mine && b.id == id)
            .unwrap_or_else(|| panic!("missing badge {id:?}"));
        b.text.raw.clone().unwrap_or_default()
    };

    assert_eq!(text_of(SpecialCounterId::Outcast), "1");
    assert_eq!(text_of(SpecialCounterId::TotemsSummoned), "1");
    assert_eq!(text_of(SpecialCounterId::WeaponsEquipped), "1");
    assert_eq!(text_of(SpecialCounterId::FrostSpells), "1");
    assert_eq!(text_of(SpecialCounterId::OverloadCardsPlayed), "1");
    assert_eq!(text_of(SpecialCounterId::NonClassCardsAddedToHand), "4");
    assert_eq!(text_of(SpecialCounterId::DamageToOpponentThisTurn), "6");
    assert_eq!(text_of(SpecialCounterId::SpellweaversBrilliance), "6");
    assert_eq!(text_of(SpecialCounterId::DamageTakenThisTurn), "2");
    assert_eq!(text_of(SpecialCounterId::FleshGiant), "1");
    assert_eq!(text_of(SpecialCounterId::Queensguard), "2");

    let bolner = badges
        .iter()
        .find(|b| b.side == CounterSide::Mine && b.id == SpecialCounterId::Bolner)
        .expect("bolner badge");
    assert_eq!(bolner.icon_card_id.as_deref(), Some("EX1_066"));
}

#[test]
fn effects_hud_tracks_anachronos_eliza_and_azalina() {
    let (mut tracker, mut parser) = new_tracker();
    let evs = lines(
        &mut parser,
        "+300 RLK_919\n:p=1\n:t=M\n:z=HAND\n\
         +301 CS2_050\n:p=1\n:t=M\n:z=PLAY\n\
         +302 EX1_066\n:p=2\n:t=M\n:z=PLAY\n\
         >PLAY 300 0\n@300 z=PLAY\n>POWER 300 0\n\
         +303 RLK_919e\n:p=1\n:t=ENCHANTMENT\n:CREATOR=300\n:ATTACHED=2\n:z=PLAY\n\
         @301 z=SETASIDE\n@302 z=SETASIDE\n.\n.\n\
         +310 VAC_426e\n:p=1\n:t=ENCHANTMENT\n:ATTACHED=2\n:SPAWN_TIME_COUNT=2\n:z=PLAY\n\
         +311 VAC_426e\n:p=1\n:t=ENCHANTMENT\n:ATTACHED=2\n:z=PLAY\n\
         +320 JAIL_430\n:p=1\n:t=M\n:z=PLAY\n\
         +321 JAIL_430e1\n:p=1\n:t=ENCHANTMENT\n:CREATOR=320\n:ATTACHED=2\n:z=PLAY\n\
         +322\n:p=1\n:z=DECK\n\
         ~322 CS2_024\n:p=1\n:t=S\n:CREATOR=320\n:z=DECK\n\
         @1 STEP=MAIN_ACTION",
    );
    tracker.feed_power_events(&evs, false, true);

    let fx = tracker.effects_vm().expect("effects active");
    let eliza = fx
        .mine
        .iter()
        .find(|e| e.card_id == "VAC_426")
        .expect("eliza effect");
    assert_eq!(eliza.kind, EffectKind::Permanent);
    assert_eq!(eliza.keywords, Some(vec![UiText::raw("+3")]));

    let azalina_fx = fx
        .mine
        .iter()
        .find(|e| e.card_id == "JAIL_430")
        .expect("azalina effect");
    assert_eq!(azalina_fx.kind, EffectKind::Permanent);

    let query = CardQueryContext {
        side: MatchSide::Me,
        entity_id: None,
        match_started_at: tracker.match_started_at().unwrap(),
    };
    let anach = tracker.card_related_context("RLK_919", Some(&query));
    let parts = anach
        .dynamic_parts
        .expect("anachronos two-side banished parts");
    assert_eq!(parts.len(), 2);
    assert_eq!(
        parts[0].dynamic.title_key.as_deref(),
        Some("pop.banishedFriendly")
    );
    assert_eq!(parts[0].dynamic.cards[0].card_id, "CS2_050");
    assert_eq!(
        parts[1].dynamic.title_key.as_deref(),
        Some("pop.banishedEnemy")
    );
    assert_eq!(parts[1].dynamic.cards[0].card_id, "EX1_066");

    let azalina = tracker.card_related_context("JAIL_430", Some(&query));
    let az_dyn = azalina.dynamic.expect("azalina deck snapshot");
    assert_eq!(az_dyn.cards[0].card_id, "CS2_024");
}
