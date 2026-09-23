//! `archive/electron-ts:src/main/trackerOpp.ts` 的机械翻译：对手卡组导入 / `oppVM`。
//!
//! 对手手牌与牌库的事件维护在 [`super::constructed`]；这里只读会话状态组装视图。

use crate::cards_db::CardData;
use crate::collate::compare_card_name;
use crate::markers::{
    clip_possible_cards, hand_buff_vms, mechanic_markers, mechanic_markers_from_pool,
    possible_pool_worth_showing, PossibleCardInput, MECHANIC_MARKER_MAX, POSSIBLE_POOL_MAX,
};
use crate::types::{
    CardVM, OppArchetypeVM, OppCardVM, OppGuessCardVM, OppHandCardVM, OppSummonedVM, OppVM,
    PossibleCardVM,
};

use super::model::{deck_known_vms, replay_deck_history, DeckEntry};
use super::{hand_age_rounds, Tracker};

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
        // 对局中导入：把本局已观测的对手牌库消耗立即结算进 remaining（T-05）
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
        self.fire_change();
        Ok(())
    }

    /// TS `clearOpponentDeck`。
    pub fn clear_opponent_deck(&mut self) {
        self.cs.opp_entries.clear();
        self.cs.opp_dbf_by_card_id.clear();
        self.cs.opp_deck_imported = false;
        self.fire_change();
    }

    /// TS `oppVM`。
    #[must_use]
    pub fn opp_vm(&self) -> OppVM {
        let mut played: Vec<OppCardVM> = self
            .cs
            .opp_played
            .iter()
            .map(|(card_id, count)| {
                let card = self.cards.get(card_id);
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
                    Some(c) => {
                        mechanic_markers(c.mechanics.as_deref().unwrap_or(&[]), MECHANIC_MARKER_MAX)
                    }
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
                        MECHANIC_MARKER_MAX,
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
                let pool = self
                    .possible_from_creator(rec.creator_card_id.as_deref(), rec.card_id.as_deref());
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
                let marks = match known_card {
                    Some(c) => {
                        mechanic_markers(c.mechanics.as_deref().unwrap_or(&[]), MECHANIC_MARKER_MAX)
                    }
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
                        MECHANIC_MARKER_MAX,
                    ),
                };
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
                    turn: rec.turn,
                    origin: rec.origin,
                    pos: self.cs.entity_pos.get(&rec.entity_id).copied(),
                    card_id: rec.card_id.clone(),
                    name: known_card.map(|c| c.name.clone()),
                    cost: known_card.map(|c| c.cost),
                    creator_card_id: rec.creator_card_id.clone(),
                    creator_name: rec
                        .creator_card_id
                        .as_deref()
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
                    }
                })
                .collect();
            deck.sort_by(|a, b| {
                a.cost
                    .cmp(&b.cost)
                    .then_with(|| compare_card_name(&a.name, &b.name))
            });
        }

        let hero_card = self.cs.heroes.get(&self.resolve_opp_pid(None));
        let klass = hero_card.and_then(|h| self.cards.class_of(h));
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
        });
        let guess = match (&arch_hit, self.cs.opp_deck_imported) {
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
            deck_known: deck_known_vms(&self.cs.opp_deck_known, &*self.cards),
            archetype,
            guess: guess.filter(|g| !g.is_empty()),
            history: None,
            // 本机「传说 → 组卡」表在 hm-app（WP-4D），由 `attach_arena_package_hints` 叠加
            arena_package_hints: None,
        }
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
