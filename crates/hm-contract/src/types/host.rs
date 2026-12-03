//! 宿主与炉石状态：存档问题、恢复提示、窗口矩形与模式、段位、内存读取、常驻循环健康、待写 / 丢失战绩、追赶、日志摄入问题、热键注册失败、HTTP 悬浮层错误、网络健康与卡库状态。

use super::*;

/* ═════════════════════════ 存档问题 / 窗口 / 炉石状态 ═════════════════════════ */

/// `StoreIssue.store`：哪一份存档。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StoreKind {
    #[default]
    #[serde(rename = "matches")]
    Matches,
    #[serde(rename = "decks")]
    Decks,
    #[serde(rename = "quality")]
    Quality,
    #[serde(rename = "arena")]
    Arena,
    #[serde(rename = "settings")]
    Settings,
    /// 「从备份恢复」的换入：失败 / 延期时挂一条，界面据此提示没恢复成。
    #[serde(rename = "restore")]
    Restore,
    /// 用户可编辑的配置文件（`archetypes.json` / `meta-stats.json` / `cloud-endpoints.json`），一个文件只挂一条：
    /// 不是 UTF-8 时有损读入，`detail` = `invalid-utf8: <文件名>`；读不了（`ReadError`，`detail` = `<文件名>`、
    /// `error` = 系统错误）或不是合法 JSON（`detail` = `invalid-json: <文件名>: <解析错误原文>`）时改用随包数据
    /// 或缺省值。
    #[serde(rename = "config")]
    Config,
}

/// `StoreIssue.kind`：出了什么问题。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StoreIssueKind {
    #[default]
    #[serde(rename = "corrupt")]
    Corrupt,
    #[serde(rename = "read-error")]
    ReadError,
    #[serde(rename = "archive-failed")]
    ArchiveFailed,
    #[serde(rename = "persist-failed")]
    PersistFailed,
}

/// 密钥（OBS 密码 / Twitch OAuth）在设置加载时被判定不可用的具体原因。
///
/// 两种情况若静默折成空串，界面上会与「用户压根没填」无法区分：
/// - `missing`：占位 `keyring:v1:` 还在，但凭据后端（Windows 凭据管理器 / 文件回落）
///   里已经没有这个条目（例如把备份恢复到另一台机器）；
/// - `backend-error`：读凭据后端本身失败（钥匙环被锁定等），是否还在存不确定。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SecretIssueKind {
    #[default]
    #[serde(rename = "missing")]
    Missing,
    #[serde(rename = "backend-error")]
    BackendError,
}

/// 宿主一次失败的类别（线上名即短因键 `err.kind.<kind>` 的后缀）：在错误源头按 `io::ErrorKind`、Windows 系统错误码与
/// HTTP 失败的种类判定（`hm_core::err_kind`），界面按它取短因，系统给的原文进悬停提示。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ErrKind {
    /// 权限不足（拒绝访问，含安全软件拦截）
    Perm,
    /// 文件被其他程序占用
    Busy,
    /// 磁盘空间不足
    Disk,
    /// 网络超时
    Timeout,
    /// 连不上服务器（解析不了域名、被拒、断网）
    Net,
    /// 文件或目录不存在
    Missing,
    /// 源头判不出类别：界面按原文兜底（`HTTP 503` 这类短码照写，像系统错误串的写「发生系统错误」）
    #[default]
    Other,
}

contract! {
    /// 宿主一次失败：`kind` 决定界面上的短因，`detail` 是原文（悬停提示与日志；`kind` 为 `other` 时界面按它兜底）。
    pub struct HostErrorVM {
        pub kind: ErrKind,
        pub detail: String,
    }
}

impl Eq for HostErrorVM {}

/// `HsVM.restoreNotice.kind`：本次启动「从备份恢复」换入的结论。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RestoreNoticeKind {
    /// 已换入。
    #[default]
    Applied,
    /// 失败、已撤销，下次启动再试。
    Deferred,
    /// 失败且不再重试。
    Failed,
    /// 标记无效，已丢弃（数据未动）。
    Discarded,
}

contract! {
    /// 本次启动「从备份恢复」的换入结论：渲染层按 `ts` 只 toast 一次。
    pub struct RestoreNoticeVM {
        pub kind: RestoreNoticeKind,
        pub files: i64,
        pub attempts: i64,
        /// 换入失败，或换入后的待重投队列未能完整加载的原因。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub error: Option<HostErrorVM>,
        /// 旧队列已另行留底，未计入恢复文件数。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pending_set_aside: Option<bool>,
        pub ts: i64,
    }
}

