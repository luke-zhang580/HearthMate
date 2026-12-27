//! 对局中活卡动态池、观测发现选项与打出历史池解析。

use std::num::NonZeroI64;

use hm_contract::types::{
    CardQueryContext, DynamicRelatedBranchVM, DynamicRelatedKind, DynamicRelatedVM, MatchSide,
    PoolSource,
};

use super::{CardRelatedContext, LiveDynamicCtx};
use crate::tracker::assemble::Half;
use crate::tracker::session::{ConstructedSession, SecretCastSlots};
use crate::tracker::Tracker;

impl Tracker {
    pub(super) fn replicating_spore_history(&self, side: MatchSide) -> Option<DynamicRelatedVM> {
        let remembered = self
            .cs
            .history
            .replicating_spore_summons
            .get(&self.related_player_id(side))?;
        let cards: Vec<_> = remembered
            .iter()
            .filter_map(|(id, &copies)| Some((self.cards.get_by_alias(id)?.to_lite(), copies)))
            .flat_map(|(card, copies)| std::iter::repeat_n(card, copies))
            .collect();
        (!cards.is_empty()).then_some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            title_key: Some("pop.earlierPlaySummons".into()),
            cards,
            ..Default::default()
        })
    }

    pub(super) fn lightbug_bottle_note(
        &self,
        entity: i64,
        side: MatchSide,
    ) -> Option<hm_contract::presentation::UiText> {
        use crate::card_id::{BOTTLED_LIGHTBUGS, LIGHTBUG};

        let count = self.cs.lightbug_bottles.get(&entity).copied()??;
        self.identified_hand_cards(side)
            .iter()
            .any(|(id, face)| *id == entity && *face == BOTTLED_LIGHTBUGS)
            .then_some(())?;
        let label = &self.cards.get(LIGHTBUG)?.name;
        Some(hm_contract::presentation::UiText::raw(format!(
            "{label} × {count}"
        )))
    }

    pub(super) fn resolve_special_entity_detail(
        &self,
        card_id: &str,
        query: &CardQueryContext,
        effect_entity: Option<i64>,
        played_pool: Option<&crate::tracker::session::PlayedPoolEvidence>,
        result: &mut CardRelatedContext,
    ) -> bool {
        if let Some(entity) = effect_entity {
            if self.populate_kazakus_trial(card_id, query, entity, result) {
                return true;
            }
        }
        if self.tracks_spell_schools(card_id) {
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
                    result.condition_note = Some(if self.school_holder_ready(held, card_id) {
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
        if crate::card_id::strip_set_prefix(card_id) == "VAC_525t2" {
            if let Some(cards) = effect_entity
                .and_then(|entity| self.cs.sandwich_minions.get(&entity))
                .map(|ids| {
                    ids.iter()
                        .filter_map(|id| self.cards.get_by_alias(id))
                        .map(crate::cards_db::CardData::to_lite)
                        .collect::<Vec<_>>()
                })
                .filter(|cards| !cards.is_empty())
            {
                result.dynamic = Some(DynamicRelatedVM {
                    kind: DynamicRelatedKind::Genpool,
                    title_key: Some("pop.linkedCard".into()),
                    cards,
                    ..DynamicRelatedVM::default()
                });
                return true;
            }
        }
        if let Some(entity) = effect_entity {
            let hidden_opp_hand = query.side == MatchSide::Opp
                && (self.is_retained_opp_deck_query(entity, card_id)
                    || self
                        .cs
                        .opp_hand
                        .get(&entity)
                        .is_some_and(|h| self.projected_opp_hand_card_id(h).is_none()));
            let base = crate::card_id::strip_set_prefix(card_id);
            if matches!(base, "CATA_464t" | "CATA_585") {
                if let Some(dmg) = self
                    .cs
                    .script_data_num1
                    .get(&entity)
                    .copied()
                    .filter(|&n| n > 0)
                    .or_else(|| {
                        (!hidden_opp_hand)
                            .then(|| self.cs.stored_hand_damage.get(&entity).copied())
                            .flatten()
                            .filter(|&n| n > 0)
                    })
                {
                    result.condition_note =
                        Some(hm_contract::presentation::UiText::raw(dmg.to_string()));
                }
            } else if base == "TLC_829t" {
                let s1 = self
                    .cs
                    .script_data_num1
                    .get(&entity)
                    .copied()
                    .filter(|&n| n > 0);
                let s2 = self
                    .cs
                    .script_data_num2
                    .get(&entity)
                    .copied()
                    .filter(|&n| n > 0);
                if let Some([atk, hp]) = s1.zip(s2).map(|(a, h)| [a, h]).or_else(|| {
                    (!hidden_opp_hand)
                        .then(|| self.cs.stored_hand_stats.get(&entity).copied())
                        .flatten()
                }) {
                    result.condition_note = Some(hm_contract::presentation::UiText::raw(format!(
                        "+{atk}/+{hp}"
                    )));
                }
            }
        }
        if self.resolve_round2_effect_hud_detail(card_id, query, result) {
            return true;
        }
        if let Some(entity) = effect_entity {
            let choice = query.entity_id == Some(entity)
                && (self.live_assemble_choice(entity).is_some()
                    || self
                        .cs
                        .discover
                        .as_ref()
                        .is_some_and(|d| d.cards.iter().any(|c| c.entity_id == entity)));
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
                self.resolve_assembled_relations(card_id, query, Some(entity), None, result);
                self.attach_highlight(result, Some(entity));
                return true;
            }
        }
        // Unreviewed overrides fall through to the printed card's own pools.
        // Entries that only override `highlightHalves` (keeping default `[[], [Printed]]` or `[[], []]`)
        // do not split a normal non-assembled card into `dynamic_parts`.
        if self
            .rules
            .assemble()
            .filter(|r| r.relations_reviewed(card_id))
            .and_then(|r| r.relation_override(card_id))
            .is_some_and(|r| {
                !r.halves[0].is_empty()
                    || !matches!(
                        r.halves[1].as_slice(),
                        [] | [crate::rules::assemble::AssembleRelation::Printed]
                    )
            })
        {
            self.resolve_assembled_relations(card_id, query, effect_entity, played_pool, result);
            // An ordinary printed card still owns its normal static relationships.
            result.effect_id = Some(card_id.to_owned());
            result.highlight_ids = None;
            self.attach_highlight(result, effect_entity);
            return true;
        }
        false
    }

    pub(super) fn soloist_has_company(&self, query: &CardQueryContext) -> bool {
        let Some(entity) = query.entity_id else {
            return false;
        };
        let in_hand = match query.side {
            MatchSide::Me => self.cs.my_hand.contains_key(&entity),
            MatchSide::Opp => self
                .cs
                .opp_hand
                .get(&entity)
                .is_some_and(|hand| self.projected_opp_hand_card_id(hand).is_some()),
        };
        let owner = self.related_player_id(query.side);
        in_hand
            && owner > 0
            && self.cs.minions_in_play.iter().any(|(id, minion)| {
                minion.controller == owner
                    && !self
                        .cs
                        .board
                        .get(id)
                        .is_some_and(|state| state.flags.dormant)
            })
    }

    pub(in crate::tracker) fn secret_cast_slots(&self, side: MatchSide) -> Option<SecretCastSlots> {
        self.secret_cast_slots_in(&self.cs, side, self.related_player_id(side))
    }

    /// 解析器可能在法术 `POWER` 已将奥秘置入战场后才投递外层打出事件。
    pub(in crate::tracker) fn opp_secret_cast_slots_before_play(
        &self,
        seq: NonZeroI64,
        controller: i64,
    ) -> Option<SecretCastSlots> {
        self.secret_cast_slots_in(
            self.session_before_root_play(seq.get())?,
            MatchSide::Opp,
            controller,
        )
    }

    fn secret_cast_slots_in(
        &self,
        session: &ConstructedSession,
        side: MatchSide,
        owner: i64,
    ) -> Option<SecretCastSlots> {
        if owner <= 0 {
            return None;
        }
        if session
            .secret_zone_owners
            .values()
            .filter(|player| **player == owner)
            .count()
            >= 5
        {
            return Some(SecretCastSlots::Full);
        }
        // 28.0.2 是沿用旧客户端构建号的服务端热修；只有更晚的构建号才能无歧义地同时包含该修复与暗夜要塞的 27.4.1 修复。
        session
            .meta
            .build_number
            .filter(|build| *build >= 190_145)?;
        let known = match side {
            MatchSide::Me => &session.my_secret_cards,
            MatchSide::Opp => &session.opp_known_secrets,
        };
        Some(SecretCastSlots::Open(
            known
                .values()
                .map(|face| self.rules.normalize_secret_id(face))
                .collect(),
        ))
    }

    pub(super) fn restrict_secret_cast_pool(
        &self,
        id: &str,
        ctx: &LiveDynamicCtx<'_>,
        pool: &mut DynamicRelatedVM,
    ) {
        let current;
        let active = if ctx.played_row {
            // 打出地标入场与激活地标效果是两个独立动作。
            if id == "WON_053t4" {
                return;
            }
            ctx.last_play
                .and_then(|play| play.secret_slots_at_play.as_ref())
        } else {
            current = self.secret_cast_slots(ctx.query.side);
            current.as_ref()
        };
        match active {
            Some(SecretCastSlots::Full) => pool.cards.clear(),
            // 奥术锁匠在己方奥秘区满五格时会跳过发现；有空位时的出选集合独立于随机施法的排除规则。
            Some(SecretCastSlots::Open(known)) if id != "GIL_116" && !known.is_empty() => {
                pool.cards
                    .retain(|card| !known.contains(&self.rules.normalize_secret_id(&card.card_id)));
            }
            _ => {}
        }
    }

    pub(super) fn resolve_live_card_dynamic(
        &self,
        id: &str,
        ctx: &LiveDynamicCtx<'_>,
    ) -> Option<DynamicRelatedVM> {
        let base_id = crate::card_id::strip_set_prefix(id);
        if ctx.played_row
            && crate::card_id::is_soot_spewer(id)
            && !ctx.last_play.is_some_and(|play| play.soot_spewer_active)
        {
            return None;
        }
        if base_id == crate::card_id::SHALADRASSIL && ctx.query.side == MatchSide::Me {
            if let Some(corrupted) = ctx
                .query
                .entity_id
                .filter(|entity| {
                    self.cs.my_hand.get(entity).is_some_and(|face| face == id)
                        && !self.cs.pending_hand_exits.contains(entity)
                })
                .and_then(|entity| self.cs.hand_powered_up.get(&entity).copied())
            {
                return self.shaladrassil_form_pool(corrupted);
            }
        }
        if id == crate::card_id::BEFUDDLED_SUMMONER && ctx.played_row {
            // 历史已用行直接展示当时记录的实际召唤结果。
            return None;
        }
        if let Some(play) = ctx
            .last_play
            .filter(|play| !play.cthun_abilities.is_empty())
        {
            let cards: Vec<_> = play
                .cthun_abilities
                .iter()
                .filter_map(|id| self.cards.get_by_alias(id))
                .map(crate::cards_db::CardData::to_lite)
                .collect();
            if !cards.is_empty() {
                return Some(DynamicRelatedVM {
                    kind: DynamicRelatedKind::Genpool,
                    title_key: Some("pop.playedChoice".to_owned()),
                    cards,
                    ..Default::default()
                });
            }
        }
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
        if ctx.played_row
            && matches!(
                base_id,
                crate::card_id::ARCHIMONDE | crate::card_id::LYNESSA_SUNSORROW
            )
        {
            let play = ctx.last_play?;
            let (ids, source) = if base_id == crate::card_id::ARCHIMONDE {
                (play.archimonde_prior_demons.as_deref()?, PoolSource::Played)
            } else {
                (play.lynessa_casts.as_deref()?, PoolSource::Cast)
            };
            let cards = ids
                .iter()
                .map(|id| {
                    self.cards
                        .get_by_alias(id)
                        .map(crate::cards_db::CardData::to_lite)
                })
                .collect::<Option<_>>()?;
            return Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Genpool,
                cards,
                pool_source: Some(source),
                ..DynamicRelatedVM::default()
            });
        }
        if ctx.played_row
            && matches!(
                base_id,
                crate::card_id::REPACKAGE | crate::card_id::REPACKAGED_BOX
            )
        {
            let play = ctx.last_play?;
            return self.repackage_play_details(base_id, play.entity_id, play.seq?);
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
        if ctx.played_row && base_id == crate::card_id::VIOLET_TREASUREGILL {
            // 已使用行展示当时观测到的施放结果，不随当前牌库剩余内容变化。
            return None;
        }
        if let Some(evidence) = ctx.played_pool {
            return self.played_pool_related(id, evidence);
        }
        if ctx.played_row && crate::card_id::uses_deck_minion_status(base_id) {
            let has_minion = ctx.last_play.and_then(|play| play.deck_had_minion);
            return self.deck_minion_pool(id, ctx.query.side, has_minion);
        }
        if ctx.played_row && base_id == crate::card_id::DRAGONQUEEN_ALEXSTRASZA {
            if ctx.last_play.is_some_and(|play| play.deck_had_duplicates) {
                return None;
            }
            return self.related_filter(
                id,
                self.rules.gen_pool_of(id)?,
                ctx.query.side,
                ctx.effect_entity,
            );
        }
        if ctx.played_row
            && (crate::card_id::discovers_into_hand_from_deck(id)
                || crate::card_id::deck_discover_copy_limit(id).is_some()
                || matches!(
                    base_id,
                    crate::card_id::GUITAR_SOLOIST
                        | crate::card_id::PRISMATIC_LENS
                        | crate::card_id::SAXOPHONE_SOLOIST
                        | crate::card_id::AZURE_OATHSTONE
                        | crate::card_id::HIPSTER
                ))
        {
            return None;
        }
        if ctx.played_row && base_id == crate::card_id::HARMONICA_SOLOIST {
            // 对手视角日志可能隐藏全部三个选项并延迟上报创建者标签；同一次战吼内入场的奥秘仍支持候选预览。
            let play = ctx.last_play?;
            let seq = play.seq?;
            let actor = self.cs.secret_hand_origins.values().find_map(|birth| {
                birth.pending_direct_actor.as_deref().filter(|_| {
                    birth.source == id
                        && birth.entity == play.entity_id
                        && birth.action == Some(seq)
                })
            })?;
            if !self.supports_opponent_creator_pool() {
                return None;
            }
            return self.related_filter_for_birth(id, self.rules.gen_pool_of(id)?, Some(actor));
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
                        | "BOT_254"
                        | crate::card_id::INFEST_THE_SCULLERY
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
                || self.is_opp_deck_gen_pool(id)
                || crate::card_id::is_deck_generation_source(base_id)
                || crate::card_id::discovers_at_resolved_cost(id))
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
        if ctx.played_row
            && self
                .rules
                .card_families()
                .is_some_and(|f| f.uses_discovery_hero_at_play(id))
        {
            let hero = ctx.last_play?.discovery_hero_at_play.as_deref()?;
            hero.class.as_ref()?;
            return self.related_filter_for_hero(
                id,
                self.rules.gen_pool_of(id)?,
                ctx.query.side,
                hero,
                ctx.effect_entity,
            );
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
        if id == crate::card_id::ULUU
            && self.cs.my_hand.get(&entity).map(String::as_str) == Some(id)
            && !self.cs.pending_hand_exits.contains(&entity)
        {
            if let Some((_, faces)) = self.cs.uluu_choices.get(&entity).filter(|(turn, _)| {
                *turn == self.cs.game.turn
                    || (turn.checked_add(1) == Some(self.cs.game.turn)
                        && self.cs.current_player_at_turn > 0
                        && self.cs.current_player_at_turn != player)
            }) {
                let cards = faces
                    .iter()
                    .map(|face| self.cards.get_by_alias(face).map(|card| card.to_lite()))
                    .collect::<Option<Vec<_>>>()?;
                return Some(DynamicRelatedVM {
                    kind: DynamicRelatedKind::Genpool,
                    title_key: Some("pop.arenaObservedChoices".into()),
                    cards,
                    ..Default::default()
                });
            }
        }
        let choice = self
            .cs
            .discover
            .as_ref()
            .filter(|choice| {
                choice.player_id == Some(player)
                    && ((choice.source_entity_id == Some(entity)
                        && choice.source_card_id.as_deref() == Some(id))
                        || (choice.originating_entity_id == Some(entity)
                            && choice.originating_card_id.as_deref() == Some(id)))
                    && !choice.cards.is_empty()
            })
            .or_else(|| {
                if id != crate::card_id::FIRST_CORRUPTED {
                    return None;
                }
                self.cs
                    .minions_in_play
                    .get(&entity)
                    .filter(|minion| minion.controller == player && minion.card_id == id)?;
                self.cs.first_corrupted_offers.get(&entity)
            })?;
        // 父级卡牌可能为它触发的法术打开同一选择面板；须按实际发现来源描述所选随从，绝不误用其附带的黑暗之赐。
        let source = choice
            .source_card_id
            .as_deref()
            .map(crate::card_id::strip_set_prefix);
        let build = self.cs.meta.build_number;
        let bonus = source.and_then(|id| crate::card_id::discover_stat_bonus(id, build));
        let discount = source.and_then(|id| {
            self.caster_generation_discount(id).or_else(|| {
                (self.cs.hand_powered_up.get(&entity) == Some(&true)
                    && !self.cs.pending_hand_exits.contains(&entity))
                .then(|| crate::card_id::powered_discover_cost_delta(id).map(|delta| -delta))
                .flatten()
            })
        });
        let offered_face = |id: &str| {
            let mut face = self.cards.get_by_alias(id)?.to_lite();
            if face.card_type.as_deref() == Some("MINION") {
                face.generation_stat_bonus = bonus;
            }
            face.generation_discount = discount;
            Some(face)
        };
        let cards: Vec<_> = choice
            .cards
            .iter()
            .filter_map(|option| offered_face(option.displayed_card().1))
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
                        let mut faces: Vec<_> = offered_face(option.displayed_card().1)
                            .into_iter()
                            .collect();
                        let mut missing = i64::from(faces.is_empty());
                        if let Some((_, id)) = option.offered_gift() {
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
            PlayedPoolEvidence::DeckDiscover(pool) => Some((**pool).clone()),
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
                Some(self.stamp_uniform_pool_odds(id, pool))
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
                Some(self.stamp_uniform_pool_odds(id, pool))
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
            PlayedPoolEvidence::TomeDecoded(card_id) => {
                let decoded = self.cards.get_by_alias(card_id)?;
                Some(DynamicRelatedVM {
                    kind: DynamicRelatedKind::Genpool,
                    title_key: Some("pop.pool_handTransformRevealed".into()),
                    cards: vec![decoded.to_lite()],
                    ..Default::default()
                })
            }
            PlayedPoolEvidence::OathstoneAtCast(ids) => Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Genpool,
                pool_source: Some(PoolSource::Died),
                cards: ids
                    .iter()
                    .filter_map(|id| self.cards.get_by_alias(id))
                    .map(|card| card.to_lite())
                    .collect(),
                ..Default::default()
            }),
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
                if id == crate::card_id::RITUAL_OF_SUBJUGATION {
                    if let Some(pool) = self.ritual_copy_pool(actor, None) {
                        return Some(pool);
                    }
                }
                if id == crate::card_id::MUROZOND {
                    return self.murozond_related(None);
                }
                if id == crate::card_id::TINKER {
                    return self.tinker_related(actor.side, actor.hero.class.as_deref(), true);
                }
                let source = actor.displayed_source?;
                let perjury_trigger = crate::card_id::strip_set_prefix(id)
                    == crate::card_id::PERJURY
                    && matches!(
                        actor.action,
                        Some(crate::tracker::session::CreatorPoolAction::Trigger(_))
                    )
                    && self.supports_opponent_creator_pool();
                let filter = if matches!(
                    id,
                    crate::card_id::ARCHAEDAS | crate::card_id::SAXOPHONE_SOLOIST
                ) || perjury_trigger
                {
                    self.rules.gen_pool_of(id)
                } else if crate::card_id::discovers_at_resolved_cost(id)
                    || self.is_opp_deck_gen_pool(id)
                    || self.is_died_gen_pool(id)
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
                Some(self.stamp_uniform_pool_odds(id, pool))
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
            PlayedPoolEvidence::OrderedDraws { effect, batches } => {
                if crate::events::OrderedDraw::from_card(id) != Some(*effect) {
                    return None;
                }
                let slots = batches.values().flatten();
                let count = slots.clone().count();
                let cards: Vec<_> = slots
                    .filter_map(|slot| self.cards.get_by_alias(slot.face.as_deref()?))
                    .map(|card| card.to_lite())
                    .collect();
                let unknown = count - cards.len();
                Some(DynamicRelatedVM {
                    kind: DynamicRelatedKind::Drawpool,
                    title_key: Some(
                        match effect {
                            crate::events::OrderedDraw::GuitarSoloist => "pop.soloistCardsDrawn",
                            crate::events::OrderedDraw::PrismaticLens => "pop.pool_oppDraws",
                        }
                        .into(),
                    ),
                    unknown_count: (unknown > 0).then_some(unknown as i64),
                    cards,
                    ..Default::default()
                })
            }
            PlayedPoolEvidence::Ambiguous => None,
        }
    }

    /// 持续效果面板（阿纳克洛斯 / 卢妮 / 阿扎莉娜）的实时关联池解析。
    fn resolve_round2_effect_hud_detail(
        &self,
        card_id: &str,
        query: &CardQueryContext,
        result: &mut CardRelatedContext,
    ) -> bool {
        use crate::tracker::rules_api::CounterTable as T;
        let pid = self.related_player_id(query.side);
        if pid <= 0 {
            return false;
        }
        if self.rules.counter_table_contains(T::AnachronosIds, card_id) {
            let active_ctrl = self
                .cs
                .effects
                .values()
                .rev()
                .find_map(|e| {
                    (e.controller == pid
                        && self
                            .rules
                            .counter_table_contains(T::AnachronosEnchantmentIds, &e.card_id))
                    .then_some(e.controller)
                })
                .or_else(|| {
                    self.cs.effects.values().rev().find_map(|e| {
                        self.rules
                            .counter_table_contains(T::AnachronosEnchantmentIds, &e.card_id)
                            .then_some(e.controller)
                    })
                });
            let Some(eff_ctrl) = active_ctrl else {
                return false;
            };
            let mut friendly = Vec::new();
            let mut enemy = Vec::new();
            for rec in &self.cs.anachronos_banished {
                if rec.effect_controller != eff_ctrl {
                    continue;
                }
                let Some(card) = self
                    .cards
                    .get_by_alias(&rec.card_id)
                    .filter(|c| c.card_type.as_deref() == Some("MINION"))
                else {
                    continue;
                };
                if rec.minion_owner == pid {
                    friendly.push(card.to_lite());
                } else {
                    enemy.push(card.to_lite());
                }
            }
            if friendly.is_empty() && enemy.is_empty() {
                return false;
            }
            if !friendly.is_empty() && !enemy.is_empty() {
                result.dynamic_parts = Some(vec![
                    hm_contract::types::CardDynamicPartVM {
                        dynamic: DynamicRelatedVM {
                            kind: DynamicRelatedKind::Affected,
                            title_key: Some("pop.banishedFriendly".into()),
                            cards: friendly,
                            ..DynamicRelatedVM::default()
                        },
                        ..Default::default()
                    },
                    hm_contract::types::CardDynamicPartVM {
                        dynamic: DynamicRelatedVM {
                            kind: DynamicRelatedKind::Affected,
                            title_key: Some("pop.banishedEnemy".into()),
                            cards: enemy,
                            ..DynamicRelatedVM::default()
                        },
                        ..Default::default()
                    },
                ]);
            } else if !friendly.is_empty() {
                result.dynamic = Some(DynamicRelatedVM {
                    kind: DynamicRelatedKind::Affected,
                    title_key: Some("pop.banishedFriendly".into()),
                    cards: friendly,
                    ..DynamicRelatedVM::default()
                });
            } else {
                result.dynamic = Some(DynamicRelatedVM {
                    kind: DynamicRelatedKind::Affected,
                    title_key: Some("pop.banishedEnemy".into()),
                    cards: enemy,
                    ..DynamicRelatedVM::default()
                });
            }
            return true;
        }
        if self
            .rules
            .counter_table_contains(T::RuniGuardianIds, card_id)
        {
            let active = self.cs.effects.values().any(|e| {
                e.controller == pid
                    && self
                        .rules
                        .counter_table_contains(T::RuniGuardianEnchantmentIds, &e.card_id)
            });
            if !active {
                return false;
            }
            let Some(stored) = self.cs.runi_stored_cards.get(&pid) else {
                return false;
            };
            let mut cards = Vec::new();
            let mut unknown = 0_i64;
            for cid in stored {
                if cid.is_empty() {
                    unknown += 1;
                } else if let Some(card) = self.cards.get_by_alias(cid) {
                    cards.push(card.to_lite());
                } else {
                    unknown += 1;
                }
            }
            if cards.is_empty() && unknown <= 0 {
                return false;
            }
            result.dynamic = Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Affected,
                title_key: Some("pop.related".into()),
                cards,
                unknown_count: (unknown > 0).then_some(unknown),
                ..DynamicRelatedVM::default()
            });
            return true;
        }
        if self
            .rules
            .counter_table_contains(T::AzalinaSoulseverIds, card_id)
        {
            let active = self.cs.effects.values().any(|e| {
                e.controller == pid
                    && self
                        .rules
                        .player_effect_of(&e.card_id)
                        .is_some_and(|r| self.same_card(&r.card_id, card_id))
            });
            if !active
                && !(query.side == MatchSide::Opp && self.cs.played.opp.contains_key(card_id))
            {
                return false;
            }
            let mut counts: indexmap::IndexMap<String, i64> = indexmap::IndexMap::new();
            if query.side == MatchSide::Me {
                for (&eid, cid) in &self.cs.my_deck_origin {
                    if !cid.is_empty()
                        && self.cs.my_deck_generated.contains(&eid)
                        && !self.cs.my_deck_debited.contains(&eid)
                        && self
                            .cs
                            .my_deck_creator
                            .get(&eid)
                            .is_none_or(|cr| self.is_azalina_copy(Some(cr), None))
                    {
                        *counts.entry(cid.clone()).or_insert(0) += 1;
                    }
                }
            } else {
                for e in self.deck.values() {
                    if e.initial > 0 {
                        if let Some(card) = self.cards.get_by_dbf(e.dbf_id) {
                            *counts.entry(card.id.clone()).or_insert(0) += e.initial;
                        }
                    }
                }
            }
            let mut cards: Vec<_> = counts
                .into_iter()
                .filter_map(|(cid, n)| {
                    let mut lite = self.cards.get_by_alias(&cid)?.to_lite();
                    if n > 1 {
                        lite.name = format!("{} ×{n}", lite.name);
                    }
                    Some(lite)
                })
                .collect();
            cards.sort_by(|a, b| a.cost.cmp(&b.cost).then_with(|| a.name.cmp(&b.name)));
            if cards.is_empty() {
                return false;
            }
            result.dynamic = Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Genpool,
                title_key: Some("pop.related".into()),
                cards,
                ..DynamicRelatedVM::default()
            });
            return true;
        }
        false
    }
}
