//! Resolve a detail request against the current game, controller and exact entity.

use hm_contract::types::{
    AssembleComponentVM, CardDynamicPartVM, CardLiteVM, CardQueryContext, DynamicRelatedBranchVM,
    DynamicRelatedKind, DynamicRelatedVM, HighlightTargetVM, HighlightTargetZone, MatchSide,
};

use super::assemble::Half;
use super::Tracker;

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
    pub equipped_for_us: Vec<CardLiteVM>,
    pub earlier_equipped_for_us: Vec<CardLiteVM>,
    pub given_to_us: Vec<CardLiteVM>,
    pub earlier_given_to_us: Vec<CardLiteVM>,
    pub later_summons: Vec<CardLiteVM>,
    pub deck_casts: Vec<CardLiteVM>,
    pub earlier_deck_casts: Vec<CardLiteVM>,
    pub triggered_deck_casts: Vec<CardLiteVM>,
    pub played_reveals: Vec<CardLiteVM>,
    pub earlier_play_reveals: Vec<CardLiteVM>,
    pub location_reveals: Vec<CardLiteVM>,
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
    pub fn opponent_row_details(
        &self,
        card_id: &str,
        query: Option<&CardQueryContext>,
    ) -> CardRelatedContext {
        if query.is_some_and(|q| q.side == MatchSide::Opp && q.entity_id.is_none())
            && self.has_opponent_row(card_id)
        {
            return self.card_related_context(card_id, query);
        }
        self.card_related_context(card_id, None)
    }

    fn has_opponent_row(&self, card_id: &str) -> bool {
        self.cs.played.opp.contains_key(card_id)
            || self.cs.history.opp_summoned.contains_key(card_id)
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
            result.next_hand_form = self.next_hand_transformation(entity, card_id, side);
            for (source, title) in self.hand_followups(entity, card_id, side) {
                if !result
                    .followup_discovers
                    .iter()
                    .any(|p| p.title_key.as_deref() == Some(title))
                {
                    if let Some(mut pool) = self.dynamic_related_for(source, side, None) {
                        pool.title_key = Some(title.into());
                        result.followup_discovers.push(pool);
                    }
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

    pub(super) fn hand_followups<'a>(
        &'a self,
        entity: i64,
        face: &str,
        side: MatchSide,
    ) -> impl Iterator<Item = (&'static str, &'static str)> + 'a {
        let owner = self.cs.current_player_at_turn;
        let valid = !self.cs.followup_discover_enchants.is_empty()
            && owner > 0
            && self.related_player_id(side) == owner
            && self.cs.game.turn > 0
            && self.supports_opponent_creator_pool()
            && !self.cs.pending_hand_exits.contains(&entity)
            && match side {
                MatchSide::Me => {
                    self.cs
                        .my_hand
                        .get(&entity)
                        .is_some_and(|card| card == face)
                        && self
                            .cs
                            .history
                            .my_hand_enter_turn
                            .get(&entity)
                            .is_some_and(|e| e.turn == self.cs.game.turn)
                }
                MatchSide::Opp => self.cs.opp_hand.get(&entity).is_some_and(|hand| {
                    hand.turn == self.cs.game.turn
                        && self.projected_opp_hand_card_id(hand) == Some(face)
                }),
            };
        self.cs
            .followup_discover_enchants
            .iter()
            .filter_map(move |(id, controller)| {
                if !valid || *controller != owner {
                    return None;
                }
                let enchant = self.cs.ench_cards.get(id)?;
                let parent = *self.cs.ench_parent.get(id)?;
                // Fireheart's player enchant points at the awarded hand entity in NUM_1
                // (88998, entities 135 -> 132 and 141 -> 137). A creator alone is insufficient.
                (parent == entity
                    || (enchant == "SCH_507e" && self.cs.script_data_num1.get(id) == Some(&entity)))
                .then(|| crate::card_id::followup_discover(enchant))
                .flatten()
            })
    }

    /// The current face keeps its printed effect. A live shifting enchantment on this
    /// exact hand entity supplies a separate preview for the owner's next turn.
    fn next_hand_transformation(
        &self,
        entity: i64,
        face: &str,
        side: MatchSide,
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
        let source = self.attached_hand_shift(entity, side)?;
        if crate::card_id::strip_set_prefix(face) == source {
            return None;
        }
        if let Some(mirror) = crate::events::HandMirror::from_card(source) {
            return self.current_mirror_pool(mirror, target);
        }
        if !self.supports_opponent_creator_pool() {
            return None;
        }
        let mut pool = self.dynamic_related_for(source, side, None)?;
        let title = match source {
            "WON_026" => "pop.nextHandPoisonous",
            "WON_039" => "pop.nextHandSpellDamage",
            "WON_077" => "pop.nextHandStealth",
            _ => "pop.nextHandTransformation",
        };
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

    fn resolve_opp_hand_special_context(
        &self,
        card_id: &str,
        query: &CardQueryContext,
        result: &mut CardRelatedContext,
    ) -> bool {
        if query.side != MatchSide::Opp {
            return false;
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
                            _ => "pop.shiftingHandForms",
                        }
                        .into(),
                    );
                    result.entity_pool_confirmed = true;
                }
            }
            return true;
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
                result.dynamic = if creator == "CATA_614" {
                    card.informant_class
                        .and_then(|klass| self.informant_pool(filter, klass, query.side))
                } else {
                    let actor = self.confirmed_creator_pool_actor(card, creator);
                    self.related_filter_for_birth(creator, filter, actor)
                };
                result.suppress_creator_relations = result.dynamic.is_none();
                return true;
            }
        }
        false
    }

    fn populate_opp_played_history<'a>(
        &'a self,
        card_id: &str,
        played_row: bool,
        last_play: Option<&'a super::session::OppPlay>,
        choice_rule: Option<([&'static str; 2], &'static str)>,
        result: &mut CardRelatedContext,
    ) -> (
        Option<&'a super::session::PlayedPoolEvidence>,
        Option<&'a str>,
    ) {
        if let Some(ready) = last_play.and_then(|play| play.excavated_twice) {
            result.condition_note = Some(hm_contract::presentation::UiText::key(if ready {
                "pop.excavatedTwiceAtPlay"
            } else {
                "pop.excavationShortAtPlay"
            }));
        }
        let mut played_pool = last_play.and_then(|play| {
            self.cs
                .history
                .opp_play_pools
                .get(&(play.entity_id, play.seq?))
        });
        let chosen = last_play.and_then(|play| {
            play.choose_one_face.as_deref().or_else(|| {
                let (options, _) = choice_rule?;
                options.get(usize::from(play.choose_one_index?)).copied()
            })
        });
        // A combined effect can create a card even with the other option selected.
        // In that case the product is confirmed, but a single selected face would mislead.
        let conflicting_choice = played_pool.is_some()
            && choice_rule
                .zip(chosen)
                .is_some_and(|((_, generates), face)| face != generates);
        if !conflicting_choice {
            result.played_choice = chosen
                .and_then(|id| self.cards.get_by_alias(id))
                .map(|face| face.to_lite());
        }
        let last = last_play.and_then(|play| Some((play.entity_id, play.seq?)));
        if let Some((latest_entity, latest_seq)) = last {
            self.populate_opp_play_outcomes(card_id, latest_entity, latest_seq, result);
        }
        if played_row {
            self.populate_opp_played_row_pools(card_id, last, &mut played_pool, result);
        }
        (played_pool, chosen)
    }

    fn populate_opp_play_outcomes(
        &self,
        card_id: &str,
        latest_entity: i64,
        latest_seq: std::num::NonZeroI64,
        result: &mut CardRelatedContext,
    ) {
        if matches!(card_id, "TLC_514" | "EDR_882") {
            for (&(entity, seq), outcomes) in &self.cs.history.opp_shuffle_choices {
                let (selected, shuffled) = if (entity, seq) == (latest_entity, latest_seq) {
                    (&mut result.discover_selected, &mut result.discover_shuffled)
                } else if seq < latest_seq {
                    (
                        &mut result.earlier_discover_selected,
                        &mut result.earlier_discover_shuffled,
                    )
                } else {
                    continue;
                };
                for outcome in outcomes
                    .values()
                    .filter(|outcome| outcome.source == card_id)
                {
                    selected.extend(
                        self.cards
                            .get_by_alias(&outcome.selected)
                            .map(|c| c.to_lite()),
                    );
                    shuffled.extend(
                        outcome
                            .shuffled
                            .iter()
                            .filter_map(|id| self.cards.get_by_alias(id))
                            .map(|c| c.to_lite()),
                    );
                }
            }
        }
        if card_id == "DEEP_999t3" {
            for (&key, batches) in &self.cs.history.pillar_hands {
                let destination = if key == (latest_entity, latest_seq) {
                    &mut result.played_reveals
                } else if key.1 < latest_seq {
                    &mut result.earlier_play_reveals
                } else {
                    continue;
                };
                destination.extend(
                    batches
                        .values()
                        .flatten()
                        .filter_map(|id| self.cards.get_by_alias(id))
                        .map(|card| card.to_lite()),
                );
            }
        }
        for ((entity, seq), record) in &self.cs.history.opp_play_products {
            if record.source != card_id {
                continue;
            }
            let (summons, equips, received, our_equips) =
                if (*entity, *seq) == (latest_entity, latest_seq) {
                    (
                        &mut result.played_summons,
                        &mut result.played_equips,
                        &mut result.given_to_us,
                        &mut result.equipped_for_us,
                    )
                } else if *seq < latest_seq {
                    (
                        &mut result.earlier_play_summons,
                        &mut result.earlier_play_equips,
                        &mut result.earlier_given_to_us,
                        &mut result.earlier_equipped_for_us,
                    )
                } else {
                    continue;
                };
            summons.extend(record.minions.values().filter_map(|minion| {
                let mut card = self.cards.get_by_alias(&minion.card_id)?.to_lite();
                card.attack = minion.attack;
                card.health = minion.health;
                Some(card)
            }));
            equips.extend(
                record
                    .weapons
                    .values()
                    .filter_map(|id| self.cards.get_by_alias(id))
                    .map(|card| card.to_lite()),
            );
            our_equips.extend(
                record
                    .equipped_for_us
                    .values()
                    .filter_map(|id| self.cards.get_by_alias(id))
                    .map(|card| card.to_lite()),
            );
            received.extend(
                record
                    .given_to_us
                    .values()
                    .filter_map(|id| self.cards.get_by_alias(id))
                    .map(|card| card.to_lite()),
            );
        }
    }

    fn populate_opp_played_row_pools<'a>(
        &'a self,
        card_id: &str,
        last: Option<(i64, std::num::NonZeroI64)>,
        played_pool: &mut Option<&'a super::session::PlayedPoolEvidence>,
        result: &mut CardRelatedContext,
    ) {
        if let Some((_, latest_seq)) = last {
            if card_id == crate::card_id::RUNIC_ADORNMENT
                || crate::card_id::tripwire_product(card_id).is_some()
            {
                for (key, casts) in &self.cs.history.opp_shuffled_spell_casts {
                    let destination = if last == Some(*key) {
                        &mut result.deck_casts
                    } else if key.1 < latest_seq {
                        &mut result.earlier_deck_casts
                    } else {
                        continue;
                    };
                    destination.extend(
                        casts
                            .values()
                            .filter(|cast| cast.source_card_id == card_id)
                            .filter_map(|cast| self.cards.get_by_alias(&cast.card_id))
                            .map(|card| card.to_lite()),
                    );
                }
            }
        }
        result.later_summons = self
            .cs
            .history
            .opp_later_summons
            .values()
            .filter(|summons| {
                summons.source == card_id
                    && summons
                        .effect
                        .location
                        .as_ref()
                        .is_none_or(crate::events::LocationActivation::is_confirmed)
            })
            .flat_map(|summons| summons.cards.values())
            .filter_map(|id| self.cards.get_by_alias(id))
            .map(|card| card.to_lite())
            .collect();
        let mut latest_effect = None;
        for (&key, evidence) in &self.cs.history.opp_play_pools {
            self.collect_opp_play_pool_evidence(
                card_id,
                key,
                evidence,
                last,
                &mut latest_effect,
                result,
            );
        }
        *played_pool = played_pool.or_else(|| latest_effect.map(|(_, evidence)| evidence));
    }

    fn collect_opp_play_pool_evidence<'a>(
        &'a self,
        card_id: &str,
        (entity, seq): (i64, std::num::NonZeroI64),
        evidence: &'a super::session::PlayedPoolEvidence,
        last: Option<(i64, std::num::NonZeroI64)>,
        latest_effect: &mut Option<(std::num::NonZeroI64, &'a super::session::PlayedPoolEvidence)>,
        result: &mut CardRelatedContext,
    ) {
        use super::session::{CreatorPoolAction, PlayedPoolEvidence};
        let is_latest = last == Some((entity, seq));
        let is_earlier = last.is_some_and(|(_, latest)| seq < latest);
        match evidence {
            PlayedPoolEvidence::Alarashi { forms, .. } => {
                if crate::card_id::strip_set_prefix(card_id) == crate::card_id::ALARASHI {
                    let target = if is_latest {
                        &mut result.played_reveals
                    } else if is_earlier {
                        &mut result.earlier_play_reveals
                    } else {
                        return;
                    };
                    target.extend(forms.values().filter_map(|form| {
                        let mut face = self
                            .cards
                            .get_by_alias(form.revealed.as_deref()?)?
                            .to_lite();
                        face.retained_cost = form.cost;
                        Some(face)
                    }));
                }
            }
            PlayedPoolEvidence::HandTransforms {
                effect, revealed, ..
            } => {
                if effect.card_id() == crate::card_id::strip_set_prefix(card_id) && is_earlier {
                    result.earlier_play_reveals.extend(
                        revealed
                            .values()
                            .filter_map(|id| self.cards.get_by_alias(id))
                            .map(|card| card.to_lite()),
                    );
                }
            }
            PlayedPoolEvidence::Scion { revealed, .. }
                if card_id == crate::card_id::SCION_OF_INSIGHT =>
            {
                self.push_play_reveals(revealed.values(), is_latest, is_earlier, result);
            }
            PlayedPoolEvidence::Attacks {
                source, revealed, ..
            } if crate::card_id::attack_pool_creator(card_id) == Some(*source) => {
                self.push_play_reveals(revealed.values(), is_latest, is_earlier, result);
            }
            PlayedPoolEvidence::HandCopy { revealed, .. }
                if crate::card_id::strip_set_prefix(card_id) == crate::card_id::DEJA_VU =>
            {
                self.push_play_reveals(revealed.values(), is_latest, is_earlier, result);
            }
            PlayedPoolEvidence::Amalgam { revealed, .. }
                if crate::card_id::strip_set_prefix(card_id)
                    == crate::card_id::AMALGAM_OF_THE_DEEP =>
            {
                self.push_play_reveals(revealed.values(), is_latest, is_earlier, result);
            }
            PlayedPoolEvidence::FinsCopies(copies)
                if card_id == crate::card_id::FINS_BEYOND_TIME =>
            {
                self.push_play_reveals(copies.values(), is_latest, is_earlier, result);
            }
            PlayedPoolEvidence::BoardCopies(copies) => {
                if crate::card_id::strip_set_prefix(card_id)
                    == crate::card_id::SHATTERED_REFLECTIONS
                    && is_earlier
                {
                    result.earlier_play_reveals.extend(
                        copies
                            .iter()
                            .filter_map(|(_, id)| self.cards.get_by_alias(id))
                            .map(|card| card.to_lite()),
                    );
                }
            }
            PlayedPoolEvidence::DeckCast {
                source,
                action,
                revealed,
            } if source == card_id => {
                let destination = if matches!(action, crate::events::DeckCastAction::Trigger(_)) {
                    Some(&mut result.triggered_deck_casts)
                } else if is_latest {
                    Some(&mut result.deck_casts)
                } else if is_earlier {
                    Some(&mut result.earlier_deck_casts)
                } else {
                    None
                };
                if let Some(destination) = destination {
                    destination.extend(
                        revealed
                            .values()
                            .filter_map(|id| self.cards.get_by_alias(id))
                            .map(|card| card.to_lite()),
                    );
                }
            }
            PlayedPoolEvidence::Creator { actor, revealed }
            | PlayedPoolEvidence::Breakout { actor, revealed }
                if matches!(evidence, PlayedPoolEvidence::Creator { .. }) || is_earlier =>
            {
                if card_id == crate::card_id::ASTROBIOLOGIST {
                    if let Some(parent_play) = actor.astrobiologist_play {
                        let destination = if last == Some(parent_play) {
                            &mut result.played_reveals
                        } else if last.is_some_and(|(_, latest)| parent_play.1 < latest) {
                            &mut result.earlier_play_reveals
                        } else {
                            return;
                        };
                        destination.extend(
                            revealed
                                .values()
                                .filter_map(|id| self.cards.get_by_alias(id))
                                .filter(|card| card.card_type.as_deref() == Some("SPELL"))
                                .map(|card| card.to_lite()),
                        );
                        return;
                    }
                }
                if actor.displayed_source_card_id.as_deref() != Some(card_id) {
                    return;
                }
                let selections = self.cs.history.opp_shuffle_choices.get(&(entity, seq));
                let cards = revealed
                    .iter()
                    .filter(|(child, id)| {
                        let in_public_pair = card_id == "DEEP_999t3"
                            && self
                                .cs
                                .history
                                .pillar_hands
                                .get(&(entity, seq))
                                .is_some_and(|batches| {
                                    batches.keys().any(|hand| hand.contains(child))
                                });
                        !in_public_pair
                            && !selections.and_then(|batch| batch.get(*child)).is_some_and(
                                |outcome| {
                                    outcome.source == card_id
                                        && outcome.selected.as_str() == id.as_str()
                                },
                            )
                    })
                    .filter_map(|(_, id)| self.cards.get_by_alias(id))
                    .map(|card| {
                        let mut face = card.to_lite();
                        face.generation_cost =
                            crate::card_id::generates_one_mana_cards(card_id).then_some(1);
                        if actor.side == MatchSide::Opp {
                            face.generation_discount =
                                crate::card_id::permanent_generation_discount(card_id).or_else(
                                    || {
                                        (crate::card_id::discounts_only_casters_gift(card_id)
                                            && matches!(
                                                actor.action,
                                                Some(CreatorPoolAction::Play(_))
                                            ))
                                        .then_some(2)
                                    },
                                );
                        }
                        face
                    });
                match actor.action.as_ref() {
                    Some(CreatorPoolAction::Location(activation)) if activation.is_confirmed() => {
                        result.location_reveals.extend(cards);
                    }
                    Some(
                        CreatorPoolAction::Trigger(_) | CreatorPoolAction::SecretTrigger { .. },
                    ) => {
                        result.trigger_reveals.extend(cards);
                    }
                    Some(CreatorPoolAction::Play(_)) if is_latest => {
                        result.played_reveals.extend(cards);
                        return;
                    }
                    Some(CreatorPoolAction::Play(_)) if is_earlier => {
                        result.earlier_play_reveals.extend(cards);
                        return;
                    }
                    _ => return,
                }
                if latest_effect.is_none_or(|(latest, _)| seq > latest) {
                    *latest_effect = Some((seq, evidence));
                }
            }
            _ => {}
        }
    }

    fn push_play_reveals<'a>(
        &self,
        ids: impl Iterator<Item = &'a String>,
        is_latest: bool,
        is_earlier: bool,
        result: &mut CardRelatedContext,
    ) {
        let target = if is_latest {
            &mut result.played_reveals
        } else if is_earlier {
            &mut result.earlier_play_reveals
        } else {
            return;
        };
        target.extend(
            ids.filter_map(|id| self.cards.get_by_alias(id))
                .map(|card| card.to_lite()),
        );
    }

    fn resolve_special_entity_detail(
        &self,
        card_id: &str,
        query: &CardQueryContext,
        effect_entity: Option<i64>,
        played_pool: Option<&super::session::PlayedPoolEvidence>,
        result: &mut CardRelatedContext,
    ) -> bool {
        if super::carress::tracks_spell_schools(card_id) {
            if let Some(held) = query.entity_id.filter(|entity| {
                self.identified_hand_cards(query.side)
                    .iter()
                    .any(|(id, face)| id == entity && *face == card_id)
            }) {
                if card_id == "VAC_449" {
                    result.dynamic = self.carress_forms(held);
                    result.suppress_static_tokens = result.dynamic.is_some();
                } else {
                    use hm_contract::presentation::UiText;
                    let seen = self
                        .cs
                        .held_school_spells
                        .get(&held)
                        .map_or(&[][..], Vec::as_slice);
                    result.condition_note = Some(if seen.len() >= 2 {
                        UiText::key(if card_id == "BE_171" {
                            "pop.primusReady"
                        } else {
                            "pop.scholarReady"
                        })
                    } else {
                        UiText::with_vars(
                            "pop.schoolsObserved",
                            [("n", UiText::raw(seen.len().to_string()))],
                        )
                    });
                    if !seen.is_empty() {
                        result.dynamic = Some(DynamicRelatedVM {
                            kind: DynamicRelatedKind::Affected,
                            title_key: Some("pop.heldSchoolSpells".into()),
                            cards: seen
                                .iter()
                                .filter_map(|(_, id)| self.cards.get_by_alias(id))
                                .map(|card| card.to_lite())
                                .collect(),
                            ..Default::default()
                        });
                    }
                }
                self.attach_highlight(result, Some(held));
                return true;
            }
        }
        if card_id == crate::card_id::NAGALING {
            result.dynamic = effect_entity
                .and_then(|entity| self.cs.nagaling_spells.get(&entity))
                .and_then(|dbf| self.cards.get_by_dbf(*dbf))
                .filter(|card| card.card_type.as_deref() == Some("SPELL"))
                .map(|spell| DynamicRelatedVM {
                    kind: DynamicRelatedKind::Genpool,
                    title_key: Some("pop.pool_nagalingSpell".into()),
                    cards: vec![spell.to_lite()],
                    ..DynamicRelatedVM::default()
                });
            return true;
        }
        if let Some(entity) = query.entity_id {
            let choice = self.live_assemble_choice(entity).is_some()
                || self
                    .cs
                    .discover
                    .as_ref()
                    .is_some_and(|d| d.cards.iter().any(|c| c.entity_id == entity));
            result.assemble = self.assembled_text(entity, card_id).or_else(|| {
                choice
                    .then(|| self.assemble_choice_text(entity, card_id))
                    .flatten()
            });
            // Any half that is not the entity's own (a donor dbf, an open slot or an
            // invalid value) needs the assembled relations; the printed card's static
            // relations cannot answer for it. Invalid halves resolve to nothing there.
            if self
                .detail_assembled_halves(entity)
                .is_some_and(|halves| halves.map(Half::of) != [Half::Own, Half::Own])
            {
                self.resolve_assembled_relations(card_id, query, None, result);
                self.attach_highlight(result, query.entity_id);
                return true;
            }
        }
        // Unreviewed overrides fall through to the printed card's own pools.
        if self
            .rules
            .assemble()
            .filter(|r| r.relations_reviewed(card_id))
            .and_then(|r| r.relation_override(card_id))
            .is_some_and(|r| r.halves.iter().any(|half| !half.is_empty()))
        {
            self.resolve_assembled_relations(card_id, query, played_pool, result);
            // An ordinary printed card still owns its normal static relationships.
            result.effect_id = Some(card_id.to_owned());
            self.attach_highlight(result, query.entity_id);
            return true;
        }
        false
    }

    fn resolve_live_card_dynamic(
        &self,
        id: &str,
        ctx: &LiveDynamicCtx<'_>,
    ) -> Option<DynamicRelatedVM> {
        let base_id = crate::card_id::strip_set_prefix(id);
        if base_id == "WW_432"
            && ctx
                .last_play
                .is_some_and(|play| play.excavated_twice == Some(false))
        {
            return None;
        }
        if base_id == crate::card_id::CHAINBREAKER_HOGGER && ctx.played_row {
            return self.dynamic_related_for(id, ctx.query.side, Some(ctx.last_play?.entity_id));
        }
        if base_id == crate::card_id::AMALGAM_OF_THE_DEEP && ctx.query.side == MatchSide::Me {
            let entity = ctx.query.entity_id?;
            self.cs
                .minions_in_play
                .get(&entity)
                .filter(|minion| minion.controller == self.cs.my_player_id)?;
            let play = self.cs.history.my_amalgam_plays.get(&entity)?;
            return self.amalgam_related(
                id,
                ctx.query.side,
                &play.hero,
                play.targets.iter().map(String::as_str),
            );
        }
        if let Some(pool) = ctx
            .last_play
            .and_then(|play| self.played_generation_history(id, play))
        {
            return Some(pool);
        }
        if base_id == crate::card_id::DEJA_VU {
            if let Some(pool) = ctx
                .last_play
                .and_then(|play| self.played_hand_copy_history(play))
            {
                return Some(pool);
            }
        }
        if let Some(evidence) = ctx.played_pool {
            return self.played_pool_related(id, evidence);
        }
        // Each of these spells has one generating option. A received card above
        // also covers combined effects, even when no single option was logged.
        if ctx.played_row
            && ctx
                .choice_rule
                .is_some_and(|(_, generates)| ctx.chosen != Some(generates))
        {
            return None;
        }
        // A brawl can supply its own generation catalog even when its format tag says Wild.
        if ctx.played_row
            && hm_contract::game_type::GameType::TavernBrawl.is(self.cs.meta.game_type.as_deref())
            && ctx.last_play.is_some_and(|play| {
                self.observed_creator_filter(id, play.entity_id).is_some()
                    && self.shared_creator_filter(id, play.entity_id).is_none()
            })
        {
            return None;
        }
        // A later equipment change cannot establish an earlier battlecry.
        if base_id == crate::card_id::BLOODSCALP_STRATEGIST
            && (ctx.played_row
                || self
                    .weapon_slot(self.related_player_id(ctx.query.side))
                    .flatten()
                    .is_none())
        {
            return None;
        }
        if ctx.played_row
            && (crate::card_id::attack_pool_creator(base_id).is_some()
                || matches!(
                    base_id,
                    "JAIL_327"
                        | "JAIL_516"
                        | "JAIL_379"
                        | "BE_251"
                        | "JAIL_377"
                        | "TTN_485"
                        | "RLK_545"
                )
                || matches!(
                    base_id,
                    crate::card_id::DEJA_VU
                        | "CATA_614"
                        | "UNG_032"
                        | "JAIL_434"
                        | crate::card_id::BREAKOUT_ARCHITECT
                )
                || matches!(
                    base_id,
                    crate::card_id::NIGHTMARE_FUEL
                        | crate::card_id::ECTOPLASM
                        | crate::card_id::CHATTY_MACAW
                        | crate::card_id::SHATTERED_REFLECTIONS
                        | crate::card_id::SANDS_OF_TIME
                        | crate::card_id::CHRONO_LORD_EPOCH
                        | crate::card_id::RAITH_VAN_GEIST
                )
                || crate::card_id::is_deck_generation_source(base_id)
                || crate::card_id::discovers_at_remaining_mana(id))
        {
            return None;
        }
        if ctx.query.side == MatchSide::Opp
            && matches!(
                id,
                crate::card_id::ELEMENTAL_OF_MADNESS | crate::card_id::ALAKIR_LORD_OF_STORMS
            )
        {
            if let Some(source) = ctx.effect_entity {
                let mut attacks = self.cs.opp_hand.values().filter_map(|card| {
                    let pick = self.confirmed_attack_pool_pick(card)?;
                    (pick.source_entity == source
                        && pick.creator == id
                        && card.card_id.as_deref().is_none_or(str::is_empty))
                    .then_some((pick.attack, &card.generation_hero))
                });
                if let Some((attack, class)) = attacks.next() {
                    // One source can trigger twice with different snapshots.
                    // Those are shown separately on the generated hand slots.
                    if attacks.all(|other| other == (attack, class)) {
                        return attack.and_then(|attack| {
                            self.attack_generated_pool(id, attack, ctx.query.side, class)
                        });
                    }
                    return None;
                }
                if self.cs.minions_in_play.contains_key(&source) {
                    return None;
                }
            }
        }
        self.dynamic_related_inner(
            id,
            ctx.query.side,
            ctx.effect_entity,
            !ctx.played_row && ctx.query.entity_id.is_some(),
        )
    }

    fn forged_detail_pool(&self, mut pool: DynamicRelatedVM) -> Option<DynamicRelatedVM> {
        let replace = |cards: &mut Vec<hm_contract::types::CardLiteVM>| {
            cards.retain_mut(|card| {
                let Some(forged) = self.forged_card(&card.card_id) else {
                    return false;
                };
                *card = forged.to_lite();
                true
            });
        };
        pool.unknown_count = None;
        if let Some(branches) = &mut pool.branches {
            branches.retain_mut(|branch| {
                replace(&mut branch.cards);
                branch.unknown_count = None;
                !branch.cards.is_empty()
            });
            let first = branches.first()?;
            pool.cards.clone_from(&first.cards);
            pool.pool_source = first.pool_source;
        } else {
            replace(&mut pool.cards);
        }
        (!pool.cards.is_empty()).then_some(pool)
    }

    /// The local offer is exact for this action, regardless of the season pool.
    fn observed_choices(&self, id: &str, query: &CardQueryContext) -> Option<DynamicRelatedVM> {
        if query.side != MatchSide::Me
            || !(hm_contract::game_type::is_arena_type(self.cs.meta.game_type.as_deref())
                || self.supports_opponent_creator_pool())
        {
            return None;
        }
        let entity = query.entity_id.filter(|entity| *entity > 0)?;
        let player = self.local_player_id()?;
        let choice = self.cs.discover.as_ref().filter(|choice| {
            choice.player_id == Some(player)
                && ((choice.source_entity_id == Some(entity)
                    && choice.source_card_id.as_deref() == Some(id))
                    || (choice.originating_entity_id == Some(entity)
                        && choice.originating_card_id.as_deref() == Some(id)))
                && !choice.cards.is_empty()
        })?;
        let cards: Vec<_> = choice
            .cards
            .iter()
            .filter_map(|option| {
                self.cards
                    .get_by_alias(option.displayed_card().1)
                    .map(|card| card.to_lite())
            })
            .collect();
        let unknown = choice.cards.len() - cards.len();
        // Keep the actual choices in cards. Each branch shows the two faces of one offer.
        let branches = choice
            .cards
            .iter()
            .any(|option| option.offered_gift().is_some())
            .then(|| {
                choice
                    .cards
                    .iter()
                    .enumerate()
                    .map(|(index, option)| {
                        let mut faces = Vec::with_capacity(2);
                        let mut missing = 0;
                        for id in std::iter::once(option.displayed_card().1)
                            .chain(option.offered_gift().map(|(_, gift_id)| gift_id))
                        {
                            if let Some(card) = self.cards.get_by_alias(id) {
                                faces.push(card.to_lite());
                            } else {
                                missing += 1;
                            }
                        }
                        DynamicRelatedBranchVM {
                            label: format!("observedChoice:{}", index + 1),
                            cards: faces,
                            unknown_count: (missing > 0).then_some(missing),
                            ..Default::default()
                        }
                    })
                    .collect()
            });
        Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            title_key: Some("pop.arenaObservedChoices".into()),
            cards,
            branches,
            unknown_count: (unknown > 0).then_some(unknown as i64),
            ..DynamicRelatedVM::default()
        })
    }

    /// Show ammunition on the weapon itself. A hidden card created by it returns
    /// from the creator query above with only its own generation pool.
    fn attach_tiny_pal_ammunition(&self, id: &str, dynamic: &mut Option<DynamicRelatedVM>) {
        const AMMO: [&str; 4] = ["JAIL_458t1", "JAIL_458t2", "JAIL_458t3", "JAIL_458t4"];
        const AMMO_LABEL: &str = "TINY_PAL_AMMO";
        let id = crate::card_id::strip_set_prefix(id);
        if id != "JAIL_458" && !AMMO.contains(&id) {
            return;
        }
        let cards: Vec<_> = AMMO
            .into_iter()
            .filter(|ammo| *ammo != id)
            .filter_map(|ammo| self.cards.get(ammo).map(|card| card.to_lite()))
            .collect();
        if cards.is_empty() {
            return;
        }
        let generated_label = match id {
            "JAIL_458t3" => "TINY_PAL_SUMMON",
            _ => "TINY_PAL_BATTLECRY",
        };
        if let Some(pool) = dynamic.as_mut() {
            let branches = pool.branches.get_or_insert_with(|| {
                vec![DynamicRelatedBranchVM {
                    label: generated_label.into(),
                    cards: std::mem::take(&mut pool.cards),
                    pool_source: pool.pool_source,
                    unknown_count: pool.unknown_count.take(),
                }]
            });
            branches.push(DynamicRelatedBranchVM {
                label: AMMO_LABEL.into(),
                cards,
                pool_source: None,
                unknown_count: None,
            });
        } else {
            *dynamic = Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Genpool,
                title_key: Some(format!("pop.pool_{AMMO_LABEL}")),
                cards,
                ..DynamicRelatedVM::default()
            });
        }
    }

    fn played_generation_history(
        &self,
        id: &str,
        play: &super::session::OppPlay,
    ) -> Option<DynamicRelatedVM> {
        use super::session::PlayedPoolEvidence;
        use std::collections::BTreeSet;

        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        enum Condition<'a> {
            Attack(i64, &'a super::session::GenerationHero),
            Runes(u8, &'a super::session::GenerationHero),
        }
        let id = crate::card_id::strip_set_prefix(id);
        if crate::card_id::attack_pool_creator(id).is_none()
            && id != crate::card_id::SCION_OF_INSIGHT
        {
            return None;
        }
        let seq = play.seq?;
        let mut latest = BTreeSet::new();
        let mut earlier = BTreeSet::new();
        for (&(entity, evidence_seq), evidence) in &self.cs.history.opp_play_pools {
            let destination = if (entity, evidence_seq) == (play.entity_id, seq) {
                &mut latest
            } else if evidence_seq < seq {
                &mut earlier
            } else {
                continue;
            };
            match evidence {
                PlayedPoolEvidence::Attacks { source, values, .. } if *source == id => {
                    destination
                        .extend(values.iter().map(|(n, class)| Condition::Attack(*n, class)));
                }
                PlayedPoolEvidence::Scion { picks, .. }
                    if id == crate::card_id::SCION_OF_INSIGHT =>
                {
                    destination.extend(
                        picks
                            .values()
                            .map(|(class, mask)| Condition::Runes(*mask, class)),
                    );
                }
                _ => {}
            }
        }
        earlier.retain(|condition| !latest.contains(condition));
        if earlier.is_empty() && latest.len() <= 1 {
            return None;
        }

        let mut current_cards = Vec::new();
        let mut branches = Vec::new();
        for (period, conditions) in [("latest", latest), ("earlier", earlier)] {
            let mut groups = std::collections::BTreeMap::new();
            for condition in conditions {
                let (kind, value, pool) = match condition {
                    Condition::Attack(n, class) => (
                        "Attack",
                        n,
                        self.attack_generated_pool(id, n, MatchSide::Opp, class),
                    ),
                    Condition::Runes(mask, class) => (
                        "Runes",
                        i64::from(mask),
                        self.scion_rune_pool(MatchSide::Opp, class, mask),
                    ),
                };
                let Some(pool) = pool.filter(|pool| !pool.cards.is_empty()) else {
                    continue;
                };
                let group = groups
                    .entry(value)
                    .or_insert_with(|| DynamicRelatedBranchVM {
                        label: format!("{period}{kind}:{value}"),
                        cards: Vec::new(),
                        pool_source: pool.pool_source,
                        unknown_count: pool.unknown_count,
                    });
                group.cards.extend(pool.cards);
            }
            for mut group in groups.into_values() {
                let mut seen = std::collections::HashSet::new();
                group.cards.retain(|card| seen.insert(card.card_id.clone()));
                if period == "latest" {
                    current_cards.extend(group.cards.iter().cloned());
                }
                branches.push(group);
            }
        }
        let mut seen = std::collections::HashSet::new();
        current_cards.retain(|card| seen.insert(card.card_id.clone()));
        (!branches.is_empty()).then_some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            cards: current_cards,
            branches: Some(branches),
            ..DynamicRelatedVM::default()
        })
    }

    fn played_hand_copy_history(&self, play: &super::session::OppPlay) -> Option<DynamicRelatedVM> {
        use super::session::PlayedPoolEvidence;

        let seq = play.seq?;
        let mut earlier: Vec<_> = self
            .cs
            .history
            .opp_play_pools
            .iter()
            .filter_map(|(&(_, recorded_seq), evidence)| match evidence {
                PlayedPoolEvidence::HandCopy { pool, .. } if recorded_seq < seq => {
                    Some((recorded_seq, pool))
                }
                _ => None,
            })
            .collect();
        if earlier.is_empty() {
            return None;
        }
        earlier.sort_unstable_by_key(|(recorded_seq, _)| std::cmp::Reverse(*recorded_seq));

        let latest = self.cs.history.opp_play_pools.get(&(play.entity_id, seq));
        let mut result = match latest {
            Some(PlayedPoolEvidence::HandCopy { pool, .. }) => self.hand_copy_related(pool),
            _ => DynamicRelatedVM {
                kind: DynamicRelatedKind::Genpool,
                ..DynamicRelatedVM::default()
            },
        };
        let mut branches = Vec::with_capacity(earlier.len() + 1);
        if !result.cards.is_empty() || result.unknown_count.is_some() {
            branches.push(DynamicRelatedBranchVM {
                label: "latestHandCopy".to_owned(),
                cards: result.cards.clone(),
                pool_source: result.pool_source,
                unknown_count: result.unknown_count,
            });
        }
        for (index, (_, pool)) in earlier.into_iter().enumerate() {
            let pool = self.hand_copy_related(pool);
            branches.push(DynamicRelatedBranchVM {
                label: format!("earlierHandCopy:{}", index + 1),
                cards: pool.cards,
                pool_source: pool.pool_source,
                unknown_count: pool.unknown_count,
            });
        }
        result.branches = Some(branches);
        Some(result)
    }

    pub(super) fn played_pool_related(
        &self,
        id: &str,
        evidence: &super::session::PlayedPoolEvidence,
    ) -> Option<DynamicRelatedVM> {
        use super::session::PlayedPoolEvidence;

        match evidence {
            PlayedPoolEvidence::HandTransforms {
                effect,
                hero,
                targets,
                revealed,
            } => {
                if crate::card_id::strip_set_prefix(id) != effect.card_id() {
                    return None;
                }
                self.played_hand_transforms(*effect, hero, targets, revealed)
            }
            PlayedPoolEvidence::Scion { picks, .. } => {
                if id != crate::card_id::SCION_OF_INSIGHT {
                    return None;
                }
                let choices: std::collections::BTreeSet<_> = picks.values().collect();
                let mut pools = choices
                    .into_iter()
                    .filter_map(|(class, mask)| self.scion_rune_pool(MatchSide::Opp, class, *mask));
                let mut pool = pools.next()?;
                pool.cards.extend(pools.flat_map(|other| other.cards));
                let mut seen = std::collections::HashSet::new();
                pool.cards.retain(|card| seen.insert(card.card_id.clone()));
                Some(pool)
            }
            PlayedPoolEvidence::Attacks { source, values, .. } => {
                let id = crate::card_id::strip_set_prefix(id);
                if *source != id {
                    return None;
                }
                let mut pools = values.iter().filter_map(|(attack, class)| {
                    self.attack_generated_pool(id, *attack, MatchSide::Opp, class)
                });
                let mut pool = pools.next()?;
                pool.cards.extend(pools.flat_map(|next| next.cards));
                let mut seen = std::collections::HashSet::new();
                pool.cards.retain(|card| seen.insert(card.card_id.clone()));
                Some(pool)
            }
            PlayedPoolEvidence::HandCopy { pool, .. } => Some(self.hand_copy_related(pool)),
            PlayedPoolEvidence::ZephrysTours(tours) => self.zephrys_tours_related(tours),
            PlayedPoolEvidence::Amalgam { play, .. } => self.amalgam_related(
                id,
                MatchSide::Opp,
                &play.hero,
                play.targets.iter().map(String::as_str),
            ),
            PlayedPoolEvidence::FinsCopies(_) => self.dynamic_related_for(id, MatchSide::Opp, None),
            PlayedPoolEvidence::RebornAtBattlecry(ids) => {
                let cards: Vec<_> = ids
                    .iter()
                    .filter_map(|id| self.cards.get_by_alias(id))
                    .map(|card| card.to_lite())
                    .collect();
                (!cards.is_empty()).then(|| DynamicRelatedVM {
                    kind: DynamicRelatedKind::Genpool,
                    title_key: Some("pop.raithAtBattlecry".into()),
                    cards,
                    ..Default::default()
                })
            }
            PlayedPoolEvidence::CheeseCost(cost) => {
                if !self.supports_opponent_creator_pool() {
                    return None;
                }
                let mut filter = self.rules.gen_pool_of(id)?.clone();
                filter.cost_state = None;
                filter.cost = Some(*cost);
                self.related_filter(id, &filter, MatchSide::Opp, None)
            }
            PlayedPoolEvidence::BoardCopies(copies) => {
                use super::session::BoardCopyZone;
                let branches = [(BoardCopyZone::Hand, "hand"), (BoardCopyZone::Deck, "deck")]
                    .into_iter()
                    .filter_map(|(zone, label)| {
                        let cards: Vec<_> = copies
                            .iter()
                            .filter(|(destination, _)| *destination == zone)
                            .filter_map(|(_, id)| self.cards.get_by_alias(id))
                            .map(|card| card.to_lite())
                            .collect();
                        (!cards.is_empty()).then(|| DynamicRelatedBranchVM {
                            label: label.to_owned(),
                            cards,
                            pool_source: None,
                            unknown_count: None,
                        })
                    })
                    .collect::<Vec<_>>();
                (!branches.is_empty()).then(|| DynamicRelatedVM {
                    kind: DynamicRelatedKind::Genpool,
                    branches: Some(branches),
                    ..DynamicRelatedVM::default()
                })
            }
            PlayedPoolEvidence::EnemyDeckEffect {
                source,
                prior_minions,
                destroy_targets,
                top_cards,
            } => {
                if id != source {
                    return None;
                }
                let mut branches: Vec<_> = [
                    ("frameJobDestroyTargets", destroy_targets),
                    ("frameJobTop", top_cards),
                ]
                .into_iter()
                .filter_map(|(label, targets)| {
                    let cards: Vec<_> = targets
                        .values()
                        .filter_map(|id| self.cards.get_by_alias(id))
                        .map(|card| card.to_lite())
                        .collect();
                    (!cards.is_empty()).then(|| DynamicRelatedBranchVM {
                        label: label.to_owned(),
                        cards,
                        ..Default::default()
                    })
                })
                .collect();
                let cards: Vec<_> = prior_minions
                    .iter()
                    .filter_map(|id| self.cards.get_by_alias(id))
                    .map(|card| card.to_lite())
                    .collect();
                if !cards.is_empty() {
                    branches.push(DynamicRelatedBranchVM {
                        label: "epochLastTurn".into(),
                        cards,
                        ..Default::default()
                    });
                }
                (!branches.is_empty()).then(|| DynamicRelatedVM {
                    kind: DynamicRelatedKind::Genpool,
                    branches: Some(branches),
                    ..Default::default()
                })
            }
            PlayedPoolEvidence::DeckCast { .. } => {
                self.dynamic_related_for(id, MatchSide::Opp, None)
            }
            PlayedPoolEvidence::Creator { actor, .. }
            | PlayedPoolEvidence::Alarashi { actor, .. } => {
                if id == crate::card_id::MUROZOND {
                    return self.murozond_related(None);
                }
                if id == crate::card_id::TINKER {
                    return self.tinker_related(actor.side, actor.hero.class.as_deref(), true);
                }
                let source = actor.displayed_source?;
                let filter = if id == crate::card_id::ARCHAEDAS {
                    self.rules.gen_pool_of(id)
                } else if crate::card_id::discovers_at_remaining_mana(id)
                    || id == crate::card_id::NIGHTMARE_FUEL
                {
                    self.shared_creator_filter(id, source)
                } else {
                    self.stable_play_creator_filter(id, source)
                }?;
                let mut pool = self.related_filter_for_birth(id, filter, Some(actor))?;
                if let Some(super::session::CreatorPoolAction::SecretTrigger { replaced, .. }) =
                    &actor.action
                {
                    let replaced = self.rules.normalize_secret_id(replaced);
                    pool.cards
                        .retain(|card| self.rules.normalize_secret_id(&card.card_id) != replaced);
                }
                Some(pool)
            }
            PlayedPoolEvidence::Breakout { actor, revealed } => self
                .public_hand_birth_related(actor, id, actor.public_hand_birth?)
                .filter(|pool| !pool.cards.is_empty())
                .or_else(|| {
                    let cards: Vec<_> = revealed
                        .values()
                        .filter_map(|id| self.cards.get_by_alias(id))
                        .map(|card| card.to_lite())
                        .collect();
                    (!cards.is_empty()).then_some(DynamicRelatedVM {
                        kind: DynamicRelatedKind::Genpool,
                        title_key: Some("pop.pool_revealSpell".into()),
                        cards,
                        ..DynamicRelatedVM::default()
                    })
                }),
            PlayedPoolEvidence::InformantClass(class) => {
                let filter = self.rules.gen_pool_of(id)?;
                self.informant_pool(filter, class, MatchSide::Opp)
            }
            PlayedPoolEvidence::Ectoplasm(cards) => self.ectoplasm_related(cards),
            PlayedPoolEvidence::EnemySpell(card) => Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Genpool,
                title_key: Some("pop.lastEnemySpell".into()),
                cards: vec![self.cards.get_by_alias(card)?.to_lite()],
                ..DynamicRelatedVM::default()
            }),
            PlayedPoolEvidence::Ambiguous => None,
        }
    }

    fn attach_highlight(&self, result: &mut CardRelatedContext, entity_id: Option<i64>) {
        let Some(side) = result.query_side else {
            return;
        };
        if result.suppress_creator_relations {
            return;
        }
        let Some(id) = result.effect_id.as_deref() else {
            return;
        };
        // Current deck order and hand contents cannot reconstruct a past effect.
        let historical_row = side == MatchSide::Opp
            && entity_id.is_none()
            && self.has_opponent_row(id)
            && self
                .rules
                .highlight_of(id)
                .is_some_and(|rule| rule.live_zones_only());
        if id == crate::card_id::YSHAARJ_TITAN_BANE {
            use hm_contract::presentation::UiText;
            if let Some((_, left)) = entity_id
                .filter(|entity| {
                    self.identified_hand_cards(side)
                        .iter()
                        .any(|(e, face)| e == entity && *face == id)
                })
                .and_then(|entity| self.cs.yshaarj_remaining.get(&entity))
                .filter(|(owner, _)| *owner == self.related_player_id(side))
            {
                result.condition_note = Some(if *left == 0 {
                    UiText::key("pop.yshaarjReady")
                } else {
                    UiText::with_vars(
                        "pop.yshaarjRemaining",
                        [("n", UiText::raw(left.to_string()))],
                    )
                });
            }
        }
        if !historical_row {
            if matches!(id, "CAP_406" | "CAP_406e") {
                let owner = self.related_player_id(side);
                let active =
                    owner > 0
                        && self.cs.effects.values().any(|effect| {
                            effect.controller == owner && effect.card_id == "CAP_406e"
                        });
                result.condition_note = Some(hm_contract::presentation::UiText::key(if active {
                    "pop.impFormantsActive"
                } else {
                    "pop.impFormantsBattlecry"
                }));
            }
            if id == crate::card_id::BROODQUEEN_SHAKAR {
                use hm_contract::presentation::UiText;
                let owner = self.related_player_id(side);
                if owner > 0
                    && self.cs.effects.values().any(|effect| {
                        effect.controller == owner
                            && effect.card_id == crate::card_id::BROODQUEEN_SHAKAR_EFFECT
                    })
                {
                    result.condition_note = Some(UiText::key("pop.shakarActive"));
                } else if entity_id.is_some_and(|entity| {
                    self.identified_hand_cards(side)
                        .iter()
                        .any(|(held, face)| *held == entity && *face == id)
                }) {
                    let reported = self.cs.reported_turn_deaths.get(&owner).copied();
                    let deaths = reported.unwrap_or(match side {
                        MatchSide::Me => self.cs.minions_died_this_turn.mine,
                        MatchSide::Opp => self.cs.minions_died_this_turn.opp,
                    });
                    result.condition_note = if deaths >= 5 {
                        Some(UiText::key("pop.shakarReady"))
                    } else if reported.is_some()
                        || (self.cs.unobserved_turn.is_none()
                            && self
                                .cs
                                .play_timeline
                                .turn_complete(false, self.cs.game.turn.max(1)))
                    {
                        Some(UiText::with_vars(
                            "pop.shakarRemaining",
                            [("n", UiText::raw((5 - deaths).to_string()))],
                        ))
                    } else {
                        None
                    };
                }
            }
            result.highlight = self.highlight_related(id, side, entity_id);
        }
        if let Some(entity) = entity_id {
            self.add_reverse_bottom_highlights(id, entity, side, &mut result.highlight);
        }
        if let Some(entity) = entity_id.filter(|_| side == MatchSide::Me) {
            self.add_reverse_hand_highlights(id, entity, &mut result.highlight);
            if self.rules.highlight_of(id).is_some_and(|rule| {
                rule.context == Some(crate::rules::highlights::HighlightContext::BeforePlay)
            }) && !self.awaiting_play(side, entity, id)
            {
                return;
            }
        }
        use crate::rules::pools::HandCondition;
        use hm_contract::presentation::UiText;
        if let Some(
            rule @ (HandCondition::ExcavatedTwice
            | HandCondition::FiveCorpses
            | HandCondition::TenManaCrystals),
        ) = self.rules.hand_condition_of(id)
        {
            if !historical_row
                && entity_id.is_some_and(|entity| self.awaiting_play(side, entity, id))
            {
                if rule == &HandCondition::ExcavatedTwice {
                    result.condition = self.played_excavation_cards(id, side);
                }
                result.condition_note =
                    self.missing_for_resource_condition(rule, side)
                        .map(|remaining| match (rule, remaining) {
                            (HandCondition::ExcavatedTwice, 0) => UiText::key("pop.excavatedTwice"),
                            (HandCondition::FiveCorpses, 0) => UiText::key("pop.keepThreeUndead"),
                            (HandCondition::TenManaCrystals, 0) if id == "BOT_299" => {
                                UiText::key("pop.omegaAssemblyReady")
                            }
                            (HandCondition::TenManaCrystals, 0) => {
                                UiText::key("pop.hasTenManaCrystals")
                            }
                            (HandCondition::TenManaCrystals, _) => {
                                UiText::plural("pop.manaCrystalsLeft", remaining, [])
                            }
                            (HandCondition::ExcavatedTwice, _) => UiText::with_vars(
                                "pop.excavationsLeft",
                                [("n", UiText::raw(remaining.to_string()))],
                            ),
                            _ => UiText::plural("pop.corpsesLeft", remaining, []),
                        });
            } else if entity_id.is_none() && side == MatchSide::Me {
                result.condition = self.deck_condition_for(id, side);
            }
            return;
        }
        if side != MatchSide::Me {
            return;
        }
        if let Some(rule @ crate::rules::pools::HandCondition::FriendlyMinion(ally)) =
            self.rules.hand_condition_of(id)
        {
            // Its battlecry can be previewed from hand or a deck row. An entity already on the
            // battlefield has completed that play and must not light up its own condition.
            if entity_id.is_some_and(|entity| !self.awaiting_play(side, entity, id)) {
                return;
            }
            let Some(allies) = self.board_allies(*ally) else {
                return;
            };
            let mut cards = Vec::new();
            for (entity, face) in allies {
                let target = HighlightTargetVM {
                    card_id: face.to_owned(),
                    zone: HighlightTargetZone::Board,
                    side: MatchSide::Me,
                    entity_id: Some(entity),
                    ..Default::default()
                };
                let targets = &mut result
                    .highlight
                    .get_or_insert_with(Default::default)
                    .targets;
                if !targets.contains(&target) {
                    targets.push(target);
                }
                if let Some(card) = self.cards.get_by_alias(face) {
                    if !cards.iter().any(|old: &CardLiteVM| old.card_id == card.id) {
                        cards.push(card.to_lite());
                    }
                }
            }
            result.condition = Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Drawpool,
                title_key: Some(
                    if cards.is_empty() {
                        rule.title_key()
                    } else {
                        "pop.conditionMet"
                    }
                    .to_owned(),
                ),
                cards,
                ..Default::default()
            });
            return;
        }
        result.condition = self.deck_condition_for(id, MatchSide::Me);
        let Some(blockers) = result
            .condition
            .as_ref()
            .filter(|condition| condition.title_key.as_deref() == Some("pop.conditionBlockers"))
            .map(|condition| &condition.cards)
            .filter(|cards| !cards.is_empty())
        else {
            return;
        };
        let highlight = result.highlight.get_or_insert_with(Default::default);
        for card in blockers {
            if highlight.targets.iter().any(|target| {
                target.zone == HighlightTargetZone::Deck
                    && target.side == MatchSide::Me
                    && target.card_id == card.card_id
                    && !target.secondary
            }) {
                continue;
            }
            let target = HighlightTargetVM {
                card_id: card.card_id.clone(),
                zone: HighlightTargetZone::Deck,
                side: MatchSide::Me,
                ..HighlightTargetVM::default()
            };
            highlight.targets.push(target);
        }
    }

    /// Only the current hidden hand record can bind a displayed creator to this request.
    fn hidden_creator_pool_context(&self, id: &str, query: &CardQueryContext) -> bool {
        if query.side != MatchSide::Opp || self.cs.my_player_id <= 0 {
            return false;
        }
        let Some(entity) = query.entity_id.filter(|entity| *entity > 0) else {
            return false;
        };
        let Some(card) = self.cs.opp_hand.get(&entity) else {
            return false;
        };
        if card.card_id.as_deref().is_some_and(|id| !id.is_empty()) {
            return false;
        }
        let Some(creator) = card.creator_card_id.as_deref().filter(|id| !id.is_empty()) else {
            return false;
        };
        self.display_creator(Some(creator)).as_deref() == Some(id)
            && self.creator_pool_suppressed(creator)
    }

    fn detail_entity_matches(&self, entity: i64, id: &str, side: MatchSide) -> bool {
        if self.assembly_choice_hidden()
            && self
                .cs
                .discover
                .as_ref()
                .is_some_and(|d| d.cards.iter().any(|c| c.entity_id == entity))
        {
            return false;
        }
        let known = match side {
            MatchSide::Me => &self.cs.history.deck_known.mine,
            MatchSide::Opp => &self.cs.history.deck_known.opp,
        };
        self.detail_zone_entity_matches(entity, id, side)
            || (entity > 0
                && self.cs.my_player_id > 0
                && self.cs.hero_power_entity.get(&self.related_player_id(side)) == Some(&entity)
                && self
                    .cs
                    .hero_power_cards
                    .get(&entity)
                    .is_some_and(|face| face == id))
            || (entity > 0
                && self.cs.my_player_id > 0
                && known.get(&entity).is_some_and(|c| c.card_id == id))
            || self
                .beatrix_deck_faces(side)
                .any(|(copy, face)| copy == entity && face.id == id)
            || (side == MatchSide::Me
                && self
                    .live_assemble_choice(entity)
                    .is_some_and(|c| c.card_id == id))
    }

    pub(super) fn detail_zone_entity_matches(
        &self,
        entity: i64,
        id: &str,
        side: MatchSide,
    ) -> bool {
        if entity <= 0 {
            return false;
        }
        if self.cs.my_player_id <= 0 {
            return false;
        }
        let owns = |controller| {
            controller > 0 && ((controller == self.cs.my_player_id) == (side == MatchSide::Me))
        };
        if side == MatchSide::Me && self.cs.my_hand.get(&entity).is_some_and(|c| c == id) {
            return true;
        }
        if side == MatchSide::Opp
            && self
                .cs
                .opp_hand
                .get(&entity)
                .and_then(|c| self.projected_opp_hand_card_id(c))
                == Some(id)
        {
            return true;
        }
        if self
            .cs
            .minions_in_play
            .get(&entity)
            .is_some_and(|c| c.card_id == id && owns(c.controller))
        {
            return true;
        }
        if self.cs.effects.get(&entity).is_some_and(|effect| {
            owns(effect.controller)
                && (effect.card_id == id
                    || self
                        .rules
                        .player_effect_of(&effect.card_id)
                        .is_some_and(|rule| {
                            rule.target == crate::rules::deck_affect::PlayerEffectTarget::Controller
                                && rule.card_id == id
                                && self.rules.highlight_of(&effect.card_id).is_some()
                        }))
        }) {
            return true;
        }
        self.cs.discover.as_ref().is_some_and(|d| {
            owns(d.player_id.unwrap_or(self.cs.my_player_id))
                && d.cards
                    .iter()
                    .any(|c| c.entity_id == entity && c.card_id == id)
        })
    }
}

