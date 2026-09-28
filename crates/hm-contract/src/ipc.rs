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
//!
//! 2026-09-24 起本文件在 `hm-contract`（原 `crates/hm-core/src/ipc.rs`，WASM 重写批 0），
//! `hm_core::ipc` 全量重导出。这里只留纯类型与无业务计算的构造辅助（[`IpcResult::success`] 一类）；
//! 带派生计算的构造留在 hm-core——`ArchiveSummaryReply` 的派生是 `hm_core::ipc::archive_summary_from_index`。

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
}

/* ═══════════════ IR2-A-04 / IR2-C-05：命令回包类型化（r7-infra 追加段） ═══════════════
 *
 * 本段整体追加在文件末尾，便于 r7-wasm0a 抽 `hm-contract` 时整段迁走（与上面的类型同一个模块）。
 *
 * - `IpcReply<T>`：「本命令的数据形状 `T`，或失败信封 `IpcResult`」——命令体改为返回它之后，
 *   宿主侧的回包形状在编译期落到具名类型上（此前 62 条命令全是 `Result<Value, ()>`，IR2-A-04）。
 * - 四类此前渲染层手写形状的回包（IR2-C-05）：竞技场轮次行、卡组战绩、原型对阵矩阵、原型库刷新
 *   报告。矩阵 / 刷新两族的结构体原在 `hm-data`（`archetypes::{db, matrix, draft, refresh}`），
 *   卡组战绩原在 `hm-data::matches::store`，竞技场参考榜条目原在 `hm-data::cloud::parse`：定义移到这里
 *   （契约只在一处），`hm-data` 经 `pub use` 保留旧路径，字段与 serde 口径逐字照搬（线上字节不变）。
 */

/// 一条命令的回包：本命令的数据形状 `T`，或失败信封 [`IpcResult`]（越权 `forbidden`、入参非法
/// `invalid`、存储不可用等）。
///
/// `untagged`：线上字节就是 `T` 或 `{ ok: false, error }` 本身，与改造前手拼的 `Value` 逐字节相同。
/// 反序列化（WASM 前端）按声明顺序先试 `Data`：本段各 `T` 都有 `IpcResult` 没有的必填字段，失败信封
/// 不会被误读成数据。泛型不导出到 TS——TS 宿主桥按数据形状声明返回类型（失败信封只在越权 / 非法入参
/// 时出现，渲染层按 `ok === false` 兜底）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum IpcReply<T> {
    /// 本命令的数据形状。
    Data(T),
    /// 失败信封。
    Failed(IpcResult),
}

impl<T> IpcReply<T> {
    /// `{ ok: false, error: <code> }`
    #[must_use]
    pub fn failed(code: &str) -> Self {
        Self::Failed(IpcResult::failure(code))
    }
}

/* ───────────── 原型对阵矩阵（`get-archetype-matrix`，原 `hm_data::archetypes::matrix` / `db`） ───────────── */

/// 当前生效的原型库文件来自哪里（WP-4A：界面如实写明来源，刷新后可撤销）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ArchetypeOrigin {
    /// 没有任何可用文件（库为空）。
    #[default]
    None,
    /// 随包 `data/archetypes.json`（人工策展）。
    Bundled,
    /// 用户目录里手工放的 `archetypes.json`。
    User,
    /// 用户目录里由应用内「刷新原型库」确认写入的文件（带 `_source` 标记）。
    Refreshed,
}

ipc_contract! {
    /// 对阵矩阵（`get-archetype-matrix` 的返回，裸对象）。
    pub struct ArchetypeMatrix {
        /// 列：我的卡组。
        pub decks: Vec<ArchetypeMatrixDeck>,
        /// 行：对手原型（按场次降序，「未识别」在最后）。
        pub rows: Vec<ArchetypeMatrixRow>,
        /// 进入统计的构筑 PvP 对局数。
        pub total: i64,
        /// 其中判出了原型的。
        pub identified: i64,
        /// 其中原型来自离线回填的。
        pub backfilled: i64,
        /// 统计范围：`active` / `all`（含归档）。
        pub scope: String,
        /// 当前原型库（界面写明来源与补丁号）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub library: Option<ArchetypeLibraryInfo>,
    }
}

