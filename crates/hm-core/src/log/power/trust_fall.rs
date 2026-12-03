//! 信任背摔（WORK_001）单次结算产生的两张手牌实体追踪（CORE-02）。
use super::*;

const WORK_001: &str = "WORK_001";
const WORK_001_BUFFS: [&str; 2] = ["WORK_001e", "WORK_001e2"];

impl PowerLogParser {
    pub(super) fn note_trust_fall_hand(&mut self, id: i64) {
        if let Some(hands) = self
            .play_stack
            .last_mut()
            .and_then(PlayFrame::card_opt_mut)
            .and_then(|c| c.trust_fall_hands.as_mut())
        {
            hands.record(id);
        }
    }

    pub(super) fn note_trust_fall_resolution_stats(&mut self, id: i64) {
        let Some(frame) = self
            .play_stack
            .last()
            .filter(|frame| frame.card().trust_fall_hands.is_some())
        else {
            return;
        };
        let Some(stats) = self.trust_fall_hand_stats(id, frame.entity_id) else {
            return;
        };
        if let Some(hands) = self
            .play_stack
            .last_mut()
            .and_then(PlayFrame::card_opt_mut)
            .and_then(|card| card.trust_fall_hands.as_mut())
        {
            hands.note_stats(id, stats);
        }
    }

    fn trust_fall_source_matches(&self, id: i64, source: i64, controller: i64) -> bool {
        let creator = self.tag_creator_int(id);
        let displayed = self.tag_int(id, "DISPLAYED_CREATOR");
        self.controller_of(id) == controller
            && (creator == source || displayed == source)
            && (creator == 0 || creator == source)
            && (displayed == 0 || displayed == source)
            && self
                .entities
                .get(&id)
                .is_some_and(|e| !e.origin.identity_changed)
    }

    pub(super) fn bind_trust_fall_hands(&mut self, frame: &PlayFrame) {
        let Some((first, second)) = frame.card().trust_fall_hands.and_then(TrustFallHands::pair)
        else {
            return;
        };
        if self.card_id_str(frame.entity_id) != WORK_001
            || self.synthesized_snapshot_active
            || ![first.id, second.id].iter().all(|&id| {
                self.tag_of(id, "ZONE") == Some("HAND")
                    && self.trust_fall_source_matches(id, frame.entity_id, frame.actor_controller)
            })
        {
            return;
        }
        for (id, partner) in [(first.id, second.id), (second.id, first.id)] {
            if let Some(e) = self.entity_mut(id) {
                e.trust_fall = Some(Box::new(TrustFallMember {
                    before_play: None,
                    partner,
                    source: frame.entity_id,
                    controller: frame.actor_controller,
                    resolution: frame.seq,
                }));
            }
        }
        for hand in [first, second] {
            // A later tag or another enchantment can invalidate the observed pair of values.
            let fresh_stats = hand.observed_stats.is_some_and(|observed| {
                self.trust_fall_hand_stats(hand.id, frame.entity_id) == Some(observed)
            });
            self.observe_trust_fall_face(hand.id, fresh_stats);
        }
    }

    pub(super) fn detach_trust_fall(&mut self, id: i64) {
        if let Some(pair) = self.entity_mut(id).and_then(|e| e.trust_fall.take()) {
            if let Some(partner) = self.entity_mut(pair.partner) {
                if partner
                    .trust_fall
                    .as_ref()
                    .is_some_and(|p| p.partner == id && p.resolution == pair.resolution)
                {
                    partner.trust_fall = None;
                }
            }
        }
    }

    // 在离手入场前快照攻血，避免场上光环改写手牌数值。
    pub(super) fn snapshot_trust_fall_play(&mut self, id: i64) {
        let Some(pair) = self.entities.get(&id).and_then(|e| e.trust_fall.as_ref()) else {
            return;
        };
        let stats = self.trust_fall_hand_stats(id, pair.source);
        if let Some(pair) = self.entity_mut(id).and_then(|e| e.trust_fall.as_mut()) {
            pair.before_play = stats;
        }
    }

    fn trust_fall_hand_stats(&self, id: i64, source: i64) -> Option<[i64; 2]> {
        if self.tag_of(id, "ZONE") != Some("HAND") {
            return None;
        }
        let mut attached = self.entities.keys().copied().filter(|&buff| {
            self.tag_int(buff, "ATTACHED") == id && self.tag_of(buff, "ZONE") == Some("PLAY")
        });
        let buff = attached.next()?;
        if attached.next().is_some()
            || !WORK_001_BUFFS.contains(&self.card_id_str(buff))
            || self.tag_creator_int(buff) != source
        {
            return None;
        }
        Some([
            strict_int(self.tag_of(id, "ATK")?)?,
            strict_int(self.tag_of(id, "HEALTH")?)?,
        ])
    }

    pub(super) fn observe_trust_fall_face(&mut self, id: i64, fresh_stats: bool) {
        let Some(pair) = self.entities.get(&id).and_then(|e| e.trust_fall.as_deref()) else {
            return;
        };
        let face = self.card_id_str(id);
        if face.is_empty()
            || self.tag_of(id, "CARDTYPE") != Some("MINION")
            || self.synthesized_snapshot_active
            || self.is_bg()
            || self.in_game_reset()
            || !self.trust_fall_source_matches(id, pair.source, pair.controller)
            || !self.trust_fall_source_matches(pair.partner, pair.source, pair.controller)
            || self.tag_of(pair.partner, "ZONE") != Some("HAND")
            || !self
                .entities
                .get(&pair.partner)
                .and_then(|e| e.trust_fall.as_ref())
                .is_some_and(|p| p.partner == id && p.resolution == pair.resolution)
        {
            return;
        }
        let in_hand = self.tag_of(id, "ZONE") == Some("HAND");
        if !in_hand
            && !self
                .play_stack
                .last()
                .is_some_and(|f| f.entity_id == id && f.block_type == BlockType::Play)
        {
            return;
        }
        let combined = if fresh_stats && in_hand {
            self.trust_fall_hand_stats(id, pair.source)
        } else {
            pair.before_play
        };
        self.emit(PowerEvent::TrustFallPartner {
            hand: pair.partner,
            source: pair.source,
            controller: pair.controller,
            revealed: face.to_owned(),
            combined,
        });
    }
}