#[cfg(test)]
mod tests {
    use indexmap::IndexMap;

    use crate::rules::RuleSet;
    use crate::test_support::scenario::{card, ctx, empty, ready};
    use crate::tracker::Tracker;
    use hm_contract::types::MatchSide::{Me, Opp};
    use hm_contract::types::{CardQueryContext, DynamicRelatedKind};

    /// TIME_037 owns a registered sideboard of CS2_029, so its printed pool is
    /// never empty for our side.
    fn tracker(mut texts: IndexMap<String, String>) -> Tracker {
        let deck_model = serde_json::json!({
            "schema": "hearthmate.rules.deckModel/1",
            "sideboards": {"TIME_037": {"kind": "separate", "dbfId": 1001}}
        });
        texts.insert("deckModel.json".to_owned(), deck_model.to_string());
        let mut t = ready(
            empty(vec![
                card("TIME_037", 1001, "MINION"),
                card("CS2_029", 315, "SPELL"),
            ])
            .with_rules(Box::new(RuleSet::from_texts(&texts))),
        );
        t.sideboards.insert(1001, [(315, 1)].into_iter().collect());
        t
    }

    /// Reviewed against the component source unless `relations_build` differs.
    fn assemble_rules(relations_build: &str) -> IndexMap<String, String> {
        let text = serde_json::json!({
            "schema": "hearthmate.rules.assemble/1",
            "gameBuild": "256589",
            "sourceSha256": "abc",
            "relationsGameBuild": relations_build,
            "relationsSourceSha256": "abc",
            "components": {
                "TIME_037": {
                    "en": ["Battlecry: Draw a minion.", "Give minions in your hand +2 Health."],
                    "zh": ["战吼：抽一张随从牌。", "使你手牌中的随从牌获得+2生命值。"]
                }
            },
            "relationOverrides": {"TIME_037": {"halves": [[{"kind": "printed"}], []]}}
        });
        [("assemble.json".to_owned(), text.to_string())].into()
    }

