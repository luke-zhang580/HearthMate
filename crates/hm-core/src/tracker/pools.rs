//! `src/main/trackerPools.ts` 的机械翻译：`graveVM` 入口 + `dynamicRelated`。
//!
//! # 本波覆盖的 `dynamicRelated` 分支
//!
//! TS 的分派顺序是：备牌区 → REV_246 → 机制池（`poolKindOf`）→ 牌库加成
//! （`deckAffectOf`）→ 生成池（`genPoolOf`）→ Oracle（`oracleOf`）。
//! 本波落地第 1、2、3、6 支；第 4、5 支的入参是 `DeckAffectRule` / `GenPoolFilter`，
//! 形状属 W1-rules（理由见 [`super::rules_api`]），[`Tracker::dynamic_related`]
//! 在那两处直接跳过。
//!
//! **已知语义差异**：同时命中「牌库加成 / 生成池」与「Oracle」的卡，本波会落到
//! Oracle 支而不是提前 `return`。`dynamicRelated` 不在 `vm.json` 的比对面里
//! （金标只比 11 个 VM 键），不影响本波对拍；波次 2 接上规则层即消失。

use crate::card_id::strip_set_prefix;
use crate::collate::compare_card_name;
use crate::types::{CardLiteVM, DynamicRelatedKind, DynamicRelatedVM, GraveVM, OracleKind};

use super::related::{fizzle_hand_preview, oracle_cards_from_ids, sort_gen_pool};
use super::rules_api::PoolKind;
use super::views::{grave_vm_from, mechanic_pool_cards};
use super::Tracker;

impl Tracker {
    /// TS `PoolOps.graveVM`。
    #[must_use]
    pub fn grave_vm(&self) -> Option<GraveVM> {
        grave_vm_from(&self.cs.my_grave, &self.cs.opp_grave, &*self.cards)
    }

    /// TS `poolByKind`（穷尽分派）。
    fn pool_by_kind(&self, kind: PoolKind) -> Vec<crate::cards_db::CardData> {
        let cards = &*self.cards;
        let grave = &self.cs.my_grave;
        match kind {
            PoolKind::Resurrect => mechanic_pool_cards(grave, cards, &|_| true),
            PoolKind::Deathrattle => {
                mechanic_pool_cards(grave, cards, &|c| c.has_mechanic("DEATHRATTLE"))
            }
            PoolKind::Murloc => mechanic_pool_cards(grave, cards, &|c| c.has_race("MURLOC")),
            PoolKind::Mech => mechanic_pool_cards(grave, cards, &|c| {
                c.has_race("MECHANICAL") || c.has_race("MECH")
            }),
            PoolKind::Taunt => mechanic_pool_cards(grave, cards, &|c| c.has_mechanic("TAUNT")),
        }
    }

