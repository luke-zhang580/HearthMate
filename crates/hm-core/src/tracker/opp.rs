//! 对手卡组导入 / `oppVM`。
//!
//! 对手手牌与牌库的事件维护在 [`super::constructed`]；这里只读会话状态组装视图。

use crate::collate::compare_card_name;
use crate::deckstring::{decode_deckstring, extract_deckstring};
use crate::markers::{hand_buff_vms, mechanic_markers, mechanic_markers_from_pool};
use hm_contract::types::{
    CardBuffVM, CardVM, MatchSide, OppArchetypeVM, OppCardVM, OppGuessCardVM, OppHandCardVM,
    OppSummonedVM, OppVM, PossibleCardVM,
};

use super::model::{replay_deck_history, DeckIndex};
use super::{hand_age_rounds, Tracker};

mod creator_pools;
#[cfg(test)]
#[path = "opp_tests.rs"]
mod tests;

fn possible_cards(pool: hm_contract::types::DynamicRelatedVM) -> Option<Vec<PossibleCardVM>> {
    let cards: Vec<_> = pool
        .cards
        .into_iter()
        .map(|c| PossibleCardVM {
            card_id: c.card_id,
            name: c.name,
            cost: c.cost,
            card_type: c.card_type,
            rarity: c.rarity,
            attack: c.attack,
            health: c.health,
            mechanics: c.mechanics,
            generation_cost: c.generation_cost,
            generation_discount: c.generation_discount,
            generation_stat_bonus: c.generation_stat_bonus,
            finale_bonus: c.finale_bonus,
        })
        .collect();
    (!cards.is_empty()).then_some(cards)
}

