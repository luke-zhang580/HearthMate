//! 卡组绑定 / 备牌区 / 品质 / `deckVM`。

use crate::collate::compare_card_name;
use crate::deckstring::{decode_deckstring, extract_deckstring};
use crate::rules::deck_model::SideboardKind;
use hm_contract::types::{
    CardLiteVM, CardVM, CreatedCardVM, DeckPosition, DeckPositionNamed, DeckRunes, DeckSource,
    DeckVM, MatchSide, OwnHandCardVM, SideboardGroupVM,
};

use super::model::{
    deck_known_vms_with_cost, known_at_deck_edge, replay_deck_history, sideboard_remaining,
};
use super::{DeckCandidate, Tracker};

/// 卡组码解码结果及备牌区条目，
/// 直接用编解码层的类型，tracker 侧不另抄一份。
pub use crate::deckstring::{DeckDefinition as DecodedDeck, SideboardCard};

impl Tracker {
    /// Entities currently carrying the public replacement enchantment that sets base cost to five.
    pub(super) fn fires_of_zin_azshari_targets(&self) -> std::collections::HashSet<i64> {
        if self.cs.ench_parent.is_empty() || self.cs.ench_cards.is_empty() {
            return std::collections::HashSet::new();
        }
        self.cs
            .ench_parent
            .iter()
            .filter_map(|(enchantment, &target)| {
                (self.cs.ench_cards.get(enchantment).map(String::as_str) == Some("TSC_944e"))
                    .then_some(target)
            })
            .collect()
    }

    /// Project public placements alongside identified deck copies. Hidden faces
    /// belong only to the panel; rules that require actual identities still
    /// read the card ledger.
    pub(super) fn visible_deck_cards(
        &self,
        side: MatchSide,
    ) -> Vec<hm_contract::types::DeckKnownCardVM> {
        use hm_contract::types::{DeckKnownCardVM, DeckKnownSource, UiText};
        let (ends, count) = match side {
            MatchSide::Me => (&self.cs.history.deck_ends.mine, self.cs.counts.deck.mine),
            MatchSide::Opp => (&self.cs.history.deck_ends.opp, self.cs.counts.deck.opp),
        };
        let fires_targets = self.fires_of_zin_azshari_targets();
        let mut rows = deck_known_vms_with_cost(
            &self.deck_known_with_beatrix(side),
            &*self.cards,
            count,
            |entity, entry, cost| {
                if let Some(observed) = entry.observed_cost {
                    return self.observed_old_god_cost(side, entity, &entry.card_id, observed);
                }
                let cost = if fires_targets.contains(&entity) {
                    5
                } else {
                    cost
                };
                let reduction = self.old_god_cost_reduction(side, &entry.card_id);
                if reduction > 0 {
                    cost.saturating_sub(reduction).max(0)
                } else {
                    cost
                }
            },
        );
        let exact_top = ends.top_card();
        if ends.origins.is_empty() && exact_top.is_none() {
            return rows;
        }
        let mut placed_top = None;
        let mut placed_bottom = None;
        for (&entity, origin) in &ends.origins {
            if !origin.confirmed {
                continue;
            }
            let (source, kind, hidden_name) = origin.effect.description();
            let row = if let Some(row) = rows.iter_mut().find(|r| r.entity_id == Some(entity)) {
                if self
                    .cards
                    .get_by_alias(&row.card_id)
                    .and_then(|c| c.card_type.as_deref())
                    .is_some_and(|face| face != kind)
                {
                    continue;
                }
                row
            } else {
                rows.push(DeckKnownCardVM {
                    entity_id: Some(entity),
                    cost: -1,
                    card_type: Some(kind.into()),
                    name_text: Some(UiText::key(hidden_name)),
                    ..Default::default()
                });
                rows.last_mut().expect("just inserted")
            };
            row.source = DeckKnownSource::PlacedByEffect;
            row.source_text = self
                .cards
                .get_by_alias(source)
                .map(|card| UiText::raw(card.name.clone()));
            let edge = ends.exact_edge(entity);
            match edge {
                Some(DeckPositionNamed::Top) => placed_top = Some(entity),
                Some(DeckPositionNamed::Bottom) => placed_bottom = Some(entity),
                None => {}
            }
            row.position = edge
                .map(DeckPosition::Named)
                .or_else(|| row.position.filter(|p| matches!(p, DeckPosition::Index(_))));
        }
        // An older public face may still carry its last reported edge. Only
        // one physical copy can occupy the exact location just confirmed.
        for row in &mut rows {
            if row.position.is_none() && exact_top.is_some() && row.entity_id == exact_top {
                row.position = Some(DeckPosition::Named(DeckPositionNamed::Top));
            }
            let occupied = match row.position {
                Some(DeckPosition::Named(DeckPositionNamed::Top)) => placed_top,
                Some(DeckPosition::Named(DeckPositionNamed::Bottom)) => placed_bottom,
                _ => None,
            };
            if occupied.is_some() && occupied != row.entity_id {
                row.position = None;
            }
        }
        rows.sort_by_key(|row| super::model::deck_known_order(row.position));
        rows
    }

