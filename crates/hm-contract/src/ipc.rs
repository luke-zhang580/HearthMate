//! IPC 返回形状（D-1 / S7「IPC 返回值类型化」）。
//!
//! 此前 58 条命令一律返回手拼的 `serde_json::Value`，渲染层 `MainApi` / `OverlayApi` 的返回类型
//! 是另一份手写的内联字面量——两边各写各的，形状对不上也没人红（审阅 C1「手拼 JSON 契约」）。
//! 这里把**宿主自己拼的**返回形状定义成契约类型：hm-app 的 `ipc::reply` 与各命令体按它们构造
//! 再序列化，渲染层（`hm-ui`）按同一份类型解码。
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
//! 调用方直接从这里引。这里只留纯类型与无业务计算的构造辅助（[`IpcResult::success`] 一类）；
//! 带派生计算的构造留在 hm-core——`ArchiveSummaryReply` 的派生是 `hm_core::ipc::archive_summary_from_index`。

use indexmap::IndexMap;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub use crate::counters::CounterSide;
pub use crate::skin::draft::{SkinBuiltinPreset, SkinDraftInput, SkinDraftReply};

use crate::match_views::ArchetypeCellVM;
use crate::types::{
    CoinPlay, MatchMulliganViewVM, MatchPlayedCard, MatchSummaryBucket, MatchTimelinePlay, UiText,
    WlBarRowVM,
};

/// 本模块结构体共用的 derive 组合（同 `types.rs` 的 `contract!`）。
macro_rules! ipc_contract {
    ($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub struct $name { $($body)* }
    };
}

/// IPC 失败回包的错误码（`{ ok: false, error }` 的 `error`）：宿主只按枚举出码，渲染层按 [`IpcErrorCode::as_str`] 比对。
/// 线上名一律 camelCase，只由 `as_str` 给出。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IpcErrorCode {
    /// 入参不对
    Invalid,
    /// 越权：这扇窗不许调这条命令
    Forbidden,
    /// 写盘失败
    Write,
    /// 用户在对话框里取消了
    Cancel,
    /// 宿主这一侧还没就绪（引擎 / 窗口 / 侧车 / 系统外壳不可用）
    Unavailable,
    /// 其余失败
    Error,
    /// 没有可用的内容（卡组库为空、备份包为空、文件为空）
    Empty,
    /// 同类操作在途
    Busy,
    /// 调用太频繁
    Rate,
    /// 要的东西不存在
    NotFound,
    /// 拒绝访问
    Denied,
    /// 磁盘空间不足
    NoSpace,
    /// 读写出错
    Io,
    /// 文件损坏
    Corrupt,
    /// 功能已关闭
    Disabled,
    /// 载荷形状不对
    BadData,
    /// 卡组码抠不出 / 解不开
    BadCode,
    /// 文件扩展名不对
    BadExt,
    /// 文件太大
    TooBig,
    /// 当前没有卡组
    NoDeck,
    /// 卡组库里没有与当前不同的牌表
    NoOther,
    /// 卡组库已满
    Limit,
    /// 卡组库启动时读失败，本次会话拒写
    DeckLibraryLoadFailed,
    /// 卡牌数据下载失败
    Download,
    /// 没选职业
    NoClass,
    /// 卡库不可用
    CardsUnavailable,
    /// 这个职业找不到英雄
    HeroMissing,
    /// 安装目录：路径形状不对
    Shape,
    /// 安装目录：目录不存在
    Missing,
    /// 安装目录：不是炉石目录
    NotHs,
    /// 恢复备份：还没选好要恢复的备份
    NotPrepared,
    /// 清除战绩：清除前备份失败
    Backup,
    /// 清除战绩：清除前冲刷失败
    Flush,
    /// 已存盘，但写剪贴板失败
    Clipboard,
    /// 状态流确认：确认的是上一条订阅
    StaleSub,
    /// 状态流确认：确认的字节数越界
    OutOfRange,
    /// 状态流确认：这扇窗没有订阅
    NotSubscribed,
    /// 原型库：云统计已关闭
    CloudDisabled,
    /// 原型库：卡库还没就绪
    CardsNotReady,
    /// 原型库：拉取失败
    FetchFailed,
    /// 原型库：写盘失败
    WriteFailed,
    /// 原型库：没有待应用的草稿
    NoDraft,
    /// 原型库：草稿已过期
    Stale,
    /// 原型库：还没刷新过
    NotRefreshed,
    /// Twitch：本构建没配应用 ID
    NoClientId,
    /// Twitch：连不上 / 超时 / 客户端建不起来
    Network,
    /// Twitch：回了认不出的错误状态
    Http,
    /// Twitch：回包形状不对
    BadReply,
    /// Twitch：没有等待中的流程，或已被新的流程取代
    NotWaiting,
    /// Twitch：系统浏览器打不开
    Open,
    /// Twitch：凭据管理器里的续期记录读写失败
    Secret,
    /// Twitch：refresh token 被撤销，令牌已清
    Revoked,
    /// Twitch：续期换上了新令牌，但新的续期记录没存下
    RefreshLost,
}

impl IpcErrorCode {
    /// 线上名（camelCase）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        use IpcErrorCode as C;
        match self {
            C::Invalid => "invalid",
            C::Forbidden => "forbidden",
            C::Write => "write",
            C::Cancel => "cancel",
            C::Unavailable => "unavailable",
            C::Error => "error",
            C::Empty => "empty",
            C::Busy => "busy",
            C::Rate => "rate",
            C::NotFound => "notFound",
            C::Denied => "denied",
            C::NoSpace => "noSpace",
            C::Io => "io",
            C::Corrupt => "corrupt",
            C::Disabled => "disabled",
            C::BadData => "badData",
            C::BadCode => "badCode",
            C::BadExt => "badExt",
            C::TooBig => "tooBig",
            C::NoDeck => "noDeck",
            C::NoOther => "noOther",
            C::Limit => "limit",
            C::DeckLibraryLoadFailed => "deckLibraryLoadFailed",
            C::Download => "download",
            C::NoClass => "noClass",
            C::CardsUnavailable => "cardsUnavailable",
            C::HeroMissing => "heroMissing",
            C::Shape => "shape",
            C::Missing => "missing",
            C::NotHs => "notHs",
            C::NotPrepared => "notPrepared",
            C::Backup => "backup",
            C::Flush => "flush",
            C::Clipboard => "clipboard",
            C::StaleSub => "staleSub",
            C::OutOfRange => "outOfRange",
            C::NotSubscribed => "notSubscribed",
            C::CloudDisabled => "cloudDisabled",
            C::CardsNotReady => "cardsNotReady",
            C::FetchFailed => "fetchFailed",
            C::WriteFailed => "writeFailed",
            C::NoDraft => "noDraft",
            C::Stale => "stale",
            C::NotRefreshed => "notRefreshed",
            C::NoClientId => "noClientId",
            C::Network => "network",
            C::Http => "http",
            C::BadReply => "badReply",
            C::NotWaiting => "notWaiting",
            C::Open => "open",
            C::Secret => "secret",
            C::Revoked => "revoked",
            C::RefreshLost => "refreshLost",
        }
    }
}

impl From<IpcErrorCode> for String {
    fn from(code: IpcErrorCode) -> Self {
        code.as_str().to_owned()
    }
}

impl std::fmt::Display for IpcErrorCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

ipc_contract! {
    /// `{ ok, error }`：成功 `error: null`、失败 `error: <错误码>`（TS `ipcOk` / `ipcErr` 一族）。
    ///
    /// `error` **恒写出**：渲染层按「键存在」判定，缺省与 `null` 不同义。
    pub struct IpcResult {
        pub ok: bool,
        pub error: Option<String>,
        /// 失败短因（r13，b2-09）：宿主按错误类别（`ErrKind`，源头判定）写 `err.kind.*` 键；判不出类别的按原文兜底——
        /// 像系统错误串的写 `err.kind.other`、其余写原文（`raw`）。只有宿主手上有失败原因时才给
        ///（`refresh-cards` 本次强制下载失败），渲染层把它拼进自己的失败句子；缺省不写，线上字节与旧版相同。装箱：本信封
        /// 嵌在多个回包枚举里（`IpcReply::Failed` / `ArchetypeRefreshReply::Failed`），不让它把枚举撑大
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub reason: Option<Box<UiText>>,
    }
}

impl IpcResult {
    /// `{ ok: true, error: null }`
    #[must_use]
    pub fn success() -> Self {
        Self {
            ok: true,
            error: None,
            reason: None,
        }
    }

    /// `{ ok: false, error: <code> }`
    #[must_use]
    pub fn failure(code: IpcErrorCode) -> Self {
        Self {
            ok: false,
            error: Some(code.into()),
            reason: None,
        }
    }

    /// `{ ok: <flag>, error: null }`（TS `ipcOkFlag`）
    #[must_use]
    pub fn flag(ok: bool) -> Self {
        Self {
            ok,
            error: None,
            reason: None,
        }
    }

    /// 附上失败短因（[`IpcResult::reason`]）。
    #[must_use]
    pub fn with_reason(mut self, reason: UiText) -> Self {
        self.reason = Some(Box::new(reason));
        self
    }
}

ipc_contract! {
    /// 设置写入的结论（`set-lang` / `set-setting`，TS `ipcOkApplied`）：设置已落盘、但部分副作用
    /// 没生效时，失败的副作用名进 `applyErrors`；全部生效时与 [`IpcResult`] 同形。
    ///
    /// `skinIssues`（r10-accept-fix4 P3-2，只追加）：`set-setting` 补丁里的 `skinAdvancedJson` 没过宿主皮肤闸、
    /// 被摘掉时出现——该键没写、其余键照写（`ok: true`）；补丁只剩这一个键时回 `{ ok: false, error: "invalid" }`
    /// 也带上它。此前多键补丁照回 `ok`、只留一条 warn 日志，用户数据被静默丢弃。
    pub struct IpcApplied {
        pub ok: bool,
        pub error: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub apply_errors: Option<Vec<String>>,
        /// 被宿主皮肤闸摘掉的 `skinAdvancedJson` 的原因（该键没写）；缺省 = 没摘
        #[serde(skip_serializing_if = "Option::is_none")]
        pub skin_issues: Option<Vec<crate::skin::SkinIssueVM>>,
        /// 设置没写成（`error: "write"`）时的短因（外审 U5，口径同 [`IpcResult::reason`]）：落盘 IO 错误原文换成
        /// `err.kind.*` 键，启动时读失败、本次会话拒写为 `err.kind.readOnly`；缺省不写，线上字节与旧版相同
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub reason: Option<Box<UiText>>,
    }
}

