use hm_contract::types::{DynamicRelatedBranchVM, DynamicRelatedKind, DynamicRelatedVM};

use super::Tracker;

// Each printed battlecry combines the effects of two schools. Card build 256589.
const FORMS: [(&str, &str, &str); 21] = [
    ("VAC_449t", "ARCANE", "FIRE"),
    ("VAC_449t1", "ARCANE", "FROST"),
    ("VAC_449t2", "ARCANE", "NATURE"),
    ("VAC_449t3", "ARCANE", "HOLY"),
    ("VAC_449t4", "ARCANE", "SHADOW"),
    ("VAC_449t5", "ARCANE", "FEL"),
    ("VAC_449t6", "FIRE", "FROST"),
    ("VAC_449t7", "FIRE", "NATURE"),
    ("VAC_449t8", "FIRE", "HOLY"),
    ("VAC_449t9", "FIRE", "SHADOW"),
    ("VAC_449t10", "FIRE", "FEL"),
    ("VAC_449t11", "FROST", "NATURE"),
    ("VAC_449t12", "FROST", "HOLY"),
    ("VAC_449t13", "FROST", "SHADOW"),
    ("VAC_449t14", "FROST", "FEL"),
    ("VAC_449t15", "NATURE", "HOLY"),
    ("VAC_449t16", "NATURE", "SHADOW"),
    ("VAC_449t17", "NATURE", "FEL"),
    ("VAC_449t18", "HOLY", "SHADOW"),
    ("VAC_449t19", "HOLY", "FEL"),
    ("VAC_449t20", "SHADOW", "FEL"),
];

pub(super) fn tracks_spell_schools(face: &str) -> bool {
    matches!(face, "VAC_449" | "BE_171" | "BE_303")
}

impl Tracker {
    pub(super) fn capture_school_holders(&mut self, source: i64) {
        let mut ids = Vec::new();
        ids.extend(
            self.cs
                .my_hand
                .iter()
                .filter(|(id, face)| {
                    tracks_spell_schools(face) && !self.cs.pending_hand_exits.contains(*id)
                })
                .map(|(&id, _)| id),
        );
        ids.extend(
            self.cs
                .opp_hand
                .iter()
                .filter(|(_, hand)| {
                    self.projected_opp_hand_card_id(hand)
                        .is_some_and(tracks_spell_schools)
                })
                .map(|(&id, _)| id),
        );
        self.cs.school_holders_at_play = (!ids.is_empty()).then_some((source, ids));
    }

    pub(super) fn reset_school_holder(&mut self, entity: i64) {
        self.cs.held_school_spells.shift_remove(&entity);
        if let Some((_, ids)) = &mut self.cs.school_holders_at_play {
            ids.retain(|&id| id != entity);
        }
    }

    pub(super) fn record_held_school(
        &mut self,
        entity: i64,
        mine: bool,
        school: &str,
        spell: &str,
    ) {
        if !self
            .cs
            .school_holders_at_play
            .as_ref()
            .is_some_and(|(source, _)| *source == entity)
        {
            return;
        }
        if !matches!(
            school,
            "ARCANE" | "FIRE" | "FROST" | "NATURE" | "HOLY" | "SHADOW" | "FEL"
        ) {
            return;
        }
        let Some((_, holders)) = self.cs.school_holders_at_play.take() else {
            return;
        };
        for id in holders {
            let face = if mine {
                self.cs.my_hand.get(&id).map(String::as_str)
            } else {
                self.cs
                    .opp_hand
                    .get(&id)
                    .and_then(|hand| self.projected_opp_hand_card_id(hand))
            };
            let Some(face) = face.filter(|id| tracks_spell_schools(id)) else {
                continue;
            };
            let limit = if face == "VAC_449" { 2 } else { 7 };
            let seen = self.cs.held_school_spells.entry(id).or_default();
            if seen.len() < limit && !seen.iter().any(|(known, _)| known == school) {
                seen.push((school.to_owned(), spell.to_owned()));
            }
        }
    }

    pub(super) fn carress_forms(&self, entity: i64) -> Option<DynamicRelatedVM> {
        let seen = self
            .cs
            .held_school_spells
            .get(&entity)
            .map_or(&[][..], Vec::as_slice);
        let cards: Vec<_> = FORMS
            .iter()
            .filter(|(_, a, b)| seen.iter().all(|(school, _)| school == a || school == b))
            .map(|(id, _, _)| self.cards.get(id).map(|card| card.to_lite()))
            .collect::<Option<_>>()?;
        let mut branches = vec![DynamicRelatedBranchVM {
            label: "carressForms".into(),
            cards: cards.clone(),
            ..Default::default()
        }];
        if !seen.is_empty() {
            branches.push(DynamicRelatedBranchVM {
                label: "carressSpells".into(),
                cards: seen
                    .iter()
                    .filter_map(|(_, id)| self.cards.get_by_alias(id))
                    .map(|card| card.to_lite())
                    .collect(),
                ..Default::default()
            });
        }
        Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Genpool,
            cards,
            branches: Some(branches),
            ..Default::default()
        })
    }
}
