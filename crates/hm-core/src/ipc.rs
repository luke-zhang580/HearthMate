//! IPC 返回形状（D-1 / S7「IPC 返回值类型化」）。
//!
//! 此前 58 条命令一律返回手拼的 `serde_json::Value`，渲染层 `MainApi` / `OverlayApi` 的返回类型
//! 是另一份手写的内联字面量——两边各写各的，形状对不上也没人红（审阅 C1「手拼 JSON 契约」）。
//! 这里把**宿主自己拼的**返回形状定义成契约类型：hm-app 的 `ipc::reply` 与各命令体按它们构造
//! 再序列化，`tests/ts_contract.rs` 把它们生成到 `src/shared/contract/ipc.ts`，`MainApi` /
//! `OverlayApi`（`src/renderer/src/types.d.ts`）直接引用生成物。
//!
//! 覆盖面（2026-09-23）：`{ ok, error }` 信封一族（约 30 条命令）、`get-match-page`、
//! `search-cards`、`hero-dbf-for-class`。返回裸契约类型的命令（`get-state` → `AppState`、
//! `get-match-summary` → `MatchSummary`、`get-card-details` → `CardDetailVM`、`deck-lib-list` →
//! `SavedDeck[]`、`analyze-deck` → `DeckAnalysis | null`、`get-arena-runs` 的元素 `ArenaRun`…）
//! 本来就走 `hm_core::types`。其余手拼形状（`get-deck-stats`、`decode-deck`、备份 / 恢复 / 清除、
//! 皮肤预设、`recheck-log-config` 等）仍是渲染层手写的返回类型，逐条收口见审阅报告。
//!
//! 线上字节形态与改造前逐字节相同：各类型的字段顺序、「`error` 恒写出（`null`）」与「缺省不写出」
//! 的口径都照抄原 `json!` 写法，hm-app `ipc::reply` 的单测逐字段锁死。

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::types::{MatchRecord, MatchSummaryBucket};

/// 本模块结构体共用的 derive 组合（同 `types.rs` 的 `contract!`）。
macro_rules! ipc_contract {
    ($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
        #[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
        #[cfg_attr(feature = "ts-export", ts(optional_fields))]
        #[serde(rename_all = "camelCase")]
        pub struct $name { $($body)* }
    };
}

ipc_contract! {
    /// `{ ok, error }`：成功 `error: null`、失败 `error: <错误码>`（TS `ipcOk` / `ipcErr` 一族）。
    ///
    /// `error` **恒写出**：渲染层按「键存在」判定，缺省与 `null` 不同义。
    pub struct IpcResult {
        pub ok: bool,
        #[cfg_attr(feature = "ts-export", ts(optional = false))]
        pub error: Option<String>,
    }
}

impl IpcResult {
    /// `{ ok: true, error: null }`
    #[must_use]
    pub fn success() -> Self {
        Self {
            ok: true,
            error: None,
        }
    }

    /// `{ ok: false, error: <code> }`
    #[must_use]
    pub fn failure(code: &str) -> Self {
        Self {
            ok: false,
            error: Some(code.to_string()),
        }
    }

    /// `{ ok: <flag>, error: null }`（TS `ipcOkFlag`）
    #[must_use]
    pub fn flag(ok: bool) -> Self {
        Self { ok, error: None }
    }
}

ipc_contract! {
    /// 设置写入的结论（`set-lang` / `set-setting`，TS `ipcOkApplied`）：设置已落盘、但部分副作用
    /// 没生效时，失败的副作用名进 `applyErrors`；全部生效时与 [`IpcResult`] 同形。
    pub struct IpcApplied {
        pub ok: bool,
        #[cfg_attr(feature = "ts-export", ts(optional = false))]
        pub error: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub apply_errors: Option<Vec<String>>,
    }
}

ipc_contract! {
    /// 存盘类命令的结论（`export-matches-csv` / `export-match-replay` / `save-share-image` /
    /// `skin-export`，TS `ipcSavedPath`）：成功 `{ ok: true, path }`；失败沿用 `{ ok: false, error }`。
    pub struct IpcSavedPath {
        pub ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub path: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub error: Option<String>,
    }
}

ipc_contract! {
    /// 打开目录类命令的三态（`open-logs-dir` / `open-backups-dir` / `open-app-dir`，TS
    /// `ipcOpenDirResult`）：找到即 `{ ok: true }`；找不到时**不带** `error`，打开失败才带。
    pub struct IpcOpenResult {
        pub ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub error: Option<String>,
    }
}