contract! {
    /// 本地存档问题：损坏已备份、读失败、归档失败、落盘失败。
    pub struct StoreIssue {
        pub store: StoreKind,
        pub kind: StoreIssueKind,
        pub ts: i64,
        /// 备份文件名（同目录）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub backup: Option<String>,
        /// 元素级损坏：丢弃条数
        #[serde(skip_serializing_if = "Option::is_none")]
        pub dropped: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub total: Option<i64>,
        /// 不是系统错误的那部分说明：出问题的位置或标记（`archive` / `wal` / `compact` / `invalid-utf8: <文件名>` /
        /// 配置文件名 / 恢复结论 …），界面按它选句式，原文进悬停
        #[serde(skip_serializing_if = "Option::is_none")]
        pub detail: Option<String>,
        /// 系统给的失败（类别在源头判定，界面按类别取短因，原文进悬停）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub error: Option<HostErrorVM>,
    }
}

contract! {
    /// DIP（逻辑像素）矩形。
    ///
    /// 用 `f64`：DIP 是物理像素除以缩放比，125% / 150% 下必然出现小数。
    pub struct DipRect {
        pub x: f64,
        pub y: f64,
        pub width: f64,
        pub height: f64,
    }
}

/// 炉石窗口显示模式（侧车尽力判定，判不出为 unknown）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum HsWindowMode {
    #[serde(rename = "windowed")]
    Windowed,
    #[serde(rename = "borderless")]
    Borderless,
    #[serde(rename = "fullscreen")]
    Fullscreen,
    #[default]
    #[serde(rename = "unknown")]
    Unknown,
}

contract! {
    /// 侧车跟窗快照（DIP）。`updatedAt` 只在内容真正变化时刷新，避免每帧抖动触发广播。
    pub struct HsWindowVM {
        /// 炉石客户区（悬浮层贴合此矩形）
        pub client: DipRect,
        /// 所在显示器工作区；侧车未给 monitor 时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub monitor_work: Option<DipRect>,
        /// 炉石是否在前台；侧车未给时缺省（未知不隐藏，fail-open）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub foreground: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub minimized: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mode: Option<HsWindowMode>,
        /// GetDpiForWindow，96 = 100%
        #[serde(skip_serializing_if = "Option::is_none")]
        pub dpi: Option<i64>,
        /// 宿主收到该快照的时刻（epoch ms）
        pub updated_at: i64,
    }
}

contract! {
    /// 段位徽章（标准 / 狂野各一份），字段取自游戏的 `MedalInfo`：
    /// - `league`：`LeagueId`，联赛表 id（新手联赛 / 常规天梯之类），**不是段位**、没有大小序，只存不解读；
    /// - `stars`：`StarLevel`，1 = 青铜 10 … 50 = 钻石 1（每 10 级一段）；传说看 `legend`；
    /// - `legend`：传说名次（`LegendRank`，> 0 才有效）。
    pub struct RankMedal {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub league: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub stars: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub legend: Option<i64>,
        // `stars` 的量程标记。`Some(50)` = 本版起写入，`stars` 是 1–50 的 StarLevel；
        // 缺省 = 旧版本写的记录——那时落库把 `stars` 夹到 0–10，旧记录的 `stars == 10` 分不清是
        // 青铜 1 还是被夹过的更高段位，渲染层按「不可靠」处理、不编段位（读时兼容，不改盘）。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub star_scale: Option<i64>,
    }
}

contract! {
    /// 结构化段位：标准 / 狂野；展示串仍走 `HsVM.memoryReader.rank`。
    pub struct RankDetail {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub standard: Option<RankMedal>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub wild: Option<RankMedal>,
    }
}

/// 天梯五段：StarLevel 每 10 级一段；线上字面量与 locales 的 `rank.<tier>` 同名。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RankTier {
    #[serde(rename = "bronze")]
    Bronze,
    #[serde(rename = "silver")]
    Silver,
    #[serde(rename = "gold")]
    Gold,
    #[serde(rename = "platinum")]
    Platinum,
    #[serde(rename = "diamond")]
    Diamond,
}

