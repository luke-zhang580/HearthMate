//! 对手卡组导入 / `oppVM`。
//!
//! 对手手牌与牌库的事件维护在 [`super::constructed`]；这里只读会话状态组装视图。

use crate::cards_db::CardData;
use crate::collate::compare_card_name;
use crate::deckstring::{decode_deckstring, extract_deckstring};
use crate::markers::{
    dedup_possible_cards, hand_buff_vms, mechanic_markers, mechanic_markers_from_pool,
    possible_pool_worth_showing, PossibleCardInput,
};
use crate::rules::gen_pool::GenPoolFilter;
use hm_contract::types::{
    CardBuffVM, CardVM, MatchSide, OppArchetypeVM, OppCardVM, OppGuessCardVM, OppHandCardVM,
    OppSummonedVM, OppVM, PossibleCardVM,
};

use super::model::{deck_known_vms, replay_deck_history, DeckIndex};
use super::{hand_age_rounds, Tracker};
fn possible_cards(pool: hm_contract::types::DynamicRelatedVM) -> Option<Vec<PossibleCardVM>> {
    let cards: Vec<_> = pool
        .cards
        .into_iter()
        .map(|c| PossibleCardVM {
            card_id: c.card_id,
            name: c.name,
            cost: c.cost,
        })
        .collect();
    (!cards.is_empty()).then_some(cards)
}

#[derive(Clone, Copy)]
pub(super) enum HandShift {
    Known(&'static str),
    Conflicting,
}

impl HandShift {
    pub(super) fn enchantment_source(buff: &str) -> Option<&'static str> {
        crate::card_id::hand_shift_enchantment(buff)
    }
    pub(super) fn source(self) -> Option<&'static str> {
        match self {
            Self::Known(id) => Some(id),
            Self::Conflicting => None,
        }
    }
}

impl Tracker {
    pub(super) fn hand_shifting_effect(&self, entity: i64) -> Option<HandShift> {
        if let Some(change) = self
            .cs
            .opp_hand
            .get(&entity)
            .and_then(|slot| slot.cost_transform)
        {
            return Some(HandShift::Known(change.effect.card_id()));
        }
        if self
            .cs
            .opp_hand
            .get(&entity)
            .is_some_and(|slot| slot.alarashi_transform.is_some())
        {
            return Some(HandShift::Known(crate::card_id::ALARASHI));
        }
        let mirror = self
            .cs
            .opp_hand
            .get(&entity)
            .and_then(|slot| slot.mirror_form.as_deref())
            .map(|form| form.roll.effect.card_id());
        // Only the shifting enchantment is evidence. The Imposters' keyword
        // enchantments (e2) do not identify an active transformation effect.
        let mut sources = self
            .cs
            .history
            .opp_hand_buffs
            .get(&entity)
            .into_iter()
            .flat_map(|buffs| buffs.values())
            .filter_map(|buff| HandShift::enchantment_source(buff))
            .chain(mirror);
        let first = sources.next()?;
        Some(if sources.all(|id| id == first) {
            HandShift::Known(first)
        } else {
            HandShift::Conflicting
        })
    }

