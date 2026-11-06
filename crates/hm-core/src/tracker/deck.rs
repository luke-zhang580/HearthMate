//! `archive/electron-ts:src/main/trackerDeck.ts` 的机械翻译：卡组绑定 / 备牌区 / 品质 / `deckVM`。

use indexmap::IndexMap;

use crate::collate::compare_card_name;
use crate::rules::deck_model::SideboardKind;
use crate::types::{
    CardLiteVM, CardVM, CreatedCardVM, DeckPositionNamed, DeckRunes, DeckSource, DeckVM,
    OwnHandCardVM, SideboardGroupVM,
};

use super::model::{deck_known_vms, known_at_deck_edge, replay_deck_history, sideboard_remaining};
use super::{hand_age_rounds, DeckCandidate, Tracker};

/// 卡组码解码结果（TS `deckstring.decodeDeckstring` 的返回）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DecodedDeck {
    pub heroes: Vec<i64>,
    /// `(dbfId, count)`，保序。
    pub cards: Vec<(i64, i64)>,
    pub sideboards: Vec<SideboardCard>,
    pub format: i64,
}

/// 备牌区一条（TS `{ card, owner, count }`）。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SideboardCard {
    pub card: i64,
    pub owner: i64,
    pub count: i64,
}

/// 卡组码编解码（`archive/electron-ts:src/main/deckstring.ts` 被 tracker 用到的那一面）。
///
/// 实现是 [`super::deckstring_impl`]（包着 [`crate::deckstring`]）；这里只声明接缝。
pub trait DeckstringCodec: Send + Sync {
    /// TS `extractDeckstring(text)`：从粘贴文本里抠出卡组码。
    fn extract(&self, text: &str) -> Option<String>;
    /// TS `decodeDeckstring(code)`；非法码返回 `Err`（TS 抛异常）。
    fn decode(&self, code: &str) -> Result<DecodedDeck, String>;
}

/// 无卡组码支持：任何文本都抠不出码，任何码都解不开。
#[derive(Debug, Default, Clone, Copy)]
pub struct NoDeckstring;

impl DeckstringCodec for NoDeckstring {
    fn extract(&self, _text: &str) -> Option<String> {
        None
    }
    fn decode(&self, _code: &str) -> Result<DecodedDeck, String> {
        Err("deckstring codec not installed".into())
    }
}

impl Tracker {
    /// 自动检测候选（TS `autoCandidate`）。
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