contract! {
    /// 可读段位，由 `hm_core::rank::rank_label` 派生：传说给 `legend`，否则给 `tier` + `n`
    /// （钻石 5 = `{ tier: "diamond", n: 5 }`）；读不出段位时整项缺省。
    pub struct RankLabelVM {
        /// 传说名次（> 0）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub legend: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tier: Option<RankTier>,
        /// 段内级数：10 最低 … 1 最高
        #[serde(skip_serializing_if = "Option::is_none")]
        pub n: Option<i64>,
    }
}

contract! {
    /// 侧车 m_draftDeck 帧计数（`HsVM.memoryReader.arenaDeckFrameStats` 的值形状）。
    pub struct ArenaDeckFrameStat {
        pub frames: i64,
        pub first_ts: i64,
        pub last_ts: i64,
    }
}

contract! {
    /// 实验性只读内存侧车状态（`HsVM.memoryReader`）。
    pub struct MemReaderVM {
        pub attached: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub scene: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rank: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_rating: Option<i64>,
        /// 战棋 Duo 分（内存 `DuosRating`）；Duo 局的战绩取它而不是单人分
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_duos_rating: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_choices: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_packages: Option<Vec<Vec<String>>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_package_popup: Option<Vec<String>>,
        /// 与本帧竞技场候选同时读到的赛制，仅供宿主选择统计表。
        #[serde(skip)]
        pub arena_selection_mode: Option<ArenaMode>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub offsets_suspect: Option<bool>,
        /// 炉石窗口当前悬停卡；侧车读不到时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hover_card_id: Option<String>,
        /// Match and entity sampled with the hovered card.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub hover_context: Option<CardQueryContext>,
        /// Pointer position relative to the overlay client area, sampled on hover entry.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub hover_anchor: Option<[f64; 2]>,
        /// 内存读到的商店 cardId（有则覆盖日志商店）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_shop: Option<Vec<String>>,
        /// 结构化段位（标准/狂野）；展示串仍走 rank
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rank_detail: Option<RankDetail>,
        /// 内存读到的本局可用部落 TAG_RACE 整型，已映射为种族名
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_races: Option<Vec<String>>,
        /// 影响度量：按「有/无进行中轮次 × 快照 none/empty/nonEmpty × scene」计数
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_deck_frame_stats: Option<IndexMap<String, ArenaDeckFrameStat>>,
        /// 炉石进程在，但打不开（权限被拒：炉石 / 战网以管理员运行或安全软件拦截）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub access_denied: Option<bool>,
        /// 选秀期没读到三张候选时的诊断串（类缺失 / 无单例 / 列表尺寸）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_miss: Option<String>,
    }
}

contract! {
    /// 常驻循环健康度（`HsVM.loopHealth`）。
    pub struct LoopHealthVM {
        /// 各循环 panic 后被退避重启的累计次数
        pub restarts: i64,
        pub loops: Vec<LoopHealthEntryVM>,
    }
}

contract! {
    /// 一条常驻循环（`HsVM.loopHealth.loops[]`）。
    pub struct LoopHealthEntryVM {
        pub name: String,
        /// 最近一次成功一拍（epoch ms，按 5 s 取整）；从未跑过时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub last_tick_at: Option<i64>,
        pub restarts: i64,
    }
}

contract! {
    /// 战绩落库受控重试队列（`HsVM.pendingMatchWrites`）。
    pub struct PendingMatchWritesVM {
        pub retrying: i64,
        pub failed: i64,
        /// 待重投文件读写出了问题（读失败 / 损坏已留底 / 写不进去）。i18n: status.pendingMatchesSpillError
        #[serde(skip_serializing_if = "Option::is_none")]
        pub spill_error: Option<HostErrorVM>,
    }
}

contract! {
    /// 本次运行里没能保存的对局（`HsVM.lostMatches`）：落库线程投递 panic 时那份 drain 里带的已完成对局、
    /// 落库重试队列判永久失败（`invalid`）放弃的对局。只增不减，进程重启归零。
    pub struct LostMatchesVM {
        /// 累计局数（本次运行）
        pub count: i64,
        /// 最近一次判定的时刻（epoch ms）
        pub last_at: i64,
    }
}