/// 战绩页的一行：战绩记录 + `recordKey`（写备注 / 游标翻页用的稳定键）。
///
/// TS 形状是交叉类型 `MatchRecord & { recordKey?: string }`（渲染层按防御口径声明为可选，
/// 宿主其实每行都给）；ts-rs 的 `flatten` 与 `optional_fields` 同用拿不准，于是整型覆写，
/// 生成器按名字补 `MatchRecord` 的 import。序列化时记录字段在前、`recordKey` 在后，
/// 与改造前「先序列化记录再追加键」同序。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts-export",
    ts(type = "MatchRecord & { recordKey?: string, archived?: boolean }")
)]
pub struct MatchPageRow {
    #[serde(flatten)]
    pub record: MatchRecord,
    #[serde(rename = "recordKey", skip_serializing_if = "Option::is_none")]
    pub record_key: Option<String>,
    /// 这一行来自归档（IR-E-09）：只在「含归档」范围、且记录不在活动集时为 `true`，否则缺省。
    /// 归档是只追加的 JSONL，笔记写不进去——渲染层据此把笔记框改成只读并说明原因。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
}

ipc_contract! {
    /// `get-match-page` 的返回（R-28 游标分页）。字段顺序照抄原手拼 Map：`total`、`records`、`archived`。
    pub struct MatchPageReply {
        /// 当前范围内命中筛选的总条数
        pub total: i64,
        pub records: Vec<MatchPageRow>,
        /// 归档局数；**只在不含归档时出现**——「加载更早」据此判断后面还有没有东西可翻
        #[serde(skip_serializing_if = "Option::is_none")]
        pub archived: Option<i64>,
    }
}

ipc_contract! {
    /// `search-cards` 的一张牌。
    pub struct SearchCardRow {
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        /// 宿主每行都给；渲染层旧声明是可选，保持可选
        #[serde(skip_serializing_if = "Option::is_none")]
        pub dbf_id: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rarity: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub card_class: Option<String>,
        #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
        pub card_type: Option<String>,
    }
}

ipc_contract! {
    /// `search-cards` 的返回：多取一条判断是否截断，渲染层据此提示「结果已截断」。
    pub struct SearchCardsReply {
        pub cards: Vec<SearchCardRow>,
        /// 宿主按上限截断了结果（还有更多匹配）
        pub truncated: bool,
    }
}

ipc_contract! {
    /// `hero-dbf-for-class` 的返回：成功 `{ ok: true, error: null, dbfId }`；失败 `{ ok: false, error }`
    /// （`no-class` / `cards-unavailable` / `hero-missing`）。
    pub struct HeroDbfReply {
        pub ok: bool,
        #[cfg_attr(feature = "ts-export", ts(optional = false))]
        pub error: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub dbf_id: Option<i64>,
    }
}

ipc_contract! {
    /// `get-archive-summary` 的返回：战绩页「归档概览」（r6-archive，IR2-D-05 / C2-11；契约化属 IR2-C-05 一类）。
    ///
    /// 数据只来自归档按月聚合索引（`matches.archive.index.json`，size 即指纹，不重读整份归档）。
    /// 字段只增不减：`total` / `months` 是 D4 以来的原形状，后四个由这两项派生。索引不记战棋局的月份，
    /// 所以月份范围只覆盖非战棋局，只有战棋归档时缺省。
    pub struct ArchiveSummaryReply {
        /// 全部归档局数（含战棋；与「含归档」范围同口径按键去重，IR-C-07）
        pub total: i64,
        /// 按月胜负，键 `YYYY-MM` 升序：只算非战棋局（IR-H2-04③，战棋按名次统计、不计胜负）
        pub months: IndexMap<String, MatchSummaryBucket>,
        /// 非战棋归档局数（`months` 各桶 `total` 之和）
        pub non_bg_total: i64,
        /// 战棋归档局数（`total − nonBgTotal`，单人与 Duo 合计）
        pub bg_total: i64,
        /// `months` 里最早的月份；没有非战棋归档时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub first_month: Option<String>,
        /// `months` 里最晚的月份；没有非战棋归档时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub last_month: Option<String>,
    }
}