ipc_contract! {
    /// 当前生效的原型库。
    pub struct ArchetypeLibraryInfo {
        pub origin: ArchetypeOrigin,
        /// 原型条目数。
        pub count: i64,
        /// 标注的补丁号（如 `36.6`）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub patch: Option<String>,
    }
}

ipc_contract! {
    /// 矩阵的一列（一套卡组，同牌表的多个卡组码已合并）。
    pub struct ArchetypeMatrixDeck {
        /// 牌表指纹（解不出时是卡组码原文；没有卡组码时是 `name:<卡组名>`；都没有为空串）。
        pub key: String,
        /// 最近一局用的卡组名。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub name: Option<String>,
        /// 我方职业（最近一局）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub klass: Option<String>,
        /// 这套卡组在范围内的场次。
        pub games: i64,
        /// 「其他卡组」合并列。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub other: Option<bool>,
    }
}

ipc_contract! {
    /// 矩阵的一行（一个对手原型；`id` 为空串 = 未识别）。
    pub struct ArchetypeMatrixRow {
        pub id: String,
        /// 当前原型库里的名字；库里没有这个 id 时就是 id；未识别行为空串（界面给文案）。
        pub name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub klass: Option<String>,
        /// 这一行合计。
        pub total: MatchSummaryBucket,
        /// 与 `decks` 逐列对齐。
        pub cells: Vec<MatchSummaryBucket>,
        /// 其中离线回填的局数。
        pub backfilled: i64,
        /// 其中判定存疑的局数。
        pub ambiguous: i64,
    }
}

/* ───────────── 原型库刷新（`refresh-archetypes`，原 `hm_data::archetypes::draft` / `refresh`） ───────────── */

/// 云端切片。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DraftSlice {
    pub format: String,
    pub rank: String,
    pub time: String,
}

/// 将新增的一个原型（已转成正式条目的形状）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct DraftAddition {
    pub id: String,
    pub cloud_id: i64,
    pub klass: String,
    pub name: String,
    pub core_cards: Vec<DraftAdditionCard>,
    pub total_games: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub winrate: Option<f64>,
    /// 因与同职业已有原型重叠而去掉的核心卡；没有时缺省（原为「空数组不写出」的 `Vec`，
    /// IR2-C-05 改 `Option` 让生成物是 `droppedOverlap?: Array<string>`，线上字节不变）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dropped_overlap: Option<Vec<String>>,
}

/// [`DraftAddition::core_cards`] 的元素。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct DraftAdditionCard {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub per_game: f64,
}

/// 云端有、本地没有、但没法直接收录的原型。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DraftSkipped {
    pub cloud_id: i64,
    pub name: String,
    pub total_games: f64,
    pub reason: DraftSkipReason,
}

/// [`DraftSkipped::reason`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DraftSkipReason {
    /// 明细没拉到（没有核心卡可用）。
    Detail,
    /// 核心卡多数职业推不出来（并列或全中立）。
    Class,
    /// 去掉与同职业已有原型重叠的牌后不足 `DRAFT_MIN_CORE_CARDS` 张（`hm_data::archetypes::draft`）。
    Cores,
    /// 拼出来的条目过不了加载器校验。
    Invalid,
}

/// 对账报告。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ArchetypeDiffReport {
    /// 本地条目在云端 top 中找不到同名者——环境版本可能已翻篇。
    pub likely_stale: Vec<StaleLocal>,
    /// 云端 top 中本地没有的原型——候选新增。
    pub missing_locally: Vec<MissingLocal>,
    /// 本地 `coreCards` 里 HSJSON 查不到的 id——多半是笔误或已轮换。
    pub unknown_core_cards: Vec<UnknownCoreCard>,
}

/// [`ArchetypeDiffReport::likely_stale`] 的元素。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct StaleLocal {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name_en: Option<String>,
}

/// [`ArchetypeDiffReport::missing_locally`] 的元素。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct MissingLocal {
    pub cloud_id: i64,
    pub name: String,
    pub total_games: f64,
}

/// [`ArchetypeDiffReport::unknown_core_cards`] 的元素。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UnknownCoreCard {
    pub archetype_id: String,
    pub card_id: String,
}