ipc_contract! {
    /// 存盘类命令的结论（`export-matches-csv` / `export-match-replay` / `save-share-image` /
    /// `skin-export`，TS `ipcSavedPath`）：成功 `{ ok: true, path }`；失败沿用 `{ ok: false, error }`。
    /// 例外：`save-share-image` 落盘成功但写剪贴板失败时回 `{ ok: true, path, error: "clipboard" }`（外审 M1）。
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

ipc_contract! {
    /// 战绩列表的轻量行。持久化记录、备注正文与回放数组只在展开时按键读取。
    pub struct MatchPageRow {
        pub record_key: String,
        pub ts: i64,
        pub result: String,
        pub turns: i64,
        pub duration_sec: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub game_type: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_class: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_class: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_place: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_hero_name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_hero_base_id: Option<String>,
        /// 归档行只读；活动集不下发。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub archived: Option<bool>,
        pub has_note: bool,
    }
}

ipc_contract! {
    /// `get-match-page`：首页、向前分页或有界增量。`reset` 时完全替换旧列表。
    pub struct MatchPageReply {
        /// 当前范围内命中筛选的总条数
        pub total: i64,
        pub records: Vec<MatchPageRow>,
        /// 与本次查询同一存储快照的内容版本。
        pub revision: u64,
        pub reset: bool,
        /// 增量先删除这些键，再按 `(ts, recordKey)` 插入 records；同键可同时出现在两处。
        pub removed_keys: Vec<String>,
        /// 归档局数；**只在不含归档时出现**——「加载更早」据此判断后面还有没有东西可翻
        #[serde(skip_serializing_if = "Option::is_none")]
        pub archived: Option<i64>,
    }
}

/// `get-match-page` 入参缺 `limit`（或不是有限数）时的单页条数。
pub const MATCH_PAGE_DEFAULT_LIMIT: i64 = 500;
/// `get-match-page` 的单页条数上限：宿主入参校验与存储分页按同一个数夹紧。
pub const MATCH_PAGE_MAX_LIMIT: i64 = 1000;

ipc_contract! {
    /// `get-match-detail`：按稳定键读取活动集或归档明细，未知持久化字段不向渲染层透传。
    pub struct MatchDetailReply {
        pub record_key: String,
        pub revision: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck_name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub format_type: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub coin_play: Option<CoinPlay>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub note: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mulligan_view: Option<MatchMulliganViewVM>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub timeline: Option<Vec<MatchTimelinePlay>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_played: Option<Vec<MatchPlayedCard>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_played: Option<Vec<MatchPlayedCard>>,
        pub has_replay_source: bool,
    }
}

ipc_contract! {
    /// 官方构筑元数据中的备牌主人；未知子集不自动开放编辑。
    #[derive(Eq)]
    pub struct SideboardRule {
        pub max_sideboard_cards: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sideboard_subset: Option<String>,
        pub sideboard_ignores_class: bool,
        pub sideboard_cards_count_as_max: bool,
    }
}

ipc_contract! {
    /// 仅对官方分页实际覆盖的卡发送。缺省整个对象表示未核实，空对象表示已核实无特殊限制。
    #[derive(Eq)]
    pub struct DeckConstructionCard {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub copy_of_card_ids: Vec<i64>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub banned_from_sideboard: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub primary_beast: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sideboard: Option<SideboardRule>,
    }
}

ipc_contract! {
    /// `search-cards` 的一张牌。
    pub struct SearchCardRow {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub construction: Option<DeckConstructionCard>,
        /// 构筑符文需求；已知卡无符文时给零值，卡库信息缺失时缺省。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rune_cost: Option<crate::types::DeckRunes>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck_eligible: Option<bool>,
        /// 标准卡池事实；卡池过期或信息缺失时不作确定判断。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub standard_legal: Option<bool>,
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
        /// 多职业牌的全部职业（卡库 `classes`，NEW-w2-deck-matches-01）；单职业 / 中立牌缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub classes: Option<Vec<String>>,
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
    /// （`noClass` / `cardsUnavailable` / `heroMissing`）。
    pub struct HeroDbfReply {
        pub ok: bool,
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
        /// 非战棋归档的总胜率 0–100（平局不进分母；r10 补缺，TS `renderArchiveOverview`）；没有分出胜负的局时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub rate: Option<i64>,
        /// 非战棋归档的胜负平合计（`months` 各桶之和；胜率格的悬停说明用，r10 补缺）；`get-archive-summary` 恒给
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub non_bg_wl: Option<MatchSummaryBucket>,
        /// 按月横条（新 → 旧，同战绩表；胜率 / 色阶已算好）；`get-archive-summary` 恒给
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub month_rows: Option<Vec<WlBarRowVM>>,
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
        assert_eq!(
            s(&IpcResult::failure(IpcErrorCode::Invalid)),
            r#"{"ok":false,"error":"invalid"}"#
        );
        assert_eq!(s(&IpcResult::flag(false)), r#"{"ok":false,"error":null}"#);
        assert_eq!(
            s(&IpcApplied {
                ok: true,
                error: None,
                apply_errors: Some(vec!["syncTray".into()]),
                skin_issues: None,
                reason: None,
            }),
            r#"{"ok":true,"error":null,"applyErrors":["syncTray"]}"#
        );
        // P3-2：skinAdvancedJson 被宿主皮肤闸摘掉时原因随回包（追加在末尾；没摘时线上字节不变）
        assert_eq!(
            s(&IpcApplied {
                ok: true,
                error: None,
                apply_errors: None,
                skin_issues: Some(vec![crate::skin::SkinIssueVM {
                    code: crate::skin::SkinIssueCode::SchemaVersionInvalid,
                    params: None,
                }]),
                reason: None,
            }),
            r#"{"ok":true,"error":null,"skinIssues":[{"code":"schemaVersionInvalid"}]}"#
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
                standard_legal: None,
                card_id: "CS2_029".into(),
                name: "火球术".into(),
                cost: 4,
                dbf_id: Some(315),
                card_type: Some("SPELL".into()),
                ..SearchCardRow::default()
            }),
            r#"{"cardId":"CS2_029","name":"火球术","cost":4,"dbfId":315,"type":"SPELL"}"#
        );
        // NEW-w2-deck-matches-01：多职业追加在末尾；缺省时不占位（上一条与旧字节相同）
        let dual = SearchCardRow {
            standard_legal: None,
            card_id: "TST_DUAL".into(),
            name: "错配化石".into(),
            cost: 2,
            card_class: Some("HUNTER".into()),
            classes: Some(vec!["DEATHKNIGHT".into(), "HUNTER".into()]),
            ..SearchCardRow::default()
        };
        assert_eq!(
            s(&dual),
            r#"{"cardId":"TST_DUAL","name":"错配化石","cost":2,"cardClass":"HUNTER","classes":["DEATHKNIGHT","HUNTER"]}"#
        );
        assert_eq!(
            serde_json::from_str::<SearchCardRow>(&s(&dual)).expect("读回"),
            dual
        );
        assert_eq!(
            s(&DecodedDeckCard {
                standard_legal: None,
                dbf_id: 9,
                count: 2,
                classes: Some(vec!["MAGE".into(), "HUNTER".into()]),
                ..DecodedDeckCard::default()
            }),
            r#"{"dbfId":9,"count":2,"cardId":"","name":"","cost":0,"classes":["MAGE","HUNTER"]}"#
        );
    }

    /// 列表契约不包含持久化记录的重型字段，稳定键必填。
    #[test]
    fn match_page_row_contains_only_list_fields() {
        let row = MatchPageRow {
            ts: 1,
            result: "WON".into(),
            turns: 7,
            duration_sec: 300,
            record_key: "k1".into(),
            ..MatchPageRow::default()
        };
        let json = serde_json::to_value(&row).expect("序列化");
        assert_eq!(json["ts"], json!(1));
        assert_eq!(json["recordKey"], json!("k1"));
        assert_eq!(json.as_object().expect("对象").len(), 6);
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
/// 序列化 `untagged`：线上字节就是 `T` 或 `{ ok: false, error }` 本身，与改造前手拼的 `Value` 逐字节相同。
/// 反序列化（WASM 前端）手写，见下面的 `impl Deserialize`：按声明顺序先试 `Data`——本段各 `T` 都有
/// `IpcResult` 没有的必填字段，失败信封不会被误读成数据。泛型不导出到 TS——TS 宿主桥按数据形状声明返回
/// 类型（失败信封只在越权 / 非法入参时出现，渲染层按 `ok === false` 兜底）。
#[derive(Debug, Clone, PartialEq, Serialize)]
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
    pub fn failed(code: IpcErrorCode) -> Self {
        Self::Failed(IpcResult::failure(code))
    }
}

/// 与 `#[derive(Deserialize)] #[serde(untagged)]` 同序同义：先试 `Data(T)`、再试 `Failed(IpcResult)`，都不匹配时
/// 报 untagged 的原文案。不用 derive 的原因（w-size 报告 §10.6 / 写法规约 W-9）：untagged 先把输入缓冲成 serde
/// 内部的 `Content` 再逐变体试，WASM 前端里每个装进 `IpcReply` 的回包类型都因此多编一整份
/// `ContentRefDeserializer` 版（94da61de 实测这一路 151.8 KB raw）；这里先整体读成 `serde_json::Value`，再按
/// `&Value` 解，与 hm-ui 的整帧 / 命令解码共用一个后端。
///
/// 与 derive 版的差别只在非法输入上：同一对象里的重复键，`Content` 保留每一项（结构体报「duplicate field」），
/// `Value` 只留最后一项。宿主序列化不会产出重复键。
impl<'de, T: DeserializeOwned> Deserialize<'de> for IpcReply<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        if let Ok(data) = T::deserialize(&value) {
            return Ok(Self::Data(data));
        }
        IpcResult::deserialize(&value)
            .map(Self::Failed)
            .map_err(|_| {
                serde::de::Error::custom("data did not match any variant of untagged enum IpcReply")
            })
    }
}

/* ───────────── 原型对阵矩阵（`get-archetype-matrix`，原 `hm_data::archetypes::matrix` / `db`） ───────────── */

/// 当前生效的原型库文件来自哪里（WP-4A：界面如实写明来源，刷新后可撤销）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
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
        /// 其中原型来自升级后一次性重判的。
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
        /// 其中升级后重判的局数。
        pub backfilled: i64,
        /// 与 `cells` 逐格对齐的展示投影（胜率 / 色阶；r10 补缺，TS `archetypeMatrix.ts` 的
        /// `rateOf` / `fillBucketCell`）。宿主恒给。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub cell_views: Option<Vec<ArchetypeCellVM>>,
        /// 合计列的展示投影（同上）。宿主恒给。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub total_view: Option<ArchetypeCellVM>,
    }
}

/* ───────────── 原型库刷新（`refresh-archetypes`，原 `hm_data::archetypes::draft` / `refresh`） ───────────── */

/// 云端切片。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftSlice {
    pub format: String,
    pub rank: String,
    pub time: String,
}

/// 将新增的一个原型（已转成正式条目的形状）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// 因与同职业已有原型重叠而去掉的核心卡；没有时缺省、不写出。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dropped_overlap: Option<Vec<String>>,
}

/// [`DraftAddition::core_cards`] 的元素。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftAdditionCard {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub per_game: f64,
}

/// 云端有、本地没有、但没法直接收录的原型。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftSkipped {
    pub cloud_id: i64,
    pub name: String,
    pub total_games: f64,
    pub reason: DraftSkipReason,
}

/// [`DraftSkipped::reason`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
#[serde(rename_all = "camelCase")]
pub struct StaleLocal {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name_en: Option<String>,
}

/// [`ArchetypeDiffReport::missing_locally`] 的元素。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissingLocal {
    pub cloud_id: i64,
    pub name: String,
    pub total_games: f64,
}

/// [`ArchetypeDiffReport::unknown_core_cards`] 的元素。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnknownCoreCard {
    pub archetype_id: String,
    pub card_id: String,
}

/// `refresh-archetypes { action: "draft" }` 的报告：草稿（`archetypes.draft.json`）去掉候选库本体
/// `library` 与 `_draft` / `_comment` 两个文件内标记，加 `ok: true`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchetypeRefreshReport {
    /// 恒 `true`（TS 生成字面量，渲染层按 `ok` 区分成功报告与失败信封）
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
#[serde(rename_all = "camelCase")]
pub struct ArchetypeRefreshApplied {
    /// 恒 `true`
    pub ok: bool,
    pub added: i64,
    pub count: i64,
}

/// `refresh-archetypes { action: "revert" }` 成功：撤销后生效的原型库来源。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchetypeRefreshReverted {
    /// 恒 `true`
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
    reason = "一次性 IPC 回包，按值即发即弃；装箱只多一层间接，收益为零"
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
    pub fn failed(code: IpcErrorCode) -> Self {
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
    /// `byOpp` 的展示行（卡组页「本套对阵」分桶条）：按局数降序，胜率 / 色阶已算好。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_opp_rows: Option<Vec<crate::types::WlBarRowVM>>,
    /// `rate` 的色阶（r10 补缺：卡组库行战绩胶囊的形状 / 颜色通道，TS `fillDeckRecord` 的
    /// `wrShapeClass` / `wrTone`）；宿主恒给
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_tone: Option<crate::types::WrTone>,
}

/// `get-deck-stats` 成功：`{ ok: true, error: null, stats }`（失败走 [`IpcReply::Failed`]：`badData` / `forbidden`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckStatsReply {
    /// 恒 `true`
    pub ok: bool,
    /// 恒 `null`（恒写出：渲染层按键存在判定）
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

/// 批量卡组战绩的一项查询；回包与输入保持同序，允许同一牌表用不同名称查历史回退。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckStatsBatchQuery {
    pub deck_code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deck_name: Option<String>,
}

/// `get-deck-stats-batch` 成功回包；`stats[i]` 对应输入的第 i 项。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckStatsBatchReply {
    pub ok: bool,
    pub stats: Vec<DeckStats>,
}

impl DeckStatsBatchReply {
    #[must_use]
    pub fn of(stats: Vec<DeckStats>) -> Self {
        Self { ok: true, stats }
    }
}

/* ───────────── 竞技场轮次行（`get-arena-runs` 的元素，IR2-C-05 / IR2-A-04） ───────────── */

/// 竞技场选牌参考条目（`wr` 已是 0–100；原 `hm_data::cloud::parse::ArenaRefCard`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaRefCard {
    pub card_id: String,
    pub name: String,
    pub cost: f64,
    pub klass: String,
    pub wr: f64,
    /// `wr` 的色阶（WASM 批 1，参考榜的胜率胶囊）；宿主恒给
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wr_tone: Option<crate::types::WrTone>,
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
/// 卡名 / 费用 / 主人名，只列主人仍在这一轮牌表里的条目（`hm-data` 的 `ArenaViewBuilder`）。
/// 「组卡时并入牌库」类已按份数并进同一行的 `picks`，渲染层对它只写一行出处说明、不再重复列卡。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
/// 数据服务算的胜负、赛制、评分、统计口径与参考榜（`hm-data` 的 `ArenaViewBuilder`）；
/// 进行中且内存读到三选一时另挂 `offer`（`get-arena-runs` 命令体）。
///
/// 从领域输入直接构造本类型，宿主缓存、赛季过滤与 IPC 均使用类型化行；字段漂移由编译器检查。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    // ── WASM 批 1（ir2/raw/C.md §5.1）：竞技场页此前在渲染层现算的口径，宿主算好随行下发 ──
    /// W-L 胶囊判色（D-15）：普通满 5 胜 / 地下 ≥7 胜为 `ok`，已结束且普通 ≤1 胜 / 地下 ≤3 胜为 `err`，
    /// 其余不上色（缺省）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tone: Option<ArenaRecordTone>,
    /// 已选牌法力曲线：8 档（0–6 各一档、7+ 一档），按本行 `picks` 的费用分桶；宿主恒给
    #[serde(skip_serializing_if = "Option::is_none")]
    pub curve: Option<Vec<i64>>,
    /// 标题「选牌 N 张」/「已选 N 张」的张数 = 牌表行数 = `picks` 张数（有权威牌集时含按份数并入的备牌区复制，
    /// NEW-core-data-03）；宿主恒给
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_count: Option<i64>,
    /// 参考副标题的职业：`refCards` 里第一张非中立牌的职业；全中立或没有参考榜时缺省
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ref_klass: Option<String>,
    /// 在「高胜场次」列表里的名次（0 起；胜场降序、同胜场套分降序、再同按本列表顺序）；
    /// 门槛与赛季摘要 `highWins` 相同（普通满 5 胜 / 地下 10 胜以上），未入选时缺省
    #[serde(skip_serializing_if = "Option::is_none")]
    pub high_win_rank: Option<i64>,
}

/// 竞技场轮次 W-L 胶囊的判色（[`ArenaRunRow::tone`]，WASM 批 1）：线上字面量即渲染层 `.pill` 的类名。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArenaRecordTone {
    /// 好成绩（普通满 5 胜 / 地下 ≥7 胜回本）
    #[serde(rename = "ok")]
    Good,
    /// 已结束的差成绩（普通 ≤1 胜 / 地下 ≤3 胜）
    #[serde(rename = "err")]
    Bad,
}

#[cfg(test)]
mod r7_infra_tests {
    use serde_json::json;

    use super::*;

