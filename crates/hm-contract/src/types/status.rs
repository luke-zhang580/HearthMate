//! 主窗壳与状态页：健康汇总（分组、行种类、胶囊）、状态视图模型、状态页的行 / 动作 / 结论条 / 会话 / 提示，以及首启引导。

use super::*;

/* ═════════════════════════ 主窗壳 / 状态页健康汇总 ═════════════════════════ */

/// 状态页分组（`#tab-status .st-group[data-group]`，页面顺序即枚举顺序）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StatusGroup {
    /// 游戏（安装目录 / 日志目录 / 进程 / 场景 / 日志配置 / 悬浮层开关）
    #[default]
    #[serde(rename = "game")]
    Game,
    /// 数据（卡库 / 更新 / 存档 / 落库队列 / 常驻循环 / 网络 / 追赶 / 摄入 / 本地玩家 / 恢复 / 原型库）
    #[serde(rename = "data")]
    Data,
    /// 集成（OBS / Twitch / 浏览器源 / 云统计 / 内存侧车 / 跟窗）
    #[serde(rename = "integrations")]
    Integrations,
    /// 系统（热键 / 开机自启）
    #[serde(rename = "system")]
    System,
}

/// 计入健康汇总的状态行档位（六态里只有这三态计入；`ok` / `info` / `sample` 行不下发）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StatusRowKind {
    #[default]
    #[serde(rename = "err")]
    Err,
    #[serde(rename = "warn")]
    Warn,
    /// 与 warn 同档计入「待处理」
    #[serde(rename = "unknown")]
    Unknown,
}

/// 健康汇总档位（同 `app.ts` 的 `healthKind`：有 err 即 err，有 warn / unknown 即 warn，否则 ok）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StatusHealthKind {
    #[default]
    #[serde(rename = "ok")]
    Ok,
    #[serde(rename = "warn")]
    Warn,
    #[serde(rename = "err")]
    Err,
}

contract! {
    /// 一条计入健康汇总的状态行（`StatusHealthVM.rows` 的元素）。
    pub struct StatusHealthRowVM {
        /// 行 id：状态页该行 `.v` 的元素 id（如 `st-hspath`）
        pub id: String,
        pub group: StatusGroup,
        pub kind: StatusRowKind,
    }
}

contract! {
    /// 状态页一组的计数（组标题 `.normal` 的文案输入，`app.ts` 的 `groupAttentionText`）。
    pub struct StatusGroupHealthVM {
        pub group: StatusGroup,
        /// 本组 err 行数
        pub err: i64,
        /// 本组 warn + unknown 行数
        pub pending: i64,
    }
}

contract! {
    /// 侧栏健康胶囊的文案：`plural` 为真时按 `n`
    /// 取复数变体（`fmtPlural(key, n)`），否则 `n` 有值时 `fmt(key, { n })`、缺省时 `t(key)`。
    pub struct StatusPillVM {
        /// 文案键：`status.health.ok` / `status.health.pending` / `status.health.errors` / `status.health.err`
        pub key: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub n: Option<i64>,
        pub plural: bool,
    }
}

contract! {
    /// 状态页健康汇总（`StatusVM.health`），由 `hm-domain::status` 按行级状态计算、宿主装配下发。
    pub struct StatusHealthVM {
        pub kind: StatusHealthKind,
        pub err: i64,
        pub warn: i64,
        pub unknown: i64,
        /// 计入的行（err / warn / unknown），页面顺序
        pub rows: Vec<StatusHealthRowVM>,
        /// 四组各自的计数（页面顺序，恒四项）
        pub groups: Vec<StatusGroupHealthVM>,
        /// 结论条 / 侧栏胶囊复述的 err 行 id：安装目录 → 跟窗 → 日志配置 → 存档，其余按页面顺序
        #[serde(skip_serializing_if = "Option::is_none")]
        pub first_err: Option<String>,
        /// 第一条 warn 行 id
        #[serde(skip_serializing_if = "Option::is_none")]
        pub first_warn: Option<String>,
        /// 第一条 unknown 行 id
        #[serde(skip_serializing_if = "Option::is_none")]
        pub first_unknown: Option<String>,
        /// 侧栏健康胶囊文案（首启旅程未完成时胶囊让位给就绪进度，由渲染层按 `settings.onboardingDone` 显隐）
        pub pill: StatusPillVM,
    }
}

contract! {
    /// 主窗壳的宿主 VM（`AppState.status`）。
    pub struct StatusVM {
        pub health: StatusHealthVM,
        /// 「这个人玩竞技场」的现成信号（`app.ts` 的 `hasArenaContext`，普通模式下竞技场页签的显隐依据）：
        /// 全量轮次数 / 本赛季轮次数 / 三选一评分 / SetDraftMode / 侧车候选 / 当前是竞技场局 /
        /// 活动集战绩里有竞技场局，任一即真。「一经出现本次会话不再隐藏」的粘滞由渲染层保留
        pub arena_context: bool,
        /// 状态页整页：每行说哪句 / 什么色档 / 显不显 / 给什么动作、结论条、会话条，全由宿主判定
        pub page: StatusPageVM,
        /// 首启引导卡：五步的完成判定与文案
        pub onboarding: OnboardingVM,
    }
}