/// `refresh-archetypes { action: "draft" }` 的报告：草稿（`archetypes.draft.json`）去掉候选库本体
/// `library` 与 `_draft` / `_comment` 两个文件内标记，加 `ok: true`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct ArchetypeRefreshReport {
    /// 恒 `true`（TS 生成字面量，渲染层按 `ok` 区分成功报告与失败信封）
    #[cfg_attr(feature = "ts-export", ts(type = "true"))]
    pub ok: bool,
    /// 候选库内容的摘要（确认时核对：界面看到的就是要写入的）。
    pub draft_id: String,
    pub generated_at: i64,
    pub source: String,
    pub slice: DraftSlice,
    /// 刷新前原型库标注的补丁号。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_patch: Option<String>,
    /// 上游当前构筑补丁号（写进候选库的 `patch`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream_patch: Option<String>,
    /// 刷新前的原型数。
    pub local_count: i64,
    /// 这次看了云端多少个原型。
    pub cloud_count: i64,
    pub report: ArchetypeDiffReport,
    pub additions: Vec<DraftAddition>,
    pub skipped: Vec<DraftSkipped>,
    /// 明细拉取失败的云端原型 id。
    pub detail_failures: Vec<i64>,
}

/// `refresh-archetypes { action: "apply" }` 成功：写入了几个新增原型、写入后的原型库条目数。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ArchetypeRefreshApplied {
    /// 恒 `true`
    #[cfg_attr(feature = "ts-export", ts(type = "true"))]
    pub ok: bool,
    pub added: i64,
    pub count: i64,
}

/// `refresh-archetypes { action: "revert" }` 成功：撤销后生效的原型库来源。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ArchetypeRefreshReverted {
    /// 恒 `true`
    #[cfg_attr(feature = "ts-export", ts(type = "true"))]
    pub ok: bool,
    pub origin: ArchetypeOrigin,
}

/// `refresh-archetypes` 的回包：三种动作各自的成功形状，或失败信封（`cloudDisabled` /
/// `cardsNotReady` / `fetchFailed` / `writeFailed` / `noDraft` / `stale` / `invalid` / `notRefreshed` /
/// `forbidden`）。`untagged`，线上字节即各变体本身。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
#[expect(
    clippy::large_enum_variant,
    reason = "一次性 IPC 回包，按值即发即弃；装箱会让 ts-rs 与线上字节形状之外多一层间接，收益为零"
)]
pub enum ArchetypeRefreshReply {
    Report(ArchetypeRefreshReport),
    Applied(ArchetypeRefreshApplied),
    Reverted(ArchetypeRefreshReverted),
    Failed(IpcResult),
}

impl ArchetypeRefreshReply {
    /// `{ ok: false, error: <code> }`
    #[must_use]
    pub fn failed(code: &str) -> Self {
        Self::Failed(IpcResult::failure(code))
    }

    /// 是否成功（渲染层同样只看 `ok`）。
    #[must_use]
    pub fn is_ok(&self) -> bool {
        !matches!(self, Self::Failed(r) if !r.ok)
    }
}

/* ───────────── 卡组战绩（`get-deck-stats`，原 `hm_data::matches::store::DeckStats`） ───────────── */

/// 一套卡组的战绩（TS `DeckStats`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeckStats {
    /// 始终基于活动集（`active`），不复用战绩页当前筛选。
    pub scope: String,
    /// 活动集上限（前端据此解释 scope）。
    pub active_limit: i64,
    /// 牌表指纹；解不出时回退卡组码原文。
    pub list_key: String,
    /// 胜。
    pub w: i64,
    /// 负。
    pub l: i64,
    /// 平。
    pub tied: i64,
    /// 总场次。
    pub total: i64,
    /// 胜率（百分比整数）。
    pub rate: i64,
    /// 按对手职业分桶。
    pub by_opp: IndexMap<String, MatchSummaryBucket>,
    /// 命中记录里有多少是靠卡组名聚进来的（牌表指纹对不上）；0 表示纯精确匹配。
    pub by_name_count: i64,
}

/// `get-deck-stats` 成功：`{ ok: true, error: null, stats }`（失败走 [`IpcReply::Failed`]：`baddata` / `forbidden`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeckStatsReply {
    /// 恒 `true`
    #[cfg_attr(feature = "ts-export", ts(type = "true"))]
    pub ok: bool,
    /// 恒 `null`（恒写出：渲染层按键存在判定）
    #[cfg_attr(feature = "ts-export", ts(type = "null"))]
    pub error: Option<String>,
    pub stats: DeckStats,
}