contract! {
    /// 本赛季本地竞技场摘要（`HsVM.arenaSeason`）：只按赛制分列，两列都缺省 = 本季还没有轮次。
    pub struct ArenaSeasonVM {
        pub start_ts: i64,
        /// 普通竞技场分列（5 胜 2 负）；本季没有该赛制的轮次时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub normal: Option<ArenaSeasonModeVM>,
        /// 地下竞技场分列（12 胜 3 负）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub underground: Option<ArenaSeasonModeVM>,
    }
}

contract! {
    /// 赛季摘要里某一种赛制的分列（`ArenaSeasonVM.normal` / `.underground`）。
    pub struct ArenaSeasonModeVM {
        pub games: i64,
        pub wins: i64,
        pub losses: i64,
        /// 场均胜场（只按已结束的轮次）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub avg_wins: Option<f64>,
        /// 高胜套数：普通 = 满 5 胜，地下 = 10 胜以上
        pub high_wins: i64,
    }
}

/// `HsVM.catchup.phase`：冷启动日志追赶阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CatchupPhase {
    /// 定位对局锚点
    #[default]
    #[serde(rename = "scan")]
    Scan,
    /// 分块回放
    #[serde(rename = "replay")]
    Replay,
}

contract! {
    /// 冷启动日志追赶进度（`HsVM.catchup`）。
    pub struct CatchupVM {
        pub phase: CatchupPhase,
        pub bytes_done: i64,
        pub bytes_total: i64,
    }
}

