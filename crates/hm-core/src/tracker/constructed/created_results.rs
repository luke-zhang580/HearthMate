//! 生成牌、复制手牌、攻击/揭示池与特殊效果产物记录。

use std::num::NonZeroI64;

use indexmap::IndexMap;

use crate::card_id::{is_the_coin, strip_set_prefix};
use hm_contract::types::{MatchSide, OppHandOrigin};

use crate::tracker::session::{AyaCoinTransform, CoinBirth, CreatorPoolActor, PlayedPoolEvidence};
use crate::tracker::Tracker;

use super::{RevealEv, ZoneEv};

impl Tracker {
    /// 真机开局先发后手的四张库牌，再创建匿名幸运币；皮肤 ID 要到打出时才揭示。
    /// 仅认首回合先手已确定、调度前的第五张无创建者手牌，重连与正常生成不能据此猜牌。
    pub(super) fn is_opening_coin_deal(&self, ev: &ZoneEv<'_>) -> bool {
        !self.bg.bg_mode
            && self.cs.game.in_game
            && self.cs.game.turn == 1
            && self.cs.my_player_id > 0
            && self.cs.current_player_at_turn == self.cs.my_player_id
            && ev.controller > 0
            && ev.controller != self.cs.my_player_id
            && ev.from == "CREATED"
            && ev.setup_phase
            && !ev.during_mulligan
            && !ev.synthesized_snapshot
            && (ev.card_id.is_empty() || is_the_coin(ev.card_id))
            && ev.creator_card_id.is_none()
            && ev.creator_dbf_id.is_none()
            && matches!(ev.card_type, None | Some("INVALID" | "SPELL"))
            && self.cs.opp_hand.len() == 4
            && self
                .cs
                .opp_hand
                .values()
                .all(|c| c.origin == OppHandOrigin::Start)
    }

    pub(super) fn generated_coin_at_birth(
        &self,
        ev: &ZoneEv<'_>,
    ) -> Option<(CoinBirth, Option<AyaCoinTransform>)> {
        use crate::card_id::{strip_set_prefix, AYA};

        let block = ev.block_ctx;
        if block.in_game_reset {
            return None;
        }
        let id = strip_set_prefix(block.draw_source_card_id.as_deref()?);
        let source = block.block_source_entity?;
        let (observed, actor) = block.hidden_hand_pool_source?;
        if observed != source
            || ev
                .creator_card_id
                .is_some_and(|raw| strip_set_prefix(raw) != id)
        {
            return None;
        }
        // These effects create only Coins for the matching recipient. A draw
        // or transfer of an existing card never reaches this birth handler.
        let creates_coin = self
            .rules
            .card_families()
            .is_some_and(|families| families.creates_coin_for(id, actor == ev.controller));
        if !creates_coin {
            return None;
        }
        let replacement = if id == AYA {
            Some(self.cs.opp_aya_replacement.filter(|coin| {
                coin.source_entity == source && block.block_seq == Some(coin.batch)
            })?)
        } else {
            self.cs.opp_aya_replacement
        };
        let confirmed = match self.cs.displayed_hand_creators.get(&ev.entity_id) {
            Some(observed) if *observed == source => true,
            Some(_) => return None,
            None => false,
        };
        Some((
            CoinBirth {
                source_entity: source,
                source_card_id: id.to_owned(),
                confirmed,
            },
            replacement,
        ))
    }

    pub(super) fn hand_copy_pool_at_birth(
        &self,
        ev: &ZoneEv<'_>,
    ) -> Option<crate::tracker::session::HandCopyPool> {
        let block = ev.block_ctx;
        let (source_entity, controller) = block.hidden_hand_pool_source?;
        if block.in_game_reset
            || self.cs.my_player_id <= 0
            || controller != ev.controller
            || controller == self.cs.my_player_id
            || block.block_source_entity != Some(source_entity)
            || block
                .draw_source_card_id
                .as_deref()
                .map(crate::card_id::strip_set_prefix)
                != Some(crate::card_id::DEJA_VU)
        {
            return None;
        }
        let mut cards = IndexMap::new();
        let mut unknown_count = 0;
        for (&entity, id) in &self.cs.my_hand {
            if id.is_empty() {
                unknown_count += 1;
            } else {
                cards.insert(entity, id.clone());
            }
        }
        if self.cs.counts.hand_known.mine {
            unknown_count += (self.cs.counts.hand.mine - self.cs.my_hand.len() as i64).max(0);
        }
        (!cards.is_empty() || unknown_count > 0).then_some(crate::tracker::session::HandCopyPool {
            source_entity,
            play_seq: block.related_pool_play_seq,
            cards,
            unknown_count,
        })
    }

    pub(super) fn remember_played_hand_copy(&mut self, entity: i64) {
        let Some(pool) = self
            .cs
            .opp_hand
            .get(&entity)
            .and_then(|card| self.confirmed_hand_copy_pool(card))
            .filter(|pool| pool.play_seq.is_some())
            .cloned()
        else {
            return;
        };
        let Some(seq) = pool.play_seq else { return };
        let record = self
            .cs
            .history
            .opp_play_pools
            .entry((pool.source_entity, seq))
            .or_insert_with(|| PlayedPoolEvidence::HandCopy {
                pool: pool.clone(),
                revealed: IndexMap::new(),
            });
        if !matches!(record, PlayedPoolEvidence::HandCopy { pool: saved, .. } if saved == &pool) {
            *record = PlayedPoolEvidence::Ambiguous;
        }
    }

    pub(super) fn remember_played_attack_pool(&mut self, entity: i64) {
        let Some(card) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        let Some(seq) = card.attack_pool_play_seq else {
            return;
        };
        let Some(pick) = self.confirmed_attack_pool_pick(card) else {
            return;
        };
        if let PlayedPoolEvidence::Attacks { source, values, .. } = self
            .cs
            .history
            .opp_play_pools
            .entry((pick.source_entity, seq))
            .or_insert_with(|| PlayedPoolEvidence::Attacks {
                source: pick.creator,
                values: Default::default(),
                revealed: IndexMap::new(),
            })
        {
            if *source == pick.creator {
                if let Some(attack) = pick.attack {
                    values.insert((attack, card.generation_hero.clone()));
                }
            }
        }
    }

    pub(in crate::tracker) fn player_effect_product(
        &self,
        effect: &str,
        face: &str,
    ) -> Option<&crate::cards_db::CardData> {
        self.cards.get_by_alias(face).filter(|card| match effect {
            crate::card_id::ASTROBIOLOGIST_EFFECT => card.card_type.as_deref() == Some("SPELL"),
            crate::card_id::LOCK_AND_LOAD_EFFECT => {
                card.is_constructed_card()
                    && (card.card_class.as_deref() == Some("HUNTER")
                        || card.classes.iter().flatten().any(|class| class == "HUNTER"))
            }
            "UNG_916e" => card.card_type.as_deref() == Some("MINION") && card.has_race("BEAST"),
            _ => false,
        })
    }

    pub(super) fn note_player_effect_reveal(
        &mut self,
        entity: i64,
        face: &str,
        creator: Option<&str>,
    ) {
        let Some(hand) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        let Some(actor) = hand
            .creator_pool_actor
            .as_ref()
            .filter(|actor| actor.player_effect_play.is_some())
        else {
            return;
        };
        let Some(key) = hand.generation_action else {
            return;
        };
        let Some(effect) = actor.displayed_source_card_id.as_deref() else {
            return;
        };
        if actor.displayed_source != Some(key.0)
            || creator.is_some_and(|source| source != effect)
            || hand.forged_in_hand
            || self
                .cs
                .displayed_hand_creators
                .get(&entity)
                .is_some_and(|shown| *shown != key.0)
            || hand.visible_card_id().is_some_and(|id| id != face)
            || self.player_effect_product(effect, face).is_none()
        {
            return;
        }
        if let Some(PlayedPoolEvidence::Creator { revealed, .. }) =
            self.cs.history.opp_play_pools.get_mut(&key)
        {
            revealed.entry(entity).or_insert_with(|| face.to_owned());
        }
    }

    pub(super) fn bind_tea_set_pair(&mut self, source: i64, cards: [i64; 2]) {
        if source <= 0
            || cards[0] == cards[1]
            || !cards.iter().all(|id| self.cs.opp_hand.contains_key(id))
        {
            return;
        }
        for (id, peer) in [(cards[0], cards[1]), (cards[1], cards[0])] {
            if let Some(hand) = self.cs.opp_hand.get_mut(&id) {
                hand.tea_set_twin = Some((source, peer));
            }
        }
        for id in cards {
            if let Some(face) = self.cs.opp_hand.get(&id).and_then(|h| h.card_id.clone()) {
                self.note_tea_set_face(id, &face, None);
            }
        }
    }

    pub(super) fn bind_fools_gold_pair(
        &mut self,
        source: i64,
        play_seq: NonZeroI64,
        cards: [i64; 2],
    ) {
        use crate::card_id::FOOLS_GOLD;
        use crate::tracker::session::CreatorPoolAction;

        let results = [(cards[0], "PIRATE"), (cards[1], "ELEMENTAL")];
        if source <= 0
            || cards[0] <= 0
            || cards[0] == cards[1]
            || !cards
                .iter()
                .copied()
                .filter(|&entity| entity > 0)
                .all(|entity| self.cs.opp_hand.contains_key(&entity))
            || results
                .iter()
                .filter(|(entity, _)| *entity > 0)
                .any(|(entity, race)| {
                    self.cs
                        .opp_hand
                        .get(entity)
                        .and_then(|card| card.visible_card_id())
                        .and_then(|id| self.cards.get_by_alias(id))
                        .is_some_and(|face| !face.has_race(race))
                })
        {
            return;
        }
        for (entity, race) in results.into_iter().filter(|(entity, _)| *entity > 0) {
            let bound = self
                .cs
                .opp_hand
                .get(&entity)
                .and_then(|card| self.confirmed_creator_pool_actor(card, FOOLS_GOLD))
                .is_some_and(|actor| {
                    actor.side == MatchSide::Opp
                        && actor.displayed_source == Some(source)
                        && actor.displayed_source_card_id.as_deref() == Some(FOOLS_GOLD)
                        && actor.action == Some(CreatorPoolAction::Play(play_seq))
                });
            if let Some(actor) = self
                .cs
                .opp_hand
                .get_mut(&entity)
                .and_then(|card| card.creator_pool_actor.as_mut())
                .filter(|_| bound)
            {
                actor.fools_gold_race = Some(race);
            }
        }
    }