impl DeckStatsReply {
    /// `{ ok: true, error: null, stats }`
    #[must_use]
    pub fn of(stats: DeckStats) -> Self {
        Self {
            ok: true,
            error: None,
            stats,
        }
    }
}

/* ───────────── 竞技场轮次行（`get-arena-runs` 的元素，IR2-C-05 / IR2-A-04） ───────────── */

/// 竞技场选牌参考条目（`wr` 已是 0–100；原 `hm_data::cloud::parse::ArenaRefCard`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct ArenaRefCard {
    pub card_id: String,
    pub name: String,
    pub cost: f64,
    pub klass: String,
    pub wr: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pick_rate: Option<f64>,
    /// `wr` 来自 `deckWr` 还是 `drawnWr`（deck 优先）：`deck` / `drawn`。
    pub wr_kind: String,
    /// 当前 `wr` 对应的真实样本数。
    pub n: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deck_n: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drawn_n: Option<f64>,
    pub offered_n: f64,
    /// 排序使用的 95% Wilson 下界（0–100）。
    pub wr_lower_bound: f64,
}

/// `get-arena-runs` 行上的一条备牌区（IR2-I-08）：[`crate::types::ArenaSideboardEntry`] 补上宿主查到的
/// 卡名 / 费用 / 主人名，只列主人仍在这一轮牌表里的条目（`hm-app` 的 `arena_run_row`）。
/// 「组卡时并入牌库」类已按份数并进同一行的 `picks`，渲染层对它只写一行出处说明、不再重复列卡。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct ArenaRunSideboardRow {
    pub owner_card_id: String,
    /// 主人卡名（卡库查不到时是主人卡 id）
    pub owner_name: String,
    pub card_id: String,
    /// 卡名（卡库查不到时是卡 id）
    pub name: String,
    pub cost: i64,
    pub count: i64,
    /// 「组卡时并入牌库」类（指挥官贝阿特丽克丝）每张并入的份数（已按份数并进本行 `picks`，只供写出处说明）；其余类型缺省
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merge_copies: Option<i64>,
}

/// `get-arena-runs` 的一行：持久化的 [`crate::types::ArenaRun`] 各键，`picks` 换成逐抓评分，再挂上
/// 宿主算的胜负、赛制、评分、统计口径与参考榜（`hm-app` 的 `Stores::build_arena_run_rows`）；
/// 进行中且内存读到三选一时另挂 `offer`（`get-arena-runs` 命令体）。
///
/// 行此前由 `serde_json::to_value(run)` 逐键 `insert` 拼成、渲染层手写 `ArenaRunVM`——`statsContext`
/// 宿主一直在下发、TS 没有（IR2-A-04 所说的已漂移）。现在形状以本类型为准：`hm-app` 的
/// `arena_rows_conform_to_contract` 用例把真实构建出的行按本类型读回再写出，必须逐键相等（多一个未声明
/// 的键、少一个必填键、类型不符都红）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-export", ts(optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct ArenaRunRow {
    pub id: String,
    /// Arena.log 派生的稳定键（宿主自用：轮次绑定；渲染层不读）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_key: Option<String>,
    /// 同一轮的其他稳定 ID（宿主自用）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_key_aliases: Option<Vec<String>>,
    pub start_ts: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hero_card_id: Option<String>,
    /// 英雄卡名（卡库里查得到时）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hero_name: Option<String>,
    /// 逐抓评分（第 i 张只看见前 i-1 张；有权威牌集时按它展示，「组卡时并入牌库」类备牌区按份数并入）
    pub picks: Vec<crate::types::ArenaOfferCard>,
    /// 权威牌集快照（并入前的主牌区，IR2-I-08）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deck: Option<Vec<crate::types::ArenaDeckEntry>>,
    /// 地下竞技场重抽进行中
    #[serde(skip_serializing_if = "Option::is_none")]
    pub redrafting: Option<bool>,
    /// 本轮发生过重抽（宿主自用）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub redrafted: Option<bool>,
    /// 本轮用过的开局卡组码（宿主自用：归轮）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deck_codes: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<crate::types::ArenaMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done: Option<bool>,
    pub wins: i64,
    pub losses: i64,
    /// 赛制（D-15）：轮次模式 → 对局 gameType → 战绩推断
    pub format: crate::types::ArenaMode,
    /// 本地三选一投影套分均值；无评分缺省
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    /// 实际使用的云统计模式；缺失表示没有可用统计表
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stats_mode: Option<crate::types::ArenaStatsMode>,
    /// 实际使用的统计表：`global` 全职业表或职业分表
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stats_context: Option<crate::types::ArenaStatContext>,
    /// 进行中轮次的云端高胜率参考（职业 + 中立，按 wr 降序最多 30）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ref_cards: Option<Vec<ArenaRefCard>>,
    /// 开局码里的备牌区（IR2-I-08，[`ArenaRunSideboardRow`]）；没有时缺省
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sideboards: Option<Vec<ArenaRunSideboardRow>>,
    /// 当前三选一评分（仅进行中且内存读到候选）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offer: Option<crate::types::ArenaOfferVM>,
}

