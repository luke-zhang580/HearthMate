//! 卡库查询接口（规格 §1）。
//!
//! `hm-core` 不做 IO，对卡库的全部需求收口在 [`CardsDb`] 这一个 trait 上，由 `hm-data`
//! 实现。测试里用内存实现（W1 各包自带的 fake）即可。

use crate::types::CardLiteVM;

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
}
