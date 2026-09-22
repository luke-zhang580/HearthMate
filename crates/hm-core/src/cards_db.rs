//! 卡库查询接口（规格 §1）。
//!
//! `hm-core` 不做 IO，对卡库的全部需求收口在 [`CardsDb`] 这一个 trait 上，由 `hm-data`
//! 实现。测试里用内存实现（`hm-golden::cards_fixture`）即可。
//!
//! # 契约变更（W1-tracker，合并时定案）
//!
//! P0-A 的骨架让 `get_by_alias` / `get_by_dbf` 返回 [`crate::types::CardLiteVM`]。
//! `CardLiteVM` 是**渲染契约**（`src/shared/types.ts`），只有 9 个字段；而 TS 侧
//! `CardsDb.get*` 返回的是 `archive/electron-ts:src/main/cards.ts` 的 `CardData`（21 个字段），tracker
//! 逐事件路径要读其中的 `dbfId` / `cardClass` / `classes` / `races` / `spellSchool` /
//! `runeCost` / `set` / `collectible` —— 这些在 `CardLiteVM` 里根本不存在，
//! 骨架签名无法支撑状态机。据此：
//!
//! - 新增 [`CardData`]（= TS `CardData` 的逐字段翻译）与 [`RuneCost`]；
//! - `get_by_alias` / `get_by_dbf` 改返回 `Option<&CardData>`（TS 返回的是索引里的对象引用，
//!   不是拷贝；返回 `&` 才不会让每次查表都克隆七个 `String`）；
//! - 新增 `get`（TS 的精确 id 查表，与 `get_by_alias` 的别名回退是两套语义，调用点逐处区分）；
//! - `related_groups_of` 改返回 [`RelatedGroups`]（TS：`{ parents, tokens }`），
//!   原 `Vec<Vec<String>>` 与 TS 形状对不上；
//! - `secrets_of_class` 增加 `format` 参数并返回 `Vec<CardData>`（TS 同名方法的签名）；
//! - `special_pool_key` 改取一组候选 id（TS：`specialPoolKey(ids: readonly string[])`），
//!   新增 `pool_looks_like_dark_gifts`；
//! - `name_of` 改返回 `String`（TS 查不到时回落 cardId 本身，不返回 `undefined`）。
//!
//! `collectible_pool` 的签名由 W2-core 重整成 TS 的
//! `collectiblePool(filter: GenPoolFilter, format, klass?) -> CardData[]`：`GenPoolFilter`
//! 属规则层（W1-rules），等它落地后才能定形。
//!
//! # 战棋三项（W1-bg）
//!
//! W1-bg 在 P0-A 的旧签名上追加了 `bg_card` / `bg_card_by_alias` / `bg_minions_by_tier`
//! 与 [`BgCard`] / [`BgMinionPool`]。合并后 [`CardData`] 已含 `races` / `tech_level` /
//! `bg_pool` / `attack` / `health`，因此前两项降为**默认实现**（由 `get` / `get_by_alias`
//! 投影出 [`BgCard`]），实现方只需再写 `bg_minions_by_tier` 一项——它要按酒馆等级分桶
//! 并按 `cost → 卡名` 排序，还要缓存（TS 侧同名方法带缓存，调用方按 `Map` 身份判缓存命中），
//! 没法从单卡查询推出来。

use std::sync::Arc;

use indexmap::IndexMap;

use crate::rules::gen_pool::GenPoolFilter;
use crate::types::CardLiteVM;

/// 死亡骑士符文消耗（TS `CardData.runeCost`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RuneCost {
    pub blood: i64,
    pub frost: i64,
    pub unholy: i64,
}

/// 卡库里的一张牌（`archive/electron-ts:src/main/cards.ts` 的 `CardData` 逐字段翻译）。
///
/// 字段名按 TS 同名字段转写；`type` 是 Rust 关键字，改名 `card_type`。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CardData {
    pub id: String,
    pub dbf_id: i64,
    pub name: String,
    pub cost: i64,
    /// TS `type`
    pub card_type: Option<String>,
    pub rarity: Option<String>,
    pub card_class: Option<String>,
    /// HearthstoneJSON 多职业字段；存在时优先于 `card_class` 判定可用职业。
    pub classes: Option<Vec<String>>,
    pub set: Option<String>,
    pub collectible: bool,
    pub mechanics: Option<Vec<String>>,
    pub entourage: Option<Vec<String>>,
    pub spell_school: Option<String>,
    pub rune_cost: Option<RuneCost>,
    /// 酒馆战棋：酒馆等级。
    pub tech_level: Option<i64>,
    pub races: Option<Vec<String>>,
    pub attack: Option<i64>,
    pub health: Option<i64>,
    /// 是否当前随从池成员。
    pub bg_pool: bool,
    pub counterpart_dbf_id: Option<i64>,
    pub deck_duplicate_dbf_id: Option<i64>,
}