    /// 导入对手卡组码；失败返回 `Err("invalid")`。
    pub fn import_opponent_deck(&mut self, text: &str) -> Result<(), &'static str> {
        let Some(code) = extract_deckstring(text) else {
            return Err("invalid");
        };
        let Ok(def) = decode_deckstring(&code) else {
            return Err("invalid");
        };
        let mut selections = def.sideboards.iter().filter(|item| {
            item.count > 0
                && def
                    .cards
                    .iter()
                    .any(|&(dbf, count)| dbf == item.owner && count > 0)
                && self.cards.get_by_dbf(item.owner).is_some_and(|c| {
                    crate::card_id::strip_set_prefix(&c.id) == crate::card_id::COMMANDER_BEATRIX
                })
        });
        self.cs.history.opp_beatrix_selection = selections
            .next()
            .filter(|_| selections.next().is_none())
            .map(|item| item.card);
        self.cs.history.opp_deck.clear();
        for (dbf, count) in &def.cards {
            self.cs.history.opp_deck.add(*dbf, *count);
        }
        // 备牌区并入牌库（Commander Beatrix 的 10 张复制）：与我方同口径按主牌条目记账
        for sb in &def.sideboards {
            let owner_id = self.cards.get_by_dbf(sb.owner).map(|c| c.id.clone());
            let Some(crate::rules::deck_model::SideboardKind::Merge { copies }) =
                self.rules.sideboard_kind(owner_id.as_deref(), sb.owner)
            else {
                continue;
            };
            self.cs
                .history
                .opp_deck
                .add(sb.card, sb.count.saturating_mul(copies));
        }
        self.cs.history.opp_deck_imported = true;
        self.opp_deck_revision = self.opp_deck_revision.wrapping_add(1);
        self.debit_opp_deck_history();
        self.fire_change();
        Ok(())
    }

    /// 清除导入的对手卡组，推进修订号并通知变更。
    pub fn clear_opponent_deck(&mut self) {
        self.cs.history.opp_deck.clear();
        self.cs.history.opp_deck_imported = false;
        self.cs.history.opp_beatrix_selection = None;
        self.opp_deck_revision = self.opp_deck_revision.wrapping_add(1);
        self.fire_change();
    }

    /// 回溯恢复时沿用检查点之后用户导入（或清除）的卡组：条目照旧，剩余按恢复后的历史重算。
    pub(super) fn reapply_opponent_deck(&mut self, mut deck: DeckIndex, imported: bool) {
        for e in deck.values_mut() {
            e.remaining = e.initial;
        }
        self.cs.history.opp_deck = deck;
        // 整表换新后，cardId → dbf 查找缓存需失效，不能沿用旧条目的记忆化结果。
        self.cs.history.opp_deck.invalidate_lookup();
        self.cs.history.opp_deck_imported = imported;
        if imported {
            self.debit_opp_deck_history();
        }
    }

    /// 对局中导入：把本局已观测的对手牌库消耗立即结算进 remaining。
    fn debit_opp_deck_history(&mut self) {
        let hand_from_deck: Vec<String> = self
            .cs
            .opp_hand
            .values()
            .filter(|rec| rec.origin == hm_contract::types::OppHandOrigin::Drawn)
            .filter_map(|rec| rec.card_id.clone())
            .collect();
        let mut debits: Vec<(String, i64)> = Vec::new();
        replay_deck_history(
            &self.cs.history.opp_deck_debited,
            &self.cs.history.opp_deck_generated,
            &self.cs.history.opp_deck_origin,
            &self.cs.played.opp,
            &self.cs.history.grave.opp,
            &hand_from_deck,
            |card_id, n| debits.push((card_id.to_string(), n)),
        );
        for (card_id, n) in debits {
            for _ in 0..n {
                self.opp_dec_remaining(&card_id);
            }
        }
    }

    /// 从当前会话组装对手视图。
    ///
    /// 战棋局一律给空的 `OppVM`：战棋没有构筑意义上的「对手」，日志里通常只有
    /// 本地与酒馆座位两个 Player 实体。旧实现照构筑口径算：`on_counts` 的 `resolve_opp_pid` 在候选只剩
    /// 酒馆座位时取它，Duo 真实日志的 `opp.handSize = 9` / `opp.hand` 是座位 10 HAND 区里酒馆强化生成的
    /// 0 费牌；合成 case 里对手英雄选择卡、大厅玩家的起手占位也会进 `opp.hand`。这些都不是任何人的手牌，
    /// 全屏层 / 独立对手窗在战棋局虽不上屏，VM 语义是错的（主播脱敏、诊断包、将来的读者都会读到它）。
    #[must_use]
    pub fn opp_vm(&self) -> OppVM {
        if self.bg.bg_mode {
            return OppVM::default();
        }
        let mut played: Vec<OppCardVM> = self
            .cs
            .played
            .opp
            .iter()
            .map(|(card_id, count)| {
                let card = self.cards.get_by_alias(card_id);
                OppCardVM {
                    card_id: card_id.clone(),
                    name: card.map_or_else(|| card_id.clone(), |c| c.name.clone()),
                    cost: card.map_or(0, |c| c.cost),
                    count: *count,
                    rarity: card.and_then(|c| c.rarity.clone()),
                    premium: self.cs.history.opp_premium.get(card_id).copied(),
                }
            })
            .collect();
        played.sort_by(|a, b| {
            a.cost
                .cmp(&b.cost)
                .then_with(|| compare_card_name(&a.name, &b.name))
        });

        let mut summoned: Vec<OppSummonedVM> = self
            .cs
            .history
            .opp_summoned
            .iter()
            .map(|(card_id, s)| {
                let card = self.cards.get_by_alias(card_id);
                // 日志里的创建者是附魔 / 衍生时按显示父卡取名、取图（`display_creator`）；候选按原始创建者查
                let creator_id = self.display_creator(s.creator_card_id.as_deref());
                let creator = creator_id
                    .as_deref()
                    .and_then(|id| self.cards.get_by_alias(id));
                let pool = self.possible_from_creator(s.creator_card_id.as_deref(), Some(card_id));
                let pool_ids: Vec<&str> = pool
                    .as_deref()
                    .unwrap_or(&[])
                    .iter()
                    .map(|c| c.card_id.as_str())
                    .collect();
                let gift = self.cards.is_dark_gift(card_id)
                    || self.cards.pool_looks_like_dark_gifts(&pool_ids);
                let marks = match card {
                    Some(c) => mechanic_markers(c.mechanics.as_deref().unwrap_or(&[])),
                    None => mechanic_markers_from_pool(
                        &pool
                            .as_deref()
                            .unwrap_or(&[])
                            .iter()
                            .map(|p| {
                                self.cards
                                    .get_by_alias(&p.card_id)
                                    .and_then(|c| c.mechanics.clone())
                            })
                            .collect::<Vec<_>>(),
                    ),
                };
                OppSummonedVM {
                    card_id: card_id.clone(),
                    name: card.map_or_else(|| card_id.clone(), |c| c.name.clone()),
                    cost: card.map_or(0, |c| c.cost),
                    count: s.count,
                    transformed_count: (s.transformed_count > 0).then_some(s.transformed_count),
                    rarity: card.and_then(|c| c.rarity.clone()),
                    creator_name: creator.map(|c| c.name.clone()),
                    creator_card_id: creator_id,
                    possible_cards: pool,
                    gift: gift.then_some(true),
                    markers: (!marks.is_empty()).then_some(marks),
                }
            })
            .collect();
        summoned.sort_by(|a, b| {
            a.cost
                .cmp(&b.cost)
                .then_with(|| compare_card_name(&a.name, &b.name))
        });

        let mut hand: Vec<OppHandCardVM> = self
            .cs
            .opp_hand
            .values()
            .filter(|rec| !self.cs.pending_hand_exits.contains(&rec.entity_id))
            .map(|rec| {
                let card_id = self.projected_opp_hand_card_id(rec);
                let shifting = if card_id.is_none() {
                    self.hand_shifting_effect(rec.entity_id)
                } else {
                    None
                };
                let ectoplasm = (card_id == Some(crate::card_id::ECTOPLASM))
                    .then(|| self.cs.history.ectoplasm_births.get(&rec.entity_id))
                    .flatten();
                let known_card = card_id.and_then(|id| self.cards.get_by_alias(id));
                let public_choice = rec.unchosen_options.as_deref().filter(|choice| {
                    self.cs
                        .displayed_hand_creators
                        .get(&rec.entity_id)
                        .is_none_or(|id| *id == choice.source)
                });
                let hand_choice = public_choice.filter(|choice| choice.paired_entity.is_none());
                // The resolution itself identifies the generator even with no current rotation or format.
                let observed_generator = public_choice
                    .filter(|choice| {
                        rec.origin == hm_contract::types::OppHandOrigin::Created
                            && self
                                .shared_creator_rule(&choice.source_card, rec.entity_id)
                                .is_some()
                    })
                    .map(|choice| choice.source_card.as_str());
                let trust_fall = self.confirmed_trust_fall(rec);
                let trust_source = trust_fall.map(|_| "WORK_001");
                let ivory = self.confirmed_ivory_discovery(rec);
                let ivory_source = ivory.map(|pick| pick.source_card.as_str());
                let drawer_card_id = self.cs.history.entity_drawers.get(&rec.entity_id);
                let recovered = matches!(
                    drawer_card_id.map(String::as_str),
                    Some(crate::card_id::GODFREY_ATLAS | crate::card_id::IRIDA_VOID)
                );
                let coin_source = rec
                    .coin_birth
                    .as_ref()
                    .filter(|birth| birth.confirmed)
                    .map(|birth| birth.source_card_id.as_str());
                let chest = crate::card_id::TIMELESS_CHEST;
                let displayed = self.public_hand_creator(rec.entity_id);
                let private_draw = rec.private_discover_draw(displayed);
                let raw_creator = rec
                    .creator_card_id
                    .as_deref()
                    .or(ectoplasm.map(|_| crate::card_id::SLIME_EM))
                    .filter(|_| !private_draw);
                let displayed = displayed.filter(|_| !private_draw);
                let hand_copy = self
                    .confirmed_hand_copy_pool(rec)
                    .map(|_| crate::card_id::DEJA_VU);
                let runic = self.confirmed_runic_discovery(rec);
                let runic_source = runic.map(|pick| pick.location_id);
                let moon = self.confirmed_moon_blessing(rec).map(|(_, birth)| birth);
                let moon_source = moon.map(|_| crate::card_id::MOON_BLESSING);
                let public_birth = self.confirmed_public_hand_birth(rec);
                let breakout_spell = public_birth.is_some_and(|(_, _, birth)| {
                    birth.effect == crate::card_id::PublicHandEffect::BreakoutSpell
                });
                let health_payment = rec.health_payment_override.unwrap_or_else(|| {
                    public_birth.is_some_and(|(_, _, birth)| {
                        birth.health_payment_turn == Some(self.cs.game.turn)
                    })
                });
                let public_source = public_birth.map(|(_, id, _)| id);
                let arcanomicon = self
                    .confirmed_arcanomicon_leyline(rec)
                    .map(|_| crate::card_id::ARCANOMICON);
                let choice_source = rec
                    .confirmed_choice
                    .as_ref()
                    .map(|choice| choice.source_card);
                let attack_pick = self.confirmed_attack_pool_pick(rec);
                let creator = raw_creator
                    .or(coin_source)
                    .or(runic_source)
                    .or(hand_copy)
                    .or(moon_source)
                    .or(public_source)
                    .or(arcanomicon)
                    .or(choice_source)
                    .or(ivory_source)
                    .or(trust_source)
                    .or(displayed);
                let temporary = self
                    .cs
                    .hand_temporary
                    .get(&rec.entity_id)
                    .copied()
                    .unwrap_or_else(|| {
                        moon.is_some()
                            || creator.is_some_and(|id| {
                                use super::session::CreatorPoolAction;
                                if !crate::card_id::creates_temporary_hand_card(id) {
                                    return false;
                                }
                                self.confirmed_creator_pool_actor(rec, id)
                                    .is_some_and(|actor| {
                                        actor.side == MatchSide::Opp
                                            && actor.displayed_source.is_some_and(|source| {
                                                self.cs
                                                    .displayed_hand_creators
                                                    .get(&rec.entity_id)
                                                    .is_none_or(|observed| *observed == source)
                                            })
                                            && match actor.action.as_ref() {
                                                Some(CreatorPoolAction::Location(activation)) => {
                                                    activation.is_confirmed()
                                                }
                                                Some(
                                                    CreatorPoolAction::Play(_)
                                                    | CreatorPoolAction::Trigger(_),
                                                ) => true,
                                                _ => false,
                                            }
                                    })
                            })
                    });
                let discover_mana = creator
                    .filter(|id| crate::card_id::discovers_at_remaining_mana(id))
                    .and_then(|id| self.confirmed_creator_pool_actor(rec, id)?.discover_mana);
                let free_discover = creator.filter(|id| self.confirmed_free_discover(rec, id));
                let transformed_spell =
                    card_id.is_none() && raw_creator == Some(crate::card_id::YOGG_ASCENT);
                let ascent = rec.ascent.filter(|_| transformed_spell);
                let shatter = self.is_shatter_hand_card(rec, card_id);
                let pillar_pool = self.world_pillar_hand_pool(rec);
                let live_creator_pool = pillar_pool.is_none()
                    && card_id.is_none()
                    && !recovered
                    && !shatter
                    && (hand_copy.is_some()
                        || public_birth.is_some_and(|(_, _, birth)| {
                            matches!(
                                birth.effect,
                                crate::card_id::PublicHandEffect::Assembly {
                                    selected_half: Some(_)
                                }
                            )
                        })
                        || (self.supports_opponent_creator_pool()
                            && (ascent.is_some_and(|cost| cost.preview_cost.is_some())
                                || runic.is_some_and(|pick| pick.hero.class.is_some())
                                || moon.is_some_and(|birth| {
                                    birth.remaining_mana.is_some() && birth.imbue.is_some()
                                })
                                || public_birth.is_some_and(|(actor, _, birth)| {
                                    use crate::card_id::PublicHandEffect::*;
                                    match birth.effect {
                                        OnyxiaMinion => {
                                            matches!(birth.script_value, Some(2 | 4 | 8))
                                        }
                                        SinestraSpell | Assembly { .. } | BreakoutSpell => {
                                            actor.hero.class.is_some()
                                        }
                                        MerithraDiscount | FabledBundle(_) => true,
                                        AmalgamTribe => {
                                            actor.hero.class.is_some()
                                                && birth
                                                    .target_dbf
                                                    .and_then(|dbf| self.cards.get_by_dbf(dbf))
                                                    .and_then(|card| card.races.as_ref())
                                                    .is_some_and(|races| !races.is_empty())
                                        }
                                        Fixed
                                        | FixedDiscount(_)
                                        | JadeGuardians { .. }
                                        | RepeatableSpell
                                        | Overdrive
                                        | Gallywix { .. } => false,
                                    }
                                })))
                        || creator.is_some_and(|id| {
                            self.shared_creator_filter(id, rec.entity_id).is_some()
                                && (crate::card_id::strip_set_prefix(id)
                                    != crate::card_id::BLOODSCALP_STRATEGIST
                                    || self.confirmed_creator_pool_actor(rec, id).is_some_and(
                                        |actor| {
                                            matches!(
                                                actor.action,
                                                Some(super::session::CreatorPoolAction::Play(_))
                                            ) && actor.hero.class.is_some()
                                        },
                                    ))
                                && (!crate::card_id::is_deck_generation_source(id)
                                    || self.confirmed_creator_pool_actor(rec, id).is_some())
                                && (crate::card_id::strip_set_prefix(id)
                                    != crate::card_id::MERCH_SELLER
                                    || self.confirmed_creator_pool_actor(rec, id).is_some_and(
                                        |actor| {
                                            matches!(
                                                actor.action,
                                                Some(super::session::CreatorPoolAction::Trigger(_))
                                            )
                                        },
                                    ))
                                && (!crate::card_id::discovers_at_remaining_mana(id)
                                    || discover_mana.is_some())
                                && (id != crate::card_id::SANDS_OF_TIME
                                    || self
                                        .confirmed_creator_pool_actor(rec, id)
                                        .is_some_and(|actor| actor.sands_of_time_rewound.is_some()))
                                && (id != crate::card_id::NIGHTMARE_FUEL
                                    || self
                                        .confirmed_creator_pool_actor(rec, id)
                                        .is_some_and(|actor| actor.deck_candidates.is_some()))
                        }));
                let coin = !rec.opening_coin
                    && ((card_id.is_none() && rec.confirmed_aya_coin().is_some())
                        || self
                            .cs
                            .coin_entities
                            .get(&rec.entity_id)
                            .is_some_and(|id| id == card_id.unwrap_or_default())
                        || card_id.map_or(
                            coin_source == Some(chest) || raw_creator == Some(chest),
                            |id| {
                                crate::card_id::is_the_coin(id)
                                    || crate::card_id::aya_coin_variant(id).is_some()
                                    || crate::card_id::strip_set_prefix(id)
                                        == crate::card_id::GALLYWIX_COIN
                            },
                        ));
                // 界面看到的创建者：附魔 / 衍生换成显示父卡（卡名、卡图锚点按它取）；
                // 候选与时间之沙的门槛仍按日志里的原始创建者查
                let creator_id = self.display_creator(
                    attack_pick
                        .map(|pick| pick.creator)
                        .or(raw_creator)
                        .or(coin_source)
                        .or(runic_source)
                        .or(hand_copy)
                        .or(moon_source)
                        .or(public_source)
                        .or(arcanomicon)
                        .or(choice_source)
                        .or(observed_generator)
                        .or(ivory_source)
                        .or(trust_source)
                        .or(displayed.filter(|id| {
                            live_creator_pool
                                || *id == crate::card_id::TRANSMOGRIFIER
                                || rec.generation_action.is_some_and(|(source, _)| {
                                    self.cs.displayed_hand_creators.get(&rec.entity_id)
                                        == Some(&source)
                                })
                                || discover_mana.is_some()
                                || free_discover.is_some()
                                || *id == crate::card_id::SCION_OF_INSIGHT
                        })),
                );
                // 身份已确定的手牌没有其它候选；关联卡的其它衍生物不是这张牌的可能身份。
                // 时间之沙创建的牌没带 `SHATTERED` 也不给（`created_candidates_allowed`）。
                let treasure = rec.excavated_treasure.as_ref().filter(|(actor, _)| {
                    card_id.is_none()
                        && !transformed_spell
                        && !recovered
                        && self
                            .cs
                            .displayed_hand_creators
                            .get(&rec.entity_id)
                            .is_none_or(|id| id == actor)
                });
                let mut pool = if shifting.is_some() {
                    None
                } else if let Some((_, ids)) = treasure {
                    let cards: Vec<_> = ids
                        .iter()
                        .filter_map(|id| self.cards.get_by_alias(id))
                        .map(|c| PossibleCardVM {
                            card_id: c.id.clone(),
                            name: c.name.clone(),
                            cost: c.cost,
                        })
                        .collect();
                    (!cards.is_empty()).then_some(cards)
                } else if let Some(pair) = pillar_pool {
                    possible_cards(pair)
                } else if transformed_spell
                    || recovered
                    || rec.opening_coin
                    || coin
                    || card_id.is_some()
                    || live_creator_pool
                    || public_birth.is_some_and(|(_, _, birth)| {
                        birth.effect == crate::card_id::PublicHandEffect::RepeatableSpell
                    })
                {
                    None
                } else if shatter {
                    self.shatter_candidates(rec, creator)
                } else if !self.created_candidates_allowed(rec.entity_id, creator) {
                    None
                } else if let Some(pick) = attack_pick {
                    pick.attack
                        .and_then(|attack| {
                            self.attack_generated_pool(
                                pick.creator,
                                attack,
                                MatchSide::Opp,
                                &rec.generation_hero,
                            )
                        })
                        .and_then(possible_cards)
                } else if creator == Some(crate::card_id::SCION_OF_INSIGHT)
                    && self.supports_opponent_creator_pool()
                {
                    self.scion_rune_pool(MatchSide::Opp, &rec.generation_hero, rec.scion_runes)
                        .and_then(possible_cards)
                } else {
                    // 未来的时光流汇的复制先于创建者关联池：身份就是同一地标刚召唤的那只
                    self.conflux_future_candidate(rec.entity_id)
                        .or_else(|| self.possible_from_creator(raw_creator, rec.card_id.as_deref()))
                };
                if rec.forged_in_hand {
                    pool = pool.and_then(|mut cards| {
                        cards.retain_mut(|card| {
                            let Some(forged) = self.forged_card(&card.card_id) else {
                                return false;
                            };
                            card.card_id.clone_from(&forged.id);
                            card.name.clone_from(&forged.name);
                            card.cost = forged.cost;
                            true
                        });
                        (!cards.is_empty()).then_some(cards)
                    });
                }
                let icebelt_hint = rec
                    .icebelt_draw
                    .and_then(|draw| draw.hint())
                    .filter(|_| card_id.is_none());
                if icebelt_hint == Some(hm_contract::types::IcebeltDrawHint::NonMinion) {
                    pool = pool.and_then(|mut candidates| {
                        candidates.retain(|card| {
                            self.cards
                                .get_by_alias(&card.card_id)
                                .is_none_or(|data| data.card_type.as_deref() != Some("MINION"))
                        });
                        (!candidates.is_empty()).then_some(candidates)
                    });
                }
                let pool_ids: Vec<&str> = pool
                    .as_deref()
                    .unwrap_or(&[])
                    .iter()
                    .map(|c| c.card_id.as_str())
                    .collect();
                let gift = rec
                    .card_id
                    .as_deref()
                    .is_some_and(|id| self.cards.is_dark_gift(id))
                    || self.cards.pool_looks_like_dark_gifts(&pool_ids);
                let mut marks = match known_card {
                    Some(c) => mechanic_markers(c.mechanics.as_deref().unwrap_or(&[])),
                    None => mechanic_markers_from_pool(
                        &pool
                            .as_deref()
                            .unwrap_or(&[])
                            .iter()
                            .map(|p| {
                                self.cards
                                    .get_by_alias(&p.card_id)
                                    .and_then(|c| c.mechanics.clone())
                            })
                            .collect::<Vec<_>>(),
                    ),
                };
                if shatter && !marks.contains(&hm_contract::types::TrackedMechanic::Shatter) {
                    marks.push(hm_contract::types::TrackedMechanic::Shatter);
                }
                if self.assembled_halves(rec.entity_id).is_some() {
                    marks.clear();
                }
                // 重连快照只列出部分关键词：牌面与补发的真值都只是其中一部分，不能当整组
                if self.cs.keywords_unlisted(rec.entity_id) {
                    marks.clear();
                } else {
                    crate::markers::apply_keyword_overrides(
                        &mut marks,
                        self.cs.entity_keywords.get(&rec.entity_id),
                    );
                }
                let mut buffs = hand_buff_vms(
                    self.cs.history.opp_hand_buffs.get(&rec.entity_id),
                    &|id| self.cards.name_of(id),
                    compare_card_name,
                );
                let double_cast = crate::card_id::BREAKOUT_DOUBLE_CAST;
                if breakout_spell && !buffs.iter().any(|buff| buff.card_id == double_cast) {
                    if let Some(card) = self.cards.get(double_cast) {
                        buffs.push(CardBuffVM {
                            card_id: card.id.clone(),
                            name: card.name.clone(),
                        });
                    }
                }
                let mut ids: Vec<&str> = Vec::new();
                if let Some(id) = card_id {
                    ids.push(id);
                }
                ids.extend(pool_ids.iter().copied());
                let pool_key = self.cards.special_pool_key(&ids);
                // 单位是游戏回合，不是 TURN 半回合（见 `super::hand_age_rounds`）
                let turns = hand_age_rounds(
                    self.cs.game.turn,
                    Some(rec.turn),
                    self.cs.turns_in_hand.get(&rec.entity_id).copied(),
                );
                // 已确认的生成减费及入手后费用修正，负数表示减费。
                let jade_birth = public_birth.map(|(_, _, birth)| birth).filter(|birth| {
                    matches!(
                        birth.effect,
                        crate::card_id::PublicHandEffect::JadeGuardians { .. }
                    )
                });
                let cost_delta = self.opp_hand_cost_delta(rec.entity_id);
                let caster_discount = creator.and_then(|source| {
                    let source_id = crate::card_id::strip_set_prefix(source);
                    let in_effect = crate::card_id::discounts_only_casters_gift(source_id)
                        || source_id == crate::card_id::ALTER_TIME
                        || (source_id == "REV_313"
                            && rec.turn > 0
                            && rec.turn == self.cs.game.turn);
                    (in_effect
                        && self
                            .confirmed_creator_pool_actor(rec, source)
                            .is_some_and(|actor| actor.side == MatchSide::Opp))
                    .then_some(-2)
                });
                let generated_discount = self
                    .cs
                    .generated_hand_cost_enchants
                    .values()
                    .filter(|(target, _)| *target == rec.entity_id)
                    .map(|(_, delta)| *delta)
                    .sum::<i64>();
                let cost_delta = if self.cs.opp_hand_cost_unknown.contains(&rec.entity_id) {
                    None
                } else {
                    let creation_delta = if rec.pending_discount_source.is_none() {
                        rec.creation_cost_delta
                            .or_else(|| public_choice.and_then(|choice| choice.cost_delta))
                            .or(runic.map(|pick| pick.discount))
                            .or_else(|| moon.and_then(|birth| birth.imbue).map(|imbue| -imbue))
                            .or_else(|| {
                                let (_, _, birth) = public_birth?;
                                match birth.effect {
                                    crate::card_id::PublicHandEffect::SinestraSpell => {
                                        Some(-birth.script_value?)
                                    }
                                    crate::card_id::PublicHandEffect::FixedDiscount(amount) => {
                                        Some(-amount)
                                    }
                                    crate::card_id::PublicHandEffect::JadeGuardians { .. } => {
                                        Some(birth.generation_cost? - 8)
                                    }
                                    _ => None,
                                }
                            })
                            .or(caster_discount)
                            .unwrap_or_default()
                    } else {
                        0
                    };
                    let total = cost_delta
                        .unwrap_or_default()
                        .saturating_add(creation_delta)
                        .saturating_add(generated_discount);
                    (total != 0).then_some(total)
                };
                let stat_source = creator.and_then(|id| self.generated_stats_source(rec, id));
                let karov_copy = stat_source == Some("JAIL_448");
                let madness_pick =
                    attack_pick.filter(|pick| pick.creator == crate::card_id::ELEMENTAL_OF_MADNESS);
                let free_this_turn =
                    madness_pick.is_some() && rec.turn > 0 && rec.turn == self.cs.game.turn;
                let priced_at_one = karov_copy
                    || attack_pick
                        .is_some_and(|pick| pick.creator == crate::card_id::ALAKIR_LORD_OF_STORMS)
                    || creator.is_some_and(|id| self.confirmed_one_mana_product(rec, id));
                let generation_cost = discover_mana
                    .or((free_discover.is_some() || free_this_turn).then_some(0))
                    .or(priced_at_one.then_some(1))
                    .or_else(|| public_birth.and_then(|(_, _, birth)| birth.generation_cost))
                    .or_else(|| {
                        let id = creator
                            .filter(|id| crate::card_id::strip_set_prefix(id) == "TIME_102")?;
                        let confirmed = self
                            .confirmed_creator_pool_actor(rec, id)
                            .is_some_and(|actor| actor.side == MatchSide::Opp);
                        (confirmed || rec.generation_action.is_some()).then_some(8)
                    });
                let icebelt_type = rec.icebelt_draw.and_then(|draw| match draw {
                    super::session::IcebeltDraw::PublicType(kind) if card_id.is_none() => {
                        Some(kind.to_owned())
                    }
                    _ => None,
                });
                let creation = creator
                    .filter(|_| card_id.is_none() && !coin && !rec.opening_coin)
                    .and_then(|id| self.confirmed_hand_creation_filter(rec, id, live_creator_pool));
                let known_card_type = if let Some(effect) = shifting {
                    effect
                        .source()
                        .and_then(|source| self.rules.gen_pool_of(source))
                        .and_then(Self::single_creation_type)
                        .map(str::to_owned)
                } else if icebelt_type.is_some() {
                    icebelt_type
                } else if transformed_spell || (card_id.is_none() && breakout_spell) {
                    Some("SPELL".into())
                } else if matches!(stat_source, Some("YOG_511" | "TLC_516")) {
                    Some("WEAPON".into())
                } else if card_id.is_none() && (stat_source.is_some() || jade_birth.is_some()) {
                    Some("MINION".into())
                } else {
                    creation
                        .and_then(Self::single_creation_type)
                        .map(str::to_owned)
                };
                let transform_hero = shifting
                    .and_then(HandShift::source)
                    .and(rec.transform_hero.as_deref());
                let preview_pool = if let Some(effect) = shifting {
                    Some(
                        if let Some(mirror) = effect
                            .source()
                            .and_then(crate::events::HandMirror::from_card)
                        {
                            rec.mirror_form.as_ref().is_some_and(|form| {
                                form.roll.effect == mirror && form.candidates.is_some()
                            })
                        } else {
                            effect.source().is_some()
                                && rec.transform_hero.is_some()
                                && self.supports_opponent_creator_pool()
                                && rec
                                    .cost_transform
                                    .is_none_or(|change| self.known_hand_transform_cost(change))
                        },
                    )
                } else {
                    let face_has_pool = card_id.is_some_and(|id| {
                        self.supports_opponent_creator_pool()
                            && if id == crate::card_id::DELICIOUS_CHEESE {
                                self.cheese_held_cost(rec.entity_id).is_some()
                            } else {
                                self.hand_followups(rec.entity_id, id, MatchSide::Opp)
                                    .next()
                                    .is_some()
                                    || self.rules.gen_pool_of(id).is_some()
                                    || self
                                        .rules
                                        .assemble()
                                        .is_some_and(|table| table.rule(id).is_some())
                            }
                    });
                    (card_id.is_some_and(|id| {
                        crate::events::HandMirror::from_card(id).is_some()
                            || self
                                .attached_hand_shift(rec.entity_id, MatchSide::Opp)
                                .is_some_and(|source| {
                                    crate::events::HandMirror::from_card(source).is_some()
                                        || self.supports_opponent_creator_pool()
                                })
                    }) || (live_creator_pool && !coin && !rec.opening_coin)
                        || face_has_pool
                        || ectoplasm.is_some_and(|birth| !birth.cards.is_empty()))
                    .then_some(true)
                };
                OppHandCardVM {
                    cost_delta,
                    generation_cost: rec
                        .cost_transform
                        .and_then(|change| change.previous_cost)
                        .or_else(|| ascent.and_then(|cost| cost.observed))
                        .or(generation_cost),
                    discovered_printed_cost: free_discover
                        .and_then(|id| self.rules.gen_pool_of(id)?.cost)
                        .or_else(|| madness_pick.and_then(|pick| pick.attack))
                        .or_else(|| ivory.filter(|pick| !pick.at_least).map(|pick| pick.amount)),
                    minimum_discovered_cost: ivory
                        .filter(|pick| pick.at_least)
                        .map(|pick| pick.amount),
                    previous_printed_cost: ascent.and_then(|cost| cost.printed),
                    generation_stats: match stat_source {
                        Some("TOY_046") => Some([7, 7]),
                        Some("JAIL_448") => Some([1, 1]),
                        _ => None,
                    },
                    generation_stat_bonus: trust_fall.map(|p| p.bonus).or(match stat_source {
                        Some("CFM_940" | "WON_350" | "ETC_083") => Some([1, 2]),
                        Some("OG_311") => self.original_darkness_buff().map(|bonus| [bonus, bonus]),
                        Some("WON_333") => Some([2, 2]),
                        Some("YOG_511") => Some([1, 1]),
                        Some("TLC_516") => Some([2, 0]),
                        _ => None,
                    }),
                    assemble: rec
                        .card_id
                        .as_deref()
                        .and_then(|id| self.assembled_text(rec.entity_id, id)),
                    entity_id: rec.entity_id,
                    turn: rec.turn,
                    origin: rec.origin,
                    opening_coin: rec.opening_coin.then_some(true),
                    coin: coin.then_some(true),
                    known_card_type,
                    known_rarity: creation
                        .filter(|_| shifting.is_none() && !transformed_spell && !rec.forged_in_hand)
                        .and_then(|filter| filter.rarity.clone()),
                    icebelt_draw: icebelt_hint,
                    health_payment: health_payment.then_some(true),
                    temporary: temporary.then_some(true),
                    pos: self.cs.entity_pos.get(&rec.entity_id).copied(),
                    card_id: card_id.map(str::to_owned),
                    // 拼装随从组出「基础名 · 拼入名」
                    name: known_card.map(|c| {
                        rec.card_id
                            .as_deref()
                            .and_then(|id| self.assembled_name(rec.entity_id, id, &c.name))
                            .unwrap_or_else(|| c.name.clone())
                    }),
                    cost: self
                        .cs
                        .entity_cost
                        .get(&rec.entity_id)
                        .copied()
                        .or_else(|| {
                            if self.cs.opp_hand_cost_unknown.contains(&rec.entity_id) {
                                return None;
                            }
                            let base =
                                if jade_birth.and_then(|birth| birth.generation_cost).is_some() {
                                    8
                                } else if priced_at_one
                                    && (known_card.is_some() || cost_delta.is_some())
                                {
                                    1
                                } else if creator == Some("TIME_102")
                                    || free_discover.is_some()
                                    || free_this_turn
                                {
                                    generation_cost?
                                } else if (caster_discount.is_some()
                                    || rec.creation_cost_delta.is_some())
                                    && rec.pending_discount_source.is_none()
                                    && rec.cost_transform.is_none()
                                    && shifting.is_none()
                                    && !transformed_spell
                                    && !rec.forged_in_hand
                                    && !recovered
                                {
                                    known_card?.cost
                                } else {
                                    return None;
                                };
                            Some(base.saturating_add(cost_delta.unwrap_or_default()).max(0))
                        })
                        .or_else(|| {
                            // The hammer's cost comes from its stored spell.
                            known_card
                                .filter(|card| {
                                    !priced_at_one && card.id != crate::card_id::ARCHAEDAS_HAMMER
                                })
                                .map(|card| card.cost)
                        }),
                    creator_name: creator_id
                        .as_deref()
                        .and_then(|id| self.cards.get_by_alias(id))
                        .map(|c| c.name.clone()),
                    creator_card_id: creator_id,
                    drawer_card_id: drawer_card_id.cloned(),
                    drawer_name: drawer_card_id
                        .and_then(|id| self.cards.get_by_alias(id))
                        .map(|c| c.name.clone()),
                    turns_in_hand: (turns > 0).then_some(turns),
                    forged: (rec.forged_in_hand
                        || self.cs.forged_entities.contains(&rec.entity_id))
                    .then_some(true),
                    stolen: self
                        .cs
                        .history
                        .stolen_hand
                        .contains(&rec.entity_id)
                        .then_some(true),
                    possible_cards: pool,
                    shifting_source_card_id: shifting
                        .and_then(HandShift::source)
                        .map(str::to_owned),
                    mirror_roll: shifting.and_then(HandShift::source).and_then(|id| {
                        rec.mirror_form
                            .as_ref()
                            .filter(|form| form.roll.effect.card_id() == id)
                            .map(|form| form.roll.seq)
                    }),
                    transform_class: transform_hero.and_then(|hero| hero.class.clone()),
                    transform_faction_hero: transform_hero
                        .and_then(|hero| hero.faction_hero)
                        .map(str::to_owned),
                    live_creator_pool: preview_pool,
                    gift: gift.then_some(true),
                    markers: (!marks.is_empty()).then_some(marks),
                    buffs: (!buffs.is_empty()).then_some(buffs),
                    selected_dark_gifts: self.cs.opp_dark_gifts.get(&rec.entity_id).map(|gifts| {
                        gifts
                            .values()
                            .filter_map(|id| self.cards.get_by_alias(id).map(|gift| gift.to_lite()))
                            .collect()
                    }),
                    choice_source_name: hand_choice
                        .and_then(|choice| self.cards.get_by_alias(&choice.source_card))
                        .map(|source| source.name.clone()),
                    unchosen_options: hand_choice
                        .map(|choice| {
                            choice
                                .others
                                .iter()
                                .filter_map(|id| self.cards.get_by_alias(id).map(|c| c.to_lite()))
                                .collect()
                        })
                        .filter(|cards: &Vec<_>| !cards.is_empty()),
                    pool_key,
                    prepared: self
                        .cs
                        .history
                        .opp_prepared
                        .contains_key(&rec.entity_id)
                        .then_some(true),
                    prepare_discount: self.cs.history.opp_prepared.get(&rec.entity_id).copied(),
                    // 来源 / 已知 / 久持 / 入手回合由下面排好序后的 `decorate_opp_hand` 补
                    ..OppHandCardVM::default()
                }
            })
            .collect();
        // 按实际手牌左右顺序（ZONE_POSITION）排列，无位置信息的按入手先后垫底
        hand.sort_by(|a, b| {
            a.pos
                .unwrap_or(99)
                .cmp(&b.pos.unwrap_or(99))
                .then(a.turn.cmp(&b.turn))
        });
        // 来源 / 已知 / 久持 / 入手回合的宿主口径
        crate::game_view::decorate_opp_hand(&mut hand);

        let mut deck: Vec<CardVM> = Vec::new();
        if self.cs.history.opp_deck_imported {
            deck = self
                .cs
                .history
                .opp_deck
                .values()
                .map(|e| {
                    let card = self.cards.get_by_dbf(e.dbf_id);
                    CardVM {
                        card_id: card.map(|c| c.id.clone()).unwrap_or_default(),
                        dbf_id: e.dbf_id,
                        name: card.map_or_else(|| format!("#{}", e.dbf_id), |c| c.name.clone()),
                        cost: card.map_or(0, |c| c.cost),
                        rarity: card.and_then(|c| c.rarity.clone()),
                        initial: e.initial,
                        remaining: e.remaining,
                        premium: None,
                        // 抽牌概率 / 灰显由帧装配叠（`crate::deck_panel`）
                        ..CardVM::default()
                    }
                })
                .collect();
            deck.sort_by(|a, b| {
                a.cost
                    .cmp(&b.cost)
                    .then_with(|| compare_card_name(&a.name, &b.name))
            });
        }

        let klass = self.class_of_player(self.resolve_opp_pid(None));
        let lang = self.settings.lang.short();
        let names_apply = hm_contract::game_type::archetype_names_apply(
            self.cs.meta.game_type.as_deref(),
            self.cs.meta.format_type.as_deref(),
        );
        let played_ids: Vec<String> = self.cs.played.opp.keys().cloned().collect();
        let arch_hit = self
            .archetypes
            .as_ref()
            .and_then(|db| db.match_archetype(klass.as_deref(), &played_ids, lang))
            .filter(|_| names_apply);
        let archetype = arch_hit.as_ref().map(|h| OppArchetypeVM {
            name: h.name.clone(),
            matched_count: h.matched_count,
            history_games: (!h.guess.is_empty() && h.history_games > 0).then_some(h.history_games),
            cloud_key: h.cloud_key.clone(),
            // 云端环境胜率读云统计分片，由宿主帧装配叠上（`hm_core::opp_panel::cloud_wr_of`）
            cloud_wr: None,
        });
        let mut guess = match (&arch_hit, self.cs.history.opp_deck_imported) {
            // 宿主给了逐张推测就用它（带概率，界面标「推测」）
            (Some(h), false) if !h.guess.is_empty() => Some(self.opp_guess_cards(&h.guess)),
            (Some(h), false) if !h.core.is_empty() => Some(
                h.core
                    .iter()
                    .map(|c| {
                        let card = self.cards.get_by_alias(&c.card_id);
                        OppGuessCardVM {
                            card_id: card.map_or_else(|| c.card_id.clone(), |x| x.id.clone()),
                            name: card.map_or_else(|| c.card_id.clone(), |x| x.name.clone()),
                            cost: card.map_or(0, |x| x.cost),
                            seen: c.seen,
                            ..OppGuessCardVM::default()
                        }
                    })
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        };
        if !self.cs.history.opp_deck_imported {
            let fabled = self.opp_fabled_guesses();
            if !fabled.is_empty() {
                let guesses = guess.get_or_insert_with(Vec::new);
                for card in fabled {
                    if let Some(existing) = guesses.iter_mut().find(|g| g.card_id == card.card_id) {
                        *existing = card;
                    } else {
                        guesses.push(card);
                    }
                }
            }
        }
        OppVM {
            klass,
            name: self.cs.name.opp.clone(),
            hand_size: self.cs.counts.hand.opp,
            deck_count: self.cs.counts.deck.opp,
            played,
            summoned,
            hand,
            mulligan_count: self.cs.history.mulligan_count,
            deck,
            deck_imported: self.cs.history.opp_deck_imported,
            // 与我方 `DeckVM.modelTainted` 不是同一口径，按侧各一个判定（`pools.rs`）
            deck_model_reliable: self.opp_deck_model_reliable(),
            // 对手牌库里身份已知的牌
            deck_known: deck_known_vms(
                &self.deck_known_with_beatrix(MatchSide::Opp),
                &*self.cards,
                self.cs.counts.deck.opp,
            ),
            archetype,
            guess: guess.filter(|g| !g.is_empty()),
            history: None,
            // 本机「传说 → 组卡」表在 hm-app，由 `attach_arena_package_hints` 叠加
            arena_package_hints: None,
            // 导入卡组行的概率列开关要读设置，由帧装配叠（`crate::deck_panel`）
            odds_column: None,
        }
    }

    /// 从现有来源账本推导，重连沿用同一份证据，不另存第二套推测状态。
    /// 生成牌不会证明整组在原始牌库；已公开成员不再预测（HDT eb19fab1）。
    fn opp_fabled_guesses(&self) -> Vec<OppGuessCardVM> {
        use indexmap::IndexSet;
        let mut original: IndexSet<&str> = self
            .cs
            .history
            .opp_deck_origin
            .iter()
            .filter(|(eid, _)| !self.cs.history.opp_deck_generated.contains(*eid))
            .map(|(_, id)| id.as_str())
            .collect();
        original.extend(
            self.cs
                .history
                .deck_known
                .opp
                .iter()
                .filter(|(eid, _)| !self.cs.history.opp_deck_generated.contains(*eid))
                .map(|(_, c)| c.card_id.as_str()),
        );
        original.extend(
            self.cs
                .opp_hand
                .values()
                .filter(|c| {
                    c.origin != hm_contract::types::OppHandOrigin::Created
                        && c.creator_card_id.is_none()
                        && !self.cs.history.opp_deck_generated.contains(&c.entity_id)
                })
                .filter_map(|c| c.card_id.as_deref()),
        );
        let mut seen = original.clone();
        seen.extend(self.cs.history.opp_deck_origin.values().map(String::as_str));
        seen.extend(
            self.cs
                .history
                .deck_known
                .opp
                .values()
                .map(|c| c.card_id.as_str()),
        );
        seen.extend(self.cs.played.opp.keys().map(String::as_str));
        seen.extend(self.cs.history.opp_summoned.keys().map(String::as_str));
        seen.extend(
            self.cs
                .history
                .grave
                .opp
                .values()
                .map(|c| c.card_id.as_str()),
        );
        seen.extend(
            self.cs
                .opp_hand
                .values()
                .filter_map(|c| c.card_id.as_deref()),
        );
        crate::rules::fabled::FABLED_GROUPS
            .iter()
            .filter(|group| group.iter().any(|id| original.contains(id)))
            .flat_map(|group| group.iter().copied())
            .filter(|id| !seen.contains(id))
            .filter_map(|id| self.cards.get_by_alias(id))
            .map(|card| OppGuessCardVM {
                card_id: card.id.clone(),
                name: card.name.clone(),
                cost: card.cost,
                fabled: Some(true),
                ..OppGuessCardVM::default()
            })
            .collect()
    }

    /// 逐张推测 → 视图。卡库查不到的非核心牌丢掉（多半是生成 / 衍生牌的 id）；
    /// 未见的牌带概率。
    fn opp_guess_cards(&self, guess: &[super::ArchetypeGuessCard]) -> Vec<OppGuessCardVM> {
        guess
            .iter()
            .filter_map(|g| {
                let card = self.cards.get_by_alias(&g.card_id);
                if card.is_none() && !g.core {
                    return None;
                }
                Some(OppGuessCardVM {
                    card_id: card.map_or_else(|| g.card_id.clone(), |x| x.id.clone()),
                    name: card.map_or_else(|| g.card_id.clone(), |x| x.name.clone()),
                    cost: card.map_or(0, |x| x.cost),
                    seen: g.seen,
                    prob: (!g.seen).then_some(g.prob),
                    core: g.core.then_some(true),
                    ..OppGuessCardVM::default()
                })
            })
            .collect()
    }

    /// 未来的时光流汇（`TIME_436t2`）复制进手的牌：身份 = 入手当时同一地标实体最近召唤到场的随从，候选只有那一张
    ///（`SessionHistory::conflux_hand_guess`）。卡库查不到那张时不出。
    fn conflux_future_candidate(&self, entity_id: i64) -> Option<Vec<PossibleCardVM>> {
        let card = self
            .cards
            .get_by_alias(self.cs.history.conflux_hand_guess.get(&entity_id)?)?;
        Some(vec![PossibleCardVM {
            card_id: card.id.clone(),
            name: card.name.clone(),
            cost: card.cost,
        }])
    }

    /// 界面上显示的创建者：日志里的 CREATOR 是附魔 / 衍生（`deckModel.json` 的 `creatorDisplayParents`，
    /// 如永燃火凤的附魔「永燃」、布洛克斯加的奔逃的恐惧卫士）时换成父卡，其余照原 id；只跳一层，不递归。
    /// 对手手牌 / 召唤物的卡名、卡图锚点按它取（候选见 [`Self::creator_candidates`]）；
    /// 来源账本（`origin.rs`）按原始 CREATOR 判可信与否，不走这里。
    pub(super) fn display_creator(&self, creator: Option<&str>) -> Option<String> {
        creator.map(|id| {
            self.rules
                .creator_display_parent(id)
                .unwrap_or(id)
                .to_owned()
        })
    }

    pub(super) fn public_hand_creator(&self, entity: i64) -> Option<&str> {
        let source = self.cs.displayed_hand_creators.get(&entity)?;
        let hand = self.cs.opp_hand.get(&entity);
        if let Some(actor) = hand.and_then(|card| card.creator_pool_actor.as_ref()) {
            if actor.displayed_source == Some(*source) {
                if let Some(card_id) = actor.displayed_source_card_id.as_deref() {
                    if card_id == crate::card_id::TRANSMOGRIFIER
                        && hand
                            .and_then(|card| card.visible_card_id())
                            .and_then(|id| self.cards.get_by_alias(id))
                            .is_some_and(|card| {
                                card.card_type
                                    .as_deref()
                                    .is_some_and(|kind| kind != "MINION")
                                    || card
                                        .rarity
                                        .as_deref()
                                        .is_some_and(|rarity| rarity != "LEGENDARY")
                            })
                    {
                        return None;
                    }
                    return Some(card_id);
                }
            } else if actor.action.is_some() {
                // An exact birth action and the later displayed creator disagree.
                // The explicit CREATOR path can still establish an independent source.
                return None;
            }
        }
        self.cs
            .minions_in_play
            .get(source)
            .map(|c| c.card_id.as_str())
            .or_else(|| self.cs.effects.get(source).map(|c| c.card_id.as_str()))
            .or_else(|| self.cs.grave_entity_cards.get(source).map(String::as_str))
            .filter(|id| !id.is_empty())
            // A displayed generator alone cannot bind an in-place change to the drawn card.
            .filter(|&id| id != crate::card_id::TRANSMOGRIFIER)
    }

    pub(super) fn confirmed_hand_copy_pool<'a>(
        &self,
        card: &'a super::session::OppHandRec,
    ) -> Option<&'a super::session::HandCopyPool> {
        if card.visible_card_id().is_some() {
            return None;
        }
        self.confirmed_hand_copy_origin(card)
    }

    pub(super) fn confirmed_hand_copy_origin<'a>(
        &self,
        card: &'a super::session::OppHandRec,
    ) -> Option<&'a super::session::HandCopyPool> {
        let pool = card.hand_copy_pool.as_ref()?;
        (self.cs.displayed_hand_creators.get(&card.entity_id) == Some(&pool.source_entity)
            && card
                .creator_card_id
                .as_deref()
                .is_none_or(|id| crate::card_id::strip_set_prefix(id) == crate::card_id::DEJA_VU))
        .then_some(pool)
    }

    pub(super) fn confirmed_moon_blessing<'a>(
        &self,
        card: &'a super::session::OppHandRec,
    ) -> Option<(
        &'a super::session::CreatorPoolActor,
        super::session::MoonBlessingBirth,
    )> {
        let actor = card.creator_pool_actor.as_ref()?;
        let birth = actor.moon_blessing?;
        (card.visible_card_id().is_none()
            && self.cs.displayed_hand_creators.get(&card.entity_id) == Some(&birth.source_entity)
            && card
                .creator_card_id
                .as_deref()
                .is_none_or(|id| id == crate::card_id::MOON_BLESSING))
        .then_some((actor, birth))
    }

    pub(super) fn confirmed_public_hand_birth<'a>(
        &self,
        card: &'a super::session::OppHandRec,
    ) -> Option<(
        &'a super::session::CreatorPoolActor,
        &'a str,
        super::session::PublicHandBirth,
    )> {
        let actor = card.creator_pool_actor.as_ref()?;
        let birth = actor.public_hand_birth?;
        let source = actor.displayed_source?;
        let id = actor.displayed_source_card_id.as_deref()?;
        if (crate::card_id::fixed_play_hand_card(id).is_some()
            || matches!(
                crate::card_id::strip_set_prefix(id),
                crate::card_id::MUROZOND | crate::card_id::SUNDANCER
            )
            || matches!(
                birth.effect,
                crate::card_id::PublicHandEffect::Gallywix { .. }
                    | crate::card_id::PublicHandEffect::FixedDiscount(_)
                    | crate::card_id::PublicHandEffect::JadeGuardians { .. }
                    | crate::card_id::PublicHandEffect::RepeatableSpell
                    | crate::card_id::PublicHandEffect::Assembly { .. }
            ))
            && self
                .cs
                .displayed_hand_creators
                .get(&card.entity_id)
                .is_some_and(|observed| *observed != source)
        {
            return None;
        }
        ((actor.confirmed_by_creator
            || self.cs.displayed_hand_creators.get(&card.entity_id) == Some(&source))
            && card.creator_card_id.as_deref().is_none_or(|raw| raw == id))
        .then_some((actor, id, birth))
    }

    pub(super) fn projected_opp_hand_card_id<'a>(
        &'a self,
        card: &'a super::session::OppHandRec,
    ) -> Option<&'a str> {
        // A previously recovered or chosen face only identifies the card before
        // it shifted. A face explicitly revealed for this entity still wins.
        if card.card_id.as_deref().is_none_or(str::is_empty)
            && self.hand_shifting_effect(card.entity_id).is_some()
        {
            return None;
        }
        card.visible_card_id().or_else(|| {
            if card.identified_by_bwonsamdi_boon {
                return Some(crate::card_id::BWONSAMDI);
            }
            // A public COIN_CARD tag can carry the skin before the delayed PLAY reveal.
            if let Some(id) = self
                .cs
                .coin_entities
                .get(&card.entity_id)
                .filter(|id| crate::card_id::is_the_coin(id))
            {
                return Some(id.as_str());
            }
            if let Some(id) = self.beatrix_hand_face(card.entity_id) {
                return Some(id);
            }
            if self
                .cs
                .history
                .ectoplasm_births
                .contains_key(&card.entity_id)
            {
                return Some(crate::card_id::ECTOPLASM);
            }
            if let Some(id) = self.confirmed_arcanomicon_leyline(card) {
                return Some(id);
            }
            if let Some(id) = card.recovered_card_id.as_deref() {
                return Some(id);
            }
            if let Some(choice) = &card.confirmed_choice {
                return Some(&choice.card);
            }
            let (actor, id, birth) = self.confirmed_public_hand_birth(card)?;
            if matches!(
                birth.effect,
                crate::card_id::PublicHandEffect::Assembly { .. }
            ) {
                return None;
            }
            if let crate::card_id::PublicHandEffect::FabledBundle(Some(power)) = birth.effect {
                let remaining = self.remaining_fabled_members(actor.displayed_source?, power)?;
                return (remaining.len() == 1).then(|| remaining[0]);
            }
            if birth.effect == crate::card_id::PublicHandEffect::Overdrive {
                return Some(crate::card_id::OVERDRIVE);
            }
            if matches!(
                birth.effect,
                crate::card_id::PublicHandEffect::Gallywix { .. }
            ) {
                return self
                    .cards
                    .get_by_dbf(birth.target_dbf?)
                    .map(|card| card.id.as_str());
            }
            if birth.effect != crate::card_id::PublicHandEffect::Fixed {
                return None;
            }
            if let Some(fixed) = crate::card_id::fixed_public_hand_card(id) {
                use super::session::CreatorPoolAction;
                return match actor.action.as_ref() {
                    Some(CreatorPoolAction::Trigger(_)) if id == crate::card_id::SUNDANCER => {
                        Some(fixed)
                    }
                    Some(CreatorPoolAction::Location(activation))
                        if activation.is_confirmed()
                            && crate::card_id::strip_set_prefix(id)
                                == crate::card_id::SPAWNING_POOL =>
                    {
                        Some(fixed)
                    }
                    Some(CreatorPoolAction::Play(_))
                        if crate::card_id::strip_set_prefix(id) == crate::card_id::GORGONZORMU
                            || crate::card_id::fixed_play_hand_card(id).is_some() =>
                    {
                        Some(fixed)
                    }
                    _ => None,
                };
            }
            let [result] = self.rules.gen_pool_of(id)?.ids.as_deref()? else {
                return None;
            };
            Some(result.as_str())
        })
    }

    fn confirmed_arcanomicon_leyline(
        &self,
        card: &super::session::OppHandRec,
    ) -> Option<&'static str> {
        let (source, id) = card.arcanomicon_leyline?;
        (self.cs.displayed_hand_creators.get(&card.entity_id) == Some(&source)
            && card
                .creator_card_id
                .as_deref()
                .is_none_or(|raw| raw == crate::card_id::ARCANOMICON))
        .then_some(id)
    }

    fn conflicting_displayed_source(
        &self,
        entity: i64,
        actor: &super::session::CreatorPoolActor,
    ) -> bool {
        actor
            .displayed_source
            .zip(self.cs.displayed_hand_creators.get(&entity))
            .is_some_and(|(expected, &shown)| expected != shown)
    }

    fn confirmed_one_mana_product(&self, card: &super::session::OppHandRec, creator: &str) -> bool {
        if !crate::card_id::generates_one_mana_cards(creator) {
            return false;
        }
        if let Some(actor) = self.confirmed_creator_pool_actor(card, creator) {
            return actor.side == MatchSide::Opp;
        }
        // A public card can enter the hand already named. The result of its source
        // action then holds its identity even without a hidden-card prediction.
        card.generation_action.and_then(|key| self.cs.history.opp_play_pools.get(&key))
            .is_some_and(|evidence| matches!(evidence, super::session::PlayedPoolEvidence::Creator { actor, revealed }
                if actor.side == MatchSide::Opp && actor.displayed_source_card_id.as_deref() == Some(creator)
                    && !self.conflicting_displayed_source(card.entity_id, actor)
                    && revealed.get(&card.entity_id).is_some_and(|id| Some(id.as_str()) == card.visible_card_id())))
    }

    pub(super) fn confirmed_creator_pool_actor<'a>(
        &self,
        card: &'a super::session::OppHandRec,
        creator: &str,
    ) -> Option<&'a super::session::CreatorPoolActor> {
        card.creator_pool_actor.as_ref().filter(|actor| {
            if self.conflicting_displayed_source(card.entity_id, actor) {
                return false;
            }
            if actor.confirmed_by_creator {
                return card.creator_card_id.as_deref() == Some(creator);
            }
            if let Some(source) = actor.displayed_source {
                self.cs.displayed_hand_creators.get(&card.entity_id) == Some(&source)
                    && self.public_hand_creator(card.entity_id) == Some(creator)
            } else {
                card.creator_card_id.as_deref() == Some(creator)
            }
        })
    }

    fn confirmed_free_discover(&self, card: &super::session::OppHandRec, creator: &str) -> bool {
        crate::card_id::sets_discovered_card_free(creator)
            && self
                .confirmed_creator_pool_actor(card, creator)
                .is_some_and(|actor| {
                    actor.side == MatchSide::Opp
                        && matches!(
                            actor.action,
                            Some(super::session::CreatorPoolAction::Play(_))
                        )
                        && actor.displayed_source.is_some_and(|source| {
                            self.cs
                                .displayed_hand_creators
                                .get(&card.entity_id)
                                .is_none_or(|shown| *shown == source)
                        })
                })
    }

    fn generated_stats_source<'a>(
        &self,
        card: &super::session::OppHandRec,
        creator: &'a str,
    ) -> Option<&'a str> {
        use super::session::CreatorPoolAction;
        let id = crate::card_id::strip_set_prefix(creator);
        let required_enchantment = match id {
            "JAIL_448" | "TOY_046" | "CFM_940" | "WON_350" | "OG_311" | "WON_333" => None,
            "ETC_083" => Some("ETC_083e"),
            "YOG_511" => Some("YOG_511e"),
            "TLC_516" => Some("TLC_516e"),
            _ => return None,
        };
        let actor = self.confirmed_creator_pool_actor(card, creator)?;
        let source = actor.displayed_source?;
        if actor.side != MatchSide::Opp
            || self
                .cs
                .displayed_hand_creators
                .get(&card.entity_id)
                .is_some_and(|observed| *observed != source)
        {
            return None;
        }
        let action_matches = match actor.action.as_ref()? {
            CreatorPoolAction::Trigger(_) => id == "JAIL_448",
            CreatorPoolAction::Play(_) => id != "JAIL_448",
            CreatorPoolAction::Location(_) | CreatorPoolAction::SecretTrigger { .. } => false,
        };
        let buff_confirmed = required_enchantment.is_none_or(|enchantment| {
            self.cs
                .history
                .opp_hand_buffs
                .get(&card.entity_id)
                .is_some_and(|buffs| buffs.values().any(|id| id == enchantment))
        });
        (action_matches && buff_confirmed).then_some(id)
    }

    fn confirmed_hand_creation_filter(
        &self,
        card: &super::session::OppHandRec,
        creator: &str,
        live_pool: bool,
    ) -> Option<&GenPoolFilter> {
        let actor = self.confirmed_creator_pool_actor(card, creator)?;
        actor.action.as_ref()?;
        if creator == crate::card_id::TRANSMOGRIFIER
            && card.origin == hm_contract::types::OppHandOrigin::Drawn
            && matches!(
                actor.action,
                Some(super::session::CreatorPoolAction::Trigger(_))
            )
        {
            // The printed replacement is always a legendary minion, even before a rotation is known.
            return self.rules.gen_pool_of(creator);
        }
        let filter = if live_pool {
            self.stable_play_creator_filter(creator, card.entity_id)?
        } else if hm_contract::game_type::is_arena_type(self.cs.meta.game_type.as_deref())
            && !self.has_arena_generation_sets()
        {
            // A recorded hand product keeps its printed properties even without a season list.
            // A fixed token (e.g. Nagaling) is distinct from the source's discover pool.
            let rule = self.shared_creator_rule(creator, card.entity_id)?;
            if rule.rarity.is_none()
                && (card.generation_action.is_none()
                    || card.origin != hm_contract::types::OppHandOrigin::Created
                    || crate::card_id::fixed_public_hand_card(creator).is_some())
            {
                return None;
            }
            rule
        } else {
            return None;
        };
        if filter.any.is_some()
            || filter.all.is_some()
            || filter.branches.is_some()
            || filter.ids.is_some()
        {
            return None;
        }
        Some(filter)
    }

    fn single_creation_type(filter: &GenPoolFilter) -> Option<&str> {
        let types = filter.types.as_deref().unwrap_or_default();
        let kind = match (filter.card_type.as_deref(), types) {
            (Some(kind), []) => kind,
            (Some(kind), types) if types.iter().any(|allowed| allowed == kind) => kind,
            (None, [kind]) => kind.as_str(),
            _ => return None,
        };
        matches!(kind, "MINION" | "SPELL" | "WEAPON" | "LOCATION" | "HERO").then_some(kind)
    }

    pub(super) fn forged_card(&self, original: &str) -> Option<&CardData> {
        self.cards.get(crate::card_id::forged_variant(original)?)
    }

    pub(super) fn informant_class(&self, source: i64) -> Option<&'static str> {
        // TAG_SCRIPT_DATA_NUM_1 holds a CardClass, not a hero card number.
        match self.cs.script_data_num1.get(&source)? {
            1 => Some("DEATHKNIGHT"),
            2 => Some("DRUID"),
            3 => Some("HUNTER"),
            4 => Some("MAGE"),
            5 => Some("PALADIN"),
            6 => Some("PRIEST"),
            7 => Some("ROGUE"),
            8 => Some("SHAMAN"),
            9 => Some("WARLOCK"),
            10 => Some("WARRIOR"),
            14 => Some("DEMONHUNTER"),
            _ => None,
        }
    }

    pub(super) fn displayed_informant_class(
        &self,
        result: i64,
        source: i64,
    ) -> Option<&'static str> {
        (self.public_hand_creator(result) == Some("CATA_614"))
            .then(|| self.informant_class(source))
            .flatten()
    }

    /// Collection filters shared by Firestone's dynamicPool and guessInfo.
    pub(super) fn shared_creator_filter(
        &self,
        creator: &str,
        entity: i64,
    ) -> Option<&GenPoolFilter> {
        let filter = self.shared_creator_rule(creator, entity)?;
        // Past pools use ranked-wild rules even in Arena. Zephrys supplies explicit lists.
        (crate::card_id::zephrys_tour_id(creator).is_some()
            || self.supports_opponent_creator_pool()
            || ((filter.source == Some(crate::rules::gen_pool::GenPoolSource::Past)
                || creator == crate::card_id::NIGHTMARE_FUEL)
                && hm_contract::game_type::is_arena_type(self.cs.meta.game_type.as_deref())))
        .then_some(filter)
    }

    pub(super) fn shared_creator_rule(&self, creator: &str, entity: i64) -> Option<&GenPoolFilter> {
        if self.creator_pool_suppressed(creator)
            || !self.created_candidates_allowed(entity, Some(creator))
            || self
                .cs
                .opp_hand
                .get(&entity)
                .and_then(|card| card.creator_pool_actor.as_ref())
                .is_some_and(|actor| {
                    actor.displayed_source_card_id.as_deref() == Some(creator)
                        && self.conflicting_displayed_source(entity, actor)
                })
            || (crate::card_id::sets_discovered_card_free(creator)
                && self
                    .cs
                    .opp_hand
                    .get(&entity)
                    .is_some_and(|card| !self.confirmed_free_discover(card, creator)))
            || (crate::card_id::strip_set_prefix(creator) == "GDB_123"
                && self
                    .cs
                    .opp_hand
                    .get(&entity)
                    .and_then(|card| self.confirmed_public_hand_birth(card))
                    .is_some_and(|(_, _, birth)| {
                        birth.effect == crate::card_id::PublicHandEffect::RepeatableSpell
                    }))
        {
            return None;
        }
        if creator == crate::card_id::ASTROBIOLOGIST_EFFECT {
            let held = self.cs.opp_hand.get(&entity)?;
            let actor = self.confirmed_creator_pool_actor(held, creator)?;
            let source = actor.displayed_source?;
            if !matches!(
                actor.action,
                Some(super::session::CreatorPoolAction::Trigger(_))
            ) || self
                .cs
                .displayed_hand_creators
                .get(&entity)
                .is_some_and(|id| *id != source)
            {
                return None;
            }
            return self.rules.gen_pool_of(crate::card_id::ASTROBIOLOGIST);
        }
        if crate::card_id::zephrys_tour_id(creator).is_some() {
            // The publicly chosen tour has an explicit list independent of the format.
            return self.rules.gen_pool_of(creator);
        }
        (self.rules.is_opponent_creator_pool(creator) || creator == super::elise::ELISE)
            .then(|| self.rules.gen_pool_of(creator))
            .flatten()
    }

    pub(super) fn supports_opponent_creator_pool(&self) -> bool {
        use hm_contract::game_type::{is_arena_type, FormatType, GameType};
        let game_type = self.cs.meta.game_type.as_deref();
        if is_arena_type(game_type) {
            return self.has_arena_generation_sets();
        }
        !GameType::TavernBrawl.is(game_type)
            && matches!(
                FormatType::of(self.cs.meta.format_type.as_deref()),
                Some(FormatType::Standard | FormatType::Wild)
            )
    }

    pub(super) fn attack_pool_pick(
        &self,
        source_entity: i64,
        controller: i64,
    ) -> Option<crate::events::AttackPoolPick> {
        let source = self.cs.minions_in_play.get(&source_entity)?;
        if source.controller <= 0 || source.controller != controller {
            return None;
        }
        let creator = crate::card_id::attack_pool_creator(&source.card_id)?;
        Some(crate::events::AttackPoolPick {
            creator,
            source_entity,
            needs_displayed_creator: false,
            attack: self
                .cs
                .board
                .get(&source_entity)
                .and_then(|board| board.atk)
                .filter(|atk| *atk >= 0),
        })
    }

    pub(super) fn confirmed_attack_pool_pick(
        &self,
        card: &super::session::OppHandRec,
    ) -> Option<crate::events::AttackPoolPick> {
        let pick = card.attack_pool_pick?;
        match self.cs.displayed_hand_creators.get(&card.entity_id) {
            Some(source) if *source == pick.source_entity => Some(pick),
            None if !pick.needs_displayed_creator => Some(pick),
            _ => None,
        }
    }

    /// 创建者在 `genPool.json` 里登记的是「卡面点名的确定牌」（只有 `ids`，不看职业、不看对局状态；时空艇长 →
    /// 幸运币、满月辉光 → 新月辉光、永燃火凤 → 另一张永燃火凤……）时，这几张就是它造出来的牌的全部候选。
    /// 其它规则形态（收藏池、牌库 / 手牌来源、分支、按状态定费）在这里展不开，仍由卡图弹层按创建者查。
    fn fixed_identity_pool(&self, creator_card_id: &str) -> Vec<CardData> {
        let Some(filter) = self.rules.gen_pool_of(creator_card_id) else {
            return Vec::new();
        };
        let Some(ids) = filter.ids.as_deref().filter(|ids| !ids.is_empty()) else {
            return Vec::new();
        };
        let mut rest = filter.clone();
        rest.ids = None;
        rest.any_class = None;
        rest.exclude_self = None;
        if rest != GenPoolFilter::default() {
            return Vec::new();
        }
        ids.iter()
            .filter_map(|id| self.cards.get_by_alias(id))
            .cloned()
            .collect()
    }

    /// Display-only suppression checks the raw creator and its one-hop display parent.
    pub(super) fn creator_pool_suppressed(&self, creator: &str) -> bool {
        let denied =
            |id: &str| self.rules.unreliable_creator(id) || self.rules.creator_pool_excluded(id);
        denied(creator)
            || self
                .rules
                .creator_display_parent(creator)
                .is_some_and(denied)
    }

    /// 创建者造出来的牌的候选：卡面点名的确定牌最准，先看日志里原始创建者（附魔 / 衍生自己）登记的 `ids` 池，
    /// 再看显示父卡的；都没有才退到卡库给显示父卡的衍生物关系（布洛克斯加的关联衍生物是五道传送门，
    /// 而奔逃的恐惧卫士还回来的只会是布洛克斯加本人）。
    fn creator_candidates(&self, creator_card_id: &str) -> Vec<CardData> {
        let mut out = self.fixed_identity_pool(creator_card_id);
        let shown = self.rules.creator_display_parent(creator_card_id);
        if out.is_empty() {
            out = shown
                .map(|parent| self.fixed_identity_pool(parent))
                .unwrap_or_default();
        }
        if out.is_empty() {
            out = self
                .cards
                .related_groups_of(shown.unwrap_or(creator_card_id))
                .tokens;
        }
        out
    }

    /// 从创建者查询候选；`creator_card_id` 是日志原始创建者，见 [`Self::creator_candidates`]。
    fn possible_from_creator(
        &self,
        creator_card_id: Option<&str>,
        known_card_id: Option<&str>,
    ) -> Option<Vec<PossibleCardVM>> {
        if creator_card_id.is_some_and(|id| self.creator_pool_suppressed(id)) {
            return None;
        }
        let mut tokens: Vec<CardData> = Vec::new();
        if let Some(creator) = creator_card_id {
            tokens.extend(self.creator_candidates(creator));
        }
        if tokens.is_empty() {
            if let Some(known) = known_card_id {
                let groups = self.cards.related_groups_of(known);
                tokens.extend(groups.tokens);
                if tokens.is_empty() {
                    for parent in &groups.parents {
                        tokens.extend(self.cards.related_groups_of(&parent.id).tokens);
                    }
                }
            }
        }
        if tokens.is_empty() {
            return None;
        }
        // `markers::dedup_possible_cards` 取 `PossibleCardInput` 并由调用方传定序器
        // （合并裁决：markers 以规则包那份为准）。
        let inputs: Vec<PossibleCardInput> = tokens
            .iter()
            .map(|c| PossibleCardInput {
                id: c.id.clone(),
                name: c.name.clone(),
                cost: c.cost,
                card_type: c.card_type.clone(),
            })
            .collect();
        let pool = dedup_possible_cards(&inputs, compare_card_name);
        if !possible_pool_worth_showing(&pool, known_card_id) {
            return None;
        }
        Some(
            pool.into_iter()
                .map(|c| PossibleCardVM {
                    card_id: c.card_id,
                    name: c.name,
                    cost: c.cost,
                })
                .collect(),
        )
    }
}