    pub(super) fn bind_emergency_meeting_group(
        &mut self,
        source: i64,
        play_seq: NonZeroI64,
        cards: [i64; 3],
    ) {
        use crate::card_id::EMERGENCY_MEETING;
        use crate::rules::gen_pool::{card_matches_gen_pool_shape, gen_pool_card_of};
        use crate::tracker::session::{CreatorPoolAction, EmergencyMeetingProduct};

        let Some([crew, demon]) = self
            .rules
            .gen_pool_of(EMERGENCY_MEETING)
            .and_then(|pool| pool.any.as_deref())
        else {
            return;
        };
        let [left, middle, right] = cards;
        if left <= 0 {
            return;
        }
        let results = [
            (left, EmergencyMeetingProduct::Crewmate, crew),
            (middle, EmergencyMeetingProduct::Demon, demon),
            (right, EmergencyMeetingProduct::Crewmate, crew),
        ];
        if results
            .iter()
            .filter(|&&(id, _, _)| id > 0)
            .any(|&(id, _, filter)| {
                !self.cs.opp_hand.contains_key(&id)
                    || self
                        .cs
                        .opp_hand
                        .get(&id)
                        .and_then(|card| card.visible_card_id())
                        .and_then(|face| self.cards.get_by_alias(face))
                        .is_some_and(|face| {
                            !card_matches_gen_pool_shape(&gen_pool_card_of(face), filter)
                        })
            })
        {
            return;
        }
        for (id, product, _) in results.into_iter().filter(|&(id, _, _)| id > 0) {
            let bound = self
                .cs
                .opp_hand
                .get(&id)
                .and_then(|card| self.confirmed_creator_pool_actor(card, EMERGENCY_MEETING))
                .is_some_and(|actor| {
                    actor.side == MatchSide::Opp
                        && actor.displayed_source == Some(source)
                        && actor.action == Some(CreatorPoolAction::Play(play_seq))
                });
            if let Some(actor) = self
                .cs
                .opp_hand
                .get_mut(&id)
                .and_then(|card| card.creator_pool_actor.as_mut())
                .filter(|_| bound)
            {
                actor.emergency_meeting_product = Some(product);
            }
        }
    }

    pub(super) fn invalidate_tea_set_pair(&mut self, entity: i64) {
        let Some((source, peer)) = self.cs.opp_hand.get(&entity).and_then(|h| h.tea_set_twin)
        else {
            return;
        };
        for (id, other) in [(entity, peer), (peer, entity)] {
            if let Some(hand) = self
                .cs
                .opp_hand
                .get_mut(&id)
                .filter(|h| h.tea_set_twin == Some((source, other)))
            {
                hand.tea_set_twin = None;
                if hand.confirmed_choice.as_ref().is_some_and(|c| {
                    c.source_entity == source && c.source_card == crate::card_id::THISTLE_TEA_SET
                }) {
                    hand.confirmed_choice = None;
                }
            }
        }
    }

    pub(super) fn note_tea_set_face(&mut self, entity: i64, face: &str, creator: Option<&str>) {
        let Some(hand) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        let Some((source, peer)) = hand.tea_set_twin else {
            return;
        };
        if face.is_empty() || hand.forged_in_hand {
            return;
        }
        let Some(other) = self
            .cs
            .opp_hand
            .get(&peer)
            .filter(|h| h.tea_set_twin == Some((source, entity)))
        else {
            return;
        };
        if other.forged_in_hand {
            return;
        }
        if creator.is_some_and(|id| id != crate::card_id::THISTLE_TEA_SET)
            || self
                .cards
                .get_by_alias(face)
                .and_then(|card| card.card_type.as_deref())
                != Some("SPELL")
            || other.visible_card_id().is_some_and(|known| known != face)
            || self
                .cs
                .opp_hand
                .get(&entity)
                .and_then(|h| h.confirmed_choice.as_ref())
                .is_some_and(|choice| choice.card != face)
        {
            self.invalidate_tea_set_pair(entity);
            return;
        }
        if let Some(other) = self.cs.opp_hand.get_mut(&peer) {
            other.confirmed_choice = Some(crate::tracker::session::ChoiceIdentity {
                source_entity: source,
                source_card: crate::card_id::THISTLE_TEA_SET,
                card: face.to_owned(),
            });
        }
    }

    /// 战吼产物可能早于外层随从的入场事件。两个事件均以同一次 PLAY 开始前的场面为准。
    pub(super) fn active_soot_spewer_play(
        &self,
        id: &str,
        source: i64,
        controller: i64,
        seq: NonZeroI64,
    ) -> bool {
        let Some(before) = self.session_before_root_play(seq.get()) else {
            return false;
        };
        if controller <= 0
            || controller == before.my_player_id
            || crate::card_id::soot_spewer_had_no_battlecry(id, before.meta.build_number)
            || (id == "GVG_123" && before.meta.build_number.unwrap_or_default() <= 0)
        {
            return false;
        }
        before.minions_in_play.iter().any(|(&entity, minion)| {
            entity != source
                && minion.controller == controller
                && self
                    .cards
                    .get_by_alias(&minion.card_id)
                    .is_some_and(|c| c.has_race("MECHANICAL"))
                && before.board_minion_is_dying_or_dormant(entity) == Some(false)
        })
    }

    fn is_fire_spell(&self, face: &str) -> bool {
        self.cards.get_by_alias(face).is_some_and(|card| {
            card.card_type.as_deref() == Some("SPELL")
                && card.spell_school.as_deref() == Some("FIRE")
        })
    }

    /// A named SHOW_ENTITY can reveal a created card before it leaves the hand.
    pub(super) fn note_created_hand_reveal(&mut self, entity: i64, face: &str, creator: &str) {
        let Some(hand) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        let Some((source, seq)) = hand.generation_action else {
            return;
        };
        if hand.origin != OppHandOrigin::Created
            || (crate::card_id::is_soot_spewer(creator) && !self.is_fire_spell(face))
            || hand.private_discover_draw(Some(creator))
            || hand.forged_in_hand
            || hand.visible_card_id().is_some_and(|known| known != face)
            || self
                .cs
                .displayed_hand_creators
                .get(&entity)
                .is_some_and(|shown| *shown != source)
        {
            return;
        }
        let Some(actor) = self.confirmed_creator_pool_actor(hand, creator) else {
            return;
        };
        if actor.side != MatchSide::Opp
            || actor.public_hand_birth.is_some_and(|birth| {
                matches!(
                    birth.effect,
                    crate::card_id::PublicHandEffect::SizedCopy { .. }
                )
            })
            || actor.displayed_source != Some(source)
            || actor.displayed_source_card_id.as_deref() != Some(creator)
            || actor
                .action
                .as_ref()
                .is_none_or(|action| action.seq() != seq)
        {
            return;
        }
        if let Some(PlayedPoolEvidence::Creator { revealed, .. }) =
            self.cs.history.opp_play_pools.get_mut(&(source, seq))
        {
            revealed.entry(entity).or_insert_with(|| face.to_owned());
        }
    }

    pub(super) fn remember_played_creator_pool(&mut self, entity: i64) {
        use crate::card_id::{
            fixed_public_hand_card, PublicHandEffect, BREAKOUT_ARCHITECT, TINKER,
        };

        let Some(card) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        let Some(creator) = card
            .creator_pool_actor
            .as_ref()
            .and_then(|actor| actor.displayed_source_card_id.as_deref())
        else {
            return;
        };
        if creator == crate::card_id::SCION_OF_INSIGHT {
            self.remember_scion_choice(entity, None);
            return;
        }
        let breakout = creator == BREAKOUT_ARCHITECT;
        let fixed = fixed_public_hand_card(creator).is_some();
        let direct_copy = card
            .creator_pool_actor
            .as_ref()
            .and_then(|actor| actor.public_hand_birth)
            .map(|birth| birth.effect)
            .filter(|effect| {
                matches!(
                    effect,
                    PublicHandEffect::SizedCopy { .. } | PublicHandEffect::DefeatedMinionCopy
                )
            });
        let cost_bound_discover = crate::card_id::discovers_at_resolved_cost(creator);
        let required_effect = match creator {
            BREAKOUT_ARCHITECT => Some(PublicHandEffect::BreakoutSpell),
            _ if fixed => Some(PublicHandEffect::Fixed),
            _ => direct_copy,
        };
        let observed_filter = self.observed_creator_filter(creator, entity);
        let eligible = if creator == crate::card_id::MUROZOND {
            self.confirmed_public_hand_birth(card)
                .is_some_and(|(_, _, birth)| {
                    matches!(birth.effect, PublicHandEffect::FabledBundle(_))
                })
        } else if creator == TINKER {
            self.confirmed_public_hand_birth(card)
                .is_some_and(|(_, _, birth)| {
                    matches!(birth.effect, PublicHandEffect::Assembly { .. })
                })
        } else if let Some(required) = required_effect {
            self.confirmed_public_hand_birth(card)
                .is_some_and(|(actor, _, birth)| {
                    use crate::tracker::session::CreatorPoolAction;
                    birth.effect == required
                        && (!fixed
                            || match actor.action.as_ref() {
                                Some(CreatorPoolAction::Location(_)) => {
                                    crate::card_id::fixed_location_hand_card(creator).is_some()
                                }
                                Some(CreatorPoolAction::Trigger(_)) => {
                                    crate::card_id::fixed_trigger_hand_card(creator).is_some()
                                }
                                Some(CreatorPoolAction::Play(_)) => {
                                    crate::card_id::strip_set_prefix(creator)
                                        == crate::card_id::GORGONZORMU
                                        || crate::card_id::fixed_play_hand_card(creator).is_some()
                                }
                                _ => false,
                            })
                })
        } else if cost_bound_discover {
            // 结算时刻决定费用上限；公开结果可由来源打出、手牌实体与后续揭示共同印证。
            card.creator_pool_actor.as_ref().is_some_and(|actor| {
                matches!(
                    actor.action,
                    Some(crate::tracker::session::CreatorPoolAction::Play(_))
                )
            })
        } else if self.is_opp_deck_gen_pool(creator) || self.is_died_gen_pool(creator) {
            true
        } else {
            observed_filter.is_some()
        };
        if !eligible || card.private_discover_draw(Some(creator)) {
            return;
        }
        let actor = if fixed || direct_copy.is_some() || creator == crate::card_id::MUROZOND {
            self.confirmed_public_hand_birth(card)
                .map(|(actor, _, _)| actor)
        } else {
            self.confirmed_creator_pool_actor(card, creator)
        };
        let Some(actor) = actor.filter(|actor| {
            actor.side == MatchSide::Opp
                && (actor.hero.class.is_some()
                    || fixed
                    || direct_copy.is_some()
                    || breakout
                    || cost_bound_discover
                    || observed_filter.is_some()
                    || self.is_opp_deck_gen_pool(creator)
                    || self.is_died_gen_pool(creator)
                    || creator == crate::card_id::MUROZOND)
        }) else {
            return;
        };
        if card
            .creator_card_id
            .as_deref()
            .is_some_and(|id| id != creator)
        {
            return;
        }
        let (Some(source), Some(action)) = (actor.displayed_source, actor.action.as_ref()) else {
            return;
        };
        let seq = action.seq();
        let actor = actor.clone();
        let public_face = (fixed || direct_copy.is_some())
            .then(|| card.card_id.clone())
            .flatten();
        if let Some(PublicHandEffect::FabledBundle(Some(power))) =
            actor.public_hand_birth.map(|birth| birth.effect)
        {
            self.note_murozond_member(entity, source, power, None);
        }
        if let Some(proxy) = actor.dark_gift_proxy {
            self.cs
                .history
                .opp_dark_gift_births
                .entry(entity)
                .or_insert(crate::tracker::session::DarkGiftHandBirth { source, seq, proxy });
        }
        self.record_played_creator_pool(actor, breakout);
        if !breakout
            && matches!(
                self.cs.history.opp_play_pools.get(&(source, seq)),
                Some(PlayedPoolEvidence::Creator { .. })
            )
        {
            if let Some(card) = self.cs.opp_hand.get_mut(&entity) {
                card.generation_action.get_or_insert((source, seq));
            }
        }
        if let Some(face) = public_face {
            self.note_fixed_hand_result(entity, &face, None);
        }
    }

