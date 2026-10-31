//! 测试替身（C3-14）：[`CardsDb`] 的内存实现，单测与各 crate 的集成测试共用这一份。
//!
//! 此前 13 个方法的 `impl CardsDb` 桩手抄了 8 份（hm-core 5 个集成测试、`tracker::views` /
//! `bg::ops` 的单测、hm-data 的 `tz_catchup`），trait 加一个方法就要改 8 处。现在各处只拿
//! [`MapCardsDb`] 按需打开开关：
//!
//! | 开关 | 缺省 | 打开后 |
//! | --- | --- | --- |
//! | [`alias_lookup`](MapCardsDb::alias_lookup) | 关：`get_by_alias` 只认精确 id | 走 [`card_id_lookup_keys`]（剥 `CORE_` / `VAN_` 等） |
//! | [`dbf_lookup`](MapCardsDb::dbf_lookup) | 开：按 `dbf_id` 线性查 | 关：`get_by_dbf` 恒 `None` |
//! | [`class_lookup`](MapCardsDb::class_lookup) | 关：`class_of` 恒 `None` | 取 `get_by_alias(id).card_class` |
//! | [`secrets_by_mechanic`](MapCardsDb::secrets_by_mechanic) | [`SecretPoolRule::Empty`]：奥秘池为空 | [`SecretPoolRule::AllMechanic`]：卡库里全部带 `SECRET` 机制的牌，不分职业；[`SecretPoolRule::ByClassAndFormat`]：按职业匹配 + 赛制过滤（IR-G2-05：从布尔开关扩成三态，收编 `secrets_counters.rs` 手抄的 `TinyDb`） |
//! | [`gen_pool`](MapCardsDb::gen_pool) | 关：生成池为空 | 可收藏 + [`card_matches_gen_pool`]，按（费用，卡名）排序 |
//! | [`dark_gifts`](MapCardsDb::dark_gifts) | 空 | `is_dark_gift` 命中列表里的 id |
//! | [`standard_sets`](MapCardsDb::standard_sets) | `true` | `is_standard_set` 的恒定答案 |
//! | [`bg_pool`](MapCardsDb::bg_pool) | [`BgPoolRule::Empty`] | 战棋随从池按 `techLevel` 分桶的口径 |
//!
//! 只在 `cfg(test)` 或 `test-support` feature 下编译，生产构建里没有它。
//! 其它 crate 在 `[dev-dependencies]` 里给 hm-core 打开 `test-support`；hm-core 自己的集成测试
//! 由 `tests/*.rs` 的 `required-features` 之外的办法拿到它：工作区门禁跑 `--all-features`，
//! 单跑 `cargo test -p hm-core` 时 hm-core 的自依赖（`[dev-dependencies] hm-core`）打开该 feature。

use indexmap::IndexMap;
use std::sync::Arc;

use crate::card_id::card_id_lookup_keys;
use crate::cards_db::{BgCard, BgMinionPool, CardData, CardPoolFormat, CardsDb, RelatedGroups};
use crate::rules::gen_pool::{card_matches_gen_pool, gen_pool_card_of, GenPoolFilter};

/// 战棋随从池（`bg_minions_by_tier`）的口径。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum BgPoolRule {
    /// 恒为空池（构筑类测试用不到战棋）。
    #[default]
    Empty,
    /// 只收 `bg_pool == true` 且有 `tech_level` 的卡（与生产卡库同口径）。
    BgPoolFlag,
    /// 有 `tech_level` 的卡都算，列表里的 id 除外（金卡 `TB_BaconUps_*` 之类带等级却不在池里）。
    TechLevelExcept(Vec<String>),
}

