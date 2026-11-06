//! Entity halves follow HDT's AssembledHalves / RelatedCardsManager (2698623dc0e9).
//! A sentinel of 1 is an offered half, 0 retains the entity's own half, >1 is a dbf.

use crate::card_id::strip_set_prefix;
use crate::types::AssembleComponentVM;

use super::live_assemble::offered_half;
use super::Tracker;

impl Tracker {
    pub(super) fn detail_assembled_halves(&self, entity: i64) -> Option<[i64; 2]> {
        self.live_assemble_preview(entity)
            .or_else(|| self.live_assemble_choice(entity).map(|c| c.halves))
            .or_else(|| self.cs.assembled.get(&entity).copied())
    }

    pub(super) fn assembled_halves(&self, entity: i64) -> Option<[i64; 2]> {
        let halves = self.detail_assembled_halves(entity)?;
        (!halves.contains(&1) && halves.iter().any(|n| *n > 1)).then_some(halves)
    }

    /// Halves of an offered choice: the live capture first, then the log.
    fn choice_halves(&self, entity: i64) -> Option<[i64; 2]> {
        self.live_assemble_choice(entity)
            .map(|c| c.halves)
            .or_else(|| self.cs.assembled.get(&entity).copied())
    }

    pub(super) fn assemble_choice_half(&self, entity: i64) -> Option<u8> {
        offered_half(self.choice_halves(entity)?)
    }

    fn assemble_component(&self, id: &str) -> Option<&AssembleComponentVM> {
        let components = &self.rules.assemble()?.components;
        components
            .get(id)
            .or_else(|| components.get(strip_set_prefix(id)))
    }

    pub(super) fn assemble_choice_text(
        &self,
        entity: i64,
        id: &str,
    ) -> Option<AssembleComponentVM> {
        self.offered_half_text(self.choice_halves(entity)?, id)
    }

    /// Text of the half offered by a choice with these halves.
    pub(super) fn offered_half_text(
        &self,
        halves: [i64; 2],
        id: &str,
    ) -> Option<AssembleComponentVM> {
        let half = usize::from(offered_half(halves)? - 1);
        let source = if halves[half] > 1 {
            self.cards.get_by_dbf(halves[half])?.id.as_str()
        } else {
            id
        };
        let mut text = self.assemble_component(source)?.clone();
        text.en[1 - half].clear();
        text.zh[1 - half].clear();
        Some(text)
    }

    pub(super) fn assembled_text(&self, entity: i64, id: &str) -> Option<AssembleComponentVM> {
        let halves = self.assembled_halves(entity)?;
        let mut text = AssembleComponentVM::default();
        for (half, dbf) in halves.into_iter().enumerate() {
            let source = if dbf > 1 {
                self.cards.get_by_dbf(dbf)?.id.as_str()
            } else {
                id
            };
            let component = self.assemble_component(source)?;
            text.en[half].clone_from(&component.en[half]);
            text.zh[half].clone_from(&component.zh[half]);
        }
        Some(text)
    }

    pub(super) fn assembled_name(&self, entity: i64, id: &str, base: &str) -> Option<String> {
        let halves = self.assembled_halves(entity)?;
        let own = self.cards.get_by_alias(id).map(|c| c.dbf_id);
        let mut parts = Vec::new();
        for dbf in halves {
            if dbf <= 1 || Some(dbf) == own {
                continue;
            }
            let name = self.cards.get_by_dbf(dbf).map_or("?", |c| c.name.as_str());
            if !parts.contains(&name) {
                parts.push(name);
            }
        }
        (!parts.is_empty()).then(|| format!("{base} · {}", parts.join(" + ")))
    }
}