    pub(in crate::tracker) fn remember_scion_choice(
        &mut self,
        entity: i64,
        revealed_id: Option<&str>,
    ) {
        use crate::tracker::session::CreatorPoolAction;
        let Some(hand) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        let id = crate::card_id::SCION_OF_INSIGHT;
        let Some(actor) = self.confirmed_creator_pool_actor(hand, id) else {
            return;
        };
        let (Some(source), Some(CreatorPoolAction::Play(seq))) =
            (actor.displayed_source, actor.action.as_ref())
        else {
            return;
        };
        if actor.displayed_source_card_id.as_deref() != Some(id)
            || actor.side != MatchSide::Opp
            || self
                .cs
                .displayed_hand_creators
                .get(&entity)
                .is_some_and(|creator| *creator != source)
            || hand.forged_in_hand
            || hand.private_discover_draw(Some(id))
            || revealed_id
                .zip(hand.visible_card_id())
                .is_some_and(|(new, old)| new != old)
        {
            return;
        }
        let key = (source, *seq);
        let choice = (actor.hero.clone(), hand.scion_runes);
        let evidence = self
            .cs
            .history
            .opp_play_pools
            .entry(key)
            .or_insert_with(|| PlayedPoolEvidence::Scion {
                picks: IndexMap::new(),
                revealed: IndexMap::new(),
            });
        if let PlayedPoolEvidence::Scion { picks, revealed } = evidence {
            picks.insert(entity, choice);
            if let Some(id) = revealed_id {
                revealed.entry(entity).or_insert_with(|| id.to_owned());
            }
            if let Some(hand) = self.cs.opp_hand.get_mut(&entity) {
                hand.generation_action = Some(key);
            }
        }
    }

    pub(super) fn note_murozond_member(
        &mut self,
        entity: i64,
        source: i64,
        power: std::num::NonZeroI64,
        id: Option<&str>,
    ) {
        let member = self.cs.murozond_members.entry(entity).or_insert(
            crate::tracker::session::FabledHandMember {
                source,
                power,
                original: None,
            },
        );
        if member.source == source && member.power == power && member.original.is_none() {
            member.original = id.filter(|id| !id.is_empty()).map(str::to_owned);
        }
    }

    pub(super) fn note_murozond_reveal(&mut self, entity: i64, id: &str, creator: Option<&str>) {
        let Some(hand) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        if hand.forged_in_hand
            || hand.visible_card_id().is_some_and(|visible| visible != id)
            || creator.is_some_and(|id| id != crate::card_id::MUROZOND)
        {
            return;
        }
        let Some((actor, _, birth)) = self.confirmed_public_hand_birth(hand) else {
            return;
        };
        let (Some(source), crate::card_id::PublicHandEffect::FabledBundle(Some(power))) =
            (actor.displayed_source, birth.effect)
        else {
            return;
        };
        self.note_murozond_member(entity, source, power, Some(id));
    }

    pub(super) fn note_fixed_hand_result(
        &mut self,
        entity: i64,
        card_id: &str,
        creator: Option<&str>,
    ) {
        let Some(hand) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        let Some((actor, source_id, birth)) = self.confirmed_public_hand_birth(hand) else {
            return;
        };
        let expected = match birth.effect {
            crate::card_id::PublicHandEffect::Fixed => {
                crate::card_id::fixed_public_hand_card(source_id)
            }
            crate::card_id::PublicHandEffect::SizedCopy { gigantic } if !hand.forged_in_hand => {
                self.rules
                    .card_families()
                    .and_then(|families| families.sized_play_copy(source_id, gigantic))
                    .filter(|&face| hand.visible_card_id().is_none_or(|id| id == face))
            }
            crate::card_id::PublicHandEffect::DefeatedMinionCopy if !hand.forged_in_hand => birth
                .target_dbf
                .and_then(|dbf| self.cards.get_by_dbf(dbf))
                .map(|card| card.id.as_str()),
            _ => None,
        };
        if expected != Some(card_id) || creator.is_some_and(|id| id != source_id) {
            return;
        }
        let Some((source, action)) = actor.displayed_source.zip(actor.action.as_ref()) else {
            return;
        };
        if let Some(PlayedPoolEvidence::Creator { revealed, .. }) = self
            .cs
            .history
            .opp_play_pools
            .get_mut(&(source, action.seq()))
        {
            revealed.entry(entity).or_insert_with(|| card_id.to_owned());
        }
    }

    pub(in crate::tracker) fn record_played_creator_pool(
        &mut self,
        actor: CreatorPoolActor,
        breakout: bool,
    ) {
        let (Some(source), Some(action)) = (actor.displayed_source, actor.action.as_ref()) else {
            return;
        };
        let seq = action.seq();
        let record = self
            .cs
            .history
            .opp_play_pools
            .entry((source, seq))
            .or_insert_with(|| {
                if breakout {
                    PlayedPoolEvidence::Breakout {
                        actor: Box::new(actor.clone()),
                        revealed: IndexMap::new(),
                    }
                } else {
                    PlayedPoolEvidence::Creator {
                        actor: Box::new(actor.clone()),
                        revealed: IndexMap::new(),
                    }
                }
            });
        let saved = match record {
            PlayedPoolEvidence::Creator { actor, .. } if !breakout => Some(actor.as_mut()),
            PlayedPoolEvidence::Breakout { actor, .. } if breakout => Some(actor.as_mut()),
            _ => None,
        };
        if let Some(saved) = saved.filter(|saved| {
            saved.hero == actor.hero
                && saved.opponent_class == actor.opponent_class
                && saved.opponent_class_changed == actor.opponent_class_changed
                && saved.discover_cost == actor.discover_cost
                && saved.sands_of_time_rewound == actor.sands_of_time_rewound
                && saved.player_effect_play == actor.player_effect_play
        }) {
            if saved.deck_candidates != actor.deck_candidates {
                saved.deck_candidates = None;
            }
        } else {
            *record = PlayedPoolEvidence::Ambiguous;
        }
    }

    pub(in crate::tracker) fn direct_collectible_spell_source(&self, source: &str) -> bool {
        use crate::rules::gen_pool::GenPoolSource;
        self.rules.gen_pool_of(source).is_some_and(|filter| {
            (filter.card_type.as_deref() == Some("SPELL")
                || filter
                    .types
                    .as_ref()
                    .is_some_and(|types| types.iter().any(|kind| kind == "SPELL")))
                && matches!(filter.source, None | Some(GenPoolSource::Collectible))
        })
    }

    pub(in crate::tracker) fn direct_pool_actor(
        &self,
        controller: i64,
        source: i64,
        source_id: &str,
        action: Option<crate::tracker::session::CreatorPoolAction>,
    ) -> CreatorPoolActor {
        let opponent_class = self.current_pool_hero_class(self.cs.my_player_id);
        let opponent_class_changed = self
            .class_of_player(self.cs.my_player_id)
            .is_some_and(|initial| Some(&initial) != opponent_class.as_ref());
        CreatorPoolActor {
            side: MatchSide::Opp,
            hero: self.generation_hero(controller),
            opponent_class,
            opponent_class_changed,
            displayed_source: Some(source),
            displayed_source_card_id: Some(source_id.to_owned()),
            player_effect_play: None,
            dark_gift_proxy: None,
            creator_proxy: None,
            deck_candidates: action
                .is_some()
                .then(|| self.birth_pool_snapshot(source_id, MatchSide::Opp))
                .flatten(),
            opponent_deck_spells_at_birth: (action.is_some()
                && strip_set_prefix(source_id) == crate::card_id::HIPSTER)
                .then(|| {
                    self.confirmed_opponent_deck_spells(MatchSide::Opp)
                        .into_boxed_slice()
                }),
            confirmed_by_creator: false,
            action,
            discover_cost: None,
            sands_of_time_rewound: None,
            primus_ability: None,
            moon_blessing: None,
            public_hand_birth: None,
            fools_gold_race: None,
            emergency_meeting_product: None,
        }
    }

    pub(super) fn record_hand_discovery(
        &mut self,
        source: i64,
        source_card: &str,
        play_seq: NonZeroI64,
        controller: i64,
        cards: &[crate::events::HandDiscoveryCard],
    ) {
        use crate::events::HandDiscoveryKind;
        use crate::tracker::session::HandTemporary;

        if controller <= 0 || source <= 0 || self.bg.bg_mode {
            return;
        }
        let temporary_draw = strip_set_prefix(source_card) == crate::card_id::CURSED_CATACOMBS;
        let mine = controller == self.cs.my_player_id;
        let opponent = self.is_opponent_controller(controller);
        let record = self
            .cs
            .history
            .hand_discoveries
            .entry((source, play_seq))
            .or_insert_with(|| crate::tracker::session::HandDiscoveryHistory {
                source: source_card.to_owned(),
                controller,
                cards: IndexMap::new(),
            });
        if record.source != source_card || record.controller != controller {
            return;
        }
        for card in cards {
            let counterfeit = card.kind == HandDiscoveryKind::Counterfeit;
            if card.entity_id <= 0
                || card.recipient <= 0
                || counterfeit == (card.recipient == controller)
                || card
                    .card_id
                    .as_deref()
                    .is_some_and(|face| !card.kind.matches_face(source_card, face))
            {
                continue;
            }
            let previous = record
                .cards
                .entry(card.entity_id)
                .or_insert_with(|| card.clone());
            if previous.kind == card.kind
                && previous.recipient == card.recipient
                && previous.card_id.is_none()
            {
                previous.card_id.clone_from(&card.card_id);
            }
            if temporary_draw
                && card.kind == HandDiscoveryKind::Selected
                && ((mine && self.cs.my_hand.contains_key(&card.entity_id))
                    || (opponent && self.cs.opp_hand.contains_key(&card.entity_id)))
            {
                self.cs
                    .hand_temporary
                    .entry(card.entity_id)
                    .or_insert(HandTemporary::FromDeckDiscover);
            }
        }
    }

