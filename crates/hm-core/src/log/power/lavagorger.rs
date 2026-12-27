//! 火成熔岩吞食者的探底先选中临时选项实体，随后移动原牌库实体并结算护甲。

use super::*;

pub(super) const IGNEOUS_LAVAGORGER: &str = "TID_714";

#[derive(Debug, Clone, Default)]
pub(super) struct LavagorgerDredge {
    option: i64,
    history_target: Option<i64>,
    pending_history_target: bool,
    conflicting_target: bool,
    armor_gain: Option<i64>,
    saw_armor_change: bool,
}

impl PowerLogParser {
    pub(super) fn begin_lavagorger_dredge(&mut self, choice: &PendingDiscover, option: i64) {
        let Some(source) = choice.source_entity_id.filter(|&id| id != option) else {
            return;
        };
        if self.card_id_str(source) != IGNEOUS_LAVAGORGER
            || self.is_bg()
            || self.synthesized_snapshot_active
            || self.in_game_reset()
        {
            return;
        }
        if let Some(frame) = self.play_stack.last_mut().filter(|frame| {
            frame.block_type == BlockType::Power
                && frame.entity_id == source
                && Some(frame.seq) == choice.hand_choice_frame
                && frame.actor_controller > 0
                && Some(frame.actor_controller) == choice.player_id
        }) {
            let dredge = frame.card_mut().lavagorger_dredge.get_or_insert_with(|| {
                Box::new(LavagorgerDredge {
                    option,
                    ..Default::default()
                })
            });
            dredge.conflicting_target |= dredge.option != option;
        }
    }

    fn lavagorger_dredge_mut(&mut self) -> Option<&mut LavagorgerDredge> {
        self.play_stack
            .last_mut()?
            .card_opt_mut()?
            .lavagorger_dredge
            .as_deref_mut()
    }

    pub(super) fn begin_lavagorger_history_target(&mut self, meta: &str, count: i64) {
        if let Some(dredge) = self.lavagorger_dredge_mut() {
            dredge.pending_history_target = meta == "HISTORY_TARGET" && count == 1;
        }
    }

    pub(super) fn note_lavagorger_history_target(&mut self, line: &str) -> bool {
        let Some(dredge) = self.lavagorger_dredge_mut() else {
            return false;
        };
        if !std::mem::take(&mut dredge.pending_history_target) {
            return false;
        }
        let target = RE_META_INFO
            .captures(line)
            .filter(|info| &info[1] == "0")
            .and_then(|info| Self::ref_entity_id(&info[2]))
            .filter(|&id| id > 0);
        if let Some(target) = target {
            dredge.conflicting_target |= dredge
                .history_target
                .replace(target)
                .is_some_and(|prior| prior != target);
        }
        target.is_some()
    }

    pub(super) fn note_lavagorger_armor(&mut self, hero: i64, old: Option<&str>, value: &str) {
        let Some(effect) = self.sub_spells.last().filter(|effect| {
            effect.prefab == ARMOR_GAIN_PREFAB
                && effect.depth == self.play_stack.len()
                && effect.expected_targets == Some(1)
                && effect.targets.as_slice() == [hero]
        }) else {
            return;
        };
        let Some(block) = self.play_stack.last().filter(|block| {
            block.entity_id == effect.source_entity_id && block.card().lavagorger_dredge.is_some()
        }) else {
            return;
        };
        if self.is_entity_definition(hero)
            || self.tag_of(hero, "CARDTYPE") != Some("HERO")
            || self.controller_of(hero) != block.actor_controller
            || self.current_hero_by_pid.get(&block.actor_controller) != Some(&hero)
        {
            return;
        }
        let gain = old
            .and_then(strict_int)
            .zip(strict_int(value))
            .filter(|&(before, after)| before >= 0 && after > before)
            .map(|(before, after)| after - before);
        if let Some(dredge) = self.lavagorger_dredge_mut() {
            dredge.armor_gain = if dredge.saw_armor_change { None } else { gain };
            dredge.saw_armor_change = true;
        }
    }

    pub(super) fn emit_lavagorger_dredge(&mut self, frame: &PlayFrame) {
        let Some(dredge) = frame
            .card()
            .lavagorger_dredge
            .as_deref()
            .filter(|dredge| !dredge.conflicting_target)
        else {
            return;
        };
        let option = dredge.option;
        let controller = frame.actor_controller;
        if self.in_game_reset()
            || self.card_id_str(frame.entity_id) != IGNEOUS_LAVAGORGER
            || self.controller_of(frame.entity_id) != controller
            || self.controller_of(option) != controller
            || !matches!(self.tag_of(option, "ZONE"), Some("SETASIDE" | "GRAVEYARD"))
        {
            return;
        }
        let copied_from = self
            .tag_of(option, "COPIED_FROM_ENTITY_ID")
            .and_then(strict_int)
            .filter(|&id| id > 0);
        if copied_from
            .zip(dredge.history_target)
            .is_some_and(|(link, history)| link != history)
        {
            return;
        }
        let Some(entity_id) = copied_from.or(dredge.history_target).filter(|&id| {
            id != frame.entity_id
                && self.controller_of(id) == controller
                && self.tag_of(id, "ZONE") == Some("DECK")
        }) else {
            return;
        };
        // R17.17-01：对手熔岩吞食者若目标无 `REVEALED=1`，仅允许使用探底备选项自身公开揭示的卡面与费用，
        // 严禁回退读取牌库实体缓存卡面或缓存费用（防明牌洗入/拼点已见牌泄露）。
        let opp_unrevealed = self.local_player_id > 0
            && controller != self.local_player_id
            && self.tag_by_alias(entity_id, &["REVEALED", "410"]) != Some("1");
        let original_card = self.card_id_str(entity_id);
        let option_card = self.card_id_str(option);
        if !original_card.is_empty() && !option_card.is_empty() && original_card != option_card {
            return;
        }
        let card_id = if opp_unrevealed || original_card.is_empty() {
            option_card.to_owned()
        } else {
            original_card.to_owned()
        };
        let reported_cost = |id| {
            // 完整实体定义可能合成省略的零值；临时探底选项必须带有明确记录的费用标签才能覆盖护甲证据。
            let entity = self
                .entities
                .get(&id)
                .filter(|entity| !entity.omitted_cost)?;
            strict_int(entity.tags.get("COST")?).filter(|&cost| cost >= 0)
        };
        let observed_cost = if opp_unrevealed && option_card.is_empty() {
            dredge.armor_gain
        } else if opp_unrevealed {
            match (reported_cost(option), dredge.armor_gain) {
                (Some(shown), Some(gain)) if shown != gain => None,
                (shown, gain) => shown.or(gain),
            }
        } else {
            reported_cost(entity_id).or_else(|| match (reported_cost(option), dredge.armor_gain) {
                (Some(shown), Some(gain)) if shown != gain => None,
                (shown, gain) => shown.or(gain),
            })
        };
        self.emit(PowerEvent::DeckEdge {
            entity_id,
            controller,
            card_id,
            edge: hm_contract::types::DeckPositionNamed::Top,
            observed_cost,
            dredged: true,
        });
    }
}
