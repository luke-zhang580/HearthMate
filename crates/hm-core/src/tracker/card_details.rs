//! Resolve a detail request against the current game, controller and exact entity.

use hm_contract::types::{
    AssembleComponentVM, CardDynamicPartVM, CardLiteVM, CardQueryContext, DynamicRelatedBranchVM,
    DynamicRelatedKind, DynamicRelatedVM, MatchSide,
};

use super::Tracker;

mod dynamic;
mod highlights;
mod opp_played;
#[cfg(test)]
#[path = "card_details_tests.rs"]
mod tests;

fn imposter_next_form_title(id: &str) -> Option<&'static str> {
    match id {
        "WON_026" => Some("pop.nextHandPoisonous"),
        "WON_039" => Some("pop.nextHandSpellDamage"),
        "WON_077" => Some("pop.nextHandStealth"),
        _ => None,
    }
}

fn candidate_faces(pool: &mut DynamicRelatedVM) -> impl Iterator<Item = &mut CardLiteVM> {
    let branch_cards = pool
        .branches
        .iter_mut()
        .flatten()
        .flat_map(|branch| &mut branch.cards);
    pool.cards.iter_mut().chain(branch_cards)
}

// The two shared random pools whose printed parent also has a non-generating option.
// These orders were checked against the actual choices and products in Power.log.
fn generation_choice(id: &str) -> Option<([&'static str; 2], &'static str)> {
    match crate::card_id::strip_set_prefix(id) {
        "JAIL_201" => Some((["JAIL_201a", "JAIL_201b"], "JAIL_201b")),
        "TTN_955" => Some((["TTN_955A", "TTN_955B"], "TTN_955A")),
        _ => None,
    }
}

#[derive(Debug, Default)]
pub struct CardRelatedContext {
    /// Internal host instruction for an exact hidden-card creator context; never serialized.
    pub suppress_creator_relations: bool,
    /// The tracker resolved this pool for the hidden hand entity itself.
    pub entity_pool_confirmed: bool,
    /// The tracker already supplied exact dynamic forms that replace all printed static tokens.
    pub suppress_static_tokens: bool,
    /// Specific static token IDs superseded by live dynamic pools (e.g. live excavation rewards).
    pub suppressed_token_ids: Vec<String>,
    /// None means that even static relations would describe an unconfirmed effect.
    pub effect_id: Option<String>,
    /// Side of the query the tracker accepted (current game, matching entity);
    /// None when there was no query or it was rejected. Accepted queries keep
    /// it even when the card has no match-bound result.
    pub query_side: Option<MatchSide>,
    pub assemble: Option<AssembleComponentVM>,
    pub dynamic: Option<DynamicRelatedVM>,
    pub dynamic_parts: Option<Vec<CardDynamicPartVM>>,
    pub observed_choices: Option<DynamicRelatedVM>,
    pub played_choice: Option<CardLiteVM>,
    pub followup_discovers: Vec<DynamicRelatedVM>,
    pub next_hand_form: Option<DynamicRelatedVM>,
    pub discover_selected: Vec<CardLiteVM>,
    pub discover_shuffled: Vec<CardLiteVM>,
    pub earlier_discover_selected: Vec<CardLiteVM>,
    pub earlier_discover_shuffled: Vec<CardLiteVM>,
    pub played_summons: Vec<CardLiteVM>,
    pub earlier_play_summons: Vec<CardLiteVM>,
    pub played_equips: Vec<CardLiteVM>,
    pub earlier_play_equips: Vec<CardLiteVM>,
    pub summoned_for_us: Vec<CardLiteVM>,
    pub equipped_for_us: Vec<CardLiteVM>,
    pub earlier_summoned_for_us: Vec<CardLiteVM>,
    pub earlier_equipped_for_us: Vec<CardLiteVM>,
    pub given_to_us: Vec<CardLiteVM>,
    pub earlier_given_to_us: Vec<CardLiteVM>,
    pub later_summons: Vec<CardLiteVM>,
    pub deck_casts: Vec<CardLiteVM>,
    pub earlier_deck_casts: Vec<CardLiteVM>,
    pub deck_cast_summons: Vec<CardLiteVM>,
    pub earlier_deck_cast_summons: Vec<CardLiteVM>,
    pub triggered_deck_casts: Vec<CardLiteVM>,
    pub played_reveals: Vec<CardLiteVM>,
    pub earlier_play_reveals: Vec<CardLiteVM>,
    pub location_reveals: Vec<CardLiteVM>,
    pub trigger_gifts: Vec<CardLiteVM>,
    pub trigger_reveals: Vec<CardLiteVM>,
    /// `card-support-questions.md` Q16 condition block, shown next to `dynamic`.
    pub condition: Option<DynamicRelatedVM>,
    pub condition_note: Option<hm_contract::presentation::UiText>,
    pub highlight: Option<hm_contract::types::HighlightVM>,
}

struct LiveDynamicCtx<'a> {
    query: &'a CardQueryContext,
    played_row: bool,
    last_play: Option<&'a super::session::OppPlay>,
    effect_entity: Option<i64>,
    played_pool: Option<&'a super::session::PlayedPoolEvidence>,
    choice_rule: Option<([&'static str; 2], &'static str)>,
    chosen: Option<&'a str>,
}

impl Tracker {
    pub(super) fn permanent_generation_discount(&self, source: &str) -> Option<i64> {
        if let Some(families) = self.rules.card_families() {
            return families.permanent_generation_discount(source, self.cs.meta.build_number);
        }
        // The observed Alter Time choices still have their printed discount
        // when the tracker has no rule provider.
        (crate::card_id::strip_set_prefix(source) == crate::card_id::ALTER_TIME).then_some(2)
    }

    fn caster_generation_discount(&self, source: &str) -> Option<i64> {
        self.permanent_generation_discount(source).or_else(|| {
            crate::card_id::discounts_only_casters_gift(source, self.cs.meta.build_number)
                .then_some(2)
        })
    }

    pub fn opponent_row_details(
        &self,
        card_id: &str,
        query: Option<&CardQueryContext>,
    ) -> CardRelatedContext {
        if query.is_some_and(|q| q.side == MatchSide::Opp && q.entity_id.is_none())
            && self.has_opponent_row(card_id)
        {
            let mut result = self.card_related_context(card_id, query);
            if result.query_side == Some(MatchSide::Opp) {
                self.populate_footsteps_row(card_id, &mut result);
            }
            return result;
        }
        self.card_related_context(card_id, None)
    }

    fn populate_footsteps_row(&self, card_id: &str, result: &mut CardRelatedContext) {
        let latest = self
            .cs
            .history
            .opp_last_play
            .get(card_id)
            .and_then(|play| Some((play.entity_id, play.seq?)));
        for (key, choices) in &self.cs.history.opp_footsteps_choices {
            let current = Some(*key) == latest;
            for choice in choices {
                if !current && choice.earlier_source.as_deref() != Some(card_id) {
                    continue;
                }
                if let Some(card) = choice
                    .selected
                    .as_deref()
                    .and_then(|id| self.cards.get_by_alias(id))
                {
                    if current {
                        result.discover_selected.push(card.to_lite());
                    } else {
                        result.earlier_discover_selected.push(card.to_lite());
                    }
                }
                if !choice.unchosen.is_empty() {
                    let cards: Vec<_> = choice
                        .unchosen
                        .iter()
                        .filter_map(|id| self.cards.get_by_alias(id))
                        .map(|card| card.to_lite())
                        .collect();
                    let unknown = choice.unchosen.len() - cards.len();
                    result.followup_discovers.push(DynamicRelatedVM {
                        kind: DynamicRelatedKind::Affected,
                        title_key: Some(
                            if current {
                                "pop.footstepsUnchosenAtPlay"
                            } else {
                                "pop.footstepsEarlierUnchosen"
                            }
                            .into(),
                        ),
                        cards,
                        unknown_count: (unknown > 0).then_some(unknown as i64),
                        ..Default::default()
                    });
                }
                let source = crate::card_id::FOLLOW_THE_FOOTSTEPS;
                if current
                    && card_id != source
                    && choice.hero.class.is_some()
                    && self.supports_opponent_creator_pool()
                {
                    if let Some(mut pool) = self.rules.gen_pool_of(source).and_then(|filter| {
                        self.related_filter_for_hero(
                            source,
                            filter,
                            MatchSide::Opp,
                            &choice.hero,
                            None,
                        )
                    }) {
                        pool.title_key = Some("pop.footstepsPoolAtPlay".into());
                        result.followup_discovers.push(pool);
                    }
                }
            }
        }
    }

    fn has_opponent_row(&self, card_id: &str) -> bool {
        self.cs.played.opp.contains_key(card_id)
            || self.cs.history.opp_summoned.contains_key(card_id)
            || (crate::card_id::strip_set_prefix(card_id) == crate::card_id::PERJURY
                && self.cs.history.opp_play_pools.values().any(|evidence| {
                    matches!(evidence, super::session::PlayedPoolEvidence::Creator { actor, .. }
                        if actor.displayed_source_card_id.as_deref() == Some(card_id)
                            && matches!(actor.action, Some(super::session::CreatorPoolAction::Trigger(_))))
                }))
    }
    /// Local controller for binding a sampled hover to this match.
    pub fn local_player_id(&self) -> Option<i64> {
        (self.cs.my_player_id > 0).then_some(self.cs.my_player_id)
    }

    /// A rejected context only drops what depends on the match; the printed
    /// card keeps its static relations.
    #[must_use]
    pub fn card_related_context(
        &self,
        card_id: &str,
        query: Option<&CardQueryContext>,
    ) -> CardRelatedContext {
        let mut result = self.resolve_card_related_context(card_id, query);
        if result.query_side == Some(MatchSide::Me) && result.condition.is_none() {
            if let Some(parent) = query
                .and_then(|q| q.entity_id)
                .filter(|id| self.cs.my_hand.get(id).is_some_and(|face| face == card_id))
            {
                let cards: Vec<_> = self
                    .cs
                    .spell_target_branches
                    .iter()
                    .filter(|(_, (spell, _))| *spell == parent)
                    .filter_map(|(&child, (_, face))| {
                        self.spell_branch_highlight(child, face)
                            .filter(|h| !h.targets.is_empty())?;
                        self.cards.get_by_alias(face).map(|card| card.to_lite())
                    })
                    .collect();
                if !cards.is_empty() {
                    result.condition = Some(DynamicRelatedVM {
                        kind: DynamicRelatedKind::Affected,
                        title_key: Some("pop.myrmidonChoices".into()),
                        cards,
                        ..Default::default()
                    });
                }
            }
        }
        if let (Some(side), Some(entity)) = (result.query_side, query.and_then(|q| q.entity_id)) {
            let board_source = self.cs.minions_in_play.get(&entity).is_some_and(|minion| {
                minion.card_id == card_id && minion.controller == self.related_player_id(side)
            });
            if board_source && card_id == crate::card_id::COLOSSUS_OF_THE_COLD {
                result.condition_note = self.colossus_thaw_note(entity);
            }
            if card_id == crate::card_id::BOTTLED_LIGHTBUGS {
                result.condition_note = self.lightbug_bottle_note(entity, side);
            }
            if card_id == crate::card_id::REPLICATING_SPORE
                && !result.suppress_creator_relations
                && self.detail_entity_matches(entity, card_id, side)
            {
                result.condition = self.replicating_spore_history(side);
            }
            if board_source && self.cs.saddle_up_hosts.values().any(|host| *host == entity) {
                if let Some(mut pool) =
                    self.dynamic_related_for(crate::card_id::SADDLE_UP, side, None)
                {
                    pool.title_key = Some("pop.saddleUpBeasts".into());
                    result.followup_discovers.push(pool);
                }
            }
            if board_source && !self.cs.stitched_spells.is_empty() {
                let spells: Vec<_> = self
                    .cs
                    .stitched_spells
                    .values()
                    .filter(|(host, _)| *host == entity)
                    .filter_map(|(_, face)| self.cards.get_by_alias(face))
                    .map(|spell| spell.to_lite())
                    .collect();
                if !spells.is_empty() {
                    result.followup_discovers.push(DynamicRelatedVM {
                        kind: DynamicRelatedKind::Affected,
                        title_key: Some("pop.stitchedSpells".into()),
                        cards: spells,
                        ..Default::default()
                    });
                }
            }
            result.next_hand_form =
                self.next_hand_transformation(entity, card_id, side, result.dynamic.as_mut());
            if side == MatchSide::Me {
                if let Some(pool) = self.remaining_map_options(entity, card_id) {
                    result.followup_discovers.push(pool);
                }
            }
            for (source, title) in self.hand_followups(entity, card_id, side) {
                if result
                    .followup_discovers
                    .iter()
                    .any(|p| p.title_key.as_deref() == Some(title))
                {
                    continue;
                }
                let pool = if source == crate::card_id::FOLLOW_THE_GHOSTS {
                    self.cards
                        .get(crate::card_id::SPOOKY_GHOST)
                        .map(|card| DynamicRelatedVM {
                            kind: DynamicRelatedKind::Genpool,
                            cards: vec![card.to_lite()],
                            ..Default::default()
                        })
                } else {
                    self.dynamic_related_for(source, side, None)
                };
                if let Some(mut pool) = pool {
                    pool.title_key = Some(title.into());
                    result.followup_discovers.push(pool);
                }
            }
        }
        if self.rules.highlight_of(card_id).is_some_and(|rule| {
            rule.live_zones_only()
                || matches!(
                    rule.context,
                    Some(
                        crate::rules::highlights::HighlightContext::ActiveBoardAura
                            | crate::rules::highlights::HighlightContext::TemporaryCards
                    )
                )
        }) {
            result
                .highlight
                .get_or_insert_with(Default::default)
                .scoped_only = true;
        }
        if result.query_side == Some(MatchSide::Opp) && card_id == "WORK_001" {
            if let Some([attack, health]) = query
                .and_then(|q| q.entity_id)
                .and_then(|id| self.cs.opp_hand.get(&id))
                .and_then(|hand| self.confirmed_trust_fall(hand)?.printed)
            {
                if let Some(pool) = result.dynamic.as_mut() {
                    pool.cards
                        .retain(|c| c.attack == Some(attack) && c.health == Some(health));
                }
                result.suppress_creator_relations = true;
                result.entity_pool_confirmed = result.dynamic.is_some();
            }
        }
        if result.query_side == Some(MatchSide::Opp) {
            if let Some(pick) = query
                .and_then(|q| q.entity_id)
                .and_then(|id| self.cs.opp_hand.get(&id))
                .and_then(|card| self.confirmed_ivory_discovery(card))
                .filter(|pick| pick.source_card == card_id)
            {
                if let Some(pool) = result.dynamic.as_mut() {
                    pool.cards.retain(|card| {
                        if pick.at_least {
                            card.cost >= pick.amount
                        } else {
                            card.cost == pick.amount
                        }
                    });
                }
                result.suppress_creator_relations = true;
                result.entity_pool_confirmed = result.dynamic.is_some();
            }
        }
        if result.query_side == Some(MatchSide::Opp)
            && query
                .and_then(|q| q.entity_id)
                .and_then(|id| self.cs.opp_hand.get(&id))
                .is_some_and(|hand| hand.forged_in_hand && hand.visible_card_id().is_none())
        {
            result.dynamic = result
                .dynamic
                .and_then(|pool| self.forged_detail_pool(pool));
            result.suppress_creator_relations = true;
            result.entity_pool_confirmed = result.dynamic.is_some();
        }
        // Partition the already resolved class pool. Re-running Discover class fallback
        // for each type would add Hunter Secrets to other classes that already have choices.
        if result.effect_id.as_deref() == Some("BAR_030") && !result.suppress_creator_relations {
            if let Some(pool) = result.dynamic.as_mut().filter(|pool| {
                pool.kind == DynamicRelatedKind::Genpool
                    && pool.branches.is_none()
                    && pool.unknown_count.unwrap_or(0) == 0
            }) {
                let branches: Vec<_> = [
                    ("beast", "MINION"),
                    ("secret", "SPELL"),
                    ("weapon", "WEAPON"),
                ]
                .into_iter()
                .filter_map(|(label, kind)| {
                    let cards: Vec<_> = pool
                        .cards
                        .iter()
                        .filter(|card| card.card_type.as_deref() == Some(kind))
                        .cloned()
                        .collect();
                    (!cards.is_empty()).then(|| DynamicRelatedBranchVM {
                        label: label.to_owned(),
                        cards,
                        ..Default::default()
                    })
                })
                .collect();
                if !branches.is_empty()
                    && branches.iter().map(|b| b.cards.len()).sum::<usize>() == pool.cards.len()
                {
                    pool.branches = Some(branches);
                }
            }
        }
        result
    }

    pub(super) fn confirmed_trust_fall<'a>(
        &self,
        hand: &'a super::session::OppHandRec,
    ) -> Option<&'a super::session::TrustFallStats> {
        let pick = hand.trust_fall.as_deref()?;
        (self.projected_opp_hand_card_id(hand).is_none()
            && hand
                .creator_card_id
                .as_deref()
                .is_none_or(|id| id == "WORK_001")
            && self
                .cs
                .displayed_hand_creators
                .get(&hand.entity_id)
                .is_none_or(|id| *id == pick.source))
        .then_some(pick)
    }

    pub(super) fn confirmed_ivory_discovery<'a>(
        &self,
        hand: &'a super::session::OppHandRec,
    ) -> Option<&'a super::session::IvoryDiscoveryPick> {
        let pick = hand.ivory_discovery.as_deref()?;
        (self.projected_opp_hand_card_id(hand).is_none()
            && hand
                .creator_card_id
                .as_deref()
                .is_none_or(|id| id == pick.source_card)
            && self
                .cs
                .displayed_hand_creators
                .get(&hand.entity_id)
                .is_none_or(|id| *id == pick.source))
        .then_some(pick)
    }

    pub(super) fn world_pillar_hand_pool(
        &self,
        hand: &super::session::OppHandRec,
    ) -> Option<DynamicRelatedVM> {
        let choice = hand.unchosen_options.as_ref()?;
        if choice.paired_entity.is_none()
            || self.projected_opp_hand_card_id(hand).is_some()
            || self
                .cs
                .displayed_hand_creators
                .get(&hand.entity_id)
                .is_some_and(|id| *id != choice.source)
        {
            return None;
        }
        let mut cards = Vec::new();
        for face in &choice.others {
            let card = self.cards.get_by_alias(face)?.to_lite();
            if !cards.contains(&card) {
                cards.push(card);
            }
        }
        Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            cards,
            ..Default::default()
        })
    }

    fn remaining_map_options(&self, entity: i64, face: &str) -> Option<DynamicRelatedVM> {
        if self.cs.map_offers.is_empty()
            || self.cs.followup_discover_enchants.is_empty()
            || self.cs.current_player_at_turn != self.local_player_id()?
            || self.cs.pending_hand_exits.contains(&entity)
            || self.cs.my_hand.get(&entity)?.as_str() != face
        {
            return None;
        }
        let offer = self.cs.map_offers.values().find(|offer| {
            offer
                .cards
                .iter()
                .any(|c| c.entity_id == entity && c.card_id == face)
                && self
                    .cs
                    .followup_discover_enchants
                    .iter()
                    .any(|(id, (owner, _))| {
                        *owner == self.cs.my_player_id
                            && self.cs.script_data_num1.get(id) == Some(&entity)
                            && self.cs.ench_parent.contains_key(id)
                            && self.cs.ench_cards.get(id).and_then(|c| c.strip_suffix('e'))
                                == offer.source_card_id.as_deref()
                    })
        })?;
        let others = offer.cards.iter().filter(|c| c.entity_id != entity);
        let mut cards = Vec::new();
        let mut unknown = 0;
        for option in others {
            if let Some(card) = self.cards.get_by_alias(&option.card_id) {
                cards.push(card.to_lite());
            } else {
                unknown += 1;
            }
        }
        (!cards.is_empty() || unknown > 0).then(|| DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            title_key: Some("pop.mapOtherChoices".into()),
            cards,
            unknown_count: (unknown > 0).then_some(unknown),
            ..Default::default()
        })
    }

    pub(super) fn hand_followups<'a>(
        &'a self,
        entity: i64,
        face: &str,
        side: MatchSide,
    ) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
        let owner = self.cs.current_player_at_turn;
        let valid = !self.cs.followup_discover_enchants.is_empty()
            && owner > 0
            && self.related_player_id(side) == owner
            && self.cs.game.turn > 0
            && self.supports_opponent_creator_pool()
            && !self.cs.pending_hand_exits.contains(&entity);
        let (in_hand, entered_this_turn) = if !valid {
            (false, false)
        } else {
            match side {
                MatchSide::Me => (
                    self.cs
                        .my_hand
                        .get(&entity)
                        .is_some_and(|card| card == face),
                    self.cs
                        .history
                        .my_hand_enter_turn
                        .get(&entity)
                        .is_some_and(|e| e.turn == self.cs.game.turn),
                ),
                MatchSide::Opp => self
                    .cs
                    .opp_hand
                    .get(&entity)
                    .map_or((false, false), |hand| {
                        (
                            self.projected_opp_hand_card_id(hand) == Some(face),
                            hand.turn == self.cs.game.turn,
                        )
                    }),
            }
        };
        let families = self.rules.card_families();
        self.cs.followup_discover_enchants.iter().filter_map(
            move |(id, (controller, confirmed_hand))| {
                if !in_hand || *controller != owner {
                    return None;
                }
                let enchant = self.cs.ench_cards.get(id)?;
                let parent = *self.cs.ench_parent.get(id)?;
                if enchant == crate::card_id::FOLLOWING_THE_GHOSTS {
                    return (parent == entity)
                        .then_some((crate::card_id::FOLLOW_THE_GHOSTS, "pop.pool_summonMinion"));
                }
                if !entered_this_turn {
                    return None;
                }
                if enchant == crate::card_id::FOLLOW_PLAYER_ENCHANT {
                    return (*confirmed_hand == Some(entity)
                        && self.cs.script_data_num1.get(id) == Some(&entity)
                        && self.cs.script_data_num2.get(id)
                            == Some(&crate::card_id::FOLLOW_THE_FOOTSTEPS_DBF))
                    .then_some((crate::card_id::FOLLOW_THE_FOOTSTEPS, "pop.followupStealth"));
                }
                // Fireheart's player enchant points at the awarded hand entity in NUM_1
                // (88998, entities 135 -> 132 and 141 -> 137). A creator alone is insufficient.
                let (source, label_key, match_num1) = families?.followup_discover(enchant)?;
                (parent == entity
                    || (match_num1 && self.cs.script_data_num1.get(id) == Some(&entity)))
                .then_some((source, label_key))
            },
        )
    }

    /// The current face keeps its printed effect. A live shifting enchantment on this
    /// exact hand entity supplies a separate preview for the owner's next turn.
    fn next_hand_transformation(
        &self,
        entity: i64,
        face: &str,
        side: MatchSide,
        printed_pool: Option<&mut DynamicRelatedVM>,
    ) -> Option<DynamicRelatedVM> {
        let (visible, target) = match side {
            MatchSide::Me => (
                self.cs.my_hand.get(&entity).map(String::as_str),
                MatchSide::Opp,
            ),
            MatchSide::Opp => (
                self.projected_opp_hand_card_id(self.cs.opp_hand.get(&entity)?),
                MatchSide::Me,
            ),
        };
        if visible != Some(face) || self.cs.pending_hand_exits.contains(&entity) {
            return None;
        }
        let printed = crate::card_id::strip_set_prefix(face);
        if let Some(title) = imposter_next_form_title(printed) {
            if let Some(pool) = printed_pool
                .filter(|p| p.kind == DynamicRelatedKind::Genpool && p.title_key.is_none())
            {
                pool.title_key = Some(title.into());
            }
        }
        let source = self.attached_hand_shift(entity, side)?;
        if printed == source {
            return None;
        }
        if let Some(mirror) = crate::events::HandMirror::from_card(source) {
            return self.current_mirror_pool(mirror, target);
        }
        if !self.supports_opponent_creator_pool() {
            return None;
        }
        let mut pool = self.dynamic_related_for(source, side, None)?;
        let title = imposter_next_form_title(source).unwrap_or("pop.nextHandTransformation");
        pool.title_key = Some(title.into());
        Some(pool)
    }

    pub(super) fn attached_hand_shift(&self, entity: i64, side: MatchSide) -> Option<&'static str> {
        fn unique_source<'a>(buffs: impl Iterator<Item = &'a str>) -> Option<&'static str> {
            let mut sources = buffs.filter_map(crate::card_id::hand_shift_enchantment);
            let first = sources.next()?;
            if sources.any(|source| source != first) {
                return None;
            }
            Some(first)
        }
        match side {
            MatchSide::Me => unique_source(
                self.cs
                    .ench_parent
                    .iter()
                    .filter(|(_, parent)| **parent == entity)
                    .filter_map(|(id, _)| self.cs.ench_cards.get(id).map(String::as_str)),
            ),
            MatchSide::Opp => unique_source(
                self.cs
                    .history
                    .opp_hand_buffs
                    .get(&entity)?
                    .values()
                    .map(String::as_str),
            ),
        }
    }

    fn resolve_card_related_context(
        &self,
        card_id: &str,
        query: Option<&CardQueryContext>,
    ) -> CardRelatedContext {
        let mut result = CardRelatedContext {
            effect_id: Some(card_id.to_owned()),
            ..CardRelatedContext::default()
        };
        let Some(query) = query else { return result };
        let played_row = query.side == MatchSide::Opp
            && query.entity_id.is_none()
            && self.has_opponent_row(card_id);
        let started = if played_row {
            self.retained_match_started_at()
        } else {
            self.match_started_at()
        };
        if self.bg.bg_mode
            || self.catchup
            || self.catchup_active
            || query.match_started_at <= 0
            || started != Some(query.match_started_at)
        {
            return result;
        }
        if query.side == MatchSide::Me {
            if let Some(highlight) = query
                .entity_id
                .and_then(|entity| self.spell_branch_highlight(entity, card_id))
            {
                result.query_side = Some(MatchSide::Me);
                result.highlight = Some(highlight);
                return result;
            }
        }
        if self.resolve_opp_hand_special_context(card_id, query, &mut result) {
            return result;
        }
        if let Some(pool) = self.observed_choices(card_id, query) {
            result.query_side = Some(query.side);
            if hm_contract::game_type::is_arena_type(self.cs.meta.game_type.as_deref()) {
                result.dynamic = Some(pool);
                result.assemble = query
                    .entity_id
                    .and_then(|id| self.assembled_text(id, card_id));
                self.attach_highlight(&mut result, query.entity_id);
                return result;
            }
            result.observed_choices = Some(pool);
        }
        if self.resolve_opp_hand_creator_context(card_id, query, &mut result) {
            return result;
        }
        if query
            .entity_id
            .is_some_and(|entity| !self.detail_entity_matches(entity, card_id, query.side))
        {
            // A later DISPLAYED_CREATOR may point to a different copy of the same
            // source card. Its printed tokens cannot identify this hidden hand slot.
            if query.side == MatchSide::Opp {
                result.suppress_creator_relations = query
                    .entity_id
                    .and_then(|id| self.cs.opp_hand.get(&id))
                    .filter(|hand| {
                        hand.visible_card_id().is_none() && hand.creator_card_id.is_none()
                    })
                    .and_then(|hand| {
                        let displayed = self.cs.displayed_hand_creators.get(&hand.entity_id)?;
                        let birth = hand.creator_pool_actor.as_ref()?;
                        Some(birth.action.is_some() && birth.displayed_source != Some(*displayed))
                    })
                    .unwrap_or(false);
            }
            return result;
        }
        let last_play = played_row
            .then(|| self.cs.history.opp_last_play.get(card_id))
            .flatten();
        let choice_rule = generation_choice(card_id);
        let (played_pool, chosen) = self.populate_opp_played_history(
            card_id,
            played_row,
            last_play,
            choice_rule,
            &mut result,
        );
        let effect_entity = query
            .entity_id
            .or_else(|| last_play.map(|play| play.entity_id).filter(|id| *id > 0));
        result.query_side = Some(query.side);
        if card_id == crate::card_id::NAIELLE_TRACKING_POWER && result.observed_choices.is_none() {
            if let Some(entity) = query
                .entity_id
                .filter(|&entity| self.active_hero_power_matches(entity, card_id, query.side))
            {
                self.populate_tracking_power_history(entity, query.side, &mut result);
            }
        }
        if self.resolve_special_entity_detail(
            card_id,
            query,
            effect_entity,
            played_pool,
            &mut result,
        ) {
            return result;
        }
        let ctx = LiveDynamicCtx {
            query,
            played_row,
            last_play,
            effect_entity,
            played_pool,
            choice_rule,
            chosen,
        };
        result.dynamic = result
            .effect_id
            .as_deref()
            .and_then(|id| self.resolve_live_card_dynamic(id, &ctx));
        if let (Some(source), Some(pool)) = (result.effect_id.as_deref(), result.dynamic.as_mut()) {
            let source = crate::card_id::strip_set_prefix(source);
            // Label the source's generated cards before adding unrelated choices such as ammunition.
            if pool.kind == DynamicRelatedKind::Genpool {
                if let Some(bonus) =
                    crate::card_id::discover_stat_bonus(source, self.cs.meta.build_number)
                {
                    for face in candidate_faces(pool) {
                        face.generation_stat_bonus = Some(bonus);
                    }
                }
                if source == "ETC_083"
                    && ctx.effect_entity.is_some_and(|entity| {
                        self.cs
                            .history
                            .demonic_finale_targets
                            .iter()
                            .any(|(src, _)| *src == entity)
                    })
                {
                    for face in candidate_faces(pool) {
                        face.finale_bonus = Some([1, 2]);
                    }
                }
                let discount = self.caster_generation_discount(source).or_else(|| {
                    let entity = query.entity_id?;
                    if self.cs.hand_powered_up.get(&entity) != Some(&true)
                        || self.cs.pending_hand_exits.contains(&entity)
                    {
                        return None;
                    }
                    crate::card_id::powered_discover_cost_delta(source).map(|delta| -delta)
                });
                if let Some(discount) = discount {
                    for face in candidate_faces(pool) {
                        face.generation_discount = Some(discount);
                    }
                } else if source == crate::card_id::PLANTED_EVIDENCE {
                    pool.title_key = Some("pop.spellsDiscountedOnDiscoveryTurn".into());
                }
            }
            let conditional_title = match source {
                crate::card_id::HARMONICA_SOLOIST => Some("pop.soloistNeedsEmptyBoard"),
                crate::card_id::SAXOPHONE_SOLOIST => Some("pop.soloistCopyNeedsEmptyBoard"),
                crate::card_id::GUITAR_SOLOIST => Some("pop.soloistDrawNeedsEmptyBoard"),
                _ => None,
            };
            if let Some(title) = conditional_title.filter(|_| self.soloist_has_company(query)) {
                pool.title_key = Some(title.into());
            }
            if matches!(source, "GIL_116" | "WW_432" | "WON_053t4") {
                self.restrict_secret_cast_pool(source, &ctx, pool);
                if pool.cards.is_empty() {
                    result.dynamic = None;
                }
            }
        }
        if result.dynamic.is_none() {
            result.dynamic = if played_row {
                last_play
                    .and_then(|play| play.excavation_legendaries.as_deref())
                    .and_then(|rewards| self.excavate_tiers_pool(rewards))
            } else {
                result
                    .effect_id
                    .as_deref()
                    .and_then(|id| self.excavate_source_pool(id, query))
            };
            if result.dynamic.is_some() {
                if let Some(families) = self.rules.card_families() {
                    result.suppressed_token_ids = families.all_excavate_reward_ids();
                }
            }
        }
        self.attach_tiny_pal_ammunition(card_id, &mut result.dynamic);
        self.attach_highlight(&mut result, query.entity_id);
        result
    }

    fn populate_tracking_power_history(
        &self,
        entity: i64,
        side: MatchSide,
        detail: &mut CardRelatedContext,
    ) {
        let controller = self.related_player_id(side);
        let records = self
            .cs
            .history
            .hand_discoveries
            .iter()
            .filter(|(key, record)| {
                key.0 == entity
                    && record.source == crate::card_id::NAIELLE_TRACKING_POWER
                    && record.controller == controller
            });
        let Some((&(_, latest), _)) = records.clone().next_back() else {
            return;
        };
        for (&(_, seq), record) in records {
            let destination = if seq == latest {
                &mut detail.discover_selected
            } else {
                &mut detail.earlier_discover_selected
            };
            destination.extend(
                record
                    .cards
                    .values()
                    .filter(|entry| {
                        entry.kind == crate::events::HandDiscoveryKind::Selected
                            && entry.recipient == controller
                    })
                    .filter_map(|entry| self.cards.get_by_alias(entry.card_id.as_deref()?))
                    .map(|card| card.to_lite()),
            );
        }
    }

    fn resolve_opp_hand_special_context(
        &self,
        card_id: &str,
        query: &CardQueryContext,
        result: &mut CardRelatedContext,
    ) -> bool {
        if query.side != MatchSide::Opp {
            return false;
        }
        if card_id == crate::card_id::SHALADRASSIL {
            if let Some(pool) = query
                .entity_id
                .and_then(|id| self.shaladrassil_hand_pool(id))
            {
                result.query_side = Some(query.side);
                result.entity_pool_confirmed = true;
                result.suppress_creator_relations = true;
                result.dynamic = Some(pool);
                return true;
            }
        }
        if let Some(effect) = query.entity_id.and_then(|entity| {
            let hand = self.cs.opp_hand.get(&entity)?;
            if self.projected_opp_hand_card_id(hand).is_some() {
                return None;
            }
            self.hand_shifting_effect(entity)
        }) {
            result.query_side = Some(query.side);
            result.suppress_creator_relations = true;
            if effect.source() == Some(card_id)
                && crate::events::HandMirror::from_card(card_id).is_some()
            {
                if let Some(form) = query
                    .entity_id
                    .and_then(|id| self.cs.opp_hand.get(&id)?.mirror_form.as_deref())
                    .filter(|form| form.roll.effect.card_id() == card_id)
                {
                    let title = match form.roll.effect {
                        crate::events::HandMirror::Chameleos => "pop.handCopyAtRoll",
                        crate::events::HandMirror::DisguisedKthir => "pop.deckCopyAtRoll",
                    };
                    result.dynamic = form
                        .candidates
                        .as_ref()
                        .map(|pool| self.mirror_related(pool, title));
                    result.entity_pool_confirmed = result.dynamic.is_some();
                }
            } else if effect.source() == Some(card_id) && self.supports_opponent_creator_pool() {
                result.dynamic = query.entity_id.and_then(|id| {
                    let hand = self.cs.opp_hand.get(&id)?;
                    let filter = self.rules.gen_pool_of(card_id)?;
                    self.related_filter_for_hero(
                        card_id,
                        filter,
                        query.side,
                        hand.transform_hero.as_deref()?,
                        Some(id),
                    )
                });
                if let Some(pool) = &mut result.dynamic {
                    pool.title_key = Some(
                        match card_id {
                            crate::card_id::ALARASHI => "pop.alarashiHandForms",
                            "TTN_485" | "RLK_545" => "pop.transformedHandForms",
                            "WON_026" => "pop.currentHandPoisonous",
                            "WON_039" => "pop.currentHandSpellDamage",
                            "WON_077" => "pop.currentHandStealth",
                            _ => "pop.shiftingHandForms",
                        }
                        .into(),
                    );
                    result.entity_pool_confirmed = true;
                }
            }
            return true;
        }
        if card_id == crate::card_id::FOLLOW_THE_FOOTSTEPS {
            if let Some(hand) = query
                .entity_id
                .and_then(|id| self.cs.opp_hand.get(&id))
                .filter(|hand| {
                    self.projected_opp_hand_card_id(hand).is_none()
                        && self.footsteps_source(hand).is_some()
                        && !self.cs.pending_hand_exits.contains(&hand.entity_id)
                })
            {
                result.query_side = Some(MatchSide::Opp);
                result.suppress_creator_relations = true;
                if self.supports_opponent_creator_pool() && hand.generation_hero.class.is_some() {
                    result.dynamic = self.rules.gen_pool_of(card_id).and_then(|filter| {
                        self.related_filter_for_hero(
                            card_id,
                            filter,
                            query.side,
                            &hand.generation_hero,
                            None,
                        )
                    });
                }
                result.entity_pool_confirmed = result.dynamic.is_some();
                return true;
            }
        }
        if card_id == "DEEP_999t3" {
            if let Some(pool) = query
                .entity_id
                .and_then(|id| self.cs.opp_hand.get(&id))
                .and_then(|slot| self.world_pillar_hand_pool(slot))
            {
                result.query_side = Some(query.side);
                result.suppress_creator_relations = true;
                result.entity_pool_confirmed = true;
                result.dynamic = Some(pool);
                return true;
            }
        }
        false
    }

    fn resolve_opp_hand_creator_context(
        &self,
        card_id: &str,
        query: &CardQueryContext,
        result: &mut CardRelatedContext,
    ) -> bool {
        if query.side == MatchSide::Opp
            && query.entity_id.is_some_and(|entity| {
                self.cs.opp_hand.get(&entity).is_some_and(|card| {
                    card.card_id.as_deref().is_none_or(str::is_empty)
                        && self
                            .confirmed_attack_pool_pick(card)
                            .is_some_and(|pick| pick.creator == card_id)
                })
            })
        {
            // The anchor uses the creator artwork. The hand VM already carries
            // the exact slot's candidates; the creator's enchantment isn't one.
            result.query_side = Some(query.side);
            result.suppress_creator_relations = true;
            return true;
        }
        if self.hidden_creator_pool_context(card_id, query) {
            result.query_side = Some(query.side);
            result.suppress_creator_relations = true;
            return true;
        }
        if query.side != MatchSide::Opp {
            return false;
        }
        if let Some((snapshot, deck_source)) = query
            .entity_id
            .and_then(|entity| self.deck_discover_hand_evidence(entity, card_id))
        {
            result.query_side = Some(query.side);
            result.suppress_creator_relations = true;
            result.dynamic = snapshot.and_then(|pool| {
                let Some(deck_source) = deck_source else {
                    return Some(pool.clone());
                };
                let Some(branches) = pool.branches.as_ref() else {
                    return (pool.pool_source == Some(deck_source)).then(|| pool.clone());
                };
                let branch = branches
                    .iter()
                    .find(|branch| branch.pool_source == Some(deck_source))?;
                Some(DynamicRelatedVM {
                    kind: pool.kind,
                    cards: branch.cards.clone(),
                    pool_source: branch.pool_source,
                    unknown_count: branch.unknown_count,
                    ..Default::default()
                })
            });
            result.entity_pool_confirmed = deck_source.is_some() && result.dynamic.is_some();
            return true;
        }
        if let Some(pool) = query
            .entity_id
            .and_then(|entity| self.cs.opp_hand.get(&entity))
            .filter(|card| self.projected_opp_hand_card_id(card).is_none())
            .filter(|card| self.confirmed_sideboard_creator(card, card_id))
            .and_then(|_| self.arena_sideboard_related(card_id))
        {
            result.query_side = Some(query.side);
            result.suppress_creator_relations = true;
            result.entity_pool_confirmed = true;
            result.dynamic = Some(pool);
            return true;
        }
        if card_id == crate::card_id::YOGG_ASCENT
            && query
                .entity_id
                .and_then(|id| self.cs.opp_hand.get(&id))
                .is_some_and(|hand| {
                    hand.visible_card_id().is_none()
                        && hand.creator_card_id.as_deref() == Some(card_id)
                })
        {
            result.query_side = Some(query.side);
            result.suppress_creator_relations = true;
            if self.supports_opponent_creator_pool() {
                result.dynamic = query
                    .entity_id
                    .and_then(|id| self.cs.opp_hand.get(&id)?.ascent)
                    .and_then(|ascent| self.ascent_spell_pool(ascent));
                result.entity_pool_confirmed = result.dynamic.is_some();
            }
            return true;
        }
        if card_id == crate::card_id::DEJA_VU {
            if let Some(pool) = query
                .entity_id
                .and_then(|entity| self.cs.opp_hand.get(&entity))
                .and_then(|card| self.confirmed_hand_copy_pool(card))
            {
                result.query_side = Some(query.side);
                result.dynamic = Some(self.hand_copy_related(pool));
                return true;
            }
        }
        if card_id == crate::card_id::MOON_BLESSING {
            if let Some((actor, birth)) = query
                .entity_id
                .and_then(|id| self.cs.opp_hand.get(&id))
                .and_then(|hand| self.confirmed_moon_blessing(hand))
            {
                result.query_side = Some(query.side);
                result.suppress_creator_relations = true;
                result.dynamic = self.moon_blessing_related(actor, birth);
                result.entity_pool_confirmed = result.dynamic.is_some();
                return true;
            }
        }
        if let Some((actor, source, birth)) = query
            .entity_id
            .and_then(|id| self.cs.opp_hand.get(&id))
            .filter(|card| self.projected_opp_hand_card_id(card).is_none())
            .and_then(|card| self.confirmed_public_hand_birth(card))
            .filter(|(_, id, _)| self.display_creator(Some(id)).as_deref() == Some(card_id))
        {
            result.query_side = Some(query.side);
            result.suppress_creator_relations = true;
            result.dynamic = self.public_hand_birth_related(actor, source, birth);
            result.entity_pool_confirmed = result.dynamic.is_some();
            return true;
        }
        if super::elise::is_elise_location(card_id) {
            if let Some(pick) = query
                .entity_id
                .and_then(|entity| self.cs.opp_hand.get(&entity))
                .filter(|hand| hand.visible_card_id().is_none())
                .and_then(|hand| self.confirmed_runic_discovery(hand))
                .filter(|pick| pick.location_id == card_id)
            {
                result.query_side = Some(query.side);
                result.dynamic = self.runic_discovery_related(pick);
                return true;
            }
        }
        if self.cs.my_player_id > 0 {
            if let Some((card, creator, filter)) = query.entity_id.and_then(|entity| {
                let card = self.cs.opp_hand.get(&entity)?;
                let displayed = self.public_hand_creator(entity);
                if self.projected_opp_hand_card_id(card).is_some()
                    || card.opening_coin
                    || card.private_discover_draw(displayed)
                {
                    return None;
                }
                let creator = card
                    .creator_card_id
                    .as_deref()
                    .or(displayed)
                    .or_else(|| self.confirmed_trust_fall(card).map(|_| "WORK_001"))
                    .or_else(|| {
                        self.confirmed_ivory_discovery(card)
                            .map(|pick| pick.source_card.as_str())
                    })?;
                if self.display_creator(Some(creator)).as_deref() != Some(card_id) {
                    return None;
                }
                Some((card, creator, self.shared_creator_filter(creator, entity)?))
            }) {
                result.query_side = Some(query.side);
                let actor = self.confirmed_creator_pool_actor(card, creator);
                if creator == crate::card_id::RITUAL_OF_SUBJUGATION {
                    if let Some(pool) =
                        actor.and_then(|actor| self.ritual_copy_pool(actor, Some(card.entity_id)))
                    {
                        result.dynamic = Some(pool);
                        result.entity_pool_confirmed = true;
                        return true;
                    }
                }
                result.dynamic = if creator == "CATA_614" {
                    card.informant_class
                        .and_then(|klass| self.informant_pool(filter, klass, query.side))
                } else if let Some(race) = actor.and_then(|actor| actor.fools_gold_race) {
                    let mut filter = filter.clone();
                    filter.any = None;
                    filter.race = Some(race.into());
                    self.related_filter_for_birth(creator, &filter, actor)
                } else if let Some(product) =
                    actor.and_then(|actor| actor.emergency_meeting_product)
                {
                    use crate::tracker::session::EmergencyMeetingProduct;
                    let branch = match (product, filter.any.as_deref()) {
                        (EmergencyMeetingProduct::Crewmate, Some([crew, _])) => crew,
                        (EmergencyMeetingProduct::Demon, Some([_, demon])) => demon,
                        _ => filter,
                    };
                    self.related_filter_for_birth(creator, branch, actor)
                } else {
                    self.related_filter_for_birth(creator, filter, actor)
                };
                if let Some(pool) = result.dynamic.as_mut() {
                    if self.confirmed_one_mana_product(card, creator) {
                        for face in candidate_faces(pool) {
                            face.generation_cost = Some(1);
                        }
                    } else if card.pending_discount_source.is_none()
                        && actor.is_some_and(|actor| actor.side == MatchSide::Opp)
                    {
                        if crate::card_id::planted_evidence_discount_active(
                            creator,
                            card.turn,
                            self.cs.game.turn,
                        ) {
                            pool.title_key = Some("pop.spellsDiscountedOnDiscoveryTurn".into());
                        } else if let Some(discount) = self.permanent_generation_discount(creator) {
                            if card.creation_cost_delta == Some(-discount)
                                || matches!(
                                    creator,
                                    crate::card_id::GOLDEN_KOBOLD
                                        | crate::card_id::GOLDEN_KOBOLD_MANAGER
                                )
                            {
                                for face in candidate_faces(pool) {
                                    face.generation_discount = Some(discount);
                                }
                            }
                        }
                    }
                    // Only the enchantment on this hidden product confirms the optional bonus.
                    match self.generated_stats_source(card, creator) {
                        Some("TLC_516") => pool.title_key = Some("pop.weaponPoolAttackTwo".into()),
                        Some("YOG_511") => pool.title_key = Some("pop.weaponPoolPlusOne".into()),
                        Some(source) => {
                            if let Some(bonus) = crate::card_id::discover_stat_bonus(
                                source,
                                self.cs.meta.build_number,
                            ) {
                                for face in candidate_faces(pool) {
                                    face.generation_stat_bonus = Some(bonus);
                                }
                            }
                        }
                        None => {}
                    }
                }
                result.entity_pool_confirmed =
                    creator == crate::card_id::THE_PRIMUS && result.dynamic.is_some();
                result.suppress_creator_relations =
                    result.entity_pool_confirmed || result.dynamic.is_none();
                return true;
            }
        }
        false
    }
}
