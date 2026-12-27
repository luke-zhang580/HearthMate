//! 众神之父的恩赐（`TIME_042`）过量治疗量观测与结算费用绑定。

use super::{strict_int, BlockType, PlayFrame, PowerLogParser, RE_META_INFO};
use crate::card_id::GRACE_OF_THE_HIGHFATHER;
use crate::events::CostBoundDiscover;

const PRINTED_HEAL: i64 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HealEvidence {
    AwaitingPacket,
    AwaitingTarget,
    Observed,
    Ambiguous,
}

#[derive(Debug, Clone)]
pub(super) struct HighfatherHeal {
    caster_hero: i64,
    target: i64,
    target_controller: i64,
    health: i64,
    damage: i64,
    evidence: HealEvidence,
}

impl PowerLogParser {
    fn active_heal_target_owner(&self, target: i64) -> Option<i64> {
        let controller = self.controller_of(target);
        if controller <= 0 || self.tag_of(target, "ZONE") != Some("PLAY") {
            return None;
        }
        match self.tag_of(target, "CARDTYPE")? {
            "MINION" => Some(controller),
            "HERO"
                if self.tag_int(self.players.get(&controller)?.entity_id, "HERO_ENTITY")
                    == target =>
            {
                Some(controller)
            }
            _ => None,
        }
    }

    pub(super) fn highfather_heal_at_start(
        &self,
        line: &str,
        block_type: &BlockType,
        source: Option<i64>,
        controller: i64,
    ) -> Option<Box<HighfatherHeal>> {
        let source = source?;
        if *block_type != BlockType::Power
            || self.card_id_str(source) != GRACE_OF_THE_HIGHFATHER
            || self.is_bg()
            || self.synthesized_snapshot_active
            || self.in_game_reset()
        {
            return None;
        }
        let play = self.source_payment_play(source, controller)?;
        let target = Self::power_block_target(line, block_type).or(play.target_entity_id)?;
        let target_controller = self.active_heal_target_owner(target)?;
        let player = self.players.get(&controller)?.entity_id;
        let caster_hero = self.tag_int(player, "HERO_ENTITY");
        if self.active_heal_target_owner(caster_hero) != Some(controller)
            || self.healing_is_modified(controller, player, caster_hero, target)
        {
            return None;
        }
        let health = self.tag_of(target, "HEALTH").and_then(strict_int)?;
        let damage = self.tag_of(target, "DAMAGE").and_then(strict_int)?;
        (damage < health && (0..PRINTED_HEAL).contains(&damage)).then(|| {
            Box::new(HighfatherHeal {
                caster_hero,
                target,
                target_controller,
                health,
                damage,
                evidence: HealEvidence::AwaitingPacket,
            })
        })
    }

    fn current_highfather_heal(&mut self) -> Option<&mut HighfatherHeal> {
        self.play_stack
            .last_mut()?
            .card_opt_mut()?
            .highfather_heal
            .as_deref_mut()
    }

    pub(super) fn note_highfather_healing_metadata(&mut self, kind: &str, value: &str, count: i64) {
        let Some(heal) = self.current_highfather_heal() else {
            return;
        };
        heal.evidence = match (heal.evidence, kind) {
            (HealEvidence::AwaitingPacket, "HEALING" | "2")
                if count == 1 && strict_int(value) == Some(heal.damage) =>
            {
                HealEvidence::AwaitingTarget
            }
            (HealEvidence::AwaitingTarget, _) | (_, "HEALING" | "2") => HealEvidence::Ambiguous,
            (evidence, _) => evidence,
        };
    }

    pub(super) fn note_highfather_healing_target(&mut self, line: &str) -> bool {
        let Some(heal) = self
            .current_highfather_heal()
            .filter(|heal| heal.evidence == HealEvidence::AwaitingTarget)
        else {
            return false;
        };
        let target = RE_META_INFO
            .captures(line)
            .filter(|info| &info[1] == "0")
            .and_then(|info| Self::ref_entity_id(&info[2]));
        heal.evidence = if target == Some(heal.target) {
            HealEvidence::Observed
        } else {
            HealEvidence::Ambiguous
        };
        target.is_some()
    }

    pub(super) fn highfather_discover_at_birth(
        &self,
        hand: i64,
        effect: &PlayFrame,
        play: &PlayFrame,
    ) -> Option<CostBoundDiscover> {
        let source = effect.entity_id;
        let creator = self.tag_int(hand, "CREATOR");
        let displayed = self.tag_int(hand, "DISPLAYED_CREATOR");
        if self
            .play_stack
            .last()
            .is_none_or(|block| block.seq != effect.seq)
            || play.counted_play_countered
            || self.controller_of(source) != effect.actor_controller
            || (creator != source && displayed != source)
            || (creator > 0 && creator != source)
            || (displayed > 0 && displayed != source)
        {
            return None;
        }
        Some(CostBoundDiscover {
            cost: self.highfather_discover_cost(effect),
        })
    }

    fn highfather_discover_cost(&self, effect: &PlayFrame) -> Option<i64> {
        let heal = effect.card().highfather_heal.as_deref()?;
        let controller = effect.actor_controller;
        let player = self.players.get(&controller)?.entity_id;
        // 满血目标不会产生伤害值变化或正数治疗元数据包。
        let settled = heal.evidence == HealEvidence::Observed
            || (heal.damage == 0 && heal.evidence == HealEvidence::AwaitingPacket);
        if !settled
            || self.tag_int(player, "HERO_ENTITY") != heal.caster_hero
            || self.active_heal_target_owner(heal.caster_hero) != Some(controller)
            || self.active_heal_target_owner(heal.target) != Some(heal.target_controller)
            || self.tag_of(heal.target, "HEALTH").and_then(strict_int) != Some(heal.health)
            || self.tag_of(heal.target, "DAMAGE").and_then(strict_int) != Some(0)
            || self.healing_is_modified(controller, player, heal.caster_hero, heal.target)
        {
            return None;
        }
        Some(PRINTED_HEAL - heal.damage)
    }
}