/// 奥秘池（`secrets_of_class`）的口径（IR-G2-05：从布尔开关扩成三态，收编
/// `crates/hm-core/tests/secrets_counters.rs` 原先手抄的 `TinyDb::secrets_of_class`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum SecretPoolRule {
    /// 恒为空池。
    #[default]
    Empty,
    /// 卡库里全部带 `SECRET` 机制的牌，不分职业 / 赛制（原布尔开关 `true` 的口径）。
    AllMechanic,
    /// 按职业精确匹配 + 赛制过滤：`VANILLA` 系列只在 [`CardPoolFormat::Classic`] 下出现，
    /// [`CardPoolFormat::Standard`] / [`CardPoolFormat::Arena`] 各自只认自己的系列白名单，
    /// [`CardPoolFormat::Wild`] 与 `Classic`（非 VANILLA）不设白名单，[`CardPoolFormat::None`]
    /// 恒不命中。
    ByClassAndFormat {
        standard_sets: Vec<String>,
        arena_sets: Vec<String>,
    },
}

/// [`CardsDb`] 的内存实现；字段全公开，测试里按需改。
#[derive(Debug, Clone)]
pub struct MapCardsDb {
    /// cardId → 卡面，保序（`bg_minions_by_tier` 的组内顺序即插入序）。
    pub cards: IndexMap<String, CardData>,
    pub alias_lookup: bool,
    pub dbf_lookup: bool,
    pub class_lookup: bool,
    pub secrets_by_mechanic: SecretPoolRule,
    pub gen_pool: bool,
    pub dark_gifts: Vec<String>,
    pub standard_sets: bool,
    pub bg_pool: BgPoolRule,
}

/// 什么都查不到的卡库（原 `NoCards` / 各处空桩）：`NullCardsDb::default()`。
pub type NullCardsDb = MapCardsDb;

impl Default for MapCardsDb {
    fn default() -> Self {
        Self {
            cards: IndexMap::new(),
            alias_lookup: false,
            dbf_lookup: true,
            class_lookup: false,
            secrets_by_mechanic: SecretPoolRule::Empty,
            gen_pool: false,
            dark_gifts: Vec::new(),
            standard_sets: true,
            bg_pool: BgPoolRule::Empty,
        }
    }
}

impl MapCardsDb {
    /// 以一组卡面建库，其余开关取缺省。
    #[must_use]
    pub fn from_cards(cards: impl IntoIterator<Item = CardData>) -> Self {
        Self {
            cards: cards.into_iter().map(|c| (c.id.clone(), c)).collect(),
            ..Self::default()
        }
    }

    /// 插入 / 覆盖一张卡。
    pub fn insert(&mut self, card: CardData) {
        self.cards.insert(card.id.clone(), card);
    }
}

impl CardsDb for MapCardsDb {
    fn get(&self, card_id: &str) -> Option<&CardData> {
        self.cards.get(card_id)
    }

    fn get_by_alias(&self, card_id: &str) -> Option<&CardData> {
        if self.alias_lookup {
            card_id_lookup_keys(card_id)
                .into_iter()
                .find_map(|k| self.cards.get(&k))
        } else {
            self.cards.get(card_id)
        }
    }

    fn get_by_dbf(&self, dbf_id: i64) -> Option<&CardData> {
        if !self.dbf_lookup {
            return None;
        }
        self.cards.values().find(|c| c.dbf_id == dbf_id)
    }

    fn related_groups_of(&self, _card_id: &str) -> RelatedGroups {
        RelatedGroups::default()
    }

    fn secrets_of_class(&self, class: &str, format: CardPoolFormat) -> Vec<CardData> {
        match &self.secrets_by_mechanic {
            SecretPoolRule::Empty => Vec::new(),
            SecretPoolRule::AllMechanic => self
                .cards
                .values()
                .filter(|c| c.has_mechanic("SECRET"))
                .cloned()
                .collect(),
            SecretPoolRule::ByClassAndFormat {
                standard_sets,
                arena_sets,
            } => self
                .cards
                .values()
                .filter(|c| c.has_mechanic("SECRET") && c.card_class.as_deref() == Some(class))
                .filter(|c| {
                    let set = c.set.as_deref().unwrap_or("");
                    if (set == "VANILLA") != (format == CardPoolFormat::Classic) {
                        return false;
                    }
                    match format {
                        CardPoolFormat::Standard => standard_sets.iter().any(|s| s == set),
                        CardPoolFormat::Arena => arena_sets.iter().any(|s| s == set),
                        CardPoolFormat::Wild | CardPoolFormat::Classic => true,
                        CardPoolFormat::None => false,
                    }
                })
                .cloned()
                .collect(),
        }
    }

