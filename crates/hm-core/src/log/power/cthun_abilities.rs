//! 将已结算的克苏恩技能精确归属到触发它的来源卡牌与当次打出动作。

use std::num::NonZeroI64;

use crate::card_id::{
    ARCANE_SEAL, ARCANE_SEAL_DBF, CTHUN_ABILITIES, DARK_DEACON, DARK_DEACON_DBF,
    GARGANTUAN_SLITHERER, GARGANTUAN_SLITHERER_DBF, REMNANT_OF_THE_EMPIRE,
    REMNANT_OF_THE_EMPIRE_DBF, SPAWN_OF_CTHUN, SPAWN_OF_CTHUN_DBF, WATCH_OVER, WATCH_OVER_DBF,
};
use crate::events::PowerEvent;

use super::{strict_int, BlockType, PlayFrame, PowerLogParser};

impl PowerLogParser {
    /// 克苏恩技能既可在来源 `POWER` 或抉择 `TRIGGER` 内直接改写玩家标签，也可在嵌套执行的技能衍生物 `POWER`（含 `BE_013t3` 派生的吸血子法术 `BE_013t6`）内写入。
    pub(super) fn note_cthun_ability_tag(&mut self, controller: i64, ability: usize) {
        if controller <= 0
            || self.is_bg()
            || self.in_game_reset()
            || self.synthesized_snapshot_active
        {
            return;
        }
        let Some((index, _)) = self.cthun_source_power_for_stack(controller) else {
            return;
        };
        self.remember_cthun_ability(index, CTHUN_ABILITIES[ability]);
    }

    pub(super) fn finish_cthun_abilities(&mut self, frame: &PlayFrame) {
        if !matches!(
            frame.block_type,
            BlockType::Play | BlockType::Power | BlockType::Trigger
        ) || frame.actor_controller <= 0
            || self.is_bg()
            || self.in_game_reset()
            || self.synthesized_snapshot_active
            || frame.counted_play_countered
            || self.is_entity_countered(frame.entity_id)
        {
            return;
        }

        if frame.block_type == BlockType::Trigger {
            let resolved = &frame.card().cthun_abilities;
            let Some(((source_card, _), block_seq)) = self
                .cthun_trigger_source(frame)
                .zip(NonZeroI64::new(frame.seq))
                .filter(|_| !resolved.is_empty())
            else {
                return;
            };
            self.emit(PowerEvent::CthunAbilitiesTriggered {
                source_card_id: source_card.to_owned(),
                source: frame.entity_id,
                controller: frame.actor_controller,
                block_seq,
                ability_card_ids: resolved.iter().map(|&id| id.to_owned()).collect(),
            });
            return;
        }

        let Some((source_card, _)) = self.cthun_ability_source(frame) else {
            self.note_executed_cthun_token(frame);
            return;
        };
        let state = frame.card();
        let mut resolved: Vec<&'static str> = state.completed_cthun_abilities.clone();
        for &ability in &state.cthun_abilities {
            if !resolved.contains(&ability) {
                resolved.push(ability);
            }
        }
        if resolved.is_empty() {
            return;
        }
        if let Some(index) = (frame.block_type == BlockType::Power)
            .then(|| self.enclosing_cthun_effect(frame.entity_id, frame.actor_controller))
            .flatten()
        {
            // 外层 PLAY 块在封口前仍可能报出反制；合并并去重已完成的技能。
            let completed = &mut self.play_stack[index].card_mut().completed_cthun_abilities;
            for ability in resolved {
                if !completed.contains(&ability) {
                    completed.push(ability);
                }
            }
            return;
        }
        if let Some(block_seq) = NonZeroI64::new(frame.seq) {
            self.emit(PowerEvent::CthunAbilitiesResolved {
                source_card_id: source_card.to_owned(),
                source: frame.entity_id,
                controller: frame.actor_controller,
                block_seq,
                ability_card_ids: resolved.iter().map(|&id| id.to_owned()).collect(),
            });
        }
    }