#[cfg(test)]
mod r7_infra_tests {
    use serde_json::json;

    use super::*;

    /// 失败信封与数据形状各自原样写出（untagged）；读回时数据形状不被误读成信封，反之亦然。
    #[test]
    fn ipc_reply_is_wire_transparent() {
        let failed: IpcReply<DeckStatsReply> = IpcReply::failed("forbidden");
        assert_eq!(
            serde_json::to_value(&failed).expect("序列化"),
            json!({ "ok": false, "error": "forbidden" })
        );
        let stats = DeckStats {
            scope: "active".into(),
            active_limit: 2000,
            list_key: "k".into(),
            w: 1,
            l: 0,
            tied: 0,
            total: 1,
            rate: 100,
            by_opp: IndexMap::new(),
            by_name_count: 0,
        };
        let ok: IpcReply<DeckStatsReply> = IpcReply::Data(DeckStatsReply::of(stats));
        let v = serde_json::to_value(&ok).expect("序列化");
        assert_eq!(v["ok"], json!(true));
        assert_eq!(v["error"], serde_json::Value::Null, "error 恒写出 null");
        assert_eq!(v["stats"]["activeLimit"], json!(2000));
        let back: IpcReply<DeckStatsReply> = serde_json::from_value(v).expect("读回");
        assert_eq!(back, ok);
        let back_failed: IpcReply<DeckStatsReply> =
            serde_json::from_value(json!({ "ok": false, "error": "baddata" })).expect("读回");
        assert_eq!(back_failed, IpcReply::failed("baddata"));
    }

    /// 刷新三种成功形状与失败信封的线上字节（与改造前 `json!` 手拼同键）。
    #[test]
    fn archetype_refresh_replies_serialize_like_the_hand_built_json() {
        assert_eq!(
            serde_json::to_value(ArchetypeRefreshReply::Applied(ArchetypeRefreshApplied {
                ok: true,
                added: 2,
                count: 31,
            }))
            .expect("序列化"),
            json!({ "ok": true, "added": 2, "count": 31 })
        );
        assert_eq!(
            serde_json::to_value(ArchetypeRefreshReply::Reverted(ArchetypeRefreshReverted {
                ok: true,
                origin: ArchetypeOrigin::Bundled,
            }))
            .expect("序列化"),
            json!({ "ok": true, "origin": "bundled" })
        );
        let failed = ArchetypeRefreshReply::failed("cloudDisabled");
        assert!(!failed.is_ok());
        assert_eq!(
            serde_json::to_value(&failed).expect("序列化"),
            json!({ "ok": false, "error": "cloudDisabled" })
        );
    }

