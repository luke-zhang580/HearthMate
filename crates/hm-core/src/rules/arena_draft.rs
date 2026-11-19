//! Card compatibility during an Arena draft, using printed card facts and deck rules.

use std::collections::HashSet;

use hm_contract::arena_draft::ArenaDraftCondition;

use crate::card_id::{strip_set_prefix, CHATTY_MACAW};
use crate::cards_db::{CardData, CardPoolFormat, CardsDb};

use super::gen_pool::{
    card_matches_gen_pool, discover_source_class_on_empty_pool, gen_pool_card_of,
    gen_pool_needs_klass, GenPoolCostState, GenPoolSource,
};
use super::highlights::{enemy_target_spell, enemy_target_quickdraw, draws_outcast_card, generates_outcast_card, gives_friendly_coin, highlight_filter_matches, supplies_friendly_treant, HighlightZone};
use super::pools::{card_matches_draw_pool, deck_list_supports, draw_pool_card_of, DrawPoolFilter};
use super::RuleSet;

/// Whether one card supports the other when both are drafted. This uses eligibility,
/// independent of the order they will be drawn or played during the match.
#[must_use]
pub fn arena_draft_cards_link(
    cards: &dyn CardsDb,
    rules: Option<&RuleSet>,
    left: &str,
    right: &str,
) -> bool {
    let pair = (strip_set_prefix(left), strip_set_prefix(right));
    matches!(pair, ("TOY_644", "TIME_022") | ("TIME_022", "TOY_644"))
        || supports(cards, rules, left, right)
        || supports(cards, rules, right, left)
}

/// A spell can be the lowest-cost spell in hand on a non-Quickdraw turn.
/// Drafting a second copy can also give the first copy something to discard.
#[must_use]
pub fn arena_draft_discard_link(cards: &dyn CardsDb, left: &str, right: &str) -> bool {
    let target = match (strip_set_prefix(left), strip_set_prefix(right)) {
        ("WW_436", _) => right,
        (_, "WW_436") => left,
        _ => return false,
    };
    cards.get_by_alias(target)
        .is_some_and(|card| card.card_type.as_deref() == Some("SPELL"))
}

/// These cards can affect one another during play, subject to the stated condition.
#[must_use]
pub fn arena_draft_condition(
    cards: &dyn CardsDb,
    left: &str,
    right: &str,
) -> Option<ArenaDraftCondition> {
    const ATTACK_TRIGGER_WEAPONS: &[&str] = &["BE_349", "BE_552", "BE_771"];
    let (left_id, right_id) = (strip_set_prefix(left), strip_set_prefix(right));
    for (source, partner) in [(left_id, right), (right_id, left)] {
        if uses_outcast_in_hand(source) && generates_outcast_card(partner)
            && cards.get_by_alias(partner).is_some_and(|card| !card.has_mechanic("OUTCAST"))
        {
            return Some(ArenaDraftCondition::GenerateOutcast);
        }
        if source != strip_set_prefix(partner) && gives_friendly_coin(partner) {
            match source {
                "WW_415" => return Some(ArenaDraftCondition::ObtainCoin),
                "JAIL_503" => return Some(ArenaDraftCondition::HoldCoin),
                "JAIL_504" => return Some(ArenaDraftCondition::UpgradeCoin),
                _ => {}
            }
        }
    }
    if let (CHATTY_MACAW, other) | (other, CHATTY_MACAW) = (left_id, right_id) {
        return macaw_quickdraw_condition(other);
    }
    let other = if ATTACK_TRIGGER_WEAPONS.contains(&left_id) {
        Some(right)
    } else if ATTACK_TRIGGER_WEAPONS.contains(&right_id) {
        Some(left)
    } else {
        None
    };
    if let Some(card) = other.and_then(|id| cards.get_by_alias(id)) {
        return match card.card_type.as_deref() {
            Some("WEAPON") => Some(ArenaDraftCondition::WeaponSlot),
            Some("MINION") if matches!(
                strip_set_prefix(&card.id),
                "BE_855" | "END_006" | "VAC_927" | "VAC_930" | "WW_407" | "WW_419" | "YOG_521"
            ) => Some(ArenaDraftCondition::HeroAttackBonus),
            _ => None,
        };
    }
    let receiver = match (left_id, right_id) {
        ("VAC_522", id) | (id, "VAC_522") => id,
        _ => return None,
    };
    // Tide Pools discovers a spell to hand. These cards benefit if the player casts it.
    matches!(
        receiver,
        "DEEP_004" | "EX1_559" | "TIME_013" | "TTN_800" | "VAC_304"
            | "YOG_411" | "YOG_518" | "YOG_521" | "YOG_528"
    )
    .then_some(ArenaDraftCondition::DiscoverThenCast)
}

