//! 战绩存储（TS：`archive/electron-ts:src/main/{stats,matchRecord,matchesClear,pendingMatches}.ts` +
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
//! | [`insights`] | 战绩的二次统计：留牌统计（WP-4B，F1-02） |
//! | [`snippet`] | 每局 Power.log 片段的截取、压缩存取与保留上限（WP-4E，新文件 `replays/`） |
//! | [`view`] | 摘要的展示投影（WASM 批 1）：分桶条行、战棋名次指标、分享图数字 |
//! | [`panels`] | 战绩页各卡片的展示投影（WASM 批 2 补缺，r10）：四宫格行、战棋统计卡、留牌百分比、归档按月条 |
//!
//! # 卡组码 → 牌表指纹
//!
//! `deckStats()` 要把「同一副牌的多个卡组码」并到一起（摘要里的 `byDeckList` 随 IR-G1c-11 删除），
//! 这需要 `deckListFingerprint`（TS `archive/electron-ts:src/main/deckstring.ts`）。本包声明 [`DeckFingerprint`]
//! 这个注入点：生产（`hm-app` 的 `Stores::open`）注入 [`CoreDeckFingerprint`]，
//! 即转调 `hm_core::deckstring::deck_list_fingerprint`；`MatchStoreOptions::fingerprint`
//! 缺省时仍是 [`NoDeckFingerprint`]（按卡组码原文聚合，只给单测与工具用）。

pub mod archive;
pub mod clear;
mod clear_boundary;
pub mod csv;
pub mod filter;
pub mod insights;
pub mod panels;
pub mod pending;
pub mod record;
pub mod service;
pub mod snippet;
pub mod store;
pub mod view;

pub use archive::{
    append_match_archive, archive_index_from, decode_archive_index, match_archive_index_path,
    match_archive_path, read_match_archive, read_match_archive_checked, ArchiveAppend,
    MatchArchiveIndex, MATCH_ARCHIVE_INDEX_VERSION,
};
pub use clear_boundary::CatchupClearBoundary;
pub use csv::{csv_escape, format_local_iso, matches_to_csv, CSV_HEADERS};
pub use filter::{matches_filter, MatchFilter};
pub use record::{
    match_duration_bucket, match_month_key, match_record_key, match_wl_of, sanitize_match_record,
    MATCH_ACTIVE_RECORDS_MAX, MATCH_PAGE_DEFAULT_LIMIT, MATCH_PAGE_MAX_LIMIT,
};
pub use store::{
    ArchetypeRejudge, ClearOptions, DeckStats, MatchPage, MatchStore, MatchStoreError,
    MatchStoreOptions,
};

/// 卡组码 → 牌表指纹（TS `deckListFingerprint`）。
///
/// 返回 `None` 表示「这串码解不出牌表」，调用方回退到卡组码原文本身作为键。
pub trait DeckFingerprint: std::fmt::Debug + Send + Sync {
    /// 计算牌表指纹。
    fn fingerprint(&self, deck_code: &str) -> Option<String>;
}

/// 缺省实现：一律解不出（`MatchStoreOptions::fingerprint` 未注入时的回退）。
///
/// 效果等同于 TS 里 `deckListFingerprint` 对非法码返回 `undefined` 的分支：
/// `deckStats` 退化为按卡组码原文聚合。
#[derive(Debug, Clone, Copy, Default)]
pub struct NoDeckFingerprint;

impl DeckFingerprint for NoDeckFingerprint {
    fn fingerprint(&self, _deck_code: &str) -> Option<String> {
        None
    }
}

/// 生产实现：转调 [`hm_core::deckstring::deck_list_fingerprint`]（TS `deckListFingerprint`）。
///
/// 同一牌表的不同卡组码（卡序不同、带不带分享头、备牌区尾字节差异）得到同一指纹，
/// `deckStats` 才会并成一桶（CR-24）。
#[derive(Debug, Clone, Copy, Default)]
pub struct CoreDeckFingerprint;

impl DeckFingerprint for CoreDeckFingerprint {
    fn fingerprint(&self, deck_code: &str) -> Option<String> {
        hm_core::deckstring::deck_list_fingerprint(Some(deck_code))
    }
}

#[cfg(test)]
mod tests {
    use super::{CoreDeckFingerprint, DeckFingerprint, NoDeckFingerprint};

    /// 生产实现与 `hm_core::deckstring::deck_list_fingerprint` 同口径；解不出给 `None`（调用方回退原文）。
    #[test]
    fn core_fingerprint_delegates_to_deckstring() {
        let code = hm_core::deckstring::encode_deckstring(&hm_core::deckstring::DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(315, 2)],
            sideboards: vec![],
        })
        .expect("编码");
        let fp = CoreDeckFingerprint.fingerprint(&code);
        assert!(fp.is_some());
        assert_eq!(fp, hm_core::deckstring::deck_list_fingerprint(Some(&code)));
        assert_eq!(CoreDeckFingerprint.fingerprint("不是卡组码"), None);
        assert_eq!(NoDeckFingerprint.fingerprint(&code), None);
    }
}