    /// 失败信封与数据形状各自原样写出（untagged）；读回时数据形状不被误读成信封，反之亦然。
    #[test]
    fn ipc_reply_is_wire_transparent() {
        let failed: IpcReply<DeckStatsReply> = IpcReply::failed(IpcErrorCode::Forbidden);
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
            by_opp_rows: None,
            rate_tone: None,
        };
        let ok: IpcReply<DeckStatsReply> = IpcReply::Data(DeckStatsReply::of(stats));
        let v = serde_json::to_value(&ok).expect("序列化");
        assert_eq!(v["ok"], json!(true));
        assert_eq!(v["error"], serde_json::Value::Null, "error 恒写出 null");
        assert_eq!(v["stats"]["activeLimit"], json!(2000));
        let back: IpcReply<DeckStatsReply> = serde_json::from_value(v).expect("读回");
        assert_eq!(back, ok);
        let back_failed: IpcReply<DeckStatsReply> =
            serde_json::from_value(json!({ "ok": false, "error": "badData" })).expect("读回");
        assert_eq!(back_failed, IpcReply::failed(IpcErrorCode::BadData));
    }

    /// 改造前的 derive 版（`#[serde(untagged)]`），作手写 `impl Deserialize` 的对照；同名，错误文案才可逐字比。
    mod derived {
        use serde::Deserialize;

        #[derive(Debug, PartialEq, Deserialize)]
        #[serde(untagged)]
        pub(super) enum IpcReply<T> {
            Data(T),
            Failed(crate::ipc::IpcResult),
        }
    }

    /// 同一段 JSON 经 `from_str` 与 `from_value` 两个入口，手写版与 derive 版逐例同果（含都不匹配时的错误文本）。
    fn assert_same_as_derived<T>(input: &str)
    where
        T: serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
    {
        type Outcome<T> = Result<IpcReply<T>, String>;
        fn ours<T>(r: Result<IpcReply<T>, serde_json::Error>) -> Outcome<T> {
            r.map_err(|e| e.to_string())
        }
        fn theirs<T>(r: Result<derived::IpcReply<T>, serde_json::Error>) -> Outcome<T> {
            r.map(|d| match d {
                derived::IpcReply::Data(t) => IpcReply::Data(t),
                derived::IpcReply::Failed(f) => IpcReply::Failed(f),
            })
            .map_err(|e| e.to_string())
        }
        assert_eq!(
            ours(serde_json::from_str::<IpcReply<T>>(input)),
            theirs(serde_json::from_str::<derived::IpcReply<T>>(input)),
            "from_str：{input}"
        );
        let value: serde_json::Value = serde_json::from_str(input).expect("用例是合法 JSON");
        assert_eq!(
            ours(serde_json::from_value::<IpcReply<T>>(value.clone())),
            theirs(serde_json::from_value::<derived::IpcReply<T>>(value)),
            "from_value：{input}"
        );
    }

    /// w-size §10.6：`IpcReply` 去掉 derive 的 untagged 反序列化后，各类 `T`（结构体 / `()` / `Option` / 数组 /
    /// 数值 / `Value`）对数据形状、失败信封、`{ ok: true }` 信封与各种不匹配输入的结果与改造前相同。
    #[test]
    fn ipc_reply_deserialize_matches_derived_untagged() {
        let stats = DeckStats {
            scope: "active".into(),
            active_limit: 2000,
            list_key: "k".into(),
            w: 3,
            l: 1,
            tied: 0,
            total: 4,
            rate: 75,
            by_opp: IndexMap::new(),
            by_name_count: 0,
            by_opp_rows: None,
            rate_tone: Some(crate::types::WrTone::Mid),
        };
        let data =
            serde_json::to_string(&IpcReply::Data(DeckStatsReply::of(stats))).expect("序列化");
        let common = [
            r#"{"ok":false,"error":"forbidden"}"#,
            r#"{"ok":true,"error":null}"#,
            r#"{"ok":false}"#,
            r#"{"error":"x"}"#,
            "{}",
            "null",
            "[]",
            "[1,2]",
            "42",
            "1.5",
            r#""text""#,
            "true",
        ];
        for input in std::iter::once(data.as_str()).chain(common) {
            assert_same_as_derived::<DeckStatsReply>(input);
            assert_same_as_derived::<()>(input);
            assert_same_as_derived::<Option<String>>(input);
            assert_same_as_derived::<Vec<i64>>(input);
            assert_same_as_derived::<f64>(input);
            assert_same_as_derived::<i64>(input);
            assert_same_as_derived::<serde_json::Value>(input);
        }
        // 都不匹配：报 untagged 的原文案（与 derive 版逐字相同，上面已逐例比过；这里钉住文本本身）
        let err = serde_json::from_str::<IpcReply<DeckStatsReply>>("42")
            .expect_err("数字既不是数据也不是信封");
        assert_eq!(
            err.to_string(),
            "data did not match any variant of untagged enum IpcReply"
        );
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
        let failed = ArchetypeRefreshReply::failed(IpcErrorCode::CloudDisabled);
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

/* ═══════════════ WASM 批 0 ①（w0-typed-a）：`ipc/{data,deck,cards,archetypes,replay}.rs` 其余命令的回包 ═══════════════
 *
 * 此前这些命令回 `Result<Value, ()>`、形状只在渲染层 `types.d.ts` 手写（IR2-A-04）。本段给它们具名回包类型，
 * 字段顺序、「恒写出（`null`）」与「缺省不写出」的口径逐条照抄原 `json!` / `Map::insert` / `{ ...ipcOk(), … }`
 * 的拼法——线上字节不变（下面的用例与 hm-app 各命令的用例逐字节对拍）。两种写法：
 *
 * - 失败信封 `{ ok: false, error }` 本身就是本类型的一个合法值（`ok` + 可缺省 / 可空字段）：命令直接回本类型，
 *   越权信封经 `From<IpcResult>` 转（[`EncodeDeckReply`] / [`DecodeDeckReply`] / [`RestoreDataReply`] /
 *   [`DiagnosticsExportReply`]，以及上面的 [`IpcSavedPath`]）；
 * - 数据形状有失败信封没有的必填字段：命令回 [`IpcReply<T>`]（[`BackupDataReply`] / [`ClearMatchesReply`] /
 *   [`MatchReplayReply`] / [`MetaDecksReply`] / [`ArenaModeSetResult`]、裸契约类型 `MatchSummary` / `SavedDeck[]` /
 *   `ArenaRunRow[]`、可空的 `DeckAnalysis | null` / `CardDetailVM | null`，以及无返回值命令的 `IpcReply<()>`——
 *   `()` 序列化即 `null`，与原 `Value::Null` 同字节）。
 */

impl IpcSavedPath {
    /// 成功：`{ ok: true, path }`（TS `ipcSavedPath`）。
    #[must_use]
    pub fn saved(path: &str) -> Self {
        Self {
            ok: true,
            path: Some(path.to_string()),
            error: None,
        }
    }

    /// 失败：`{ ok: false, error: <code> }`（与 [`IpcResult::failure`] 同字节：`cancel` / `write` / `badData` …）。
    #[must_use]
    pub fn failure(code: IpcErrorCode) -> Self {
        Self {
            ok: false,
            path: None,
            error: Some(code.into()),
        }
    }
}

impl From<IpcResult> for IpcSavedPath {
    /// 失败信封（越权 `forbidden` 等，恒带错误码）→ 本类型，线上同字节。只用于失败信封：成功的
    /// `{ ok: true, error: null }` 转过来会丢掉 `error: null`（本类型成功时不写 `error`）。
    fn from(r: IpcResult) -> Self {
        Self {
            ok: r.ok,
            path: None,
            error: r.error,
        }
    }
}

impl From<IpcResult> for HeroDbfReply {
    /// 失败信封（越权 / `noClass` / `cardsUnavailable` / `heroMissing`）→ 本类型，线上同字节（两边 `error`
    /// 都恒写出）。
    fn from(r: IpcResult) -> Self {
        Self {
            ok: r.ok,
            error: r.error,
            dbf_id: None,
        }
    }
}

ipc_contract! {
    /// `encode-deck` 的回包：成功 `{ ok: true, error: null, code }`；失败 `{ ok: false, error }`（`badData` / `error` /
    /// `forbidden`）。原为 `{ ...ipcOk(), code }` 的手拼：`error` 在 `code` 之前、恒写出。
    pub struct EncodeDeckReply {
        pub ok: bool,
        pub error: Option<String>,
        /// 编好的卡组码（只在成功时出现）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub code: Option<String>,
    }
}

impl EncodeDeckReply {
    /// `{ ok: true, error: null, code }`
    #[must_use]
    pub fn encoded(code: String) -> Self {
        Self {
            ok: true,
            error: None,
            code: Some(code),
        }
    }

    /// `{ ok: false, error: <error_code> }`
    #[must_use]
    pub fn failed(error_code: IpcErrorCode) -> Self {
        Self {
            ok: false,
            error: Some(error_code.into()),
            code: None,
        }
    }
}

impl From<IpcResult> for EncodeDeckReply {
    /// 失败信封（越权）→ 本类型，线上同字节（两边 `error` 都恒写出）。
    fn from(r: IpcResult) -> Self {
        Self {
            ok: r.ok,
            error: r.error,
            code: None,
        }
    }
}

ipc_contract! {
    /// `decode-deck` 的一张牌：卡组码里的 dbfId / 份数 + 宿主从卡库补的明细。卡库没就绪时 `cardId` / `name`
    /// 为空串、`cost` 为 0（渲染层按 dbfId 降级显示）；稀有度 / 职业为空时缺省。
    pub struct DecodedDeckCard {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub construction: Option<DeckConstructionCard>,
        #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
        pub card_type: Option<String>,
        /// 与搜卡相同的构筑事实，导入初始英雄或衍生物也能明确提示。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rune_cost: Option<crate::types::DeckRunes>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck_eligible: Option<bool>,
        /// 标准卡池事实；卡池过期或信息缺失时不作确定判断。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub standard_legal: Option<bool>,
        pub dbf_id: i64,
        pub count: i64,
        pub card_id: String,
        pub name: String,
        pub cost: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rarity: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub card_class: Option<String>,
        /// 多职业牌的全部职业（卡库 `classes`，NEW-w2-deck-matches-01）；单职业 / 中立牌与卡库查不到时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub classes: Option<Vec<String>>,
    }
}

ipc_contract! {
    /// 卡组码里的一条备牌区（`hm_core::deckstring::SideboardCard` 的线上形状，键序 `card` / `owner` / `count`）。
    pub struct DeckSideboardCard {
        pub card: i64,
        pub owner: i64,
        pub count: i64,
    }
}

ipc_contract! {
    /// `decode-deck` 的回包：成功 `{ ok: true, error: null, format, heroes, cards, sideboards, heroClass? }`；失败
    /// `{ ok: false, error }`（`badData` / `error` / `forbidden`）。字段顺序照抄原 `{ ...ipcOk(), … }` 手拼；成功时
    /// 四个数组 / 数字字段恒写出（备牌区没有时是空数组），`heroClass` 只在卡库查得到首个英雄的职业时出现。
    pub struct DecodeDeckReply {
        pub ok: bool,
        pub error: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub format: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub heroes: Option<Vec<i64>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cards: Option<Vec<DecodedDeckCard>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sideboards: Option<Vec<DeckSideboardCard>>,
        /// 备牌明细按 dbfId 去重；原始备牌的 owner/count 仍以上面的 sideboards 为准。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sideboard_cards: Option<Vec<DecodedDeckCard>>,
        /// 首个英雄的职业（卡库查得到时）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hero_class: Option<String>,
    }
}

impl DecodeDeckReply {
    /// `{ ok: false, error: <error_code> }`
    #[must_use]
    pub fn failed(error_code: IpcErrorCode) -> Self {
        Self {
            ok: false,
            error: Some(error_code.into()),
            ..Self::default()
        }
    }
}

impl From<IpcResult> for DecodeDeckReply {
    /// 失败信封（越权）→ 本类型，线上同字节（两边 `error` 都恒写出）。
    fn from(r: IpcResult) -> Self {
        Self {
            ok: r.ok,
            error: r.error,
            ..Self::default()
        }
    }
}

/// `set-arena-mode` 的回包（**裸字符串**三态，R-21）：`ok` 已写入 / `unchanged` 轮次在但值没变 / `notFound`
/// 轮次不存在（渲染层据此回滚下拉）。越权是 `{ ok: false, error: "forbidden" }` 信封，走 [`IpcReply::Failed`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArenaModeSetResult {
    /// 已写入（宿主已抬版本号并广播）。
    #[serde(rename = "ok")]
    Ok,
    /// 轮次在，但模式本来就是这个。
    #[serde(rename = "unchanged")]
    Unchanged,
    /// 没有这一轮（或入参非法）。
    #[serde(rename = "notFound")]
    NotFound,
}

ipc_contract! {
    /// `backup-data` 的回包：成功 `{ ok: true, copied, path }`（超限 / 自动清理过时追加 `overCap` / `pruned`，整树里有
    /// 没跟随的链接时追加 `skippedLinks`）；失败 `{ ok: false, copied: [], error: "write" }`。越权是不带 `copied` 的
    /// `{ ok: false, error: "forbidden" }`，走 [`IpcReply::Failed`]。
    pub struct BackupDataReply {
        pub ok: bool,
        /// 进包的文件（白名单顺序）；失败恒为空数组
        pub copied: Vec<String>,
        /// 发布后的备份包目录（只在成功时出现）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub path: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub error: Option<String>,
        /// 备份占用上限（用户 2026-10-11 裁定）：自动清理较旧的自动备份之后仍超过 `backupQuotaGb`（只剩手动备份 /
        /// 每类最新一份）。渲染层据此弹窗请用户勾选删除；缺省 `false`，为 `false` 时不写出（线上字节与旧版相同）
        #[serde(default, skip_serializing_if = "is_false")]
        pub over_cap: bool,
        /// 本次备份后被自动清理掉的自动备份个数（手动备份从不自动删）；缺省 0，为 0 时不写出
        #[serde(default, skip_serializing_if = "is_zero_u32")]
        pub pruned: u32,
        /// 整树（皮肤 / 回放）里没跟随、因而没进包的符号链接与目录联接，POSIX 相对路径（同备份清单的
        /// `skippedLinks`）。渲染层在「备份完成」里提一句；没有时不写出
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub skipped_links: Vec<String>,
    }
}

// `skip_serializing_if` 的谓词：serde 要求接引用（`trivially_copy_pass_by_ref` 属 pedantic，工作区未开）。
// 默认值不写出，让 `backup-data` 未超限、未清理时的回包与加字段前逐字节相同。
fn is_false(v: &bool) -> bool {
    !*v
}

fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

impl BackupDataReply {
    /// `{ ok: true, copied, path }`
    #[must_use]
    pub fn published(path: String, copied: Vec<String>) -> Self {
        Self {
            ok: true,
            copied,
            path: Some(path),
            error: None,
            over_cap: false,
            pruned: 0,
            skipped_links: Vec::new(),
        }
    }

    /// 附上备份后自动清理的结论（[`Self::over_cap`] / [`Self::pruned`]）。
    #[must_use]
    pub fn with_quota(mut self, over_cap: bool, pruned: u32) -> Self {
        self.over_cap = over_cap;
        self.pruned = pruned;
        self
    }

    /// 附上整树里没跟随的链接（[`Self::skipped_links`]）。
    #[must_use]
    pub fn with_skipped_links(mut self, skipped_links: Vec<String>) -> Self {
        self.skipped_links = skipped_links;
        self
    }