impl CardData {
    /// 是否带某机制（TS `card.mechanics?.includes(m)`）。
    #[must_use]
    pub fn has_mechanic(&self, mechanic: &str) -> bool {
        self.mechanics
            .as_ref()
            .is_some_and(|m| m.iter().any(|x| x == mechanic))
    }

    /// 是否属某种族（TS `card.races?.includes(r)`）。
    #[must_use]
    pub fn has_race(&self, race: &str) -> bool {
        self.races
            .as_ref()
            .is_some_and(|r| r.iter().any(|x| x == race))
    }

    /// 转成渲染契约的最小卡牌形状（TS `cardDetailsLite` 同口径：缺攻血/关键词不占位）。
    #[must_use]
    pub fn to_lite(&self) -> CardLiteVM {
        CardLiteVM {
            card_id: self.id.clone(),
            name: self.name.clone(),
            cost: self.cost,
            card_type: self.card_type.clone(),
            rarity: self.rarity.clone(),
            attack: self.attack,
            health: self.health,
            // TS `cardDetailsLite`：`c.mechanics && c.mechanics.length > 0` 才展开，
            // 空表与缺省一样不占位（否则金标里会多出 `"mechanics":[]`）。
            mechanics: self.mechanics.clone().filter(|m| !m.is_empty()),
            pos: None,
        }
    }

    /// 投影成战棋卡面（[`BgCard`]）：`races` 的 `None` 摊平成空表，其余逐字段搬。
    #[must_use]
    pub fn to_bg_card(&self) -> BgCard {
        BgCard {
            id: self.id.clone(),
            name: self.name.clone(),
            cost: self.cost,
            card_type: self.card_type.clone(),
            races: self.races.clone().unwrap_or_default(),
            tech_level: self.tech_level,
            attack: self.attack,
            health: self.health,
        }
    }
}

impl From<&CardData> for BgCard {
    fn from(card: &CardData) -> Self {
        card.to_bg_card()
    }
}

/// `CardsDb.relatedGroupsOf` 的返回形状（TS：`{ parents: CardData[]; tokens: CardData[] }`）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RelatedGroups {
    /// 会产生这张牌的母卡。
    pub parents: Vec<CardData>,
    /// 这张牌会产生的衍生物 / 相关卡。
    pub tokens: Vec<CardData>,
}

/// TS `CardPoolFormat`（`archive/electron-ts:src/main/cards.ts`）：奥秘候选 / 生成池的格式裁剪档。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CardPoolFormat {
    /// 只取标准合法系列。
    Standard,
    /// 不裁剪。
    #[default]
    Wild,
    /// 不出候选。
    None,
}

/// 战棋追踪读到的卡面（[`CardData`] 的战棋子集）。
///
/// 战棋侧只用得到 `races` / `tech_level` / 攻血这几项，且随从池要按等级分桶后整桶
/// 长期持有（[`BgMinionPool`]）；存整张 [`CardData`] 会把 `entourage` / `mechanics`
/// 等构筑字段一起拖进池里。保留这个投影结构，由 [`CardData::to_bg_card`] 产出。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BgCard {
    /// `CardData.id`
    pub id: String,
    pub name: String,
    pub cost: i64,
    /// `CardData.type`（`MINION` / `HERO` / `SPELL` / `BATTLEGROUND_TRINKET` …）
    pub card_type: Option<String>,
    /// `CardData.races`（无则空表）
    pub races: Vec<String>,
    /// `CardData.techLevel`（酒馆等级）
    pub tech_level: Option<i64>,
    pub attack: Option<i64>,
    pub health: Option<i64>,
}

/// 战棋随从池：酒馆等级 → 该档随从，**组内序即 TS `bgMinionsByTier` 的 `cost → 卡名` 序**。
///
/// 用 [`Arc`] 传出而不是每次重建：TS 侧 `bgMinionsByTier()` 带缓存，调用方
/// （`BgOps::bg_pool_vm`）按 `Map` 身份判定缓存命中；Rust 侧对应 [`Arc::ptr_eq`]。
pub type BgMinionPool = Arc<IndexMap<i64, Vec<BgCard>>>;

