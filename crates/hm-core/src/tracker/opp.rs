//! `archive/electron-ts:src/main/trackerOpp.ts` 的机械翻译：对手卡组导入 / `oppVM`。
//!
//! 对手手牌与牌库的事件维护在 [`super::constructed`]；这里只读会话状态组装视图。

use indexmap::IndexMap;

use crate::cards_db::CardData;
use crate::collate::compare_card_name;
use crate::markers::{
    clip_possible_cards, hand_buff_vms, mechanic_markers, mechanic_markers_from_pool,
    possible_pool_worth_showing, PossibleCardInput, POSSIBLE_POOL_MAX, TRACKED_MECHANICS,
};
use crate::types::{
    CardVM, OppArchetypeVM, OppCardVM, OppGuessCardVM, OppHandCardVM, OppSummonedVM, OppVM,
    PossibleCardVM,
};

use super::model::{deck_known_vms, replay_deck_history, DeckEntry};
use super::{hand_age_rounds, Tracker};

/// 未读到法力上限标签时的默认值（可打出性提示不计过载 / 减费）。
const OPP_MANA_CAP: i64 = 10;

impl Tracker {
    /// 导入对手卡组码（TS `importOpponentDeck`）；失败返回 `Err("invalid")`。
    pub fn import_opponent_deck(&mut self, text: &str) -> Result<(), &'static str> {
        let Some(code) = self.deckstring.extract(text) else {
            return Err("invalid");
        };
        let Ok(def) = self.deckstring.decode(&code) else {
            return Err("invalid");
        };
        self.cs.opp_entries.clear();
        self.cs.opp_dbf_by_card_id.clear();
        for (dbf, count) in &def.cards {
            match self.cs.opp_entries.get_mut(dbf) {
                Some(cur) => {
                    cur.initial += count;
                    cur.remaining += count;
                }
                None => {
                    self.cs.opp_entries.insert(
                        *dbf,
                        DeckEntry {
                            dbf_id: *dbf,
                            initial: *count,
                            remaining: *count,
                            premium: None,
                        },
                    );
                }
            }
        }
        // 备牌区并入牌库（Commander Beatrix 的 10 张复制，B2-02）：与我方同口径按主牌条目记账
        for sb in &def.sideboards {
            let owner_id = self.cards.get_by_dbf(sb.owner).map(|c| c.id.clone());
            let Some(crate::rules::deck_model::SideboardKind::Merge { copies }) =
                self.rules.sideboard_kind(owner_id.as_deref(), sb.owner)
            else {
                continue;
            };
            let n = sb.count.saturating_mul(copies);
            match self.cs.opp_entries.get_mut(&sb.card) {
                Some(cur) => {
                    cur.initial += n;
                    cur.remaining += n;
                }
                None => {
                    self.cs.opp_entries.insert(
                        sb.card,
                        DeckEntry {
                            dbf_id: sb.card,
                            initial: n,
                            remaining: n,
                            premium: None,
                        },
                    );
                }
            }
        }
        self.cs.opp_deck_imported = true;
        self.opp_deck_revision = self.opp_deck_revision.wrapping_add(1);
        self.debit_opp_deck_history();
        self.fire_change();
        Ok(())
    }

    /// TS `clearOpponentDeck`。
    pub fn clear_opponent_deck(&mut self) {
        self.cs.opp_entries.clear();
        self.cs.opp_dbf_by_card_id.clear();
        self.cs.opp_deck_imported = false;
        self.opp_deck_revision = self.opp_deck_revision.wrapping_add(1);
        self.fire_change();
    }

    /// 回溯恢复时沿用检查点之后用户导入（或清除）的卡组：条目照旧，剩余按恢复后的历史重算。
    pub(super) fn reapply_opponent_deck(
        &mut self,
        mut entries: IndexMap<i64, DeckEntry>,
        imported: bool,
    ) {
        for e in entries.values_mut() {
            e.remaining = e.initial;
        }
        self.cs.opp_entries = entries;
        self.cs.opp_dbf_by_card_id.clear();
        self.cs.opp_deck_imported = imported;
        if imported {
            self.debit_opp_deck_history();
        }
    }

    /// 对局中导入：把本局已观测的对手牌库消耗立即结算进 remaining（T-05）。
    fn debit_opp_deck_history(&mut self) {
        let hand_from_deck: Vec<String> = self
            .cs
            .opp_hand
            .values()
            .filter(|rec| rec.origin == crate::types::OppHandOrigin::Drawn)
            .filter_map(|rec| rec.card_id.clone())
            .collect();
        let mut debits: Vec<(String, i64)> = Vec::new();
        replay_deck_history(
            &self.cs.opp_deck_debited,
            &self.cs.opp_deck_generated,
            &self.cs.opp_deck_origin,
            &self.cs.opp_played,
            &self.cs.opp_grave,
            &hand_from_deck,
            |card_id, n| debits.push((card_id.to_string(), n)),
        );
        for (card_id, n) in debits {
            for _ in 0..n {
                self.opp_dec_remaining(&card_id);
            }
        }
    }

    /// TS `oppVM`。
    ///
    /// 战棋局一律给空的 `OppVM`（NEW-core-data-02）：战棋没有构筑意义上的「对手」（L-21），日志里通常只有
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
            .opp_played
            .iter()
            .map(|(card_id, count)| {
                let card = self.cards.get_by_alias(card_id);
                OppCardVM {
                    card_id: card_id.clone(),
                    name: card.map_or_else(|| card_id.clone(), |c| c.name.clone()),
                    cost: card.map_or(0, |c| c.cost),
                    count: *count,
                    premium: self.cs.opp_premium.get(card_id).copied(),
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
            .opp_summoned
            .iter()
            .map(|(card_id, s)| {
                let card = self.cards.get_by_alias(card_id);
                let creator = s
                    .creator_card_id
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
                    Some(c) => mechanic_markers(
                        c.mechanics.as_deref().unwrap_or(&[]),
                        TRACKED_MECHANICS.len(),
                    ),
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
                        TRACKED_MECHANICS.len(),
                    ),
                };
                OppSummonedVM {
                    card_id: card_id.clone(),
                    name: card.map_or_else(|| card_id.clone(), |c| c.name.clone()),
                    cost: card.map_or(0, |c| c.cost),
                    count: s.count,
                    creator_name: creator.map(|c| c.name.clone()),
                    creator_card_id: s.creator_card_id.clone(),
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
                let known_card = rec
                    .card_id
                    .as_deref()
                    .and_then(|id| self.cards.get_by_alias(id));
                // 身份已确定的手牌没有其它候选；关联卡的其它衍生物不是这张牌的可能身份。
                let pool = if rec.opening_coin
                    || rec.card_id.as_deref().is_some_and(|id| !id.is_empty())
                {
                    None
                } else {
                    self.possible_from_creator(
                        rec.creator_card_id.as_deref(),
                        rec.card_id.as_deref(),
                    )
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
                    Some(c) => mechanic_markers(
                        c.mechanics.as_deref().unwrap_or(&[]),
                        TRACKED_MECHANICS.len(),
                    ),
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
                        TRACKED_MECHANICS.len(),
                    ),
                };
                if self.assembled_halves(rec.entity_id).is_some() {
                    marks.clear();
                }
                crate::markers::apply_keyword_overrides(
                    &mut marks,
                    self.cs.entity_keywords.get(&rec.entity_id),
                );
                let buffs = hand_buff_vms(
                    self.cs.opp_hand_buffs.get(&rec.entity_id),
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
                OppHandCardVM {
                    assemble: rec
                        .card_id
                        .as_deref()
                        .and_then(|id| self.assembled_text(rec.entity_id, id)),
                    entity_id: Some(rec.entity_id),
                    turn: rec.turn,
                    origin: rec.origin,
                    opening_coin: rec.opening_coin.then_some(true),
                    pos: self.cs.entity_pos.get(&rec.entity_id).copied(),
                    card_id: rec.card_id.clone(),
                    // 拼装随从组出「基础名 · 拼入名」（F1-01）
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
                    creator_card_id: rec.creator_card_id.clone(),
                    creator_name: rec
                        .creator_card_id
                        .as_deref()
                        .and_then(|id| self.cards.get_by_alias(id))
                        .map(|c| c.name.clone()),
                    drawer_card_id: self.cs.entity_drawers.get(&rec.entity_id).cloned(),
                    drawer_name: self
                        .cs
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
                    stolen: self.cs.stolen_hand.contains(&rec.entity_id).then_some(true),
                    possible_cards: pool,
                    gift: gift.then_some(true),
                    markers: (!marks.is_empty()).then_some(marks),
                    buffs: (!buffs.is_empty()).then_some(buffs),
                    pool_key,
                    prepared: self
                        .cs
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
        // WASM 批 4 O-02：来源 / 已知 / 久持 / 入手回合的宿主口径
        crate::game_view::decorate_opp_hand(&mut hand);

        let mut deck: Vec<CardVM> = Vec::new();
        if self.cs.opp_deck_imported {
            deck = self
                .cs
                .opp_entries
                .values()
                .map(|e| {
                    let card = self.cards.get_by_dbf(e.dbf_id);
                    CardVM {
                        card_id: card.map(|c| c.id.clone()).unwrap_or_default(),
                        dbf_id: Some(e.dbf_id),
                        name: card.map_or_else(|| format!("#{}", e.dbf_id), |c| c.name.clone()),
                        cost: card.map_or(0, |c| c.cost),
                        rarity: card.and_then(|c| c.rarity.clone()),
                        initial: e.initial,
                        remaining: e.remaining,
                        premium: None,
                        // 抽牌概率 / 灰显由帧装配叠（`crate::deck_panel`，WASM 批 4 O-01）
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
        // TS：`getSettings().lang.toLowerCase().startsWith('zh') ? 'zh' : 'en'`
        let lang = match self.settings.lang {
            crate::types::Lang::ZhCn => "zh",
            crate::types::Lang::EnUs => "en",
        };
        let played_ids: Vec<String> = self.cs.opp_played.keys().cloned().collect();
        let arch_hit = self
            .archetypes
            .as_ref()
            .and_then(|db| db.match_archetype(klass.as_deref(), &played_ids, lang));
        let archetype = arch_hit.as_ref().map(|h| OppArchetypeVM {
            name: h.name.clone(),
            matched_count: h.matched_count,
            confidence: h.confidence,
            ambiguous: h.ambiguous.then_some(true),
            history_games: (!h.guess.is_empty() && h.history_games > 0).then_some(h.history_games),
            cloud_key: h.cloud_key.clone(),
            // 云端环境胜率读云统计分片，由宿主帧装配叠上（`hm_core::opp_panel::cloud_wr_of`）
            cloud_wr: None,
        });
        let mut guess = match (&arch_hit, self.cs.opp_deck_imported) {
            // WP-4A / F1-09：宿主给了逐张推测就用它（带概率，界面标「推测」）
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
        if !self.cs.opp_deck_imported {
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
        let imported_remaining: i64 = deck.iter().map(|c| c.remaining).sum();
        let deck_model_reliable = self.cs.opp_deck_imported
            && !self.cs.opp_deck_model_tainted
            && imported_remaining == self.cs.counts.opp_deck
            && !self.cs.pending_deck_exit.values().any(|p| !p.mine);

        OppVM {
            klass,
            name: self.cs.opp_name.clone(),
            hand_size: self.cs.counts.opp_hand,
            deck_count: self.cs.counts.opp_deck,
            played,
            summoned,
            hand,
            mulligan_count: self.cs.mulligan_count,
            deck,
            deck_imported: self.cs.opp_deck_imported,
            deck_model_reliable,
            // 对手牌库里身份已知的牌（L3）
            deck_known: deck_known_vms(
                &self.cs.opp_deck_known,
                &*self.cards,
                self.cs.counts.opp_deck,
            ),
            archetype,
            guess: guess.filter(|g| !g.is_empty()),
            history: None,
            // 本机「传说 → 组卡」表在 hm-app（WP-4D），由 `attach_arena_package_hints` 叠加
            arena_package_hints: None,
            // 导入卡组行的概率列开关要读设置，由帧装配叠（`crate::deck_panel`，r14）
            odds_column: None,
        }
    }

    /// 从现有来源账本推导，重连沿用同一份证据，不另存第二套推测状态。
    /// 生成牌不会证明整组在原始牌库；已公开成员不再预测（HDT eb19fab1）。
    fn opp_fabled_guesses(&self) -> Vec<OppGuessCardVM> {
        use indexmap::IndexSet;
        let mut original: IndexSet<&str> = self
            .cs
            .opp_deck_origin
            .iter()
            .filter(|(eid, _)| !self.cs.opp_deck_generated.contains(*eid))
            .map(|(_, id)| id.as_str())
            .collect();
        original.extend(
            self.cs
                .opp_deck_known
                .iter()
                .filter(|(eid, _)| !self.cs.opp_deck_generated.contains(*eid))
                .map(|(_, c)| c.card_id.as_str()),
        );
        original.extend(
            self.cs
                .opp_hand
                .values()
                .filter(|c| {
                    c.origin != crate::types::OppHandOrigin::Created
                        && c.creator_card_id.is_none()
                        && !self.cs.opp_deck_generated.contains(&c.entity_id)
                })
                .filter_map(|c| c.card_id.as_deref()),
        );
        let mut seen = original.clone();
        seen.extend(self.cs.opp_deck_origin.values().map(String::as_str));
        seen.extend(self.cs.opp_deck_known.values().map(|c| c.card_id.as_str()));
        seen.extend(self.cs.opp_played.keys().map(String::as_str));
        seen.extend(self.cs.opp_summoned.keys().map(String::as_str));
        seen.extend(self.cs.opp_grave.values().map(|c| c.card_id.as_str()));
        seen.extend(
            self.cs
                .opp_hand
                .values()
                .filter_map(|c| c.card_id.as_deref()),
        );
        let next_mana = self.opp_next_turn_mana();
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
                unplayable: next_mana.is_some_and(|m| card.cost > m).then_some(true),
                ..OppGuessCardVM::default()
            })
            .collect()
    }

    /// 逐张推测 → 视图（WP-4A / F1-09）。卡库查不到的非核心牌丢掉（多半是生成 / 衍生牌的 id）；
    /// 未见的牌带概率，并按基础费用标出对手下回合打不出的（DeckPredictor 的可打出性提示）。
    fn opp_guess_cards(&self, guess: &[super::ArchetypeGuessCard]) -> Vec<OppGuessCardVM> {
        let next_mana = self.opp_next_turn_mana();
        guess
            .iter()
            .filter_map(|g| {
                let card = self.cards.get_by_alias(&g.card_id);
                if card.is_none() && !g.core {
                    return None;
                }
                let cost = card.map_or(0, |x| x.cost);
                Some(OppGuessCardVM {
                    card_id: card.map_or_else(|| g.card_id.clone(), |x| x.id.clone()),
                    name: card.map_or_else(|| g.card_id.clone(), |x| x.name.clone()),
                    cost,
                    seen: g.seen,
                    prob: (!g.seen).then_some(g.prob),
                    core: g.core.then_some(true),
                    unplayable: (!g.seen && card.is_some() && next_mana.is_some_and(|m| cost > m))
                        .then_some(true),
                    ..OppGuessCardVM::default()
                })
            })
            .collect()
    }

    /// 对手下回合法力：当前 RESOURCES + 1，受实际 MAXRESOURCES 限制；缺少资源信息时未知。
    fn opp_next_turn_mana(&self) -> Option<i64> {
        if self.bg.bg_mode {
            return None;
        }
        let opp = self.resolve_opp_pid(None);
        let mana = *self.cs.mana.get(&opp)?;
        let cap = self
            .cs
            .max_resources
            .get(&opp)
            .copied()
            .unwrap_or_else(|| OPP_MANA_CAP.max(mana))
            .max(0);
        Some(mana.saturating_add(1).clamp(0, cap))
    }

    /// TS `possibleFromCreator`。
    fn possible_from_creator(
        &self,
        creator_card_id: Option<&str>,
        known_card_id: Option<&str>,
    ) -> Option<Vec<PossibleCardVM>> {
        let mut tokens: Vec<CardData> = Vec::new();
        if let Some(creator) = creator_card_id {
            tokens.extend(self.cards.related_groups_of(creator).tokens);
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
        // `markers::clip_possible_cards` 取 `PossibleCardInput` 并由调用方传定序器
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
        let pool = clip_possible_cards(&inputs, POSSIBLE_POOL_MAX, compare_card_name);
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

/// WP-4A / F1-09：`oppVM.guess` 的逐张推测。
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
    fn guess_carries_probability_and_playability() {
        let hit = ArchetypeHit {
            name: "快攻猎".into(),
            matched_count: 2,
            confidence: Some(0.5),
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
        assert_eq!(a.unplayable, None, "2 费：下回合 4 费打得出");
        let b = &guess[1];
        assert_eq!(b.core, None, "历史学到的非核心牌");
        assert_eq!(b.unplayable, Some(true), "7 费 > 下回合 4 费");
        assert_eq!(guess[2].unplayable, None, "卡库查不到费用的不判可打出性");
        let c = &guess[3];
        assert!(c.seen);
        assert_eq!(c.prob, None, "已见的牌不给概率");
        assert_eq!(c.unplayable, None);
    }

    /// IR-G3-01：`OppVM.archetype` 透传宿主给的云端胜率表键，显示名本地化不影响它。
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
        assert!(guess
            .iter()
            .all(|c| c.prob.is_none() && c.unplayable.is_none()));
        assert!(guess[0].seen && !guess[1].seen);
    }
}
