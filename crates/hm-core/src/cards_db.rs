//! 卡库查询接口（规格 §1）。
//!
//! `hm-core` 不做 IO，对卡库的全部需求收口在 [`CardsDb`] 这一个 trait 上，由 `hm-data`
//! 实现。测试里用内存实现（W1 各包自带的 fake）即可。

use std::sync::Arc;

use indexmap::IndexMap;

use crate::types::CardLiteVM;

/// 战棋追踪读到的卡面（= TS `CardsDb.get(cardId)` 返回的 `CardData` 子集）。
///
/// 规格 §1 的 [`CardsDb`] 原表只有 `get_by_alias -> CardLiteVM`，而 `CardLiteVM`
/// 是 IPC 契约类型，**没有** `races` / `techLevel`——战棋两者都要（种族进「已见部落」
/// 与随从池过滤，酒馆等级进 `BgBoardCardVM.techLevel`）。因此单开这个非契约结构，
/// 不去动 `CardLiteVM`（那会改 `src/shared/types.ts`）。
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
/// 方法名与规格 §1 列出的八项一一对应（`get_by_alias` / `get_by_dbf` /
/// `related_groups_of` / `secrets_of_class` / `collectible_pool` / `class_of` /
/// `is_dark_gift` / `special_pool_key` / `is_standard_set` / `name_of`）。
///
/// 全部方法取 `&self`：卡库在启动后只读，解析线程与 IPC 线程会并发查询。
pub trait CardsDb: Send + Sync {
    /// 按 cardId（含别名/异画后缀归一化）取卡。
    fn get_by_alias(&self, card_id: &str) -> Option<CardLiteVM>;

    /// 按 dbfId 取卡。
    fn get_by_dbf(&self, dbf_id: i64) -> Option<CardLiteVM>;

    /// 该卡的衍生关系组（母卡 → 可能生成的牌；一张母卡可能有多组分支）。
    fn related_groups_of(&self, card_id: &str) -> Vec<Vec<String>>;

    /// 某职业的全部奥秘（奥秘助手候选池）。
    fn secrets_of_class(&self, class: &str) -> Vec<String>;

    /// 可收集卡池（按格式过滤；`format` 为 `None` 表示不限）。
    fn collectible_pool(&self, format: Option<i64>) -> Vec<String>;

    /// 卡牌职业（中立为 `NEUTRAL`）。
    fn class_of(&self, card_id: &str) -> Option<String>;

    /// 是否噩梦礼品（DARK_GIFTS）。
    fn is_dark_gift(&self, card_id: &str) -> bool;

    /// Firestone 具名生成池键（CONCOCTIONS / 动物伙伴等）；不属于任何具名池时 `None`。
    fn special_pool_key(&self, card_id: &str) -> Option<String>;

    /// 该系列是否在标准。
    fn is_standard_set(&self, set: &str) -> bool;

    /// 卡名（当前语言）。
    fn name_of(&self, card_id: &str) -> Option<String>;

    /* ── 以下三项由 W1-bg 追加（规格 §5.1：跨包接口变更记在提交信息里） ── */

    /// 战棋卡面，**精确 id**，不做别名归一（对应 TS `CardsDb.get`）。
    fn bg_card(&self, card_id: &str) -> Option<BgCard>;

    /// 战棋卡面，先精确再剥 `CORE_`/`VAN_` 前缀（对应 TS `CardsDb.getByAlias`）。
    fn bg_card_by_alias(&self, card_id: &str) -> Option<BgCard>;

    /// 当前随从池按酒馆等级分组（对应 TS `CardsDb.bgMinionsByTier`）。
    ///
    /// 只含 `isBattlegroundsPoolMinion`（`CardData.bgPool`）且 `techLevel` 有值的随从；
    /// 组内已按 `cost → compare_card_name(name)` 排好，hm-core 侧**原样保序**。
    fn bg_minions_by_tier(&self) -> BgMinionPool;
}