contract! {
    /// 炉石 / 应用运行状态面板。
    pub struct HsVM {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub app_version: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hs_path: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub logs_dir: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub scene: Option<String>,
        pub process_running: bool,
        /// 进程探测失败（权限/WMI 等）；成功探测后清掉
        #[serde(skip_serializing_if = "Option::is_none")]
        pub process_detection_error: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub log_config_changed: Option<bool>,
        /// log.config 写不进去的原因；正常时缺省。i18n: logConfig.error
        #[serde(skip_serializing_if = "Option::is_none")]
        pub log_config_error: Option<HostErrorVM>,
        /// 炉石在跑过了宽限期、最新会话目录里却没有对局日志；正常时缺省。
        /// i18n: logConfig.silent
        #[serde(skip_serializing_if = "Option::is_none")]
        pub logs_silent: Option<bool>,
        /// 设置里的自定义安装目录没被采用的原因码：`shape` / `missing` / `notHs`。
        /// i18n: settings.hsPath.reject.*
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hs_path_rejected: Option<String>,
        /// 日志摄入故障；正常时缺省。i18n: status.logIngestError
        #[serde(skip_serializing_if = "Option::is_none")]
        pub log_ingest_error: Option<String>,
        /// 常驻循环健康度。i18n: status.loopRestarts
        #[serde(skip_serializing_if = "Option::is_none")]
        pub loop_health: Option<LoopHealthVM>,
        /// 检测到的新版本号（如 v1.2.3）；无更新时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub update_available: Option<String>,
        /// 最近一次更新检查失败（类别 + 原文，原文只进悬停）；成功后清掉，不弹窗打扰用户
        #[serde(skip_serializing_if = "Option::is_none")]
        pub update_check_error: Option<HostErrorVM>,
        /// 更新源（UPDATE_REPO）是否已配置；false 时更新检查为禁用态
        pub update_source_configured: bool,
        /// 开机自启设置写入失败（类别 + 原文）。i18n: status.autoLaunchFailed
        #[serde(skip_serializing_if = "Option::is_none")]
        pub auto_launch_error: Option<HostErrorVM>,
        /// 战绩落库受控重试队列。i18n: status.pendingMatches
        #[serde(skip_serializing_if = "Option::is_none")]
        pub pending_match_writes: Option<PendingMatchWritesVM>,
        /// 本次运行没能保存的对局；一局没丢时缺省。i18n: status.lostMatches / lostMatch.toast
        #[serde(skip_serializing_if = "Option::is_none")]
        pub lost_matches: Option<LostMatchesVM>,
        /// 战绩 / 卡组库 / 品质档案的存档问题。i18n: status.storeIssue.*
        #[serde(skip_serializing_if = "Option::is_none")]
        pub store_issues: Option<Vec<StoreIssue>>,
        /// 本次启动「从备份恢复」的换入结论。i18n: status.restoreNotice.*
        #[serde(skip_serializing_if = "Option::is_none")]
        pub restore_notice: Option<RestoreNoticeVM>,
        /// OBS WebSocket 是否已连接（Identified）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub obs_connected: Option<bool>,
        /// OBS 端存在非本端启动的录像
        #[serde(skip_serializing_if = "Option::is_none")]
        pub obs_foreign_recording: Option<bool>,
        /// OBS 认证失败（缺密码/错密码）。i18n: status.obsAuthFailed
        #[serde(skip_serializing_if = "Option::is_none")]
        pub obs_auth_error: Option<String>,
        /// OBS 密码在设置加载时判定不可用的具体原因；密码本身缺失（从没填过）时
        /// 缺省，只在「盘上曾经有过、现在读不出来」时才下发。i18n: status.obsSecretIssue.*
        #[serde(skip_serializing_if = "Option::is_none")]
        pub obs_secret_issue: Option<SecretIssueKind>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub extra_deck_window_ready: Option<bool>,
        /// Twitch IRC 机器人是否已连接
        #[serde(skip_serializing_if = "Option::is_none")]
        pub twitch_connected: Option<bool>,
        /// Twitch 登录失败原文。i18n: status.twitchAuthFailed
        #[serde(skip_serializing_if = "Option::is_none")]
        pub twitch_auth_error: Option<String>,
        /// 同 [`HsVM::obs_secret_issue`]，但对应 Twitch OAuth 令牌。
        /// i18n: status.twitchSecretIssue.*
        #[serde(skip_serializing_if = "Option::is_none")]
        pub twitch_secret_issue: Option<SecretIssueKind>,
        /// OBS 地址为非本机且未 opt-in 远程连接而被拒连。i18n: status.obsRemoteBlocked
        #[serde(skip_serializing_if = "Option::is_none")]
        pub obs_remote_blocked: Option<bool>,
        /// OBS 浏览器源 HTTP 服务是否已就绪：缺省=功能关闭 / false=启动中或启动失败（看
        /// [`HsVM::http_overlay_error`]）/ true=已监听
        #[serde(skip_serializing_if = "Option::is_none")]
        pub http_overlay_ready: Option<bool>,
        /// OBS 浏览器源 HTTP 服务启动失败的原因；功能关闭、启动中、已监听时缺省。
        /// i18n: status.httpOverlay.reason.*
        #[serde(skip_serializing_if = "Option::is_none")]
        pub http_overlay_error: Option<HttpOverlayErrorVM>,
        /// 旧的浏览器源地址已失效：启动时删掉的旧版明文 token 文件里有 token，或密钥库 `httpOverlayToken`
        /// 条目读不出 / 不合法、只能新生成 token 时置；用户主动换 token 之前一直带着。
        /// i18n: status.httpOverlay.tokenReset
        #[serde(skip_serializing_if = "Option::is_none")]
        pub http_overlay_token_reset: Option<bool>,
        /// Firestone 数据源自报更新时间（epoch ms）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cloud_stats_updated_at: Option<i64>,
        /// 本地最近一次成功抓取时间
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cloud_stats_fetched_at: Option<i64>,
        /// 全部端点 stale 回落时，所用那份过期缓存的落盘时间
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cloud_stats_stale_at: Option<i64>,
        /// 实验性只读内存侧车状态；未启用时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mem_reader: Option<MemReaderVM>,
        /// 侧车上报的炉石窗口，矩形已转成 DIP
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hs_window: Option<HsWindowVM>,
        /// 本地竞技场**全量**轮次数（不限赛季窗口）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_runs_total: Option<i64>,
        /// 本赛季本地竞技场摘要
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_season: Option<ArenaSeasonVM>,
        /// 竞技场当前三选一评分；无可靠候选时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_offer: Option<ArenaOfferVM>,
        /// Arena.log SetDraftMode；未读到时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_draft_mode: Option<String>,
        /// 卡牌库赛季哨兵。i18n: builder.standardSetsStale
        #[serde(skip_serializing_if = "Option::is_none")]
        pub card_sets_degraded: Option<bool>,
        /// 冷启动日志追赶进度。空闲时缺省。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub catchup: Option<CatchupVM>,
        /// 地下竞技场输后重抽的整副排序与「可考虑替换」标记；不在重抽中时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub arena_redraft: Option<ArenaRedraftVM>,
        /// 数据源网络状况：离线快照模式、国服官网卡库兜底不可用时下发，
        /// 一切正常时缺省。i18n: status.net.*
        #[serde(skip_serializing_if = "Option::is_none")]
        pub net_health: Option<NetHealthVM>,
        /// 日志摄入故障的结构化形态：渲染层按 i18n 拼句；`logIngestError` 仍是同一组
        /// 问题的英文诊断串（只进悬停提示）。正常时缺省。i18n: status.ingest.*
        #[serde(skip_serializing_if = "Option::is_none")]
        pub log_ingest_issues: Option<Vec<IngestIssue>>,
        /// 注册失败的全部全局热键：设置页把错误挂到各自那一行，状态页列出全部失败的加速键。
        /// 全部成功时缺省。i18n: status.hotkeyRegisterFailed
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hotkey_register_failures: Option<Vec<HotkeyRegisterFailure>>,
    }
}

