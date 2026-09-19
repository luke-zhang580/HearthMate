//! 卡库查询接口（规格 §1）。
//!
//! `hm-core` 不做 IO，对卡库的全部需求收口在 [`CardsDb`] 这一个 trait 上，由 `hm-data`
//! 实现。测试里用内存实现（`hm-golden::cards_fixture`）即可。
//!
//! # 契约变更（W1-tracker）
//!
//! P0-A 的骨架让 `get_by_alias` / `get_by_dbf` 返回 [`crate::types::CardLiteVM`]。
//! `CardLiteVM` 是**渲染契约**（`src/shared/types.ts`），只有 9 个字段；而 TS 侧
//! `CardsDb.get*` 返回的是 `src/main/cards.ts` 的 `CardData`（21 个字段），tracker
//! 逐事件路径要读其中的 `dbfId` / `cardClass` / `classes` / `races` / `spellSchool` /
//! `runeCost` / `set` / `collectible` —— 这些在 `CardLiteVM` 里根本不存在，
//! 骨架签名无法支撑状态机。本包据此：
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
//! `collectible_pool` **有意保持原样**：TS 的签名是
//! `collectiblePool(filter: GenPoolFilter, format, klass?)`，`GenPoolFilter` 属规则层
//! （W1-rules），由该包重整。

use crate::types::CardLiteVM;

/// 死亡骑士符文消耗（TS `CardData.runeCost`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RuneCost {
    pub blood: i64,
    pub frost: i64,
    pub unholy: i64,
}

/// 卡库里的一张牌（`src/main/cards.ts` 的 `CardData` 逐字段翻译）。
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
            mechanics: self.mechanics.clone(),
            pos: None,
        }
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

/// TS `CardPoolFormat`（`src/main/cards.ts`）：奥秘候选 / 生成池的格式裁剪档。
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

    /// 可收集卡池（按格式过滤；`format` 为 `None` 表示不限）。
    ///
    /// W1-rules 会按 TS 的 `collectiblePool(filter, format, klass?)` 重整签名。
    fn collectible_pool(&self, format: Option<i64>) -> Vec<String>;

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
}