    /// `{ ok: false, copied: [], error: <error_code> }`
    #[must_use]
    pub fn failed(error_code: IpcErrorCode) -> Self {
        Self {
            ok: false,
            copied: Vec::new(),
            path: None,
            error: Some(error_code.into()),
            over_cap: false,
            pruned: 0,
            skipped_links: Vec::new(),
        }
    }
}

ipc_contract! {
    /// 一个备份包（`get-backup-usage` / `delete-backups` 的清单行，用户 2026-10-11 裁定的备份占用上限）。
    pub struct BackupPackageInfo {
        /// 包目录名（`delete-backups` 按它删；宿主只认 `backups/` 下的包名，路径穿越由 hm-data 拒绝）
        pub name: String,
        /// `manual`（手动备份，从不自动删）/ `preClear` / `preRestore` / `restorePrevious` / `restoreRollback` /
        /// `preRejudge`（重判旧战绩对手原型前写的）；`manual` 以外都是自动包，超出占用上限时按配额清理（每类留最新一份）
        pub kind: String,
        /// 包占用字节（整棵目录树）
        pub bytes: u64,
        /// 创建时间，UTC ISO 8601 毫秒形（`YYYY-MM-DDTHH:MM:SS.mmmZ`；hm-data 依次取 manifest → 目录名时间戳 → mtime）
        pub created_at: String,
    }
}

ipc_contract! {
    /// 备份占用统计（`get-backup-usage` 的数据部分，`delete-backups` 回包的 `usage`）。`capBytes == 0` = 不限。
    pub struct BackupUsage {
        pub total_bytes: u64,
        pub cap_bytes: u64,
        pub over_cap: bool,
        /// 新的在前
        pub packages: Vec<BackupPackageInfo>,
    }
}

ipc_contract! {
    /// `get-backup-usage` 的回包（只限主窗）：`{ ok: true, error: null, totalBytes, capBytes, overCap, packages }`。
    /// 越权走 [`IpcReply::Failed`]。
    pub struct BackupUsageReply {
        pub ok: bool,
        pub error: Option<String>,
        #[serde(flatten)]
        pub usage: BackupUsage,
    }
}

impl BackupUsageReply {
    /// `{ ok: true, error: null, ...usage }`
    #[must_use]
    pub fn ok(usage: BackupUsage) -> Self {
        Self {
            ok: true,
            error: None,
            usage,
        }
    }
}

ipc_contract! {
    /// `delete-backups` 的回包（只限主窗，入参 `{ names: string[] }`）：成功
    /// `{ ok: true, error: null, deleted, usage }`（删完重新统计；个别包 I/O 失败时跳过，`deleted` 只含删成的，
    /// 渲染层用请求名单减 `deleted` 得失败项）；入参不是字符串数组回 `{ ok: false, error: "invalid" }`；任一包名被
    /// hm-data 拒绝（空 / 含 `/` `\` `..` / 不在当下清单，此时一个都没删）回 `{ ok: false, error: "invalid", reason }`；
    /// 其余 hm-data 报错回 `{ ok: false, error: "write", reason }`（短因口径同 [`RestoreDataReply::reason`]）。
    pub struct DeleteBackupsReply {
        pub ok: bool,
        pub error: Option<String>,
        /// 实际删掉的包名（只在成功时出现）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub deleted: Option<Vec<String>>,
        /// 删除后的占用统计（只在成功时出现）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub usage: Option<BackupUsage>,
        /// `invalid`（包名被拒）/ `write` 失败的短因
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub reason: Option<UiText>,
    }
}

impl DeleteBackupsReply {
    /// `{ ok: true, error: null, deleted, usage }`
    #[must_use]
    pub fn deleted(deleted: Vec<String>, usage: BackupUsage) -> Self {
        Self {
            ok: true,
            error: None,
            deleted: Some(deleted),
            usage: Some(usage),
            reason: None,
        }
    }

    /// `{ ok: false, error: <error_code> }`
    #[must_use]
    pub fn failed(error_code: IpcErrorCode) -> Self {
        Self {
            ok: false,
            error: Some(error_code.into()),
            ..Self::default()
        }
    }

    /// 附上 `write` 失败的短因。
    #[must_use]
    pub fn with_reason(mut self, reason: UiText) -> Self {
        self.reason = Some(reason);
        self
    }
}

/// 恢复的三步操作；旧调用缺省只进入预览，不隐式确认覆盖。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RestoreDataAction {
    #[default]
    Preview,
    Confirm,
    Cancel,
}

ipc_contract! {
    /// `restore-data` 的 `opts`；`preClear` 只在预览时决定选择哪份备份。
    pub struct RestoreDataOptions {
        #[serde(default)]
        pub action: RestoreDataAction,
        #[serde(default)]
        pub pre_clear: bool,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RestoreEntryKind {
    #[default]
    File,
    Tree,
}

ipc_contract! {
    /// 要换入的文件或整棵目录；空目录也列出（会替换为空树）。
    pub struct RestorePreviewEntry {
        pub name: String,
        pub kind: RestoreEntryKind,
        pub bytes: u64,
        pub replaces_current: bool,
    }
}

ipc_contract! {
    /// 沿用存储读取器容错规则，恢复时会跳过的坏行。
    pub struct RestoreSkippedLines {
        pub file: String,
        pub lines: u64,
    }
}

ipc_contract! {
    /// 已复制并校验、尚未排期的恢复摘要；不把 WAL 行数误称为对局数。
    pub struct RestorePreview {
        pub source_name: String,
        pub entries: Vec<RestorePreviewEntry>,
        pub displaced: Vec<String>,
        pub retained_trees: Vec<String>,
        pub skipped_lines: Vec<RestoreSkippedLines>,
        pub replaces_scheduled_restore: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub created_at: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub app_version: Option<String>,
    }
}

ipc_contract! {
    /// `restore-data` 的回包：预览 `{ok:true,preview}`，取消 `{ok:true}`；确认成功 `{ ok: true, restored, restarting: true }`（备份已暂存，宿主随即自动
    /// 重启换入）；失败 `{ ok: false, error }`（`empty` / `cancel` / `write` / `invalid` / `forbidden`）。`invalid`（审阅 A01）=
    /// 备份没通过恢复前校验（损坏 / 不完整 / 与清单不配套 / 来自更新版本），什么都没改。
    pub struct RestoreDataReply {
        pub ok: bool,
        /// 仅 preview 成功时返回；此时尚未写恢复标记、不会重启。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub preview: Option<Box<RestorePreview>>,
        /// 已暂存的文件名
        #[serde(skip_serializing_if = "Option::is_none")]
        pub restored: Option<Vec<String>>,
        /// 恒 `true`：宿主据此排定自动重启（渲染层只看 `ok` / `restored`）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub restarting: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub error: Option<String>,
        /// `write` 失败的短因（r13，b2-09；口径同 [`IpcResult::reason`]）：暂存备份时的 IO 错误原文由宿主换成
        /// `err.kind.perm` / `busy` / `disk` / `missing` / `other` 或原文，渲染层写 `status.restoreFailedWhy{err}`；
        /// `invalid` 的短因是缺陷类别 `restore.defect.*`（`{file}` = 问题文件名），渲染层写 `status.restoreInvalidWhy{err}`；
        /// 其余失败与认不出原文时缺省（照旧 `status.restoreFailed`）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub reason: Option<UiText>,
    }
}

impl RestoreDataReply {
    /// `{ ok: true, restored, restarting: true }`
    #[must_use]
    pub fn staged(restored: Vec<String>) -> Self {
        Self {
            ok: true,
            preview: None,
            restored: Some(restored),
            restarting: Some(true),
            error: None,
            reason: None,
        }
    }

    /// 校验完毕，等待渲染层展示摘要后最终确认。
    #[must_use]
    pub fn prepared(preview: RestorePreview) -> Self {
        Self {
            ok: true,
            preview: Some(Box::new(preview)),
            ..Self::default()
        }
    }

    /// 仅取消未排期的预览；已确认的恢复计划不受影响。
    #[must_use]
    pub fn cancelled() -> Self {
        Self {
            ok: true,
            ..Self::default()
        }
    }

    /// 附上 `write` 失败的短因（[`RestoreDataReply::reason`]）。
    #[must_use]
    pub fn with_reason(mut self, reason: UiText) -> Self {
        self.reason = Some(reason);
        self
    }

    /// `{ ok: false, error: <error_code> }`
    #[must_use]
    pub fn failed(error_code: IpcErrorCode) -> Self {
        Self {
            ok: false,
            error: Some(error_code.into()),
            ..Self::default()
        }
    }
}

impl From<IpcResult> for RestoreDataReply {
    /// 失败信封（越权 / 取消）→ 本类型，线上同字节。只用于失败信封（成功时本类型不写 `error`）。
    fn from(r: IpcResult) -> Self {
        Self {
            ok: r.ok,
            error: r.error,
            reason: r.reason.map(|reason| *reason),
            ..Self::default()
        }
    }
}

ipc_contract! {
    /// `clear-matches` 的回包（M-01 / N07）：hm-data `ClearMatchesResult` 的线上形状（键序同它，路径转成字符串）。
    /// 失败时 `error` 为 `backup` / `write` / `flush`，并带上已执行的步骤与备份路径；越权是不带 `cleared` 的
    /// `{ ok: false, error: "forbidden" }`，走 [`IpcReply::Failed`]。
    pub struct ClearMatchesReply {
        pub ok: bool,
        /// 清掉的条数（失败恒 0）
        pub cleared: i64,
        /// 失败原因：`backup` / `write` / `flush`；成功时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub error: Option<String>,
        /// 主备份路径
        #[serde(skip_serializing_if = "Option::is_none")]
        pub backup_path: Option<String>,
        /// 全部备份路径（主备份在前，去重保序）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub backups: Option<Vec<String>>,
        /// store 事务走到的步骤（N07）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub steps: Option<Vec<String>>,
        /// 失败细节
        #[serde(skip_serializing_if = "Option::is_none")]
        pub detail: Option<String>,
        /// 清除前自动写的标准备份包（F2-13）：toast 的「撤销」恢复它
        #[serde(skip_serializing_if = "Option::is_none")]
        pub undo_backup: Option<String>,
    }
}

ipc_contract! {
    /// `export-diagnostics` 的回包（M1）：成功 `{ ok: true, path, files }`；失败 `{ ok: false, error }`（`cancel` /
    /// `write` / `unavailable` / `forbidden`）。
    pub struct DiagnosticsExportReply {
        pub ok: bool,
        /// 落地的诊断包目录（只在成功时出现）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub path: Option<String>,
        /// 包里的文件名（只在成功时出现）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub files: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub error: Option<String>,
    }
}

impl DiagnosticsExportReply {
    /// `{ ok: true, path, files }`
    #[must_use]
    pub fn exported(path: String, files: Vec<String>) -> Self {
        Self {
            ok: true,
            path: Some(path),
            files: Some(files),
            error: None,
        }
    }

    /// `{ ok: false, error: <error_code> }`
    #[must_use]
    pub fn failed(error_code: IpcErrorCode) -> Self {
        Self {
            ok: false,
            error: Some(error_code.into()),
            ..Self::default()
        }
    }
}

impl From<IpcResult> for DiagnosticsExportReply {
    /// 失败信封（越权 / 取消）→ 本类型，线上同字节。只用于失败信封（成功时本类型不写 `error`）。
    fn from(r: IpcResult) -> Self {
        Self {
            ok: r.ok,
            error: r.error,
            ..Self::default()
        }
    }
}

/// `get-match-replay` 成功：`{ ok: true, error: null, replay }`（WP-4E / F1-10）。失败走 [`IpcReply::Failed`]：
/// `notFound`（旧记录 / 没存下 / 已淘汰）、`corrupt`（片段损坏）、`io`、`forbidden`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchReplayReply {
    /// 恒 `true`
    pub ok: bool,
    /// 恒 `null`（恒写出：渲染层按键存在判定）
    pub error: Option<String>,
    pub replay: crate::types::MatchReplayVM,
}

impl MatchReplayReply {
    /// `{ ok: true, error: null, replay }`
    #[must_use]
    pub fn of(replay: crate::types::MatchReplayVM) -> Self {
        Self {
            ok: true,
            error: None,
            replay,
        }
    }
}

/// `get-meta-decks` 成功：`{ ok: true, error: null, data }`（WP-4E / PR-09）。失败走 [`IpcReply::Failed`]：
/// 云统计关着 `disabled`（不出网，D-11）、取不到 `unavailable`、`forbidden`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetaDecksReply {
    /// 恒 `true`
    pub ok: bool,
    /// 恒 `null`（恒写出：渲染层按键存在判定）
    pub error: Option<String>,
    pub data: crate::types::MetaDecksVM,
}

impl MetaDecksReply {
    /// `{ ok: true, error: null, data }`
    #[must_use]
    pub fn of(data: crate::types::MetaDecksVM) -> Self {
        Self {
            ok: true,
            error: None,
            data,
        }
    }
}

#[cfg(test)]
mod w0_typed_a_tests {
    use serde_json::json;

    use super::*;

    fn s<T: Serialize>(x: &T) -> String {
        serde_json::to_string(x).expect("序列化")
    }

    /// 读回再写出逐字节相同（键序也相同）。
    fn round_trip<T: Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(x: &T) {
        let text = s(x);
        let back: T =
            serde_json::from_str(&text).unwrap_or_else(|e| panic!("读回失败：{e}（{text}）"));
        assert_eq!(&back, x, "读回不等：{text}");
        assert_eq!(s(&back), text, "再写出不同字节");
    }