    pub(super) fn note_hand_discovery_reveal(&mut self, ev: &RevealEv<'_>) {
        if ev.identity_changed == Some(true) {
            self.forget_unrevealed_hand_discovery(ev.entity_id);
            return;
        }
        if ev.card_id.is_empty() {
            return;
        }
        for record in self.cs.history.hand_discoveries.values_mut() {
            let Some(card) = record
                .cards
                .get_mut(&ev.entity_id)
                .filter(|card| card.card_id.is_none())
            else {
                continue;
            };
            if card.recipient == ev.controller && card.kind.matches_face(&record.source, ev.card_id)
            {
                card.card_id = Some(ev.card_id.to_owned());
            }
        }
    }

    pub(super) fn forget_unrevealed_hand_discovery(&mut self, entity: i64) {
        for record in self.cs.history.hand_discoveries.values_mut() {
            if record
                .cards
                .get(&entity)
                .is_some_and(|card| card.card_id.is_none())
            {
                record.cards.swap_remove(&entity);
            }
        }
    }

    pub(super) fn note_received_effect_result(&mut self, ev: &ZoneEv<'_>) {
        let play = ev.block_ctx.received_from_opponent_play;
        if play.is_none() && ev.block_ctx.related_pool_trigger_seq.is_none() {
            return;
        }
        let (Some(source), Some(face), Some(origin)) = (
            ev.block_ctx.creator_entity_id,
            ev.creator_card_id,
            ev.block_ctx.origin.as_deref(),
        ) else {
            return;
        };
        if play.is_some()
            && ev.to == "HAND"
            && strip_set_prefix(face) == crate::card_id::GRIFTAH_TRUSTED_VENDOR
        {
            return;
        }
        if !matches!(ev.from, "CREATED" | "SETASIDE")
            || ev.from_controller.is_some()
            || ev.synthesized_snapshot
            || ev.identity_changed
            || ev.card_id.is_empty()
            || face.is_empty()
            || origin.definition != crate::events::OriginDefinition::LiveCreationObserved
            || origin.initial_controller != Some(ev.controller)
            || origin.identity_changed
            || origin.transformed_from_card.is_some_and(|dbf| dbf > 0)
            || origin.forged == Some(true)
            || origin
                .displayed_creator
                .as_ref()
                .is_some_and(|creator| creator.entity_id > 0 && creator.entity_id != source.get())
        {
            return;
        }
        let Some(seq) = play else {
            if ev.to == "HAND"
                && ev.controller == self.cs.my_player_id
                && ev.controller > 0
                && ev.block_ctx.creator_controller > 0
                && ev.block_ctx.creator_controller != ev.controller
                && ev.block_ctx.block_controller == ev.block_ctx.creator_controller
                && !ev.setup_phase
                && !ev.during_mulligan
                && origin
                    .creator
                    .as_ref()
                    .is_some_and(|c| c.entity_id == source.get())
                && crate::card_id::opponent_trigger_gift_type(face).is_some_and(|kind| {
                    self.cards.get_by_alias(ev.card_id).is_some_and(|card| {
                        card.collectible && card.card_type.as_deref() == Some(kind)
                    })
                })
            {
                self.cs
                    .history
                    .received_trigger_gifts
                    .entry(ev.entity_id)
                    .or_insert_with(|| crate::tracker::session::TriggerGift {
                        source_entity: source.get(),
                        source_card: face.to_owned(),
                        card_id: ev.card_id.to_owned(),
                    });
            }
            return;
        };
        let board_type = (ev.to == "PLAY").then(|| self.zone_card_type(ev)).flatten();
        if ev.to != "HAND" && !matches!(board_type.as_deref(), Some("MINION" | "WEAPON")) {
            return;
        }
        let record = self
            .cs
            .history
            .opp_play_products
            .entry((source.get(), seq))
            .or_insert_with(|| crate::tracker::session::PlayProducts {
                source: face.to_owned(),
                ..Default::default()
            });
        if record.source == face {
            if board_type.as_deref() == Some("MINION") {
                let (attack, health) = ev.block_ctx.summon_stats;
                record
                    .summoned_for_us
                    .entry(ev.entity_id)
                    .or_insert_with(|| crate::tracker::session::SummonedMinion {
                        card_id: ev.card_id.to_owned(),
                        attack,
                        health,
                    });
                return;
            }
            let products = if board_type.as_deref() == Some("WEAPON") {
                &mut record.equipped_for_us
            } else {
                &mut record.given_to_us
            };
            products
                .entry(ev.entity_id)
                .or_insert_with(|| ev.card_id.to_owned());
        }
    }

    /// 在「临时」关键词正式引入前的旧日志里，可见手牌也可能具有临时弃置属性。
    pub(super) fn note_visible_temporary_hand_birth(&mut self, ev: &ZoneEv<'_>) {
        use crate::tracker::session::{CreatorPoolAction, HandTemporary};
        let block = ev.block_ctx;
        if ev.to != "HAND"
            || !matches!(ev.from, "CREATED" | "SETASIDE")
            || ev.card_id.is_empty()
            || ev.setup_phase
            || ev.during_mulligan
            || ev.synthesized_snapshot
            || ev.identity_changed
            || ev.from_controller.is_some()
            || block.in_game_reset
            || self.bg.bg_mode
            || ev.controller <= 0
        {
            return;
        }
        let Some(id) = ev.creator_card_id.filter(|id| {
            self.rules
                .card_families()
                .is_some_and(|families| families.is_temporary_hand_card_creator(id))
        }) else {
            return;
        };
        let Some(origin) = block.origin.as_deref() else {
            return;
        };
        let Some(creator) = origin.creator.as_ref() else {
            return;
        };
        if origin.definition != crate::events::OriginDefinition::LiveCreationObserved
            || origin.initial_controller != Some(ev.controller)
            || origin.identity_changed
            || creator.controller != ev.controller
            || block.block_source_entity != Some(creator.entity_id)
            || origin
                .displayed_creator
                .as_ref()
                .is_some_and(|shown| shown.entity_id != creator.entity_id)
        {
            return;
        }
        let action = block
            .location_activation
            .clone()
            .map(CreatorPoolAction::Location)
            .or_else(|| block.direct_created_play_seq.map(CreatorPoolAction::Play))
            .or_else(|| {
                block
                    .related_pool_trigger_seq
                    .map(CreatorPoolAction::Trigger)
            });
        if let Some(action) = action.filter(|action| action.matches_temporary_source(id)) {
            self.cs
                .hand_temporary
                .entry(ev.entity_id)
                .or_insert(HandTemporary::Generated {
                    source: creator.entity_id,
                    action,
                });
        }
    }

    /// Generated cards may already have a public identity when they enter the opponent's hand.
    pub(super) fn note_public_generated_hand_result(&mut self, ev: &ZoneEv<'_>) {
        if ev.to != "HAND"
            || !matches!(ev.from, "CREATED" | "SETASIDE")
            || self.bg.bg_mode
            || self.cs.my_player_id <= 0
            || ev.controller <= 0
            || ev.controller == self.cs.my_player_id
            || ev.from_controller.is_some()
            || ev.setup_phase
            || ev.during_mulligan
            || ev.synthesized_snapshot
            || ev.identity_changed
            || ev.block_ctx.in_game_reset
        {
            return;
        }
        use crate::tracker::session::CreatorPoolAction;
        let Some(origin) = ev.block_ctx.origin.as_deref() else {
            return;
        };
        if origin.definition != crate::events::OriginDefinition::LiveCreationObserved
            || origin.initial_controller != Some(ev.controller)
            || origin.identity_changed
            || origin.forged == Some(true)
            || origin.transformed_from_card.is_some_and(|dbf| dbf > 0)
        {
            return;
        }
        let (source, source_id, action) = if let Some(proxy) = ev.block_ctx.dark_gift_hand_proxy {
            let (Some(parent), Some(seq)) = (
                &ev.block_ctx.dark_gift_creator,
                ev.block_ctx.related_pool_play_seq,
            ) else {
                return;
            };
            if ev.creator_card_id != Some(crate::card_id::DARK_GIFT_PROXY)
                || origin
                    .creator
                    .as_ref()
                    .is_none_or(|c| c.entity_id != proxy.get())
                || origin
                    .displayed_creator
                    .as_ref()
                    .is_none_or(|c| c.entity_id != parent.entity_id || c.card_id != parent.card_id)
            {
                return;
            }
            (
                parent.entity_id,
                parent.card_id.as_str(),
                CreatorPoolAction::Play(seq),
            )
        } else {
            let action = ev
                .block_ctx
                .direct_created_play_seq
                .map(CreatorPoolAction::Play)
                .or_else(|| {
                    ev.block_ctx
                        .related_pool_trigger_seq
                        .map(CreatorPoolAction::Trigger)
                });
            let (Some(source), Some(id), Some(action)) =
                (ev.block_ctx.creator_entity_id, ev.creator_card_id, action)
            else {
                return;
            };
            if origin
                .creator
                .as_ref()
                .is_none_or(|c| c.entity_id != source.get())
                || origin
                    .displayed_creator
                    .as_ref()
                    .is_some_and(|c| c.entity_id != source.get())
            {
                return;
            }
            (source.get(), id, action)
        };
        if source_id == crate::card_id::MUROZOND {
            let Some(crate::card_id::PublicHandEffect::FabledBundle(Some(power))) =
                ev.block_ctx.public_hand_effect
            else {
                return;
            };
            self.note_murozond_member(ev.entity_id, source, power, Some(ev.card_id));
            if ev.card_id.is_empty() {
                return;
            }
        } else if source_id == crate::card_id::SAXOPHONE_SOLOIST {
            if ev.card_id != source_id || !matches!(action, CreatorPoolAction::Play(_)) {
                return;
            }
        } else if !self
            .cards
            .get_by_alias(ev.card_id)
            .is_some_and(|card| card.collectible)
            || if crate::card_id::discovers_at_resolved_cost(source_id) {
                ev.block_ctx.cost_bound_discover.is_none()
                    || !matches!(action, CreatorPoolAction::Play(_))
            } else {
                self.observed_creator_filter(source_id, ev.entity_id)
                    .is_none()
            }
        {
            return;
        }
        if crate::card_id::is_soot_spewer(source_id)
            && (!matches!(action, CreatorPoolAction::Play(seq)
                if self.active_soot_spewer_play(source_id, source, ev.controller, seq))
                || !self.is_fire_spell(ev.card_id))
        {
            return;
        }
        if crate::card_id::strip_set_prefix(source_id) == crate::card_id::BLOODSCALP_STRATEGIST
            && (!matches!(action, CreatorPoolAction::Play(_))
                || self.weapon_slot(ev.controller).flatten().is_none()
                || self
                    .cards
                    .get_by_alias(ev.card_id)
                    .and_then(|card| card.card_type.as_deref())
                    != Some("SPELL"))
        {
            return;
        }
        let seq = action.seq();
        let mut actor = self.direct_pool_actor(ev.controller, source, source_id, Some(action));
        actor.discover_cost = ev.block_ctx.cost_bound_discover.and_then(|pick| pick.cost);
        if !crate::card_id::player_generator_sources(source_id).is_empty() {
            actor.player_effect_play = self
                .cs
                .opp_hand
                .get(&ev.entity_id)
                .and_then(|hand| self.confirmed_creator_pool_actor(hand, source_id))
                .filter(|birth| {
                    birth.displayed_source == Some(source) && birth.action == actor.action
                })
                .and_then(|birth| birth.player_effect_play);
        }
        actor.confirmed_by_creator = true;
        self.record_played_creator_pool(actor, false);
        if let Some(PlayedPoolEvidence::Creator { actor, revealed }) =
            self.cs.history.opp_play_pools.get_mut(&(source, seq))
        {
            if actor.displayed_source_card_id.as_deref() == Some(source_id) {
                revealed
                    .entry(ev.entity_id)
                    .or_insert_with(|| ev.card_id.to_owned());
                if let Some(hand) = self.cs.opp_hand.get_mut(&ev.entity_id) {
                    hand.generation_action = Some((source, seq));
                }
            }
        }
    }