/// hm-core 对卡库的唯一需求面。
///
/// 全部方法取 `&self`：卡库在启动后只读，解析线程与 IPC 线程会并发查询。
pub trait CardsDb: Send + Sync {
    /// 按精确 cardId 取卡（TS `CardsDb.get`）。
    ///
    /// **与 [`CardsDb::get_by_alias`] 不是同义词**：TS 在 41 处调用点逐处区分了两者，
    /// `get` 不做 `CORE_`/`VAN_` 回退，翻译时不得互换。
    fn get(&self, card_id: &str) -> Option<&CardData>;

    /// 按 cardId 取卡，精确 id 优先，再试剥 `CORE_`/`VAN_` 与复刻前缀。
    fn get_by_alias(&self, card_id: &str) -> Option<&CardData>;

    /// 按 dbfId 取卡。
    fn get_by_dbf(&self, dbf_id: i64) -> Option<&CardData>;

    /// 该卡的衍生关系组（母卡 ↔ 衍生物）。
    fn related_groups_of(&self, card_id: &str) -> RelatedGroups;

    /// 某职业的全部可收藏奥秘（奥秘助手候选池）。
    fn secrets_of_class(&self, class: &str, format: CardPoolFormat) -> Vec<CardData>;

    /// 生成 / 发现池（TS `CardsDb.collectiblePool(filter, format, klass?)`）。
    ///
    /// **W2-core 契约变更**：阶段 0 的骨架签名是
    /// `collectible_pool(format: Option<i64>) -> Vec<String>`（只按格式裁剪、返回 id），
    /// 唯一的消费者 `dynamicRelated` 的生成池支要的却是
    /// 「按 [`GenPoolFilter`] 裁剪后的整张卡」。W1-cards-cloud 当时把真实现放在
    /// `hm_data::cards::db::CardsDb::collectible_pool_filtered` 上等签名收口，
    /// 现在连调用点一起改过来。
    ///
    /// 口径（实现方必须一致，`crates/hm-golden/tests/cards_db_parity.rs` 对拍）：
    /// 可收藏、`set != "VANILLA"`、格式合法、`card_matches_gen_pool(card, filter, klass)`；
    /// **按卡名去重**，同名多版本优先保留 `CORE` 系列；结果按（费用，卡名）排序。
    fn collectible_pool(
        &self,
        filter: &GenPoolFilter,
        format: CardPoolFormat,
        klass: Option<&str>,
    ) -> Vec<CardData>;

    /// 卡牌职业（中立为 `NEUTRAL`）。TS：`getByAlias(cardId)?.cardClass`。
    fn class_of(&self, card_id: &str) -> Option<String>;

    /// 是否噩梦礼品（DARK_GIFTS）。
    fn is_dark_gift(&self, card_id: &str) -> bool;

    /// 这一组候选 id 是否整体看起来像噩梦礼品池。
    fn pool_looks_like_dark_gifts(&self, ids: &[&str]) -> bool;

    /// Firestone 具名生成池键（CONCOCTIONS / 动物伙伴等）；不属于任何具名池时 `None`。
    fn special_pool_key(&self, ids: &[&str]) -> Option<String>;

    /// 该系列是否在标准。
    fn is_standard_set(&self, set: &str) -> bool;

    /// 卡名（当前语言）；查不到回落 cardId 本身。
    fn name_of(&self, card_id: &str) -> String {
        self.get_by_alias(card_id)
            .map_or_else(|| card_id.to_string(), |c| c.name.clone())
    }

    /* ── 以下三项由 W1-bg 追加（规格 §5.1：跨包接口变更记在提交信息里） ── */

    /// 战棋卡面，**精确 id**，不做别名归一（对应 TS `CardsDb.get`）。
    fn bg_card(&self, card_id: &str) -> Option<BgCard> {
        self.get(card_id).map(CardData::to_bg_card)
    }

    /// 战棋卡面，先精确再剥 `CORE_`/`VAN_` 前缀（对应 TS `CardsDb.getByAlias`）。
    fn bg_card_by_alias(&self, card_id: &str) -> Option<BgCard> {
        self.get_by_alias(card_id).map(CardData::to_bg_card)
    }

    /// 当前随从池按酒馆等级分组（对应 TS `CardsDb.bgMinionsByTier`）。
    ///
    /// 只含 `isBattlegroundsPoolMinion`（`CardData.bgPool`）且 `techLevel` 有值的随从；
    /// 组内已按 `cost → compare_card_name(name)` 排好，hm-core 侧**原样保序**。
    fn bg_minions_by_tier(&self) -> BgMinionPool;
}