    /// 错误码线上名只有一种写法：camelCase 纯字母、互不重复；`String` / `Display` 都给同一个名字。
    #[test]
    fn ipc_error_codes_are_unique_camel_case() {
        use IpcErrorCode as C;
        let all = [
            C::Invalid,
            C::Forbidden,
            C::Write,
            C::Cancel,
            C::Unavailable,
            C::Error,
            C::Empty,
            C::Busy,
            C::Rate,
            C::NotFound,
            C::Denied,
            C::NoSpace,
            C::Io,
            C::Corrupt,
            C::Disabled,
            C::BadData,
            C::BadCode,
            C::BadExt,
            C::TooBig,
            C::NoDeck,
            C::NoOther,
            C::Limit,
            C::DeckLibraryLoadFailed,
            C::Download,
            C::NoClass,
            C::CardsUnavailable,
            C::HeroMissing,
            C::Shape,
            C::Missing,
            C::NotHs,
            C::NotPrepared,
            C::Backup,
            C::Flush,
            C::Clipboard,
            C::StaleSub,
            C::OutOfRange,
            C::NotSubscribed,
            C::CloudDisabled,
            C::CardsNotReady,
            C::FetchFailed,
            C::WriteFailed,
            C::NoDraft,
            C::Stale,
            C::NotRefreshed,
            C::NoClientId,
            C::Network,
            C::Http,
            C::BadReply,
            C::NotWaiting,
            C::Open,
            C::Secret,
            C::Revoked,
            C::RefreshLost,
        ];
        let mut seen = std::collections::HashSet::new();
        for code in all {
            let name = code.as_str();
            let camel = name.starts_with(|c: char| c.is_ascii_lowercase())
                && name.chars().all(|c| c.is_ascii_alphabetic());
            assert!(camel, "{code:?} 的线上名不是 camelCase：{name}");
            assert!(seen.insert(name), "{name} 重复");
            assert_eq!(String::from(code), name);
            assert_eq!(code.to_string(), name);
        }
        // 全小写连写（`notfound`）也满足上面的字符判据，这几个逐个点名
        let names = [
            "notFound",
            "noSpace",
            "badData",
            "badCode",
            "noDeck",
            "notPrepared",
        ];
        for name in names {
            assert!(seen.contains(name), "缺 {name}");
        }
    }