/// `IngestIssue.kind`：`catchup-skipped` 冷启动追赶读文件连续失败、已跳过追赶只做增量；
/// `read-failing` 增量读连续失败；`parse-errors` 本局 Power.log 解析异常超阈值；`power-silent`
/// 对局中 Power.log 有行无事件（日志格式可能变了）；`arena-dropped` 竞技场事件积压触顶、整份丢弃最旧的；
/// `lines-skipped` 同一行连续让解析器 panic、已判为损坏日志跳过（`n` = 行数）；
/// `truncated-mid-game` Power.log 在对局进行中被截断、这一局无法记录（`n` = 本会话这样丢掉的局数，
/// 下一局开局或换会话时撤下）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum IngestIssueKind {
    #[default]
    #[serde(rename = "catchup-skipped")]
    CatchupSkipped,
    #[serde(rename = "read-failing")]
    ReadFailing,
    #[serde(rename = "parse-errors")]
    ParseErrors,
    #[serde(rename = "power-silent")]
    PowerSilent,
    #[serde(rename = "arena-dropped")]
    ArenaDropped,
    #[serde(rename = "lines-skipped")]
    LinesSkipped,
    #[serde(rename = "truncated-mid-game")]
    TruncatedMidGame,
}

contract! {
    /// 一条日志摄入故障（`HsVM.logIngestIssues`）。宿主不再下发拼好的中英混排句子。
    pub struct IngestIssue {
        pub kind: IngestIssueKind,
        /// 次数 / 条数 / 行数：读失败次数、解析异常条数、无事件的行数、丢弃的事件数
        pub n: i64,
        /// 涉及的日志文件（`Power.log` / `LoadingScreen.log` / …）
        pub file: String,
        /// 原始诊断（`os error 32`、解析异常的原行片段），只进悬停提示
        #[serde(skip_serializing_if = "Option::is_none")]
        pub detail: Option<String>,
    }
}

/// `HotkeyRegisterFailure.reason`。缺省（`None`）= 系统拒绝注册（多为被其它程序占用，
/// 或加速键解析不了）；`duplicate` = 本应用另一项热键已用了同一组合——宿主注册前按组合去重，
/// 后出现的那一项不再去注册（此前它照样去注册、撞上自家的注册后报「可能被其它程序占用」）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum HotkeyFailureReason {
    #[default]
    #[serde(rename = "duplicate")]
    Duplicate,
}

contract! {
    /// 一个注册失败的全局热键（`HsVM.hotkeyRegisterFailures`）。
    pub struct HotkeyRegisterFailure {
        /// 设置键（`hotkeyToggleOverlay` / `hotkeyToggleLock` / …）：设置页据此把错误挂到那一行
        pub key: String,
        /// 加速键串（如 `Alt+H`）
        pub accel: String,
        /// 失败原因：缺省 = 系统拒绝注册（多为被其它程序占用）；`duplicate` = 与本应用
        /// 另一项热键同一组合（见 `conflictsWith`）。i18n: status.hotkeyDuplicate / settings.hotkeyDuplicate
        #[serde(skip_serializing_if = "Option::is_none")]
        pub reason: Option<HotkeyFailureReason>,
        /// `reason = duplicate` 时先用了这个组合的那一项设置键（设置页据此点名那一行）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub conflicts_with: Option<String>,
    }
}

/// `HttpOverlayErrorVM.kind`：浏览器源监听失败的分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HttpOverlayErrorKind {
    /// 端口已被占用（`AddrInUse` / WSAEADDRINUSE）
    PortInUse,
    /// 其余失败（权限、地址不可用等），看 `detail`
    #[default]
    Other,
}

