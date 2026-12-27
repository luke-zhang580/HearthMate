//! 从静态规则与对局事实生成我方协同高亮。

use indexmap::{IndexMap, IndexSet};

use crate::cards_db::CardData;
use crate::events::PlayTarget;
use crate::rules::highlights::{HighlightContext, HighlightRule, HighlightZone};
use hm_contract::types::{
    EffectKind, GraveKind, HighlightTargetVM, HighlightTargetZone, HighlightVM, MatchSide,
};

use super::model::EffectEntry;
use super::related::sort_gen_pool;
use super::Tracker;

/// 判断拼装供体组件的某一半段（`0` = 前半段，`1` = 后半段）是否实际拥有指定机制关键词。
/// 优先按 `assemble.json` 两半英文原文中的关键词归属判定，避免前半段法强/延系漏亮或后半段误亮。
fn assemble_half_owns_mechanic(
    comp: Option<&hm_contract::types::AssembleComponentVM>,
    half: usize,
    mechanic: &str,
) -> bool {
    let kw = match mechanic {
        "SPELLPOWER" => Some("spell damage"),
        "KINDRED" => Some("kindred"),
        "MAGNETIC" | "MODULAR" => Some("magnetic"),
        "SPELLBURST" => Some("spellburst"),
        "OVERHEAL" => Some("overheal"),
        "STARSHIP" | "STARSHIP_PIECE" => Some("starship"),
        "IMBUE" => Some("imbue"),
        "EXCAVATE" => Some("excavate"),
        "HERALD" => Some("herald"),
        "JADE_GOLEM" => Some("jade golem"),
        _ => None,
    };
    if let (Some(comp), Some(kw)) = (comp, kw) {
        let this_has = comp.en[half].to_ascii_lowercase().contains(kw);
        let other_has = comp.en[1 - half].to_ascii_lowercase().contains(kw);
        if this_has {
            return true;
        }
        if other_has {
            return false;
        }
    }
    half == 1
}

#[derive(Default)]
pub(super) struct DeckCostCandidates {
    pub cards: Vec<CardData>,
    pub targets: Vec<HighlightTargetVM>,
    pub unknown_count: Option<i64>,
}

/// 合并两份协同高亮视图（显式规则 ∪ 通用机制，或拼装随从双半卡合并）。
/// 同一目标在任一来源为主高亮时升级为主高亮，保留非空 `channel` 与 `spell_school`。
pub(super) fn merge_highlight_vms(
    base: Option<HighlightVM>,
    extra: Option<HighlightVM>,
) -> Option<HighlightVM> {
    match (base, extra) {
        (None, other) | (other, None) => other,
        (Some(mut a), Some(b)) => {
            let mut seen_cards: IndexSet<String> =
                a.cards.iter().map(|c| c.card_id.clone()).collect();
            for card in b.cards {
                if seen_cards.insert(card.card_id.clone()) {
                    a.cards.push(card);
                }
            }
            for t in b.targets {
                if let Some(existing) = a.targets.iter_mut().find(|e| {
                    e.card_id == t.card_id
                        && e.zone == t.zone
                        && e.hand_position == t.hand_position
                        && e.entity_id == t.entity_id
                        && e.side == t.side
                }) {
                    existing.secondary = existing.secondary && t.secondary;
                    if existing.channel.is_none() {
                        existing.channel = t.channel;
                    }
                    if existing.spell_school.is_none() {
                        existing.spell_school = t.spell_school;
                    }
                    existing.known_deck_only = existing.known_deck_only && t.known_deck_only;
                } else {
                    a.targets.push(t);
                }
            }
            a.excludes_source = a.excludes_source || b.excludes_source;
            a.scoped_only = a.scoped_only || b.scoped_only;
            Some(a)
        }
    }
}

impl Tracker {
    pub(super) fn healed_this_turn(&self, side: MatchSide) -> bool {
        self.cs.game.turn > 0
            && self.cs.last_healing_turn.get(&self.related_player_id(side))
                == Some(&self.cs.game.turn)
    }

    pub(super) fn awaiting_play(&self, side: MatchSide, entity: i64, id: &str) -> bool {
        let matches_face = |face: &str| {
            face == id
                || self
                    .assembled_highlight_card_ids(entity, face)
                    .is_some_and(|ids| ids.contains(&id))
        };
        let held = match side {
            MatchSide::Me => {
                !self.cs.pending_hand_exits.contains(&entity)
                    && self
                        .cs
                        .my_hand
                        .get(&entity)
                        .is_some_and(|face| matches_face(face))
            }
            MatchSide::Opp => self
                .cs
                .opp_hand
                .get(&entity)
                .and_then(|entry| self.projected_opp_hand_card_id(entry))
                .is_some_and(matches_face),
        };
        held || self
            .deck_known_with_beatrix(side)
            .get(&entity)
            .is_some_and(|entry| matches_face(&entry.card_id))
    }

    pub(super) fn medivh_cost_condition(
        &self,
        side: MatchSide,
        card_id: &str,
    ) -> Option<&'static str> {
        use crate::card_id::strip_set_prefix;