    /// 自动检测候选。
    pub(crate) fn auto_candidate(&self) -> Option<DeckCandidate> {
        if !self.settings.auto_detect_deck {
            return None;
        }
        let q = self.decks.bindable_queued();
        let e = self.decks.last_edited();
        match (q, e) {
            (Some(q), Some(e)) => Some(if e.seq > q.seq { e } else { q }),
            (q, e) => q.or(e),
        }
    }

    /// 手动导入卡组码；成功返回 `Ok(())`。
    ///
    /// 码从粘贴文本里直接按 [`extract_deckstring`] 抠：卡组码编解码由 hm-core 自己
    /// （[`crate::deckstring`]）持有，tracker 不设注入点。
    pub fn set_active_deck(&mut self, text: &str) -> Result<(), &'static str> {
        let Some(code) = extract_deckstring(text) else {
            return Err("invalid");
        };
        self.manual_code = Some(code);
        self.manual_baseline_seq = self.auto_candidate().map_or(0, |c| c.seq);
        self.apply_active_deck();
        self.fire_change();
        Ok(())
    }

    /// 清除手动卡组选择，重算活动卡组并通知变更。
    pub fn clear_manual_deck(&mut self) {
        self.manual_code = None;
        self.apply_active_deck();
        self.fire_change();
    }

    /// 结合手动选择与自动候选，更新当前活动卡组。
    pub(crate) fn apply_active_deck(&mut self) {
        let auto = self.auto_candidate();
        let mut code: Option<String> = None;
        let mut name = String::new();
        let mut source = DeckSource::None;
        if let Some(manual) = self.manual_code.clone() {
            if auto
                .as_ref()
                .is_none_or(|a| a.seq <= self.manual_baseline_seq)
            {
                code = Some(manual);
                source = DeckSource::Manual;
            }
        }
        if code.is_none() {
            if let Some(a) = &auto {
                code = Some(a.code.clone());
                name = a.name.clone();
                source = DeckSource::Auto;
            }
        }
        self.unbind_active_deck();
        self.active_name = name;
        let Some(code) = code else {
            return;
        };
        self.active_code = Some(code.clone());
        self.active_source = source;
        let Ok(def) = decode_deckstring(&code) else {
            // 坏码直接解绑，不留着上一份牌表
            self.unbind_active_deck();
            return;
        };
        // 英雄 dbf 只在这里解码一次
        self.active_hero_dbf = def.heroes.first().copied();
        for (dbf, count) in &def.cards {
            self.deck.add(*dbf, *count);
        }
        // 备牌区按 owner 分组
        for sb in &def.sideboards {
            let m = self.sideboards.entry(sb.owner).or_default();
            let cur = m.get(&sb.card).copied().unwrap_or(0);
            m.insert(sb.card, cur + sb.count);
        }
        // 备牌区类型（deckModel.json）：Commander Beatrix 的复制组卡时就进牌库，
        // 按主牌条目记账（抽牌概率、剩余）；备牌区分组仍原样保留（弹层「组进去的牌」要用）
        for sb in &def.sideboards {
            if let Some(SideboardKind::Merge { copies }) = self.sideboard_kind_of(sb.owner) {
                self.deck.add(sb.card, sb.count.saturating_mul(copies));
                if !def.cards.iter().any(|(dbf, _)| *dbf == sb.card) {
                    self.sideboard_joined.insert(sb.card);
                }
            }
        }
        // 套用已学习到的品质档案
        if let Some(stored) = self.quality.get() {
            for (dbf, premium) in stored {
                if let Some(e) = self.deck.get_mut(dbf) {
                    e.premium = Some(premium);
                }
            }
        }
        // 对局中导入（用户主动纠错）：按本局已发生的历史重算
        let next_game_deck = !self.cs.game.in_game
            && self.cs.game.result.is_some()
            && source == DeckSource::Auto
            && auto.as_ref().map_or(0, |a| a.seq) > self.used_queue_seq;
        if (self.cs.game.in_game || self.cs.game.result.is_some()) && !next_game_deck {
            self.recompute_remaining_from_history();
            if self.cs.game.in_game && self.cs.game.during_mulligan == Some(false) {
                self.consume_start_split_cards();
            }
        }
    }

    /// 备牌区主人的类型（`deckModel.json`）：卡库里查得到主人就按卡牌 id，
    /// 否则按 dbf（规则表里登记了主人的 dbfId）。
    pub(crate) fn sideboard_kind_of(&self, owner_dbf: i64) -> Option<SideboardKind> {
        let owner_id = self.cards.get_by_dbf(owner_dbf).map(|c| c.id.clone());
        self.rules.sideboard_kind(owner_id.as_deref(), owner_dbf)
    }

    /// 「模块是主人一部分」的备牌区（Zilliax Deluxe 3000）：主人的费用取备牌区各卡费用之和
    /// （外观款 0 费不影响）。不是这种主人 / 备牌区为空时返回 `None`。
    /// 求和口径与组卡器载入卡组码共用 [`crate::rules::deck_model::attached_owner_cost`]。
    pub(super) fn attached_owner_cost(&self, owner_dbf: i64) -> Option<i64> {
        if self.sideboard_kind_of(owner_dbf) != Some(SideboardKind::Attached) {
            return None;
        }
        let parts = self.sideboards.get(&owner_dbf)?;
        crate::rules::deck_model::attached_owner_cost(
            parts.iter().map(|(dbf, n)| (*dbf, *n)),
            |dbf| self.cards.get_by_dbf(dbf).map(|c| c.cost),
        )
    }

    /// 过了调度：开局把自己拆掉的牌（`deckModel.json` 的 `consumedAtStart`）剩余归零。
    /// 幂等（直接置 0，不做减法），日志若另有这张牌的离库记录也不会扣两次。
    pub(crate) fn consume_start_split_cards(&mut self) {
        let doomed: Vec<i64> = self
            .deck
            .values()
            .filter(|e| e.remaining > 0)
            .filter(|e| {
                self.cards
                    .get_by_dbf(e.dbf_id)
                    .is_some_and(|c| self.rules.deck_consumed_at_start(&c.id))
            })
            .map(|e| e.dbf_id)
            .collect();
        for dbf in doomed {
            if let Some(e) = self.deck.get_mut(dbf) {
                e.remaining = 0;
            }
        }
    }

    /// 乱斗的卡组绑定守卫。
    pub(crate) fn drop_stale_brawl_deck(&mut self) {
        if self.active_source != DeckSource::Auto {
            return;
        }
        let Some(auto) = self.auto_candidate() else {
            return;
        };
        if auto.seq > self.used_queue_seq {
            return;
        }
        self.active_name = String::new();
        self.unbind_active_deck();
    }

    /// 解绑当前卡组：卡组码、来源与解出的牌表 / 备牌区一并清空（名字由调用方处理）。
    fn unbind_active_deck(&mut self) {
        self.active_code = None;
        self.active_source = DeckSource::None;
        self.active_hero_dbf = None;
        self.deck.clear();
        self.sideboards.clear();
        self.sideboard_joined.clear();
    }

    /// 根据已记录的牌库历史重新计算剩余张数。
    fn recompute_remaining_from_history(&mut self) {
        // 「抽牌时无卡组可比对」被误标 foreign、现在能命中新卡组条目的，重新归属为卡组牌
        let mut hand_from_deck: Vec<String> = Vec::new();
        let hand: Vec<(i64, String)> = self
            .cs
            .my_hand
            .iter()
            .map(|(k, v)| (*k, v.clone()))
            .collect();
        for (eid, card_id) in hand {
            if card_id.is_empty() {
                continue;
            }
            if let Some(gained) = self.cs.my_hand_gained.get(&eid).cloned() {
                if !gained.foreign || self.dbf_of(&card_id).is_none() {
                    continue;
                }
                self.cs.my_hand_gained.shift_remove(&eid);
            }
            hand_from_deck.push(card_id);
        }
        // 先把要扣的账算出来，再统一写回（`replay_deck_history` 的闭包要借 `self.deck`）
        let mut debits: Vec<(String, i64)> = Vec::new();
        replay_deck_history(
            &self.cs.my_deck_debited,
            &self.cs.my_deck_generated,
            &self.cs.my_deck_origin,
            &self.cs.played.mine,
            &self.cs.history.grave.mine,
            &hand_from_deck,
            |card_id, n| debits.push((card_id.to_string(), n)),
        );
        for (card_id, n) in debits {
            if let Some(e) = self.deck.entry_of_mut(&*self.cards, &card_id) {
                e.remaining = (e.remaining - n).max(0);
            }
        }
    }

    /// 组装当前卡组视图。
    #[must_use]
    pub fn deck_vm(&self) -> Option<DeckVM> {
        let tracks_deck = !self.bg.bg_mode
            && !hm_contract::game_type::is_deckless_type(self.cs.meta.game_type.as_deref());
        let has_live_cards = tracks_deck
            && self.cs.game.in_game
            && (!self.cs.my_hand.is_empty()
                || !self.cs.my_secret_cards.is_empty()
                || !self.cs.history.deck_known.mine.is_empty()
                || self
                    .cs
                    .history
                    .deck_ends
                    .mine
                    .origins
                    .values()
                    .any(|origin| origin.confirmed)
                || self
                    .beatrix_deck_faces(hm_contract::types::MatchSide::Me)
                    .next()
                    .is_some());
        if self.active_source == DeckSource::None && self.deck.is_empty() && !has_live_cards {
            return None;
        }
        let mut cards: Vec<CardVM> = self
            .deck
            .values()
            .map(|e| {
                let card = self.cards.get_by_dbf(e.dbf_id);
                let card_id = card.map(|c| c.id.clone()).unwrap_or_default();
                CardVM {
                    // 手牌条件已满足的标记：只看我方，不满足 / 拿不准缺省
                    condition_met: self.condition_met_reason(&card_id),
                    card_id,
                    dbf_id: e.dbf_id,
                    name: card.map_or_else(|| format!("#{}", e.dbf_id), |c| c.name.clone()),
                    // Zilliax 一类：卡库里本体 0 费，真实费用是模块之和
                    cost: self
                        .attached_owner_cost(e.dbf_id)
                        .unwrap_or_else(|| card.map_or(0, |c| c.cost)),
                    rarity: card.and_then(|c| c.rarity.clone()),
                    initial: e.initial,
                    remaining: e.remaining,
                    premium: e.premium,
                    // 卡组面板的逐行口径（概率 / 联动 / 灰显……）由帧装配叠（`crate::deck_panel`）
                    ..CardVM::default()
                }
            })
            .collect();
        cards.sort_by(|a, b| {
            a.cost
                .cmp(&b.cost)
                .then_with(|| compare_card_name(&a.name, &b.name))
        });

        let mut created_cards: Vec<CreatedCardVM> = self
            .cs
            .created
            .iter()
            // '?'（隐藏洗入）并入 unknownCount 统一展示
            .filter(|(card_id, count)| **count > 0 && card_id.as_str() != "?")
            .map(|(card_id, count)| {
                let card = self.cards.get_by_alias(card_id);
                CreatedCardVM {
                    card_id: card_id.clone(),
                    name: card.map_or_else(|| card_id.clone(), |c| c.name.clone()),
                    cost: card.map_or(0, |c| c.cost),
                    count: *count,
                }
            })
            .collect();
        created_cards.sort_by(|a, b| {
            a.cost
                .cmp(&b.cost)
                .then_with(|| compare_card_name(&a.name, &b.name))
        });

        let sideboards: Vec<SideboardGroupVM> = self
            .sideboards
            .iter()
            // 并入牌库的备牌区（Beatrix）已在主列表里按条目记账，不再单列一组；
            // 未登记的主人不知道备牌怎样离开备牌区，剩余拿不准，不出分组
            .filter(|(owner_dbf, _)| {
                matches!(
                    self.sideboard_kind_of(**owner_dbf),
                    Some(SideboardKind::Separate | SideboardKind::Attached)
                )
            })
            .map(|(owner_dbf, card_map)| {
                let owner = self.cards.get_by_dbf(*owner_dbf);
                let kind = self.sideboard_kind_of(*owner_dbf);
                // 模块是主人一部分（Zilliax）：剩余跟随主人在牌库里的剩余，不等「单独打出」
                let follow_owner = (kind == Some(SideboardKind::Attached))
                    .then(|| self.deck.get(*owner_dbf).map(|e| e.remaining))
                    .flatten();
                let mut sb_cards: Vec<CardVM> = card_map
                    .iter()
                    .map(|(dbf, count)| {
                        let card = self.cards.get_by_dbf(*dbf);
                        let card_id = card.map(|c| c.id.clone()).unwrap_or_default();
                        CardVM {
                            card_id: card_id.clone(),
                            dbf_id: *dbf,
                            name: card.map_or_else(|| format!("#{dbf}"), |c| c.name.clone()),
                            cost: card.map_or(0, |c| c.cost),
                            rarity: card.and_then(|c| c.rarity.clone()),
                            initial: *count,
                            remaining: match follow_owner {
                                Some(owner_left) => (*count).min(owner_left.max(0)),
                                None => sideboard_remaining(
                                    *count,
                                    self.sideboard_taken(*owner_dbf, *dbf),
                                ),
                            },
                            premium: None,
                            ..CardVM::default()
                        }
                    })
                    .collect();
                sb_cards.sort_by(|a, b| {
                    a.cost
                        .cmp(&b.cost)
                        .then_with(|| compare_card_name(&a.name, &b.name))
                });
                SideboardGroupVM {
                    owner_card_id: owner.map(|c| c.id.clone()).unwrap_or_default(),
                    owner_name: owner.map_or_else(|| format!("#{owner_dbf}"), |c| c.name.clone()),
                    cards: sb_cards,
                }
            })
            .collect();

        let sum_remaining: i64 = cards.iter().map(|c| c.remaining).sum::<i64>()
            + created_cards.iter().map(|c| c.count).sum::<i64>();

        // 死亡骑士符文槽：各卡 runeCost 分量最大值（备牌区一并计入）
        let runes = {
            let (mut blood, mut frost, mut unholy) = (0, 0, 0);
            let mut acc = |rc: Option<crate::cards_db::RuneCost>| {
                if let Some(rc) = rc {
                    blood = blood.max(rc.blood);
                    frost = frost.max(rc.frost);
                    unholy = unholy.max(rc.unholy);
                }
            };
            for e in self.deck.values() {
                acc(self.cards.get_by_dbf(e.dbf_id).and_then(|c| c.rune_cost));
            }
            for card_map in self.sideboards.values() {
                for dbf in card_map.keys() {
                    acc(self.cards.get_by_dbf(*dbf).and_then(|c| c.rune_cost));
                }
            }
            (blood != 0 || frost != 0 || unholy != 0).then_some(DeckRunes {
                blood,
                frost,
                unholy,
            })
        };

        // 仅调度期物化：对局中且 turn≤1
        let mulligan_hand =
            if self.cs.game.in_game && self.cs.game.turn <= 1 && !self.cs.my_hand.is_empty() {
                let mut list: Vec<CardLiteVM> = self
                    .cs
                    .my_hand
                    .iter()
                    .filter(|(_, card_id)| !card_id.is_empty())
                    .map(|(eid, card_id)| {
                        let card = self.cards.get_by_alias(card_id);
                        CardLiteVM {
                            card_id: card_id.clone(),
                            name: card.map_or_else(|| card_id.clone(), |c| c.name.clone()),
                            cost: card.map_or(0, |c| c.cost),
                            pos: self.cs.entity_pos.get(eid).copied(),
                            ..CardLiteVM::default()
                        }
                    })
                    .collect();
                list.sort_by(|a, b| {
                    a.cost
                        .cmp(&b.cost)
                        .then_with(|| compare_card_name(&a.name, &b.name))
                });
                (!list.is_empty()).then_some(list)
            } else {
                None
            };

        let deck_known = self.visible_deck_cards(hm_contract::types::MatchSide::Me);
        let mut unknown_count = self.unknown_in_deck_count();
        if unknown_count > 0 && !deck_known.is_empty() {
            // The list and the entity ledger can describe the same copies.
            // Only a known entity beyond its face's listed count fills a gap.
            let mut listed = std::collections::HashMap::<&str, i64>::new();
            for row in &cards {
                *listed.entry(&row.card_id).or_default() += row.remaining;
            }
            for row in &created_cards {
                let face = self
                    .cards
                    .get_by_alias(&row.card_id)
                    .map_or(row.card_id.as_str(), |c| c.id.as_str());
                *listed.entry(face).or_default() += row.count;
            }
            for row in deck_known.iter().filter(|row| !row.card_id.is_empty()) {
                let face = self
                    .cards
                    .get_by_alias(&row.card_id)
                    .map_or(row.card_id.as_str(), |c| c.id.as_str());
                if let Some(count) = listed.get_mut(face).filter(|n| **n > 0) {
                    *count -= 1;
                } else {
                    unknown_count -= 1;
                    if unknown_count == 0 {
                        break;
                    }
                }
            }
        }
        Some(DeckVM {
            name: self.active_name.clone(),
            source: self.active_source,
            code: self.active_code.clone(),
            hero_dbf: self.active_hero_dbf.filter(|d| *d != 0),
            total_remaining: if self.cs.game.in_game || self.cs.game.result.is_some() {
                self.cs.counts.deck.mine
            } else {
                sum_remaining
            },
            hand_size: self.cs.counts.hand.mine,
            hand: if tracks_deck {
                self.own_hand_vms()
            } else {
                None
            },
            cards,
            created_cards,
            unknown_count,
            sideboards,
            // 我方牌库顶 / 底已知牌
            top_known: known_at_deck_edge(&deck_known, DeckPositionNamed::Top),
            bottom_known: known_at_deck_edge(&deck_known, DeckPositionNamed::Bottom),
            other_known: {
                let cards: Vec<_> = deck_known
                    .into_iter()
                    .filter(|card| !matches!(card.position, Some(DeckPosition::Named(_))))
                    .collect();
                (!cards.is_empty()).then_some(cards)
            },
            mulligan_hand,
            runes,
            record: None,
            // 匿名离库或新卡尚未完成扣账时，remaining 只是上界，不能显示精确抽牌概率。
            // 由当前挂账推导，身份补齐后自动恢复，不把暂时未知变成整局污染（判定在 `pools.rs`，
            // 与对手侧的 `OppVM.deckModelReliable` 口径不同、按侧各一个）。
            model_tainted: self.my_deck_model_tainted().then_some(true),
            // 联动键 / 概率列 / 来源注记由帧装配叠（`crate::deck_panel`）
            ..DeckVM::default()
        })
    }

    fn own_hand_vms(&self) -> Option<Vec<OwnHandCardVM>> {
        if !self.cs.game.in_game || self.cs.my_hand.is_empty() {
            return None;
        }
        let fires_targets = self.fires_of_zin_azshari_targets();
        let mut hand: Vec<_> = self
            .cs
            .my_hand
            .iter()
            .filter(|(entity, id)| !id.is_empty() && !self.cs.pending_hand_exits.contains(*entity))
            .map(|(&entity, card_id)| {
                let card = self.cards.get_by_alias(card_id);
                let base_cost = card.map(|c| c.cost).filter(|cost| *cost >= 0);
                let cost = self
                    .cs
                    .entity_cost
                    .get(&entity)
                    .copied()
                    .filter(|cost| *cost >= 0)
                    .map(|cost| self.observed_old_god_cost(MatchSide::Me, entity, card_id, cost))
                    .or_else(|| {
                        let reduction = self.old_god_cost_reduction(MatchSide::Me, card_id);
                        fires_targets
                            .contains(&entity)
                            .then_some(5)
                            .or(base_cost)
                            .map(|base| base.saturating_sub(reduction).max(0))
                    });
                OwnHandCardVM {
                    condition_met: match crate::card_id::strip_set_prefix(card_id) {
                        "WC_803" => self
                            .healed_this_turn(hm_contract::types::MatchSide::Me)
                            .then(|| hm_contract::presentation::UiText::key("cond.healedThisTurn")),
                        _ => self
                            .medivh_cost_condition(MatchSide::Me, card_id)
                            .map(hm_contract::presentation::UiText::key)
                            .or_else(|| self.condition_met_reason_at(card_id, Some(entity))),
                    },
                    entity_id: entity,
                    card_id: card_id.clone(),
                    name: card.map_or_else(
                        || card_id.clone(),
                        |c| {
                            self.assembled_name(entity, card_id, &c.name)
                                .unwrap_or_else(|| c.name.clone())
                        },
                    ),
                    cost,
                    base_cost: base_cost.filter(|base| Some(*base) != cost),
                    rarity: card.and_then(|c| c.rarity.clone()),
                    pos: self
                        .cs
                        .entity_pos
                        .get(&entity)
                        .copied()
                        .filter(|&pos| pos > 0),
                    creator_name: self.cs.history.my_hand_creator.get(&entity).map(|creator| {
                        self.cards
                            .get_by_alias(creator)
                            .map_or_else(|| creator.clone(), |c| c.name.clone())
                    }),
                    acquired: self
                        .cs
                        .my_hand_gained
                        .get(&entity)
                        .is_some_and(|card| card.card_id == *card_id)
                        .then_some(true),
                    forged: self.cs.forged_entities.contains(&entity).then_some(true),
                    temporary: self
                        .cs
                        .hand_temporary
                        .get(&entity)
                        .is_some_and(|state| state.active())
                        .then_some(true),
                }
            })
            .collect();
        hand.sort_by_key(|card| (card.pos.unwrap_or(i64::MAX), card.entity_id));
        (!hand.is_empty()).then_some(hand)
    }

    /// 从这一备牌区实际取出的张数，与主卡组出牌历史无关。
    pub(crate) fn sideboard_taken(&self, owner: i64, dbf: i64) -> i64 {
        self.cs
            .history
            .sideboard_taken
            .values()
            .filter(|origin| **origin == (owner, dbf))
            .count() as i64
    }

    pub(crate) fn note_sideboard_offers(
        &mut self,
        player_id: Option<i64>,
        source: Option<&str>,
        choices: &[crate::events::DiscoverChoice],
    ) {
        if player_id != Some(self.cs.my_player_id) {
            return;
        }
        let Some(owner) = source
            .and_then(|id| self.cards.get_by_alias(id))
            .map(|c| c.dbf_id)
            .filter(|owner| self.sideboard_kind_of(*owner) == Some(SideboardKind::Separate))
        else {
            return;
        };
        let Some(sideboard) = self.sideboards.get(&owner) else {
            return;
        };
        for choice in choices {
            if let Some(dbf) = self
                .cards
                .get_by_alias(&choice.card_id)
                .map(|c| c.dbf_id)
                .filter(|dbf| sideboard.contains_key(dbf))
            {
                self.cs
                    .history
                    .sideboard_offers
                    .insert(choice.entity_id, (owner, dbf));
            }
        }
        // Four pending sessions with three choices each cover delayed selection
        // lines without retaining cancelled offers forever.
        while self.cs.history.sideboard_offers.len() > 12 {
            self.cs.history.sideboard_offers.shift_remove_index(0);
        }
    }

    /// 牌库中身份未知的牌数。
    #[must_use]
    pub fn unknown_in_deck_count(&self) -> i64 {
        if !self.cs.game.in_game && self.cs.game.result.is_none() {
            return 0;
        }
        let mut known = 0;
        for e in self.deck.values() {
            known += e.remaining;
        }
        for (id, n) in &self.cs.created {
            if id != "?" {
                known += n;
            }
        }
        (self.cs.counts.deck.mine - known).max(0)
    }
}

