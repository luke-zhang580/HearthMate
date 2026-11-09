//! 通用回包：`{ ok, error }` 信封、设置写入 / 另存为 / 打开目录的回包，以及「本命令的数据或失败信封」`IpcReply<T>`。

use super::*;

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
    /// `{ ok, error }`：成功 `error: null`、失败 `error: <错误码>`。
    ///
    /// `error` **恒写出**：渲染层按「键存在」判定，缺省与 `null` 不同义。
    pub struct IpcResult {
        pub ok: bool,
        pub error: Option<String>,
        /// 失败短因：宿主按错误类别（`ErrKind`，源头判定）写 `err.kind.*` 键；判不出类别的按原文兜底——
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

    /// `{ ok: <flag>, error: null }`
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
    /// 设置写入的结论（`set-lang` / `set-setting`）：设置已落盘、但部分副作用
    /// 没生效时，失败的副作用名进 `applyErrors`；全部生效时与 [`IpcResult`] 同形。
    ///
    /// `skinIssues`（只追加）：`set-setting` 补丁里的 `skinAdvancedJson` 没过宿主皮肤闸、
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
        /// 设置没写成（`error: "write"`）时的短因（口径同 [`IpcResult::reason`]）：落盘 IO 错误原文换成
        /// `err.kind.*` 键，启动时读失败、本次会话拒写为 `err.kind.readOnly`；缺省不写，线上字节与旧版相同
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub reason: Option<Box<UiText>>,
    }
}

ipc_contract! {
    /// 存盘类命令的结论（`export-matches-csv` / `export-match-replay` / `save-share-image` /
    /// `skin-export`）：成功 `{ ok: true, path }`；失败沿用 `{ ok: false, error }`。
    /// 例外：`save-share-image` 落盘成功但写剪贴板失败时回 `{ ok: true, path, error: "clipboard" }`。
    pub struct IpcSavedPath {
        pub ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub path: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub error: Option<String>,
    }
}

ipc_contract! {
    /// 打开目录类命令的三态（`open-logs-dir` / `open-backups-dir` / `open-app-dir`）：找到即 `{ ok: true }`；找不到时**不带** `error`，打开失败才带。
    pub struct IpcOpenResult {
        pub ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub error: Option<String>,
    }
}

/* ═══════════════ 命令数据与失败信封 ═══════════════ */

/// 一条命令的回包：本命令的数据形状 `T`，或失败信封 [`IpcResult`]（越权 `forbidden`、入参非法
/// `invalid`、存储不可用等）。
///
/// 序列化 `untagged`：直接写出 `T` 或 `{ ok: false, error }`，不加变体标签。
/// 反序列化先尝试 `Data(T)`，失败后再尝试 `Failed(IpcResult)`；若 `T` 本身能接收失败信封的形状，
/// 它会优先被读成 `Data`。调用方应按实际数据形状与 `ok` 字段处理结果。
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
/// 报 untagged 的原文案。不用 derive 的原因：untagged 先把输入缓冲成 serde
/// 内部的 `Content` 再逐变体试，WASM 前端里每个装进 `IpcReply` 的回包类型都因此多编一整份
/// `ContentRefDeserializer` 版；这里先整体读成 `serde_json::Value`，再按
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

/* ═══════════════ `ipc/{data,deck,cards,archetypes,replay}.rs` 其余命令的回包 ═══════════════
 *
 * 字段顺序、显式 `null` 与缺省字段由下面的类型和序列化测试约束。回包分两种形状：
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
    /// 成功：`{ ok: true, path }`。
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
