//! 战绩存储（TS：`src/main/{stats,matchRecord,matchesClear,pendingMatches}.ts` +
//! `src/shared/matches.ts`）。
//!
//! | 子模块 | 管什么 |
//! | --- | --- |
//! | [`record`] | 单条记录的清洗、身份键、指纹、纯汇总函数 |
//! | [`filter`] | 筛选条件与命中判定（页 / 汇总 / CSV 共用一处口径） |
//! | [`archive`] | `matches.archive.jsonl` 与按月索引 |
//! | [`store`] | [`MatchStore`]：快照 + WAL + 归档 + 检查点 + 事务化清空 |
//! | [`csv`] | 导出 CSV（BOM、本地 ISO 时间、公式注入防护） |
//! | [`clear`] | 「手动清除战绩」的先备份后清空顺序与结果形态 |
//! | [`pending`] | 落库失败的受控重试队列与退出前 spill |
//!
//! # 卡组码 → 牌表指纹
//!
//! `summary().byDeckList` 与 `deckStats()` 要把「同一副牌的多个卡组码」并到一起，
//! 这需要 `deckListFingerprint`（TS `src/main/deckstring.ts`）。解码属 **W1-rules**
//! （`hm_core::deckstring`），本包因此只声明 [`DeckFingerprint`] 这个注入点，
//! 缺省用 [`NoDeckFingerprint`]——与 TS 在「卡组码解不出」时的回退行为一致
//! （`deckListFingerprint(code) ?? code`），波次 2 接上真实解码器。

pub mod archive;
pub mod clear;
pub mod csv;
pub mod filter;
pub mod pending;
pub mod record;
pub mod store;

pub use archive::{
    append_match_archive, archive_index_from, decode_archive_index, match_archive_index_path,
    match_archive_path, read_match_archive, MatchArchiveIndex, MATCH_ARCHIVE_INDEX_VERSION,
};
pub use csv::{csv_escape, format_local_iso, matches_to_csv, CSV_HEADERS};
pub use filter::{matches_filter, MatchFilter};
pub use record::{
    match_duration_bucket, match_month_key, match_record_key, match_streak_from, match_wl_of,
    sanitize_match_record, MATCH_ACTIVE_RECORDS_MAX, MATCH_PAGE_DEFAULT_LIMIT,
    MATCH_PAGE_MAX_LIMIT,
};
pub use store::{DeckStats, MatchPage, MatchStore, MatchStoreError, MatchStoreOptions};

/// 卡组码 → 牌表指纹（TS `deckListFingerprint`）。
///
/// 返回 `None` 表示「这串码解不出牌表」，调用方回退到卡组码原文本身作为键。
pub trait DeckFingerprint: std::fmt::Debug + Send + Sync {
    /// 计算牌表指纹。
    fn fingerprint(&self, deck_code: &str) -> Option<String>;
}

/// 缺省实现：一律解不出（W1-rules 的 `hm_core::deckstring` 落地前）。
///
/// 效果等同于 TS 里 `deckListFingerprint` 对非法码返回 `undefined` 的分支：
/// `byDeckList` / `deckListKeys` 退化为按卡组码原文聚合。
#[derive(Debug, Clone, Copy, Default)]
pub struct NoDeckFingerprint;

impl DeckFingerprint for NoDeckFingerprint {
    fn fingerprint(&self, _deck_code: &str) -> Option<String> {
        None
    }
}