    /// 失败信封可以是本类型一个值的几种回包：成功形状与原手拼逐字节相同，越权信封经 `From<IpcResult>` 转过来
    /// 与 `IpcResult::failure` 同字节。
    #[test]
    fn flat_replies_serialize_like_the_hand_built_json() {
        let forbidden = || IpcResult::failure(IpcErrorCode::Forbidden);
        let envelope = s(&forbidden());
        assert_eq!(envelope, r#"{"ok":false,"error":"forbidden"}"#);

        // export-matches-csv / export-match-replay / save-share-image
        assert_eq!(
            s(&IpcSavedPath::saved("/a.csv")),
            r#"{"ok":true,"path":"/a.csv"}"#
        );
        assert_eq!(
            s(&IpcSavedPath::failure(IpcErrorCode::Cancel)),
            r#"{"ok":false,"error":"cancel"}"#
        );
        assert_eq!(s(&IpcSavedPath::from(forbidden())), envelope);

        // encode-deck：`{ ...ipcOk(), code }`
        let encoded = EncodeDeckReply::encoded("AAEC".into());
        assert_eq!(s(&encoded), r#"{"ok":true,"error":null,"code":"AAEC"}"#);
        assert_eq!(
            s(&EncodeDeckReply::failed(IpcErrorCode::BadData)),
            r#"{"ok":false,"error":"badData"}"#
        );
        assert_eq!(s(&EncodeDeckReply::from(forbidden())), envelope);
        round_trip(&encoded);

        // decode-deck：`{ ...ipcOk(), format, heroes, cards, sideboards, heroClass? }`
        let decoded = DecodeDeckReply {
            sideboard_cards: None,
            ok: true,
            error: None,
            format: Some(2),
            heroes: Some(vec![637]),
            cards: Some(vec![
                DecodedDeckCard {
                    construction: None,
                    card_type: None,
                    rune_cost: None,
                    deck_eligible: None,
                    standard_legal: None,
                    dbf_id: 315,
                    count: 2,
                    card_id: "CS2_029".into(),
                    name: "火球术".into(),
                    cost: 4,
                    rarity: Some("FREE".into()),
                    card_class: Some("MAGE".into()),
                    classes: None,
                },
                DecodedDeckCard {
                    standard_legal: None,
                    dbf_id: 9,
                    count: 1,
                    ..DecodedDeckCard::default()
                },
            ]),
            sideboards: Some(vec![DeckSideboardCard {
                card: 1,
                owner: 2,
                count: 3,
            }]),
            hero_class: Some("MAGE".into()),
        };
        assert_eq!(
            s(&decoded),
            concat!(
                r#"{"ok":true,"error":null,"format":2,"heroes":[637],"cards":["#,
                r#"{"dbfId":315,"count":2,"cardId":"CS2_029","name":"火球术","cost":4,"rarity":"FREE","cardClass":"MAGE"},"#,
                r#"{"dbfId":9,"count":1,"cardId":"","name":"","cost":0}],"#,
                r#""sideboards":[{"card":1,"owner":2,"count":3}],"heroClass":"MAGE"}"#
            )
        );
        assert_eq!(
            s(&DecodeDeckReply::failed(IpcErrorCode::Error)),
            r#"{"ok":false,"error":"error"}"#
        );
        assert_eq!(s(&DecodeDeckReply::from(forbidden())), envelope);
        round_trip(&decoded);

        // restore-data
        let staged = RestoreDataReply::staged(vec!["arena.json".into()]);
        assert_eq!(
            s(&staged),
            r#"{"ok":true,"restored":["arena.json"],"restarting":true}"#
        );
        assert_eq!(
            s(&RestoreDataReply::failed(IpcErrorCode::Empty)),
            r#"{"ok":false,"error":"empty"}"#
        );
        assert_eq!(
            s(&RestoreDataReply::from(IpcResult::failure(
                IpcErrorCode::Cancel
            ))),
            r#"{"ok":false,"error":"cancel"}"#
        );
        round_trip(&staged);

        // export-diagnostics
        let exported = DiagnosticsExportReply::exported("/d".into(), vec!["main.log".into()]);
        assert_eq!(
            s(&exported),
            r#"{"ok":true,"path":"/d","files":["main.log"]}"#
        );
        assert_eq!(
            s(&DiagnosticsExportReply::failed(IpcErrorCode::Write)),
            r#"{"ok":false,"error":"write"}"#
        );
        assert_eq!(s(&DiagnosticsExportReply::from(forbidden())), envelope);
        round_trip(&exported);
    }

    /// 有必填数据字段的回包包在 `IpcReply` 里：数据原样写出，失败信封读回时不会被误读成数据（反之亦然）。
    #[test]
    fn wrapped_replies_serialize_like_the_hand_built_json() {
        let envelope = r#"{"ok":false,"error":"forbidden"}"#;

        // backup-data：原 `json!({ "ok": true, "copied": copied, "path": dir })` / `{ ok: false, copied: [], error }`
        let published = BackupDataReply::published("/b".into(), vec!["matches.json".into()]);
        assert_eq!(
            s(&published),
            r#"{"ok":true,"copied":["matches.json"],"path":"/b"}"#
        );
        assert_eq!(
            s(&BackupDataReply::failed(IpcErrorCode::Write)),
            r#"{"ok":false,"copied":[],"error":"write"}"#
        );
        let back: IpcReply<BackupDataReply> = serde_json::from_str(envelope).expect("读回");
        assert_eq!(
            back,
            IpcReply::failed(IpcErrorCode::Forbidden),
            "越权信封没有 copied，不能读成数据"
        );
        round_trip(&IpcReply::Data(published));
        // 整树里没跟随的链接接在最后（`skippedLinks`）；没有时不写出，上面两种回包的字节不变
        let with_links = r#"{"ok":true,"copied":["matches.json"],"path":"/b","skippedLinks":["skins/a","replays/x"]}"#;
        let back: BackupDataReply = serde_json::from_str(with_links).expect("读回");
        assert_eq!(s(&back), with_links);
        assert_eq!(
            back,
            BackupDataReply::published("/b".into(), vec!["matches.json".into()])
                .with_skipped_links(vec!["skins/a".into(), "replays/x".into()])
        );

        // clear-matches
        let cleared = ClearMatchesReply {
            ok: true,
            cleared: 2,
            backup_path: Some("/p".into()),
            backups: Some(vec!["/p".into()]),
            undo_backup: Some("/p".into()),
            ..ClearMatchesReply::default()
        };
        assert_eq!(
            s(&cleared),
            r#"{"ok":true,"cleared":2,"backupPath":"/p","backups":["/p"],"undoBackup":"/p"}"#
        );
        let back: IpcReply<ClearMatchesReply> = serde_json::from_str(envelope).expect("读回");
        assert_eq!(back, IpcReply::failed(IpcErrorCode::Forbidden));
        round_trip(&IpcReply::Data(cleared));

        // get-match-replay / get-meta-decks：`{ ok: true, error: null, <数据> }`
        let replay = IpcReply::Data(MatchReplayReply::of(crate::types::MatchReplayVM::default()));
        let v = serde_json::to_value(&replay).expect("序列化");
        let keys: Vec<&str> = v
            .as_object()
            .expect("对象")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, ["ok", "error", "replay"]);
        assert_eq!(v["error"], serde_json::Value::Null, "error 恒写出 null");
        round_trip(&replay);
        let back: IpcReply<MatchReplayReply> =
            serde_json::from_str(r#"{"ok":false,"error":"corrupt"}"#).expect("读回");
        assert_eq!(back, IpcReply::failed(IpcErrorCode::Corrupt));
        let meta = IpcReply::Data(MetaDecksReply::of(crate::types::MetaDecksVM::default()));
        let v = serde_json::to_value(&meta).expect("序列化");
        let keys: Vec<&str> = v
            .as_object()
            .expect("对象")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, ["ok", "error", "data"]);
        round_trip(&meta);
        let back: IpcReply<MetaDecksReply> =
            serde_json::from_str(r#"{"ok":false,"error":"disabled"}"#).expect("读回");
        assert_eq!(back, IpcReply::failed(IpcErrorCode::Disabled));

        // set-arena-mode：裸字符串三态
        for (mode, text) in [
            (ArenaModeSetResult::Ok, r#""ok""#),
            (ArenaModeSetResult::Unchanged, r#""unchanged""#),
            (ArenaModeSetResult::NotFound, r#""notFound""#),
        ] {
            assert_eq!(s(&IpcReply::Data(mode)), text);
            round_trip(&IpcReply::Data(mode));
        }
        let back: IpcReply<ArenaModeSetResult> = serde_json::from_str(envelope).expect("读回");
        assert_eq!(back, IpcReply::failed(IpcErrorCode::Forbidden));
    }

    /// 裸值回包（`clear-deck` 等的 `null`、`set-match-note` 的 `bool`、`analyze-deck` / `get-card-details` 的
    /// 「对象或 `null`」）经 `IpcReply` 原样写出，读回不串味。
    #[test]
    fn bare_values_pass_through_ipc_reply() {
        let unit: IpcReply<()> = IpcReply::Data(());
        assert_eq!(
            s(&unit),
            "null",
            "无返回值命令原样回 null（原 Value::Null）"
        );
        round_trip(&unit);
        let back: IpcReply<()> =
            serde_json::from_value(json!({ "ok": false, "error": "forbidden" })).expect("读回");
        assert_eq!(back, IpcReply::failed(IpcErrorCode::Forbidden));

        for flag in [true, false] {
            assert_eq!(s(&IpcReply::Data(flag)), flag.to_string());
            round_trip(&IpcReply::Data(flag));
        }
        let back: IpcReply<bool> =
            serde_json::from_value(json!({ "ok": false, "error": "forbidden" })).expect("读回");
        assert_eq!(back, IpcReply::failed(IpcErrorCode::Forbidden));

        let none: IpcReply<Option<crate::types::DeckAnalysis>> = IpcReply::Data(None);
        assert_eq!(s(&none), "null");
        round_trip(&none);
        let some = IpcReply::Data(Some(crate::types::DeckAnalysis::default()));
        round_trip(&some);
        let back: IpcReply<Option<crate::types::DeckAnalysis>> =
            serde_json::from_value(json!({ "ok": false, "error": "forbidden" })).expect("读回");
        assert_eq!(
            back,
            IpcReply::failed(IpcErrorCode::Forbidden),
            "失败信封不能读成一份空的卡组分析"
        );

        let detail = crate::types::CardDetailVM::default();
        assert_eq!(
            s(&detail),
            r#"{"card":null,"parents":[],"related":[],"dynamic":null}"#,
            "get-card-details：card / dynamic 缺省也恒写出 null（原手拼 Map 同）"
        );
        round_trip(&IpcReply::Data(Some(detail)));
        let back: IpcReply<Option<crate::types::CardDetailVM>> =
            serde_json::from_value(json!({ "ok": false, "error": "forbidden" })).expect("读回");
        assert_eq!(back, IpcReply::failed(IpcErrorCode::Forbidden));
    }
}

/* ═══════════════ WASM 批 0 ①：壳 / 设置 / 皮肤 / 桥命令的回包（w0-typed-b 追加段） ═══════════════
 *
 * hm-app `ipc/{core,shell,bridge,renderer_log}.rs` 的 26 条命令此前一律回手拼的 `Value`（IR2-A-04）。
 * 已有契约类型能原样承载的直接用：`{ ok, error }` 一族回 [`IpcResult`]，设置写入回 [`IpcApplied`]，
 * 打开目录回 [`IpcOpenResult`]，`skin-export` 回 [`IpcSavedPath`]，成功时回 `null` / 裸字符串的回
 * `IpcReply<()>` / `IpcReply<Option<String>>`。本段补其余的形状：字段序、「恒写出 `null`」与「缺省
 * 不写出」逐字照抄原 `json!` / `reply::*` 写法——线上字节不变，hm-app 各命令模块的
 * `*_replies_match_the_hand_built_json` 用例把新回包与旧写法逐字节对拍。
 *
 * 成功形状里恒为 `true` 的 `ok` 在 TS 里生成字面量 `true`（同 [`DeckStatsReply`]）：失败走
 * [`IpcReply::Failed`]，渲染层按 `ok` 在「成功形状 | `{ ok: false; error: string }`」之间收窄。
 */

/// `get-state` 的回包：一帧完整的 [`crate::types::AppState`]（含 `i18n` 字典）。
///
/// 宿主不在命令里把快照「反序列化成 `AppState` 再写出」：快照与广播走同一条串行路径（AR-14），由热帧
/// JSON 与各分片预先序列化好的值拼成，键序是 `seq`、热帧键（`AppState` 声明序）、分片键
/// （`STATE_SHARD_KEYS` 序）、`i18n`——与结构体声明序不同，整帧往返一次还要多付一遍反序列化。所以这里
/// 原样携带那棵 JSON 树（`transparent`：线上字节就是它本身）。形状仍以 `AppState` 为准：hm-app 的
/// `get_state_snapshot_is_wire_transparent_and_app_state_shaped` 用例锁住「顶层键集与 `AppState` 相同」。
///
/// 读侧（WASM 前端）直接按 `IpcReply<AppState>` 反序列化（键序无关；本类型接受任意对象，读不出失败信封）。
/// 不导出到 TS：渲染层按 `AppState` 声明 `getState()`。
///
/// 例外是声明了 [`STATE_STREAM_AUDIENCE_MAIN`] 的 `get-state`（r14-getstate-audience）：回的是子集，只有
/// [`MAIN_PROJECTION_KEYS`] 与 `i18n`，按主窗投影读（hm-ui 的 `MainState`），不能按 `AppState` 读。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AppStateSnapshot(pub serde_json::Map<String, serde_json::Value>);

ipc_contract! {
    /// `get-about-info` 的回包（F2-14）：版本 / 构建 / 两个目录 / 许可证目录 / 发布源。全是字符串、恒写出；
    /// 越权时是 `forbidden` 信封（[`IpcReply::Failed`]）。
    pub struct AboutInfo {
        pub version: String,
        /// 构建期注入的提交号；拿不到 git 时为 `unknown`
        pub commit: String,
        /// 构建日期（UTC，`YYYY-MM-DD`）
        pub build_date: String,
        pub data_dir: String,
        pub logs_dir: String,
        /// LICENSE / NOTICE / THIRD-PARTY-NOTICES.txt 所在目录（IR-G3-04）；解析不出时为空串
        pub licenses_dir: String,
        /// 形状合法（`owner/repo`）的发布源；未配置为空串（D3）
        pub update_repo: String,
    }
}

ipc_contract! {
    /// `recheck-log-config` 成功（F2-01）：当场探一次炉石进程、重跑 log.config 自检后的结论。字段序照抄原
    /// `json!`：`ok`、`error`、`changed`、`path`、`config`。失败只有越权信封（[`IpcReply::Failed`]）。
    pub struct RecheckLogConfigReply {
        /// 恒 `true`
        pub ok: bool,
        /// log.config 写入失败的原因；没有时 `null`（恒写出）
        pub error: Option<String>,
        /// 炉石仍需重启（进程创建早于写入）
        pub changed: bool,
        /// log.config 的路径；取不到 `%LOCALAPPDATA%` 时 `null`（恒写出）
        pub path: Option<String>,
        /// 所需的最小配置全文（写入失败时「复制配置」给玩家手动粘贴）
        pub config: String,
    }
}

ipc_contract! {
    /// `pick-hs-install-dir` 的回包（F2-05），成败同一个形状：成功 `{ ok: true, error: null, path: <目录> }`；
    /// 取消 `{ ok: false, error: "cancel" }`；不合格 `{ ok: false, error: <原因码>, path: <选中的原始路径> }`
    /// （`shape` / `missing` / `notHs`）；写设置失败 `write`、越权 `forbidden`（都不带 `path`）。
    pub struct PickHsInstallDirReply {
        pub ok: bool,
        /// 失败原因码；成功时 `null`（恒写出）
        pub error: Option<String>,
        /// 成功时是写进设置的目录；不合格时是选中的原始路径；其余缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub path: Option<String>,
    }
}

impl PickHsInstallDirReply {
    /// `{ ok: true, error: null, path }`
    #[must_use]
    pub fn picked(path: String) -> Self {
        Self {
            ok: true,
            error: None,
            path: Some(path),
        }
    }

    /// `{ ok: false, error: <code> }`，不合格时再带 `path`
    #[must_use]
    pub fn failed(code: IpcErrorCode, path: Option<String>) -> Self {
        Self {
            ok: false,
            error: Some(code.into()),
            path,
        }
    }
}

impl From<IpcResult> for PickHsInstallDirReply {
    /// `{ ok, error }` 信封原样搬过来（`path` 缺省，线上字节相同）。
    fn from(result: IpcResult) -> Self {
        Self {
            ok: result.ok,
            error: result.error,
            path: None,
        }
    }
}

ipc_contract! {
    /// `rotate-http-overlay-token` 成功：`{ ok: true, url, error: null }`——`url` 恒写出，HTTP 覆盖页还没在
    /// 监听时是 `null`。失败（`unavailable` / `write` / `forbidden`）走 [`IpcReply::Failed`]（不带 `url`）。
    ///
    /// 读侧注意：本类型除 `ok` 外全是 `Option`，`IpcReply<Self>` 读失败信封时会先按 `Data` 读成
    /// `{ ok: false, url: None, error: Some(code) }`（不是 `Failed`）——按 `ok` 判定，结论相同。
    pub struct RotateHttpOverlayTokenReply {
        /// 恒 `true`
        pub ok: bool,
        /// 换 token 之后的完整地址；服务尚未监听时 `null`（恒写出）
        pub url: Option<String>,
        /// 恒 `null`（恒写出）
        pub error: Option<String>,
    }
}

impl RotateHttpOverlayTokenReply {
    /// `{ ok: true, url, error: null }`
    #[must_use]
    pub fn rotated(url: Option<String>) -> Self {
        Self {
            ok: true,
            url,
            error: None,
        }
    }
}

ipc_contract! {
    /// `skin-pick-image` 成功：`{ ok: true, url }`（**没有** `error` 字段，与 TS 版同）；`url` 是底图复制进
    /// `userData/skins/current/` 之后的 `file://` 地址。失败（`cancel` / `badExt` / `empty` / `tooBig` /
    /// `write` / `forbidden`）走 [`IpcReply::Failed`]。
    pub struct SkinPickImageReply {
        /// 恒 `true`
        pub ok: bool,
        pub url: String,
    }
}

ipc_contract! {
    /// `skin-import` 成功：`{ ok: true, error: null, json: <文件原文>, issues? }`。形状不对（扩展名、> 64 KB、不是
    /// JSON、顶层不是对象）走 [`IpcReply::Failed`] `badData`；其余失败（`cancel` / 读文件的错误码 / `forbidden`）同样走
    /// [`IpcReply::Failed`]。
    ///
    /// 形状对、但宿主皮肤闸（`hm_contract::skin::advanced_json_issues`，WASM 批 3 起与渲染层同一份校验）不收的文件
    /// **照样回原文**，另带 `issues`（R10-X1：渲染层照修前把原文填进编辑框、逐条列 `skin.issue.*` 原因、不落盘）。
    pub struct SkinImportReply {
        /// 恒 `true`
        pub ok: bool,
        /// 恒 `null`（恒写出）
        pub error: Option<String>,
        pub json: String,
        /// 宿主皮肤闸不收这份文本的原因（非空）；缺省 = 闸收下
        #[serde(skip_serializing_if = "Option::is_none")]
        pub issues: Option<Vec<crate::skin::SkinIssueVM>>,
    }
}

impl SkinImportReply {
    /// `{ ok: true, error: null, json }`（宿主皮肤闸收下）
    #[must_use]
    pub fn of(json: String) -> Self {
        Self {
            ok: true,
            error: None,
            json,
            issues: None,
        }
    }

    /// `{ ok: true, error: null, json, issues }`（形状对、宿主皮肤闸不收：原文照回，原因随 `issues`）
    #[must_use]
    pub fn rejected(json: String, issues: Vec<crate::skin::SkinIssueVM>) -> Self {
        Self {
            ok: true,
            error: None,
            json,
            issues: Some(issues),
        }
    }
}

ipc_contract! {
    /// 一个用户皮肤预设的索引条目：`userData/skins/index.json` 与 `skin-preset-*` 回包共用（原
    /// `hm-app` 的 `skin_presets::UserSkinPreset`，w0-typed-b 移入契约，`hm-app` 经 `pub use` 保留旧路径；
    /// serde 口径逐字照搬，盘上文件与线上字节都不变）。
    pub struct UserSkinPreset {
        pub id: String,
        pub name: String,
        pub created_at: i64,
        pub updated_at: i64,
    }
}

ipc_contract! {
    /// `skin-preset-list` 成功：预设索引加 `ok: true`。原写法先序列化索引再追加 `ok`，字段序因此是
    /// `schemaVersion`、`presets`、`ok`。失败（`write` / `forbidden`）走 [`IpcReply::Failed`]。
    pub struct SkinPresetListReply {
        pub schema_version: i64,
        pub presets: Vec<UserSkinPreset>,
        /// 恒 `true`
        pub ok: bool,
        pub builtins: Vec<SkinBuiltinPreset>,
        pub default_thumb: [String; 8],
    }
}

ipc_contract! {
    /// `skin-preset-save` / `skin-preset-select` 成功：选中槽位的内容加 `ok: true`（同上，先序列化再追加：
    /// `preset`、`json`、`image`、`ok`）。失败（`invalid` / `write` / `forbidden`；`skin-preset-select` 另有 `badData`：
    /// 预设里的高级层没过宿主皮肤闸，整次不写——r10-accept-fix4 P3-1）走 [`IpcReply::Failed`]。
    pub struct SkinPresetSelectionReply {
        pub preset: UserSkinPreset,
        /// 槽内的皮肤 JSON
        pub json: String,
        /// 槽内底图的渲染层 URL；无底图时为空串
        pub image: String,
        /// 恒 `true`
        pub ok: bool,
    }
}

ipc_contract! {
    /// `skin-preset-rename` 成功：`{ ok: true, preset }`。失败（`invalid` / `write` / `forbidden`）走
    /// [`IpcReply::Failed`]。
    pub struct SkinPresetRenameReply {
        /// 恒 `true`
        pub ok: bool,
        pub preset: UserSkinPreset,
    }
}

impl SkinPresetRenameReply {
    /// `{ ok: true, preset }`
    #[must_use]
    pub fn of(preset: UserSkinPreset) -> Self {
        Self { ok: true, preset }
    }
}

#[cfg(test)]
mod w0_typed_b_tests {
    use serde_json::json;

    use super::*;

    fn s<T: Serialize>(x: &T) -> String {
        serde_json::to_string(x).expect("序列化")
    }

    /// 写出与期望字节逐字相同，再按同一类型读回与原值相等（往返）。
    fn round_trip<T>(value: &T, wire: &str)
    where
        T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
    {
        assert_eq!(s(value), wire);
        let back: T = serde_json::from_str(wire).expect("读回");
        assert_eq!(&back, value, "{wire}");
    }

    /// `null` / 裸字符串回包：成功写出 `null` 或字符串本身，失败是信封；读回时各归各位。
    #[test]
    fn unit_and_bare_string_replies_are_wire_transparent() {
        round_trip(&IpcReply::<()>::Data(()), "null");
        round_trip(
            &IpcReply::<()>::failed(IpcErrorCode::Forbidden),
            r#"{"ok":false,"error":"forbidden"}"#,
        );
        round_trip(
            &IpcReply::Data(Some("http://127.0.0.1:9700/?t=abc".to_string())),
            r#""http://127.0.0.1:9700/?t=abc""#,
        );
        round_trip(&IpcReply::<Option<String>>::Data(None), "null");
        round_trip(
            &IpcReply::<Option<String>>::failed(IpcErrorCode::Forbidden),
            r#"{"ok":false,"error":"forbidden"}"#,
        );
    }

    /// `get-state`：快照原样写出（键序 = 插入序，不按结构体声明序重排），读回相等。
    #[test]
    fn app_state_snapshot_keeps_the_prebuilt_tree() {
        let tree =
            json!({ "seq": 7, "lang": "zh-CN", "settings": { "lang": "zh-CN" }, "i18n": {} });
        let snapshot = match tree.clone() {
            serde_json::Value::Object(map) => AppStateSnapshot(map),
            _ => AppStateSnapshot::default(),
        };
        let wire = s(&tree);
        assert_eq!(
            wire,
            r#"{"seq":7,"lang":"zh-CN","settings":{"lang":"zh-CN"},"i18n":{}}"#
        );
        round_trip(&IpcReply::Data(snapshot), &wire);
        assert_eq!(
            s(&IpcReply::<AppStateSnapshot>::failed(
                IpcErrorCode::Forbidden
            )),
            r#"{"ok":false,"error":"forbidden"}"#
        );
    }

    #[test]
    fn about_info_serializes_like_the_hand_built_json() {
        round_trip(
            &IpcReply::Data(AboutInfo {
                version: "0.9.0".into(),
                commit: "abc1234".into(),
                build_date: "2026-09-28".into(),
                data_dir: "C:\\Users\\u\\AppData\\Roaming\\HearthMate".into(),
                logs_dir: "C:\\Users\\u\\AppData\\Roaming\\HearthMate\\logs".into(),
                licenses_dir: String::new(),
                update_repo: "owner/repo".into(),
            }),
            r#"{"version":"0.9.0","commit":"abc1234","buildDate":"2026-09-28","dataDir":"C:\\Users\\u\\AppData\\Roaming\\HearthMate","logsDir":"C:\\Users\\u\\AppData\\Roaming\\HearthMate\\logs","licensesDir":"","updateRepo":"owner/repo"}"#,
        );
        round_trip(
            &IpcReply::<AboutInfo>::failed(IpcErrorCode::Forbidden),
            r#"{"ok":false,"error":"forbidden"}"#,
        );
    }

    #[test]
    fn recheck_log_config_reply_writes_nulls() {
        round_trip(
            &IpcReply::Data(RecheckLogConfigReply {
                ok: true,
                error: None,
                changed: false,
                path: None,
                config: "[Power]\nLogLevel=1\n".into(),
            }),
            r#"{"ok":true,"error":null,"changed":false,"path":null,"config":"[Power]\nLogLevel=1\n"}"#,
        );
        round_trip(
            &IpcReply::Data(RecheckLogConfigReply {
                ok: true,
                error: Some("denied".into()),
                changed: true,
                path: Some("C:\\L\\log.config".into()),
                config: String::new(),
            }),
            r#"{"ok":true,"error":"denied","changed":true,"path":"C:\\L\\log.config","config":""}"#,
        );
        round_trip(
            &IpcReply::<RecheckLogConfigReply>::failed(IpcErrorCode::Forbidden),
            r#"{"ok":false,"error":"forbidden"}"#,
        );
    }

    #[test]
    fn pick_hs_install_dir_reply_covers_every_branch() {
        round_trip(
            &PickHsInstallDirReply::picked("D:\\Hearthstone".into()),
            r#"{"ok":true,"error":null,"path":"D:\\Hearthstone"}"#,
        );
        round_trip(
            &PickHsInstallDirReply::failed(IpcErrorCode::Cancel, None),
            r#"{"ok":false,"error":"cancel"}"#,
        );
        round_trip(
            &PickHsInstallDirReply::failed(IpcErrorCode::NotHs, Some("D:\\x".into())),
            r#"{"ok":false,"error":"notHs","path":"D:\\x"}"#,
        );
        round_trip(
            &PickHsInstallDirReply::from(IpcResult::failure(IpcErrorCode::Forbidden)),
            r#"{"ok":false,"error":"forbidden"}"#,
        );
    }

    #[test]
    fn rotate_token_reply_always_writes_url() {
        round_trip(
            &IpcReply::Data(RotateHttpOverlayTokenReply::rotated(Some(
                "http://127.0.0.1:9700/?t=x".into(),
            ))),
            r#"{"ok":true,"url":"http://127.0.0.1:9700/?t=x","error":null}"#,
        );
        round_trip(
            &IpcReply::Data(RotateHttpOverlayTokenReply::rotated(None)),
            r#"{"ok":true,"url":null,"error":null}"#,
        );
        // 失败信封只核写出：本类型除 `ok` 外全是 `Option`，读侧按它也读得出信封（`ok: false`、`url` 缺省），
        // 所以不做「读回成 Failed」的断言——按 `ok` 判定即可（见类型文档）
        assert_eq!(
            s(&IpcReply::<RotateHttpOverlayTokenReply>::failed(
                IpcErrorCode::Unavailable
            )),
            r#"{"ok":false,"error":"unavailable"}"#
        );
    }

    #[test]
    fn skin_replies_serialize_like_the_hand_built_json() {
        round_trip(
            &IpcReply::Data(SkinPickImageReply {
                ok: true,
                url: "file:///C:/u/skins/current/bg-1.png".into(),
            }),
            r#"{"ok":true,"url":"file:///C:/u/skins/current/bg-1.png"}"#,
        );
        round_trip(
            &IpcReply::<SkinPickImageReply>::failed(IpcErrorCode::TooBig),
            r#"{"ok":false,"error":"tooBig"}"#,
        );
        round_trip(
            &IpcReply::Data(SkinImportReply::of("{}".into())),
            r#"{"ok":true,"error":null,"json":"{}"}"#,
        );
        // R10-X1：宿主皮肤闸不收的文件照回原文，原因随 `issues`（码 + 变量，无变量的码不带 `params`）
        let bad = r##"{"surface":{"line":"url(x)"},"overlay":{"maskBg":"#0008"}}"##;
        let mut path = indexmap::IndexMap::new();
        path.insert(
            "path".to_string(),
            crate::skin::SkinIssueParam::Text("surface.line".into()),
        );
        round_trip(
            &IpcReply::Data(SkinImportReply::rejected(
                bad.into(),
                vec![
                    crate::skin::SkinIssueVM {
                        code: crate::skin::SkinIssueCode::BadColor,
                        params: Some(path),
                    },
                    crate::skin::SkinIssueVM {
                        code: crate::skin::SkinIssueCode::MaskOpaque,
                        params: None,
                    },
                ],
            )),
            r##"{"ok":true,"error":null,"json":"{\"surface\":{\"line\":\"url(x)\"},\"overlay\":{\"maskBg\":\"#0008\"}}","issues":[{"code":"badColor","params":{"path":"surface.line"}},{"code":"maskOpaque"}]}"##,
        );
        round_trip(
            &IpcReply::<SkinImportReply>::failed(IpcErrorCode::BadData),
            r#"{"ok":false,"error":"badData"}"#,
        );
        let preset = UserSkinPreset {
            id: "p1".into(),
            name: "夜".into(),
            created_at: 1,
            updated_at: 2,
        };
        round_trip(
            &IpcReply::Data(SkinPresetListReply {
                schema_version: 1,
                presets: vec![preset.clone()],
                ok: true,
                builtins: Vec::new(),
                default_thumb: Default::default(),
            }),
            r#"{"schemaVersion":1,"presets":[{"id":"p1","name":"夜","createdAt":1,"updatedAt":2}],"ok":true,"builtins":[],"defaultThumb":["","","","","","","",""]}"#,
        );
        round_trip(
            &IpcReply::Data(SkinPresetSelectionReply {
                preset: preset.clone(),
                json: "{}".into(),
                image: String::new(),
                ok: true,
            }),
            r#"{"preset":{"id":"p1","name":"夜","createdAt":1,"updatedAt":2},"json":"{}","image":"","ok":true}"#,
        );
        round_trip(
            &IpcReply::Data(SkinPresetRenameReply::of(preset)),
            r#"{"ok":true,"preset":{"id":"p1","name":"夜","createdAt":1,"updatedAt":2}}"#,
        );
        round_trip(
            &IpcReply::<SkinPresetRenameReply>::failed(IpcErrorCode::Write),
            r#"{"ok":false,"error":"write"}"#,
        );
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

/// 宿主推给渲染层的事件名（宿主 `emit`，渲染层 `event.listen`），两边都引这里。
pub mod events {
    /// 整本 i18n 字典（[`super::StreamKind::I18n`] 的事件回落）。
    pub const I18N: &str = "i18n";
    /// 变了的那几片分片（[`super::StreamKind::Shard`] 的事件回落）。
    pub const STATE_SHARD: &str = "state-shard";
    /// 热帧（[`super::StreamKind::State`] 的事件回落）。
    pub const STATE: &str = "state";
    /// 关窗被拦成藏进托盘时推给主窗（无载荷）。
    pub const MAIN_HIDDEN_TO_TRAY: &str = "main-hidden-to-tray";
    /// 全局热键推给悬浮层的动作（载荷 [`crate::overlay::OverlayHotkeyPayload`]）。
    pub const OVERLAY_HOTKEY: &str = "overlay-hotkey";
    /// 锁定态按住 Alt 的临时交互进出（载荷是布尔）。
    pub const OVERLAY_PEEK: &str = "overlay-peek";
    /// 剪贴板里出现新的卡组码时推给主窗（载荷是卡组码字符串），主窗弹导入横幅。
    pub const CLIPBOARD_DECK: &str = "clipboard-deck";
    /// 悬浮层要主窗到前台并深链时，宿主转推给主窗（载荷 `{ tab, anchor? }`；与悬浮层调的同名命令是两条路）。
    pub const FOCUS_MAIN: &str = "focus-main";
    /// 悬浮层要主窗弹一句提示时，宿主转推给主窗（载荷 `{ kind, key }`；与悬浮层调的同名命令是两条路）。
    pub const OVERLAY_NOTIFY: &str = "overlay-notify";
}

/// 渲染层调用的命令通道名（kebab-case，`invoke` 前换成 snake_case 的 Tauri 命令名）：宿主的通道策略表登记的
/// 也是这几个常量。
pub mod commands {
    /// 渲染层就绪：宿主给这扇窗补发整份快照。
    pub const RENDERER_READY: &str = "renderer-ready";
    /// 状态流的消费者确认（见下「状态流的消费者确认」）。
    pub const STATE_STREAM_ACK: &str = "state-stream-ack";
}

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
            StreamKind::I18n => events::I18N,
            StreamKind::Shard => events::STATE_SHARD,
            StreamKind::State => events::STATE,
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

/* 订阅时声明受众（r14-frame-keys，w3-size-r13 §3.2）：`subscribe-state-stream` 的可选入参 `audience`。
 *
 * 不声明（悬浮层包 / 独立面板窗不传）：宿主按窗口 label 定受众（主窗 / 悬浮层类）。声明 [`STATE_STREAM_AUDIENCE_MAIN`]（hm-ui 主窗包；只在
 * 主窗 label 上认）：宿主经这条 Channel 只写 [`MAIN_PROJECTION_KEYS`] 里的顶层键——热帧少对局态 7 键与悬浮层类字段，
 * 分片少 metaStats 三片与 bgPool。事件回落不裁（没有按订阅区分的余地，仍是全量）；`get-state` 回包见下（r14-getstate-audience）。
 */

/// `subscribe-state-stream` 入参 `audience` 的取值：订阅方按主窗投影解帧（hm-ui 主窗包的 `MainState`）。
pub const STATE_STREAM_AUDIENCE_MAIN: &str = "mainProjection";

/// 主窗投影解的顶层键（`AppState` 的线上名，按 `AppState` 字段序）：hm-ui 主窗的合帧器只拷 / 只留这些，
/// 声明了 [`STATE_STREAM_AUDIENCE_MAIN`] 的订阅宿主只写这些（含分片键 `settings` / `cloud` / `skin`）。
/// hm-ui `MainState` 增删顶层字段时同步这里（hm-ui `state.rs` 的守卫用例按样例快照核对解码结果不变）。
pub const MAIN_PROJECTION_KEYS: [&str; 14] = [
    "seq",
    "arenaRevision",
    "matchesRevision",
    "lang",
    "settings",
    "hs",
    "cardsDb",
    "deck",
    "opp",
    "game",
    "session",
    "cloud",
    "status",
    "skin",
];

/* `get-state` 同样可声明受众（r14-getstate-audience）：可缺省的具名入参 `audience`，取值与归一同 `subscribe-state-stream`
 * （只在主窗 label 上认 [`STATE_STREAM_AUDIENCE_MAIN`]；没声明、`null`、不认识的值、非主窗声明，一律按没声明处理）。
 *
 * 声明了：回包（完整快照）只带 [`MAIN_PROJECTION_KEYS`] 里的顶层键，外加字典 `i18n`（字典不按受众裁，同状态流）——热帧部分
 * 就是这扇窗经 Channel 收的那份，分片只留 `settings` / `cloud` / `skin`。不声明（悬浮层包不传、主窗状态页重探也不传）：
 * 回包是完整快照。没有新增类型，只是入参。
 */

ipc_contract! {
    /// `subscribe-state-stream` 的成功回包：`{ ok: true, format, sub }`。`format` 是宿主写出的帧格式版本
    /// （[`STATE_STREAM_FORMAT`]），渲染层不认识就退回事件路径；失败（越权 `forbidden`）走
    /// `IpcReply::Failed` 的 `{ ok: false, error }` 信封。
    pub struct StateStreamSubscribed {
        pub ok: bool,
        pub format: u32,
        /// 这条订阅的代次（审阅 A08）：宿主全局单调递增、每次订阅分配新值，从 1 起。渲染层确认
        /// （`state-stream-ack`）时原样带回，宿主据此拒掉上一页 / 上一条订阅的迟到确认
        pub sub: u64,
    }
}

/* 状态流的消费者确认（审阅 A08 缓解，`state-stream-ack`）
 *
 * Tauri 的 `Channel::send` 成功只说明消息进了宿主侧队列（≥1024 字节的进 `ChannelDataIpcQueue`，等页面来取），
 * 不说明渲染层已消费；渲染层卡住时宿主若照写，队列只涨不消。于是渲染层按订阅累计确认：
 *
 * - 入参：`invoke('state_stream_ack', { sub, received })`。`sub` = 订阅回包里的 [`StateStreamSubscribed::sub`]；
 *   `received` = 渲染层在这条订阅上**累计已应用**的消息条数（每条 Channel 消息计 1，从 0 起，不随重发清零）。
 *   身份取调用窗口的 label，不看载荷。回包是 [`IpcResult`]：接受 `{ ok: true, error: null }`；旧代 / 越界 /
 *   这扇窗没有订阅时 `{ ok: false, error }`（不是故障，渲染层忽略即可）；越权 `forbidden`。
 * - 节流：至多每 [`STATE_STREAM_ACK_THROTTLE_MS`] 一次；未确认达预算一半（条数或字节）立即发；最后一条消息后
 *   [`STATE_STREAM_ACK_THROTTLE_MS`] 补一个尾包；另每 [`STATE_STREAM_ACK_HEARTBEAT_MS`] 心跳一次（`received`
 *   没变也发）——宿主靠它判断渲染层还活着。
 * - 宿主：每窗未确认至多 [`STATE_STREAM_MAX_UNACKED`] 条且 [`STATE_STREAM_MAX_UNACKED_BYTES`] 字节，超了这扇窗
 *   停写；之后收到确认（含心跳）且在途降到一半以下，宿主给这扇窗定向整份重发（字典 → 全部分片 → 热帧），
 *   渲染层照 `renderer-ready` 的补发处理即可。
 * - 可选入参 `resync`（审阅 A08 复核）：`invoke('state_stream_ack', { sub, received, resync: true })` 表示渲染层
 *   丢弃过字典 / 分片帧（解码失败）、需要整份重发；缺省 / `null` 即 `false`，不是布尔回 `invalid`。被丢弃的消息
 *   照样计入 `received`（它只数「处理过」的条数，否则累计确认永远越不过去）。宿主先按常规处理 `received`，再对
 *   这条订阅记下待重发；同一订阅每 2 s 至多受理一次，多余的忽略（不报错），降级的窗口不受理。渲染层侧自己限速：
 *   同一订阅 2 s 内至多一次，连续 3 次后退避到 10 s。
 * - 合并：每条订阅至多一份未确认完的整份重发。上一份重发写出的最后一条还没被确认越过时，新的重发请求
 *   （`renderer-ready`、停写恢复、`resync`）不叠发，只合并成一份待发；确认越过上一份的结束序号后宿主再发这一份。
 */

/// 每窗状态流未确认消息的条数上限（审阅 A08）。广播去抖 80 ms，一秒至多约 12 条热帧；渲染层每 250 ms
/// 确认一次时在途通常只有 3–4 条，32 条约合 2.5 s 不确认——足够区分「一时繁忙」与「卡住」。
pub const STATE_STREAM_MAX_UNACKED: usize = 32;

/// 每窗状态流未确认消息的字节上限（审阅 A08）：4 MiB。热帧通常几到几十 KB，这个量够正常收流不触发；卡住的
/// 渲染层最多让宿主侧队列积压这么多（外加至多一份整份重发）。
pub const STATE_STREAM_MAX_UNACKED_BYTES: u64 = 4 * 1024 * 1024;

/// 渲染层确认的节流间隔与尾包延迟（毫秒）。
pub const STATE_STREAM_ACK_THROTTLE_MS: u32 = 250;

/// 渲染层确认的心跳间隔（毫秒）：`received` 没变也发，宿主据此判断渲染层活着、可以恢复停写的窗口。
pub const STATE_STREAM_ACK_HEARTBEAT_MS: u32 = 1000;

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
        assert_eq!(StreamKind::from_event(events::OVERLAY_HOTKEY), None);
        // 标签是互不相同的 ASCII 字母（TS 桥按 charCode 分流）
        let tags: std::collections::BTreeSet<u8> =
            StreamKind::ALL.iter().map(|k| k.tag()).collect();
        assert_eq!(tags.len(), 3);
        assert!(tags.iter().all(u8::is_ascii_lowercase));
        // 事件名是线上约定：替身宿主（hm-browser `tauri-mock.js`）照字面量发
        assert_eq!(
            StreamKind::ALL.map(StreamKind::event),
            ["i18n", "state-shard", "state"]
        );
    }

    /// 回包的线上形状：成功 `{ ok: true, format: 1, sub }`（`sub` 必填）；失败走信封；wasm 端 untagged 读回不混淆。
    #[test]
    fn subscribe_reply_is_wire_transparent() {
        let ok: IpcReply<StateStreamSubscribed> = IpcReply::Data(StateStreamSubscribed {
            ok: true,
            format: STATE_STREAM_FORMAT,
            sub: 7,
        });
        let v = serde_json::to_value(&ok).expect("序列化");
        assert_eq!(v, json!({ "ok": true, "format": 1, "sub": 7 }));
        let back: IpcReply<StateStreamSubscribed> = serde_json::from_value(v).expect("读回");
        assert_eq!(back, ok);
        assert!(!matches!(
            serde_json::from_value::<IpcReply<StateStreamSubscribed>>(
                json!({ "ok": true, "format": 1 })
            ),
            Ok(IpcReply::Data(_))
        ));
        let failed: IpcReply<StateStreamSubscribed> =
            serde_json::from_value(json!({ "ok": false, "error": "forbidden" })).expect("读回");
        assert_eq!(failed, IpcReply::failed(IpcErrorCode::Forbidden));
    }
}

#[cfg(test)]
mod r14_frame_keys_tests {
    use super::{MAIN_PROJECTION_KEYS, STATE_STREAM_AUDIENCE_MAIN};
    use crate::types::{AppState, StatusVM, STATE_SHARD_KEYS};

    /// 主窗投影的键都是 `AppState` 的顶层线上名、不重复、按 `AppState` 字段序；含 `seq`，不含字典；分片键只有
    /// `settings` / `cloud` / `skin`（metaStats 三片与 bgPool 主窗不读）。
    #[test]
    fn main_projection_keys_are_app_state_wire_keys_in_field_order() {
        // `status` / `skin` 缺省不写出：给上值，序列化才列得全
        let full = serde_json::to_value(AppState {
            status: Some(StatusVM::default()),
            skin: Some(crate::skin::SkinFrameVM::default()),
            ..AppState::default()
        })
        .expect("序列化");
        let wire: Vec<&str> = full
            .as_object()
            .expect("对象")
            .keys()
            .map(String::as_str)
            .collect();
        let at: Vec<usize> = MAIN_PROJECTION_KEYS
            .iter()
            .map(|k| {
                wire.iter()
                    .position(|w| w == k)
                    .unwrap_or_else(|| panic!("{k} 不是 AppState 的顶层键"))
            })
            .collect();
        assert!(
            at.windows(2).all(|w| w[0] < w[1]),
            "按 AppState 字段序、不重复"
        );
        assert_eq!(MAIN_PROJECTION_KEYS[0], "seq");
        assert!(!MAIN_PROJECTION_KEYS.contains(&"i18n"), "字典另走 i18n 流");
        let shards: Vec<&str> = MAIN_PROJECTION_KEYS
            .iter()
            .copied()
            .filter(|k| STATE_SHARD_KEYS.contains(k))
            .collect();
        assert_eq!(shards, ["settings", "cloud", "skin"]);
        assert_eq!(STATE_STREAM_AUDIENCE_MAIN, "mainProjection");
    }
}

/* ───────────── WASM 批 2（w2-host-status）：`set-ui-mode`（M-02，普通 / 专家模式的宿主原子写） ───────────── */
//
// 此前「普通 / 专家」补丁由渲染层拼（`src/shared/uiMode.ts` 的 `uiModeShowPatch` / `uiModeCounterModes`，经
// `appSettings.uiModePatch` 叠计数器待确认层），再整份 `set-setting`。批 2 起宿主在设置串行闸下读当前值、
// 拼补丁、按到达序写（`hm-app` 的 `onboarding::ui_mode_plan` + `ipc::core::set_ui_mode`），口径与 TS 一致：
// IR2-G-03 用户裁决「切专家一键开启全部模块、计数器 auto 抬成 always（手调的 never 保留）」，切普通回到
// `NORMAL_MODULE_OFF` 四项关、计数器全 auto、`showSession` 不动；被改动键的旧值进「恢复上次设置」的 `mode` 快照。

/// `set-ui-mode` 的调用处：两处写的键不同（TS `app.ts` 的 `applyUiMode` / `appSettings.ts` 的 `writeUiMode`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UiModeSource {
    /// 首启第 5 步：写 `uiMode` + `onboardingStep`（点亮第 5 步那一位）；引导未完成时才连带改模块开关与计数器表
    Onboarding,
    /// 设置页模式开关：每次都写 `uiMode` + 模块开关 + 计数器表，不碰 `onboardingStep`
    #[default]
    Settings,
}

/// 渲染层计数器表「待确认写入层」里的一格（IR-E-22：TS `settingsCounters.pendingCounterModes`——
/// 用户刚改了、`set-setting` 还没回流的那几格）。宿主以「落盘值 ⊕ 这一层」为底算专家补丁。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CounterModeOverride {
    pub id: crate::types::SpecialCounterId,
    pub side: CounterSide,
    pub vis: crate::types::CounterVis,
}

ipc_contract! {
    /// `set-ui-mode` 的入参（通道入参名 `payload`）。
    pub struct SetUiModeRequest {
        pub mode: crate::types::UiMode,
        pub source: UiModeSource,
        /// 渲染层本会话已发出、尚未回流的「第 4 步预览完成」写入（TS `markedPreview`）；只在 `onboarding` 时读
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub preview_done: Option<bool>,
        /// 计数器表的待确认写入层（IR-E-22）；缺省为空
        #[serde(default)]
        pub pending_counter_modes: Vec<CounterModeOverride>,
    }
}

ipc_contract! {
    /// `set-ui-mode` 的成功回包；失败走信封 `{ ok: false, error }`（`invalid` / `write` / `forbidden`）。
    pub struct SetUiModeReply {
        pub ok: bool,
        /// 「恢复上次设置」快照超过 16 KB、这次没存（渲染层据此提示 `toast.snapshotTooLarge`）
        pub snapshot_skipped: bool,
        /// 设置已落盘、但没生效的副作用名（同 `IpcApplied.applyErrors`）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub apply_errors: Option<Vec<String>>,
    }
}

#[cfg(test)]
mod w2_host_status_tests {
    use super::{
        CounterModeOverride, CounterSide, IpcErrorCode, IpcReply, SetUiModeReply, SetUiModeRequest,
        UiModeSource,
    };
    use crate::types::{CounterVis, SpecialCounterId, UiMode};
    use serde_json::json;

    /// 入参：渲染层只给 `mode` / `source` 也能读（待确认层与预览位缺省）；字面量即 camelCase。
    #[test]
    fn set_ui_mode_request_reads_minimal_and_full_shapes() {
        let min: SetUiModeRequest =
            serde_json::from_value(json!({ "mode": "expert", "source": "settings" })).expect("读");
        assert_eq!(min.mode, UiMode::Expert);
        assert_eq!(min.source, UiModeSource::Settings);
        assert_eq!(min.preview_done, None);
        assert!(min.pending_counter_modes.is_empty());
        let full: SetUiModeRequest = serde_json::from_value(json!({
            "mode": "normal",
            "source": "onboarding",
            "previewDone": true,
            "pendingCounterModes": [{ "id": "fatigue", "side": "opp", "vis": "never" }],
        }))
        .expect("读");
        assert_eq!(
            full.pending_counter_modes,
            vec![CounterModeOverride {
                id: SpecialCounterId::Fatigue,
                side: CounterSide::Opp,
                vis: CounterVis::Never,
            }]
        );
        assert_eq!(full.preview_done, Some(true));
        // 非法档位 / 来源读不进来（命令体回 invalid）
        assert!(serde_json::from_value::<SetUiModeRequest>(
            json!({ "mode": "all", "source": "settings" })
        )
        .is_err());
        assert!(serde_json::from_value::<SetUiModeRequest>(json!({ "mode": "normal" })).is_err());
    }

    /// 回包：成功形状与失败信封互不混淆（untagged 先试数据形状，信封缺 `snapshotSkipped`）。
    #[test]
    fn set_ui_mode_reply_is_wire_transparent() {
        let ok: IpcReply<SetUiModeReply> = IpcReply::Data(SetUiModeReply {
            ok: true,
            snapshot_skipped: false,
            apply_errors: None,
        });
        let v = serde_json::to_value(&ok).expect("序列化");
        assert_eq!(v, json!({ "ok": true, "snapshotSkipped": false }));
        assert_eq!(
            serde_json::from_value::<IpcReply<SetUiModeReply>>(v).expect("读回"),
            ok
        );
        let failed: IpcReply<SetUiModeReply> =
            serde_json::from_value(json!({ "ok": false, "error": "write" })).expect("读回");
        assert_eq!(failed, IpcReply::failed(IpcErrorCode::Write));
    }
}

/* ───────────────────────────── `twitch-auth`（外部审阅 U6：Device Code 授权） ───────────────────────────── */

/// `twitch-auth` 的动作（通道入参 `payload.action`）。
///
/// 授权流程本身在宿主跑（申请设备码、按 `interval` 轮询、拿到令牌后写 `twitchOauth`、过期前用 refresh token 续期）；
/// 渲染层只发起、查进度、请宿主打开授权页（宿主只开它自己从 Twitch 拿到的地址，不接受渲染层给的 URL）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TwitchAuthAction {
    /// 申请设备码并开始后台轮询（已有进行中的流程时作废旧的、重新开始）
    Start,
    /// 只读当前进度
    #[default]
    Status,
    /// 用系统浏览器打开本次流程的授权页（`verification_uri`）
    Open,
    /// 放弃进行中的流程（已存的令牌不动）
    Cancel,
    /// 断开：放弃流程、删 refresh token、清空 `twitchOauth`
    Disconnect,
}

/// `twitch-auth` 的进度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TwitchAuthPhase {
    /// 没有进行中的流程
    #[default]
    Idle,
    /// 已拿到设备码，等用户在 Twitch 页面输入 `userCode`
    Waiting,
    /// 授权成功，令牌已写入凭据管理器
    Success,
    /// 设备码过期（用户没在有效期内完成）
    Expired,
    /// 用户在 Twitch 页面拒绝了授权
    Denied,
    /// 其它失败（网络 / 未配置应用 ID / Twitch 回了认不出的错误），原因码在 `error`
    Error,
}

ipc_contract! {
    /// `twitch-auth` 的入参（通道入参名 `payload`）。
    pub struct TwitchAuthRequest {
        pub action: TwitchAuthAction,
    }
}

ipc_contract! {
    /// `twitch-auth` 的成功回包；越权 / 入参不对走信封 `{ ok: false, error }`（`forbidden` / `invalid`）。
    ///
    /// `phase` 必填：失败信封没有它，`IpcReply<Self>` 不会把信封误读成数据。
    pub struct TwitchAuthReply {
        /// 动作本身是否办成（`open` 没开成、`start` 没拿到设备码时为 `false`，原因码在 `error`）
        pub ok: bool,
        pub phase: TwitchAuthPhase,
        /// 等待中：用户要在 Twitch 页面输入的代码
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub user_code: Option<String>,
        /// 等待中：Twitch 授权页地址（只作展示；打开走 `open` 动作）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub verification_uri: Option<String>,
        /// 等待中：设备码剩余有效秒数
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub expires_in: Option<i64>,
        /// 原因码：`noClientId`（本构建没配 Twitch 应用 ID）/ `network` / `http` / `badReply` / `notWaiting` /
        /// `open` / `write` / `secret`；`phase = error` 时也带
        /// 续期线程记在流程槽的授权故障（`phase = error`）：`revoked`（refresh token 被撤销，令牌已清）/
        /// `refreshLost`（续期后记录没存下，令牌到期后要重新连接）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub error: Option<String>,
        /// 凭据管理器里有可续期的 Twitch 令牌（经本流程取得，过期前宿主自动续）
        pub auto_refresh: bool,
        /// 本构建配了 Twitch 应用 ID（构建期 `HM_TWITCH_CLIENT_ID`）。每个动作的回包都带；`false` 时 Device Code 授权走不通
        ///（`start` 回 `noClientId`），设置页不渲染「连接 Twitch」块，只留手工粘贴令牌（r15d d-twitch，用户 10-11 裁定）
        pub client_id_configured: bool,
    }
}

#[cfg(test)]
mod twitch_auth_tests {
    use serde_json::json;

