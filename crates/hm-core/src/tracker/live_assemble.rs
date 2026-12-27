//! Ephemeral assembly UI input. Never part of a log checkpoint, reconnect state
//! or match history; every lookup rechecks the current match and controller.
//!
//! A capture (`set_live_assembly(Some)`) drives the views for at most
//! `LIVE_ASSEMBLY_TTL_MS`. A successful read that found the UI closed or
//! concealed (`set_live_assembly(None)`), like a capture the log anchor
//! rejects, also hides the log-side choice the previous capture belonged to.
//! A reader that can no longer vouch for the UI calls
//! [`Tracker::clear_live_assembly`], and a failed read sends nothing; both fall
//! back to the log-side choice and never hide it.

use super::assemble::{offered_half, Half};
use super::Tracker;
use hm_contract::types::{DiscoverCardVM, DiscoverVM, MatchSide};

/// How long one capture stays usable without a fresh read.
const LIVE_ASSEMBLY_TTL_MS: i64 = 1500;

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

    /// `game_vm().match_started_at` without building the whole view: the
    /// identity every live capture and detail query is checked against.
    pub fn match_started_at(&self) -> Option<i64> {
        if !self.cs.game.in_game {
            return None;
        }
        self.retained_match_started_at()
    }

    pub(super) fn retained_match_started_at(&self) -> Option<i64> {
        if !self.cs.game.in_game
            && (self.cs.game.result.is_none() || self.scene.as_deref() != Some("GAMEPLAY"))
        {
            return None;
        }
        match self.game_start_log_ts {
            Some(ts) if ts <= self.now_ms() + 5000 => Some(ts),
            _ => (self.game_start_wall > 0).then_some(self.game_start_wall),
        }
    }

    pub(super) fn invalidate_live_assembly(&mut self) {
        self.assembly_generation = self.assembly_generation.wrapping_add(1);
        self.clear_live_assembly();
        self.closed_assembly_choice = None;
    }

    pub(super) fn finish_live_assembly(&mut self, choice: Option<i64>) {
        let Some(current) = self.live_assembly.as_ref().map(|s| s.state.choice_id) else {
            return;
        };
        if choice.is_none_or(|id| id == current) {
            self.closed_assembly_choice = self.match_started_at().map(|at| (at, current));
            self.set_live_assembly(None);
        }
    }

    /// The host obtains match_started_at and generation BEFORE RPM begins.
    /// A pre-reset capture cannot reopen a reused choice or hide a newer one.
    /// `None` means the game closed or concealed the UI. Returns whether the
    /// discover or detail views may have changed.
    pub fn set_live_assembly(&mut self, state: Option<LiveAssembly>) -> bool {
        if state
            .as_ref()
            .is_some_and(|s| s.generation != self.assembly_generation)
        {
            return false;
        }
        let before = self.live_assembly_effect();
        match state.filter(|s| self.live_assembly_valid(s)) {
            Some(state) => {
                self.hidden_assembly_choice = None;
                self.live_assembly = Some(LiveAssemblyCapture {
                    state,
                    expires_at: self.now_ms().saturating_add(LIVE_ASSEMBLY_TTL_MS),
                });
            }
            None => {
                if let Some(old) = self.live_assembly.take() {
                    self.hidden_assembly_choice =
                        Some((old.state.match_started_at, old.state.choice_id));
                }
            }
        }
        before != self.live_assembly_effect()
    }

    /// The reader can no longer vouch for the UI (disabled, detached, offsets
    /// suspect, restarted). Unlike `set_live_assembly(None)` this never hides
    /// the log-side choice. Returns whether the views may have changed.
    pub fn clear_live_assembly(&mut self) -> bool {
        let before = self.live_assembly_effect();
        self.live_assembly = None;
        self.hidden_assembly_choice = None;
        before != self.live_assembly_effect()
    }

    /// What the discover and detail views currently take from live input; an
    /// expired capture compares as absent.
    fn live_assembly_effect(&self) -> (Option<LiveAssembly>, bool) {
        (
            self.active_live_assembly().cloned(),
            self.assembly_choice_hidden(),
        )
    }

    fn live_assembly_valid(&self, s: &LiveAssembly) -> bool {
        if !self.cs.game.in_game
            || self.bg.bg_mode
            || self.catchup
            || self.catchup_active
            || s.match_started_at <= 0
            || s.generation != self.assembly_generation
            || self.closed_assembly_choice == Some((s.match_started_at, s.choice_id))
            || self.match_started_at() != Some(s.match_started_at)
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
                    || offered_half(c.halves).is_none()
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
        (self.now_ms() <= capture.expires_at && self.live_assembly_valid(&capture.state))
            .then_some(&capture.state)
    }

    /// Only a read that found the UI closed or concealed hides the log-side
    /// choice; an expired or unconfirmed capture falls back to it.
    pub(super) fn assembly_choice_hidden(&self) -> bool {
        self.hidden_assembly_choice.is_some_and(|(at, choice)| {
            self.match_started_at() == Some(at)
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

    pub(super) fn live_assemble_preview_carrier(&self, entity: i64) -> Option<&str> {
        let state = self.active_live_assembly()?;
        state
            .choices
            .iter()
            .any(|c| c.entity_id == entity)
            .then_some(state.target.card_id.as_str())
            .filter(|cid| !cid.is_empty())
    }

    /// Actual halves of the result preview for one offered choice, including
    /// the retained target half. A missing source never borrows printed text.
    pub(super) fn live_assemble_preview(&self, entity: i64) -> Option<[i64; 2]> {
        let state = self.active_live_assembly()?;
        let choice = state.choices.iter().find(|c| c.entity_id == entity)?;
        let half = usize::from(offered_half(choice.halves)? - 1);
        let source_dbf = |c: &LiveAssembleEntity, at: usize| match Half::of(c.halves[at]) {
            Half::Own => self
                .cards
                .get_by_alias(&c.card_id)
                .map(|c| c.dbf_id)
                .filter(|n| *n > 1),
            Half::Open | Half::Invalid => None,
            Half::Dbf(dbf) => Some(dbf),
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
                        entity_id: c.entity_id,
                        assemble_half: offered_half(c.halves),
                        assemble_selected: (state.selected_entity_id == Some(c.entity_id))
                            .then_some(true),
                        assemble_hovered: state
                            .hovered
                            .is_some_and(|(eid, _)| eid == c.entity_id)
                            .then_some(true),
                        assemble: self.offered_half_text(c.halves, &c.card_id),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::{DiscoverChoice, PowerEvent as E};
    use crate::test_support::scenario::{card, started};

    const AT: i64 = 36_000_000;

    fn entity(entity_id: i64, halves: [i64; 2], target_id: i64) -> LiveAssembleEntity {
        LiveAssembleEntity {
            entity_id,
            controller: 1,
            card_id: "TIME_037".into(),
            halves,
            target_id,
        }
    }

    /// In a game with the log-side assembly choice 7 open, plus the capture
    /// the reader sends for it.
    fn choosing() -> (Tracker, LiveAssembly) {
        let mut t = started(vec![card("TIME_037", 1001, "MINION")]);
        let state = LiveAssembly {
            match_started_at: AT,
            generation: t.assembly_generation(),
            choice_id: 7,
            source_entity_id: 70,
            target: entity(70, [0, 0], 0),
            choices: vec![entity(91, [1, 0], 70), entity(90, [0, 1], 70)],
            selected_entity_id: Some(90),
            hovered: None,
        };
        let discover = E::Discover {
            originating_card_id: None,
            originating_entity_id: None,
            choice_id: 7,
            player_id: Some(1),
            source_card_id: Some("TIME_037".into()),
            source_entity_id: Some(70),
            cards: state
                .choices
                .iter()
                .map(|c| DiscoverChoice {
                    entity_id: c.entity_id,
                    card_id: c.card_id.clone(),
                    ..Default::default()
                })
                .collect(),
        };
        t.feed_power_events(&[discover], false, true);
        (t, state)
    }

    /// `Some(true)` live view, `Some(false)` log-side fallback, `None` hidden.
    fn view(t: &Tracker) -> Option<bool> {
        t.discover_vm()
            .map(|d| d.cards.iter().all(|c| c.assemble_half.is_some()))
    }

    fn at(t: &mut Tracker, now: i64) {
        t.now = Box::new(move || now);
    }

    /// a failed read sends nothing. Read, fail, read at the hot 200 ms
    /// cadence keeps the live view; only expiry falls back to the log view.
    #[test]
    fn failed_reads_keep_the_choice_until_the_capture_expires() {
        let (mut t, state) = choosing();
        assert_eq!(view(&t), Some(false), "log view before any capture");
        assert!(t.set_live_assembly(Some(state.clone())));
        assert_eq!(view(&t), Some(true));
        at(&mut t, AT + 200);
        assert_eq!(view(&t), Some(true), "failed read: nothing sent");
        at(&mut t, AT + 400);
        assert!(!t.set_live_assembly(Some(state.clone())), "same content");
        assert_eq!(view(&t), Some(true));
        at(&mut t, AT + 400 + LIVE_ASSEMBLY_TTL_MS + 1);
        assert_eq!(
            view(&t),
            Some(false),
            "an expired capture is not a hidden choice"
        );
    }

    /// after an interruption the same content is a change again.
    #[test]
    fn a_recovery_frame_with_the_same_content_is_a_change() {
        let (mut t, state) = choosing();
        assert!(t.set_live_assembly(Some(state.clone())));
        at(&mut t, AT + LIVE_ASSEMBLY_TTL_MS + 1);
        assert!(t.set_live_assembly(Some(state)));
        assert_eq!(view(&t), Some(true));
    }

    /// Only a read that found the UI closed hides the log choice; a reader
    /// that cannot vouch for the UI any more falls back to it.
    #[test]
    fn closing_hides_but_clearing_falls_back() {
        let (mut t, state) = choosing();
        assert!(t.set_live_assembly(Some(state.clone())));
        assert!(t.set_live_assembly(None));
        assert_eq!(view(&t), None, "concealed choice");
        assert!(t.clear_live_assembly(), "hidden → log view");
        assert_eq!(view(&t), Some(false));
        assert!(!t.clear_live_assembly(), "nothing left to clear");

        assert!(t.set_live_assembly(Some(state.clone())));
        assert!(t.clear_live_assembly(), "live → log view");
        assert_eq!(view(&t), Some(false));

        // A capture the log anchor rejects hides the choice like a closed UI.
        assert!(t.set_live_assembly(Some(state.clone())));
        let mut other_choice = state;
        other_choice.choice_id = 8;
        assert!(t.set_live_assembly(Some(other_choice)));
        assert_eq!(view(&t), None);
    }

    /// the cheap accessor agrees with the full view.
    #[test]
    fn match_started_at_agrees_with_game_vm() {
        let both = |t: &Tracker| {
            let cheap = t.match_started_at();
            assert_eq!(cheap, t.game_vm().match_started_at);
            cheap
        };
        let mut t = started(Vec::new());
        assert_eq!(both(&t), Some(AT));
        t.game_start_log_ts = Some(AT - 30_000);
        assert_eq!(both(&t), Some(AT - 30_000), "log time wins");
        t.game_start_log_ts = Some(AT + 60_000);
        assert_eq!(both(&t), Some(AT), "future log time ignored");
        t.game_start_wall = 0;
        assert_eq!(both(&t), None);
        let mut idle = Tracker::new(Box::new(crate::test_support::MapCardsDb::default()));
        idle.game_start_wall = AT;
        assert_eq!(both(&idle), None, "not in game");
    }
}