contract! {
    /// OBS 浏览器源 HTTP 服务启动失败的原因（`HsVM.httpOverlayError`）。状态页按 `kind` 取本地化的句子，
    /// 不复述宿主语言的整句。
    pub struct HttpOverlayErrorVM {
        pub kind: HttpOverlayErrorKind,
        /// 没监听上的端口；`portInUse` 时给
        #[serde(skip_serializing_if = "Option::is_none")]
        pub port: Option<u16>,
        /// 系统给的错误原文（`other` 的句子里复述；`portInUse` 只进悬停提示）
        pub detail: String,
    }
}

// 宿主的集成状态快照按值比较（`derive(Eq)`），三个字段都满足全等。
impl Eq for HttpOverlayErrorVM {}

contract! {
    /// 数据源网络状况（`HsVM.netHealth`）。
    pub struct NetHealthVM {
        /// 离线快照模式：近期请求接连超时 / 连不上，已缩短超时、取消重试，
        /// 卡名卡图以随包快照与本地缓存为主。i18n: status.net.slow
        pub slow: bool,
        /// 进入离线快照模式的时刻（epoch ms）；不在该模式时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub slow_since: Option<i64>,
        /// 国服官网卡库兜底已开启、但最近一次请求失败时的原因（类别 + 原文）；可用 / 未开启时缺省。
        /// i18n: status.net.cnFallbackUnavailable
        #[serde(skip_serializing_if = "Option::is_none")]
        pub cn_fallback_error: Option<HostErrorVM>,
    }
}

/// `CardsDbVM.status`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CardsDbStatus {
    #[default]
    #[serde(rename = "idle")]
    Idle,
    #[serde(rename = "downloading")]
    Downloading,
    #[serde(rename = "ready")]
    Ready,
    #[serde(rename = "error")]
    Error,
}

/// `CardsDbVM.source`：当前卡名数据从哪来。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CardsDbSource {
    /// 还在用随包快照、后台仍在拉最新卡库
    #[serde(rename = "bundled")]
    Bundled,
    #[serde(rename = "cache")]
    Cache,
    #[serde(rename = "network")]
    Network,
}

contract! {
    /// 最近一次衍生关系刷新失败（`CardsDbVM.relatedError`）。
    pub struct CardsDbRelatedError {
        pub message: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub page: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub attempts: Option<i64>,
    }
}

contract! {
    /// 本机 Firestone 解包 related 快照（`CardsDbVM.firestone`）。
    pub struct CardsDbFirestone {
        pub version: String,
        pub related: i64,
    }
}

contract! {
    /// 卡牌库状态。
    pub struct CardsDbVM {
        /// 当前已发布卡库快照的修订号，同数量 / 同 build 的内容更新也会变化。
        #[serde(default)]
        pub revision: u64,
        pub status: CardsDbStatus,
        /// 已发布卡牌内容的语言；尚无卡牌时表示本次加载请求的语言。
        pub locale: String,
        pub count: i64,
        /// 卡库正文下载进度；仅 `downloading` 阶段提供。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub downloaded_bytes: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub total_bytes: Option<i64>,
        /// 最近一次卡表下载失败的原因（成功装上新表时清掉）。i18n: cards.error
        #[serde(skip_serializing_if = "Option::is_none")]
        pub error: Option<HostErrorVM>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub related_error: Option<CardsDbRelatedError>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub firestone: Option<CardsDbFirestone>,
        /// 当前卡名数据的来源
        #[serde(skip_serializing_if = "Option::is_none")]
        pub source: Option<CardsDbSource>,
        /// 当前数据对应的 HearthstoneJSON build 号（过期判定依据）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub build: Option<i64>,
        /// 游戏客户端 build（Power.log `BuildNumber`）高于卡库 build 时给出：
        /// 补丁日卡库落后，新卡会显示成编号；后台已在刷新，界面据此提示
        #[serde(skip_serializing_if = "Option::is_none")]
        pub game_build: Option<i64>,
        /// 最近一次探测到的 HearthstoneJSON 线上 build；探测失败（离线）时缺省。
        /// 卡库落后于游戏而它不比 `build` 新 = 数据源还没发布这个客户端 build（等待数据源，不是在下载）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub latest_build: Option<i64>,
        /// 卡库落后于游戏时下一次自动追版本的时刻（epoch ms，同一游戏 build 前 12 h 每 30 min、之后每 3 h）；不落后 / 还没试过时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub catchup_next_at: Option<i64>,
    }
}