/// `oppVM.guess` 的逐张推测。
#[cfg(test)]
mod guess_tests {
    use super::HandShift;
    use crate::cards_db::CardData;
    use crate::test_support::MapCardsDb;
    use crate::tracker::{
        ArchetypeCoreCard, ArchetypeDb, ArchetypeGuessCard, ArchetypeHit, Tracker,
    };

    struct FakeDb(ArchetypeHit);

    impl ArchetypeDb for FakeDb {
        fn match_archetype(
            &self,
            _klass: Option<&str>,
            _played: &[String],
            _lang: &str,
        ) -> Option<ArchetypeHit> {
            Some(self.0.clone())
        }
    }

    fn card(id: &str, cost: i64) -> CardData {
        CardData {
            id: id.into(),
            dbf_id: 1000 + cost,
            name: format!("n-{id}"),
            cost,
            ..CardData::default()
        }
    }

    fn tracker(hit: ArchetypeHit) -> Tracker {
        let db = MapCardsDb::from_cards(vec![card("A", 2), card("B", 7), card("C", 1)]);
        let mut t = Tracker::new(Box::new(db)).with_archetypes(Box::new(FakeDb(hit)));
        t.cs.my_player_id = 1;
        t.cs.heroes.insert(2, "HERO_OPP".into());
        t.cs.mana.insert(2, 3);
        t.cs.meta.game_type = Some("GT_RANKED".into());
        t.cs.meta.format_type = Some("FT_STANDARD".into());
        t
    }

