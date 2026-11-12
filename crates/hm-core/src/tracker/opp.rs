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
    CardVM, OppArchetypeVM, OppCardVM, OppGuessCardVM, OppHandCardVM, OppSummonedVM, OppVM,
    PossibleCardVM,
};

use super::model::{deck_known_vms, replay_deck_history, DeckIndex};
use super::{hand_age_rounds, Tracker};
impl Tracker {
    /// 导入对手卡组码；失败返回 `Err("invalid")`。
    pub fn import_opponent_deck(&mut self, text: &str) -> Result<(), &'static str> {
        let Some(code) = extract_deckstring(text) else {
            return Err("invalid");
        };
        let Ok(def) = decode_deckstring(&code) else {
            return Err("invalid");
        };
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
            .map(|rec| {
                let card_id = rec.card_id.as_deref().filter(|id| !id.is_empty());
                let known_card = card_id.and_then(|id| self.cards.get_by_alias(id));
                let chest = crate::card_id::TIMELESS_CHEST;
                let displayed = self.public_hand_creator(rec.entity_id);
                let from_chest = displayed == Some(chest);
                let creator = rec.creator_card_id.as_deref().or(displayed);
                let live_creator_pool = card_id.is_none()
                    && creator
                        .is_some_and(|id| self.shared_creator_filter(id, rec.entity_id).is_some());
                let coin = !rec.opening_coin
                    && (self
                        .cs
                        .coin_entities
                        .get(&rec.entity_id)
                        .is_some_and(|id| id == card_id.unwrap_or_default())
                        || card_id.map_or(
                            from_chest || rec.creator_card_id.as_deref() == Some(chest),
                            |id| {
                                crate::card_id::is_the_coin(id)
                                    || matches!(id, "JAIL_504t" | "JAIL_504t2" | "JAIL_504t3")
                            },
                        ));
                // 界面看到的创建者：附魔 / 衍生换成显示父卡（卡名、卡图锚点按它取）；
                // 候选与时间之沙的门槛仍按日志里的原始创建者查
                let creator_id = self.display_creator(
                    rec.creator_card_id
                        .as_deref()
                        .or(rec
                            .elemental_pick
                            .map(|_| crate::card_id::ELEMENTAL_OF_MADNESS))
                        .or(displayed.filter(|_| live_creator_pool || from_chest)),
                );
                // 身份已确定的手牌没有其它候选；关联卡的其它衍生物不是这张牌的可能身份。
                // 时间之沙创建的牌没带 `SHATTERED` 也不给（`created_candidates_allowed`）。
                let pool = if rec.opening_coin
                    || coin
                    || card_id.is_some()
                    || live_creator_pool
                    || !self.created_candidates_allowed(rec.entity_id, creator)
                {
                    None
                } else if let Some(pick) = rec.elemental_pick {
                    pick.attack.and_then(|attack| {
                        let pool = self.elemental_spell_pool(attack)?;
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
                    })
                } else {
                    // 未来的时光流汇的复制先于创建者关联池：身份就是同一地标刚召唤的那只
                    self.conflux_future_candidate(rec.entity_id).or_else(|| {
                        self.possible_from_creator(
                            rec.creator_card_id.as_deref(),
                            rec.card_id.as_deref(),
                        )
                    })
                };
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
                let buffs = hand_buff_vms(
                    self.cs.history.opp_hand_buffs.get(&rec.entity_id),
                    &|id| self.cards.name_of(id),
                    compare_card_name,
                );
                let mut ids: Vec<&str> = Vec::new();
                if let Some(id) = rec.card_id.as_deref() {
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
                // 圣母给这张对手手牌的累计费用修正（负数减费；0 / 没有 → `None`）。
                let cost_delta = self.opp_hand_cost_delta(rec.entity_id);
                OppHandCardVM {
                    cost_delta,
                    assemble: rec
                        .card_id
                        .as_deref()
                        .and_then(|id| self.assembled_text(rec.entity_id, id)),
                    entity_id: rec.entity_id,
                    turn: rec.turn,
                    origin: rec.origin,
                    opening_coin: rec.opening_coin.then_some(true),
                    coin: coin.then_some(true),
                    pos: self.cs.entity_pos.get(&rec.entity_id).copied(),
                    card_id: rec.card_id.clone(),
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
                        .or_else(|| known_card.map(|c| c.cost)),
                    creator_name: creator_id
                        .as_deref()
                        .and_then(|id| self.cards.get_by_alias(id))
                        .map(|c| c.name.clone()),
                    creator_card_id: creator_id,
                    drawer_card_id: self.cs.history.entity_drawers.get(&rec.entity_id).cloned(),
                    drawer_name: self
                        .cs
                        .history
                        .entity_drawers
                        .get(&rec.entity_id)
                        .and_then(|id| self.cards.get_by_alias(id))
                        .map(|c| c.name.clone()),
                    turns_in_hand: (turns > 0).then_some(turns),
                    forged: self
                        .cs
                        .forged_entities
                        .contains(&rec.entity_id)
                        .then_some(true),
                    stolen: self
                        .cs
                        .history
                        .stolen_hand
                        .contains(&rec.entity_id)
                        .then_some(true),
                    possible_cards: pool,
                    live_creator_pool: (live_creator_pool && !coin && !rec.opening_coin)
                        .then_some(true),
                    gift: gift.then_some(true),
                    markers: (!marks.is_empty()).then_some(marks),
                    buffs: (!buffs.is_empty()).then_some(buffs),
                    pool_key,
                    prepared: self
                        .cs
                        .history
                        .opp_prepared
                        .contains(&rec.entity_id)
                        .then_some(true),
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
                &self.cs.history.deck_known.opp,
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
        self.cs
            .minions_in_play
            .get(source)
            .map(|c| c.card_id.as_str())
            .or_else(|| self.cs.effects.get(source).map(|c| c.card_id.as_str()))
            .or_else(|| self.cs.grave_entity_cards.get(source).map(String::as_str))
            .filter(|id| !id.is_empty())
    }

    /// Collection filters shared by Firestone's dynamicPool and guessInfo.
    pub(super) fn shared_creator_filter(
        &self,
        creator: &str,
        entity: i64,
    ) -> Option<&GenPoolFilter> {
        use hm_contract::game_type::{is_arena_type, FormatType, GameType};
        let game_type = self.cs.meta.game_type.as_deref();
        if is_arena_type(game_type)
            || GameType::TavernBrawl.is(game_type)
            || !matches!(
                FormatType::of(self.cs.meta.format_type.as_deref()),
                Some(FormatType::Standard | FormatType::Wild)
            )
        {
            return None;
        }
        static SOURCES: std::sync::OnceLock<std::collections::HashSet<&'static str>> =
            std::sync::OnceLock::new();
        let sources = SOURCES.get_or_init(|| {
            include_str!("../../../../data/rules/opponent-creator-pools.txt")
                .lines()
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
                .collect()
        });
        if self.creator_pool_suppressed(creator)
            || !self.created_candidates_allowed(entity, Some(creator))
        {
            return None;
        }
        (sources.contains(creator) || sources.contains(crate::card_id::strip_set_prefix(creator)))
            .then(|| self.rules.gen_pool_of(creator))
            .flatten()
    }

    pub(super) fn elemental_pick(
        &self,
        source_entity: i64,
        controller: i64,
    ) -> Option<super::session::ElementalPick> {
        let source = self.cs.minions_in_play.get(&source_entity)?;
        if source.card_id != crate::card_id::ELEMENTAL_OF_MADNESS
            || source.controller <= 0
            || source.controller != controller
        {
            return None;
        }
        Some(super::session::ElementalPick {
            source_entity,
            attack: self
                .cs
                .board
                .get(&source_entity)
                .and_then(|board| board.atk)
                .filter(|atk| *atk >= 0),
        })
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
                elemental_pick: None,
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
