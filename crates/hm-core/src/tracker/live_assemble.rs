//! Ephemeral assembly UI input. Never part of a log checkpoint, reconnect state
//! or match history; every lookup rechecks the current match and controller.

use super::Tracker;
use crate::types::{DiscoverCardVM, DiscoverVM, MatchSide};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveAssembleEntity {
    pub entity_id: i64,
    pub controller: i64,
    pub card_id: String,
    pub halves: [i64; 2],
    pub target_id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveAssembly {
    pub match_started_at: i64,
    pub generation: u64,
    pub choice_id: i64,
    pub source_entity_id: i64,
    pub target: LiveAssembleEntity,
    pub choices: Vec<LiveAssembleEntity>,
    pub selected_entity_id: Option<i64>,
    pub hovered: Option<(i64, u8)>,
}

#[derive(Debug)]
pub(super) struct LiveAssemblyCapture {
    state: LiveAssembly,
    expires_at: i64,
}

impl Tracker {
    /// Rewind can reuse choice and entity IDs within the same match.
    pub fn assembly_generation(&self) -> u64 {
        self.assembly_generation
    }

    pub(super) fn invalidate_live_assembly(&mut self) {
        self.assembly_generation = self.assembly_generation.wrapping_add(1);
        self.live_assembly = None;
        self.hidden_assembly_choice = None;
        self.closed_assembly_choice = None;
    }

    pub(super) fn finish_live_assembly(&mut self, choice: Option<i64>) {
        let Some(current) = self.live_assembly.as_ref().map(|s| s.state.choice_id) else {
            return;
        };
        if choice.is_none_or(|id| id == current) {
            self.closed_assembly_choice = self.game_vm().match_started_at.map(|at| (at, current));
            self.set_live_assembly(None);
        }
    }

    /// The host obtains match_started_at and generation BEFORE RPM begins.
    /// A pre-reset capture cannot reopen a reused choice or hide a newer one.
    pub fn set_live_assembly(&mut self, state: Option<LiveAssembly>) -> bool {
        if state
            .as_ref()
            .is_some_and(|s| s.generation != self.assembly_generation)
        {
            return false;
        }
        let state = state.filter(|s| self.live_assembly_valid(s));
        let changed = self.live_assembly.as_ref().map(|s| &s.state) != state.as_ref();
        if state.is_some() {
            self.hidden_assembly_choice = None;
        } else if let Some(old) = &self.live_assembly {
            self.hidden_assembly_choice = Some((old.state.match_started_at, old.state.choice_id));
        }
        self.live_assembly = state.map(|state| LiveAssemblyCapture {
            state,
            expires_at: (self.now)().saturating_add(1500),
        });
        changed
    }

    fn live_assembly_valid(&self, s: &LiveAssembly) -> bool {
        if !self.cs.game.in_game
            || self.bg.bg_mode
            || self.catchup
            || self.catchup_active
            || s.match_started_at <= 0
            || s.generation != self.assembly_generation
            || self.closed_assembly_choice == Some((s.match_started_at, s.choice_id))
            || self.game_vm().match_started_at != Some(s.match_started_at)
            || self.cs.my_player_id <= 0
            || s.target.controller != self.cs.my_player_id
            || s.choice_id <= 0
            || s.source_entity_id <= 0
            || s.target.entity_id <= 0
            || s.choices.is_empty()
            || s.choices.len() > 32
        {
            return false;
        }
        let entity_ok = |c: &LiveAssembleEntity| {
            c.entity_id > 0
                && c.controller == self.cs.my_player_id
                && !c.card_id.is_empty()
                && c.halves.iter().all(|n| *n >= 0)
                && c.target_id >= 0
        };
        let mut seen = std::collections::HashSet::new();
        if !entity_ok(&s.target)
            || s.choices.iter().any(|c| {
                !entity_ok(c)
                    || (c.halves[0] == 1) == (c.halves[1] == 1)
                    || !seen.insert(c.entity_id)
                    || c.entity_id == s.target.entity_id
                    || (c.target_id != 0 && c.target_id != s.target.entity_id)
            })
            || s.selected_entity_id.is_some_and(|eid| !seen.contains(&eid))
            || s.hovered.is_some_and(|(eid, half)| {
                !matches!(half, 1 | 2)
                    || !s
                        .choices
                        .iter()
                        .any(|c| c.entity_id == eid && offered_half(c.halves) == Some(half))
            })
        {
            return false;
        }
        // A current log choice is an independent identity anchor even when its
        // SETASIDE assembly target is not present in a visible card zone.
        let log_choice = self.cs.discover.as_ref().is_some_and(|d| {
            d.choice_id == s.choice_id
                && d.source_entity_id
                    .is_none_or(|eid| eid == s.source_entity_id)
                && d.player_id.is_none_or(|p| p == self.cs.my_player_id)
                && d.cards.len() == s.choices.len()
                && d.cards
                    .iter()
                    .zip(&s.choices)
                    .all(|(a, b)| a.entity_id == b.entity_id && a.card_id == b.card_id)
        });
        if self.cs.discover.is_some() {
            return log_choice;
        }
        self.detail_zone_entity_matches(s.target.entity_id, &s.target.card_id, MatchSide::Me)
    }

    pub(super) fn active_live_assembly(&self) -> Option<&LiveAssembly> {
        let capture = self.live_assembly.as_ref()?;
        ((self.now)() <= capture.expires_at && self.live_assembly_valid(&capture.state))
            .then_some(&capture.state)
    }

    pub(super) fn assembly_choice_hidden(&self) -> bool {
        let old = self.hidden_assembly_choice.or_else(|| {
            self.live_assembly
                .as_ref()
                .filter(|_| self.active_live_assembly().is_none())
                .map(|s| (s.state.match_started_at, s.state.choice_id))
        });
        old.is_some_and(|(at, choice)| {
            self.game_vm().match_started_at == Some(at)
                && self
                    .cs
                    .discover
                    .as_ref()
                    .is_some_and(|d| d.choice_id == choice)
        })
    }

    pub(super) fn live_assemble_choice(&self, entity: i64) -> Option<&LiveAssembleEntity> {
        self.active_live_assembly()?
            .choices
            .iter()
            .find(|c| c.entity_id == entity)
    }

    /// Actual halves of the result preview for one offered choice, including
    /// the retained target half. A missing source never borrows printed text.
    pub(super) fn live_assemble_preview(&self, entity: i64) -> Option<[i64; 2]> {
        let state = self.active_live_assembly()?;
        let choice = state.choices.iter().find(|c| c.entity_id == entity)?;
        let half = usize::from(offered_half(choice.halves)? - 1);
        let source_dbf = |c: &LiveAssembleEntity, at: usize| match c.halves[at] {
            0 => self
                .cards
                .get_by_alias(&c.card_id)
                .map(|c| c.dbf_id)
                .filter(|n| *n > 1),
            1 => None,
            n if n > 1 => Some(n),
            _ => None,
        };
        let mut halves = [0; 2];
        halves[half] = source_dbf(choice, half)?;
        halves[1 - half] = source_dbf(&state.target, 1 - half)?;
        Some(halves)
    }

    pub(super) fn live_assemble_vm(&self) -> Option<DiscoverVM> {
        let state = self.active_live_assembly()?;
        let source_name = self
            .cs
            .discover
            .as_ref()
            .filter(|d| d.choice_id == state.choice_id)
            .and_then(|d| d.source_card_id.as_ref())
            .map(|id| {
                self.cards
                    .get_by_alias(id)
                    .map_or_else(|| id.clone(), |c| c.name.clone())
            });
        Some(DiscoverVM {
            source_name,
            cards: state
                .choices
                .iter()
                .map(|c| {
                    let card = self.cards.get_by_alias(&c.card_id);
                    DiscoverCardVM {
                        entity_id: Some(c.entity_id),
                        assemble_half: offered_half(c.halves),
                        assemble_selected: (state.selected_entity_id == Some(c.entity_id))
                            .then_some(true),
                        assemble_hovered: state
                            .hovered
                            .is_some_and(|(eid, _)| eid == c.entity_id)
                            .then_some(true),
                        assemble: self.assemble_choice_text(c.entity_id, &c.card_id),
                        card_id: c.card_id.clone(),
                        name: card.map_or_else(|| c.card_id.clone(), |c| c.name.clone()),
                        cost: card.map_or(0, |c| c.cost),
                        ..DiscoverCardVM::default()
                    }
                })
                .collect(),
        })
    }
}

fn offered_half(halves: [i64; 2]) -> Option<u8> {
    match halves {
        [1, 1] => None,
        [_, 1] => Some(1),
        [1, _] => Some(2),
        _ => None,
    }
}