impl ArchiveSummaryReply {
    /// 由归档索引的 `total`（含战棋）与 `months`（非战棋）派生其余字段。
    ///
    /// `months` 按键升序重排（`YYYY-MM` 的字典序即时间序；索引按归档写入顺序插键，恢复旧备份后
    /// 不保证有序）。战棋局数按差值算，索引不自洽（`months` 之和大于 `total`）时记 0，不出负数。
    #[must_use]
    pub fn from_index(total: i64, mut months: IndexMap<String, MatchSummaryBucket>) -> Self {
        months.sort_keys();
        let non_bg_total: i64 = months.values().map(|b| b.total.max(0)).sum();
        let first_month = months.first().map(|(k, _)| k.clone());
        let last_month = months.last().map(|(k, _)| k.clone());
        Self {
            total,
            bg_total: (total - non_bg_total).max(0),
            non_bg_total,
            months,
            first_month,
            last_month,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn s<T: Serialize>(x: &T) -> String {
        serde_json::to_string(x).expect("序列化")
    }

    /// 字节形态与改造前的手拼 `json!` 逐字段相同（键序也相同）。
    #[test]
    fn envelopes_serialize_like_the_hand_built_json() {
        assert_eq!(s(&IpcResult::success()), r#"{"ok":true,"error":null}"#);
        assert_eq!(s(&IpcResult::failure("x")), r#"{"ok":false,"error":"x"}"#);
        assert_eq!(s(&IpcResult::flag(false)), r#"{"ok":false,"error":null}"#);
        assert_eq!(
            s(&IpcApplied {
                ok: true,
                error: None,
                apply_errors: Some(vec!["syncTray".into()]),
            }),
            r#"{"ok":true,"error":null,"applyErrors":["syncTray"]}"#
        );
        assert_eq!(
            s(&IpcSavedPath {
                ok: true,
                path: Some("/a".into()),
                error: None,
            }),
            r#"{"ok":true,"path":"/a"}"#
        );
        assert_eq!(s(&IpcOpenResult::default()), r#"{"ok":false}"#);
        assert_eq!(
            s(&HeroDbfReply {
                ok: true,
                error: None,
                dbf_id: Some(637),
            }),
            r#"{"ok":true,"error":null,"dbfId":637}"#
        );
        assert_eq!(
            s(&SearchCardRow {
                card_id: "CS2_029".into(),
                name: "火球术".into(),
                cost: 4,
                dbf_id: Some(315),
                card_type: Some("SPELL".into()),
                ..SearchCardRow::default()
            }),
            r#"{"cardId":"CS2_029","name":"火球术","cost":4,"dbfId":315,"type":"SPELL"}"#
        );
    }

    /// 战绩行：记录字段平铺在前，`recordKey` 追加在后；反序列化能拆回来。
    #[test]
    fn match_page_row_flattens_the_record() {
        let row = MatchPageRow {
            record: MatchRecord {
                ts: 1,
                result: "WON".into(),
                turns: 7,
                duration_sec: 300,
                ..MatchRecord::default()
            },
            record_key: Some("k1".into()),
            archived: None,
        };
        let json = serde_json::to_value(&row).expect("序列化");
        assert_eq!(json["ts"], json!(1));
        assert_eq!(json["recordKey"], json!("k1"));
        let keys: Vec<&String> = json.as_object().expect("对象").keys().collect();
        assert_eq!(keys.last().map(|k| k.as_str()), Some("recordKey"));
        let back: MatchPageRow = serde_json::from_value(json).expect("反序列化");
        assert_eq!(back, row);
    }

    /// r6-archive（IR2-D-05）：归档概览由索引两项派生——月份升序、非战棋局数 = 各月之和、
    /// 战棋局数 = 差值（不自洽时记 0）、月份范围只看 `months`；原有两个键在前、字段只增不减。
    #[test]
    fn archive_summary_derives_from_index() {
        let b = |w: i64, l: i64, tied: i64| MatchSummaryBucket {
            w,
            l,
            tied,
            total: w + l + tied,
        };
        let mut months = IndexMap::new();
        months.insert("2026-02".to_string(), b(1, 0, 0));
        months.insert("2025-12".to_string(), b(2, 1, 1));
        let reply = ArchiveSummaryReply::from_index(9, months);
        assert_eq!(
            reply.months.keys().map(String::as_str).collect::<Vec<_>>(),
            vec!["2025-12", "2026-02"],
            "月份按键升序"
        );
        assert_eq!(reply.non_bg_total, 5);
        assert_eq!(reply.bg_total, 4);
        assert_eq!(reply.first_month.as_deref(), Some("2025-12"));
        assert_eq!(reply.last_month.as_deref(), Some("2026-02"));
        assert_eq!(
            s(&reply),
            r#"{"total":9,"months":{"2025-12":{"w":2,"l":1,"tied":1,"total":4},"2026-02":{"w":1,"l":0,"tied":0,"total":1}},"nonBgTotal":5,"bgTotal":4,"firstMonth":"2025-12","lastMonth":"2026-02"}"#
        );
        let back: ArchiveSummaryReply = serde_json::from_str(&s(&reply)).expect("反序列化");
        assert_eq!(back, reply);

        // 只有战棋归档：months 为空，范围缺省，全部算战棋
        let bg_only = ArchiveSummaryReply::from_index(3, IndexMap::new());
        assert_eq!((bg_only.non_bg_total, bg_only.bg_total), (0, 3));
        assert_eq!(
            s(&bg_only),
            r#"{"total":3,"months":{},"nonBgTotal":0,"bgTotal":3}"#
        );
        // 没有归档
        assert_eq!(
            s(&ArchiveSummaryReply::from_index(0, IndexMap::new())),
            r#"{"total":0,"months":{},"nonBgTotal":0,"bgTotal":0}"#
        );
        // 索引不自洽（months 之和大于 total）：战棋局数记 0，不出负数
        let mut odd = IndexMap::new();
        odd.insert("2026-01".to_string(), b(3, 0, 0));
        assert_eq!(ArchiveSummaryReply::from_index(2, odd).bg_total, 0);
    }
}