    pub(super) fn note_footsteps_reveal(&mut self, entity: i64, card_id: &str) {
        if card_id.is_empty() || self.cs.forged_entities.contains(&entity) {
            return;
        }
        let Some((carrier, Some(seq))) = self
            .cs
            .opp_hand
            .get(&entity)
            .filter(|hand| !hand.forged_in_hand)
            .and_then(|hand| hand.footsteps_carrier)
        else {
            return;
        };
        if let Some(choice) = self
            .cs
            .history
            .opp_footsteps_choices
            .get_mut(&(carrier.get(), seq))
            .and_then(|list| {
                list.iter_mut()
                    .find(|choice| choice.hand == entity && choice.selected.is_none())
            })
        {
            choice.selected = Some(card_id.to_owned());
        }
    }

    pub(super) fn reject_public_hand_result_creator(&mut self, entity: i64, creator: i64) {
        if self
            .cs
            .opp_hand
            .get(&entity)
            .and_then(|hand| hand.tea_set_twin)
            .is_some_and(|(source, _)| source != creator)
        {
            self.invalidate_tea_set_pair(entity);
        }
        if creator > 0
            && self
                .cs
                .history
                .received_trigger_gifts
                .get(&entity)
                .is_some_and(|gift| gift.source_entity != creator)
        {
            self.cs.history.received_trigger_gifts.shift_remove(&entity);
        }
        if self
            .cs
            .murozond_members
            .get(&entity)
            .is_some_and(|member| creator > 0 && member.source != creator)
        {
            self.cs.murozond_members.swap_remove(&entity);
        }
        let Some(hand) = self.cs.opp_hand.get_mut(&entity) else {
            return;
        };
        if let Some((carrier, seq)) = hand
            .footsteps_carrier
            .filter(|(id, _)| creator > 0 && id.get() != creator)
        {
            hand.footsteps_carrier = None;
            self.cs
                .followup_discover_enchants
                .retain(|_, (_, target)| *target != Some(entity));
            if let Some(key) = seq.map(|seq| (carrier.get(), seq)) {
                let choices = &mut self.cs.history.opp_footsteps_choices;
                if let Some(list) = choices.get_mut(&key) {
                    list.retain(|choice| choice.hand != entity);
                    if list.is_empty() {
                        choices.swap_remove(&key);
                    }
                }
            }
        }
        if hand
            .trust_fall
            .as_ref()
            .is_some_and(|pick| creator > 0 && pick.source != creator)
        {
            hand.trust_fall = None;
        }
        if hand
            .ivory_discovery
            .as_ref()
            .is_some_and(|pick| creator > 0 && pick.source != creator)
        {
            hand.ivory_discovery = None;
        }
        if hand
            .unchosen_options
            .as_ref()
            .is_some_and(|choice| creator > 0 && choice.source != creator)
        {
            hand.unchosen_options = None;
        }
        if let Some(actor) = hand.creator_pool_actor.as_mut() {
            if actor.displayed_source != Some(creator)
                && actor.public_hand_birth.is_some_and(|birth| {
                    matches!(
                        birth.effect,
                        crate::card_id::PublicHandEffect::Assembly { .. }
                            | crate::card_id::PublicHandEffect::DefeatedMinionCopy
                    )
                })
            {
                actor.public_hand_birth = None;
            }
        }
        let Some(key) = hand
            .generation_action
            .filter(|(source, _)| creator > 0 && creator != *source)
        else {
            return;
        };
        if let Some(PlayedPoolEvidence::Scion { picks, revealed }) =
            self.cs.history.opp_play_pools.get_mut(&key)
        {
            picks.shift_remove(&entity);
            revealed.shift_remove(&entity);
            hand.scion_runes = 0;
            hand.generation_action = None;
            return;
        }
        if hand.visible_card_id().is_some() {
            if let Some(PlayedPoolEvidence::Creator { revealed, .. }) =
                self.cs.history.opp_play_pools.get_mut(&key)
            {
                if revealed.shift_remove(&entity).is_some() {
                    hand.generation_action = None;
                }
            }
        }
    }

    /// An actual cast enters PLAY. The unused candidates from the same effect stay in SETASIDE.
    pub(super) fn note_direct_spell_result(&mut self, ev: &ZoneEv<'_>) {
        if ev.to != "PLAY"
            || !matches!(ev.from, "CREATED" | "SETASIDE")
            || ev.controller <= 0
            || self.cs.my_player_id <= 0
            || ev.controller == self.cs.my_player_id
            || ev.from_controller.is_some()
            || ev.identity_changed
            || ev.setup_phase
            || ev.synthesized_snapshot
            || ev.block_ctx.in_game_reset
        {
            return;
        }
        let (Some(source), Some(source_id), Some(seq), Some(origin)) = (
            ev.block_ctx.creator_entity_id,
            ev.creator_card_id,
            ev.block_ctx.direct_created_play_seq,
            ev.block_ctx.origin.as_deref(),
        ) else {
            return;
        };
        if origin.definition != crate::events::OriginDefinition::LiveCreationObserved
            || origin.identity_changed
            || origin.forged == Some(true)
            || origin.transformed_from_card.is_some_and(|dbf| dbf > 0)
            || origin
                .creator
                .iter()
                .chain(origin.displayed_creator.iter())
                .any(|creator| {
                    creator.entity_id > 0
                        && (creator.entity_id != source.get()
                            || (!creator.card_id.is_empty() && creator.card_id != source_id))
                })
            || !self.direct_collectible_spell_source(source_id)
            || !self
                .cards
                .get_by_alias(ev.card_id)
                .is_some_and(|card| card.collectible && card.card_type.as_deref() == Some("SPELL"))
        {
            return;
        }
        let mut actor = self.direct_pool_actor(
            ev.controller,
            source.get(),
            source_id,
            Some(crate::tracker::session::CreatorPoolAction::Play(seq)),
        );
        actor.confirmed_by_creator = true;
        self.record_played_creator_pool(actor, false);
        if let Some(PlayedPoolEvidence::Creator { actor, revealed }) =
            self.cs.history.opp_play_pools.get_mut(&(source.get(), seq))
        {
            if actor.displayed_source_card_id.as_deref() == Some(source_id) {
                revealed
                    .entry(ev.entity_id)
                    .or_insert_with(|| ev.card_id.to_owned());
            }
        }
    }

    pub(in crate::tracker) fn is_spell_card(&self, id: &str) -> bool {
        self.cards
            .get_by_alias(id)
            .is_some_and(|card| card.card_type.as_deref() == Some("SPELL"))
    }

    pub(super) fn note_deck_cast_result(&mut self, ev: &ZoneEv<'_>) {
        let (Some(action), Some(source), Some(card_id)) = (
            ev.block_ctx.deck_cast_action,
            ev.block_ctx.block_source_entity,
            ev.block_ctx.draw_source_card_id.as_deref(),
        ) else {
            return;
        };
        if self.cs.my_player_id <= 0
            || ev.controller <= 0
            || ev.controller == self.cs.my_player_id
            || ev.setup_phase
            || ev.synthesized_snapshot
            || ev.identity_changed
            || ev.from_controller.is_some()
            || ev.block_ctx.in_game_reset
        {
            return;
        }
        let hidden = ev.card_id.is_empty();
        let secret_only = crate::card_id::casts_secret_from_deck(card_id);
        if (hidden && (ev.to != "SECRET" || (!secret_only && !ev.block_ctx.entering_secret)))
            || (!hidden
                && (!self.is_spell_card(ev.card_id)
                    || (secret_only && !self.is_secret_card(Some(ev.card_id)))))
        {
            return;
        }
        let seq = action.seq();
        let evidence = self
            .cs
            .history
            .opp_play_pools
            .entry((source, seq))
            .or_insert_with(|| PlayedPoolEvidence::DeckCast {
                source: card_id.to_owned(),
                action,
                revealed: IndexMap::new(),
            });
        let PlayedPoolEvidence::DeckCast {
            source: recorded,
            action: recorded_action,
            revealed,
        } = evidence
        else {
            return;
        };
        if recorded != card_id || *recorded_action != action {
            return;
        }
        if !hidden {
            revealed
                .entry(ev.entity_id)
                .or_insert_with(|| ev.card_id.to_owned());
        } else {
            let mut saved = crate::tracker::session::SecretHandOrigin::new(
                card_id,
                source,
                ev.controller,
                Some(seq),
            );
            saved.deck_cast = true;
            self.cs.secret_hand_origins.insert(ev.entity_id, saved);
        }
    }