    fn g(id: &str, prob: f64, core: bool, seen: bool) -> ArchetypeGuessCard {
        ArchetypeGuessCard {
            card_id: id.into(),
            prob,
            core,
            seen,
        }
    }

    #[test]
    fn only_unambiguous_active_shifting_enchantments_identify_the_pool() {
        let mut tracker = tracker(ArchetypeHit::default());
        let parent = 70;
        let buffs = tracker.cs.history.opp_hand_buffs.entry(parent).or_default();
        buffs.insert(1, "WON_026e2".into());
        assert!(tracker.hand_shifting_effect(parent).is_none());
        for (enchantment, source) in [
            ("OG_123e", "OG_123"),
            ("LOOT_104e", "LOOT_104"),
            ("UNG_929e", "UNG_929"),
            ("WON_026e", "WON_026"),
            ("WON_039e", "WON_039"),
            ("WON_077e", "WON_077"),
        ] {
            tracker.cs.history.opp_hand_buffs[&parent].insert(2, enchantment.into());
            assert_eq!(
                tracker
                    .hand_shifting_effect(parent)
                    .and_then(HandShift::source),
                Some(source)
            );
        }
        tracker.cs.history.opp_hand_buffs[&parent].insert(3, "OG_123e".into());
        assert!(matches!(
            tracker.hand_shifting_effect(parent),
            Some(HandShift::Conflicting)
        ));
        let mut slot = crate::tracker::session::OppHandRec {
            entity_id: parent,
            recovered_card_id: Some("OG_123".into()),
            ..Default::default()
        };
        assert_eq!(tracker.projected_opp_hand_card_id(&slot), None);
        slot.card_id = Some("KAR_035".into());
        assert_eq!(tracker.projected_opp_hand_card_id(&slot), Some("KAR_035"));
    }