    /// 口径同 `hm_data` / 夹具库：可收藏、格式合法、过滤器命中，按（费用，卡名）排序。
    fn collectible_pool(
        &self,
        filter: &GenPoolFilter,
        format: CardPoolFormat,
        klass: Option<&str>,
    ) -> Vec<CardData> {
        if !self.gen_pool || format == CardPoolFormat::None {
            return Vec::new();
        }
        let mut out: Vec<CardData> = self
            .cards
            .values()
            .filter(|c| c.collectible)
            .filter(|c| card_matches_gen_pool(&gen_pool_card_of(c), filter, klass))
            .cloned()
            .collect();
        out.sort_by(|a, b| a.cost.cmp(&b.cost).then_with(|| a.name.cmp(&b.name)));
        out
    }

    fn class_of(&self, card_id: &str) -> Option<String> {
        if !self.class_lookup {
            return None;
        }
        self.get_by_alias(card_id)
            .and_then(|c| c.card_class.clone())
    }

    fn is_dark_gift(&self, card_id: &str) -> bool {
        self.dark_gifts.iter().any(|id| id == card_id)
    }

    fn pool_looks_like_dark_gifts(&self, _ids: &[&str]) -> bool {
        false
    }

    fn special_pool_key(&self, _ids: &[&str]) -> Option<String> {
        None
    }

    fn is_standard_set(&self, _set: &str) -> bool {
        self.standard_sets
    }

    fn bg_minions_by_tier(&self) -> BgMinionPool {
        let admit: Box<dyn Fn(&CardData) -> bool + '_> = match &self.bg_pool {
            BgPoolRule::Empty => return BgMinionPool::default(),
            BgPoolRule::BgPoolFlag => Box::new(|c: &CardData| c.bg_pool),
            BgPoolRule::TechLevelExcept(excluded) => {
                Box::new(move |c: &CardData| !excluded.contains(&c.id))
            }
        };
        let mut buckets: IndexMap<i64, Vec<BgCard>> = IndexMap::new();
        for card in self.cards.values().filter(|c| admit(c)) {
            if let Some(tier) = card.tech_level {
                buckets.entry(tier).or_default().push(card.to_bg_card());
            }
        }
        Arc::new(buckets)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: &str, dbf: i64) -> CardData {
        CardData {
            id: id.to_string(),
            dbf_id: dbf,
            card_class: Some("MAGE".into()),
            ..CardData::default()
        }
    }

    #[test]
    fn null_db_finds_nothing() {
        let db = NullCardsDb::default();
        assert!(db.get("X").is_none());
        assert!(db.get_by_dbf(1).is_none());
        assert!(db.class_of("X").is_none());
        assert!(db.is_standard_set("ANY"));
        assert!(db.bg_minions_by_tier().is_empty());
    }

    #[test]
    fn switches_change_only_their_own_method() {
        let mut db = MapCardsDb::from_cards([card("CORE_EX1_001", 7)]);
        assert!(db.get_by_alias("EX1_001").is_none(), "缺省只认精确 id");
        db.alias_lookup = true;
        assert!(db.get_by_alias("EX1_001").is_some());
        assert_eq!(
            db.get_by_dbf(7).map(|c| c.id.as_str()),
            Some("CORE_EX1_001")
        );
        db.dbf_lookup = false;
        assert!(db.get_by_dbf(7).is_none());
        assert!(db.class_of("EX1_001").is_none());
        db.class_lookup = true;
        assert_eq!(db.class_of("EX1_001").as_deref(), Some("MAGE"));
    }
}