/* ═════════════════════════ 状态页 / 首启引导 ═════════════════════════ */
//
// 状态页「每行说哪一句 / 什么色档 / 显不显 / 给什么修复动作」与首启
// 五步的完成判定由 `hm_domain::status_page` / `hm_domain::onboarding` 提供，
// 文案一律给键 + 变量（[`UiText`]），渲染层只取词插值、不在前端拼句。

/// 状态行 / 引导步骤 / 结论条修复动作的种类。渲染层按它绑定点击行为。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StatusActionKind {
    /// 去设置页某一行：`deepLink('settings', anchor)`
    #[default]
    DeepLink,
    /// 「重新选择」安装目录：`pick-hs-install-dir`
    RepickHsPath,
    /// 当场重探 log.config 并刷新状态页（`recheckStatus`）
    Recheck,
    /// 「复制配置」：`recheck-log-config` 取配置全文进剪贴板（`copyLogConfig`）
    CopyLogConfig,
    /// 「重新启用」悬浮层：写 `{ overlayEnabled: true }`
    EnableOverlay,
    /// 「解锁」穿透：写 `{ clickThroughLocked: false }`
    UnlockOverlay,
    /// 刷新卡牌数据：`refresh-cards`（`runRefreshCards`）
    RefreshCards,
    /// 「了解原因」：弹一条 `unknown` toast，文案 `messageKey`
    Explain,
    /// 导出诊断包：`export-diagnostics`（`runExportDiagnostics`）
    ExportDiagnostics,
    /// 打开备份目录：`open-backups-dir`
    OpenBackups,
    /// 打开数据目录：`open-app-dir('data')`
    OpenDataDir,
    /// 打开「关于」（`runOpenAbout`）
    OpenAbout,
    /// 打开战绩页的原型库刷新入口。
    OpenArchetypes,
    /// 侧车「重试」：关掉再打开 `memoryReaderEnabled`（`retryMemoryReader`）
    RetryMemoryReader,
    /// 首启第 4 步：切换预览（`runTogglePreview`，总开关关着时一次写 `overlayEnabled` + `overlayPreview`）
    TogglePreview,
}

contract! {
    /// 一个修复动作：按钮文案键 + 种类 + 深链锚点。
    pub struct StatusActionVM {
        pub kind: StatusActionKind,
        /// 按钮文案键（`act.retry` / `act.goSettings` / …）
        pub label_key: String,
        /// `deepLink` 去往的设置行 id（`set-hspath` / `set-proxy-mode` / …）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub anchor: Option<String>,
        /// `explain` 弹出的文案键
        #[serde(skip_serializing_if = "Option::is_none")]
        pub message_key: Option<String>,
    }
}

contract! {
    /// 状态页的一行（`#tab-status .st-group .kv`）。只下发**露出**的行：不在列表里的行渲染层整行收起（`.hidden`）。
    pub struct StatusPageRowVM {
        /// 行 id：该行 `.v` 的元素 id（`st-hspath` / `st-cards` / …）
        pub id: String,
        pub group: StatusGroup,
        pub tone: StatusTone,
        /// `.v` 的文案（单行省略，悬停看全文）
        pub text: UiText,
        /// 悬停在全文之后补的原文 / 诊断：渲染后若 `.v` 文案已含这段则不补
        #[serde(skip_serializing_if = "Option::is_none")]
        pub tip_raw: Option<UiText>,
        /// `.kv-act` 里的修复动作（页面顺序）
        pub actions: Vec<StatusActionVM>,
    }
}

contract! {
    /// 状态页一组的组标题计数文案（`h2 .normal`）。
    pub struct StatusPageGroupVM {
        pub group: StatusGroup,
        pub text: UiText,
    }
}

contract! {
    /// 健康总览结论条（`.status-hero`）。
    pub struct StatusHeroVM {
        /// 结论条档位（同侧栏胶囊）
        pub tone: StatusHealthKind,
        /// `#status-hero-lead` 的文案（单行省略，悬停看全文）
        pub lead: UiText,
        /// err 态复述行的修复动作（行上的动作 + 登记了设置行时补的「去设置」）；排在常驻四颗之前，首颗为主按钮。
        /// 「≤3 颗平铺、溢出不止一颗才进『更多』」的排版仍在渲染层
        pub fixes: Vec<StatusActionVM>,
    }
}

contract! {
    /// 结论条常驻「预览」按钮的状态（`#btn-preview`）。
    pub struct StatusPreviewVM {
        /// 按钮文案键：`btn.overlayPreview.enable`（总开关关着）/ `.on` / `.off`
        pub label_key: String,
        /// 预览开着（`aria-pressed`，图标 `i-eye-off`，次要样式）
        pub on: bool,
    }
}

contract! {
    /// 会话条右侧的一格 mini 指标（`[data-metric]`）。
    pub struct StatusSessionMetricVM {
        /// `data-metric`：`bgAvg` / `bgTop4` / `bgTop1`
        pub metric: String,
        /// 标签文案键（Duo 桶换成 `session.metric.duo*`）
        pub label_key: String,
        /// 数值（`3.7` / `67%`）；缺省写「—」并加 `.empty`
        #[serde(skip_serializing_if = "Option::is_none")]
        pub value: Option<String>,
    }
}