    #[test]
    fn guess_carries_probability_without_playability() {
        let hit = ArchetypeHit {
            name: "快攻猎".into(),
            matched_count: 2,
            id: "face".into(),
            history_games: 6,
            core: vec![ArchetypeCoreCard {
                card_id: "A".into(),
                seen: false,
            }],
            guess: vec![
                g("A", 0.9, true, false),
                g("B", 0.5, false, false),
                // 卡库查不到的非核心牌（生成牌 id 之类）丢掉；查不到的核心牌照留
                g("GENERATED_X", 0.4, false, false),
                g("CORE_MISSING", 0.3, true, false),
                g("C", 0.8, true, true),
            ],
            ..ArchetypeHit::default()
        };
        let vm = tracker(hit).opp_vm();
        assert_eq!(vm.archetype.as_ref().and_then(|a| a.history_games), Some(6));
        let guess = vm.guess.expect("有推测");
        let ids: Vec<&str> = guess.iter().map(|c| c.card_id.as_str()).collect();
        assert_eq!(ids, vec!["A", "B", "CORE_MISSING", "C"]);
        let a = &guess[0];
        assert_eq!(a.prob, Some(0.9));
        assert_eq!(a.core, Some(true));
        let b = &guess[1];
        assert_eq!(b.core, None, "历史学到的非核心牌");
        let c = &guess[3];
        assert!(c.seen);
        assert_eq!(c.prob, None, "已见的牌不给概率");
    }