    /// `droppedOverlap` 由「空 Vec 不写出」改为 `Option`：旧草稿文件（有 / 无该键）都能读回，写出口径不变。
    #[test]
    fn draft_addition_dropped_overlap_stays_wire_compatible() {
        let with = json!({
            "id": "a", "cloudId": 1, "klass": "MAGE", "name": "n",
            "coreCards": [{ "id": "C1", "perGame": 1.0 }], "totalGames": 10.0,
            "droppedOverlap": ["D1"]
        });
        let a: DraftAddition = serde_json::from_value(with.clone()).expect("读回");
        assert_eq!(a.dropped_overlap, Some(vec!["D1".to_string()]));
        assert_eq!(serde_json::to_value(&a).expect("序列化"), with);
        let without = json!({
            "id": "a", "cloudId": 1, "klass": "MAGE", "name": "n",
            "coreCards": [], "totalGames": 10.0
        });
        let b: DraftAddition = serde_json::from_value(without.clone()).expect("读回");
        assert_eq!(b.dropped_overlap, None);
        assert_eq!(serde_json::to_value(&b).expect("序列化"), without);
    }
}

/* ───────────── 状态流的每窗 Channel（`subscribe-state-stream`，WASM 批 0 ②，w0-channel） ───────────── */
/*
 * 三条状态流（`i18n` 字典 / `state-shard` 分片 / `state` 热帧）此前一律全局 `emit_str`：tauri 在**每个**
 * 有该事件 JS 监听的 webview 里把整份载荷当 JS 字面量 `eval` 一次。改为每窗一条 `tauri::ipc::Channel`
 * 之后，宿主只往订阅了的那扇窗写**原始字节**，渲染层自己解析（TS 桥 `JSON.parse`；hm-ui 在 wasm 里
 * `serde_json::from_slice`，不再先过一遍 JS 对象）。
 *
 * 帧格式（[`STATE_STREAM_FORMAT`] = 1）：每条消息 = 1 字节流标签（[`StreamKind::tag`]）+ 该流载荷的
 * UTF-8 JSON，载荷与事件路径的 `payload` **逐字节相同**（热帧 `{"seq":N,…}`、分片 `{键: 值}`、整本字典）。
 * 同一扇窗三条流共用一条 Channel：tauri 的 JS `Channel` 按消息 index 重排，到达顺序 = 宿主发出顺序
 * （字典 → 分片 → 热帧），事件路径的三条硬约束（顺序 / 去重 / 补发）原样成立。
 *
 * 订阅：`invoke('subscribe_state_stream', { onFrame: new __TAURI__.core.Channel() })`，回包
 * `IpcReply<StateStreamSubscribed>`。之后 `renderer-ready` 的整份补发也走这条 Channel。宿主按窗口 label
 * 记一条订阅：同一扇窗再订阅（页面重载）即替换旧的；窗口销毁 / 页面开始重载 / 写失败时摘掉。
 * 没订阅的窗口照旧收全局事件（回落路径：替身宿主没有 `Channel`、订阅被拒）。
 */

/// 状态流 Channel 的帧格式版本（[`StateStreamSubscribed::format`]）。渲染层只认识自己那一版：
/// 回包里的版本对不上就不用 Channel、退回事件路径。
pub const STATE_STREAM_FORMAT: u32 = 1;

/// 状态流 Channel 上的三种消息（与事件路径的三个事件名一一对应）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StreamKind {
    /// 整本 i18n 字典（事件 `i18n`）
    I18n,
    /// 变了的那几片分片（事件 `state-shard`）
    Shard,
    /// 热帧（事件 `state`，带 `seq`）
    State,
}

impl StreamKind {
    /// 全部三种，按同一次广播里的发出顺序。
    pub const ALL: [StreamKind; 3] = [StreamKind::I18n, StreamKind::Shard, StreamKind::State];

    /// 消息首字节（ASCII：`i` / `h` / `s`；TS 桥 `STATE_STREAM_TAGS` 与之对拍）。
    #[must_use]
    pub const fn tag(self) -> u8 {
        match self {
            StreamKind::I18n => b'i',
            StreamKind::Shard => b'h',
            StreamKind::State => b's',
        }
    }

    /// 首字节 → 流；不认识的标签返回 `None`（渲染层丢弃该条）。
    #[must_use]
    pub const fn from_tag(tag: u8) -> Option<Self> {
        match tag {
            b'i' => Some(StreamKind::I18n),
            b'h' => Some(StreamKind::Shard),
            b's' => Some(StreamKind::State),
            _ => None,
        }
    }