    #[test]
    fn reverse_hand_highlight_tracks_distinct_partners_still_in_hand() {
        let rules = serde_json::json!({
            "schema": "hearthmate.rules.highlights/1",
            "rules": {"JAIL_321": {
                "zones": ["hand", "deck"], "reverseHand": true, "filter": {"type":"SPELL"}
            }}
        });
        let mut t = ready(
            empty(vec![
                card("JAIL_321", 1001, "MINION"),
                card("CS2_029", 315, "SPELL"),
            ])
            .with_rules(Box::new(RuleSet::from_texts(
                &[("highlights.json".to_owned(), rules.to_string())].into(),
            ))),
        );
        t.cs.my_hand.insert(10, "CS2_029".into());
        t.cs.my_hand.insert(11, "JAIL_321".into());
        t.cs.my_hand.insert(12, "JAIL_321".into());
        let targets = |t: &Tracker, query| {
            t.card_related_context("CS2_029", Some(&query))
                .highlight
                .into_iter()
                .flat_map(|h| h.targets)
                .filter_map(|target| target.entity_id)
                .collect::<Vec<_>>()
        };
        assert_eq!(targets(&t, ctx(Me, Some(10))), [11, 12]);
        t.cs.pending_hand_exits.insert(11);
        assert_eq!(targets(&t, ctx(Me, Some(10))), [12]);
        assert!(targets(&t, ctx(Opp, Some(10))).is_empty());
        assert!(targets(&t, ctx(Me, None)).is_empty());
        t.cs.pending_hand_exits.insert(10);
        assert!(targets(&t, ctx(Me, Some(10))).is_empty());
    }