    use super::{
        IpcErrorCode, IpcReply, TwitchAuthAction, TwitchAuthPhase, TwitchAuthReply,
        TwitchAuthRequest,
    };

    #[test]
    fn twitch_auth_request_reads_lowercase_actions_only() {
        for (raw, action) in [
            ("start", TwitchAuthAction::Start),
            ("status", TwitchAuthAction::Status),
            ("open", TwitchAuthAction::Open),
            ("cancel", TwitchAuthAction::Cancel),
            ("disconnect", TwitchAuthAction::Disconnect),
        ] {
            let req: TwitchAuthRequest =
                serde_json::from_value(json!({ "action": raw })).expect("读入参");
            assert_eq!(req.action, action);
        }
        assert!(serde_json::from_value::<TwitchAuthRequest>(json!({ "action": "Start" })).is_err());
        assert!(serde_json::from_value::<TwitchAuthRequest>(json!({})).is_err());
    }

    /// 回包：等待态带代码与地址；失败信封（没有 `phase`）读成 `Failed` 而不是数据。
    #[test]
    fn twitch_auth_reply_is_wire_transparent() {
        let waiting: IpcReply<TwitchAuthReply> = IpcReply::Data(TwitchAuthReply {
            ok: true,
            phase: TwitchAuthPhase::Waiting,
            user_code: Some("ABCD-EFGH".to_owned()),
            verification_uri: Some("https://www.twitch.tv/activate".to_owned()),
            expires_in: Some(1800),
            error: None,
            auto_refresh: false,
            client_id_configured: true,
        });
        let v = serde_json::to_value(&waiting).expect("序列化");
        assert_eq!(
            v,
            json!({
                "ok": true, "phase": "waiting", "userCode": "ABCD-EFGH",
                "verificationUri": "https://www.twitch.tv/activate", "expiresIn": 1800,
                "autoRefresh": false, "clientIdConfigured": true
            })
        );
        assert_eq!(
            serde_json::from_value::<IpcReply<TwitchAuthReply>>(v).expect("读回"),
            waiting
        );
        assert!(!matches!(
            serde_json::from_value::<IpcReply<TwitchAuthReply>>(
                json!({ "ok": true, "phase": "idle", "autoRefresh": false })
            ),
            Ok(IpcReply::Data(_))
        ));
        let failed: IpcReply<TwitchAuthReply> =
            serde_json::from_value(json!({ "ok": false, "error": "forbidden" })).expect("读回");
        assert_eq!(failed, IpcReply::failed(IpcErrorCode::Forbidden));
    }
}