    fn cthun_token_ability(face: &str) -> Option<&'static str> {
        if let Some(ability) = CTHUN_ABILITIES.into_iter().find(|&ability| ability == face) {
            return Some(ability);
        }
        // `BE_013t6` 是 `BE_013t3` 派生的吸血子法术（`CREATOR_DBID=132343`）。
        (face == "BE_013t6").then_some("BE_013t3")
    }

    /// 即使对应的已使用位此前已置位，实际执行的技能衍生物仍可证实本次结算。
    fn note_executed_cthun_token(&mut self, frame: &PlayFrame) {
        if frame.block_type != BlockType::Power {
            return;
        }
        let face = self.card_id_str(frame.entity_id);
        let Some(ability) = Self::cthun_token_ability(face) else {
            return;
        };
        let creator = self.tag_creator_int(frame.entity_id);
        let Some((index, creator_dbf)) = self
            .cthun_source_power(creator, frame.actor_controller)
            .or_else(|| {
                let index = self.play_stack.len().checked_sub(1)?;
                let trigger = &self.play_stack[index];
                if trigger.entity_id != creator
                    || trigger.actor_controller != frame.actor_controller
                {
                    return None;
                }
                self.cthun_trigger_source(trigger)
                    .map(|(_, dbf_id)| (index, dbf_id))
            })
        else {
            return;
        };
        if self
            .tag_of(frame.entity_id, "CREATOR_DBID")
            .is_none_or(|dbf| strict_int(dbf).is_some_and(|dbf| dbf == 0 || dbf == creator_dbf))
        {
            self.remember_cthun_ability(index, ability);
        }
    }

    /// 克苏恩领域（`BE_013t2`）无独立 `POWER` 块，重复触发时靠本体 `REVEALED=1` 或衍生附魔（`BE_013t2e*`）进场证实。
    pub(super) fn note_cthun_domain_execution(&mut self, entity_id: i64, controller: i64) {
        if controller <= 0
            || self.is_bg()
            || self.in_game_reset()
            || self.synthesized_snapshot_active
        {
            return;
        }
        let domain_id = CTHUN_ABILITIES[1];
        let face = self.card_id_str(entity_id);
        let is_domain_or_enchant = face == domain_id
            || (face.starts_with(domain_id) && face.as_bytes().get(domain_id.len()) == Some(&b'e'));
        if !is_domain_or_enchant {
            return;
        }
        let creator = self.tag_creator_int(entity_id);
        let found = self.cthun_source_power_for_stack(controller).or_else(|| {
            let index = self.play_stack.len().checked_sub(1)?;
            let frame = &self.play_stack[index];
            if frame.actor_controller != controller {
                return None;
            }
            let (_, dbf_id) = self.cthun_trigger_source(frame)?;
            let parent_creator = (creator > 0).then(|| self.tag_creator_int(creator));
            let linked = creator == 0
                || creator == frame.entity_id
                || parent_creator == Some(frame.entity_id);
            linked.then_some((index, dbf_id))
        });
        let Some((index, _)) = found else {
            return;
        };
        self.remember_cthun_ability(index, domain_id);
    }

    /// 跳过由 `CREATOR` 串联的嵌套克苏恩技能衍生物 `POWER` 帧（如 `BE_013t3` -> `BE_013t6`），向上定位 `controller` 的外层来源 `POWER` 帧。
    fn cthun_source_power_for_stack(&self, controller: i64) -> Option<(usize, i64)> {
        let mut cursor = self.play_stack.len();
        let mut expected_entity: Option<i64> = None;
        while cursor > 0 {
            let idx = cursor - 1;
            let frame = &self.play_stack[idx];
            if let Some(want) = expected_entity {
                if frame.entity_id != want {
                    return None;
                }
            }
            if let Some(found) = self.cthun_source_power_at(idx, frame.entity_id, controller) {
                return Some(found);
            }
            if frame.block_type == BlockType::Power
                && frame.actor_controller == controller
                && Self::cthun_token_ability(self.card_id_str(frame.entity_id)).is_some()
            {
                let creator = self.tag_creator_int(frame.entity_id);
                if creator <= 0 {
                    return None;
                }
                expected_entity = Some(creator);
                cursor = idx;
                continue;
            }
            return None;
        }
        None
    }

    fn cthun_source_power_at(
        &self,
        top_idx: usize,
        source: i64,
        controller: i64,
    ) -> Option<(usize, i64)> {
        let index = self.play_stack[..=top_idx].iter().rposition(|frame| {
            frame.block_type != BlockType::Trigger
                || frame.entity_id != source
                || frame.actor_controller != controller
        })?;
        let frame = &self.play_stack[index];
        if frame.block_type != BlockType::Power
            || frame.entity_id != source
            || frame.actor_controller != controller
        {
            return None;
        }
        let (_, dbf_id) = self.cthun_ability_source(frame)?;
        Some((index, dbf_id))
    }

    /// 抉择可在来源自身拥有的 `TRIGGER` 中运行；中间每一层帧都必须属于同一实体与控制者。
    fn enclosing_cthun_effect(&self, source: i64, controller: i64) -> Option<usize> {
        let index = self.play_stack.iter().rposition(|frame| {
            frame.block_type != BlockType::Trigger
                || frame.entity_id != source
                || frame.actor_controller != controller
        })?;
        let frame = &self.play_stack[index];
        (matches!(frame.block_type, BlockType::Play | BlockType::Power)
            && frame.entity_id == source
            && frame.actor_controller == controller)
            .then_some(index)
    }

    fn cthun_source_power(&self, source: i64, controller: i64) -> Option<(usize, i64)> {
        let index = self.enclosing_cthun_effect(source, controller)?;
        let frame = &self.play_stack[index];
        if frame.block_type != BlockType::Power {
            return None;
        }
        let (_, dbf_id) = self.cthun_ability_source(frame)?;
        Some((index, dbf_id))
    }

    fn cthun_ability_source(&self, frame: &PlayFrame) -> Option<(&'static str, i64)> {
        if frame.actor_controller <= 0 {
            return None;
        }
        match self.card_id_str(frame.entity_id) {
            ARCANE_SEAL => Some((ARCANE_SEAL, ARCANE_SEAL_DBF)),
            REMNANT_OF_THE_EMPIRE => Some((REMNANT_OF_THE_EMPIRE, REMNANT_OF_THE_EMPIRE_DBF)),
            DARK_DEACON => Some((DARK_DEACON, DARK_DEACON_DBF)),
            SPAWN_OF_CTHUN => Some((SPAWN_OF_CTHUN, SPAWN_OF_CTHUN_DBF)),
            GARGANTUAN_SLITHERER => Some((GARGANTUAN_SLITHERER, GARGANTUAN_SLITHERER_DBF)),
            WATCH_OVER => Some((WATCH_OVER, WATCH_OVER_DBF)),
            _ => None,
        }
    }

    fn cthun_trigger_source(&self, frame: &PlayFrame) -> Option<(&'static str, i64)> {
        if frame.block_type != BlockType::Trigger || frame.actor_controller <= 0 {
            return None;
        }
        crate::card_id::delayed_cthun_source(self.card_id_str(frame.entity_id))
    }

    fn remember_cthun_ability(&mut self, index: usize, ability: &'static str) {
        let abilities = &mut self.play_stack[index].card_mut().cthun_abilities;
        if !abilities.contains(&ability) {
            abilities.push(ability);
        }
    }
}