    /// every rejected context still names the printed card, so the host
    /// keeps its parents and tokens; only match-bound results are dropped.
    #[test]
    fn rejected_contexts_keep_the_static_effect() {
        let accepted =
            tracker(IndexMap::new()).card_related_context("TIME_037", Some(&ctx(Me, None)));
        assert_eq!(
            accepted.dynamic.map(|d| d.kind),
            Some(DynamicRelatedKind::Sideboard),
            "fixture: the accepted context has a match-bound pool"
        );
        assert_eq!(accepted.query_side, Some(Me));
        let stale = CardQueryContext {
            match_started_at: 1,
            ..ctx(Me, None)
        };
        type Rejection = (&'static str, fn(&mut Tracker), CardQueryContext);
        let rejected: [Rejection; 6] = [
            ("stale match", |_| {}, stale),
            ("unknown entity", |_| {}, ctx(Me, Some(999))),
            ("not in game", |t| t.cs.game.in_game = false, ctx(Me, None)),
            ("battlegrounds", |t| t.bg.bg_mode = true, ctx(Me, None)),
            ("catch-up", |t| t.catchup = true, ctx(Me, None)),
            (
                "catch-up active",
                |t| t.catchup_active = true,
                ctx(Me, None),
            ),
        ];
        for (why, edit, query) in rejected {
            let mut t = tracker(IndexMap::new());
            edit(&mut t);
            let r = t.card_related_context("TIME_037", Some(&query));
            assert_eq!(r.effect_id.as_deref(), Some("TIME_037"), "{why}");
            assert!(
                r.assemble.is_none() && r.dynamic.is_none() && r.dynamic_parts.is_none(),
                "{why}"
            );
            assert_eq!(r.query_side, None, "{why}");
        }
        let no_query = tracker(IndexMap::new()).card_related_context("TIME_037", None);
        assert_eq!(no_query.query_side, None);
    }

    /// acceptance is reported on its own, so an accepted query for a card
    /// without any match-bound result is still told apart from a rejected one.
    #[test]
    fn accepted_queries_report_their_side_without_a_result() {
        let mut t = tracker(IndexMap::new());
        assert_eq!(
            t.opponent_row_details("CS2_029", Some(&ctx(Opp, None)))
                .query_side,
            None,
            "a row query must name an observed opponent play"
        );
        t.cs.played.opp.insert("CS2_029".into(), 1);
        let r = t.opponent_row_details("CS2_029", Some(&ctx(Opp, None)));
        assert!(
            r.assemble.is_none() && r.dynamic.is_none() && r.dynamic_parts.is_none(),
            "fixture: the spell has nothing match-bound"
        );
        assert_eq!(r.query_side, Some(Opp));
    }

    /// a stale review stamp turns the per-half override off for the
    /// printed card, which falls back to its ordinary pool instead of an
    /// explicitly empty part list; an assembled entity still gets `Some([])`.
    #[test]
    fn unreviewed_overrides_fall_back_to_the_printed_pool() {
        let reviewed = tracker(assemble_rules("256589"));
        let r = reviewed.card_related_context("TIME_037", Some(&ctx(Me, None)));
        assert_eq!(r.dynamic_parts.as_ref().map(Vec::len), Some(1));
        assert!(r.dynamic.is_none());

        let mut stale = tracker(assemble_rules("old"));
        let r = stale.card_related_context("TIME_037", Some(&ctx(Me, None)));
        assert!(r.dynamic_parts.is_none());
        assert_eq!(
            r.dynamic.map(|d| d.kind),
            Some(DynamicRelatedKind::Sideboard)
        );
        assert_eq!(r.effect_id.as_deref(), Some("TIME_037"));

        stale.cs.my_hand.insert(90, "TIME_037".into());
        stale.cs.assembled.insert(90, [315, 1001]);
        let r = stale.card_related_context("TIME_037", Some(&ctx(Me, Some(90))));
        assert_eq!(
            r.dynamic_parts.map(|p| p.len()),
            Some(0),
            "assembled entity"
        );
        assert!(r.dynamic.is_none());
    }
}