    /// 对局相关的动态关联（卡图弹层；TS `dynamicRelated`）。
    #[must_use]
    pub fn dynamic_related(&self, card_id: &str) -> Option<DynamicRelatedVM> {
        let card = self.cards.get(card_id);
        if let Some(card) = card {
            // 备牌区主人（乐队经理 ETC / 千变机甲）→ 组进去的牌
            let mut owner_dbf = (card.dbf_id != 0 && self.sideboards.contains_key(&card.dbf_id))
                .then_some(card.dbf_id);
            if owner_dbf.is_none() {
                // 变体按剥前缀后的基础 id 兜底；不按名字（C-21）
                let base = strip_set_prefix(&card.id).to_string();
                for dbf in self.sideboards.keys() {
                    if self
                        .cards
                        .get_by_dbf(*dbf)
                        .is_some_and(|c| strip_set_prefix(&c.id) == base)
                    {
                        owner_dbf = Some(*dbf);
                        break;
                    }
                }
            }
            if let Some(owner_dbf) = owner_dbf {
                let mut cards: Vec<crate::cards_db::CardData> = self
                    .sideboards
                    .get(&owner_dbf)
                    .map(|m| {
                        m.keys()
                            .filter_map(|dbf| self.cards.get_by_dbf(*dbf).cloned())
                            .collect()
                    })
                    .unwrap_or_default();
                cards = sort_gen_pool(cards);
                return Some(DynamicRelatedVM {
                    kind: DynamicRelatedKind::Sideboard,
                    cards: cards.iter().map(|c| c.to_lite()).collect(),
                    ..DynamicRelatedVM::default()
                });
            }
        }
        let base_id = strip_set_prefix(card_id);
        if base_id == "REV_246" {
            // 神秘访客：来源确定的敌方复制 + 异职业启发式
            let my_klass = self.class_of_player(self.cs.my_player_id);
            let mut certain: Vec<String> = Vec::new();
            let mut fuzzy: Vec<String> = Vec::new();
            for g in self.cs.my_hand_gained.values() {
                let bucket = if g.foreign { &mut certain } else { &mut fuzzy };
                if !bucket.contains(&g.card_id) {
                    bucket.push(g.card_id.clone());
                }
            }
            for (id, n) in &self.cs.created {
                if id != "?" && *n > 0 && !fuzzy.contains(id) {
                    fuzzy.push(id.clone());
                }
            }
            let mut cards: Vec<crate::cards_db::CardData> = Vec::new();
            for id in &certain {
                if let Some(c) = self.cards.get(id) {
                    cards.push(c.clone());
                }
            }
            for id in &fuzzy {
                if certain.contains(id) {
                    continue;
                }
                let Some(c) = self.cards.get(id) else {
                    continue;
                };
                let klass = c.card_class.as_deref().unwrap_or("");
                if !klass.is_empty() && klass != "NEUTRAL" && Some(klass) != my_klass.as_deref() {
                    cards.push(c.clone());
                }
            }
            cards.sort_by(|a, b| {
                a.cost
                    .cmp(&b.cost)
                    .then_with(|| compare_card_name(&a.name, &b.name))
            });
            let unknown_count = self.unknown_in_deck_count();
            if cards.is_empty() && unknown_count == 0 {
                return None;
            }
            return Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Affected,
                cards: cards.iter().map(|c| c.to_lite()).collect(),
                unknown_count: Some(unknown_count),
                ..DynamicRelatedVM::default()
            });
        }
        // 墓地机制池
        let pool_kind = self.rules.pool_kind_of(
            base_id,
            card.map(|c| c.name.as_str()),
            card.and_then(|c| c.card_type.as_deref()),
        );
        if let Some(kind) = pool_kind {
            let cards = self.pool_by_kind(kind);
            if cards.is_empty() {
                return None;
            }
            return Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Affected,
                cards: cards.iter().map(|c| c.to_lite()).collect(),
                ..DynamicRelatedVM::default()
            });
        }
        // 牌库加成（deckAffect）与生成池（genPool）：波次 2，见模块文档
        match self.rules.oracle_of(card_id) {
            Some(OracleKind::Tess) => self.tess_oracle(),
            Some(OracleKind::Mixtape) => Some(self.mixtape_oracle()),
            Some(OracleKind::Held3) => Some(self.held3_oracle(card_id)),
            Some(OracleKind::Fizzle) => Some(self.fizzle_oracle()),
            Some(OracleKind::Macaw) => Some(self.macaw_oracle()),
            None => None,
        }
    }

    fn lookup_lite(&self) -> impl Fn(&str) -> Option<CardLiteVM> + '_ {
        move |id: &str| self.cards.get(id).map(crate::cards_db::CardData::to_lite)
    }

    /// TS `tessOracle`：重放本局我方打出的其他职业牌。
    fn tess_oracle(&self) -> Option<DynamicRelatedVM> {
        let my_klass = self.class_of_player(self.cs.my_player_id)?;
        let mut cards: Vec<crate::cards_db::CardData> = Vec::new();
        let mut unknown = 0;
        for id in self.cs.my_played.keys() {
            match self.cards.get(id) {
                Some(c) => {
                    let klass = c.card_class.as_deref().unwrap_or("");
                    if klass.is_empty() {
                        unknown += 1;
                    } else if klass != "NEUTRAL" && klass != my_klass {
                        cards.push(c.clone());
                    }
                }
                None => unknown += 1,
            }
        }
        let cards = sort_gen_pool(cards);
        Some(DynamicRelatedVM {
            kind: DynamicRelatedKind::Oracle,
            oracle_kind: Some(OracleKind::Tess),
            cards: cards.iter().map(|c| c.to_lite()).collect(),
            unknown_count: (unknown > 0).then_some(unknown),
            ..DynamicRelatedVM::default()
        })
    }

    /// TS `mixtapeOracle`：发现本局对手打出过的牌。
    fn mixtape_oracle(&self) -> DynamicRelatedVM {
        let mut cards: Vec<crate::cards_db::CardData> = Vec::new();
        let mut unknown = 0;
        for id in self.cs.opp_played.keys() {
            match self.cards.get(id) {
                Some(c) => cards.push(c.clone()),
                None => unknown += 1,
            }
        }
        let cards = sort_gen_pool(cards);
        DynamicRelatedVM {
            kind: DynamicRelatedKind::Oracle,
            oracle_kind: Some(OracleKind::Mixtape),
            cards: cards.iter().map(|c| c.to_lite()).collect(),
            unknown_count: (unknown > 0).then_some(unknown),
            ..DynamicRelatedVM::default()
        }
    }

    /// TS `held3Oracle`：持有期间施放的法术。
    fn held3_oracle(&self, card_id: &str) -> DynamicRelatedVM {
        let want = self.rules.oracle_base_id(card_id);
        let mut in_hand: Vec<&Vec<String>> = Vec::new();
        let mut all: Vec<&Vec<String>> = Vec::new();
        for (eid, rec) in &self.cs.held_spell_casts {
            if self.rules.oracle_base_id(&rec.card_id) != want {
                continue;
            }
            all.push(&rec.spells);
            if self.cs.my_hand.contains_key(eid) {
                in_hand.push(&rec.spells);
            }
        }
        let pool = if in_hand.is_empty() { &all } else { &in_hand };
        let best = pool
            .iter()
            .copied()
            .max_by_key(|s| s.len())
            .cloned()
            .unwrap_or_default();
        oracle_cards_from_ids(OracleKind::Held3, &best, &self.lookup_lite())
    }

    /// TS `fizzleOracle`。
    fn fizzle_oracle(&self) -> DynamicRelatedVM {
        let ids = match &self.cs.fizzle_snapshot {
            Some(ids) => ids.clone(),
            None => fizzle_hand_preview(self.cs.my_hand.values().cloned(), &|id| {
                self.rules.oracle_base_id(id)
            }),
        };
        oracle_cards_from_ids(OracleKind::Fizzle, &ids, &self.lookup_lite())
    }

    /// TS `macawOracle`。
    fn macaw_oracle(&self) -> DynamicRelatedVM {
        let ids: Vec<String> = self.cs.last_battlecry_card_id.clone().into_iter().collect();
        oracle_cards_from_ids(OracleKind::Macaw, &ids, &self.lookup_lite())
    }
}