    #[test]
    fn archetype_name_only_in_standard_constructed_pvp() {
        let hit = ArchetypeHit {
            name: "快攻猎".into(),
            matched_count: 2,
            guess: vec![g("A", 0.9, true, false)],
            ..ArchetypeHit::default()
        };
        for (game_type, format_type) in [
            (Some("GT_RANKED"), Some("FT_WILD")),
            (Some("GT_ARENA"), Some("FT_STANDARD")),
            (Some("GT_TAVERNBRAWL"), Some("FT_STANDARD")),
            (Some("GT_CASUAL"), None),
            (None, Some("FT_STANDARD")),
        ] {
            let mut t = tracker(hit.clone());
            t.cs.meta.game_type = game_type.map(Into::into);
            t.cs.meta.format_type = format_type.map(Into::into);
            let vm = t.opp_vm();
            // 原型推测跟着原型名一起不出
            let shown = vm.archetype.is_some() || vm.guess.is_some();
            assert!(!shown, "{game_type:?} {format_type:?}");
        }
        for game_type in ["GT_RANKED", "GT_CASUAL", "GT_VS_FRIEND"] {
            let mut t = tracker(hit.clone());
            t.cs.meta.game_type = Some(game_type.into());
            let vm = t.opp_vm();
            assert_eq!(
                vm.archetype.map(|a| a.name).as_deref(),
                Some("快攻猎"),
                "{game_type}"
            );
        }
    }