    /// 弃牌或强制召唤同样可以在未打出的情况下揭示一张衍生手牌。
    pub(super) fn note_generated_hand_exit(&mut self, ev: &ZoneEv<'_>) {
        use crate::tracker::session::CreatorPoolAction;
        if ev.synthesized_snapshot
            || ev.block_ctx.in_game_reset
            || ev.identity_changed
            || ev.card_id.is_empty()
        {
            return;
        }
        let Some(hand) = self.cs.opp_hand.get(&ev.entity_id) else {
            return;
        };
        let Some((source, seq)) = hand.generation_action else {
            return;
        };
        let Some(origin) = ev.block_ctx.origin.as_deref() else {
            return;
        };
        let Some(creator) = hand
            .creator_pool_actor
            .as_ref()
            .and_then(|a| a.displayed_source_card_id.as_deref())
        else {
            return;
        };
        let Some(actor) = self.confirmed_creator_pool_actor(hand, creator) else {
            return;
        };
        if actor.side != MatchSide::Opp
            || actor.displayed_source != Some(source)
            || !matches!(actor.action.as_ref(), Some(action) if action.seq() == seq && match action {
                CreatorPoolAction::Location(activation) => activation.is_confirmed(),
                CreatorPoolAction::Play(_) | CreatorPoolAction::Trigger(_) | CreatorPoolAction::SecretTrigger { .. } => true,
            })
            || hand.origin != OppHandOrigin::Created
            || hand.private_discover_draw(Some(creator))
            || hand.forged_in_hand
            || hand.visible_card_id().is_some_and(|id| id != ev.card_id)
            || ev.creator_card_id.is_some_and(|id| id != creator)
            || self
                .cs
                .displayed_hand_creators
                .get(&ev.entity_id)
                .is_some_and(|id| *id != source)
            || origin.identity_changed
            || origin.forged == Some(true)
            || origin.transformed_from_card.is_some_and(|id| id > 0)
            || origin.transform_count.unwrap_or(0) > 0
            || (!crate::card_id::discovers_at_resolved_cost(creator)
                && self
                    .observed_creator_filter(creator, ev.entity_id)
                    .is_none())
        {
            return;
        }
        let mut reported = origin
            .creator
            .iter()
            .chain(&origin.displayed_creator)
            .filter(|r| r.entity_id > 0);
        if !reported
            .clone()
            .any(|r| r.entity_id == source && r.card_id == creator)
            || reported
                .any(|r| r.entity_id != source || (!r.card_id.is_empty() && r.card_id != creator))
        {
            return;
        }
        if let Some(PlayedPoolEvidence::Creator { revealed, .. }) =
            self.cs.history.opp_play_pools.get_mut(&(source, seq))
        {
            revealed
                .entry(ev.entity_id)
                .or_insert_with(|| ev.card_id.to_owned());
        }
    }

    pub(super) fn note_pillar_hand_face(&mut self, entity: i64, face: &str, creator: Option<&str>) {
        if face.is_empty() || creator.is_some_and(|id| id != "DEEP_999t3") {
            return;
        }
        let Some(choice) = self
            .cs
            .opp_hand
            .get(&entity)
            .and_then(|hand| hand.unchosen_options.as_deref())
        else {
            return;
        };
        let Some(peer) = choice.paired_entity else {
            return;
        };
        let source = choice.source;
        if self
            .cs
            .displayed_hand_creators
            .get(&entity)
            .is_some_and(|id| *id != source)
        {
            return;
        }
        let Some(other) = self
            .cs
            .opp_hand
            .get_mut(&peer)
            .and_then(|slot| slot.unchosen_options.as_deref_mut())
        else {
            return;
        };
        if other.paired_entity == Some(entity) && other.source == source && other.others.len() == 2
        {
            if let Some(index) = other.others.iter().position(|id| id == face) {
                other.others.remove(index);
            }
        }
    }

    /// Preserve the generated identity when the played form identifies it.
    pub(super) fn note_generated_card_play(&mut self, ev: &ZoneEv<'_>) {
        if ev.synthesized_snapshot || ev.block_ctx.in_game_reset {
            return;
        }
        let Some(origin) = ev.block_ctx.origin.as_deref() else {
            return;
        };
        if self.note_attack_pool_result(ev, origin) {
            return;
        }
        if origin.identity_changed
            || origin.forged == Some(true)
            || origin.transformed_from_card.is_some_and(|dbf| dbf > 0)
        {
            self.note_transformed_generation_result(ev, origin);
            return;
        }
        if ev.from == "HAND"
            && ev.from_controller.is_none()
            && !ev.identity_changed
            && ev.controller > 0
            && ev.controller != self.cs.my_player_id
        {
            self.note_pillar_hand_face(ev.entity_id, ev.card_id, ev.creator_card_id);
        }
        let hand = self.cs.opp_hand.get(&ev.entity_id);
        if hand.is_some_and(|hand| {
            hand.forged_in_hand
                || hand
                    .visible_card_id()
                    .is_some_and(|known| known != ev.card_id)
        }) {
            return;
        }
        if let Some(birth) = self
            .cs
            .history
            .opp_dark_gift_births
            .swap_remove(&ev.entity_id)
        {
            if !birth.matches_origin(origin) {
                return;
            }
            if let Some(PlayedPoolEvidence::Creator { actor, revealed }) = self
                .cs
                .history
                .opp_play_pools
                .get_mut(&(birth.source, birth.seq))
            {
                if ev.creator_card_id.is_none_or(|id| {
                    actor.displayed_source_card_id.as_deref() == Some(id)
                        || (id == crate::card_id::DARK_GIFT_PROXY
                            && origin
                                .creator
                                .as_ref()
                                .is_some_and(|creator| birth.matches_proxy(creator)))
                }) {
                    revealed
                        .entry(ev.entity_id)
                        .or_insert_with(|| ev.card_id.to_owned());
                }
            }
            return;
        }
        let Some(hand) = hand else { return };
        if hand.creator_pool_actor.as_ref().is_some_and(|actor| {
            actor.public_hand_birth.is_some_and(|birth| {
                matches!(
                    birth.effect,
                    crate::card_id::PublicHandEffect::SizedCopy { .. }
                )
            })
        }) {
            if ev.from == "HAND" && ev.from_controller.is_none() {
                self.note_fixed_hand_result(ev.entity_id, ev.card_id, ev.creator_card_id);
            }
            return;
        }
        if let Some(pool) = self.confirmed_hand_copy_origin(hand) {
            if let Some(seq) = pool.play_seq.filter(|_| {
                ev.from_controller.is_none()
                    && ev
                        .creator_card_id
                        .is_none_or(|id| strip_set_prefix(id) == crate::card_id::DEJA_VU)
                    && origin
                        .creator
                        .iter()
                        .chain(origin.displayed_creator.iter())
                        .all(|creator| {
                            creator.entity_id <= 0 || creator.entity_id == pool.source_entity
                        })
            }) {
                self.note_hand_copy_result(pool.source_entity, seq, ev.entity_id, ev.card_id);
            }
            return;
        }
        let Some(creator) = hand
            .creator_pool_actor
            .as_ref()
            .and_then(|actor| actor.displayed_source_card_id.as_deref())
        else {
            return;
        };
        let Some(actor) = self.confirmed_creator_pool_actor(hand, creator) else {
            return;
        };
        let (Some(source), Some(action)) = (actor.displayed_source, actor.action.as_ref()) else {
            return;
        };
        let seq = action.seq();
        if hand.private_discover_draw(Some(creator))
            || ev.creator_card_id.is_some_and(|id| id != creator)
            || origin
                .creator
                .iter()
                .chain(origin.displayed_creator.iter())
                .any(|reported| reported.entity_id > 0 && reported.entity_id != source)
        {
            return;
        }
        if creator == crate::card_id::SCION_OF_INSIGHT && ev.from_controller.is_none() {
            self.remember_scion_choice(ev.entity_id, Some(ev.card_id));
            return;
        }
        let effect = actor.public_hand_birth.map(|birth| birth.effect);
        if creator == crate::card_id::MUROZOND && ev.from_controller.is_none() {
            self.note_murozond_reveal(ev.entity_id, ev.card_id, ev.creator_card_id);
        }
        let revealed = match self.cs.history.opp_play_pools.get_mut(&(source, seq)) {
            Some(PlayedPoolEvidence::Creator { revealed, .. }) => Some(revealed),
            Some(PlayedPoolEvidence::Amalgam { revealed, .. })
                if effect == Some(crate::card_id::PublicHandEffect::AmalgamTribe) =>
            {
                Some(revealed)
            }
            _ => None,
        };
        if let Some(revealed) = revealed {
            revealed
                .entry(ev.entity_id)
                .or_insert_with(|| ev.card_id.to_owned());
        }
    }

    pub(in crate::tracker) fn note_hand_copy_result(
        &mut self,
        source: i64,
        seq: std::num::NonZeroI64,
        entity: i64,
        id: &str,
    ) {
        if let Some(PlayedPoolEvidence::HandCopy { pool, revealed }) =
            self.cs.history.opp_play_pools.get_mut(&(source, seq))
        {
            if pool.unknown_count > 0
                || pool
                    .cards
                    .values()
                    .any(|candidate| strip_set_prefix(candidate) == strip_set_prefix(id))
            {
                revealed.entry(entity).or_insert_with(|| id.to_owned());
            }
        }
    }

    /// Handle a played product of an attack-based pool, with the original identity if proven.
    pub(super) fn note_attack_pool_result(
        &mut self,
        ev: &ZoneEv<'_>,
        origin: &crate::events::EntityOriginObservation,
    ) -> bool {
        let Some(hand) = self.cs.opp_hand.get(&ev.entity_id) else {
            return false;
        };
        let Some((seq, pick)) = hand
            .attack_pool_play_seq
            .zip(self.confirmed_attack_pool_pick(hand))
        else {
            return false;
        };
        if ev.from_controller.is_some()
            || hand.forged_in_hand
            || origin.forged == Some(true)
            || hand
                .visible_card_id()
                .is_some_and(|known| known != ev.card_id)
            || ev
                .creator_card_id
                .is_some_and(|id| strip_set_prefix(id) != pick.creator)
            || origin
                .creator
                .iter()
                .chain(origin.displayed_creator.iter())
                .any(|creator| {
                    creator.entity_id > 0
                        && (creator.entity_id != pick.source_entity
                            || (!creator.card_id.is_empty()
                                && strip_set_prefix(&creator.card_id) != pick.creator))
                })
        {
            return true;
        }
        let result =
            if origin.identity_changed || origin.transformed_from_card.is_some_and(|dbf| dbf > 0) {
                // Titanographer Osk changes into its Titan-specific form in hand.
                // The public original dbfId and the revealed form must both identify Osk.
                if !ev.card_id.starts_with("TLC_452t")
                    || origin
                        .transformed_from_card
                        .and_then(|dbf| self.card_id_of_dbf(dbf))
                        .as_deref()
                        != Some("TLC_452")
                {
                    return true;
                }
                "TLC_452"
            } else {
                ev.card_id
            };
        if let Some(PlayedPoolEvidence::Attacks {
            source, revealed, ..
        }) = self
            .cs
            .history
            .opp_play_pools
            .get_mut(&(pick.source_entity, seq))
        {
            if *source == pick.creator {
                revealed
                    .entry(ev.entity_id)
                    .or_insert_with(|| result.to_owned());
            }
        }
        true
    }