#[derive(Clone, Copy)]
pub(super) enum HandShift {
    Known(&'static str),
    Conflicting,
}

struct OppHandCostCtx<'a> {
    rec: &'a super::session::OppHandRec,
    card_id: Option<&'a str>,
    known_card: Option<&'a crate::cards_db::CardData>,
    creator: Option<&'a str>,
    public_choice: Option<&'a super::session::PublicHandChoice>,
    runic: Option<&'a super::elise::RunicDiscovery>,
    moon: Option<super::session::MoonBlessingBirth>,
    public_birth: Option<super::session::PublicHandBirth>,
    jade_birth: Option<super::session::PublicHandBirth>,
    discover_cost: Option<i64>,
    free_discover: bool,
    attack_pick: Option<crate::events::AttackPoolPick>,
    stat_source: Option<&'a str>,
    shifting: bool,
    transformed_spell: bool,
    recovered: bool,
    generated_discount: i64,
    replacement_cost: Option<i64>,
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
        let slot = self.cs.opp_hand.get(&entity);
        if let Some(change) = slot.and_then(|slot| slot.cost_transform) {
            return Some(HandShift::Known(change.effect.card_id()));
        }
        if slot.is_some_and(|slot| slot.alarashi_transform.is_some()) {
            return Some(HandShift::Known(crate::card_id::ALARASHI));
        }
        let mirror = slot
            .and_then(|slot| slot.mirror_form.as_deref())
            .map(|form| form.roll.effect.card_id());
        // 本次变形的来源可以在持续附魔出现前就已确认。仅有关键词附魔 e2 仍不足以认定变形。
        let imposter = slot
            .and_then(|slot| slot.imposter_form)
            .map(crate::events::HandImposter::card_id);
        let mut sources = self
            .cs
            .history
            .opp_hand_buffs
            .get(&entity)
            .into_iter()
            .flat_map(|buffs| buffs.values())
            .filter_map(|buff| HandShift::enchantment_source(buff))
            .chain(mirror)
            .chain(imposter);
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
        let generated_union;
        let opp_generated = if self.cs.history.opp_hidden_transformed.is_empty() {
            &self.cs.history.opp_deck_generated
        } else {
            generated_union = self
                .cs
                .history
                .opp_deck_generated
                .iter()
                .chain(self.cs.history.opp_hidden_transformed.iter())
                .copied()
                .collect();
            &generated_union
        };
        replay_deck_history(
            &self.cs.history.opp_deck_debited,
            opp_generated,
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
        let mut played: Vec<OppCardVM> = Vec::new();
        let make_opp_card = |card_id: &str,
                             count: i64,
                             tag: Option<hm_contract::deck_panel::MyOtherTag>,
                             into: Option<&str>|
         -> Option<OppCardVM> {
            if count <= 0 || card_id.is_empty() || card_id == "?" {
                return None;
            }
            let card = self.cards.get_by_alias(card_id);
            let into_card = into.and_then(|id| self.cards.get_by_alias(id));
            Some(OppCardVM {
                card_id: card_id.to_owned(),
                name: card.map_or_else(|| card_id.to_owned(), |c| c.name.clone()),
                cost: card.map_or(0, |c| c.cost),
                count,
                rarity: card.and_then(|c| c.rarity.clone()),
                premium: self.cs.history.opp_premium.get(card_id).copied(),
                tag,
                into_name: into
                    .map(|id| into_card.map_or_else(|| id.to_owned(), |c| c.name.clone())),
                into_card_id: into.map(str::to_owned),
            })
        };
        for (card_id, &total) in &self.cs.played.opp {
            let countered = self
                .cs
                .history
                .countered_played
                .opp
                .get(card_id)
                .copied()
                .unwrap_or(0);
            let normal = total.saturating_sub(countered);
            if let Some(row) = make_opp_card(card_id, normal, None, None) {
                played.push(row);
            }
            if let Some(row) = make_opp_card(
                card_id,
                countered,
                Some(hm_contract::deck_panel::MyOtherTag::Countered),
                None,
            ) {
                played.push(row);
            }
        }
        for entry in self.cs.history.grave.opp.values() {
            let tag = match entry.kind {
                hm_contract::types::GraveKind::Milled => {
                    Some(hm_contract::deck_panel::MyOtherTag::Burned)
                }
                hm_contract::types::GraveKind::Discarded => {
                    Some(hm_contract::deck_panel::MyOtherTag::Discarded)
                }
                hm_contract::types::GraveKind::Died => None,
            };
            if let Some(tag) = tag {
                if let Some(row) = make_opp_card(&entry.card_id, entry.count, Some(tag), None) {
                    played.push(row);
                }
            }
        }
        for ((orig, into), &cnt) in &self.cs.opp_transformed {
            if let Some(row) = make_opp_card(
                orig,
                cnt,
                Some(hm_contract::deck_panel::MyOtherTag::Transformed),
                Some(into),
            ) {
                played.push(row);
            }
        }
        for (cid, &cnt) in &self.cs.opp_stolen {
            if let Some(row) = make_opp_card(
                cid,
                cnt,
                Some(hm_contract::deck_panel::MyOtherTag::Stolen),
                None,
            ) {
                played.push(row);
            }
        }
        let tag_ord = |t: Option<hm_contract::deck_panel::MyOtherTag>| match t {
            None => 0_u8,
            Some(v) => (v as u8).saturating_add(1),
        };
        played.sort_by(|a, b| {
            tag_ord(a.tag)
                .cmp(&tag_ord(b.tag))
                .then_with(|| a.cost.cmp(&b.cost))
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

        let fires_targets = self.fires_of_zin_azshari_targets();
        let mut generated_discounts: std::collections::HashMap<i64, i64> =
            std::collections::HashMap::new();
        for &(target, delta) in self.cs.generated_hand_cost_enchants.values() {
            *generated_discounts.entry(target).or_default() += delta;
        }
        let mut hand: Vec<OppHandCardVM> = self
            .cs
            .opp_hand
            .values()
            .filter(|rec| !self.cs.pending_hand_exits.contains(&rec.entity_id))
            .map(|rec| {
                let generated_discount = generated_discounts
                    .get(&rec.entity_id)
                    .copied()
                    .unwrap_or_default();
                let replacement_cost = fires_targets.contains(&rec.entity_id).then_some(5);
                self.project_opp_hand_card(rec, generated_discount, replacement_cost)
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
            deck_known: self.visible_deck_cards(MatchSide::Opp),
            archetype,
            guess: guess.filter(|g| !g.is_empty()),
            history: None,
            // 本机「传说 → 组卡」表在 hm-app，由 `attach_arena_package_hints` 叠加
            arena_package_hints: None,
            // 竞技场 / 地下竞技场云端传说卡牌包反推
            arena_legendary_buckets: self.opp_arena_legendary_buckets(),
            // 导入卡组行的概率列开关要读设置，由帧装配叠（`crate::deck_panel`）
            odds_column: None,
        }
    }

    /// 实体是否属于「原本就生成/洗入对手牌库的牌」（`opp_deck_generated` 与 `opp_hidden_transformed` 彻底隔离，R17.5-04）。
    pub(super) fn is_opp_originally_generated(&self, entity_id: i64) -> bool {
        self.cs.history.opp_deck_generated.contains(&entity_id)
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
            .filter(|(eid, _)| !self.is_opp_originally_generated(**eid))
            .map(|(_, id)| id.as_str())
            .collect();
        original.extend(
            self.cs
                .history
                .deck_known
                .opp
                .iter()
                .filter(|(eid, entry)| {
                    !entry.post_transform && !self.is_opp_originally_generated(**eid)
                })
                .map(|(_, c)| c.card_id.as_str()),
        );
        original.extend(
            self.cs
                .opp_hand
                .values()
                .filter(|c| {
                    c.origin != hm_contract::types::OppHandOrigin::Created
                        && c.creator_card_id.is_none()
                        && !self.is_opp_originally_generated(c.entity_id)
                        && !self
                            .cs
                            .history
                            .opp_hidden_transformed
                            .contains(&c.entity_id)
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
        let Some(families) = self.rules.card_families() else {
            return Vec::new();
        };
        families
            .fabled_groups()
            .iter()
            .filter(|group| group.iter().any(|id| original.contains(id.as_str())))
            .flat_map(|group| group.iter().map(String::as_str))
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

    fn is_godfrey_returned_hand(
        &self,
        rec: &super::session::OppHandRec,
        drawer_card_id: Option<&String>,
    ) -> bool {
        rec.creator_card_id.as_deref() == Some(crate::card_id::GODFREY_ATLAS)
            || drawer_card_id.map(String::as_str) == Some(crate::card_id::GODFREY_ATLAS)
            || self
                .cs
                .entity_creator_id
                .get(&rec.entity_id)
                .is_some_and(|cid| self.cs.history.godfrey_burned_pool.contains_key(cid))
    }

    fn godfrey_returned_possible_cards(&self, entity_id: i64) -> Option<Vec<PossibleCardVM>> {
        let target_atlas = self
            .cs
            .entity_creator_id
            .get(&entity_id)
            .copied()
            .filter(|cid| self.cs.history.godfrey_burned_pool.contains_key(cid));
        let mut seen = indexmap::IndexSet::new();
        let mut cards = Vec::new();
        for (&atlas_eid, (ctrl, burned)) in &self.cs.history.godfrey_burned_pool {
            if *ctrl <= 0 || *ctrl == self.cs.my_player_id {
                continue;
            }
            if target_atlas.is_some_and(|want| want != atlas_eid) {
                continue;
            }
            let mut resolved_counts: std::collections::HashMap<&str, usize> =
                std::collections::HashMap::new();
            if let Some(resolved) = self.cs.history.godfrey_resolved_cards.get(&atlas_eid) {
                for cid in resolved.values() {
                    *resolved_counts.entry(cid.as_str()).or_default() += 1;
                }
            }
            for cid in burned.values() {
                if let Some(left) = resolved_counts.get_mut(cid.as_str()) {
                    if *left > 0 {
                        *left -= 1;
                        continue;
                    }
                }
                if !cid.is_empty() && seen.insert(cid.as_str()) {
                    if let Some(c) = self.cards.get_by_alias(cid) {
                        cards.push(PossibleCardVM {
                            card_id: c.id.clone(),
                            name: c.name.clone(),
                            cost: c.cost,
                            ..PossibleCardVM::default()
                        });
                    }
                }
            }
        }
        (!cards.is_empty()).then_some(cards)
    }

    fn project_opp_hand_card(
        &self,
        rec: &super::session::OppHandRec,
        generated_discount: i64,
        replacement_cost: Option<i64>,
    ) -> OppHandCardVM {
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
        let footsteps = self.footsteps_source(rec);
        let public_choice = rec.unchosen_options.as_deref().filter(|choice| {
            self.cs
                .displayed_hand_creators
                .get(&rec.entity_id)
                .is_none_or(|id| *id == choice.source)
        });
        let hand_choice = public_choice.filter(|choice| choice.paired_entity.is_none());
        // 即便缺少当前轮换或赛制信息，结算本身已足以锁定衍生来源。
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
            .filter(|id| {
                !private_draw
                    && (*id != crate::card_id::SAVORY_DEVIATE_DELIGHT
                        || self.confirmed_savory_deviate_replacement(rec))
            });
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
            public_birth
                .is_some_and(|(_, _, birth)| birth.health_payment_turn == Some(self.cs.game.turn))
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
        let creator = footsteps
            .or(raw_creator)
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
            .map(|state| state.active())
            .unwrap_or_else(|| {
                moon.is_some()
                    || creator.is_some_and(|id| {
                        if !self
                            .rules
                            .card_families()
                            .is_some_and(|families| families.is_temporary_hand_card_creator(id))
                        {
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
                                    && actor.action.as_ref().is_some_and(|action| {
                                        action.matches_temporary_source(id) && action.confirmed()
                                    })
                            })
                    })
            });
        let discover_cost = creator
            .filter(|id| crate::card_id::discovers_at_resolved_cost(id))
            .and_then(|id| self.confirmed_creator_pool_actor(rec, id)?.discover_cost);
        let free_discover = creator.filter(|id| self.confirmed_free_discover(rec, id));
        let transformed_spell =
            card_id.is_none() && raw_creator == Some(crate::card_id::YOGG_ASCENT);
        let ascent = rec.ascent.filter(|_| transformed_spell);
        let shatter = self.is_shatter_hand_card(rec, card_id);
        let pillar_pool = self.world_pillar_hand_pool(rec);
        let sideboard_creator = creator.filter(|id| self.confirmed_sideboard_creator(rec, id));
        let arena_sideboard_creator = sideboard_creator
            .and_then(|id| self.arena_sideboard_cards(id))
            .is_some();
        let live_creator_pool = pillar_pool.is_none()
            && card_id.is_none()
            && !recovered
            && !shatter
            && (arena_sideboard_creator
                || hand_copy.is_some()
                || creator
                    .and_then(|id| self.deck_discover_hand_evidence(rec.entity_id, id))
                    .is_some_and(|(snapshot, deck_source)| {
                        snapshot.is_some_and(|pool| {
                            deck_source.is_none_or(|source| {
                                pool.branches.as_ref().map_or(
                                    pool.pool_source == Some(source),
                                    |branches| {
                                        branches
                                            .iter()
                                            .any(|branch| branch.pool_source == Some(source))
                                    },
                                )
                            })
                        })
                    })
                || public_birth.is_some_and(|(_, _, birth)| {
                    matches!(
                        birth.effect,
                        crate::card_id::PublicHandEffect::Assembly {
                            selected_half: Some(_)
                        }
                    )
                })
                || (self.supports_opponent_creator_pool()
                    && (footsteps.is_some_and(|_| rec.generation_hero.class.is_some())
                        || ascent.is_some_and(|cost| cost.preview_cost.is_some())
                        || runic.is_some_and(|pick| pick.hero.class.is_some())
                        || moon.is_some_and(|birth| {
                            birth.remaining_mana.is_some() && birth.imbue.is_some()
                        })
                        || public_birth.is_some_and(|(actor, _, birth)| {
                            use crate::card_id::PublicHandEffect::*;
                            match birth.effect {
                                OnyxiaMinion => matches!(birth.script_value, Some(2 | 4 | 8)),
                                SinestraSpell | Assembly { .. } | BreakoutSpell => {
                                    actor.hero.class.is_some()
                                }
                                MerithraDiscount | FabledBundle(_) | FranticForgerSpell { .. } => {
                                    true
                                }
                                AmalgamTribe => {
                                    actor.hero.class.is_some()
                                        && birth
                                            .target_dbf
                                            .and_then(|dbf| self.cards.get_by_dbf(dbf))
                                            .and_then(|card| card.races.as_ref())
                                            .is_some_and(|races| !races.is_empty())
                                }
                                Fixed
                                | SizedCopy { .. }
                                | DefeatedMinionCopy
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
                            || self
                                .confirmed_creator_pool_actor(rec, id)
                                .is_some_and(|actor| {
                                    matches!(
                                        actor.action,
                                        Some(super::session::CreatorPoolAction::Play(_))
                                    ) && actor.hero.class.is_some()
                                }))
                        && (!crate::card_id::is_deck_generation_source(id)
                            || self.confirmed_creator_pool_actor(rec, id).is_some())
                        && (crate::card_id::strip_set_prefix(id) != crate::card_id::MERCH_SELLER
                            || self
                                .confirmed_creator_pool_actor(rec, id)
                                .is_some_and(|actor| {
                                    matches!(
                                        actor.action,
                                        Some(super::session::CreatorPoolAction::Trigger(_))
                                    )
                                }))
                        && (!crate::card_id::discovers_at_resolved_cost(id)
                            || discover_cost.is_some())
                        && (id != crate::card_id::SANDS_OF_TIME
                            || self
                                .confirmed_creator_pool_actor(rec, id)
                                .is_some_and(|actor| actor.sands_of_time_rewound.is_some()))
                        && (!(self.is_opp_deck_gen_pool(id) || self.is_died_gen_pool(id))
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
                            || crate::card_id::strip_set_prefix(id) == crate::card_id::GALLYWIX_COIN
                    },
                ));
        // 界面看到的创建者：附魔 / 衍生换成显示父卡（卡名、卡图锚点按它取）；
        // 候选与时间之沙的门槛仍按日志里的原始创建者查
        let creator_id = self.display_creator(
            footsteps
                .or(attack_pick.map(|pick| pick.creator))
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
                        || sideboard_creator == Some(*id)
                        || *id == crate::card_id::TRANSMOGRIFIER
                        || rec.generation_action.is_some_and(|(source, _)| {
                            self.cs.displayed_hand_creators.get(&rec.entity_id) == Some(&source)
                        })
                        || discover_cost.is_some()
                        || free_discover.is_some()
                        || *id == crate::card_id::SCION_OF_INSIGHT
                        || (rec.origin == hm_contract::types::OppHandOrigin::Created
                            && !self.rules.unreliable_creator(id)
                            && !self.rules.copies_deck_at_setup(id)
                            && !matches!(
                                self.rules.sideboard_kind(Some(id), 0),
                                Some(crate::rules::deck_model::SideboardKind::Merge { .. })
                            ))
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
                    ..PossibleCardVM::default()
                })
                .collect();
            (!cards.is_empty()).then_some(cards)
        } else if let Some(pair) = pillar_pool {
            possible_cards(pair)
        } else if card_id.is_none() && self.is_godfrey_returned_hand(rec, drawer_card_id) {
            self.godfrey_returned_possible_cards(rec.entity_id)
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
        } else if let Some(candidates) = rec
            .played_draw_candidates
            .as_deref()
            .filter(|_| drawer_card_id.is_some())
        {
            let cards: Vec<_> = candidates
                .iter()
                .filter_map(|id| self.cards.get_by_alias(id))
                .map(|card| PossibleCardVM {
                    card_id: card.id.clone(),
                    name: card.name.clone(),
                    cost: card.cost,
                    ..PossibleCardVM::default()
                })
                .collect();
            (!cards.is_empty()).then_some(cards)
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
            self.conflux_future_candidate(rec.entity_id).or_else(|| {
                let fallback_creator = raw_creator.or_else(|| {
                    displayed.filter(|_| rec.origin == hm_contract::types::OppHandOrigin::Created)
                });
                if fallback_creator.is_some_and(|id| {
                    self.excludes_hand_product_pool(id, rec.entity_id)
                        || !self.created_candidates_allowed(rec.entity_id, Some(id))
                }) {
                    None
                } else {
                    self.possible_from_creator(fallback_creator, rec.card_id.as_deref())
                }
            })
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
        let hand_buff_type = (card_id.is_none() && !rec.forged_in_hand)
            .then(|| self.opp_hand_buff_target_type(rec.entity_id))
            .flatten();
        if let Some(req_type) = hand_buff_type.as_deref() {
            pool = pool.and_then(|mut candidates| {
                candidates.retain(|card| {
                    self.cards
                        .get_by_alias(&card.card_id)
                        .is_some_and(|data| data.card_type.as_deref() == Some(req_type))
                });
                (!candidates.is_empty()).then_some(candidates)
            });
        }
        // Firestone 19.5.14 `removeShatterCardsFromHandPool`：对手未知手牌无 `SHATTERED` 标签时排除 `SHATTER` 牌，
        // 但允许 `canEnterHandCombined: true` 来源（如 `CATA_202` 窃取的力量）豁免。
        if card_id.is_none() && !shatter && !self.creator_allows_combined_shatter(creator) {
            pool = pool.and_then(|mut candidates| {
                candidates.retain(|card| !self.card_has_shatter_mechanic(&card.card_id));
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
        let jade_birth = public_birth.map(|(_, _, birth)| birth).filter(|birth| {
            matches!(
                birth.effect,
                crate::card_id::PublicHandEffect::JadeGuardians { .. }
            )
        });
        let stat_source = creator.and_then(|id| self.generated_stats_source(rec, id));
        let madness_pick =
            attack_pick.filter(|pick| pick.creator == crate::card_id::ELEMENTAL_OF_MADNESS);
        let (total_cost_delta, generation_cost, display_cost) =
            self.resolve_opp_hand_cost(OppHandCostCtx {
                rec,
                card_id,
                known_card,
                creator,
                public_choice,
                runic,
                moon,
                public_birth: public_birth.map(|(_, _, birth)| birth),
                jade_birth,
                discover_cost,
                free_discover: free_discover.is_some(),
                attack_pick,
                stat_source,
                shifting: shifting.is_some(),
                transformed_spell,
                recovered,
                generated_discount,
                replacement_cost,
            });
        let icebelt_type = rec.icebelt_draw.and_then(|draw| match draw {
            super::session::IcebeltDraw::PublicType(kind) if card_id.is_none() => {
                Some(kind.to_owned())
            }
            _ => None,
        });
        let draw_type = icebelt_type.or_else(|| {
            if card_id.is_some() || rec.forged_in_hand || rec.cost_transform.is_some() {
                return None;
            }
            self.ordered_draw_type(rec).map(str::to_owned).or_else(|| {
                (rec.origin == hm_contract::types::OppHandOrigin::Drawn)
                    .then_some(drawer_card_id)
                    .flatten()
                    .and_then(|id| self.rules.draw_pool_of(id))
                    .and_then(|filter| self.single_draw_pool_type_with_db(filter))
                    .map(str::to_owned)
            })
        });
        let creation = creator
            .filter(|_| card_id.is_none() && !coin && !rec.opening_coin)
            .and_then(|id| self.confirmed_hand_creation_filter(rec, id, live_creator_pool));
        let printed_product = creator
            .filter(|_| {
                card_id.is_none()
                    && !coin
                    && !rec.opening_coin
                    && !recovered
                    && shifting.is_none()
                    && !transformed_spell
                    && !rec.forged_in_hand
                    && rec.cost_transform.is_none()
            })
            .and_then(|id| self.fixed_cost_hand_product(rec, id));
        let creation = creation.or(printed_product);
        let hand_buff_type =
            (card_id.is_none() && shifting.is_none() && !transformed_spell && !rec.forged_in_hand)
                .then_some(hand_buff_type)
                .flatten();
        let known_card_type = if let Some(effect) = shifting {
            effect
                .source()
                .and_then(|source| self.rules.gen_pool_of(source))
                .and_then(Self::single_creation_type)
                .map(str::to_owned)
        } else if (footsteps.is_some() || arena_sideboard_creator) && card_id.is_none() {
            Some("MINION".to_owned())
        } else if draw_type.is_some() {
            draw_type
        } else if transformed_spell || (card_id.is_none() && breakout_spell) {
            Some("SPELL".into())
        } else if matches!(stat_source, Some("YOG_511" | "TLC_516")) {
            Some("WEAPON".into())
        } else if card_id.is_none() && (stat_source.is_some() || jade_birth.is_some()) {
            Some("MINION".into())
        } else {
            creation
                .and_then(|filter| self.single_creation_type_with_db(filter))
                .map(str::to_owned)
                .or(hand_buff_type)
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
                    rec.mirror_form
                        .as_ref()
                        .is_some_and(|form| form.roll.effect == mirror && form.candidates.is_some())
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
                            || self.arena_sideboard_cards(id).is_some()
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
        let transformed_printed_cost = rec
            .imposter_form
            .map(crate::events::HandImposter::card_id)
            .filter(|source| shifting.and_then(HandShift::source) == Some(*source))
            .and_then(|source| self.rules.gen_pool_of(source)?.cost);
        OppHandCardVM {
            cost_delta: total_cost_delta,
            generation_cost: rec
                .cost_transform
                .and_then(|change| change.previous_cost)
                .or_else(|| ascent.and_then(|cost| cost.observed))
                .or(generation_cost),
            discovered_printed_cost: free_discover
                .and_then(|id| self.rules.gen_pool_of(id)?.cost)
                .or_else(|| madness_pick.and_then(|pick| pick.attack))
                .or_else(|| ivory.filter(|pick| !pick.at_least).map(|pick| pick.amount))
                .or_else(|| {
                    creator
                        .filter(|id| *id == crate::card_id::GRACE_OF_THE_HIGHFATHER)
                        .and(discover_cost)
                }),
            generated_printed_cost: printed_product.and_then(|filter| filter.cost),
            minimum_discovered_cost: ivory.filter(|pick| pick.at_least).map(|pick| pick.amount),
            previous_printed_cost: ascent.and_then(|cost| cost.printed),
            transformed_printed_cost,
            generation_stats: match stat_source {
                Some("TOY_046") => Some([7, 7]),
                Some("JAIL_448") => Some([1, 1]),
                _ => None,
            },
            generation_stat_bonus: trust_fall
                .map(|p| p.bonus)
                .or_else(|| {
                    card_id
                        .filter(|id| crate::card_id::strip_set_prefix(id) == "TLC_829t")
                        .and_then(|_| {
                            let s1 = self
                                .cs
                                .script_data_num1
                                .get(&rec.entity_id)
                                .copied()
                                .filter(|&n| n > 0);
                            let s2 = self
                                .cs
                                .script_data_num2
                                .get(&rec.entity_id)
                                .copied()
                                .filter(|&n| n > 0);
                            s1.zip(s2)
                                .map(|(a, h)| [a, h])
                                .or_else(|| self.cs.stored_hand_stats.get(&rec.entity_id).copied())
                        })
                })
                .or(match stat_source {
                    Some("ETC_083") => Some([1, 2]),
                    Some("YOG_511") => Some([1, 1]),
                    Some("TLC_516") => Some([2, 0]),
                    source => source.and_then(|id| {
                        crate::card_id::discover_stat_bonus(id, self.cs.meta.build_number)
                    }),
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
                .and_then(|filter| self.single_creation_rarity_with_db(filter)),
            icebelt_draw: icebelt_hint,
            scion_runes: (creator == Some(crate::card_id::SCION_OF_INSIGHT)
                && rec.scion_runes != 0
                && shifting.is_none()
                && !rec.forged_in_hand
                && self.supports_opponent_creator_pool())
            .then_some(rec.scion_runes),
            cheese_summon_cost: card_id
                .filter(|id| *id == crate::card_id::DELICIOUS_CHEESE)
                .and_then(|_| self.cheese_held_cost(rec.entity_id)),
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
            cost: display_cost,
            creator_name: creator_id
                .as_deref()
                .and_then(|id| self.cards.get_by_alias(id))
                .map(|c| c.name.clone()),
            creator_transformed: (creator_id.as_deref() == Some("DRG_092")).then_some(true),
            hidden_name_key: transformed_printed_cost.and_then(|_| {
                match shifting.and_then(HandShift::source) {
                    Some("WON_026") => Some("overlay.poisonousHandMinion".to_owned()),
                    Some("WON_039") => Some("overlay.spellDamageHandMinion".to_owned()),
                    Some("WON_077") => Some("overlay.stealthHandMinion".to_owned()),
                    _ => None,
                }
            }),
            cost_kind: match shifting.and_then(HandShift::source) {
                Some("TTN_485" | "RLK_545") => {
                    Some(hm_contract::types::OppHandCostKind::CostTransform)
                }
                _ if creator_id.as_deref() == Some("BE_009t3") => {
                    Some(hm_contract::types::OppHandCostKind::PreTransform)
                }
                _ => None,
            },
            dredged: rec.dredged.then_some(true),
            sequence_info: self.opp_hand_sequence_info(rec),
            creator_card_id: creator_id,
            drawer_card_id: self.display_creator(drawer_card_id.map(String::as_str)),
            drawer_name: self
                .display_creator(drawer_card_id.map(String::as_str))
                .as_deref()
                .and_then(|id| self.cards.get_by_alias(id))
                .map(|c| c.name.clone()),
            turns_in_hand: (turns > 0).then_some(turns),
            forged: (rec.forged_in_hand || self.cs.forged_entities.contains(&rec.entity_id))
                .then_some(true),
            stolen: self
                .cs
                .history
                .stolen_hand
                .contains(&rec.entity_id)
                .then_some(true),
            possible_cards: pool,
            shifting_source_card_id: shifting.and_then(HandShift::source).map(str::to_owned),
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
                .and_then(|choice| {
                    self.cards
                        .get_by_alias(footsteps.unwrap_or(&choice.source_card))
                })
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
            immolate_turns: self.immolate_turns_for(rec.entity_id, true),
            stat_change: card_id.and_then(|cid| self.hand_stat_change(rec.entity_id, cid)),
            source_kind: if recovered && !self.cs.history.stolen_hand.contains(&rec.entity_id) {
                hm_contract::opp_panel::OppHandSource::Recovered
            } else {
                hm_contract::opp_panel::OppHandSource::default()
            },
            // 来源 / 已知 / 久持 / 入手回合由下面排好序后的 `decorate_opp_hand` 补
            ..OppHandCardVM::default()
        }
    }

    pub(in crate::tracker) fn opp_hand_buff_target_type(&self, entity_id: i64) -> Option<String> {
        self.cs
            .history
            .opp_hand_buffs
            .get(&entity_id)
            .and_then(|m| {
                m.values()
                    .find_map(|enchant_id| self.rules.hand_buff_target_type(enchant_id))
            })
            .or_else(|| {
                self.cs
                    .history
                    .opp_hand_buff_sources
                    .get(&entity_id)?
                    .iter()
                    .find_map(|source_id| self.rules.hand_buff_target_type(source_id))
            })
            .map(str::to_owned)
    }

    fn resolve_opp_hand_cost(
        &self,
        ctx: OppHandCostCtx<'_>,
    ) -> (Option<i64>, Option<i64>, Option<i64>) {
        let OppHandCostCtx {
            rec,
            card_id,
            known_card,
            creator,
            public_choice,
            runic,
            moon,
            public_birth,
            jade_birth,
            discover_cost,
            free_discover,
            attack_pick,
            stat_source,
            shifting,
            transformed_spell,
            recovered,
            generated_discount,
            replacement_cost,
        } = ctx;
        // 已确认的生成减费及入手后费用修正，负数表示减费。
        let mother_cost_delta = self.opp_hand_cost_delta(rec.entity_id);
        let caster_discount = creator.and_then(|source| {
            let source_id = crate::card_id::strip_set_prefix(source);
            let in_effect =
                crate::card_id::discounts_only_casters_gift(source_id, self.cs.meta.build_number)
                    || source_id == crate::card_id::ALTER_TIME
                    || crate::card_id::planted_evidence_discount_active(
                        source_id,
                        rec.turn,
                        self.cs.game.turn,
                    );
            (in_effect
                && self
                    .confirmed_creator_pool_actor(rec, source)
                    .is_some_and(|actor| actor.side == MatchSide::Opp))
            .then_some(-2)
        });
        let cost_unknown = self.cs.opp_hand_cost_unknown.contains(&rec.entity_id);
        let observed_cost = self
            .cs
            .entity_cost
            .get(&rec.entity_id)
            .copied()
            .map(|cost| {
                let base = card_id.map_or(cost, |id| {
                    self.observed_old_god_cost(MatchSide::Opp, rec.entity_id, id, cost)
                });
                let post_mother = mother_cost_delta.map_or(0, |cur| {
                    let at_read = self
                        .cs
                        .history
                        .old_god_cost_reads
                        .get(&rec.entity_id)
                        .filter(|read| read.cost == cost && read.controller != self.cs.my_player_id)
                        .map_or(0, |read| read.mother_delta);
                    cur.saturating_sub(at_read)
                });
                base.saturating_add(post_mother).max(0)
            });
        let old_god_reduction = card_id
            .filter(|_| observed_cost.is_none())
            .map_or(0, |id| self.old_god_cost_reduction(MatchSide::Opp, id));
        let product_price = creator
            .map(|id| self.confirmed_product_price(rec, id))
            .unwrap_or_default();
        let total_cost_delta = if cost_unknown {
            None
        } else {
            let creation_delta = if rec.pending_discount_source.is_none() {
                rec.creation_cost_delta
                    .or_else(|| product_price.discount().map(|amount| -amount))
                    .or_else(|| public_choice.and_then(|choice| choice.cost_delta))
                    .or(runic.map(|pick| pick.discount))
                    .or_else(|| moon.and_then(|birth| birth.imbue).map(|imbue| -imbue))
                    .or_else(|| {
                        let birth = public_birth?;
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
            let total = mother_cost_delta
                .unwrap_or_default()
                .saturating_add(creation_delta)
                .saturating_add(generated_discount)
                .saturating_add(rec.tutor_draw_cost_delta.unwrap_or_default())
                .saturating_sub(old_god_reduction);
            (total != 0).then_some(total)
        };
        let karov_copy = stat_source == Some("JAIL_448");
        let madness_pick =
            attack_pick.filter(|pick| pick.creator == crate::card_id::ELEMENTAL_OF_MADNESS);
        let free_this_turn =
            madness_pick.is_some() && rec.turn > 0 && rec.turn == self.cs.game.turn;
        let priced_at_one = karov_copy
            || attack_pick
                .is_some_and(|pick| pick.creator == crate::card_id::ALAKIR_LORD_OF_STORMS)
            || product_price.fixed_one()
            || creator.is_some_and(|id| {
                self.rules
                    .card_families()
                    .is_some_and(|f| f.preserves_one_cost_copy(id))
            });
        let time_102_cost = creator
            .filter(|id| crate::card_id::strip_set_prefix(id) == "TIME_102")
            .and_then(|id| {
                let confirmed = self
                    .confirmed_creator_pool_actor(rec, id)
                    .is_some_and(|actor| actor.side == MatchSide::Opp);
                (confirmed || rec.generation_action.is_some()).then_some(8)
            });
        // `generation_cost` 与展示 `cost` 共用的统一优先级。
        let generation_cost = replacement_cost
            .or_else(|| {
                creator
                    .filter(|id| crate::card_id::discovers_at_remaining_mana(id))
                    .and(discover_cost)
            })
            .or((free_discover || free_this_turn || rec.reload_fully_reduced).then_some(0))
            .or(priced_at_one.then_some(1))
            .or_else(|| public_birth.and_then(|birth| birth.generation_cost))
            .or(time_102_cost);
        if rec.tutor_draw_cost_delta.is_some() {
            // 卡牌印刷费用不能确立抽牌前的未知费用。
            return (total_cost_delta, generation_cost, observed_cost);
        }
        let display_cost = observed_cost
            .or_else(|| {
                if cost_unknown {
                    return None;
                }
                let base = if let Some(cost) = replacement_cost {
                    cost
                } else if jade_birth.and_then(|birth| birth.generation_cost).is_some() {
                    8
                } else if priced_at_one && (known_card.is_some() || total_cost_delta.is_some()) {
                    1
                } else if time_102_cost.is_some()
                    || free_discover
                    || free_this_turn
                    || rec.reload_fully_reduced
                {
                    generation_cost?
                } else if total_cost_delta.is_some()
                    && rec.cost_transform.is_none()
                    && !shifting
                    && !transformed_spell
                    && !rec.forged_in_hand
                {
                    known_card
                        .filter(|card| card.id != crate::card_id::ARCHAEDAS_HAMMER)?
                        .cost
                } else if card_id.is_none()
                    && rec.cost_transform.is_none()
                    && !shifting
                    && !transformed_spell
                    && !rec.forged_in_hand
                    && !recovered
                {
                    rec.tutor_draw_cost?
                } else {
                    return None;
                };
                Some(
                    base.saturating_add(total_cost_delta.unwrap_or_default())
                        .max(0),
                )
            })
            .or_else(|| {
                // 战锤的费用取自其内部封存的法术。
                known_card
                    .filter(|card| !priced_at_one && card.id != crate::card_id::ARCHAEDAS_HAMMER)
                    .map(|card| {
                        if old_god_reduction > 0 {
                            card.cost.saturating_sub(old_god_reduction).max(0)
                        } else {
                            card.cost
                        }
                    })
            });
        (total_cost_delta, generation_cost, display_cost)
    }

    pub(super) fn footsteps_source(
        &self,
        hand: &super::session::OppHandRec,
    ) -> Option<&'static str> {
        let carrier = hand.footsteps_carrier?.0.get();
        self.cs
            .displayed_hand_creators
            .get(&hand.entity_id)
            .is_none_or(|&id| id == carrier)
            .then_some(crate::card_id::FOLLOW_THE_FOOTSTEPS)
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
            ..PossibleCardVM::default()
        }])
    }

    fn opp_hand_sequence_info(&self, rec: &super::session::OppHandRec) -> Option<String> {
        let has_live_link = rec
            .card_copy_links
            .iter()
            .any(|id| self.cs.opp_hand.contains_key(id));
        if !has_live_link {
            return None;
        }
        let min_id = rec
            .card_copy_links
            .iter()
            .copied()
            .filter(|id| self.cs.opp_hand.contains_key(id))
            .chain(std::iter::once(rec.entity_id))
            .min()
            .unwrap_or(rec.entity_id);
        let mut group_roots: Vec<i64> = self
            .cs
            .opp_hand
            .values()
            .filter(|r| {
                r.card_copy_links
                    .iter()
                    .any(|id| self.cs.opp_hand.contains_key(id))
            })
            .map(|r| {
                r.card_copy_links
                    .iter()
                    .copied()
                    .filter(|id| self.cs.opp_hand.contains_key(id))
                    .chain(std::iter::once(r.entity_id))
                    .min()
                    .unwrap_or(r.entity_id)
            })
            .collect();
        group_roots.sort_unstable();
        group_roots.dedup();
        let idx = group_roots.iter().position(|&id| id == min_id)?;
        Some(format!("={}", idx + 1))
    }
}
