//! 卡扎库斯定制审判法术的公开配方、来源打出序号与已执行组件追踪。

use std::num::NonZeroI64;

use hm_contract::types::{CardQueryContext, DynamicRelatedKind, DynamicRelatedVM, MatchSide};
use indexmap::IndexMap;

use crate::card_id::{is_kazakus_trial_component, kazakus_trial, GODFATHER_KAZAKUS};
use crate::events::PlayTargetObservation;

use super::card_details::CardRelatedContext;
use super::constructed::{is_play_move, TagEv, ZoneEv};
use super::Tracker;

#[derive(Debug, Clone)]
pub(super) struct TrialObservation {
    controller: i64,
    face: String,
    birth: Option<TrialBirth>,
    play_seq: Option<NonZeroI64>,
    play_obs: Option<PlayTargetObservation>,
    retired: bool,
    parts: [i64; 2],
    resolved: IndexMap<i64, String>,
}

#[derive(Debug, Clone)]
struct TrialBirth {
    source: i64,
    play_seq: NonZeroI64,
    confirmed: bool,
}

impl TrialObservation {
    fn new(controller: i64) -> Self {
        Self {
            controller,
            face: String::new(),
            birth: None,
            play_seq: None,
            play_obs: None,
            retired: false,
            parts: [0; 2],
            resolved: IndexMap::new(),
        }
    }

    fn confirm_face(&mut self, controller: i64, id: &str) -> bool {
        if self.retired
            || self.controller != controller
            || (!self.face.is_empty() && self.face != id)
        {
            return false;
        }
        if self.face.is_empty() {
            self.face = id.to_owned();
        }
        true
    }
}

impl Tracker {
    pub(super) fn retire_kazakus_trial(&mut self, entity_id: i64) {
        if let Some(trial) = self.cs.history.kazakus_trials.get_mut(&entity_id) {
            if trial.play_seq.is_some() || trial.birth.as_ref().is_some_and(|birth| birth.confirmed)
            {
                trial.retired = true;
            } else {
                self.cs.history.kazakus_trials.shift_remove(&entity_id);
            }
        }
    }

    pub(super) fn note_kazakus_trial_zone(&mut self, ev: &ZoneEv<'_>) {
        if self.bg.bg_mode
            || ev.controller <= 0
            || ev.synthesized_snapshot
            || ev.block_ctx.in_game_reset
        {
            return;
        }
        if ev.identity_changed
            || ev
                .from_controller
                .is_some_and(|previous| previous != ev.controller)
        {
            self.retire_kazakus_trial(ev.entity_id);
            return;
        }
        if let Some(birth) = trial_birth(ev) {
            super::session::bounded_entry(
                &mut self.cs.history.kazakus_trials,
                ev.entity_id,
                || TrialObservation::new(ev.controller),
            )
            .birth = Some(birth);
        }
        let played = is_play_move(ev) && !ev.block_ctx.play_target.countered();
        if kazakus_trial(ev.card_id).is_none()
            || (!played && !matches!(ev.to, "HAND" | "PLAY" | "SECRET"))
        {
            return;
        }
        let trial = super::session::bounded_entry(
            &mut self.cs.history.kazakus_trials,
            ev.entity_id,
            || TrialObservation::new(ev.controller),
        );
        if trial.confirm_face(ev.controller, ev.card_id) {
            if let Some(birth) = &mut trial.birth {
                birth.confirmed |= ev.creator_card_id == Some(GODFATHER_KAZAKUS)
                    && ev.block_ctx.creator_entity_id.map(NonZeroI64::get) == Some(birth.source);
            }
            if played {
                trial.play_seq = ev.block_ctx.first_play_zone_seq;
                trial.play_obs = Some(ev.block_ctx.play_target.clone());
            }
        }
    }

    pub(super) fn note_kazakus_trial_part(&mut self, ev: &TagEv<'_>, index: usize) {
        if self.bg.bg_mode
            || ev.controller <= 0
            || kazakus_trial(ev.card_id).is_none()
            || !matches!(ev.zone, Some("HAND" | "PLAY" | "SECRET"))
        {
            return;
        }
        let trial = super::session::bounded_entry(
            &mut self.cs.history.kazakus_trials,
            ev.entity_id,
            || TrialObservation::new(ev.controller),
        );
        if trial.confirm_face(ev.controller, ev.card_id)
            && (trial.play_seq.is_none() || trial.parts[index] == 0)
        {
            trial.parts[index] = ev.value;
        }
    }