    pub(super) fn note_transformed_generation_result(
        &mut self,
        ev: &ZoneEv<'_>,
        origin: &crate::events::EntityOriginObservation,
    ) {
        if ev.from_controller.is_some() {
            return;
        }
        let Some(key) = self
            .cs
            .opp_hand
            .get(&ev.entity_id)
            .and_then(|hand| hand.generation_action)
        else {
            return;
        };
        let Some(original) = origin
            .transformed_from_card
            .filter(|dbf| *dbf > 0)
            .and_then(|dbf| self.card_id_of_dbf(dbf))
        else {
            return;
        };
        let Some(record @ PlayedPoolEvidence::Creator { actor, .. }) =
            self.cs.history.opp_play_pools.get(&key)
        else {
            return;
        };
        let Some(source_id) = actor.displayed_source_card_id.as_deref() else {
            return;
        };

        // A single confirmed Forge has a known original-to-result pair. Miraleth's
        // own shifting effect keeps its original dbfId across in-hand copies.
        let proven = if origin.forged == Some(true) {
            origin.transform_count == Some(1)
                && self.forged_variant(&original) == Some(ev.card_id)
                && origin
                    .creator
                    .iter()
                    .chain(origin.displayed_creator.iter())
                    .all(|creator| {
                        creator.entity_id == 0
                            || creator.entity_id == key.0
                            || actor.matches_dark_gift_proxy(creator.entity_id, &creator.card_id)
                    })
        } else {
            original == "DINO_407"
                && origin.shifting == Some(true)
                && origin.transform_count.is_some_and(|count| count > 0)
                && self
                    .cards
                    .get_by_alias(ev.card_id)
                    .is_some_and(|card| card.card_type.as_deref() == Some("MINION"))
        };
        if !proven
            || self
                .played_pool_related(source_id, record)
                .is_some_and(|pool| {
                    !pool
                        .cards
                        .iter()
                        .chain(pool.branches.iter().flatten().flat_map(|b| &b.cards))
                        .any(|card| {
                            crate::card_id::strip_set_prefix(&card.card_id)
                                == crate::card_id::strip_set_prefix(&original)
                        })
                })
        {
            return;
        }
        if let Some(PlayedPoolEvidence::Creator { revealed, .. }) =
            self.cs.history.opp_play_pools.get_mut(&key)
        {
            revealed.entry(ev.entity_id).or_insert(original);
        }
    }

    pub(super) fn note_breakout_spell_reveal(
        &mut self,
        entity: i64,
        id: &str,
        creator_entity: Option<i64>,
    ) {
        let Some(hand) = self.cs.opp_hand.get(&entity) else {
            return;
        };
        let Some((actor, _, birth)) = self.confirmed_public_hand_birth(hand) else {
            return;
        };
        if birth.effect != crate::card_id::PublicHandEffect::BreakoutSpell
            || !self
                .cards
                .get_by_alias(id)
                .is_some_and(|card| card.card_type.as_deref() == Some("SPELL") && card.cost >= 5)
        {
            return;
        }
        let (Some(source), Some(crate::tracker::session::CreatorPoolAction::Play(seq))) =
            (actor.displayed_source, actor.action.as_ref())
        else {
            return;
        };
        if creator_entity.is_some_and(|creator| creator != source) {
            return;
        }
        if let Some(PlayedPoolEvidence::Breakout { revealed, .. }) =
            self.cs.history.opp_play_pools.get_mut(&(source, *seq))
        {
            revealed.entry(entity).or_insert_with(|| id.to_owned());
        }
    }

    /// Reuse the original generation context when the same unchanged card is drawn back.
    pub(super) fn dark_gift_redraw(
        &self,
        ev: &ZoneEv<'_>,
        from_mine: bool,
    ) -> Option<CreatorPoolActor> {
        if ev.from != "DECK"
            || from_mine
            || !ev.card_id.is_empty()
            || ev.synthesized_snapshot
            || ev.identity_changed
            || ev.block_ctx.in_game_reset
        {
            return None;
        }
        let origin = ev.block_ctx.origin.as_deref()?;
        let birth = self.cs.history.opp_dark_gift_births.get(&ev.entity_id)?;
        if origin.identity_changed
            || origin.forged == Some(true)
            || origin.transformed_from_card.is_some_and(|dbf| dbf > 0)
            || !birth.matches_origin(origin)
        {
            return None;
        }
        let PlayedPoolEvidence::Creator { actor, .. } = self
            .cs
            .history
            .opp_play_pools
            .get(&(birth.source, birth.seq))?
        else {
            return None;
        };
        let mut actor = actor.as_ref().clone();
        actor.confirmed_by_creator = origin.creator.as_ref().is_some_and(|creator| {
            creator.entity_id == birth.source || birth.matches_proxy(creator)
        });
        (actor.confirmed_by_creator
            || self.cs.displayed_hand_creators.get(&ev.entity_id) == Some(&birth.source))
        .then_some(actor)
    }

    /// 重复发现减费来源（如重装上阵 `BE_555`）：同一来源实体再生成一张对手隐藏手牌时，
    /// 同一来源实体先前进入手牌的隐藏牌必因溢出减费而变为 0 费。
    pub(super) fn note_reload_repeat(&mut self, entity_id: i64, source_entity: Option<i64>) {
        if self.bg.bg_mode {
            return;
        }
        let Some(source) = source_entity.filter(|&id| id > 0) else {
            return;
        };
        let Some(rec) = self.cs.opp_hand.get(&entity_id) else {
            return;
        };
        let creator = rec
            .creator_card_id
            .as_deref()
            .or_else(|| self.public_hand_creator(entity_id));
        if !creator.is_some_and(|id| {
            self.rules
                .card_families()
                .is_some_and(|f| f.is_reload_creator(id))
        }) {
            return;
        }
        let matching_earlier: Vec<i64> = self
            .cs
            .opp_hand
            .values()
            .filter(|other| {
                other.entity_id != entity_id
                    && other.visible_card_id().is_none()
                    && (self.cs.displayed_hand_creators.get(&other.entity_id) == Some(&source)
                        || other
                            .creator_pool_actor
                            .as_ref()
                            .is_some_and(|actor| actor.displayed_source == Some(source)))
                    && other
                        .creator_card_id
                        .as_deref()
                        .or_else(|| self.public_hand_creator(other.entity_id))
                        .is_some_and(|id| {
                            self.rules
                                .card_families()
                                .is_some_and(|f| f.is_reload_creator(id))
                        })
            })
            .map(|other| other.entity_id)
            .collect();
        for earlier in matching_earlier {
            if let Some(slot) = self.cs.opp_hand.get_mut(&earlier) {
                slot.reload_fully_reduced = true;
            }
        }
    }

    /// 对手打出皇家线人（`TIME_036`）并选择复制我方最右侧手牌：
    /// 仅当我方当前手牌最右侧位置唯一且身份已知时，直接定住对手刚获得的复制身份。
    pub(super) fn note_rightmost_hand_copy_birth(&mut self, ev: &ZoneEv<'_>) {
        if self.bg.bg_mode
            || ev.synthesized_snapshot
            || ev.setup_phase
            || ev.identity_changed
            || ev.block_ctx.in_game_reset
            || !ev.card_id.is_empty()
            || !matches!(ev.from, "SETASIDE" | "CREATED")
        {
            return;
        }
        let creator = ev
            .creator_card_id
            .or(ev.block_ctx.draw_source_card_id.as_deref())
            .or_else(|| self.public_hand_creator(ev.entity_id));
        if !creator.is_some_and(|id| {
            self.rules
                .card_families()
                .and_then(|f| f.rightmost_hand_copy_token(id))
                .is_some()
        }) {
            return;
        }
        let mut rightmost: Option<(i64, String)> = None;
        let mut tied = false;
        for (&eid, cid) in &self.cs.my_hand {
            let Some(&pos) = self.cs.entity_pos.get(&eid) else {
                continue;
            };
            match &rightmost {
                None => rightmost = Some((pos, cid.clone())),
                Some((best, _)) if pos > *best => {
                    rightmost = Some((pos, cid.clone()));
                    tied = false;
                }
                Some((best, _)) if pos == *best => tied = true,
                _ => {}
            }
        }
        if tied {
            return;
        }
        let Some((_, card_id)) = rightmost.filter(|(_, id)| !id.is_empty()) else {
            return;
        };
        if let Some(rec) = self.cs.opp_hand.get_mut(&ev.entity_id) {
            if rec.copied_card_id.is_none() {
                rec.copied_card_id = Some(card_id);
            }
        }
    }

    /// 我方打出皇家线人（`TIME_036`）：发现选项中非增费衍生物（`TIME_036t`）的那张即对手最右侧手牌。
    pub(super) fn note_rightmost_hand_discover(
        &mut self,
        session: &crate::tracker::session::DiscoverSession,
    ) {
        if self.bg.bg_mode || self.cs.my_player_id <= 0 {
            return;
        }
        if session.player_id != Some(self.cs.my_player_id) {
            return;
        }
        let Some(source) = session.source_card_id.as_deref() else {
            return;
        };
        let Some(token_id) = self
            .rules
            .card_families()
            .and_then(|f| f.rightmost_hand_copy_token(source))
        else {
            return;
        };
        let revealed: Vec<&str> = session
            .cards
            .iter()
            .map(|c| c.card_id.as_str())
            .filter(|id| !id.is_empty() && strip_set_prefix(id) != token_id)
            .collect();
        if revealed.len() != 1 {
            return;
        }
        let mut rightmost: Option<(i64, i64)> = None;
        let mut tied = false;
        for (&eid, _) in &self.cs.opp_hand {
            let Some(&pos) = self.cs.entity_pos.get(&eid) else {
                continue;
            };
            match rightmost {
                None => rightmost = Some((pos, eid)),
                Some((best, _)) if pos > best => {
                    rightmost = Some((pos, eid));
                    tied = false;
                }
                Some((best, _)) if pos == best => tied = true,
                _ => {}
            }
        }
        if tied {
            return;
        }
        if let Some((_, eid)) = rightmost {
            let face = revealed[0].to_owned();
            if let Some(rec) = self.cs.opp_hand.get_mut(&eid) {
                if rec.visible_card_id().is_none() {
                    rec.copied_card_id = Some(face.clone());
                }
            }
            // R17.2-07：不在 `copied_card_id` 揭示时窥视私有 `entity_id` 删除 `deck_known.opp`，
            // 与可收藏牌保持对称零泄漏，统一在公开打出/弃置/空库时清理。
            self.propagate_card_copy_links(eid, &face);
        }
    }

