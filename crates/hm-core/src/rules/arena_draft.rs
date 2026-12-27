//! Card compatibility during an Arena draft, using printed card facts and deck rules.

use std::collections::HashSet;

use hm_contract::arena_draft::ArenaDraftCondition;

use crate::card_id::{strip_set_prefix, CHATTY_MACAW};
use crate::cards_db::{CardData, CardPoolFormat, CardsDb};

use super::gen_pool::{
    card_matches_gen_pool, discover_source_class_on_empty_pool, exclude_gen_pool_self,
    gen_pool_card_of, gen_pool_needs_klass, GenPoolCostState, GenPoolSource,
};
use super::highlights::{enemy_target_quickdraw, HighlightZone};
use super::pools::{
    card_matches_draw_pool, deck_list_supports, draw_pool_card_of, BoardAlly, DrawPoolFilter,
    HandCondition,
};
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
    cards
        .get_by_alias(target)
        .is_some_and(|card| card.card_type.as_deref() == Some("SPELL"))
}

/// These cards can affect one another during play, subject to the stated condition.
#[must_use]
pub fn arena_draft_condition(
    cards: &dyn CardsDb,
    rules: Option<&RuleSet>,
    left: &str,
    right: &str,
) -> Option<ArenaDraftCondition> {
    let families = rules.map(RuleSet::card_families);
    let (left_id, right_id) = (strip_set_prefix(left), strip_set_prefix(right));
    for (source, partner) in [(left, right), (right, left)] {
        if let Some(HandCondition::FriendlyMinion(ally)) =
            rules.and_then(|rules| rules.hand_condition_of(source))
        {
            let requirement = match ally {
                BoardAlly::Mech => Some(("MECHANICAL", ArenaDraftCondition::ControlMech)),
                BoardAlly::Murloc => Some(("MURLOC", ArenaDraftCondition::ControlMurloc)),
                BoardAlly::Treant => None, // Treant suppliers are resolved by ArenaDraftGeneration.
            };
            if let Some((race, condition)) = requirement {
                if cards.get_by_alias(partner).is_some_and(|card| {
                    card.card_type.as_deref() == Some("MINION") && card.has_race(race)
                }) {
                    return Some(condition);
                }
            }
        }
        let source = strip_set_prefix(source);
        if uses_outcast_in_hand(source)
            && rules
                .is_some_and(|r| r.highlight_mechanic_contains("GENERATES_OUTCAST_CARD", partner))
            && cards
                .get_by_alias(partner)
                .is_some_and(|card| !card.has_mechanic("OUTCAST"))
        {
            return Some(ArenaDraftCondition::GenerateOutcast);
        }
        if source != strip_set_prefix(partner)
            && rules.is_some_and(|r| r.highlight_mechanic_contains("GIVES_FRIENDLY_COIN", partner))
        {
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
    let other = if families.is_some_and(|f| f.is_arena_attack_trigger_weapon(left_id)) {
        Some(right)
    } else if families.is_some_and(|f| f.is_arena_attack_trigger_weapon(right_id)) {
        Some(left)
    } else {
        None
    };
    if let Some(card) = other.and_then(|id| cards.get_by_alias(id)) {
        return match card.card_type.as_deref() {
            Some("WEAPON") => Some(ArenaDraftCondition::WeaponSlot),
            Some("MINION") if families.is_some_and(|f| f.is_arena_hero_attack_minion(&card.id)) => {
                Some(ArenaDraftCondition::HeroAttackBonus)
            }
            _ => None,
        };
    }
    let receiver = match (left_id, right_id) {
        ("VAC_522", id) | (id, "VAC_522") => id,
        _ => return None,
    };
    // Tide Pools discovers a spell to hand. These cards benefit if the player casts it.
    families
        .is_some_and(|f| f.is_arena_tide_pools_payoff(receiver))
        .then_some(ArenaDraftCondition::DiscoverThenCast)
}

/// Generation relationships depend on the season, class and drafted deck.
/// Compute their candidate pools once when the choices or deck change.
#[derive(Debug, Default)]
pub struct ArenaDraftGeneration<'a> {
    rules: Option<&'a RuleSet>,
    pirate_names: HashSet<String>,
    spell_suppliers: HashSet<&'a str>,
    deck_has_outcast: bool,
    treant_payoffs: HashSet<&'a str>,
}

impl<'a> ArenaDraftGeneration<'a> {
    pub fn new(
        cards: &dyn CardsDb,
        rules: Option<&'a RuleSet>,
        klass: Option<&str>,
        deck: &[&'a str],
        options: &[&'a str],
    ) -> Self {
        let Some(rules) = rules else {
            return Self::default();
        };
        let available = || deck.iter().chain(options).copied();
        let season_known = cards.arena_set_legality_at_build("CORE", None) == Some(true);
        let mut result = Self {
            rules: Some(rules),
            deck_has_outcast: deck.iter().any(|id| {
                cards
                    .get_by_alias(id)
                    .is_some_and(|c| c.has_mechanic("OUTCAST"))
            }),
            ..Self::default()
        };
        result.treant_payoffs = available()
            .filter(|id| {
                rules.highlight_of(id).is_some_and(|rule| {
                    rule.filters().any(|filter| {
                        filter.mechanic.as_deref() == Some("SUPPLIES_FRIENDLY_TREANT")
                    })
                })
            })
            .collect();
        if season_known && available().any(|id| strip_set_prefix(id) == "DRG_024") {
            if let Some(filter) = rules.gen_pool_of("DRG_024") {
                let pirates = cards.collectible_pool(filter, CardPoolFormat::Arena, None);
                result.pirate_names = exclude_gen_pool_self("DRG_024", filter, pirates)
                    .into_iter()
                    .map(|card| card.name)
                    .collect();
            }
        }
        if available().any(|id| strip_set_prefix(id) == CHATTY_MACAW) {
            let deck_has_target = deck
                .iter()
                .filter_map(|id| cards.get_by_alias(id))
                .any(|card| potential_enemy_target_spell(rules, card));
            let sources: HashSet<_> = available().collect();
            result.spell_suppliers = sources
                .into_iter()
                .filter(|id| {
                    supplies_enemy_target_spell(
                        cards,
                        rules,
                        klass,
                        season_known,
                        deck_has_target,
                        id,
                    )
                })
                .collect();
        }
        result
    }

    #[must_use]
    pub fn condition(
        &self,
        cards: &dyn CardsDb,
        left: &str,
        right: &str,
    ) -> Option<ArenaDraftCondition> {
        let rules = self.rules;
        for (payoff, partner) in [(left, right), (right, left)] {
            if self.treant_payoffs.contains(payoff)
                && rules.is_some_and(|r| {
                    r.highlight_mechanic_contains("SUPPLIES_FRIENDLY_TREANT", partner)
                })
            {
                return Some(ArenaDraftCondition::ProvideTreant);
            }
        }
        if self.deck_has_outcast
            && ((uses_outcast_in_hand(strip_set_prefix(left))
                && rules
                    .is_some_and(|r| r.highlight_mechanic_contains("DRAWS_OUTCAST_CARD", right)))
                || (uses_outcast_in_hand(strip_set_prefix(right))
                    && rules.is_some_and(|r| {
                        r.highlight_mechanic_contains("DRAWS_OUTCAST_CARD", left)
                    })))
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
        (pirate.collectible
            && pirate.card_type.as_deref() == Some("MINION")
            && pirate.has_race("PIRATE")
            && self.pirate_names.contains(&pirate.name))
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
    if !rules.card_families().is_enemy_target_spell_supplier(id) {
        return false;
    }
    let Some(filter) = rules.gen_pool_of(source) else {
        return false;
    };
    let root = filter.branches.is_none();
    let filter = match &filter.branches {
        Some(branches) => {
            let Some(branch) = branches
                .iter()
                .find(|branch| branch.filter.card_type.as_deref() == Some("SPELL"))
            else {
                return false;
            };
            &branch.filter
        }
        None => filter,
    };
    if gen_pool_needs_klass(filter) && klass.is_none() && filter.source != Some(GenPoolSource::Deck)
    {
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
        return ids
            .iter()
            .filter_map(|id| cards.get_by_alias(id))
            .any(|card| {
                potential_enemy_target_spell(rules, card)
                    && card_matches_gen_pool(&gen_pool_card_of(card), filter, klass)
            });
    }
    let past = filter.source == Some(GenPoolSource::Past);
    if !past && (!season_known || !matches!(filter.source, None | Some(GenPoolSource::Collectible)))
    {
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
        if let Some(fallback) =
            discover_source_class_on_empty_pool(cards, source, filter, klass, &candidates)
        {
            if past
                || cards.collectible_pool_unknown(&draft_filter, CardPoolFormat::Arena, klass) == 0
            {
                candidates = get_pool(Some(fallback));
            }
        }
    }
    candidates.iter().any(|card| {
        potential_enemy_target_spell(rules, card)
            && (filter.exclude_self == Some(false) || strip_set_prefix(&card.id) != id)
            && (filter.uncast_spell_school != Some(true)
                || card
                    .spell_school
                    .as_deref()
                    .is_some_and(|school| school != "NONE"))
    })
}

fn macaw_quickdraw_condition(card_id: &str) -> Option<ArenaDraftCondition> {
    enemy_target_quickdraw(card_id).map(|needs_quickdraw| {
        if needs_quickdraw {
            ArenaDraftCondition::TargetEnemyWithQuickdraw
        } else {
            ArenaDraftCondition::TargetEnemyWithoutQuickdraw
        }
    })
}

fn potential_enemy_target_spell(rules: &RuleSet, card: &CardData) -> bool {
    rules.is_enemy_target_spell(card)
        || macaw_quickdraw_condition(strip_set_prefix(&card.id)).is_some()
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
    draft_effect(rules, strip_set_prefix(source), card)
        || draw.is_some_and(|filter| draw_target(source, card, filter))
        || rules
            .and_then(|rules| rules.highlight_of(source).map(|rule| (rules, rule)))
            .is_some_and(|(rules, rule)| {
                let source_id = strip_set_prefix(source);
                if rule
                    .filters()
                    .any(|filter| filter.mechanic.as_deref() == Some("SUPPLIES_FRIENDLY_TREANT"))
                {
                    // A drafted Treant can be played directly; its suppliers have conditional marks.
                    return cards
                        .highlight_tags(&card.id)
                        .is_some_and(|tags| tags.iter().any(|tag| tag == "IS_TREANT"));
                }
                let draft_uses_primary = uses_outcast_in_hand(source_id)
                    || matches!(source_id, "WW_415" | "JAIL_503" | "JAIL_504");
                (rule.context.is_none() || draft_uses_primary)
                    && [HighlightZone::Deck, HighlightZone::Hand]
                        .into_iter()
                        .any(|zone| {
                            rule.scans(zone)
                                && rule.filters_in(zone).any(|(filter, secondary)| {
                                    (!draft_uses_primary || !secondary)
                                        && rules.highlight_filter_matches(cards, card, filter)
                                            == Some(true)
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
fn draft_effect(rules: Option<&RuleSet>, source: &str, target: &CardData) -> bool {
    if source == CHATTY_MACAW {
        return rules.is_some_and(|r| r.is_enemy_target_spell(target));
    }
    let Some(effect) = rules.and_then(|r| r.card_families().arena_draft_effect(source)) else {
        return false;
    };
    let minion = target.card_type.as_deref() == Some("MINION");
    let spell = target.card_type.as_deref() == Some("SPELL");
    let school = target.spell_school.as_deref();
    use super::card_families::ArenaDraftEffect as E;
    match effect {
        E::Spell => spell,
        E::TribalMinion => minion && target.races.as_ref().is_some_and(|races| !races.is_empty()),
        E::SchooledSpell => {
            spell && school.is_some_and(|school| school != "NONE" && !school.is_empty())
        }
        E::DeathrattleMinion => minion && target.has_mechanic("DEATHRATTLE"),
        E::ShadowSpell => spell && school == Some("SHADOW"),
        E::HolySpell => spell && school == Some("HOLY"),
        E::NatureSpell => spell && school == Some("NATURE"),
        E::FelSpell => spell && school == Some("FEL"),
        E::FireSpell => spell && school == Some("FIRE"),
        E::DragonOrArcaneSpell => {
            (minion && target.has_race("DRAGON")) || (spell && school == Some("ARCANE"))
        }
        E::DragonMinion => minion && target.has_race("DRAGON"),
        E::MechMinion => minion && target.has_race("MECHANICAL"),
        E::UndeadMinion => minion && target.has_race("UNDEAD"),
        E::RushMinion => minion && target.has_mechanic("RUSH"),
        E::Weapon => target.card_type.as_deref() == Some("WEAPON"),
        E::SecretSpell => spell && target.has_mechanic("SECRET"),
        E::Cost1 => target.cost == 1,
        E::NagaMinion => minion && target.has_race("NAGA"),
        E::Cost2 => target.cost == 2,
        E::Excavate => target.has_mechanic("EXCAVATE"),
        E::Location => target.card_type.as_deref() == Some("LOCATION"),
        E::Cost3 => target.cost == 3,
        E::ElementalMinion => minion && target.has_race("ELEMENTAL"),
    }
}