    /// 手动导入卡组码（TS `importDeck`）；成功返回 `Ok(())`。
    pub fn set_active_deck(&mut self, text: &str) -> Result<(), &'static str> {
        let Some(code) = self.deckstring.extract(text) else {
            return Err("invalid");
        };
        self.manual_code = Some(code);
        self.manual_baseline_seq = self.auto_candidate().map_or(0, |c| c.seq);
        self.apply_active_deck();
        self.fire_change();
        Ok(())
    }

    /// TS `clearManualDeck`。
    pub fn clear_manual_deck(&mut self) {
        self.manual_code = None;
        self.apply_active_deck();
        self.fire_change();
    }

    /// TS `applyActiveDeck`。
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
        self.active_code = code.clone();
        self.active_name = name.clone();
        self.active_source = source;
        self.active_hero_dbf = None;
        self.deck.clear();
        self.sideboards.clear();
        self.sideboard_joined.clear();
        let Some(code) = code else {
            self.active_quality_key = String::new();
            return;
        };
        self.active_quality_key = match (source, auto.as_ref().and_then(|a| a.deck_id.clone())) {
            (DeckSource::Auto, Some(deck_id)) => format!("id:{deck_id}"),
            _ => format!("code:{code}"),
        };
        let decoded = self.deckstring.decode(&code);
        let Ok(def) = decoded else {
            // 解码失败不再静默（T-18）：坏码直接解绑
            self.active_code = None;
            self.active_source = DeckSource::None;
            self.active_quality_key = String::new();
            self.active_hero_dbf = None;
            self.deck.clear();
            self.sideboards.clear();
            self.sideboard_joined.clear();
            return;
        };
        // 英雄 dbf 只在这里解码一次（T-07）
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
        // 备牌区类型（deckModel.json，B2-02）：Commander Beatrix 的复制组卡时就进牌库，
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
        if let Some(stored) = self.quality.get(&self.active_quality_key) {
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

    /// 备牌区主人的类型（`deckModel.json`，B2-02 / B2-18）：卡库里查得到主人就按卡牌 id，
    /// 否则按 dbf（规则表里登记了主人的 dbfId）。
    pub(crate) fn sideboard_kind_of(&self, owner_dbf: i64) -> Option<SideboardKind> {
        let owner_id = self.cards.get_by_dbf(owner_dbf).map(|c| c.id.clone());
        self.rules.sideboard_kind(owner_id.as_deref(), owner_dbf)
    }

    /// 「模块是主人一部分」的备牌区（Zilliax Deluxe 3000，B2-18）：主人的费用取备牌区各卡费用之和
    /// （外观款 0 费不影响）。不是这种主人 / 备牌区为空时返回 `None`。
    /// 求和口径与组卡器载入卡组码共用 [`crate::rules::deck_model::attached_owner_cost`]（NEW-core-data-04）。
    fn attached_owner_cost(&self, owner_dbf: i64) -> Option<i64> {
        if self.sideboard_kind_of(owner_dbf) != Some(SideboardKind::Attached) {
            return None;
        }
        let parts = self.sideboards.get(&owner_dbf)?;
        crate::rules::deck_model::attached_owner_cost(
            parts.iter().map(|(dbf, n)| (*dbf, *n)),
            |dbf| self.cards.get_by_dbf(dbf).map(|c| c.cost),
        )
    }

    /// 过了调度：开局把自己拆掉的牌（`deckModel.json` 的 `consumedAtStart`，B2-16）剩余归零。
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

    /// 乱斗的卡组绑定守卫（TS `dropStaleBrawlDeck`）。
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
        self.active_code = None;
        self.active_name = String::new();
        self.active_source = DeckSource::None;
        self.active_quality_key = String::new();
        self.active_hero_dbf = None;
        self.deck.clear();
        self.sideboards.clear();
        self.sideboard_joined.clear();
    }

    /// TS `recomputeRemainingFromHistory`（T-05）。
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
            &self.cs.my_played,
            &self.cs.my_grave,
            &hand_from_deck,
            |card_id, n| debits.push((card_id.to_string(), n)),
        );
        for (card_id, n) in debits {
            if let Some(e) = self.deck.entry_of_mut(&*self.cards, &card_id) {
                e.remaining = (e.remaining - n).max(0);
            }
        }
    }

    /// TS `deckVM`。
    #[must_use]
    pub fn deck_vm(&self) -> Option<DeckVM> {
        let has_live_hand = self.cs.game.in_game
            && (!self.cs.my_hand.is_empty() || !self.cs.my_secret_cards.is_empty());
        if self.active_source == DeckSource::None && self.deck.is_empty() && !has_live_hand {
            return None;
        }
        let mut cards: Vec<CardVM> = self
            .deck
            .values()
            .map(|e| {
                let card = self.cards.get_by_dbf(e.dbf_id);
                CardVM {
                    card_id: card.map(|c| c.id.clone()).unwrap_or_default(),
                    dbf_id: Some(e.dbf_id),
                    name: card.map_or_else(|| format!("#{}", e.dbf_id), |c| c.name.clone()),
                    // Zilliax 一类：卡库里本体 0 费，真实费用是模块之和（B2-18）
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
            // 并入牌库的备牌区（Beatrix）已在主列表里按条目记账，不再单列一组（B2-02）；
            // 未登记的主人不知道备牌怎样离开备牌区，剩余拿不准，不出分组（U-7）
            .filter(|(owner_dbf, _)| {
                matches!(
                    self.sideboard_kind_of(**owner_dbf),
                    Some(SideboardKind::Separate | SideboardKind::Attached)
                )
            })
            .map(|(owner_dbf, card_map)| {
                let owner = self.cards.get_by_dbf(*owner_dbf);
                let kind = self.sideboard_kind_of(*owner_dbf);
                // 模块是主人一部分（Zilliax）：剩余跟随主人在牌库里的剩余，不等「单独打出」（B2-18）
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
                            dbf_id: Some(*dbf),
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

        let hand = self.own_hand_vms();

        let deck_known =
            deck_known_vms(&self.cs.my_deck_known, &*self.cards, self.cs.counts.my_deck);

        Some(DeckVM {
            name: self.active_name.clone(),
            source: self.active_source,
            code: self.active_code.clone(),
            hero_dbf: self.active_hero_dbf.filter(|d| *d != 0),
            total_remaining: if self.cs.game.in_game || self.cs.game.result.is_some() {
                self.cs.counts.my_deck
            } else {
                sum_remaining
            },
            hand_size: self.cs.counts.my_hand,
            cards,
            created_cards,
            unknown_count: self.unknown_in_deck_count(),
            sideboards,
            // 我方牌库顶 / 底已知牌（L4）
            top_known: known_at_deck_edge(&deck_known, DeckPositionNamed::Top),
            bottom_known: known_at_deck_edge(&deck_known, DeckPositionNamed::Bottom),
            mulligan_hand,
            hand,
            runes,
            record: None,
            // 匿名离库或新卡尚未完成扣账时，remaining 只是上界，不能显示精确抽牌概率。
            // 由当前挂账推导，身份补齐后自动恢复，不把暂时未知变成整局污染。
            model_tainted: (self.cs.my_deck_model_tainted
                || self.cs.pending_deck_exit.values().any(|p| p.mine)
                || !self.cs.my_unresolved_draws.is_empty())
            .then_some(true),
            // 联动键 / 概率列 / 来源注记由帧装配叠（`crate::deck_panel`，WASM 批 4 O-01）
            ..DeckVM::default()
        })
    }

    /// 手牌的牌面关键词经实体标签覆盖后的列表。只知道一部分时不给：只列已知的会被读成全部。
    fn own_hand_keywords(
        &self,
        entity_id: i64,
        card: Option<&crate::cards_db::CardData>,
    ) -> Option<Vec<crate::types::UiText>> {
        if self.cs.keywords_unlisted(entity_id) {
            return None;
        }
        let values = self.cs.entity_keywords.get(&entity_id);
        let mut marks = crate::markers::mechanic_markers(
            card.and_then(|c| c.mechanics.as_deref())
                .unwrap_or_default(),
            crate::types::TRACKED_MECHANICS.len(),
        );
        if self.assembled_halves(entity_id).is_some() {
            marks.clear();
        }
        crate::markers::apply_keyword_overrides(&mut marks, values);
        let labels = crate::markers::keyword_labels(&marks, values);
        (!labels.is_empty()).then_some(labels)
    }

    /// `DeckVM.hand`：我方当前手牌逐张（TS 939437e 之前的 `currentHand` 块）。
    ///
    /// 条件是「对局中且手牌非空」——不再要求 `turn > 1`：调度舞台也要能按手牌高亮
    /// （`mulligan_hand` 是同一批牌的轻量形状，两者并存，各自的消费方不同）。
    fn own_hand_vms(&self) -> Option<Vec<OwnHandCardVM>> {
        if !self.cs.game.in_game || self.cs.my_hand.is_empty() {
            return None;
        }
        let mut list: Vec<OwnHandCardVM> = Vec::new();
        for (eid, card_id) in &self.cs.my_hand {
            if card_id.is_empty() {
                continue;
            }
            let card = self.cards.get_by_alias(card_id);
            let base_cost = card.map(|c| c.cost);
            // 手牌 COST 标签优先；没有标签就用卡库费用（都没有按 0）
            let cost = self
                .cs
                .entity_cost
                .get(eid)
                .copied()
                .or(base_cost)
                .unwrap_or(0);
            let mut item = OwnHandCardVM {
                entity_id: Some(*eid),
                card_id: card_id.clone(),
                name: card.map_or_else(
                    || card_id.clone(),
                    |c| {
                        self.assembled_name(*eid, card_id, &c.name)
                            .unwrap_or_else(|| c.name.clone())
                    },
                ),
                cost,
                pos: self.cs.entity_pos.get(eid).copied(),
                assemble: self.assembled_text(*eid, card_id),
                ..OwnHandCardVM::default()
            };
            item.keywords = self.own_hand_keywords(*eid, card);
            // 来源提示：获得（发现/偷取/复制/生成/卡组码外）、创建者、减费、入手回合、锻造、偷取
            if base_cost.is_some_and(|b| b != cost) {
                item.base_cost = base_cost;
            }
            if self.cs.my_hand_gained.contains_key(eid) {
                item.gained = Some(true);
            }
            if let Some(creator) = self.cs.my_hand_creator.get(eid) {
                item.creator_card_id = Some(creator.clone());
                if let Some(c) = self.cards.get_by_alias(creator) {
                    item.creator_name = Some(c.name.clone());
                }
            }
            let enter = self.cs.my_hand_enter_turn.get(eid).copied();
            // 调度期入手记 0（Firestone 的「M」标），其余按记录到的回合
            item.turn = enter.map(|e| if e.from_mulligan { 0 } else { e.turn });
            // 单位是游戏回合，不是 TURN 半回合（见 `super::hand_age_rounds`）。
            // 调度期入手也按入手 TURN 算（F6）：真实日志里 `TURN=1` 早于起手发牌，调度期
            // 入手 TURN 恒为 1；入手时 TURN 还是 0 的（合成日志）由 `hand_age_rounds` 退到标签
            let turns = hand_age_rounds(
                self.cs.game.turn,
                enter.map(|e| e.turn),
                self.cs.turns_in_hand.get(eid).copied(),
            );
            if turns > 0 {
                item.turns_in_hand = Some(turns);
            }
            if self.cs.forged_entities.contains(eid) {
                item.forged = Some(true);
            }
            if self.cs.my_stolen_hand.contains(eid) {
                item.stolen = Some(true);
            }
            list.push(item);
        }
        list.sort_by(|a, b| {
            a.pos
                .unwrap_or(99)
                .cmp(&b.pos.unwrap_or(99))
                .then_with(|| a.cost.cmp(&b.cost))
                .then_with(|| compare_card_name(&a.name, &b.name))
        });
        (!list.is_empty()).then_some(list)
    }

    /// 从这一备牌区实际取出的张数，与主卡组出牌历史无关。
    pub(crate) fn sideboard_taken(&self, owner: i64, dbf: i64) -> i64 {
        self.cs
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
                    .sideboard_offers
                    .insert(choice.entity_id, (owner, dbf));
            }
        }
        // Four pending sessions with three choices each cover delayed selection
        // lines without retaining cancelled offers forever.
        while self.cs.sideboard_offers.len() > 12 {
            self.cs.sideboard_offers.shift_remove_index(0);
        }
    }

    /// 牌库中身份未知的牌数（TS `unknownInDeckCount`）。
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
        (self.cs.counts.my_deck - known).max(0)
    }

    /// 只读遍历视图（TS `get entries()`）。
    #[must_use]
    pub fn entries(&self) -> &IndexMap<i64, super::model::DeckEntry> {
        self.deck.entries()
    }
}

#[cfg(test)]
mod tests {
    use super::{DeckstringCodec, DecodedDeck, SideboardCard};
    use crate::test_support::scenario::{card, empty, played, ready};

    struct FakeCodec(DecodedDeck);

    impl DeckstringCodec for FakeCodec {
        fn extract(&self, text: &str) -> Option<String> {
            Some(text.to_owned())
        }
        fn decode(&self, _code: &str) -> Result<DecodedDeck, String> {
            Ok(self.0.clone())
        }
    }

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
        t.deckstring = Box::new(FakeCodec(DecodedDeck {
            heroes: vec![7],
            cards: vec![(11, 27), (90749, 1), (500, 1), (315, 1)],
            sideboards: vec![sideboard(90749), sideboard(500)],
            format: 2,
        }));
        t.set_active_deck("code").expect("bind");
        let mut t = ready(t);
        let expected = vec![("ETC_080".to_owned(), vec![1])];
        assert_eq!(groups(&t), expected);

        t.feed_power_events(&[played(40, "CS2_029", 1, "PLAY")], false, true);
        assert_eq!(
            groups(&t),
            expected,
            "main-deck copy played: separate group untouched, unregistered owner still hidden"
        );
    }
}