    pub(super) fn note_kazakus_trial_resolution(
        &mut self,
        entity: i64,
        face: &str,
        controller: i64,
        component: i64,
        component_card_id: &str,
        discounted_hand_entities: &[i64],
    ) {
        if self.bg.bg_mode
            || !self.cs.game.in_game
            || controller <= 0
            || kazakus_trial(face).is_none()
            || !is_kazakus_trial_component(component_card_id)
        {
            return;
        }
        let trial =
            super::session::bounded_entry(&mut self.cs.history.kazakus_trials, entity, || {
                TrialObservation::new(controller)
            });
        if !trial.confirm_face(controller, face) || trial.resolved.contains_key(&component) {
            return;
        }
        trial
            .resolved
            .insert(component, component_card_id.to_owned());
        // 我方使用客户端给出的 COST。对手只标记已确认的目标，离手与变身沿用费用修正的清理。
        if component_card_id != crate::card_id::POTION_OF_PERJURY
            || self.cs.my_player_id <= 0
            || self.cs.my_player_id == controller
            || trial
                .play_obs
                .as_ref()
                .is_some_and(PlayTargetObservation::countered)
        {
            return;
        }
        for (i, &target) in discounted_hand_entities.iter().take(16).enumerate() {
            if target > 0
                && self.cs.opp_hand.contains_key(&target)
                && !discounted_hand_entities[..i].contains(&target)
            {
                let delta = self.cs.opp_hand_cost_delta.entry(target).or_default();
                *delta = delta.saturating_sub(2);
            }
        }
    }

    pub(super) fn populate_kazakus_trial(
        &self,
        id: &str,
        query: &CardQueryContext,
        entity: i64,
        result: &mut CardRelatedContext,
    ) -> bool {
        let Some((_, duration, turns)) = kazakus_trial(id) else {
            return false;
        };
        let Some(trial) = self.cs.history.kazakus_trials.get(&entity) else {
            return false;
        };
        let same_play = query.entity_id.map_or_else(
            || {
                trial.play_seq.is_some()
                    && self
                        .cs
                        .history
                        .opp_last_play
                        .get(id)
                        .is_some_and(|play| play.seq == trial.play_seq)
            },
            |_| !trial.retired,
        );
        if !same_play
            || trial.controller != self.related_player_id(query.side)
            || trial.face != id
            || trial
                .play_obs
                .as_ref()
                .is_some_and(PlayTargetObservation::countered)
        {
            return false;
        }
        let duration = self.cards.get_by_alias(duration);
        let parts = trial.parts.iter().filter_map(|dbf| {
            self.cards
                .get_by_dbf(*dbf)
                .filter(|card| is_kazakus_trial_component(&card.id))
        });
        result.dynamic = Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Affected,
            title_key: Some("pop.arenaObservedChoices".into()),
            cards: duration
                .into_iter()
                .chain(parts)
                .map(|card| card.to_lite())
                .collect(),
            ..Default::default()
        });
        let resolved = if turns == 0 {
            &mut result.played_reveals
        } else {
            &mut result.trigger_reveals
        };
        resolved.extend(
            trial
                .resolved
                .values()
                .filter_map(|id| self.cards.get_by_alias(id))
                .map(|card| card.to_lite()),
        );
        true
    }

    pub(super) fn populate_kazakus_battlecry(
        &self,
        source: i64,
        seq: NonZeroI64,
        result: &mut CardRelatedContext,
    ) {
        let opponent = self.related_player_id(MatchSide::Opp);
        for trial in self
            .cs
            .history
            .kazakus_trials
            .values()
            .filter(|trial| trial.controller == opponent)
        {
            let Some(birth) = trial.birth.as_ref().filter(|birth| birth.confirmed) else {
                continue;
            };
            let Some(face) = self.cards.get_by_alias(&trial.face) else {
                continue;
            };
            if birth.source == source && birth.play_seq == seq {
                result.played_reveals.push(face.to_lite());
            } else if birth.play_seq < seq {
                result.earlier_play_reveals.push(face.to_lite());
            }
        }
    }
}

fn trial_birth(ev: &ZoneEv<'_>) -> Option<TrialBirth> {
    if ev.to != "HAND"
        || !matches!(ev.from, "CREATED" | "SETASIDE")
        || ev.controller <= 0
        || ev.block_ctx.hidden_hand_pool_source_card_id.as_deref() != Some(GODFATHER_KAZAKUS)
    {
        return None;
    }
    let (source, controller) = ev.block_ctx.hidden_hand_pool_source?;
    let origin = ev.block_ctx.origin.as_deref()?;
    (controller == ev.controller
        && origin.definition == crate::events::OriginDefinition::LiveCreationObserved
        && ev.block_ctx.block_source_entity == Some(source)
        && origin
            .displayed_creator
            .as_ref()
            .is_some_and(|creator| creator.entity_id == source))
    .then_some(TrialBirth {
        source,
        play_seq: ev.block_ctx.related_pool_play_seq?,
        confirmed: false,
    })
}
