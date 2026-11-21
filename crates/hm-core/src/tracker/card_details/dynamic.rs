//! 对局中活卡动态池、观测发现选项与打出历史池解析。

use hm_contract::types::{
    CardQueryContext, DynamicRelatedBranchVM, DynamicRelatedKind, DynamicRelatedVM, MatchSide,
};

use super::{CardRelatedContext, LiveDynamicCtx};
use crate::tracker::assemble::Half;
use crate::tracker::Tracker;

impl Tracker {
    pub(super) fn resolve_special_entity_detail(
        &self,
        card_id: &str,
        query: &CardQueryContext,
        effect_entity: Option<i64>,
        played_pool: Option<&crate::tracker::session::PlayedPoolEvidence>,
        result: &mut CardRelatedContext,
    ) -> bool {
        if crate::tracker::carress::tracks_spell_schools(card_id) {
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

    pub(super) fn resolve_live_card_dynamic(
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

    pub(super) fn forged_detail_pool(
        &self,
        mut pool: DynamicRelatedVM,
    ) -> Option<DynamicRelatedVM> {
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
    pub(super) fn observed_choices(
        &self,
        id: &str,
        query: &CardQueryContext,
    ) -> Option<DynamicRelatedVM> {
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
    pub(super) fn attach_tiny_pal_ammunition(
        &self,
        id: &str,
        dynamic: &mut Option<DynamicRelatedVM>,
    ) {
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

    pub(super) fn played_generation_history(
        &self,
        id: &str,
        play: &crate::tracker::session::OppPlay,
    ) -> Option<DynamicRelatedVM> {
        use crate::tracker::session::PlayedPoolEvidence;
        use std::collections::BTreeSet;

        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        enum Condition<'a> {
            Attack(i64, &'a crate::tracker::session::GenerationHero),
            Runes(u8, &'a crate::tracker::session::GenerationHero),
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

    pub(super) fn played_hand_copy_history(
        &self,
        play: &crate::tracker::session::OppPlay,
    ) -> Option<DynamicRelatedVM> {
        use crate::tracker::session::PlayedPoolEvidence;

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

    pub(in crate::tracker) fn played_pool_related(
        &self,
        id: &str,
        evidence: &crate::tracker::session::PlayedPoolEvidence,
    ) -> Option<DynamicRelatedVM> {
        use crate::tracker::session::PlayedPoolEvidence;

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
                use crate::tracker::session::BoardCopyZone;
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
                if let Some(crate::tracker::session::CreatorPoolAction::SecretTrigger {
                    replaced,
                    ..
                }) = &actor.action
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
}