    /// `OppVM.archetype` 透传宿主给的云端胜率表键，显示名本地化不影响它。
    #[test]
    fn archetype_vm_carries_cloud_key() {
        let hit = ArchetypeHit {
            name: "攻击德（树人德）".into(),
            matched_count: 3,
            cloud_key: Some("attack-druid".into()),
            ..ArchetypeHit::default()
        };
        let vm = tracker(hit).opp_vm();
        let arch = vm.archetype.expect("命中原型");
        assert_eq!(arch.name, "攻击德（树人德）");
        assert_eq!(arch.cloud_key.as_deref(), Some("attack-druid"));
        let json = serde_json::to_value(&arch).expect("序列化");
        assert_eq!(json["cloudKey"], serde_json::json!("attack-druid"));

        let vm = tracker(ArchetypeHit {
            name: "任务猎".into(),
            matched_count: 1,
            ..ArchetypeHit::default()
        })
        .opp_vm();
        let arch = vm.archetype.expect("命中原型");
        assert_eq!(arch.cloud_key, None, "云端没有对应");
        assert!(serde_json::to_value(&arch)
            .expect("序列化")
            .get("cloudKey")
            .is_none());
    }

    #[test]
    fn without_host_guess_falls_back_to_core_list() {
        let hit = ArchetypeHit {
            name: "快攻猎".into(),
            matched_count: 2,
            core: vec![
                ArchetypeCoreCard {
                    card_id: "A".into(),
                    seen: true,
                },
                ArchetypeCoreCard {
                    card_id: "B".into(),
                    seen: false,
                },
            ],
            ..ArchetypeHit::default()
        };
        let vm = tracker(hit).opp_vm();
        assert_eq!(vm.archetype.as_ref().and_then(|a| a.history_games), None);
        let guess = vm.guess.expect("核心牌列表");
        assert_eq!(guess.len(), 2);
        assert!(guess.iter().all(|c| c.prob.is_none()));
        assert!(guess[0].seen && !guess[1].seen);
    }
}

/// 对手未知生成牌的候选池全部下发，不再截到 16 张。
#[cfg(test)]
mod possible_pool_tests {
    use crate::cards_db::{BgMinionPool, CardData, CardPoolFormat, CardsDb, RelatedGroups};
    use crate::rules::gen_pool::GenPoolFilter;
    use crate::test_support::MapCardsDb;
    use crate::tracker::Tracker;
    use hm_contract::types::OppHandOrigin;