/// Generation relationships depend on the season, class and drafted deck.
/// Compute their candidate pools once when the choices or deck change.
#[derive(Debug, Default)]
pub struct ArenaDraftGeneration<'a> {
    pirate_names: HashSet<String>,
    spell_suppliers: HashSet<&'a str>,
    deck_has_outcast: bool,
    treant_payoffs: HashSet<&'a str>,
}

impl<'a> ArenaDraftGeneration<'a> {
    pub fn new(
        cards: &dyn CardsDb,
        rules: Option<&RuleSet>,
        klass: Option<&str>,
        deck: &[&'a str],
        options: &[&'a str],
    ) -> Self {
        let Some(rules) = rules else { return Self::default() };
        let available = || deck.iter().chain(options).copied();
        let season_known = cards.arena_set_legality_at_build("CORE", None) == Some(true);
        let mut result = Self {
            deck_has_outcast: deck.iter().any(|id| cards.get_by_alias(id).is_some_and(|c| c.has_mechanic("OUTCAST"))),
            ..Self::default()
        };
        result.treant_payoffs = available().filter(|id| rules.highlight_of(id).is_some_and(|rule|
            rule.filters().any(|filter| filter.mechanic.as_deref() == Some("SUPPLIES_FRIENDLY_TREANT"))
        )).collect();
        if season_known && available().any(|id| strip_set_prefix(id) == "DRG_024") {
            if let Some(filter) = rules.gen_pool_of("DRG_024") {
                result.pirate_names = cards.collectible_pool(filter, CardPoolFormat::Arena, None)
                    .into_iter().map(|card| card.name).collect();
            }
        }
        if available().any(|id| strip_set_prefix(id) == CHATTY_MACAW) {
            let deck_has_target = deck.iter().filter_map(|id| cards.get_by_alias(id))
                .any(potential_enemy_target_spell);
            let sources: HashSet<_> = available().collect();
            result.spell_suppliers = sources.into_iter().filter(|id| {
                supplies_enemy_target_spell(cards, rules, klass, season_known, deck_has_target, id)
            }).collect();
        }
        result
    }

    #[must_use]
    pub fn condition(&self, cards: &dyn CardsDb, left: &str, right: &str) -> Option<ArenaDraftCondition> {
        for (payoff, partner) in [(left, right), (right, left)] {
            if self.treant_payoffs.contains(payoff) && supplies_friendly_treant(partner) {
                return Some(ArenaDraftCondition::ProvideTreant);
            }
        }
        if self.deck_has_outcast
            && ((uses_outcast_in_hand(strip_set_prefix(left)) && draws_outcast_card(right))
                || (uses_outcast_in_hand(strip_set_prefix(right)) && draws_outcast_card(left)))
        {
            return Some(ArenaDraftCondition::DrawOutcast);
        }
        let other = match (strip_set_prefix(left), strip_set_prefix(right)) {
            (CHATTY_MACAW, _) if self.spell_suppliers.contains(right) => {
                return Some(ArenaDraftCondition::ObtainEnemyTargetSpell);
            }
            (_, CHATTY_MACAW) if self.spell_suppliers.contains(left) => {
                return Some(ArenaDraftCondition::ObtainEnemyTargetSpell);
            }
            ("DRG_024", _) => right,
            (_, "DRG_024") => left,
            _ => return None,
        };
        let pirate = cards.get_by_alias(other)?;
        (pirate.collectible && pirate.card_type.as_deref() == Some("MINION")
            && pirate.has_race("PIRATE") && self.pirate_names.contains(&pirate.name))
            .then_some(ArenaDraftCondition::RandomPirate)
    }
}

fn supplies_enemy_target_spell(
    cards: &dyn CardsDb,
    rules: &RuleSet,
    klass: Option<&str>,
    season_known: bool,
    deck_has_target: bool,
    source: &str,
) -> bool {
    let id = strip_set_prefix(source);
    // These effects can put the pool result into the drafter's hand. A spell
    // cast by the effect itself (or put into the opponent's deck) cannot be
    // played by the drafter to set up Chatty Macaw. Check the actual season
    // pool below, including for reprints and mixed spell/minion pools.
    if !matches!(id,
        "AT_007" | "AT_061" | "AT_127" | "BAR_022" | "BAR_065" | "BAR_541" | "BE_150" | "BE_220"
            | "BE_264" | "BE_555" | "BE_870" | "BE_997" | "BOT_419" | "BT_006" | "BT_115" | "BT_252"
            | "BT_254" | "CATA_009" | "CATA_484" | "CFM_313" | "CFM_321" | "CFM_649" | "CFM_781"
            | "CFM_852" | "CORE_EDR_001" | "DAL_355" | "DAL_587" | "DAL_608" | "DAL_609" | "DMF_187"
            | "DRG_075" | "DRG_231" | "EDR_270" | "EDR_273" | "EDR_517" | "EDR_530" | "EDR_848"
            | "END_029" | "END_036" | "ETC_077" | "ETC_088" | "ETC_206" | "ETC_394" | "ETC_540"
            | "EX1_180" | "EX1_559" | "FIR_927" | "GDB_133" | "GDB_136" | "GDB_227" | "GDB_301"
            | "GDB_862" | "GDB_874" | "GIL_531" | "GIL_819" | "GVG_123" | "JAIL_125" | "JAIL_201"
            | "JAIL_201b" | "JAIL_328" | "JAIL_706" | "JAIL_806" | "JAIL_861" | "JAIL_875" | "KAR_009"
            | "KAR_057" | "LOE_003" | "LOE_023" | "LOE_115" | "NX2_025" | "NX2_044" | "OG_090"
            | "ONY_019" | "ONY_022" | "REV_000" | "REV_313" | "REV_947" | "RLK_025" | "RLK_066"
            | "RLK_116" | "RLK_210" | "RLK_215" | "RLK_546" | "RLK_590" | "RLK_834" | "RLK_914"
            | "SCH_160" | "SCH_230" | "SCH_245" | "SCH_333" | "SCH_350" | "SCH_507" | "TID_707"
            | "TID_931" | "TIME_002" | "TIME_018" | "TIME_612" | "TIME_857" | "TIME_EVENT_999"
            | "TLC_334" | "TLC_435" | "TLC_467" | "TOY_006" | "TOY_514" | "TRL_317" | "TSC_643"
            | "TTN_039" | "TTN_039t" | "TTN_076" | "TTN_076t" | "TTN_317" | "TTN_476" | "TTN_735"
            | "TTN_845" | "TTN_925" | "TTN_955" | "TTN_955A" | "ULD_136" | "ULD_209" | "UNG_835"
            | "UNG_846" | "UNG_941" | "VAC_308" | "VAC_329" | "VAC_335" | "VAC_522" | "WON_023"
            | "WON_033" | "WON_037" | "WON_045" | "WON_096" | "WON_130" | "WON_331" | "WON_332"
            | "WON_344" | "WW_080" | "WW_379" | "WW_384" | "WW_411" | "YOG_507" | "YOG_520" | "YOG_524"
            | "YOP_001" | "YOP_018"
    ) {
        return false;
    }
    let Some(filter) = rules.gen_pool_of(source) else { return false };
    let root = filter.branches.is_none();
    let filter = match &filter.branches {
        Some(branches) => {
            let Some(branch) = branches.iter().find(|branch| branch.filter.card_type.as_deref() == Some("SPELL")) else {
                return false;
            };
            &branch.filter
        }
        None => filter,
    };
    if gen_pool_needs_klass(filter) && klass.is_none() && filter.source != Some(GenPoolSource::Deck) {
        return false;
    }
    let mut draft_filter = filter.without_source();
    if filter.cost_state == Some(GenPoolCostState::SourceAttack) {
        let Some(attack) = cards.get_by_alias(source).and_then(|card| card.attack) else {
            return false;
        };
        draft_filter.cost = Some(attack);
        draft_filter.cost_state = None;
    }
    if filter.source == Some(GenPoolSource::Deck) {
        return deck_has_target;
    }
    if let Some(ids) = &filter.ids {
        return ids.iter().filter_map(|id| cards.get_by_alias(id)).any(|card| {
            potential_enemy_target_spell(card)
                && card_matches_gen_pool(&gen_pool_card_of(card), filter, klass)
        });
    }
    let past = filter.source == Some(GenPoolSource::Past);
    if !past && (!season_known || !matches!(filter.source, None | Some(GenPoolSource::Collectible))) {
        return false;
    }
    let get_pool = |klass| {
        if past {
            cards.past_pool(&draft_filter, klass).unwrap_or_default()
        } else {
            cards.collectible_pool(&draft_filter, CardPoolFormat::Arena, klass)
        }
    };
    let mut candidates = get_pool(klass);
    if root {
        if let Some(fallback) = discover_source_class_on_empty_pool(
            cards, source, filter, klass, &candidates,
        ) {
            if past || cards.collectible_pool_unknown(&draft_filter, CardPoolFormat::Arena, klass) == 0 {
                candidates = get_pool(Some(fallback));
            }
        }
    }
    candidates.iter().any(|card| {
        potential_enemy_target_spell(card)
            && (filter.exclude_self == Some(false) || strip_set_prefix(&card.id) != id)
            && (filter.uncast_spell_school != Some(true)
                || card.spell_school.as_deref().is_some_and(|school| school != "NONE"))
    })
}

fn macaw_quickdraw_condition(card_id: &str) -> Option<ArenaDraftCondition> {
    enemy_target_quickdraw(card_id).map(|needs_quickdraw| if needs_quickdraw {
        ArenaDraftCondition::TargetEnemyWithQuickdraw
    } else {
        ArenaDraftCondition::TargetEnemyWithoutQuickdraw
    })
}

fn potential_enemy_target_spell(card: &CardData) -> bool {
    enemy_target_spell(card) || macaw_quickdraw_condition(strip_set_prefix(&card.id)).is_some()
}

fn uses_outcast_in_hand(source: &str) -> bool {
    matches!(source, "RLK_210" | "DMF_217" | "DMF_222")
}

fn supports(cards: &dyn CardsDb, rules: Option<&RuleSet>, source: &str, target: &str) -> bool {
    let draw = rules.and_then(|rules| rules.draw_pool_of(source));
    if strip_set_prefix(source) == "TIME_617"
        && rules.is_some_and(|rules| rules.draw_pool_of(target).is_some())
    {
        return true;
    }
    let Some(card) = cards.get_by_alias(target) else {
        return false;
    };
    draft_effect(strip_set_prefix(source), card)
        || draw.is_some_and(|filter| draw_target(source, card, filter))
        || rules
            .and_then(|rules| rules.highlight_of(source))
            .is_some_and(|rule| {
                let source_id = strip_set_prefix(source);
                if rule.filters().any(|filter| filter.mechanic.as_deref() == Some("SUPPLIES_FRIENDLY_TREANT")) {
                    // A drafted Treant can be played directly; its suppliers have conditional marks.
                    return cards.highlight_tags(&card.id).is_some_and(|tags| tags.iter().any(|tag| tag == "IS_TREANT"));
                }
                let draft_uses_primary = uses_outcast_in_hand(source_id)
                    || matches!(source_id, "WW_415" | "JAIL_503" | "JAIL_504");
                (rule.context.is_none() || draft_uses_primary)
                    && [HighlightZone::Deck, HighlightZone::Hand]
                        .into_iter()
                        .any(|zone| {
                            rule.scans(zone)
                                && rule.filters_in(zone).any(|(filter, secondary)| {
                                    (!draft_uses_primary || !secondary) && highlight_filter_matches(cards, card, filter) == Some(true)
                                })
                        })
            })
}

fn draw_target(source: &str, target: &CardData, filter: &DrawPoolFilter) -> bool {
    if !deck_list_supports(filter)
        || filter.exclude_self == Some(true)
            && strip_set_prefix(&target.id) == strip_set_prefix(source)
    {
        return false;
    }
    // Unqualified draw does not prefer any one of the drafted cards.
    let criteria = DrawPoolFilter {
        exclude_self: None,
        ..filter.clone()
    };
    criteria != DrawPoolFilter::default()
        && card_matches_draw_pool(&draw_pool_card_of(target), &criteria)
}

/// Printed effects shared by the selected Arena cards. The in-game highlight may depend
/// on earlier plays, but during drafting the question is which cards can supply the effect.
fn draft_effect(source: &str, target: &CardData) -> bool {
    let minion = target.card_type.as_deref() == Some("MINION");
    let spell = target.card_type.as_deref() == Some("SPELL");
    let school = target.spell_school.as_deref();
    match source {
        // Hand cost reduction, next-spell effects, or finding a spell from the deck.
        "DEEP_004" | "EX1_559" | "TIME_013" | "TTN_735" | "TTN_800" | "TTN_955" | "VAC_304"
        | "VAC_443" | "VAC_522" | "WW_383" | "WW_384" | "YOG_411" | "YOG_518" | "YOG_521"
        | "YOG_528" => spell,
        "WW_027" => minion && target.races.as_ref().is_some_and(|races| !races.is_empty()),
        "VAC_449" => spell && school.is_some_and(|school| school != "NONE" && !school.is_empty()),
        CHATTY_MACAW => enemy_target_spell(target),
        "BE_017" | "BE_541" | "BE_852" => minion && target.has_mechanic("DEATHRATTLE"),
        "BE_012" | "BE_221" | "BE_222" | "BE_993" => spell && school == Some("SHADOW"),
        "BAR_878" | "BE_143" | "BE_146" => spell && school == Some("HOLY"),
        "TTN_801" => spell && school == Some("NATURE"),
        "WW_091" => spell && school == Some("FEL"),
        "CATA_EVENT_002" => spell && school == Some("FIRE"),
        "TIME_852" => (minion && target.has_race("DRAGON")) || (spell && school == Some("ARCANE")),
        "KAR_062" | "TIME_006" | "TIME_EVENT_301" | "WW_822" | "WW_825" => {
            minion && target.has_race("DRAGON")
        }
        "BE_588" | "TTN_728" | "TTN_730" | "TTN_920" => minion && target.has_race("MECHANICAL"),
        "RLK_116" | "TIME_616" => minion && target.has_race("UNDEAD"),
        "BE_565" => minion && target.has_mechanic("RUSH"),
        // Khaz'goroth's Titanforge ability draws a weapon.
        "END_002" | "TTN_415" => target.card_type.as_deref() == Some("WEAPON"),
        "TTN_088" => spell && target.has_mechanic("SECRET"),
        "WW_387" => target.cost == 1,
        "WW_404" => minion && target.has_race("NAGA"),
        "WW_901" => target.cost == 2,
        "WW_324" | "WW_349" | "WW_356" | "WW_375" | "WW_413" | "WW_437" => {
            target.has_mechanic("EXCAVATE")
        }
        "TIME_EVENT_997" | "VAC_439" => target.card_type.as_deref() == Some("LOCATION"),
        "WW_433" => target.cost == 3,
        // Elemental summon, hand buffs, cost reduction, and played-Elemental conditions.
        "BE_209" | "DEEP_034" | "DEEP_036" | "TTN_095" | "TTN_475" | "VAC_442" | "WW_024"
        | "WW_025" | "WW_026" | "WW_326" | "WW_424" | "WW_428" | "YOG_519" => {
            minion && target.has_race("ELEMENTAL")
        }
        _ => false,
    }
}