        let owner = self.related_player_id(side);
        match strip_set_prefix(card_id) {
            "TIME_890" => self
                .active_locations(owner)
                .any(|location| strip_set_prefix(&location.card_id) == "TIME_890t2")
                .then_some("cond.karazhanInPlay"),
            "TIME_890t" => (owner > 0
                && self.cs.minions_in_play.iter().any(|(&entity, minion)| {
                    minion.controller == owner
                        && strip_set_prefix(&minion.card_id) == "TIME_890"
                        && self.board_minion_is_dying_or_dormant(entity) == Some(false)
                }))
            .then_some(match side {
                MatchSide::Me => "cond.controlMedivh",
                MatchSide::Opp => "cond.medivhInPlay",
            }),
            "TIME_890t2" => self
                .weapon_slot(owner)
                .flatten()
                .is_some_and(|weapon| {
                    strip_set_prefix(&weapon.card_id) == "TIME_890t" && effect_still_in_play(weapon)
                })
                .then_some("cond.atieshEquipped"),
            _ => None,
        }
    }

    fn active_locations(&self, owner: i64) -> impl Iterator<Item = &EffectEntry> {
        self.cs.effects.values().filter(move |effect| {
            owner > 0
                && effect.controller == owner
                && effect.kind == EffectKind::Location
                && effect_still_in_play(effect)
        })
    }

    pub(super) fn erupting_volcano_bonus_ready(&self, entity: i64, side: MatchSide) -> bool {
        let owner = self.related_player_id(side);
        let turn = self.cs.game.turn;
        if turn <= 0
            || self.cs.current_player_at_turn != owner
            || self.turn_history.player_changed_before_turn
        {
            return false;
        }
        self.active_locations(owner)
            .find(|location| {
                location.entity_id == entity && location.card_id == crate::card_id::ERUPTING_VOLCANO
            })
            .is_some_and(|location| {
                location.fire_bonus_turn == Some((owner, turn))
                    || self.played_spell_school_this_turn("FIRE", side, true) == Some(true)
            })
    }

    fn active_partner_minion(&self, entity: i64, minion: &super::session::MinionInPlay) -> bool {
        self.board_minion_is_dying_or_dormant(entity) == Some(false)
            && !self
                .cs
                .board
                .get(&entity)
                .is_some_and(|state| state.flags.silenced)
            && (crate::card_id::strip_set_prefix(&minion.card_id) != crate::card_id::MYRMIDON
                || self.board_minion_targetable(
                    entity,
                    minion,
                    minion.controller,
                    Some(crate::rules::gen_pool::GenPoolTargeting::Spell),
                ) == Some(true))
    }

    fn arcane_dragon_ability_active(&self, side: MatchSide, source: Option<i64>) -> bool {
        let Some(source) = source else {
            return false;
        };
        let owner = self.related_player_id(side);
        owner > 0
            && self.cs.minions_in_play.get(&source).is_some_and(|minion| {
                minion.controller == owner && self.active_partner_minion(source, minion)
            })
            && self.cs.minions_in_play.iter().any(|(&entity, minion)| {
                entity != source
                    && minion.controller == owner
                    && self.board_minion_is_dying_or_dormant(entity) == Some(false)
                    && self
                        .cards
                        .get_by_alias(&minion.card_id)
                        .is_some_and(|card| card.has_race("DRAGON"))
            })
    }

    /// Only a currently offered, identified face can expose the targets of a particular branch.
    pub(super) fn spell_branch_highlight(&self, child: i64, card_id: &str) -> Option<HighlightVM> {
        let (parent, face) = self.cs.spell_target_branches.get(&child)?;
        if face.is_empty()
            || face != card_id
            || !self.cs.my_hand.contains_key(parent)
            || self.cs.pending_hand_exits.contains(parent)
        {
            return None;
        }
        let mut result = HighlightVM {
            scoped_only: true,
            ..Default::default()
        };
        for (&entity, minion) in &self.cs.minions_in_play {
            if minion.controller != self.cs.my_player_id
                || !self.active_partner_minion(entity, minion)
                || self.cs.spell_target_options.get(&(child, entity)) != Some(&true)
            {
                continue;
            }
            result.targets.push(HighlightTargetVM {
                card_id: minion.card_id.clone(),
                entity_id: Some(entity),
                zone: HighlightTargetZone::Board,
                secondary: card_id != "EDR_570B",
                ..Default::default()
            });
            if !result.cards.iter().any(|c| c.card_id == minion.card_id) {
                if let Some(card) = self.cards.get_by_alias(&minion.card_id) {
                    result.cards.push(card.to_lite());
                }
            }
        }
        Some(result)
    }

    /// 仅评估 `highlights.json` 显式逐卡规则（拼装随从的半段显式规则与合成后通用机制分离评估）。
    pub(super) fn highlight_explicit_related(
        &self,
        card_id: &str,
        side: MatchSide,
        source_entity: Option<i64>,
    ) -> Option<HighlightVM> {
        if crate::card_id::soot_spewer_had_no_battlecry(card_id, self.cs.meta.build_number) {
            return None;
        }
        let rule = self.rules.highlight_of(card_id)?;
        if let Some(handled) = self.highlight_special_context(card_id, rule, side, source_entity) {
            handled
        } else {
            self.highlight_general_context(card_id, rule, side, source_entity)
        }
    }

    /// 拼装随从通用机制高亮（对齐 Firestone `buildCardIdSelector` + `getAssembledCard`）：
    /// 按真实半段英文文案归属合成机制（如前半段 `SPELLPOWER`/`KINDRED`），并始终使用主体随从的印刷种族与类型。
    pub(super) fn generic_mechanic_highlight_for_assembled(
        &self,
        carrier_id: &str,
        entity: i64,
        side: MatchSide,
    ) -> Option<HighlightVM> {
        let carrier = self.cards.get_by_alias(carrier_id)?;
        let halves = self.detail_assembled_halves(entity)?;
        let table = self.rules.assemble()?;
        let offered = self
            .live_assemble_preview(entity)
            .is_none()
            .then(|| self.assemble_choice_half(entity))
            .flatten();
        let mut active_mechs: Vec<&str> = Vec::new();
        for (half, sentinel) in halves.into_iter().enumerate() {
            if offered.is_some_and(|n| usize::from(n) != half + 1) {
                continue;
            }
            let Some(src_id) = self.assemble_effect_card(sentinel, carrier_id) else {
                continue;
            };
            let Some(src_card) = self.cards.get_by_alias(src_id) else {
                continue;
            };
            let comp = table.components.get(src_id);
            for m in src_card.mechanics.as_deref().unwrap_or(&[]) {
                if assemble_half_owns_mechanic(comp, half, m) && !active_mechs.contains(&m.as_str())
                {
                    active_mechs.push(m.as_str());
                }
            }
        }
        let rule = self.generic_mechanic_highlight_rule_from_parts(
            carrier_id,
            carrier.card_type.as_deref(),
            carrier.races.as_deref(),
            carrier.spell_school.as_deref(),
            &active_mechs,
            true,
        )?;
        self.highlight_general_context(carrier_id, &rule, side, Some(entity))
    }

    /// 查询卡的我方高亮区块。任何可能影响成员资格的未知事实都不冒充确定结果。
    /// 显式逐卡规则与通用机制选择器（如法强/法术迸发/过量治疗/兆示/延系等）做并集合并，对齐 Firestone。
    #[must_use]
    pub fn highlight_related(
        &self,
        card_id: &str,
        side: MatchSide,
        source_entity: Option<i64>,
    ) -> Option<HighlightVM> {
        if crate::card_id::soot_spewer_had_no_battlecry(card_id, self.cs.meta.build_number) {
            return None;
        }
        let explicit_vm = self.highlight_explicit_related(card_id, side, source_entity);
        let generic_vm = self
            .generic_mechanic_highlight_rule(card_id)
            .and_then(|rule| self.highlight_general_context(card_id, &rule, side, source_entity));
        merge_highlight_vms(explicit_vm, generic_vm)
    }

    /// 通用机制协同高亮兜底（对齐 Firestone `cards-highlight-common.service.ts`）：
    /// 全部卡号集合取自 `highlights.json::mechanicSets` 与 `specialCounters.json`，生产 Rust 零硬编码卡号。
    fn generic_mechanic_highlight_rule(&self, card_id: &str) -> Option<HighlightRule> {
        let card = self.cards.get_by_alias(card_id)?;
        let mechs: Vec<&str> = card
            .mechanics
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .map(String::as_str)
            .collect();
        self.generic_mechanic_highlight_rule_from_parts(
            card_id,
            card.card_type.as_deref(),
            card.races.as_deref(),
            card.spell_school.as_deref(),
            &mechs,
            false,
        )
    }

    fn generic_mechanic_highlight_rule_from_parts(
        &self,
        card_id: &str,
        card_type: Option<&str>,
        races: Option<&[String]>,
        spell_school: Option<&str>,
        mechanics: &[&str],
        assembled_only_mechs: bool,
    ) -> Option<HighlightRule> {
        use crate::rules::gen_pool::GenPoolFilter;
        use crate::rules::highlights::HighlightZone;
        use crate::tracker::rules_api::CounterTable as CT;

        let has_mech = |name: &str| mechanics.contains(&name);
        let has_tag = |tag: &str| {
            !assembled_only_mechs
                && self
                    .cards
                    .highlight_tags(card_id)
                    .is_some_and(|tags| tags.iter().any(|x| x == tag))
        };
        let in_set = |name: &str| {
            !assembled_only_mechs && self.rules.highlight_mechanic_set_contains(name, card_id)
        };
        let in_counter =
            |table: CT| !assembled_only_mechs && self.rules.counter_table_contains(table, card_id);

        let mut filters: Vec<GenPoolFilter> = Vec::new();

        // 1. 磁力（MAGNETIC / MODULAR）→ 机械随从
        if has_mech("MAGNETIC") || has_mech("MODULAR") {
            filters.push(GenPoolFilter {
                card_type: Some("MINION".into()),
                race: Some("MECHANICAL".into()),
                ..GenPoolFilter::default()
            });
        }
        // 2. 法术伤害 → 伤害法术 + 法伤加成牌
        if has_mech("SPELLPOWER") {
            filters.push(GenPoolFilter {
                any: Some(vec![
                    GenPoolFilter {
                        card_type: Some("SPELL".into()),
                        mechanic: Some("DEAL_DAMAGE".into()),
                        ..GenPoolFilter::default()
                    },
                    GenPoolFilter {
                        mechanic: Some("SPELLPOWER_BONUS".into()),
                        ..GenPoolFilter::default()
                    },
                ]),
                ..GenPoolFilter::default()
            });
        }
        // 2b. 伤害法术 → 法术伤害随从（反向协同，对齐 Firestone buildCardIdSelector）
        if (has_mech("DEAL_DAMAGE") || has_tag("DEAL_DAMAGE")) && card_type == Some("SPELL") {
            filters.push(GenPoolFilter {
                mechanic: Some("SPELLPOWER".into()),
                ..GenPoolFilter::default()
            });
        }
        // 3. 法术迸发 → 法术
        if has_mech("SPELLBURST") {
            filters.push(GenPoolFilter {
                card_type: Some("SPELL".into()),
                ..GenPoolFilter::default()
            });
        }
        // 4. 过量治疗 → 治疗牌（排除自伤/非有效配合）
        if has_mech("OVERHEAL") {
            filters.push(GenPoolFilter {
                mechanic: Some("RESTORE_HEALTH".into()),
                exclude_mechanic: Some("OVERHEAL_SELF_EXCLUDE".into()),
                ..GenPoolFilter::default()
            });
        }
        // 5. 星舰 / 星舰组件
        if has_mech("STARSHIP")
            || has_mech("STARSHIP_PIECE")
            || in_counter(CT::StarshipCounterCards)
        {
            filters.push(GenPoolFilter {
                any: Some(vec![
                    GenPoolFilter {
                        mechanic: Some("STARSHIP_PIECE".into()),
                        ..GenPoolFilter::default()
                    },
                    GenPoolFilter {
                        mechanic: Some("STARSHIP_EXTENDED".into()),
                        ..GenPoolFilter::default()
                    },
                ]),
                ..GenPoolFilter::default()
            });
        }
        // 6. 灌注
        if has_mech("IMBUE") || has_tag("REF_IMBUE") || in_counter(CT::ImbueCounterCards) {
            filters.push(GenPoolFilter {
                exclude_mechanic: Some("IMBUE_EXCLUDE".into()),
                any: Some(vec![
                    GenPoolFilter {
                        mechanic: Some("IMBUE".into()),
                        ..GenPoolFilter::default()
                    },
                    GenPoolFilter {
                        mechanic: Some("REF_IMBUE".into()),
                        ..GenPoolFilter::default()
                    },
                ]),
                ..GenPoolFilter::default()
            });
        }
        // 7. 深渊诅咒
        if in_counter(CT::AbyssalCounterCards) {
            filters.push(GenPoolFilter {
                mechanic: Some("ABYSSAL_CURSE".into()),
                ..GenPoolFilter::default()
            });
        }
        // 8. 发掘
        if has_mech("EXCAVATE") || in_counter(CT::ExcavateCounterCards) {
            filters.push(GenPoolFilter {
                any: Some(vec![
                    GenPoolFilter {
                        mechanic: Some("EXCAVATE".into()),
                        ..GenPoolFilter::default()
                    },
                    GenPoolFilter {
                        mechanic: Some("EXCAVATE_HP".into()),
                        ..GenPoolFilter::default()
                    },
                ]),
                ..GenPoolFilter::default()
            });
        }
        // 9. 青玉魔像
        if has_mech("JADE_GOLEM") || in_counter(CT::JadeCounterCards) {
            filters.push(GenPoolFilter {
                mechanic: Some("JADE_GOLEM_SYNERGY".into()),
                ..GenPoolFilter::default()
            });
        }
        // 10. 乐段（RIFF）
        if in_set("RIFF") {
            filters.push(GenPoolFilter {
                mechanic: Some("RIFF".into()),
                ..GenPoolFilter::default()
            });
        }
        // 11. 兆示（HERALD）
        if has_mech("HERALD") || in_counter(CT::HeraldCounterCards) {
            filters.push(GenPoolFilter {
                any: Some(vec![
                    GenPoolFilter {
                        mechanic: Some("HERALD".into()),
                        ..GenPoolFilter::default()
                    },
                    GenPoolFilter {
                        mechanic: Some("HERALD_SYNERGY".into()),
                        ..GenPoolFilter::default()
                    },
                ]),
                ..GenPoolFilter::default()
            });
        }
        // 12. 延系（KINDRED）：法术按派系、随从按种族，且同派系法术反向高亮延系法术
        if has_mech("KINDRED") {
            if card_type == Some("SPELL") {
                if let Some(school) = spell_school.filter(|s| !s.is_empty()) {
                    filters.push(GenPoolFilter {
                        spell_school: Some(school.to_owned()),
                        ..GenPoolFilter::default()
                    });
                }
            } else if card_type == Some("MINION") {
                if let Some(races) = races.filter(|r| !r.is_empty()) {
                    if races.iter().any(|r| r == "ALL") {
                        filters.push(GenPoolFilter {
                            card_type: Some("MINION".into()),
                            has_race: Some(true),
                            ..GenPoolFilter::default()
                        });
                    } else {
                        filters.push(GenPoolFilter {
                            card_type: Some("MINION".into()),
                            races: Some(races.to_vec()),
                            ..GenPoolFilter::default()
                        });
                    }
                }
            }
        }
        // 13. 淤泥桶
        if in_set("BARREL_OF_SLUDGE") {
            filters.push(GenPoolFilter {
                mechanic: Some("BARREL_OF_SLUDGE".into()),
                ..GenPoolFilter::default()
            });
        }
        // 14. 虚空灵魂
        if in_counter(CT::VoidSoulCounterCards) {
            filters.push(GenPoolFilter {
                mechanic: Some("VOID_SOUL".into()),
                ..GenPoolFilter::default()
            });
        }
        // 15. 圣物
        if in_counter(CT::RelicCards) || in_counter(CT::RelicCounterCards) {
            filters.push(GenPoolFilter {
                mechanic: Some("RELIC".into()),
                ..GenPoolFilter::default()
            });
        }
        // 16. 星灵随从 → 星灵减费牌
        if card_type == Some("MINION") && has_tag("SYNERGY_PROTOSS") {
            filters.push(GenPoolFilter {
                mechanic: Some("PROTOSS_DISCOUNT".into()),
                ..GenPoolFilter::default()
            });
        }
        // 17. 药水 / 乘员
        if in_set("CONCOCTION_GENERATORS") {
            filters.push(GenPoolFilter {
                mechanic: Some("CONCOCTION_GENERATORS".into()),
                ..GenPoolFilter::default()
            });
        }
        if in_set("CONCOCTION_SYNERGY") {
            filters.push(GenPoolFilter {
                mechanic: Some("CONCOCTION_PAYOFF".into()),
                ..GenPoolFilter::default()
            });
        }
        if in_set("CREWMATE_SYNERGY") {
            filters.push(GenPoolFilter {
                mechanic: Some("CREWMATE_GENERATORS".into()),
                ..GenPoolFilter::default()
            });
        }
        // 18. 同派系法术反向高亮延系法术
        if card_type == Some("SPELL") {
            if let Some(school) = spell_school.filter(|s| !s.is_empty()) {
                if !has_mech("KINDRED") {
                    filters.push(GenPoolFilter {
                        mechanic: Some("KINDRED".into()),
                        spell_school: Some(school.to_owned()),
                        ..GenPoolFilter::default()
                    });
                }
            }
        }

        if filters.is_empty() {
            return None;
        }
        let filter = if filters.len() == 1 {
            filters.pop()?
        } else {
            GenPoolFilter {
                any: Some(filters),
                ..GenPoolFilter::default()
            }
        };
        Some(HighlightRule {
            zones: vec![HighlightZone::Hand, HighlightZone::Deck],
            reverse_hand: false,
            reverse_active_minion: false,
            context: None,
            filter: Some(filter),
            branches: None,
        })
    }

    fn highlight_special_context(
        &self,
        card_id: &str,
        rule: &HighlightRule,
        side: MatchSide,
        source_entity: Option<i64>,
    ) -> Option<Option<HighlightVM>> {
        if crate::card_id::strip_set_prefix(card_id) == "WC_803"
            && (self.healed_this_turn(side)
                || source_entity.is_some_and(|entity| !self.awaiting_play(side, entity, card_id)))
        {
            return Some(None);
        }
        if rule.context == Some(HighlightContext::Atiesh) {
            let equipped = self.weapon_slot(self.related_player_id(side)).flatten();
            if (side == MatchSide::Opp && source_entity.is_none())
                || source_entity.is_some_and(|entity| {
                    !self.awaiting_play(side, entity, card_id)
                        && !equipped.is_some_and(|w| w.entity_id == entity && w.card_id == card_id)
                })
            {
                return Some(None);
            }
            return Some(Some(self.zone_highlight(rule, side, source_entity)));
        }
        if rule.context == Some(HighlightContext::ArcaneDragons) {
            let owner = self.related_player_id(side);
            if (side == MatchSide::Opp && source_entity.is_none())
                || source_entity.is_some_and(|entity| {
                    !self.awaiting_play(side, entity, card_id)
                        && !self.cs.minions_in_play.get(&entity).is_some_and(|minion| {
                            minion.controller == owner
                                && minion.card_id == card_id
                                && self.active_partner_minion(entity, minion)
                        })
                })
            {
                return Some(None);
            }
            return Some(Some(self.zone_highlight(rule, side, source_entity)));
        }
        // Lead Singer also separates the seven schools, but does not track prior casts.
        if self.tracks_spell_schools(card_id) || card_id == "VAC_954" {
            let mut highlight = self.zone_highlight(rule, side, source_entity);
            let seen = source_entity.and_then(|id| self.cs.held_school_spells.get(&id));
            let ready = source_entity.is_some_and(|id| self.school_holder_ready(id, card_id));
            for target in &mut highlight.targets {
                let school = self
                    .cards
                    .get_by_alias(&target.card_id)
                    .and_then(|c| c.spell_school.as_ref());
                target.spell_school = school.cloned();
                target.secondary |= ready
                    || school.is_some_and(|school| {
                        seen.is_some_and(|seen| seen.iter().any(|(known, _)| known == school))
                    });
            }
            return Some(Some(highlight));
        }
        match rule.context {
            Some(HighlightContext::EntireHand) => {
                return Some(Some(self.entire_hand_highlight(side)));
            }
            Some(HighlightContext::SideboardCopies) => {
                return Some(Some(self.beatrix_highlight(side, source_entity)));
            }
            Some(HighlightContext::StartingDeck) => {
                return Some(Some(self.starting_deck_highlight(
                    rule,
                    side,
                    source_entity,
                )));
            }
            Some(HighlightContext::CurrentDeckCost) => {
                let candidates = self.deck_cost_candidates(rule, side);
                return Some(Some(HighlightVM {
                    cards: candidates.cards.iter().map(CardData::to_lite).collect(),
                    targets: candidates.targets,
                    scoped_only: true,
                    ..Default::default()
                }));
            }
            Some(HighlightContext::CopiedHand) => {
                return Some(Some(self.copied_hand_highlight(rule, side)));
            }
            Some(HighlightContext::ImpFormants) => {
                return Some(Some(self.imp_formants_highlight(rule, side, source_entity)));
            }
            Some(
                HighlightContext::OpposingDeck
                | HighlightContext::OpposingZones
                | HighlightContext::OpponentMinionsPlayedLastTurn,
            ) => {
                return Some(Some(self.zone_highlight(
                    rule,
                    super::related::other_side(side),
                    None,
                )));
            }
            Some(HighlightContext::FriendlyPartnersAndSpellTargets) => {
                return Some(Some(self.friendly_partners_and_spell_targets_highlight(
                    card_id,
                    rule,
                    side,
                    source_entity,
                )));
            }
            Some(
                HighlightContext::HealingPartners
                | HighlightContext::FriendlyHandPartners
                | HighlightContext::SpellsOnSelf
                | HighlightContext::MinionTargetSpells
                | HighlightContext::EnemyTargetSpells
                | HighlightContext::BeforePlay,
            ) => {
                if side == MatchSide::Opp && source_entity.is_none() {
                    return Some(None);
                }
                if source_entity.is_some_and(|entity| {
                    (matches!(
                        rule.context,
                        Some(HighlightContext::BeforePlay | HighlightContext::EnemyTargetSpells)
                    ) && !self.awaiting_play(side, entity, card_id))
                        || (rule.context == Some(HighlightContext::SpellsOnSelf)
                            && !self.cs.minions_in_play.contains_key(&entity)
                            && !self.awaiting_play(side, entity, card_id))
                        || (rule.reverse_active_minion
                            && self
                                .cs
                                .minions_in_play
                                .get(&entity)
                                .is_some_and(|minion| !self.active_partner_minion(entity, minion)))
                }) {
                    return Some(None);
                }
                let mut highlight = self.zone_highlight(rule, side, source_entity);
                highlight
                    .targets
                    .sort_by_key(|target| target.zone != HighlightTargetZone::Hand);
                return Some(Some(highlight));
            }
            Some(
                HighlightContext::FriendlyZones
                | HighlightContext::FriendlyBoardAbility
                | HighlightContext::FriendlyReborn
                | HighlightContext::FriendlyRush
                | HighlightContext::PlayedCopiesInDeck,
            ) => {
                return Some(Some(self.zone_highlight(rule, side, source_entity)));
            }
            Some(HighlightContext::BottomThree) => {
                return Some(Some(self.bottom_three_highlight(rule, side)));
            }
            _ => {}
        }
        None
    }

    fn entire_hand_highlight(&self, side: MatchSide) -> HighlightVM {
        let mut output = HighlightVM {
            scoped_only: true,
            ..Default::default()
        };
        let mut faces = IndexMap::new();
        let mut add = |entity, id: &str| {
            if self.cs.pending_hand_exits.contains(&entity) {
                return;
            }
            output.targets.push(HighlightTargetVM {
                card_id: id.to_owned(),
                zone: HighlightTargetZone::Hand,
                entity_id: Some(entity),
                side,
                ..Default::default()
            });
            if !id.is_empty() {
                if let Some(card) = self.cards.get_by_alias(id) {
                    faces.entry(id.to_owned()).or_insert_with(|| card.clone());
                }
            }
        };
        match side {
            MatchSide::Me => self
                .cs
                .my_hand
                .iter()
                .for_each(|(&entity, id)| add(entity, id)),
            MatchSide::Opp => self.cs.opp_hand.iter().for_each(|(&entity, hand)| {
                add(
                    entity,
                    self.projected_opp_hand_card_id(hand).unwrap_or_default(),
                );
            }),
        }
        output.cards = sort_gen_pool(faces.into_values().collect())
            .iter()
            .map(CardData::to_lite)
            .collect();
        output
    }

    fn imp_formants_highlight(
        &self,
        rule: &HighlightRule,
        side: MatchSide,
        source_entity: Option<i64>,
    ) -> HighlightVM {
        let opponent = super::related::other_side(side);
        let mut found = self.zone_highlight(rule, side, source_entity);
        let other = self.zone_highlight(rule, opponent, None);
        for face in other.cards {
            if !found
                .cards
                .iter()
                .any(|known| known.card_id == face.card_id)
            {
                found.cards.push(face);
            }
        }
        found.targets.extend(other.targets);
        for target in &mut found.targets {
            // The holder can play the minion. Drawing it instead summons
            // it for the other player. Existing minions gain no new buff.
            target.secondary = !matches!(
                (target.zone, target.side == side),
                (HighlightTargetZone::Hand, true) | (HighlightTargetZone::Deck, false)
            );
        }
        found
    }

    fn friendly_partners_and_spell_targets_highlight(
        &self,
        card_id: &str,
        rule: &HighlightRule,
        side: MatchSide,
        source_entity: Option<i64>,
    ) -> HighlightVM {
        let mut highlight = self.zone_highlight(rule, side, source_entity);
        let in_hand = source_entity.is_some_and(|id| {
            self.identified_hand_cards(side)
                .into_iter()
                .any(|(entity, face)| entity == id && face == card_id)
        });
        let caster = self.related_player_id(side);
        if in_hand && caster > 0 {
            for (&entity, minion) in &self.cs.minions_in_play {
                if minion.controller <= 0
                    || self.board_minion_is_dying_or_dormant(entity) != Some(false)
                    || self.board_minion_targetable(
                        entity,
                        minion,
                        caster,
                        Some(crate::rules::gen_pool::GenPoolTargeting::Spell),
                    ) != Some(true)
                {
                    continue;
                }
                if !highlight
                    .cards
                    .iter()
                    .any(|card| card.card_id == minion.card_id)
                {
                    if let Some(face) = self.cards.get_by_alias(&minion.card_id) {
                        highlight.cards.push(face.to_lite());
                    }
                }
                highlight.targets.push(HighlightTargetVM {
                    card_id: minion.card_id.clone(),
                    entity_id: Some(entity),
                    zone: HighlightTargetZone::Board,
                    side: if minion.controller == caster {
                        side
                    } else {
                        super::related::other_side(side)
                    },
                    ..Default::default()
                });
            }
            highlight.cards.sort_by(|a, b| {
                a.cost
                    .cmp(&b.cost)
                    .then_with(|| crate::collate::compare_card_name(&a.name, &b.name))
            });
        }
        highlight
    }

    fn highlight_general_context(
        &self,
        card_id: &str,
        rule: &HighlightRule,
        side: MatchSide,
        source_entity: Option<i64>,
    ) -> Option<HighlightVM> {
        let active_board_aura = rule.context == Some(HighlightContext::ActiveBoardAura);
        if side == MatchSide::Opp && !active_board_aura {
            return None;
        }
        let current_hand_cost = rule.context == Some(HighlightContext::CurrentHandCost);
        let temporary_cards = rule.context == Some(HighlightContext::TemporaryCards);
        let excludes_source =
            current_hand_cost || rule.context == Some(HighlightContext::ExcludeSourceEntity);
        let opponent_known = side == MatchSide::Opp
            || matches!(
                rule.context,
                Some(HighlightContext::OpponentKnown | HighlightContext::OpponentNoninitial)
            );
        let requires_origin = matches!(
            rule.context,
            Some(
                HighlightContext::OpponentNoninitial
                    | HighlightContext::Noninitial
                    | HighlightContext::NoninitialAboveOne
            )
        );
        let known_deck_only = opponent_known || requires_origin;
        let exact_hand = excludes_source || requires_origin;
        let target_side = if opponent_known {
            MatchSide::Opp
        } else {
            MatchSide::Me
        };
        let owner = self.related_player_id(target_side);
        let aura_observed =
            active_board_aura
                && source_entity.is_some_and(|entity| {
                    self.cs.minions_in_play.get(&entity).is_some_and(|minion| {
                        minion.card_id == card_id && minion.controller == owner
                    }) && self.cs.board.get(&entity).is_some_and(|state| {
                        state.flags.immune && !state.flags.silenced && !state.flags.dormant
                    })
                });
        let eligible = |entity: i64, id: &str| {
            (!requires_origin || self.proven_noninitial(entity, owner, id))
                && (rule.context != Some(HighlightContext::NoninitialAboveOne)
                    || self
                        .cs
                        .entity_cost
                        .get(&entity)
                        .is_some_and(|cost| *cost > 1))
        };
        let source_matches = |candidate: &str| {
            crate::card_id::strip_set_prefix(candidate) == crate::card_id::strip_set_prefix(card_id)
        };
        let my_class = (rule.context == Some(HighlightContext::OtherClass))
            .then(|| self.class_of_player(self.cs.my_player_id))
            .flatten();
        let schools = if rule.context == Some(HighlightContext::RemainingSpellSchools) {
            Some(self.remaining_spell_schools(self.cs.my_player_id, "BE_337")?)
        } else if rule.context == Some(HighlightContext::UncastSpellSchools) {
            Some(self.uncast_spell_schools(side)?)
        } else {
            None
        };
        // Only position-sensitive hand rules and live board auras require an
        // individual row. The other areas aggregate their cards by identity.
        type Candidate = (CardData, Option<i64>, Option<i64>);
        let mut candidates: Vec<(HighlightZone, Vec<Candidate>)> = Vec::new();
        if rule.scans(HighlightZone::Hand) && opponent_known {
            candidates.push((
                HighlightZone::Hand,
                self.cs
                    .opp_hand
                    .values()
                    .filter(|hand| !hand.opening_coin)
                    .filter_map(|hand| {
                        let id = self.projected_opp_hand_card_id(hand)?;
                        if !eligible(hand.entity_id, id) {
                            return None;
                        }
                        let mut card = self.cards.get_by_alias(id)?.clone();
                        card.id = id.to_owned();
                        Some((
                            card,
                            if exact_hand {
                                self.cs.entity_pos.get(&hand.entity_id).copied()
                            } else {
                                None
                            },
                            None,
                        ))
                    })
                    .collect(),
            ));
        } else if rule.scans(HighlightZone::Hand) {
            candidates.push((
                HighlightZone::Hand,
                self.cs
                    .my_hand
                    .iter()
                    .filter(|(entity, id)| {
                        !id.is_empty()
                            && !self.cs.pending_hand_exits.contains(*entity)
                            && eligible(**entity, id)
                            && (!excludes_source
                                || source_entity.map_or_else(
                                    || !source_matches(id),
                                    |source| **entity != source,
                                ))
                    })
                    .filter_map(|(entity, id)| {
                        let mut card = self.cards.get_by_alias(id)?.clone();
                        card.id.clone_from(id);
                        if current_hand_cost {
                            card.cost = *self.cs.entity_cost.get(entity)?;
                        }
                        Some((
                            card,
                            exact_hand
                                .then(|| self.cs.entity_pos.get(entity).copied())
                                .flatten(),
                            temporary_cards.then_some(*entity),
                        ))
                    })
                    .collect(),
            ));
        }
        let partial_deck = (rule.scans(HighlightZone::Deck) && !known_deck_only)
            .then(|| self.unbound_highlight_deck(MatchSide::Me))
            .flatten();
        let known_deck_only = known_deck_only || partial_deck.is_some();
        let known_deck = if opponent_known {
            &self.cs.history.deck_known.opp
        } else {
            partial_deck
                .as_deref()
                .unwrap_or(&self.cs.history.deck_known.mine)
        };
        let deck_side = if opponent_known {
            MatchSide::Opp
        } else {
            MatchSide::Me
        };
        let deck_hidden_exits = self.hidden_non_top_exits(deck_side);
        if rule.scans(HighlightZone::Deck) && known_deck_only {
            candidates.push((
                HighlightZone::Deck,
                known_deck
                    .iter()
                    .filter(|(entity, known)| {
                        (!requires_origin
                            || self.proven_noninitial(**entity, owner, &known.card_id))
                            && (rule.context != Some(HighlightContext::NoninitialAboveOne)
                                || self
                                    .deck_known_observed_cost(deck_side, known)
                                    .or_else(|| {
                                        (known.seen_at_hidden_exits == deck_hidden_exits)
                                            .then(|| {
                                                self.cs.entity_cost.get(*entity).copied().map(
                                                    |cost| {
                                                        self.observed_old_god_cost(
                                                            deck_side,
                                                            **entity,
                                                            &known.card_id,
                                                            cost,
                                                        )
                                                    },
                                                )
                                            })
                                            .flatten()
                                    })
                                    .is_some_and(|cost| cost > 1))
                            && (!excludes_source
                                || source_entity.map_or_else(
                                    || !source_matches(&known.card_id),
                                    |source| source != **entity,
                                ))
                    })
                    .filter_map(|(&entity, known)| {
                        let mut card = self.cards.get_by_alias(&known.card_id)?.clone();
                        card.id = known.card_id.clone();
                        Some((
                            card,
                            None,
                            (requires_origin || partial_deck.is_some()).then_some(entity),
                        ))
                    })
                    .collect(),
            ));
        } else if rule.scans(HighlightZone::Deck) {
            if let Some(cards) = self.related_deck_cards(MatchSide::Me) {
                candidates.push((
                    HighlightZone::Deck,
                    cards
                        .into_iter()
                        .filter(|card| {
                            !excludes_source || source_entity.is_some() || !source_matches(&card.id)
                        })
                        .map(|card| (card, None, None))
                        .collect(),
                ));
            }
        }
        if rule.scans(HighlightZone::Graveyard) && (!opponent_known || active_board_aura) {
            candidates.push((
                HighlightZone::Graveyard,
                self.related_grave(target_side)
                    .values()
                    .filter(|entry| entry.kind == GraveKind::Died)
                    .filter_map(|entry| {
                        let mut card = self.cards.get_by_alias(&entry.card_id)?.clone();
                        card.id.clone_from(&entry.card_id);
                        Some((card, None, None))
                    })
                    .collect(),
            ));
        }
        for zone in [HighlightZone::Play, HighlightZone::Other] {
            if rule.scans(zone) && (!opponent_known || active_board_aura) && owner > 0 {
                // 上游 board 归入 other；这里只覆盖已知的我方场上随从，不猜其他区域。
                candidates.push((
                    zone,
                    self.cs
                        .minions_in_play
                        .iter()
                        .filter(|(entity, m)| {
                            m.controller == owner
                                && (!active_board_aura
                                    || self.board_minion_is_dying_or_dormant(**entity)
                                        == Some(false))
                        })
                        .filter_map(|(&entity, m)| {
                            let mut card = self.cards.get_by_alias(&m.card_id)?.clone();
                            card.id.clone_from(&m.card_id);
                            Some((card, None, active_board_aura.then_some(entity)))
                        })
                        .collect(),
                ));
            }
        }
        let played_bases: Option<IndexSet<&str>> =
            (rule.context == Some(HighlightContext::PlayedCopies)).then(|| {
                self.related_played(side)
                    .keys()
                    .map(|id| crate::card_id::strip_set_prefix(id))
                    .collect()
            });
        let highest_deck_cost: Option<i64> = (rule.context
            == Some(HighlightContext::HighestCostInDeck))
        .then(|| {
            candidates
                .iter()
                .filter(|(z, _)| *z == HighlightZone::Deck)
                .flat_map(|(_, cards)| cards.iter())
                .filter(|(card, _, _)| {
                    self.highlight_in_zone(rule, HighlightZone::Deck, card, side)
                        .is_some()
                })
                .map(|(card, _, _)| card.cost)
                .max()
        })
        .flatten();
        type HighlightTargetKey = (String, HighlightTargetZone, Option<i64>, Option<i64>);
        let mut out = IndexMap::new();
        let mut targets: IndexMap<HighlightTargetKey, (bool, Option<u8>)> = IndexMap::new();
        for (zone, cards) in candidates {
            for (card, hand_position, entity_id) in cards {
                let printed_match = self.highlight_in_zone(rule, zone, &card, side);
                let matched = match rule.context {
                    Some(HighlightContext::OtherClass) => {
                        if my_class
                            .as_deref()
                            .is_some_and(|klass| is_foreign(&card, klass))
                        {
                            Some(false)
                        } else {
                            printed_match
                        }
                    }
                    Some(HighlightContext::RemainingSpellSchools) => printed_match.filter(|_| {
                        card.spell_school.as_deref().is_some_and(|school| {
                            school != "NONE"
                                && schools
                                    .as_ref()
                                    .is_some_and(|s| s.is_empty() || s.contains(&school))
                        })
                    }),
                    Some(HighlightContext::UncastSpellSchools) => printed_match.filter(|_| {
                        card.spell_school.as_deref().is_some_and(|school| {
                            school != "NONE"
                                && schools.as_ref().is_some_and(|s| s.contains(&school))
                        })
                    }),
                    Some(HighlightContext::PlayedCopies) => printed_match.filter(|_| {
                        played_bases.as_ref().is_some_and(|set| {
                            set.contains(crate::card_id::strip_set_prefix(&card.id))
                        })
                    }),
                    Some(HighlightContext::HighestCostInDeck) => printed_match
                        .map(|_| highest_deck_cost.is_none_or(|max_cost| card.cost < max_cost)),
                    Some(HighlightContext::TemporaryCards) => {
                        if entity_id.is_some_and(|entity| {
                            self.cs
                                .hand_temporary
                                .get(&entity)
                                .is_some_and(|state| state.active())
                        }) {
                            Some(false)
                        } else {
                            printed_match.map(|_| true)
                        }
                    }
                    _ => printed_match,
                };
                if let Some(secondary) = matched {
                    // The deck row shows printed cost for planning. Only an
                    // observed hand cost can qualify for the live effect.
                    let secondary = secondary
                        || (current_hand_cost && zone == HighlightZone::Deck)
                        || (active_board_aura && (zone != HighlightZone::Play || !aura_observed));
                    let channel = self.highlight_channel_in_zone(rule, zone, &card, side);
                    let actual_zone = match zone {
                        HighlightZone::Hand => HighlightTargetZone::Hand,
                        HighlightZone::Deck => HighlightTargetZone::Deck,
                        HighlightZone::Graveyard => HighlightTargetZone::Graveyard,
                        HighlightZone::Play | HighlightZone::Other => HighlightTargetZone::Board,
                    };
                    if !exact_hand || zone != HighlightZone::Hand || hand_position.is_some() {
                        let key = (card.id.clone(), actual_zone, hand_position, entity_id);
                        targets
                            .entry(key)
                            .and_modify(|(prev_sec, prev_ch)| {
                                *prev_sec = *prev_sec && secondary;
                                if prev_ch.is_none() {
                                    *prev_ch = channel;
                                }
                            })
                            .or_insert((secondary, channel));
                    }
                    out.entry(card.id.clone()).or_insert(card);
                }
            }
        }
        // 鹦鹉重复的已施放法术放在提示框第一张。同名牌只有独立符合牌库分支时才涂亮。
        let last_spell = (rule.context == Some(HighlightContext::LastFriendlyMinionSpell))
            .then(|| self.last_spell_on_friendly_minion())
            .flatten();
        if let Some(card) = &last_spell {
            out.shift_remove(&card.id);
        }
        if out.is_empty()
            && last_spell.is_none()
            && !excludes_source
            && !active_board_aura
            && !temporary_cards
        {
            return None;
        }
        Some(HighlightVM {
            excludes_source,
            scoped_only: active_board_aura || temporary_cards,
            cards: last_spell
                .iter()
                .chain(sort_gen_pool(out.into_values().collect()).iter())
                .map(CardData::to_lite)
                .collect(),
            targets: targets
                .into_iter()
                .map(
                    |((card_id, zone, hand_position, entity_id), (secondary, channel))| {
                        HighlightTargetVM {
                            spell_school: None,
                            channel,
                            card_id,
                            zone,
                            secondary,
                            hand_position,
                            entity_id,
                            side: target_side,
                            known_deck_only: zone == HighlightTargetZone::Deck && known_deck_only,
                        }
                    },
                )
                .collect(),
        })
    }

    fn last_spell_on_friendly_minion(&self) -> Option<CardData> {
        let owner = self.cs.my_player_id;
        if owner <= 0 {
            return None;
        }
        let mut last = None;
        for (play, target) in self.cs.play_timeline.records(true) {
            if play.side != MatchSide::Me {
                continue;
            }
            match target {
                Some(PlayTarget::Character {
                    controller,
                    minion: true,
                }) if controller == owner => {
                    last = self.cards.get_by_alias(&play.card_id).cloned();
                }
                None
                | Some(
                    PlayTarget::Unknown
                    | PlayTarget::Character {
                        controller: 0,
                        minion: true,
                    },
                ) => {
                    last = None;
                }
                _ => {}
            }
        }
        last
    }

    pub(super) fn identified_hand_cards(&self, side: MatchSide) -> Vec<(i64, &str)> {
        match side {
            MatchSide::Me => self
                .cs
                .my_hand
                .iter()
                .filter(|(entity, id)| {
                    !id.is_empty() && !self.cs.pending_hand_exits.contains(*entity)
                })
                .map(|(&entity, id)| (entity, id.as_str()))
                .collect(),
            MatchSide::Opp => self
                .cs
                .opp_hand
                .iter()
                .filter_map(|(&entity, entry)| {
                    Some((entity, self.projected_opp_hand_card_id(entry)?))
                })
                .collect(),
        }
    }

    pub(super) fn held_card_quickdraw(&self, side: MatchSide, entity: i64) -> Option<bool> {
        let (turn, opening) = match side {
            MatchSide::Me => {
                let entry = self.cs.history.my_hand_enter_turn.get(&entity)?;
                (entry.turn, entry.from_mulligan)
            }
            MatchSide::Opp => {
                let entry = self
                    .cs
                    .opp_hand
                    .get(&entity)
                    .filter(|h| self.projected_opp_hand_card_id(h).is_some())?;
                (
                    entry.turn,
                    entry.origin == hm_contract::types::OppHandOrigin::Start,
                )
            }
        };
        let now = self.cs.game.turn;
        let quickdraw = !opening && turn == now;
        // 断线重连可能在当前回合首次揭示一张早已在手的旧实体。
        if now <= 0 || turn > now || (quickdraw && self.cs.play_timeline.has_gap()) {
            return None;
        }
        Some(quickdraw)
    }

    /// Cards of the same name may have different costs. An aggregate deck row
    /// can represent them only when all remaining copies have the same result.
    pub(super) fn deck_cost_candidates(
        &self,
        rule: &HighlightRule,
        side: MatchSide,
    ) -> DeckCostCandidates {
        let known = self.deck_known_with_beatrix(side);
        let total = match side {
            MatchSide::Me => self
                .cs
                .counts
                .deck_known
                .mine
                .then_some(self.cs.counts.deck.mine),
            MatchSide::Opp => self
                .cs
                .counts
                .deck_known
                .opp
                .then_some(self.cs.counts.deck.opp),
        };
        if total.is_some_and(|n| n < known.len() as i64) {
            return DeckCostCandidates {
                unknown_count: total.filter(|&n| n > 0),
                ..Default::default()
            };
        }
        let modeled = match side {
            MatchSide::Me => self.my_related_deck_reliable(),
            MatchSide::Opp => self.opp_deck_model_reliable(),
        };
        let mut copies = IndexMap::<i64, Vec<_>>::new();
        let mut faces = IndexMap::new();
        for (&entity, entry) in known.iter() {
            if let Some(card) = self.cards.get_by_alias(&entry.card_id) {
                copies.entry(card.dbf_id).or_default().push((entity, entry));
                faces.insert(card.dbf_id, card.clone());
            }
        }
        let remaining = |card: &CardData| match side {
            MatchSide::Me => {
                self.deck.get(card.dbf_id).map_or(0, |e| e.remaining.max(0))
                    + self.cs.created.get(&card.id).copied().unwrap_or(0).max(0)
            }
            MatchSide::Opp => self
                .cs
                .history
                .opp_deck
                .get(card.dbf_id)
                .map_or(0, |e| e.remaining.max(0)),
        };
        let hidden_exits = self.hidden_non_top_exits(side);
        let identified = copies.values().map(|v| v.len() as i64).sum::<i64>();
        let guaranteed_identified: i64 = copies
            .values()
            .flat_map(|v| v.iter())
            .filter(|(_, entry)| entry.seen_at_hidden_exits == hidden_exits)
            .count() as i64;
        let modeled = modeled
            && identified == known.len() as i64
            && copies
                .iter()
                .all(|(dbf, entries)| remaining(&faces[dbf]) >= entries.len() as i64);
        if modeled {
            for card in self.related_deck_cards(side).into_iter().flatten() {
                faces.entry(card.dbf_id).or_insert(card);
            }
        }
        // R17.4-01：对手非完整卡组模型下，仅按公开保证仍在库的条目扣减未知张数，
        // 避免隐藏暗抽后保留的 `deck_known.opp` 占位把 `unknown_count` 低估。
        let mut unknown_count = if modeled {
            self.related_deck_unknown(side)
        } else {
            total.unwrap_or(0).saturating_sub(guaranteed_identified)
        };
        let mut cards = Vec::new();
        let mut targets = Vec::new();
        for (dbf, mut card) in faces {
            let physical = copies.get(&dbf).map(Vec::as_slice).unwrap_or_default();
            let face_cost = card.cost;
            // The bare Zilliax chassis and starship card cannot establish this
            // copy's cost. A deck tag takes precedence over module data.
            let variable_cost = self.rules.sideboard_kind(Some(&card.id), dbf)
                == Some(crate::rules::deck_model::SideboardKind::Attached);
            if variable_cost {
                card.cost =
                    (modeled && side == MatchSide::Me && !self.cs.created.contains_key(&card.id))
                        .then(|| self.attached_owner_cost(dbf))
                        .flatten()
                        .unwrap_or(-1);
            } else if card.has_mechanic("STARSHIP") {
                card.cost = -1;
            } else if card.cost >= 0 {
                // R17.7-03：牌库费用回退印刷费时与 `deck.rs:63-76` 对齐扣减全局古神减费。
                let reduction = self.old_god_cost_reduction(side, &card.id);
                if reduction > 0 {
                    card.cost = card.cost.saturating_sub(reduction).max(0);
                }
            }
            let printed = self.highlight_in_zone(rule, HighlightZone::Deck, &card, side);
            // For the summon pool a known minion with unresolved cost still
            // occupies a possible slot. Draw/reveal rules have a fallback branch.
            let unresolved = card.cost < 0
                && printed.is_none()
                && rule.filter.as_ref().and_then(|f| f.card_type.as_deref())
                    == card.card_type.as_deref()
                && card.card_type.is_some();
            let mut strengths = IndexSet::new();
            let mut qualifying_costs = IndexSet::new();
            let mut add = |id: &str, entity: Option<i64>, secondary| {
                targets.push(HighlightTargetVM {
                    card_id: id.to_owned(),
                    side,
                    zone: HighlightTargetZone::Deck,
                    known_deck_only: entity.is_some(),
                    entity_id: entity,
                    secondary,
                    ..Default::default()
                });
            };
            for &(entity, entry) in physical {
                let observed = self.deck_known_observed_cost(side, entry);
                let strength = if let Some(cost) = observed {
                    let mut effective = card.clone();
                    effective.cost = cost;
                    self.highlight_in_zone(rule, HighlightZone::Deck, &effective, side)
                } else {
                    if unresolved && (modeled || entry.seen_at_hidden_exits == hidden_exits) {
                        unknown_count += 1;
                    }
                    printed
                };
                strengths.insert(strength);
                if let Some(secondary) = strength {
                    add(&entry.card_id, Some(entity), secondary);
                    qualifying_costs.insert(observed.unwrap_or(card.cost));
                }
            }
            if modeled && remaining(&card) > physical.len() as i64 {
                if unresolved {
                    unknown_count += remaining(&card) - physical.len() as i64;
                }
                strengths.insert(printed);
                if printed.is_some() {
                    qualifying_costs.insert(card.cost);
                }
            }
            if modeled && strengths.len() == 1 {
                if let Some(&Some(secondary)) = strengths.first() {
                    add(&card.id, None, secondary);
                }
            }
            if !qualifying_costs.is_empty() {
                if qualifying_costs.len() == 1 && qualifying_costs[0] >= 0 {
                    card.cost = qualifying_costs[0];
                } else {
                    card.cost = face_cost;
                }
                cards.push(card);
            }
        }
        DeckCostCandidates {
            cards: sort_gen_pool(cards),
            targets,
            unknown_count: (unknown_count > 0).then_some(unknown_count),
        }
    }

    fn starting_deck_highlight(
        &self,
        rule: &HighlightRule,
        side: MatchSide,
        source_entity: Option<i64>,
    ) -> HighlightVM {
        let mine = side == MatchSide::Me;
        let owner = self.related_player_id(side);
        let (modeled, deck, known) = if mine {
            (
                self.my_related_deck_reliable(),
                &self.deck,
                &self.cs.history.deck_known.mine,
            )
        } else {
            (
                self.opp_deck_model_reliable(),
                &self.cs.history.opp_deck,
                &self.cs.history.deck_known.opp,
            )
        };
        let mut faces = IndexMap::new();
        let mut targets = Vec::new();
        let mut add = |card: &CardData, entity: Option<i64>| {
            if self
                .highlight_in_zone(rule, HighlightZone::Deck, card, side)
                .is_none()
            {
                return;
            }
            faces.entry(card.id.clone()).or_insert_with(|| card.clone());
            targets.push(HighlightTargetVM {
                card_id: card.id.clone(),
                side,
                entity_id: entity,
                zone: if entity.is_some() {
                    HighlightTargetZone::Deck
                } else {
                    HighlightTargetZone::StartingDeck
                },
                known_deck_only: entity.is_some(),
                ..Default::default()
            });
        };
        if modeled {
            for entry in deck
                .values()
                .filter(|entry| entry.initial > 0 && entry.remaining > 0)
            {
                if let Some(card) = self.cards.get_by_dbf(entry.dbf_id) {
                    add(card, None);
                }
            }
        }
        for (&entity, entry) in known {
            let copied = self
                .cs
                .history
                .hogger_copies
                .iter()
                .any(|(&(actor, source), copies)| {
                    owner == actor
                        && source_entity.is_none_or(|id| id == source)
                        && copies
                            .get(&entity)
                            .and_then(super::session::OpeningCopyFace::known)
                            == Some(entry.card_id.as_str())
                });
            if copied || self.public_original_deck_entity(entity, mine) {
                if let Some(card) = self.cards.get_by_alias(&entry.card_id) {
                    add(card, Some(entity));
                }
            }
        }
        HighlightVM {
            cards: sort_gen_pool(faces.into_values().collect())
                .iter()
                .map(CardData::to_lite)
                .collect(),
            targets,
            scoped_only: true,
            ..Default::default()
        }
    }

    fn zone_highlight(
        &self,
        rule: &HighlightRule,
        side: MatchSide,
        exclude: Option<i64>,
    ) -> HighlightVM {
        let mut faces = IndexMap::new();
        let mut targets = Vec::new();
        let played_deck = rule.context == Some(HighlightContext::PlayedCopiesInDeck);
        let played = played_deck.then(|| self.played_this_game(side)).flatten();
        let equipped_atiesh = rule.context == Some(HighlightContext::Atiesh)
            && exclude.is_some()
            && self
                .weapon_slot(self.related_player_id(side))
                .flatten()
                .is_some_and(|w| Some(w.entity_id) == exclude);
        let arcane_dragons = rule.context == Some(HighlightContext::ArcaneDragons);
        let arcane_effect_active =
            arcane_dragons && self.arcane_dragon_ability_active(side, exclude);
        let silenced = |entity: Option<i64>| {
            entity
                .and_then(|id| self.cs.board.get(&id))
                .is_some_and(|minion| minion.flags.silenced)
        };
        let mut add = |card: &CardData, id: &str, zone, target_zone, entity: Option<i64>| {
            if exclude.is_some() && entity == exclude {
                return;
            }
            if played_deck
                && !played
                    .as_ref()
                    .is_some_and(|ids| ids.contains(&crate::card_id::strip_set_prefix(id)))
            {
                return;
            }
            let secondary = if played_deck || rule.context == Some(HighlightContext::OpposingDeck) {
                false
            } else if let Some(secondary) =
                self.highlight_at_entity(rule, zone, card, entity, side, exclude)
            {
                secondary
                    || (matches!(
                        rule.context,
                        Some(
                            HighlightContext::HealingPartners
                                | HighlightContext::FriendlyHandPartners
                                | HighlightContext::SpellsOnSelf
                                | HighlightContext::MinionTargetSpells
                                | HighlightContext::EnemyTargetSpells
                                | HighlightContext::BeforePlay
                        )
                    ) && zone == HighlightZone::Deck
                        && rule.scans(HighlightZone::Hand))
                    || (rule.context == Some(HighlightContext::FriendlyBoardAbility)
                        && zone == HighlightZone::Play
                        && (silenced(entity) || silenced(exclude)))
            } else {
                return;
            };
            let secondary = if rule.context == Some(HighlightContext::Atiesh) {
                let Some(strength) = atiesh_partner(equipped_atiesh, id, target_zone, secondary)
                else {
                    return;
                };
                strength
            } else {
                secondary
            };
            let channel = self.highlight_channel_in_zone(rule, zone, card, side);
            targets.push(HighlightTargetVM {
                card_id: id.to_owned(),
                side,
                zone: target_zone,
                entity_id: entity,
                secondary: secondary
                    || (arcane_dragons && (!arcane_effect_active || zone == HighlightZone::Deck)),
                known_deck_only: target_zone == HighlightTargetZone::Deck && entity.is_some(),
                channel,
                ..Default::default()
            });
            faces.entry(id.to_owned()).or_insert_with(|| card.clone());
        };
        if rule.scans(HighlightZone::Deck) {
            if let Some(known) = self.unbound_highlight_deck(side) {
                for (&entity, entry) in known.iter() {
                    if let Some(card) = self.cards.get_by_alias(&entry.card_id) {
                        add(
                            card,
                            &entry.card_id,
                            HighlightZone::Deck,
                            HighlightTargetZone::Deck,
                            Some(entity),
                        );
                    }
                }
            } else {
                for card in self.opposing_deck_candidates(side).into_iter().flatten() {
                    add(
                        &card,
                        &card.id,
                        HighlightZone::Deck,
                        HighlightTargetZone::Deck,
                        None,
                    );
                }
            }
        }
        if rule.scans(HighlightZone::Hand) {
            for (entity, id) in self.identified_hand_cards(side) {
                if let Some(card) = self.cards.get_by_alias(id) {
                    add(
                        card,
                        id,
                        HighlightZone::Hand,
                        HighlightTargetZone::Hand,
                        Some(entity),
                    );
                }
            }
        }
        if rule.scans(HighlightZone::Other) {
            let owner = self.related_player_id(side);
            if let Some(&entity) = self.cs.hero_power_entity.get(&owner) {
                if let Some(id) = self.cs.hero_power_cards.get(&entity) {
                    if let Some(card) = self.cards.get_by_alias(id) {
                        add(
                            card,
                            id,
                            HighlightZone::Other,
                            HighlightTargetZone::Board,
                            Some(entity),
                        );
                    }
                }
            }
        }
        if rule.scans(HighlightZone::Graveyard) {
            for entry in self
                .related_grave(side)
                .values()
                .filter(|entry| entry.kind == GraveKind::Died)
            {
                if let Some(card) = self.cards.get_by_alias(&entry.card_id) {
                    add(
                        card,
                        &entry.card_id,
                        HighlightZone::Graveyard,
                        HighlightTargetZone::Graveyard,
                        None,
                    );
                }
            }
        }
        if rule.scans(HighlightZone::Play) {
            let owner = self.related_player_id(side);
            let played_last_turn =
                rule.context == Some(HighlightContext::OpponentMinionsPlayedLastTurn);
            let last_turn = self.last_completed_turn(side);
            if matches!(
                rule.context,
                Some(
                    HighlightContext::FriendlyZones
                        | HighlightContext::BeforePlay
                        | HighlightContext::HealingPartners
                )
            ) {
                if let Some(weapon) = self.weapon_slot(owner).flatten().filter(|weapon| {
                    rule.context != Some(HighlightContext::BeforePlay)
                        || effect_still_in_play(weapon)
                }) {
                    if let Some(card) = self.cards.get_by_alias(&weapon.card_id) {
                        add(
                            card,
                            &weapon.card_id,
                            HighlightZone::Play,
                            HighlightTargetZone::Board,
                            Some(weapon.entity_id),
                        );
                    }
                }
            }
            if matches!(
                rule.context,
                Some(HighlightContext::BeforePlay | HighlightContext::HealingPartners)
            ) {
                for location in self.active_locations(owner) {
                    if let Some(card) = self.cards.get_by_alias(&location.card_id) {
                        add(
                            card,
                            &location.card_id,
                            HighlightZone::Play,
                            HighlightTargetZone::Board,
                            Some(location.entity_id),
                        );
                    }
                }
            }
            for (&entity, minion) in &self.cs.minions_in_play {
                if owner > 0
                    && minion.controller == owner
                    && (!played_last_turn
                        || (minion.hand_play_turn.is_some() && minion.hand_play_turn == last_turn))
                    && self.board_minion_is_dying_or_dormant(entity) == Some(false)
                {
                    if let Some(card) = self.cards.get_by_alias(&minion.card_id) {
                        add(
                            card,
                            &minion.card_id,
                            HighlightZone::Play,
                            HighlightTargetZone::Board,
                            Some(entity),
                        );
                    }
                }
            }
        }
        HighlightVM {
            cards: sort_gen_pool(faces.into_values().collect())
                .iter()
                .map(CardData::to_lite)
                .collect(),
            targets,
            scoped_only: true,
            ..Default::default()
        }
    }

    fn copied_hand_highlight(&self, rule: &HighlightRule, side: MatchSide) -> HighlightVM {
        let actor = self.related_player_id(side);
        let mut sources = IndexMap::new();
        let mut targets = Vec::new();
        let mut consider = |id: &str, entity: Option<i64>, zone, copied| {
            let Some(card) = self.cards.get_by_alias(id) else {
                return;
            };
            let in_hand = zone == HighlightZone::Hand;
            let supplier = self.highlight_in_zone(rule, zone, card, side).is_some();
            if supplier {
                sources.entry(id.to_owned()).or_insert_with(|| card.clone());
            }
            if copied || supplier {
                targets.push(HighlightTargetVM {
                    card_id: id.to_owned(),
                    entity_id: entity,
                    side,
                    zone: if in_hand {
                        HighlightTargetZone::Hand
                    } else {
                        HighlightTargetZone::Deck
                    },
                    secondary: !copied,
                    known_deck_only: !in_hand && entity.is_some(),
                    ..Default::default()
                });
            }
        };
        for (entity, id) in self.identified_hand_cards(side) {
            consider(
                id,
                Some(entity),
                HighlightZone::Hand,
                self.confirmed_opponent_copy(entity, actor, id),
            );
        }
        let known = match side {
            MatchSide::Me => &self.cs.history.deck_known.mine,
            MatchSide::Opp => &self.cs.history.deck_known.opp,
        };
        for (&entity, entry) in known {
            consider(&entry.card_id, Some(entity), HighlightZone::Deck, false);
        }
        if let Some(deck) = self.related_deck_cards(side) {
            for card in deck {
                consider(&card.id, None, HighlightZone::Deck, false);
            }
        }
        HighlightVM {
            scoped_only: true,
            targets,
            cards: sort_gen_pool(sources.into_values().collect())
                .iter()
                .map(CardData::to_lite)
                .collect(),
            ..Default::default()
        }
    }

    /// Known copies in the owner's bottom three. A reliable deck of at most
    /// three also proves membership for any remaining identified card.
    fn bottom_three_highlight(&self, rule: &HighlightRule, side: MatchSide) -> HighlightVM {
        let (known, ends, count) = match side {
            MatchSide::Me => (
                &self.cs.history.deck_known.mine,
                &self.cs.history.deck_ends.mine,
                self.cs
                    .counts
                    .deck_known
                    .mine
                    .then_some(self.cs.counts.deck.mine),
            ),
            MatchSide::Opp => (
                &self.cs.history.deck_known.opp,
                &self.cs.history.deck_ends.opp,
                self.cs
                    .counts
                    .deck_known
                    .opp
                    .then_some(self.cs.counts.deck.opp),
            ),
        };
        let whole_deck = ends.whole_bottom_three(count, known.len());
        let mut cards = IndexMap::new();
        let mut targets = Vec::new();
        let mut add = |id: &str, card: &CardData, entity: Option<i64>| {
            if self
                .highlight_in_zone(rule, HighlightZone::Deck, card, side)
                .is_some()
            {
                cards.entry(id.to_owned()).or_insert_with(|| card.clone());
                targets.push(HighlightTargetVM {
                    card_id: id.to_owned(),
                    entity_id: entity,
                    known_deck_only: entity.is_some(),
                    side,
                    zone: HighlightTargetZone::Deck,
                    ..Default::default()
                });
            }
        };
        for (&id, entry) in known {
            if whole_deck || ends.within_bottom_three(id) {
                if let Some(card) = self.cards.get_by_alias(&entry.card_id) {
                    add(&entry.card_id, card, Some(id));
                }
            }
        }
        if whole_deck && side == MatchSide::Me && self.my_related_deck_reliable() {
            let modeled = self.deck.values().map(|e| e.remaining.max(0)).sum::<i64>()
                + self.cs.created.values().map(|n| (*n).max(0)).sum::<i64>();
            if let Some(deck) = (count == Some(modeled))
                .then(|| self.related_deck_cards(side))
                .flatten()
            {
                for card in deck {
                    add(&card.id, &card, None);
                }
            }
        }
        HighlightVM {
            scoped_only: true,
            targets,
            cards: sort_gen_pool(cards.into_values().collect())
                .iter()
                .map(CardData::to_lite)
                .collect(),
            ..Default::default()
        }
    }

    /// A known deck row can point back to an effect only while that exact copy
    /// remains in the effect's bottom-three window.
    pub(super) fn add_reverse_bottom_highlights(
        &self,
        hovered_id: &str,
        entity: i64,
        side: MatchSide,
        output: &mut Option<HighlightVM>,
    ) {
        let (known, ends, count) = match side {
            MatchSide::Me => (
                &self.cs.history.deck_known.mine,
                &self.cs.history.deck_ends.mine,
                self.cs
                    .counts
                    .deck_known
                    .mine
                    .then_some(self.cs.counts.deck.mine),
            ),
            MatchSide::Opp => (
                &self.cs.history.deck_known.opp,
                &self.cs.history.deck_ends.opp,
                self.cs
                    .counts
                    .deck_known
                    .opp
                    .then_some(self.cs.counts.deck.opp),
            ),
        };
        if known.get(&entity).is_none_or(|c| c.card_id != hovered_id)
            || !(ends.within_bottom_three(entity) || ends.whole_bottom_three(count, known.len()))
        {
            return;
        }
        let Some(hovered) = self.cards.get_by_alias(hovered_id) else {
            return;
        };
        let mut add = |id: &str, zone: HighlightTargetZone, partner: Option<i64>| {
            let Some(rule) = self.rules.highlight_of(id) else {
                return;
            };
            if rule.context != Some(HighlightContext::BottomThree)
                || self
                    .highlight_in_zone(rule, HighlightZone::Deck, hovered, side)
                    .is_none()
            {
                return;
            }
            let target = HighlightTargetVM {
                card_id: id.to_owned(),
                side,
                zone,
                entity_id: partner,
                known_deck_only: zone == HighlightTargetZone::Deck && partner.is_some(),
                ..Default::default()
            };
            let highlight = output.get_or_insert_with(|| HighlightVM {
                scoped_only: true,
                ..Default::default()
            });
            if !highlight
                .targets
                .iter()
                .any(|t| same_highlight_target(t, &target))
            {
                highlight.targets.push(target);
            }
            if !highlight.cards.iter().any(|c| c.card_id == id) {
                if let Some(card) = self.cards.get_by_alias(id) {
                    highlight.cards.push(card.to_lite());
                }
            }
        };
        for (&partner, entry) in known {
            add(&entry.card_id, HighlightTargetZone::Deck, Some(partner));
        }
        match side {
            MatchSide::Me => {
                for (&partner, id) in &self.cs.my_hand {
                    if !self.cs.pending_hand_exits.contains(&partner) {
                        add(id, HighlightTargetZone::Hand, Some(partner));
                    }
                }
                if self.my_related_deck_reliable() {
                    for entry in self.deck.entries().values().filter(|e| e.remaining > 0) {
                        if let Some(card) = self.cards.get_by_dbf(entry.dbf_id) {
                            add(&card.id, HighlightTargetZone::Deck, None);
                        }
                    }
                    for (id, &n) in &self.cs.created {
                        if n > 0 {
                            add(id, HighlightTargetZone::Deck, None);
                        }
                    }
                }
            }
            MatchSide::Opp => {
                for (&partner, entry) in &self.cs.opp_hand {
                    if let Some(id) = self.projected_opp_hand_card_id(entry) {
                        add(id, HighlightTargetZone::Hand, Some(partner));
                    }
                }
            }
        }
    }

    /// Invert only reviewed hand predicates, against the cards actually held or left in deck.
    pub(super) fn add_reverse_hand_highlights(
        &self,
        hovered_id: &str,
        entity: i64,
        output: &mut Option<HighlightVM>,
    ) {
        if self
            .cs
            .my_hand
            .get(&entity)
            .is_none_or(|id| id != hovered_id)
            || self.cs.pending_hand_exits.contains(&entity)
        {
            return;
        }
        let Some(printed) = self.cards.get_by_alias(hovered_id) else {
            return;
        };
        // The Coin's static parents include cards that give the opponent a Coin.
        // For a Coin already in our hand, mark only its current partners.
        if crate::card_id::is_the_coin(hovered_id) {
            output.get_or_insert_with(HighlightVM::default).scoped_only = true;
        }
        let effective = std::cell::OnceCell::new();
        let mut add = |id: &str,
                       partner: Option<i64>,
                       zone: HighlightTargetZone,
                       active_location: bool| {
            let suppliers: Vec<&str> = partner
                .and_then(|entity| self.assembled_highlight_card_ids(entity, id))
                .unwrap_or_else(|| vec![id]);
            for supplier in suppliers {
                if crate::card_id::soot_spewer_had_no_battlecry(supplier, self.cs.meta.build_number)
                {
                    continue;
                }
                if supplier == crate::card_id::ERUPTING_VOLCANO
                    && printed.spell_school.as_deref() != Some("FIRE")
                {
                    continue;
                }
                let Some(rule) = self.rules.highlight_of(supplier).filter(|r| r.reverse_hand)
                else {
                    continue;
                };
                let atiesh = rule.context == Some(HighlightContext::Atiesh);
                let arcane_dragons = rule.context == Some(HighlightContext::ArcaneDragons);
                let cleric = crate::card_id::strip_set_prefix(supplier) == "WC_803";
                let board_allowed = rule.reverse_active_minion
                    || atiesh
                    || (active_location && rule.context != Some(HighlightContext::BeforePlay));
                if (zone == HighlightTargetZone::Board && (!board_allowed || cleric))
                    || (cleric && self.healed_this_turn(MatchSide::Me))
                {
                    continue;
                }
                let card = if rule.context == Some(HighlightContext::CurrentHandCost) {
                    let Some(&cost) = self.cs.entity_cost.get(&entity) else {
                        continue;
                    };
                    effective.get_or_init(|| {
                        let mut card = printed.clone();
                        card.cost = cost;
                        card
                    })
                } else {
                    printed
                };
                let secondary = if rule.context == Some(HighlightContext::CopiedHand)
                    && self.confirmed_opponent_copy(entity, self.cs.my_player_id, hovered_id)
                {
                    false
                } else if let Some(secondary) = self.highlight_at_entity(
                    rule,
                    HighlightZone::Hand,
                    card,
                    Some(entity),
                    MatchSide::Me,
                    partner,
                ) {
                    secondary || rule.context == Some(HighlightContext::CopiedHand)
                } else {
                    continue;
                };
                let secondary = if atiesh {
                    let Some(strength) = atiesh_partner(
                        zone == HighlightTargetZone::Board,
                        hovered_id,
                        HighlightTargetZone::Hand,
                        secondary,
                    ) else {
                        continue;
                    };
                    strength
                } else {
                    secondary
                };
                let school_partner = self.tracks_spell_schools(supplier) || supplier == "VAC_954";
                let already_recorded = school_partner
                    && partner.is_some_and(|entity| {
                        self.school_holder_ready(entity, supplier)
                            || self.cs.held_school_spells.get(&entity).is_some_and(|seen| {
                                seen.iter()
                                    .any(|(school, _)| Some(school) == card.spell_school.as_ref())
                            })
                    });
                let target = HighlightTargetVM {
                    card_id: id.to_owned(),
                    entity_id: partner,
                    zone,
                    secondary: secondary
                        || zone == HighlightTargetZone::Deck
                        || already_recorded
                        || (arcane_dragons
                            && !self.arcane_dragon_ability_active(MatchSide::Me, partner)),
                    known_deck_only: zone == HighlightTargetZone::Deck && partner.is_some(),
                    spell_school: if school_partner {
                        card.spell_school.clone()
                    } else {
                        None
                    },
                    ..Default::default()
                };
                let highlight = output.get_or_insert_with(Default::default);
                if !highlight
                    .targets
                    .iter()
                    .any(|t| same_highlight_target(t, &target))
                {
                    highlight.targets.push(target);
                }
                if !highlight.cards.iter().any(|c| c.card_id == id) {
                    if let Some(card) = self.cards.get_by_alias(id) {
                        highlight.cards.push(card.to_lite());
                    }
                }
            }
        };
        for (&partner, id) in &self.cs.my_hand {
            if partner != entity && !self.cs.pending_hand_exits.contains(&partner) {
                add(id, Some(partner), HighlightTargetZone::Hand, false);
            }
        }
        for (&partner, minion) in &self.cs.minions_in_play {
            if self.cs.my_player_id > 0
                && minion.controller == self.cs.my_player_id
                && self.active_partner_minion(partner, minion)
            {
                add(
                    &minion.card_id,
                    Some(partner),
                    HighlightTargetZone::Board,
                    false,
                );
            }
        }
        for effect in self.cs.effects.values() {
            if self.cs.my_player_id > 0
                && effect.controller == self.cs.my_player_id
                && effect.kind == hm_contract::types::EffectKind::Location
            {
                add(
                    &effect.card_id,
                    Some(effect.entity_id),
                    HighlightTargetZone::Board,
                    true,
                );
            }
        }
        if let Some(weapon) = self
            .weapon_slot(self.cs.my_player_id)
            .flatten()
            .filter(|w| crate::card_id::strip_set_prefix(&w.card_id) == "TIME_890t")
        {
            add(
                &weapon.card_id,
                Some(weapon.entity_id),
                HighlightTargetZone::Board,
                false,
            );
        }
        if let Some(known) = self.unbound_highlight_deck(MatchSide::Me) {
            for (&entity, entry) in known.iter() {
                add(
                    &entry.card_id,
                    Some(entity),
                    HighlightTargetZone::Deck,
                    false,
                );
            }
        } else if self.my_related_deck_reliable() {
            for entry in self.deck.entries().values().filter(|e| e.remaining > 0) {
                if let Some(card) = self.cards.get_by_dbf(entry.dbf_id) {
                    add(&card.id, None, HighlightTargetZone::Deck, false);
                }
            }
            for (id, &remaining) in &self.cs.created {
                if remaining > 0 && id != "?" {
                    add(id, None, HighlightTargetZone::Deck, false);
                }
            }
        }
    }

    fn highlight_at_entity(
        &self,
        rule: &HighlightRule,
        zone: HighlightZone,
        card: &CardData,
        entity: Option<i64>,
        side: MatchSide,
        supplier: Option<i64>,
    ) -> Option<bool> {
        if rule.context == Some(HighlightContext::SpellsOnSelf) {
            if card.card_type.as_deref() != Some("SPELL") {
                return None;
            }
            if let (Some(parent), Some(target)) = (entity, supplier) {
                if self.cs.minions_in_play.contains_key(&target)
                    && self
                        .cs
                        .spell_target_branches
                        .values()
                        .any(|(spell, _)| *spell == parent)
                {
                    return self
                        .cs
                        .spell_target_branches
                        .iter()
                        .any(|(&child, (spell, _))| {
                            *spell == parent
                                && self.cs.spell_target_options.get(&(child, target)) == Some(&true)
                        })
                        .then_some(true);
                }
            }
            let printed = self.highlight_in_zone(rule, zone, card, side);
            let decision = entity
                .zip(supplier)
                .and_then(|pair| self.cs.spell_target_options.get(&pair))
                .copied();
            if decision == Some(false) {
                return None;
            }
            let id = crate::card_id::strip_set_prefix(&card.id);
            let board = supplier.and_then(|id| self.cs.board.get(&id));
            if matches!(id, "EX1_622" | "CS2_234") {
                // Death and Pain can legally target some copies. Destruction still
                // makes these conditional partners, even if the target is legal.
                if decision != Some(true)
                    && board.and_then(|b| b.atk).is_some_and(|atk| {
                        if id == "EX1_622" {
                            atk < 5
                        } else {
                            atk > 3
                        }
                    })
                {
                    return None;
                }
                return Some(true);
            }
            if matches!(id, "CS2_008" | "CS2_024" | "CS2_029") {
                return Some(true);
            }
            // A published legal target extends the printed list. It establishes
            // target legality, but cannot promise that this minion survives resolution.
            return printed.or_else(|| (decision == Some(true)).then_some(true));
        }
        if rule.context == Some(HighlightContext::EnemyTargetSpells) {
            if let Some(required) = crate::rules::highlights::enemy_target_quickdraw(&card.id) {
                if self.held_card_quickdraw(side, entity?)? != required {
                    return None;
                }
            } else if !self.rules.is_enemy_target_spell(card) {
                return None;
            }
        }
        if matches!(
            rule.context,
            Some(HighlightContext::MinionTargetSpells | HighlightContext::EnemyTargetSpells)
        ) && crate::card_id::strip_set_prefix(&card.id) == "CATA_557"
        {
            let played = match side {
                MatchSide::Me => &self.cs.played.mine,
                MatchSide::Opp => &self.cs.played.opp,
            };
            if self.cs.play_timeline.has_gap()
                || played.iter().any(|(id, count)| {
                    *count > 0 && crate::card_id::strip_set_prefix(id) == "CATA_557"
                })
            {
                return None;
            }
        }
        if rule.context == Some(HighlightContext::HealingPartners) {
            if self
                .cs
                .healing_deals_damage
                .contains(&self.related_player_id(side))
            {
                return None;
            }
            if zone == HighlightZone::Play && card.card_type.as_deref() == Some("LOCATION") {
                let location = self.cs.effects.get(&entity?)?;
                return self
                    .highlight_in_zone(rule, zone, card, side)
                    .map(|secondary| secondary || location.cooldown != Some(0));
            }
            let tags = entity.and_then(|id| self.cs.entity_keywords.get(&id));
            let silenced = tags.and_then(|t| t.get("SILENCED")) == Some(&true);
            let lifesteal = tags
                .and_then(|t| t.get("LIFESTEAL"))
                .copied()
                .unwrap_or_else(|| !silenced && card.has_mechanic("LIFESTEAL"));
            if lifesteal {
                let needs_play_and_damage =
                    zone == HighlightZone::Hand && card.card_type.as_deref() != Some("SPELL");
                // A healing Battlecry on the same card can trigger the partner on play.
                return Some(
                    needs_play_and_damage
                        && self.highlight_in_zone(rule, zone, card, side) != Some(false),
                );
            }
            if silenced && zone == HighlightZone::Play {
                return None;
            }
        }
        if rule.context == Some(HighlightContext::FriendlyRush) {
            if card.card_type.as_deref() != Some("MINION") {
                return None;
            }
            let tags = entity.and_then(|id| self.cs.entity_keywords.get(&id));
            let keyword = |tag: &str| {
                tags.and_then(|values| values.get(tag).copied())
                    .unwrap_or_else(|| {
                        !tags.is_some_and(|values| values.get("SILENCED") == Some(&true))
                            && card.has_mechanic(tag)
                    })
            };
            return keyword("RUSH").then(|| keyword("CHARGE"));
        }
        if rule.context == Some(HighlightContext::FriendlyReborn)
            && card.card_type.as_deref() == Some("MINION")
        {
            let keywords = entity.and_then(|id| self.cs.entity_keywords.get(&id));
            let reborn = keywords.and_then(|tags| tags.get("REBORN")).copied();
            if reborn == Some(true) {
                return Some(false);
            }
            let silenced = keywords.is_some_and(|tags| tags.get("SILENCED") == Some(&true));
            if zone == HighlightZone::Play || reborn == Some(false) || silenced {
                return self.highlight_in_zone(rule, zone, card, side).map(|_| true);
            }
        }
        self.highlight_in_zone(rule, zone, card, side)
    }

    fn highlight_in_zone(
        &self,
        rule: &HighlightRule,
        zone: HighlightZone,
        card: &CardData,
        side: MatchSide,
    ) -> Option<bool> {
        if rule.context == Some(HighlightContext::EntireHand) {
            return (zone == HighlightZone::Hand).then_some(false);
        }
        let mut secondary_match = false;
        for (filter, secondary) in rule.filters_in(zone) {
            if rule.context == Some(HighlightContext::CurrentDeckCost)
                && card.cost < 0
                && (filter.min_cost.is_some() || filter.max_cost.is_some())
            {
                continue;
            }
            if self
                .rules
                .highlight_filter_matches(&*self.cards, card, filter)
                == Some(true)
            {
                if filter.mechanic.as_deref() == Some("DRAWS_OUTCAST_CARD")
                    && !self
                        .opposing_deck_candidates(side)
                        .is_some_and(|deck| deck.iter().any(|c| c.has_mechanic("OUTCAST")))
                {
                    continue;
                }
                if !secondary {
                    return Some(false);
                }
                secondary_match = true;
            }
        }
        secondary_match.then_some(true)
    }

    fn highlight_channel_in_zone(
        &self,
        rule: &HighlightRule,
        zone: HighlightZone,
        card: &CardData,
        side: MatchSide,
    ) -> Option<u8> {
        let mut fallback = None;
        for (filter, secondary, branch_ch) in rule.filters_in_channeled(zone) {
            if rule.context == Some(HighlightContext::CurrentDeckCost)
                && card.cost < 0
                && (filter.min_cost.is_some() || filter.max_cost.is_some())
            {
                continue;
            }
            if self
                .rules
                .highlight_filter_matches(&*self.cards, card, filter)
                != Some(true)
            {
                continue;
            }
            if filter.mechanic.as_deref() == Some("DRAWS_OUTCAST_CARD")
                && !self
                    .opposing_deck_candidates(side)
                    .is_some_and(|deck| deck.iter().any(|c| c.has_mechanic("OUTCAST")))
            {
                continue;
            }
            let ch = branch_ch.or_else(|| self.subfilter_channel(card, filter));
            if !secondary {
                return ch;
            }
            fallback = fallback.or(ch);
        }
        fallback
    }

    fn subfilter_channel(
        &self,
        card: &CardData,
        filter: &crate::cards_db::pool_filter::GenPoolFilter,
    ) -> Option<u8> {
        if let Some(races) = filter.races.as_ref().filter(|r| r.len() > 1) {
            if let Some(idx) = races.iter().position(|r| card.has_race(r)) {
                return Some(((idx % 5) + 1) as u8);
            }
        }
        if let Some(mechanics) = filter.mechanics.as_ref().filter(|m| m.len() > 1) {
            if let Some(card_mechs) = card.mechanics.as_deref() {
                if let Some(idx) = mechanics.iter().position(|m| card_mechs.contains(m)) {
                    return Some(((idx % 5) + 1) as u8);
                }
            }
        }
        if let Some(types) = filter.types.as_ref().filter(|t| t.len() > 1) {
            if let Some(ct) = card.card_type.as_deref() {
                if let Some(idx) = types.iter().position(|t| t.eq_ignore_ascii_case(ct)) {
                    return Some(((idx % 5) + 1) as u8);
                }
            }
        }
        None
    }
}