#[cfg(test)]
mod tests {
    use super::{DecodedDeck, SideboardCard};
    use crate::test_support::scenario::{card, deck_code, empty, game, power};

    fn rules() -> crate::rules::RuleSet {
        let mut texts = indexmap::IndexMap::new();
        texts.insert(
            "deckModel.json".to_owned(),
            serde_json::json!({
                "schema": crate::rules::deck_model::SCHEMA,
                "sideboards": { "ETC_080": { "kind": "separate", "dbfId": 90749 } }
            })
            .to_string(),
        );
        crate::rules::RuleSet::from_texts(&texts)
    }

    fn groups(t: &crate::tracker::Tracker) -> Vec<(String, Vec<i64>)> {
        t.deck_vm()
            .expect("deck VM")
            .sideboards
            .iter()
            .map(|g| {
                (
                    g.owner_card_id.clone(),
                    g.cards.iter().map(|c| c.remaining).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn identified_deck_entities_do_not_also_appear_as_unknown_cards() {
        let mut t = empty(vec![card("A", 11, "MINION"), card("B", 12, "MINION")]);
        let _parser = game(&mut t, "20:A:1:DECK 21:A:1:DECK 22:B:1:DECK 23::1:DECK");
        for (entity, face) in [(20, "A"), (21, "A"), (22, "B")] {
            t.note_deck_known(
                entity,
                1,
                face,
                hm_contract::types::DeckKnownSource::Reveal,
                None,
            );
        }
        let view = t.deck_vm().expect("known deck entities");
        assert_eq!(view.total_remaining, 4);
        assert_eq!(view.other_known.as_ref().map(Vec::len), Some(3));
        assert_eq!(view.unknown_count, 1);

        t.cs.created.insert("A".into(), 1);
        assert_eq!(t.deck_vm().unwrap().unknown_count, 1);
        t.cs.created.insert("C".into(), 1);
        assert_eq!(t.deck_vm().unwrap().unknown_count, 0);
    }

    #[test]
    fn unregistered_sideboard_owner_has_no_group() {
        let sideboard = |owner| SideboardCard {
            card: 315,
            owner,
            count: 1,
        };
        let mut t = empty(vec![
            card("A", 11, "MINION"),
            card("ETC_080", 90749, "MINION"),
            card("NEW_OWNER", 500, "MINION"),
            card("CS2_029", 315, "SPELL"),
        ])
        .with_rules(Box::new(rules()));
        let code = deck_code(&DecodedDeck {
            heroes: vec![7],
            cards: vec![(11, 27), (90749, 1), (500, 1), (315, 1)],
            sideboards: vec![sideboard(90749), sideboard(500)],
            format: 2,
        });
        t.set_active_deck(&code).expect("bind");
        let mut p = game(&mut t, "40:CS2_029:1:DECK");
        let expected = vec![("ETC_080".to_owned(), vec![1])];
        assert_eq!(groups(&t), expected);

        power(
            &mut p,
            &mut t,
            "@40 z=HAND\n>PLAY 40 0\n@40 z=PLAY\n.",
            usize::MAX,
        );
        assert_eq!(
            groups(&t),
            expected,
            "main-deck copy played: separate group untouched, unregistered owner still hidden"
        );
    }
}