contract! {
    /// 今日会话指标条（`#status-session-strip`）。
    pub struct StatusSessionVM {
        /// 首格 W-L 大数（`#st-session`）；缺省 = 空态「—」（未开会话 / 只打了战棋）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub value: Option<UiText>,
        /// 副行（`#st-session-sub`）
        pub sub: UiText,
        /// 三格看哪个战棋桶；缺省 = 今天没打战棋，三格整组收起
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bucket: Option<SessionBgBucket>,
        /// 三格（有桶时恒三项、页面顺序；没有桶时空）
        pub metrics: Vec<StatusSessionMetricVM>,
    }
}

contract! {
    /// 一条要弹的 toast（「从备份恢复」的换入结论）。按 `id` 去重的会话记忆留在渲染层。
    pub struct StatusToastVM {
        /// 去重键
        pub id: i64,
        pub tone: StatusTone,
        pub text: UiText,
        /// 常驻到用户关掉
        pub sticky: bool,
    }
}

contract! {
    /// 状态页整页（`StatusVM.page`）。
    pub struct StatusPageVM {
        /// 露出的行，页面顺序（`index.html` 里 `.st-group` 的 DOM 顺序）
        pub rows: Vec<StatusPageRowVM>,
        /// 四组的组标题文案（页面顺序，恒四项）
        pub groups: Vec<StatusPageGroupVM>,
        pub hero: StatusHeroVM,
        pub session: StatusSessionVM,
        pub preview: StatusPreviewVM,
        /// 页脚「独占全屏下悬浮层无法显示」（`#status-tip`）露出：窗口模式未知或确为独占全屏
        pub footer_tip: bool,
        /// 本次启动「从备份恢复」的结论 toast
        #[serde(skip_serializing_if = "Option::is_none")]
        pub restore_toast: Option<StatusToastVM>,
    }
}

contract! {
    /// 首启引导的一步（`#onboard-card .step`）。
    pub struct OnboardStepVM {
        pub done: bool,
        pub err: bool,
        /// 进行中（序号位换成 loading 图标）
        pub loading: bool,
        /// `.state` 的文案
        pub text: UiText,
        /// `.act` 里的按钮（第 5 步的分段控件是静态的，恒缺省）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub action: Option<StatusActionVM>,
    }
}

contract! {
    /// 首启引导卡里的一个就地开关（`OnboardingVM.toggles`：内存读取 / 云统计）。渲染层画成
    /// `span.switch > input#<id>`，勾选读 `on`；切换时经 `set-setting` 写 [`OnboardToggleVM::patch`]
    ///（与设置页同一写入路径）。只照实显示设置当前值，不改任何默认值。
    pub struct OnboardToggleVM {
        /// 设置键（`memoryReaderEnabled` / `cloudStatsEnabled`）
        pub key: String,
        /// 开关 `input` 的 id；标签 id 为 `<id>-lbl`、说明 id 为 `<id>-hint`
        pub id: String,
        /// 标签文案键（开关叫什么、用来做什么）
        pub label_key: String,
        /// 说明文案键（读取 / 下载什么、关掉少什么）
        pub hint_key: String,
        /// 设置当前值
        pub on: bool,
    }
}

impl OnboardToggleVM {
    /// 把开关切到 `on` 要写的设置补丁 `{ <key>: on }`。
    #[must_use]
    pub fn patch(&self, on: bool) -> serde_json::Value {
        let mut patch = serde_json::Map::new();
        patch.insert(self.key.clone(), serde_json::Value::Bool(on));
        serde_json::Value::Object(patch)
    }
}

contract! {
    /// 首启引导卡（`StatusVM.onboarding`）。
    pub struct OnboardingVM {
        /// 引导未完成（`!settings.onboardingDone`）：卡片展开、侧栏胶囊让位给就绪进度
        pub active: bool,
        /// 五步（页面顺序，恒五项）
        pub steps: Vec<OnboardStepVM>,
        /// 已完成步数（侧栏 `status.readiness` 的 `{n}`、进度条 n / 5）
        pub ready: i64,
        /// 五步全绿（渲染层 400 ms 后折叠并写 `onboardingDone`）
        pub all_done: bool,
        /// 第 5 步分段的选中值；还没选过档时缺省（两项都不选中）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub ui_mode_pick: Option<UiMode>,
        /// 第 4 步因「正在对局」而算完成、但还没落盘：渲染层应写 `{ onboardingStep: previewStepValue }`
        ///（「开过又关掉预览」的会话记忆仍在渲染层，满足时同样写这个值）
        pub preview_mark_due: bool,
        /// 第 4 步落盘时要写的 `onboardingStep`（保留已选档那一位，位编码由宿主计算）
        pub preview_step_value: i64,
        /// 卡片底部的就地开关（恒两项、页面顺序：内存读取、云统计）。跳过引导不另弹窗，状态页照旧
        pub toggles: Vec<OnboardToggleVM>,
    }
}