    const TOKENS: i64 = 30;

    /// 创建者 `CRE` 关联 30 种衍生物；其余查询转给 [`MapCardsDb`]。
    struct BigPoolDb(MapCardsDb);

    impl CardsDb for BigPoolDb {
        fn get(&self, card_id: &str) -> Option<&CardData> {
            self.0.get(card_id)
        }
        fn get_by_alias(&self, card_id: &str) -> Option<&CardData> {
            self.0.get_by_alias(card_id)
        }
        fn get_by_dbf(&self, dbf_id: i64) -> Option<&CardData> {
            self.0.get_by_dbf(dbf_id)
        }
        fn related_groups_of(&self, card_id: &str) -> RelatedGroups {
            if card_id != "CRE" {
                return RelatedGroups::default();
            }
            RelatedGroups {
                parents: Vec::new(),
                tokens: self
                    .0
                    .cards
                    .values()
                    .filter(|c| c.id.starts_with("TOK_"))
                    .cloned()
                    .collect(),
            }
        }
        fn secrets_of_class(&self, class: &str, format: CardPoolFormat) -> Vec<CardData> {
            self.0.secrets_of_class(class, format)
        }
        fn collectible_pool(
            &self,
            filter: &GenPoolFilter,
            format: CardPoolFormat,
            klass: Option<&str>,
        ) -> Vec<CardData> {
            self.0.collectible_pool(filter, format, klass)
        }
        fn past_pool(&self, filter: &GenPoolFilter, klass: Option<&str>) -> Option<Vec<CardData>> {
            self.0.past_pool(filter, klass)
        }
        fn class_of(&self, card_id: &str) -> Option<String> {
            self.0.class_of(card_id)
        }
        fn is_dark_gift(&self, card_id: &str) -> bool {
            self.0.is_dark_gift(card_id)
        }
        fn pool_looks_like_dark_gifts(&self, ids: &[&str]) -> bool {
            self.0.pool_looks_like_dark_gifts(ids)
        }
        fn special_pool_key(&self, ids: &[&str]) -> Option<String> {
            self.0.special_pool_key(ids)
        }
        fn is_standard_set(&self, set: &str) -> bool {
            self.0.is_standard_set(set)
        }
        fn bg_minions_by_tier(&self) -> BgMinionPool {
            self.0.bg_minions_by_tier()
        }
    }

    fn card(id: &str, cost: i64) -> CardData {
        CardData {
            id: id.into(),
            name: format!("n-{id}"),
            cost,
            card_type: Some("MINION".into()),
            ..CardData::default()
        }
    }

    #[test]
    fn unknown_created_card_lists_every_candidate() {
        let mut cards = vec![card("CRE", 3)];
        cards.extend((0..TOKENS).map(|i| card(&format!("TOK_{i:02}"), i % 8)));
        let mut t = Tracker::new(Box::new(BigPoolDb(MapCardsDb::from_cards(cards))));
        t.cs.my_player_id = 1;
        t.cs.opp_hand.insert(
            70,
            crate::tracker::session::OppHandRec {
                entity_id: 70,
                turn: 5,
                origin: OppHandOrigin::Created,
                creator_card_id: Some("CRE".into()),
                attack_pool_pick: None,
                scion_runes: 0,
                creation_cost_delta: None,
                pending_discount_source: None,
                ..crate::tracker::session::OppHandRec::default()
            },
        );
        assert!(
            t.opp_vm().hand[0].possible_cards.is_none(),
            "缺规则时不猜池"
        );
        let rules = crate::rules::RuleSet::load(
            &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/rules"),
        );
        assert!(rules.rule_data_issues().is_empty());
        let t = t.with_rules(Box::new(rules));
        let vm = t.opp_vm();
        let pool = vm.hand[0].possible_cards.as_deref().expect("候选池");
        assert_eq!(pool.len(), 30, "超过 16 种也全部列出");
        assert!(
            pool.windows(2).all(|w| w[0].cost <= w[1].cost),
            "按费用排序"
        );
        assert_eq!(
            pool.iter().filter(|c| c.cost == 7).count(),
            3,
            "最贵的一档没有被截掉"
        );
    }
}

#[cfg(test)]
mod discover_cost_tests {
    use crate::log::power::PowerLogParser;
    use crate::rules::RuleSet;
    use crate::test_support::{
        scenario::{header, power},
        MapCardsDb,
    };
    use crate::tracker::Tracker;
    use std::path::Path;

    #[test]
    fn treasure_prices_require_the_same_creator_and_follow_the_hand_entity() {
        let rules = RuleSet::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules"));
        let mut tracker = Tracker::new(Box::new(MapCardsDb::default())).with_rules(Box::new(rules));
        let mut parser = PowerLogParser::new();
        tracker.feed_power_events(&header(&mut parser), false, true);
        power(
            &mut parser,
            &mut tracker,
            "@1 STEP=MAIN_READY\n@1 TURN=4\n@3 CURRENT_PLAYER=1
+90 WW_001t14\n:t=S\n:p=2\n:z=HAND
+91 WW_001t14\n:t=S\n:p=2\n:z=GRAVEYARD
>PLAY 90 0\n@90 z=PLAY\n>POWER 90 0
+101\n:p=2\n:z=HAND\n+102\n:p=2\n:z=HAND
.\n.\n@102 DISPLAYED_CREATOR=91\n@101 DISPLAYED_CREATOR=90",
            1,
        );
        let prices = |tracker: &Tracker, entity| {
            let card = tracker
                .opp_vm()
                .hand
                .into_iter()
                .find(|c| c.entity_id == entity)
                .unwrap();
            (
                card.discovered_printed_cost,
                card.generation_cost,
                card.visible_cost(),
            )
        };
        assert_eq!(prices(&tracker, 101), (Some(5), Some(0), Some(0)));
        assert_eq!(prices(&tracker, 102), (None, None, None));
        power(&mut parser, &mut tracker, "@101 COST=4", 1);
        assert_eq!(prices(&tracker, 101), (Some(5), Some(0), Some(4)));
    }
}

/// 客户端内重连的快照只列出部分关键词时，对手手牌标记与依赖关键词的候选池都拿不准、不出。
#[cfg(test)]
mod snapshot_keyword_tests {
    use crate::cards_db::CardData;
    use crate::events::PowerEvent as E;
    use crate::log::power::PowerLogParser as P;
    use crate::rules::gen_pool::GenPoolRelativeCost;
    use crate::test_support::scenario::{card, header, power, ready};
    use crate::test_support::MapCardsDb;
    use crate::tracker::Tracker;
    use hm_contract::types::{MatchSide, TrackedMechanic};

    /// 逐行与整批两种喂法。
    const BOTH: [usize; 2] = [1, usize::MAX];

    /// 客户端内重连重打的 CREATE_GAME（第 3 回合我方回合），后接全量实体快照。
    const RECREATE: &str = "CREATE_GAME
    GameEntity EntityID=1
        tag=CARDTYPE value=GAME
        tag=TURN value=3
        tag=STEP value=MAIN_ACTION
    Player EntityID=2 PlayerID=1 GameAccountId=[hi=1 lo=2]
        tag=CONTROLLER value=1
        tag=CARDTYPE value=PLAYER
        tag=CURRENT_PLAYER value=1
    Player EntityID=3 PlayerID=2 GameAccountId=[hi=1 lo=3]
        tag=CONTROLLER value=2
        tag=CARDTYPE value=PLAYER";

    /// 对手手里公开的 K1（嘲讽 + 圣盾）、对手场上的潜行随从 S1、我方场上的 F1。
    const LIVE: &str = "@1 STEP=MAIN_READY
@1 TURN=3
@2 CURRENT_PLAYER=1
+90 K1
:t=M
:p=2
:z=HAND
:TAUNT=1
:DIVINE_SHIELD=1
+60 S1
:t=M
:p=2
:z=PLAY
:COST=3
:STEALTH=1
+61 F1
:t=M
:p=1
:z=PLAY
:COST=2
@1 STEP=MAIN_ACTION";

    /// 快照重新定义三者：K1 只列嘲讽，S1 / F1 只列费用。
    const SNAPSHOT: &str = "+90 K1
:t=M
:p=2
:z=HAND
:TAUNT=1
+60 S1
:t=M
:p=2
:z=PLAY
:COST=3
+61 F1
:t=M
:p=1
:z=PLAY
:COST=2
@1 STEP=MAIN_ACTION";

    /// 快照之后补发的真值。
    const RESENT: &str = "@90 DIVINE_SHIELD=1
@60 STEALTH=1
@61 TAUNT=1";

    fn minion(id: &str, dbf_id: i64, cost: i64, mechanics: &[&str]) -> CardData {
        CardData {
            cost,
            mechanics: Some(mechanics.iter().map(|m| (*m).to_string()).collect()),
            ..card(id, dbf_id, "MINION")
        }
    }

    type Read = (
        Option<Vec<TrackedMechanic>>,
        Option<Vec<(i64, i64)>>,
        Option<Vec<(i64, i64)>>,
    );

    /// （对手手牌 90 的标记，指向敌方随从的法术费用来源，友方随从费用来源）
    fn read(t: &Tracker) -> Read {
        let rule = |json| -> GenPoolRelativeCost { serde_json::from_value(json).expect("规则") };
        let marks = t
            .opp_vm()
            .hand
            .into_iter()
            .find(|c| c.entity_id == 90)
            .and_then(|c| c.markers);
        let enemy = t.relative_pool_costs(
            &rule(serde_json::json!({ "source": "enemyMinions", "targeting": "spell" })),
            MatchSide::Me,
            None,
        );
        let friendly = t.relative_pool_costs(
            &rule(serde_json::json!({ "source": "friendlyMinions" })),
            MatchSide::Me,
            None,
        );
        (marks, enemy, friendly)
    }

    fn replay(chunk: usize) -> [Read; 3] {
        let mut t = ready(Tracker::new(Box::new(MapCardsDb::from_cards([
            minion("K1", 1, 2, &["TAUNT", "DIVINE_SHIELD"]),
            minion("S1", 2, 3, &["STEALTH"]),
            minion("F1", 3, 2, &[]),
        ]))));
        let mut p = P::new();
        t.feed_power_events(&header(&mut p), false, true);
        t.feed_power_events(
            &[E::LocalPlayer {
                player_id: 1,
                name: Some("Alice#111".into()),
            }],
            false,
            true,
        );
        power(&mut p, &mut t, LIVE, chunk);
        let live = read(&t);
        power(&mut p, &mut t, &format!("{RECREATE}\n{SNAPSHOT}"), chunk);
        let redefined = read(&t);
        power(&mut p, &mut t, RESENT, chunk);
        [live, redefined, read(&t)]
    }

    #[test]
    fn partly_listed_keywords_hide_markers_and_keyword_pools() {
        let [line, batch] = BOTH.map(replay);
        assert_eq!(line, batch, "逐行与整批一致");
        let [live, redefined, resent] = batch;
        assert_eq!(
            live,
            (
                Some(vec![TrackedMechanic::Taunt, TrackedMechanic::DivineShield]),
                Some(Vec::new()),
                Some(vec![(2, 0)]),
            ),
            "现场看到的完整定义照常：潜行的敌方随从不可选，友方随从计入"
        );
        assert_eq!(
            redefined,
            (None, None, None),
            "快照只列一部分：标记不出；潜行 / 休眠未知，两个池都不出"
        );
        assert_eq!(
            resent,
            (None, Some(Vec::new()), None),
            "补发的真值也只是一部分：标记仍不出；补发的潜行能确定敌方随从不可选，友方的休眠仍未知"
        );
    }
}