pub(crate) fn same_highlight_target(a: &HighlightTargetVM, b: &HighlightTargetVM) -> bool {
    a.card_id == b.card_id
        && a.side == b.side
        && a.zone == b.zone
        && a.secondary == b.secondary
        && a.hand_position == b.hand_position
        && a.entity_id == b.entity_id
        && a.known_deck_only == b.known_deck_only
        && a.spell_school == b.spell_school
}

fn effect_still_in_play(effect: &EffectEntry) -> bool {
    effect
        .durability
        .zip(effect.damage)
        .is_none_or(|(max, used)| used < max)
}

/// Medivh changes the equip cost. Once equipped only damage and healing spells benefit.
fn atiesh_partner(
    equipped: bool,
    id: &str,
    zone: HighlightTargetZone,
    secondary: bool,
) -> Option<bool> {
    if crate::card_id::strip_set_prefix(id) == "TIME_890" {
        return (!equipped).then_some(zone != HighlightTargetZone::Board);
    }
    Some(secondary || !equipped || zone == HighlightTargetZone::Deck)
}

fn is_foreign(card: &CardData, klass: &str) -> bool {
    let classes = card
        .classes
        .as_deref()
        .filter(|classes| !classes.is_empty())
        .unwrap_or(card.card_class.as_slice());
    !classes.is_empty()
        && classes.iter().all(|class| {
            !class.is_empty()
                && ![klass, "NEUTRAL", "DREAM"]
                    .iter()
                    .any(|value| class.eq_ignore_ascii_case(value))
        })
}
