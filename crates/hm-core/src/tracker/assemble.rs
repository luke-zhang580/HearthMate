//! Entity halves follow HDT's AssembledHalves / RelatedCardsManager (2698623dc0e9).
//! A sentinel of 1 is an offered half, 0 retains the entity's own half, >1 is a dbf.

use crate::card_id::strip_set_prefix;
use crate::types::AssembleComponentVM;

use super::Tracker;

/// 一半的哨兵值解出来是什么；日志侧与实时拼装界面共用这一份。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Half {
    /// 1：待选实体上空着、由拼装目标补上的那一半。
    Open,
    /// 0：保留实体自己的那一半（不合法的负数也按它算）。
    Own,
    /// 大于 1：来源卡的 dbf。
    Dbf(i64),
}

impl Half {
    pub(super) fn of(sentinel: i64) -> Self {
        match sentinel {
            1 => Self::Open,
            n if n > 1 => Self::Dbf(n),
            _ => Self::Own,
        }
    }
}

/// The half a choice entity offers: the other half carries the sentinel 1.
pub(super) fn offered_half(halves: [i64; 2]) -> Option<u8> {
    match halves.map(Half::of) {
        [Half::Open, Half::Open] => None,
        [_, Half::Open] => Some(1),
        [Half::Open, _] => Some(2),
        _ => None,
    }
}

impl Tracker {
    pub(super) fn detail_assembled_halves(&self, entity: i64) -> Option<[i64; 2]> {
        self.live_assemble_preview(entity)
            .or_else(|| self.live_assemble_choice(entity).map(|c| c.halves))
            .or_else(|| self.cs.assembled.get(&entity).copied())
    }

    pub(super) fn assembled_halves(&self, entity: i64) -> Option<[i64; 2]> {
        let halves = self.detail_assembled_halves(entity)?;
        let kinds = halves.map(Half::of);
        (!kinds.contains(&Half::Open) && kinds.iter().any(|h| matches!(h, Half::Dbf(_))))
            .then_some(halves)
    }

    /// 这一半的文字从哪张卡取：来源 dbf 那张，否则实体自己（`id`）。
    fn half_source<'a>(&'a self, sentinel: i64, id: &'a str) -> Option<&'a str> {
        match Half::of(sentinel) {
            Half::Dbf(dbf) => self.cards.get_by_dbf(dbf).map(|c| c.id.as_str()),
            Half::Open | Half::Own => Some(id),
        }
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
        let source = self.half_source(halves[half], id)?;
        let mut text = self.assemble_component(source)?.clone();
        text.en[1 - half].clear();
        text.zh[1 - half].clear();
        Some(text)
    }

    pub(super) fn assembled_text(&self, entity: i64, id: &str) -> Option<AssembleComponentVM> {
        let halves = self.assembled_halves(entity)?;
        let mut text = AssembleComponentVM::default();
        for (half, sentinel) in halves.into_iter().enumerate() {
            let source = self.half_source(sentinel, id)?;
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
        for sentinel in halves {
            let Half::Dbf(dbf) = Half::of(sentinel) else {
                continue;
            };
            if Some(dbf) == own {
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