    /// 对应的事件名（回落路径与宿主的 `Emit::channel` 用的就是它）。
    #[must_use]
    pub const fn event(self) -> &'static str {
        match self {
            StreamKind::I18n => "i18n",
            StreamKind::Shard => "state-shard",
            StreamKind::State => "state",
        }
    }

    /// 事件名 → 流；别的事件（热键 / 剪贴板 / 聚焦……）不走状态流 Channel，返回 `None`。
    #[must_use]
    pub fn from_event(event: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.event() == event)
    }
}

/// 编一条状态流消息：标签字节 + 载荷 JSON 原样。
#[must_use]
pub fn encode_stream_message(kind: StreamKind, json: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(json.len() + 1);
    out.push(kind.tag());
    out.extend_from_slice(json.as_bytes());
    out
}

/// 拆一条状态流消息：`(流, 载荷 JSON 字节)`；空消息 / 不认识的标签返回 `None`。
#[must_use]
pub fn decode_stream_message(bytes: &[u8]) -> Option<(StreamKind, &[u8])> {
    let (&tag, body) = bytes.split_first()?;
    StreamKind::from_tag(tag).map(|kind| (kind, body))
}

ipc_contract! {
    /// `subscribe-state-stream` 的成功回包：`{ ok: true, format }`。`format` 是宿主写出的帧格式版本
    /// （[`STATE_STREAM_FORMAT`]），渲染层不认识就退回事件路径；失败（越权 `forbidden`）走
    /// `IpcReply::Failed` 的 `{ ok: false, error }` 信封。
    pub struct StateStreamSubscribed {
        pub ok: bool,
        pub format: u32,
    }
}

#[cfg(test)]
mod w0_channel_tests {
    use serde_json::json;

    use super::*;

    /// 帧格式：标签 + 载荷原样；拆回来与编进去的一致；空消息 / 未知标签拆不出来。
    #[test]
    fn stream_messages_round_trip_and_reject_garbage() {
        for kind in StreamKind::ALL {
            let payload = r#"{"seq":7,"game":{"turn":3},"name":"火球术"}"#;
            let bytes = encode_stream_message(kind, payload);
            assert_eq!(bytes[0], kind.tag());
            assert_eq!(&bytes[1..], payload.as_bytes(), "载荷逐字节不变");
            let (back, body) = decode_stream_message(&bytes).expect("拆得开");
            assert_eq!(back, kind);
            let parsed: serde_json::Value = serde_json::from_slice(body).expect("载荷是 JSON");
            assert_eq!(parsed["game"]["turn"], json!(3));
            assert_eq!(StreamKind::from_tag(kind.tag()), Some(kind));
            assert_eq!(StreamKind::from_event(kind.event()), Some(kind));
        }
        assert_eq!(decode_stream_message(&[]), None);
        assert_eq!(decode_stream_message(b"x{}"), None);
        assert_eq!(StreamKind::from_event("overlay-hotkey"), None);
        // 标签是互不相同的 ASCII 字母（TS 桥按 charCode 分流）
        let tags: std::collections::BTreeSet<u8> =
            StreamKind::ALL.iter().map(|k| k.tag()).collect();
        assert_eq!(tags.len(), 3);
        assert!(tags.iter().all(u8::is_ascii_lowercase));
        // 事件名与宿主 `hm-app::state` 的三个通道常量同值（那边另有对拍用例）
        assert_eq!(
            StreamKind::ALL.map(StreamKind::event),
            ["i18n", "state-shard", "state"]
        );
    }

    /// 回包的线上形状：成功 `{ ok: true, format: 1 }`；失败走信封；wasm 端 untagged 读回不混淆。
    #[test]
    fn subscribe_reply_is_wire_transparent() {
        let ok: IpcReply<StateStreamSubscribed> = IpcReply::Data(StateStreamSubscribed {
            ok: true,
            format: STATE_STREAM_FORMAT,
        });
        let v = serde_json::to_value(&ok).expect("序列化");
        assert_eq!(v, json!({ "ok": true, "format": 1 }));
        let back: IpcReply<StateStreamSubscribed> = serde_json::from_value(v).expect("读回");
        assert_eq!(back, ok);
        let failed: IpcReply<StateStreamSubscribed> =
            serde_json::from_value(json!({ "ok": false, "error": "forbidden" })).expect("读回");
        assert_eq!(failed, IpcReply::failed("forbidden"));
    }
}