    /// 暴走车手（`JAIL_462`）战吼从牌库抽入对手手牌时先记下实体；
    /// 若 `CFMFX_HogChopper_FX` 触发且非拼装随从，再标两张均为随从。
    pub(super) fn note_hogdriver_draw_entry(&mut self, ev: &ZoneEv<'_>) {
        if self.bg.bg_mode
            || ev.from != "DECK"
            || ev.synthesized_snapshot
            || ev.setup_phase
            || ev.identity_changed
            || ev.from_controller.is_some()
        {
            return;
        }
        let Some(source_entity) = ev.block_ctx.block_source_entity else {
            return;
        };
        let Some(source_card) = ev.block_ctx.draw_source_card_id.as_deref() else {
            return;
        };
        if !self
            .rules
            .card_families()
            .is_some_and(|f| f.is_hogdriver_draw_source(source_card))
            || self.assembled_halves(source_entity).is_some()
        {
            return;
        }
        let list = self.cs.hogdriver_draws.entry(source_entity).or_default();
        if !list.contains(&ev.entity_id) {
            list.push(ev.entity_id);
        }
    }

    /// 建立两张对手手牌实体之间的双向复制链接；若任一方身份已明则立即互传。
    pub(in crate::tracker) fn link_opp_hand_copies(&mut self, a: i64, b: i64) {
        if a <= 0 || b <= 0 || a == b {
            return;
        }
        if !self.cs.opp_hand.contains_key(&a) || !self.cs.opp_hand.contains_key(&b) {
            return;
        }
        if let Some(rec) = self.cs.opp_hand.get_mut(&a) {
            if !rec.card_copy_links.contains(&b) {
                rec.card_copy_links.push(b);
            }
        }
        if let Some(rec) = self.cs.opp_hand.get_mut(&b) {
            if !rec.card_copy_links.contains(&a) {
                rec.card_copy_links.push(a);
            }
        }
        let face_a = self
            .cs
            .opp_hand
            .get(&a)
            .filter(|r| !r.forged_in_hand)
            .and_then(|r| self.projected_opp_hand_card_id(r))
            .map(str::to_owned);
        let face_b = self
            .cs
            .opp_hand
            .get(&b)
            .filter(|r| !r.forged_in_hand)
            .and_then(|r| self.projected_opp_hand_card_id(r))
            .map(str::to_owned);
        if let Some(face) = face_a {
            self.propagate_card_copy_links(a, &face);
        } else if let Some(face) = face_b {
            self.propagate_card_copy_links(b, &face);
        }
    }

    /// 某张手牌变形或锻造时断开它与所有复制对端的双向链接，避免把变形后的卡面错误传染给原牌。
    pub(super) fn unlink_opp_hand_copy_links(&mut self, entity: i64) {
        let peers = self
            .cs
            .opp_hand
            .get_mut(&entity)
            .map(|rec| std::mem::take(&mut rec.card_copy_links))
            .unwrap_or_default();
        for peer in peers {
            if let Some(rec) = self.cs.opp_hand.get_mut(&peer) {
                rec.card_copy_links.retain(|&id| id != entity);
            }
        }
    }

    /// 当对手手牌中任一实体揭示真实身份（或离手打出）时，向其仍隐藏的复制对端传播身份。
    pub(super) fn propagate_card_copy_links(&mut self, entity: i64, card_id: &str) {
        if card_id.is_empty() || self.bg.bg_mode {
            return;
        }
        let mut stack = match self.cs.opp_hand.get(&entity) {
            Some(rec) if !rec.forged_in_hand && !rec.card_copy_links.is_empty() => {
                rec.card_copy_links.clone()
            }
            _ => return,
        };
        let mut visited = vec![entity];
        while let Some(peer) = stack.pop() {
            if visited.contains(&peer) {
                continue;
            }
            visited.push(peer);
            let next_links = if let Some(rec) = self.cs.opp_hand.get_mut(&peer) {
                if rec.forged_in_hand {
                    continue;
                }
                if rec.visible_card_id().is_none() && rec.copied_card_id.is_none() {
                    rec.copied_card_id = Some(card_id.to_owned());
                }
                rec.card_copy_links.clone()
            } else {
                continue;
            };
            stack.extend(next_links);
        }
    }

    /// 入手时刻按创建者规则建立双向复制链接（`TIME_030` / `TLC_888` / `WW_383e` / `GDB_841` / `MIS_026` / `RLK_713` / `BOT_093`）。
    pub(super) fn note_card_copy_links_at_birth(&mut self, ev: &ZoneEv<'_>) {
        if self.bg.bg_mode
            || ev.synthesized_snapshot
            || ev.setup_phase
            || ev.identity_changed
            || ev.block_ctx.in_game_reset
            || !matches!(ev.from, "SETASIDE" | "CREATED")
        {
            return;
        }
        let creator = ev
            .creator_card_id
            .or(ev.block_ctx.draw_source_card_id.as_deref())
            .or_else(|| self.public_hand_creator(ev.entity_id))
            .map(str::to_owned);
        let Some(creator) = creator else {
            return;
        };
        let source = ev
            .block_ctx
            .creator_entity_id
            .map(|id| id.get())
            .or(ev.block_ctx.block_source_entity)
            .or_else(|| self.cs.displayed_hand_creators.get(&ev.entity_id).copied());
        self.apply_card_copy_link_rules(ev.entity_id, &creator, source);
    }

    /// 延迟补到 `CREATOR` / `DISPLAYED_CREATOR` 后再补连同源双牌（如 `TIME_030`）。
    pub(super) fn note_card_copy_links_on_creator(
        &mut self,
        entity_id: i64,
        source_entity: Option<i64>,
    ) {
        if self.bg.bg_mode {
            return;
        }
        let Some(rec) = self.cs.opp_hand.get(&entity_id) else {
            return;
        };
        if !rec.card_copy_links.is_empty() {
            return;
        }
        let creator = rec
            .creator_card_id
            .as_deref()
            .or_else(|| self.public_hand_creator(entity_id))
            .map(str::to_owned);
        let Some(creator) = creator else {
            return;
        };
        let source = source_entity
            .filter(|&id| id > 0)
            .or_else(|| self.cs.displayed_hand_creators.get(&entity_id).copied());
        self.apply_card_copy_link_rules(entity_id, &creator, source);
    }

    fn apply_same_source_copy_pair(&mut self, entity_id: i64, creator: &str, source: Option<i64>) {
        let Some(src) = source.filter(|&id| id > 0) else {
            return;
        };
        let peers: Vec<i64> = self
            .cs
            .opp_hand
            .values()
            .filter(|other| {
                other.entity_id != entity_id
                    && (self.cs.displayed_hand_creators.get(&other.entity_id) == Some(&src)
                        || other
                            .creator_pool_actor
                            .as_ref()
                            .is_some_and(|a| a.displayed_source == Some(src)))
                    && other
                        .creator_card_id
                        .as_deref()
                        .or_else(|| self.public_hand_creator(other.entity_id))
                        .is_some_and(|id| strip_set_prefix(id) == strip_set_prefix(creator))
            })
            .map(|other| other.entity_id)
            .collect();
        if peers.len() == 1 {
            self.link_opp_hand_copies(entity_id, peers[0]);
        }
    }

    fn apply_card_copy_link_rules(&mut self, entity_id: i64, creator: &str, source: Option<i64>) {
        let Some(families) = self.rules.card_families() else {
            return;
        };
        if families.is_same_source_copy_pair_creator(creator) {
            self.apply_same_source_copy_pair(entity_id, creator, source);
            return;
        }
        if families.is_tribe_hand_copy_creator(creator) {
            // `TLC_888` 云蛇：复制手牌中的一张元素或龙随从；仅当唯一候选时才链接。
            let candidates: Vec<i64> = self
                .cs
                .opp_hand
                .values()
                .filter(|other| {
                    if other.entity_id == entity_id {
                        return false;
                    }
                    if let Some(cid) = self.projected_opp_hand_card_id(other) {
                        if strip_set_prefix(cid) == strip_set_prefix(creator) {
                            return false;
                        }
                        self.cards.get_by_alias(cid).is_some_and(|card| {
                            card.card_type.as_deref() == Some("MINION")
                                && card.races.as_deref().is_some_and(|races| {
                                    races.iter().any(|r| {
                                        matches!(r.as_str(), "ELEMENTAL" | "DRAGON" | "ALL")
                                    })
                                })
                        })
                    } else {
                        // 隐藏牌：未被明确判成非法随从（法术/武器/地标）即保留作潜在候选，
                        // 有多个隐藏候选时不猜。
                        let not_minion = other.icebelt_draw
                            == Some(crate::tracker::session::IcebeltDraw::NonMinion)
                            || self
                                .ordered_draw_type(other)
                                .is_some_and(|kind| kind != "MINION");
                        !not_minion
                    }
                })
                .map(|other| other.entity_id)
                .collect();
            if candidates.len() == 1 {
                self.link_opp_hand_copies(entity_id, candidates[0]);
            }
            return;
        }
        if families.is_deathrattle_hand_copy_creator(creator) {
            // `BE_541` 恩佐斯密探：亡语复制手牌中另一张亡语随从；仅当唯一候选时才链接。
            let candidates: Vec<i64> = self
                .cs
                .opp_hand
                .values()
                .filter(|other| {
                    if other.entity_id == entity_id {
                        return false;
                    }
                    if let Some(cid) = self.projected_opp_hand_card_id(other) {
                        if strip_set_prefix(cid) == strip_set_prefix(creator) {
                            return false;
                        }
                        self.cards.get_by_alias(cid).is_some_and(|card| {
                            card.card_type.as_deref() == Some("MINION")
                                && card.has_mechanic("DEATHRATTLE")
                        })
                    } else {
                        let not_minion = other.icebelt_draw
                            == Some(crate::tracker::session::IcebeltDraw::NonMinion)
                            || self
                                .ordered_draw_type(other)
                                .is_some_and(|kind| kind != "MINION");
                        !not_minion
                    }
                })
                .map(|other| other.entity_id)
                .collect();
            if candidates.len() == 1 {
                self.link_opp_hand_copies(entity_id, candidates[0]);
            }
            return;
        }
        if families.is_preceding_hand_copy_creator(creator) {
            // 复制紧邻前一张入手的牌：严格要求当前槽位 > 1（避免索引 0 回绕误配）。
            let Some(&my_pos) = self.cs.entity_pos.get(&entity_id) else {
                return;
            };
            if my_pos <= 1 {
                return;
            }
            let prev: Vec<i64> = self
                .cs
                .opp_hand
                .keys()
                .copied()
                .filter(|&eid| {
                    eid != entity_id && self.cs.entity_pos.get(&eid).copied() == Some(my_pos - 1)
                })
                .collect();
            if prev.len() == 1 {
                self.link_opp_hand_copies(entity_id, prev[0]);
            }
        }
    }
}
