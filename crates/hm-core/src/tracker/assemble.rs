//! Entity halves follow HDT's AssembledHalves / RelatedCardsManager (2698623dc0e9).
//! 哨兵值：1 是待选实体空着的那一半（它提供的是另一半），0 保留实体自己的那一半，
//! 大于 1 是来源卡 dbf；负数是日志里的非法值，按「拿不准」处理。

use crate::card_id::strip_set_prefix;
use hm_contract::types::AssembleComponentVM;

use super::Tracker;

/// 一半的哨兵值解出来是什么；日志侧与实时拼装界面共用这一份。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Half {
    /// 1：待选实体上空着、由拼装目标补上的那一半。
    Open,
    /// 0：保留实体自己的那一半。
    Own,
    /// 大于 1：来源卡的 dbf。
    Dbf(i64),
    /// 负数：日志里的非法半段值，谁都不信——不借印刷卡、不进池、文字不取。
    /// 实时路径（`hm-memory` / `live_assemble`）读到负半段整条拒收；日志路径原样存下，由这里标成非法。
    Invalid,
}

impl Half {
    pub(super) fn of(sentinel: i64) -> Self {
        match sentinel {
            1 => Self::Open,
            n if n > 1 => Self::Dbf(n),
            0 => Self::Own,
            _ => Self::Invalid,
        }
    }
}

/// The half a choice entity offers: the other half carries the sentinel 1.
/// An invalid value on the offered side means the offer is unreadable.
pub(super) fn offered_half(halves: [i64; 2]) -> Option<u8> {
    match halves.map(Half::of) {
        [Half::Own | Half::Dbf(_), Half::Open] => Some(1),
        [Half::Open, Half::Own | Half::Dbf(_)] => Some(2),
        _ => None,
    }
}

impl Tracker {
    pub(super) fn detail_assembled_halves(&self, entity: i64) -> Option<[i64; 2]> {
        self.live_assemble_preview(entity)
            .or_else(|| self.live_assemble_choice(entity).map(|c| c.halves))
            .or_else(|| self.cs.assembled.get(&entity).copied())
    }

    /// The halves of an assembled (not merely offered) entity: no open slot and at least
    /// one half that is not the entity's own. An invalid half counts — the entity is
    /// assembled with parts nobody can read, so callers treat it as unknown rather
    /// than falling back to the printed card.
    pub(super) fn assembled_halves(&self, entity: i64) -> Option<[i64; 2]> {
        let halves = self.detail_assembled_halves(entity)?;
        let kinds = halves.map(Half::of);
        (!kinds.contains(&Half::Open)
            && kinds
                .iter()
                .any(|h| matches!(h, Half::Dbf(_) | Half::Invalid)))
        .then_some(halves)
    }

    /// 这一半的文字从哪张卡取：来源 dbf 那张，否则实体自己（`id`）；非法半段没有文字。
    fn half_source<'a>(&'a self, sentinel: i64, id: &'a str) -> Option<&'a str> {
        match Half::of(sentinel) {
            Half::Dbf(dbf) => self.cards.get_by_dbf(dbf).map(|c| c.id.as_str()),
            Half::Open | Half::Own => Some(id),
            Half::Invalid => None,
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
            let name = self.cards.get_by_dbf(dbf)?.name.as_str();
            if !parts.contains(&name) {
                parts.push(name);
            }
        }
        (!parts.is_empty()).then(|| format!("{base} · {}", parts.join(" + ")))
    }
}
