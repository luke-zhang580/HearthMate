//! 状态页整页的宿主 VM（`StatusVM.page`，WASM 重写批 2；台账 `ir2/raw/C.md` §1.1 M-01）。
//!
//! # 从 `app.ts` 下沉了什么
//!
//! TS 主窗的状态页（`app.ts` 的 `renderStatus` 与它调用的 `ui/statusRows.ts` / `ui/cardsStatus.ts` /
//! `ui/hostIssues.ts` / `ui/sessionStrip.ts` / `ui/rankText.ts` / `ui/errText.ts`）每一行「说哪一句、什么色档、
//! 显不显、给什么修复动作、悬停补什么原文」都是渲染层现算。批 2 起由这里逐行判定：每个 `*_line` 函数的文档
//! 写明 TS 出处（文件与函数名），文案一律是 [`UiText`]（键 + 变量），渲染层只取词插值。
//!
//! 结论条（`renderStatusHero` / `layoutHeroActions` / `heroErrText` / `heroPendingText`）、组标题计数文案
//! （`groupAttentionText`）、会话条（`renderSessionStrip`）、预览按钮态、页脚提示与「从备份恢复」toast 也在这里。
//!
//! # 与健康汇总同一份判定
//!
//! 侧栏胶囊 / 结论条的计数（`StatusVM.health`，WASM 批 1）由本模块的 `row_slots` 派生：行的档位与显隐只在这里
//! 写一次（此前批 1 在 `status.rs` 里另抄了一份只定档位的判定），[`crate::status::status_vm`] 用同一份行位（真实
//! 设置）既出整页又算汇总。[`StatusFlags`] 承载的悬浮层、内存读取等开关会影响相关行的显隐与档位。
//! [`StatusPageSettings`] 影响文案与动作，以及 `st-mem-arena` 一行的显隐（专家模式才露出，
//! `mem_arena_line`）；该行恒 info、不计入汇总。
//!
//! # 留在渲染层的
//!
//! - 本地化格式化：时间（`toLocaleString`）、时钟、字节数（[`UiTextFormat`]）；
//! - 浏览器源地址：`get-http-overlay-url` 拉取（地址带 token，不进广播帧）——`#st-http-overlay` 就绪时宿主给
//!   `info` + 空文案，渲染层拉到地址前收起这一行，拉到后改写成 `ok` + `maskedHttpOverlayUrl(url)`（不计入汇总）；
//! - 结论条按钮的排版（≤3 颗平铺、溢出不止一颗才进「更多」）、toast 按 `id` 去重的会话记忆。

use std::sync::LazyLock;

use hm_contract::jsfmt::js_to_fixed;
use hm_contract::jsfmt::js_trim;
use hm_contract::types::{
    CardsDbRelatedError, CardsDbStatus, CardsDbVM, CatchupPhase, ErrKind, GameVM, HostErrorVM,
    HotkeyFailureReason, HotkeyRegisterFailure, HsVM, HsWindowMode, HttpOverlayErrorKind,
    HttpOverlayErrorVM, IngestIssue, IngestIssueKind, MemReaderVM, RankDetail, RankMedal, RankTier,
    RestoreNoticeKind, SecretIssueKind, SessionBgBucket, SessionRecapVM, StatusActionKind,
    StatusActionVM, StatusGroup, StatusHealthVM, StatusHeroVM, StatusPageGroupVM, StatusPageRowVM,
    StatusPageVM, StatusPreviewVM, StatusRowKind, StatusSessionMetricVM, StatusSessionVM,
    StatusToastVM, StatusTone, StoreIssue, StoreIssueKind, StoreKind, UiMode, UiText, UiTextFormat,
};
use hm_core::err_kind::of_os_code;
use regex::Regex;

use crate::status_input::{flag_on, text_on, SettingsView, StatusFlags, StatusInput};

/* ───────────────────────────── 输入 ───────────────────────────── */

/// 状态页 / 首启引导要读、[`StatusFlags`] 里没有的设置。影响文案与动作；显隐上只有 `st-mem-arena` 看 `ui_mode`
/// （专家模式才露出，恒 info、不计入汇总），其余行的档位与显隐都不看它。帧装配的壳层段在 `Ctx` 锁内抄一份（微秒级）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatusPageSettings {
    /// 设置里手填的安装目录（`state.settings.hsPath`：被拒时状态行 / 首启第 1 步复述这条路径）
    pub hs_path: String,
    pub overlay_preview: bool,
    pub onboarding_done: bool,
    /// `onboardingStep`（0–5，位编码见 [`crate::onboarding::onboard_flags`]）
    pub onboarding_step: i64,
    pub ui_mode: UiMode,
    pub show_session: bool,
}

impl StatusPageSettings {
    /// 从设置里取（`uiMode` 只认 `expert`，其余一律按普通——同 TS `uiMode !== 'expert'`）。
    #[must_use]
    pub fn from_settings<S: SettingsView + ?Sized>(settings: &S) -> Self {
        let step = settings
            .get("onboardingStep")
            .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
            .unwrap_or(0);
        StatusPageSettings {
            hs_path: settings.text("hsPath").to_string(),
            overlay_preview: settings.flag("overlayPreview"),
            onboarding_done: settings.flag("onboardingDone"),
            onboarding_step: step,
            ui_mode: if settings.text("uiMode") == "expert" {
                UiMode::Expert
            } else {
                UiMode::Normal
            },
            show_session: settings.flag("showSession"),
        }
    }
}

/// 整页的其余输入（[`StatusInput`] 之外）。
#[derive(Debug, Clone, Copy)]
pub struct StatusPageExtras<'a> {
    pub settings: &'a StatusPageSettings,
    /// `state.session`（关掉「今日会话」时宿主本就给 `None`）
    pub session: Option<&'a SessionRecapVM>,
}

/* ───────────────────────────── 行 ───────────────────────────── */

/// 一行露出时的内容。
#[derive(Debug, Clone)]
pub(crate) struct Line {
    pub(crate) tone: StatusTone,
    pub(crate) text: UiText,
    pub(crate) tip: Option<UiText>,
    pub(crate) actions: Vec<StatusActionVM>,
}

impl Line {
    fn new(tone: StatusTone, text: UiText) -> Self {
        Line {
            tone,
            text,
            tip: None,
            actions: Vec::new(),
        }
    }

    fn act(mut self, action: StatusActionVM) -> Self {
        self.actions.push(action);
        self
    }

    fn tip(mut self, tip: Option<UiText>) -> Self {
        self.tip = tip;
        self
    }
}

/// 状态页的一行（露出或收起），页面顺序。
#[derive(Debug, Clone)]
pub(crate) struct RowSlot {
    /// `.v` 的元素 id
    pub(crate) id: &'static str,
    pub(crate) group: StatusGroup,
    /// `.k` 的文案键（结论条复述「{行名}：{短因}」用）
    pub(crate) label_key: &'static str,
    /// `None` = 整行收起（`.hidden`）
    pub(crate) line: Option<Line>,
}

fn slot(
    id: &'static str,
    group: StatusGroup,
    label_key: &'static str,
    line: Option<Line>,
) -> RowSlot {
    RowSlot {
        id,
        group,
        label_key,
        line,
    }
}

/// 全部状态行，按 `index.html` 里 `#tab-status .st-group` 的 DOM 顺序（组内同序）。
pub(crate) fn row_slots(input: &StatusInput<'_>, s: &StatusPageSettings) -> Vec<RowSlot> {
    use StatusGroup::{Data, Game, Integrations, System};
    let hs = input.hs;
    let f = input.flags;
    vec![
        // ── 对局 ──
        slot(
            "st-hspath",
            Game,
            "status.hsPath",
            Some(hs_path_line(hs, s)),
        ),
        slot(
            "st-logsdir",
            Game,
            "status.logsDir",
            Some(logs_dir_line(hs)),
        ),
        slot("st-process", Game, "status.process", Some(process_line(hs))),
        slot(
            "st-scene",
            Game,
            "status.scene",
            hs.scene
                .as_deref()
                .filter(|r| !r.is_empty())
                .map(|raw| Line::new(StatusTone::Info, scene_label(raw))),
        ),
        slot(
            "st-logconfig",
            Game,
            "status.logConfig",
            Some(log_config_line(hs, s)),
        ),
        slot(
            "st-clientconfig",
            Game,
            "status.clientConfig",
            client_config_line(input),
        ),
        slot("st-overlay", Game, "status.overlay", overlay_switch_line(f)),
        // ── 数据 ──
        slot(
            "st-cards",
            Data,
            "status.cards",
            Some(cards_line(input.cards_db)),
        ),
        slot("st-update", Data, "status.update", update_line(hs)),
        slot("st-store", Data, "status.storeIssue", store_line(hs)),
        slot(
            "st-pending-matches",
            Data,
            "status.pendingMatches",
            pending_matches_line(hs),
        ),
        slot("st-loops", Data, "status.loops", loops_line(hs)),
        slot("st-net", Data, "status.net", net_line(input)),
        slot("st-catchup", Data, "status.catchup", catchup_line(hs)),
        slot("st-ingest", Data, "status.logIngest", ingest_line(hs)),
        slot(
            "st-local-unresolved",
            Data,
            "status.localUnresolved",
            local_unresolved_line(input.game),
        ),
        slot("st-restore", Data, "btn.restoreData", restore_line(hs)),
        slot(
            "st-archetypes",
            Data,
            "status.archetypes",
            archetypes_line(input),
        ),
        // ── 集成 ──
        slot("st-obs", Integrations, "status.obs", obs_line(hs, f)),
        slot(
            "st-twitch",
            Integrations,
            "status.twitch",
            twitch_line(hs, f),
        ),
        slot(
            "st-http-overlay",
            Integrations,
            "status.httpOverlay",
            http_overlay_line(hs, f),
        ),
        slot(
            "st-http-token",
            Integrations,
            "status.httpOverlay",
            http_token_line(hs),
        ),
        slot(
            "st-cloud",
            Integrations,
            "status.cloudStats",
            cloud_line(input),
        ),
        slot("st-mem", Integrations, "status.memReader", mem_line(input)),
        slot(
            "st-hswindow",
            Integrations,
            "status.hsWindow",
            hs_window_line(input),
        ),
        slot(
            "st-mem-arena",
            Integrations,
            "status.memReader.arenaDeckFrames",
            mem_arena_line(input, s),
        ),
        // ── 系统 ──
        slot("st-hotkey", System, "status.hotkey", hotkey_line(hs)),
        slot(
            "st-autolaunch",
            System,
            "status.autoLaunch",
            autolaunch_line(hs),
        ),
    ]
}

/* ───────────────────────────── 文案小件 ───────────────────────────── */

fn k(key: &str) -> UiText {
    UiText::key(key)
}

/// 整数变量（TS `String(n)` / 模板串里的数字）。
fn num(n: i64) -> UiText {
    UiText::raw(n.to_string())
}

/// 没有变量的复数文案（`fmtPlural(key, n)`）。
fn no_vars() -> [(&'static str, UiText); 0] {
    []
}

fn act(kind: StatusActionKind, label_key: &str) -> StatusActionVM {
    StatusActionVM {
        kind,
        label_key: label_key.to_string(),
        anchor: None,
        message_key: None,
    }
}

/// 深链到设置页某一行（TS `deepLink('settings', anchor)`）。
fn go(label_key: &str, anchor: &str) -> StatusActionVM {
    StatusActionVM {
        kind: StatusActionKind::DeepLink,
        label_key: label_key.to_string(),
        anchor: Some(anchor.to_string()),
        message_key: None,
    }
}

/// 「反复出现请导出诊断包反馈」一类行的动作（`app.ts` 的 `DIAGNOSTICS_ACT`）。
fn diagnostics_act() -> StatusActionVM {
    act(StatusActionKind::ExportDiagnostics, "btn.exportDiagnostics")
}

fn local_time(ms: i64) -> UiText {
    UiText::localized(UiTextFormat::LocalTime, ms as f64)
}

/// TS `tipRaw(sel, raw)` 的「原文」半边（`app.ts`）：去掉首尾空白，空串不补。是否已含在 `.v` 文案里
/// 由渲染层在取词后判断（`StatusPageRowVM.tipRaw` 的口径）。
fn tip_of(raw: Option<&str>) -> Option<UiText> {
    raw.map(js_trim).filter(|t| !t.is_empty()).map(UiText::raw)
}

/// 字节 → MB（一位小数，`app.ts` 的 `mbText`）。
fn mb_text(bytes: i64) -> String {
    js_to_fixed(bytes.max(0) as f64 / (1024.0 * 1024.0), 1)
}

/* ───────────────────────────── 宿主错误 → 短因 ───────────────────────────── */

/// 宿主错误的短因（状态行口径）：源头判出了类别就取 `err.kind.*`；判不出的按原文兜底（[`user_err`]）。
#[must_use]
pub fn err_text(err: &HostErrorVM) -> UiText {
    kind_text(err, user_err)
}

/// 没地方悬停看原文的位置（toast、首启引导步骤）用的 [`err_text`]：兜底口径同 [`user_err_toast`]。
#[must_use]
pub fn err_toast_text(err: &HostErrorVM) -> UiText {
    kind_text(err, user_err_toast)
}

fn kind_text(err: &HostErrorVM, fallback: fn(&str) -> UiText) -> UiText {
    match kind_key(err.kind) {
        Some(key) => k(key),
        None => fallback(&err.detail),
    }
}

/// 类别 → 短因键；`other` 没有专句，由调用方按原文兜底。
fn kind_key(kind: ErrKind) -> Option<&'static str> {
    Some(match kind {
        ErrKind::Perm => "err.kind.perm",
        ErrKind::Busy => "err.kind.busy",
        ErrKind::Disk => "err.kind.disk",
        ErrKind::Timeout => "err.kind.timeout",
        ErrKind::Net => "err.kind.net",
        ErrKind::Missing => "err.kind.missing",
        ErrKind::Other => return None,
    })
}

/// 宿主错误的原文（悬停提示）：原文为空不出悬停，行照样露出（有 `HostErrorVM` 就是失败了）。
fn err_tip(err: Option<&HostErrorVM>) -> Option<UiText> {
    tip_of(err.map(|e| e.detail.as_str()))
}

/* ───────────────────────────── 只剩原文时的兜底 ───────────────────────────── */

fn compile(pattern: &str) -> Regex {
    Regex::new(pattern).expect("状态页短因正则（编译期常量）")
}

/// 原文里的 Windows 系统错误码：Rust `io::Error` 的原文是「系统报错 (os error N)」，报错随 Windows 语言变，错误码不变。
static OS_ERROR_CODE: LazyLock<Regex> = LazyLock::new(|| compile(r"\(os error ([0-9]+)\)"));

/// 错误码认不出时按 Rust 在 Windows 上产出的说法认：英文 / 中文 Windows 的系统报错（原文被截短、错误码丢了时）、
/// `io::ErrorKind` 的描述、reqwest 的网络错误。按顺序匹配，超时排在网络之前。
static ERR_PHRASES: LazyLock<[(Regex, ErrKind); 6]> = LazyLock::new(|| {
    [
        (
            compile(r"(?i)access is denied|permission denied|拒绝访问"),
            ErrKind::Perm,
        ),
        (
            compile(r"(?i)being used by another process|resource busy|另一个程序正在使用"),
            ErrKind::Busy,
        ),
        (
            compile(r"(?i)not enough space on the disk|no storage space|磁盘空间不足"),
            ErrKind::Disk,
        ),
        (compile(r"(?i)timed? ?out(?-u:\b)"), ErrKind::Timeout),
        (
            compile(r"(?i)dns error|connection refused|connection reset|error sending request"),
            ErrKind::Net,
        ),
        (
            compile(r"(?i)cannot find the (?:file|path)|entity not found|系统找不到"),
            ErrKind::Missing,
        ),
    ]
});

/// 像系统错误串：带 Windows 系统错误码，或带 Windows 路径（盘符 / UNC）。
static SYSTEM_ERROR_SHAPE: LazyLock<Regex> =
    LazyLock::new(|| compile(r"\(os error [0-9]+\)|(?-u:\b)[A-Za-z]:\\|\\\\"));

/// `CN_FALLBACK_KINDS`（`errText.ts`）。
static CN_FALLBACK_KINDS: LazyLock<[(Regex, &'static str); 3]> = LazyLock::new(|| {
    [
        (
            compile(r"(?i)fallback paused"),
            "status.net.cnReason.paused",
        ),
        (compile(r"(?i)api returned code"), "status.net.cnReason.api"),
        (
            compile(r"(?i)unexpected cn cards payload"),
            "status.net.cnReason.payload",
        ),
    ]
});

static CN_PREFIX: LazyLock<Regex> = LazyLock::new(|| compile(r"(?i)^cn cards request failed:\s*"));

/// `HTTP_SHORT_CODE`（`errText.ts`；JS 的 `\d` 只认 ASCII 数字）。
static HTTP_SHORT_CODE: LazyLock<Regex> = LazyLock::new(|| compile(r"^HTTP [0-9]{3}$"));

static ASCII_PRINTABLE: LazyLock<Regex> = LazyLock::new(|| compile(r"^[\x20-\x7E]+$"));

/// 只有原文时的短因（存档问题、恢复结论、国服兜底，以及源头判不出类别的错误）：认得出类别的换成短因键，
/// 认不出但像系统错误串的换成 `err.kind.other`，其余原样（去首尾空白）。
pub fn user_err(raw: &str) -> UiText {
    user_err_or(raw, "err.kind.other")
}

/// 没地方悬停看原文的位置（首启引导步骤 `OnboardStepVM` 没有 tip）用的 `user_err`：认不出的系统错误串落成
/// toast 口径的 `err.kind.otherToast`（「详情已记入日志」），不出现「（悬停查看详情）」（U12）；其余同 `user_err`。
pub fn user_err_toast(raw: &str) -> UiText {
    user_err_or(raw, "err.kind.otherToast")
}

/// `user_err` / `user_err_toast` 共用：`other` 是认不出但像系统错误串时的兜底键。
fn user_err_or(raw: &str, other: &str) -> UiText {
    let text = js_trim(raw);
    if text.is_empty() {
        return UiText::raw("");
    }
    if let Some(key) = guess_kind(text).and_then(kind_key) {
        return k(key);
    }
    if SYSTEM_ERROR_SHAPE.is_match(text) {
        k(other)
    } else {
        UiText::raw(text)
    }
}

/// 从原文认类别：先认 Windows 系统错误码（与源头同一张表），再认说法。
fn guess_kind(text: &str) -> Option<ErrKind> {
    OS_ERROR_CODE
        .captures(text)
        .and_then(|c| c[1].parse().ok())
        .and_then(of_os_code)
        .or_else(|| {
            ERR_PHRASES
                .iter()
                .find(|(re, _)| re.is_match(text))
                .map(|(_, kind)| *kind)
        })
}

/// `cnFallbackErrText`（`errText.ts`）：源头判不出类别（`other`）时，国服兜底失败的宿主英文 Display → 短因。
pub(crate) fn cn_fallback_err(raw: &str) -> UiText {
    let text = js_trim(raw);
    if text.is_empty() {
        return UiText::raw("");
    }
    if let Some((_, key)) = CN_FALLBACK_KINDS.iter().find(|(re, _)| re.is_match(text)) {
        return k(key);
    }
    let inner = CN_PREFIX.replace(text, "");
    let inner: &str = &inner;
    let shown = user_err(inner);
    // TS `shown !== inner`：换成了短因（键 / 「发生错误」）
    let changed = shown.raw.as_deref() != Some(inner);
    if changed || HTTP_SHORT_CODE.is_match(inner) {
        return shown;
    }
    if ASCII_PRINTABLE.is_match(inner) {
        k("err.kind.other")
    } else {
        shown
    }
}

/* ───────────────────────────── 游戏组 ───────────────────────────── */

/// `#st-hspath`（`app.ts`）：`hs.hsPath ?? hsPathMissingText()`，有值 ok、否则 err + `hsPathAct()`。
///
/// IR-D-07（真机验收 H-1）：手填目录被拒、自动探测另找到了炉石时，行上照写回落到的目录，但改 warn 并说明
/// 手填值没生效（被拒原因复述手填路径 +「已改用自动探测到的目录」），给「重新选择」——此前照常绿勾，
/// 用户看不出设置里那条路径没被采用。
fn hs_path_line(hs: &HsVM, s: &StatusPageSettings) -> Line {
    let mut line = match hs.hs_path.as_deref() {
        Some(path) if !path.is_empty() => {
            match hs.hs_path_rejected.as_deref().filter(|c| !c.is_empty()) {
                Some(code) => Line::new(
                    StatusTone::Warn,
                    UiText::with_vars(
                        "status.hsPathFallback",
                        [
                            ("path", UiText::raw(path)),
                            ("reason", hs_path_reject_text(code, s)),
                        ],
                    ),
                )
                .act(act(StatusActionKind::RepickHsPath, "act.repick")),
                None => Line::new(StatusTone::Ok, UiText::raw(path)),
            }
        }
        // 空串：`??` 不回退，照写空串（JS 语义），档位按假值 err
        Some(path) => Line::new(StatusTone::Err, UiText::raw(path)).act(hs_path_act(hs)),
        None => Line::new(StatusTone::Err, hs_path_missing_text(hs, s)).act(hs_path_act(hs)),
    };
    // 首启旅程已经提供就地选目录动作，状态行只保留诊断，避免同一问题出现两个入口。
    if !s.onboarding_done {
        line.actions.clear();
    }
    line
}

/// `hsPathRejectedCode`（`app.ts`）：只在确实没找到炉石时算数。
fn hs_path_rejected_code(hs: &HsVM) -> Option<&str> {
    if text_on(hs.hs_path.as_deref()) {
        return None;
    }
    hs.hs_path_rejected.as_deref().filter(|c| !c.is_empty())
}

/// `hsPathMissingText` + `hsPathRejectedText`（`app.ts`）：被拒说原因并复述设置里那条路径，否则「未找到」。
pub(crate) fn hs_path_missing_text(hs: &HsVM, s: &StatusPageSettings) -> UiText {
    match hs_path_rejected_code(hs) {
        None => k("status.notFound"),
        Some(code) => hs_path_reject_text(code, s),
    }
}

/// 被拒原因码 →「已指定的目录…：{手填路径}」（未知码按「不是炉石目录」说）。
fn hs_path_reject_text(code: &str, s: &StatusPageSettings) -> UiText {
    let key = match code {
        "shape" => "status.hsPathRejected.shape",
        "missing" => "status.hsPathRejected.missing",
        _ => "status.hsPathRejected.notHs",
    };
    UiText::with_vars(key, [("path", UiText::raw(s.hs_path.as_str()))])
}

/// `hsPathAct`（`app.ts`）：被拒 →「重新选择」；未指定 →「手动指定」（深链设置页安装目录行）。
pub(crate) fn hs_path_act(hs: &HsVM) -> StatusActionVM {
    if hs_path_rejected_code(hs).is_some() {
        act(StatusActionKind::RepickHsPath, "act.repick")
    } else {
        go("act.manualPath", "set-hspath")
    }
}

/// `#st-logsdir`（`app.ts`）。
fn logs_dir_line(hs: &HsVM) -> Line {
    match hs.logs_dir.as_deref() {
        Some(dir) => Line::new(
            if dir.is_empty() {
                StatusTone::Warn
            } else {
                StatusTone::Ok
            },
            UiText::raw(dir),
        ),
        None => Line::new(StatusTone::Warn, k("status.notFound")),
    }
}

/// `#st-process`（`app.ts` + `shared/overlay/panel.ts` 的 `statusProcessKind`）。
fn process_line(hs: &HsVM) -> Line {
    if flag_on(hs.process_detection_error) && !hs.process_running {
        Line::new(StatusTone::Err, k("status.processError"))
    } else if hs.process_running {
        Line::new(StatusTone::Ok, k("status.running"))
    } else {
        Line::new(StatusTone::Info, k("status.notRunning"))
    }
}

/// `sceneLabel`（`app.ts` + `panel.ts` 的 `sceneI18nKey`）：字典里没有 `scene.<raw>` 时回退
/// 「场景 {raw}」（`scene.unknown`）。
fn scene_label(raw: &str) -> UiText {
    k(&format!("scene.{raw}")).or_missing(UiText::with_vars(
        "scene.unknown",
        [("raw", UiText::raw(raw))],
    ))
}

/// 日志配置行（`app.ts` 的 `renderLogConfigRow`，F2-01）。
fn log_config_line(hs: &HsVM, s: &StatusPageSettings) -> Line {
    if let Some(err) = &hs.log_config_error {
        return Line::new(
            StatusTone::Err,
            UiText::with_vars("logConfig.error", [("err", err_text(err))]),
        )
        .act(act(StatusActionKind::Recheck, "act.retry"))
        .act(act(StatusActionKind::CopyLogConfig, "act.copyConfig"))
        .tip(err_tip(Some(err)));
    }
    if flag_on(hs.log_config_changed) {
        let line = Line::new(StatusTone::Warn, k("logConfig.changed"));
        // 引导卡展开期间第 2 步已经给了「我已重启」，这里不挂第二枚（IR2-G-11，`onboardCardOpen`）
        return if s.onboarding_done {
            line.act(act(StatusActionKind::Recheck, "act.restarted"))
        } else {
            line
        };
    }
    if flag_on(hs.logs_silent) {
        return Line::new(StatusTone::Warn, k("logConfig.silent"));
    }
    Line::new(StatusTone::Ok, k("logConfig.ok"))
}

/// 日志大小上限行：安装目录的 `client.config` 写不进去才露出（warn）。行上只说观测到的事实；手动改法、不改的后果
/// 与系统给的原文进悬停；原文为空时悬停只剩手动改法。
fn client_config_line(input: &StatusInput<'_>) -> Option<Line> {
    let err = input.client_config_error?;
    let fix = k("clientConfig.manualFix");
    let tip = match err_tip(Some(err)) {
        Some(raw) => UiText::join(vec![fix, raw], "\n"),
        None => fix,
    };
    Some(Line::new(StatusTone::Warn, k("clientConfig.writeFailed")).tip(Some(tip)))
}

/// 悬浮层开关 / 锁定行（`app.ts` 的 `renderOverlaySwitchRow`，F2-02）。
fn overlay_switch_line(f: StatusFlags) -> Option<Line> {
    if f.overlay_enabled && !f.click_through_locked {
        return None;
    }
    Some(if f.overlay_enabled {
        Line::new(StatusTone::Info, k("status.overlay.locked"))
            .act(act(StatusActionKind::UnlockOverlay, "act.unlock"))
    } else {
        Line::new(StatusTone::Warn, k("status.overlay.off"))
            .act(act(StatusActionKind::EnableOverlay, "act.enable"))
    })
}

/* ───────────────────────────── 数据组 ───────────────────────────── */

/// `#st-cards`（`app.ts`）：就绪走 [`cards_ready_row`]，下载中 info，失败 err +「重试」，未开始 info。
fn cards_line(db: &CardsDbVM) -> Line {
    match db.status {
        CardsDbStatus::Ready => {
            let (text, tone, refresh) = cards_ready_row(db);
            let line = Line::new(tone, text).tip(err_tip(db.error.as_ref()));
            if refresh {
                line.act(act(StatusActionKind::RefreshCards, "act.refreshNow"))
            } else {
                line
            }
        }
        CardsDbStatus::Downloading => Line::new(StatusTone::Info, cards_downloading_text(db)),
        CardsDbStatus::Error => Line::new(
            StatusTone::Err,
            cards_error_text(db.error.as_ref(), err_text),
        )
        .act(act(StatusActionKind::RefreshCards, "act.retry"))
        .tip(err_tip(db.error.as_ref())),
        CardsDbStatus::Idle => Line::new(StatusTone::Info, k("cards.idle")),
    }
}

/// 卡库加载失败的一句：宿主给了原因就接短因（`short` 选状态行 / 引导步骤的短因口径），没有原因只说失败。
pub(crate) fn cards_error_text(
    error: Option<&HostErrorVM>,
    short: fn(&HostErrorVM) -> UiText,
) -> UiText {
    match error {
        Some(err) => UiText::with_vars("cards.error", [("err", short(err))]),
        None => k("cards.errorNoDetail"),
    }
}

/// 卡库就绪时的状态行（`ui/cardsStatus.ts` 的 `cardsReadyRow`，IR-C-09 ③ / IR-E-13 / IR2-E-18）：
/// 文案、档位、要不要「立即刷新」。原因按类别写短因。落后于游戏时写「游戏 N / 卡库 M」，卡库 build
/// 不知道时只写游戏 build。
fn cards_ready_row(db: &CardsDbVM) -> (UiText, StatusTone, bool) {
    let err = db.error.as_ref().map(err_text);
    let next = db.catchup_next_at.filter(|t| *t != 0).map(|t| {
        UiText::with_vars(
            "cards.nextCheck",
            [("time", UiText::localized(UiTextFormat::Clock, t as f64))],
        )
    });
    let with_next = |main: UiText| match next.clone() {
        Some(next) => UiText::join(vec![main, next], ""),
        None => main,
    };
    if let Some(game) = db.game_build.filter(|b| *b != 0) {
        let mut builds = vec![UiText::with_vars("cards.buildGame", [("n", num(game))])];
        if let Some(build) = db.build {
            builds.push(UiText::with_vars("cards.buildCards", [("n", num(build))]));
        }
        let builds = UiText::join(builds, " / ");
        let vars = |err: Option<UiText>| {
            let mut vars = vec![("count", num(db.count)), ("builds", builds.clone())];
            if let Some(err) = err {
                vars.push(("err", err));
            }
            vars
        };
        if let Some(err) = err {
            return (
                with_next(UiText::with_vars("cards.behindGameFailed", vars(Some(err)))),
                StatusTone::Warn,
                true,
            );
        }
        let Some(latest) = db.latest_build else {
            // 落后且连不上数据源：数据降级，至少 warn（IR2-E-18）
            return (
                with_next(UiText::with_vars("cards.behindGameOffline", vars(None))),
                StatusTone::Warn,
                true,
            );
        };
        if db.build.is_some_and(|build| latest <= build) {
            return (
                with_next(UiText::with_vars("cards.behindGameWaiting", vars(None))),
                StatusTone::Info,
                true,
            );
        }
        return (
            UiText::with_vars("cards.behindGame", vars(None)),
            StatusTone::Info,
            false,
        );
    }
    if let Some(err) = err {
        return (
            UiText::plural(
                "cards.readyWithError",
                db.count,
                [
                    ("count", num(db.count)),
                    ("locale", UiText::raw(db.locale.as_str())),
                    ("err", err),
                ],
            ),
            StatusTone::Warn,
            true,
        );
    }
    (
        UiText::with_vars(
            "cards.ready",
            [
                ("count", num(db.count)),
                ("locale", UiText::raw(db.locale.as_str())),
            ],
        ),
        StatusTone::Ok,
        false,
    )
}

/// 卡库下载在途（`ui/cardsStatus.ts` 的 `cardsDownloadingText`）：真实字节 + 可算时的百分比。
pub(crate) fn cards_downloading_text(db: &CardsDbVM) -> UiText {
    let Some(received) = db.downloaded_bytes else {
        return k("cards.downloading");
    };
    let received_text = UiText::localized(UiTextFormat::Bytes, received as f64);
    match db.total_bytes.filter(|t| *t > 0) {
        None => UiText::with_vars("cards.downloadingBytes", [("received", received_text)]),
        Some(total) => {
            let percent = ((received as f64 / total as f64) * 100.0)
                .floor()
                .clamp(0.0, 100.0);
            UiText::with_vars(
                "cards.downloadingProgress",
                [
                    ("received", received_text),
                    (
                        "total",
                        UiText::localized(UiTextFormat::Bytes, total as f64),
                    ),
                    ("percent", UiText::raw(percent.to_string())),
                ],
            )
        }
    }
}

/// `#st-update`（`app.ts`）：有新版本才露出，info。
fn update_line(hs: &HsVM) -> Option<Line> {
    hs.update_available
        .as_deref()
        .filter(|v| !v.is_empty())
        .map(|v| {
            Line::new(
                StatusTone::Info,
                UiText::with_vars("status.updateAvailable", [("v", UiText::raw(v))]),
            )
        })
}

/// `#st-store`（`app.ts`）：各条按 `list.sepClause` 连起来，err +「打开备份目录」；原文进悬停。
fn store_line(hs: &HsVM) -> Option<Line> {
    let issues = hs.store_issues.as_deref().filter(|v| !v.is_empty())?;
    let details: Vec<String> = issues.iter().filter_map(store_issue_tip).collect();
    let joined = details.join("\n");
    let mut line = Line::new(
        StatusTone::Err,
        UiText::join_key(
            issues.iter().map(store_issue_text).collect(),
            "list.sepClause",
        ),
    );
    if issues.iter().any(|issue| issue.store != StoreKind::Config) {
        line = line.act(act(StatusActionKind::OpenBackups, "act.openBackup"));
    }
    // 配置文件就在用户数据目录，没有备份可看
    if issues.iter().any(|issue| issue.store == StoreKind::Config) {
        line = line.act(act(StatusActionKind::OpenDataDir, "act.openDataDir"));
    }
    Some(line.tip(tip_of(Some(joined.as_str()))))
}

/// `StoreKind` 的线上字面量（`status.store.<store>` 的后缀）。
fn store_kind_name(store: StoreKind) -> &'static str {
    match store {
        StoreKind::Matches => "matches",
        StoreKind::Decks => "decks",
        StoreKind::Quality => "quality",
        StoreKind::Arena => "arena",
        StoreKind::Settings => "settings",
        StoreKind::Restore => "restore",
        StoreKind::Config => "config",
    }
}

/// 一条存档问题的悬停原文：「位置 / 标记: 系统原文」，缺哪半写哪半。
fn store_issue_tip(issue: &StoreIssue) -> Option<String> {
    let detail = issue.detail.as_deref().filter(|d| !d.is_empty());
    let error = issue
        .error
        .as_ref()
        .map(|e| e.detail.as_str())
        .filter(|d| !d.is_empty());
    match (detail, error) {
        (Some(detail), Some(error)) => Some(format!("{detail}: {error}")),
        (one, other) => one.or(other).map(str::to_string),
    }
}

/// `storeIssueText`（`app.ts`）：`{detail}` 优先按 `error` 的类别取短因，没有 `error` 时才按 `detail` 原文兜底。
fn store_issue_text(issue: &StoreIssue) -> UiText {
    let detail = issue.detail.as_deref().unwrap_or("");
    let reason = issue
        .error
        .as_ref()
        .map_or_else(|| user_err(detail), err_text);
    let mut vars = vec![
        (
            "store",
            k(&format!("status.store.{}", store_kind_name(issue.store))),
        ),
        ("backup", UiText::raw(issue.backup.as_deref().unwrap_or(""))),
        ("dropped", num(issue.dropped.unwrap_or(0))),
        ("total", num(issue.total.unwrap_or(0))),
        ("detail", reason),
    ];
    // IR-C-06：用户可编辑的配置文件不是 UTF-8——已有损读入，不是拒写
    if let Some(file) = detail.strip_prefix("invalid-utf8:") {
        vars.push(("file", UiText::raw(js_trim(file))));
        return UiText::with_vars("status.storeIssue.invalidUtf8", vars);
    }
    // 用户可编辑的配置文件不是合法 JSON——已改用随包数据；解析报错是英文，只进悬停，不当 `{detail}`
    if let Some(rest) = detail.strip_prefix("invalid-json:") {
        let file = rest.split_once(": ").map_or(rest, |(file, _)| file);
        vars.retain(|(name, _)| *name != "detail");
        vars.push(("file", UiText::raw(js_trim(file))));
        return UiText::with_vars("status.storeIssue.invalidJson", vars);
    }
    let key = match issue.kind {
        StoreIssueKind::Corrupt if !text_on(issue.backup.as_deref()) => {
            "status.storeIssue.corruptNoBackup"
        }
        StoreIssueKind::Corrupt if issue.dropped.is_some() => "status.storeIssue.corruptElements",
        StoreIssueKind::Corrupt => "status.storeIssue.corrupt",
        // B4-01：归档读失败不拒写，只是「含归档」的视图暂缺归档记录
        StoreIssueKind::ReadError if detail == "archive" => "status.storeIssue.archiveReadError",
        // 配置文件读不了时已改用随包数据或缺省值，应用本来也不写这些文件，不能说成拒写
        StoreIssueKind::ReadError if issue.store == StoreKind::Config => {
            "status.storeIssue.configReadError"
        }
        StoreIssueKind::ReadError => "status.storeIssue.readError",
        StoreIssueKind::ArchiveFailed => "status.storeIssue.archiveFailed",
        StoreIssueKind::PersistFailed if issue.store == StoreKind::Restore => {
            "status.storeIssue.restoreFailed"
        }
        StoreIssueKind::PersistFailed => "status.storeIssue.persistFailed",
    };
    UiText::with_vars(key, vars)
}

/// `#st-pending-matches`（`app.ts`，T-02）：有挂起才露出；永久失败 / spill 异常 err，其余 warn。
///
/// C8：本次运行有对局没能保存（`hs.lostMatches`）时同一行也露出（err），句末接「本次运行有 N 局没能保存」；
/// 只有这一句（重试队列空着，丢在投递 panic 上）时动作是导出诊断包（详情在日志里），同追踪线程行。
fn pending_matches_line(hs: &HsVM) -> Option<Line> {
    let lost_at = hs
        .lost_matches
        .as_ref()
        .filter(|l| l.count > 0 && l.last_at > 0)
        .map(|l| {
            UiText::with_vars(
                "status.lostMatchesLastAt",
                [("time", local_time(l.last_at))],
            )
        });
    let lost = hs
        .lost_matches
        .as_ref()
        .filter(|l| l.count > 0)
        .map(|l| UiText::plural("status.lostMatches", l.count, no_vars()));
    let Some(p) = hs.pending_match_writes.as_ref() else {
        return lost.map(|text| {
            Line::new(StatusTone::Err, text)
                .act(diagnostics_act())
                .tip(lost_at)
        });
    };
    let detail = UiText::with_vars(
        "status.pendingMatchesDetail",
        [("retrying", num(p.retrying)), ("failed", num(p.failed))],
    );
    let spill = p.spill_error.as_ref();
    let mut parts = vec![detail];
    if let Some(err) = spill {
        parts.push(UiText::with_vars(
            "status.pendingMatchesSpillError",
            [("err", err_text(err))],
        ));
    }
    let tone = if p.failed != 0 || spill.is_some() || lost.is_some() {
        StatusTone::Err
    } else {
        StatusTone::Warn
    };
    parts.extend(lost);
    let text = if parts.len() == 1 {
        parts.remove(0)
    } else {
        UiText::join(parts, "; ")
    };
    Some(
        Line::new(tone, text)
            .act(act(StatusActionKind::OpenDataDir, "act.openDataDir"))
            .tip(match (err_tip(spill), lost_at) {
                (Some(spill), Some(last)) => Some(UiText::join(vec![spill, last], "; ")),
                (spill, last) => spill.or(last),
            }),
    )
}

/// `#st-loops`（`ui/statusRows.ts` 的 `renderLoopHealthRow`，AR-05；动作 `app.ts`）。
fn loops_line(hs: &HsVM) -> Option<Line> {
    let restarts = hs.loop_health.as_ref().map_or(0, |l| l.restarts);
    (restarts > 0).then(|| {
        Line::new(
            StatusTone::Warn,
            UiText::plural("status.loopRestarts", restarts, no_vars()),
        )
        .act(diagnostics_act())
    })
}

/// 衍生关系失败的诊断串（`app.ts`）：原文 + 有页码时的尾注。
fn related_error_text(e: &CardsDbRelatedError) -> UiText {
    match e.page {
        Some(page) => UiText::join(
            vec![
                UiText::raw(e.message.as_str()),
                UiText::with_vars(
                    "cards.relatedErrorExtra",
                    [
                        ("page", num(page)),
                        ("attempts", num(e.attempts.unwrap_or(1))),
                    ],
                ),
            ],
            "",
        ),
        None => UiText::raw(e.message.as_str()),
    }
}

/// 网络行（`app.ts` 的 `renderNetRow` + `ui/statusRows.ts` 的 `renderNetHealthRow`，IR2-G-02）：
/// 离线快照 / 国服兜底不可用 / 衍生关系 · 云统计 · 更新检查失败合成一行，一律 warn；宿主原文只进悬停。
fn net_line(input: &StatusInput<'_>) -> Option<Line> {
    let hs = input.hs;
    let net = hs.net_health.as_ref();
    let slow = net.is_some_and(|n| n.slow);
    let cn = net.and_then(|n| n.cn_fallback_error.as_ref());
    let related = input
        .cards_db
        .related_error
        .as_ref()
        .filter(|e| !e.message.is_empty() || e.page.is_some());
    // `cloudStatusDegraded(enabled, cloud?.degraded)`（`panel.ts`）
    let cloud = input.flags.cloud_stats_enabled && input.cloud_degraded;
    let update_err = hs.update_check_error.as_ref();
    let mut items = Vec::new();
    if related.is_some() {
        items.push(k("status.net.item.related"));
    }
    if cloud {
        items.push(k("status.net.item.cloud"));
    }
    if update_err.is_some() {
        items.push(k("status.net.item.update"));
    }
    if !slow && cn.is_none() && items.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    if slow {
        parts.push(match net.and_then(|n| n.slow_since) {
            Some(since) => UiText::with_vars("status.net.slowSince", [("time", local_time(since))]),
            None => k("status.net.slow"),
        });
    }
    if let Some(err) = cn {
        parts.push(UiText::with_vars(
            "status.net.cnFallbackUnavailable",
            [("err", kind_text(err, cn_fallback_err))],
        ));
    }
    if !items.is_empty() {
        parts.push(UiText::with_vars(
            "status.net.enhancementsDown",
            [("items", UiText::join(items, " / "))],
        ));
    }
    // 动作按成因给：衍生关系失败给「重试」；只有国服兜底不可用去兜底开关，其余去代理设置
    let only_cn = cn.is_some() && !slow && related.is_none() && !cloud && update_err.is_none();
    let mut line = Line::new(StatusTone::Warn, UiText::join(parts, " · "));
    if related.is_some() {
        line = line.act(act(StatusActionKind::RefreshCards, "act.retry"));
    }
    line = line.act(go(
        "act.goSettings",
        if only_cn {
            "set-cn-cards-fallback"
        } else {
            "set-proxy-mode"
        },
    ));
    let mut tips = Vec::new();
    tips.extend(err_tip(cn));
    if let Some(e) = related {
        tips.push(related_error_text(e));
    }
    tips.extend(err_tip(update_err));
    Some(line.tip((!tips.is_empty()).then(|| UiText::join(tips, "\n"))))
}

/// 冷启动追赶进度：过程提示，info。总量未知（`bytes_total <= 0`）时只写阶段，不写 MB 与百分比。
fn catchup_line(hs: &HsVM) -> Option<Line> {
    let c = hs.catchup.as_ref()?;
    let phase = k(match c.phase {
        CatchupPhase::Scan => "status.catchup.scan",
        CatchupPhase::Replay => "status.catchup.replay",
    });
    let total = c.bytes_total;
    if total <= 0 {
        return Some(Line::new(
            StatusTone::Info,
            UiText::with_vars("status.catchup.preparing", [("phase", phase)]),
        ));
    }
    let pct = ((c.bytes_done as f64 / total as f64) * 100.0)
        .floor()
        .min(100.0);
    Some(Line::new(
        StatusTone::Info,
        UiText::with_vars(
            "status.catchup.progress",
            [
                ("phase", phase),
                ("done", UiText::raw(mb_text(c.bytes_done))),
                ("total", UiText::raw(mb_text(total))),
                ("pct", UiText::raw(pct.to_string())),
            ],
        ),
    ))
}

/// 一条日志摄入故障（`ui/hostIssues.ts` 的 `ingestIssueText`）：七句都带计数，走复数。
/// 每个分支都以字面键调 `UiText::plural`：i18n 审计按调用点认 `<键>.one` 等复数变体（r15b NEW-ci-03）。
fn ingest_issue_text(issue: &IngestIssue) -> UiText {
    let n = issue.n;
    let file = [("file", UiText::raw(issue.file.as_str()))];
    match issue.kind {
        IngestIssueKind::CatchupSkipped => UiText::plural("status.ingest.catchupSkipped", n, file),
        IngestIssueKind::ReadFailing => UiText::plural("status.ingest.readFailing", n, file),
        IngestIssueKind::ParseErrors => UiText::plural("status.ingest.parseErrors", n, file),
        IngestIssueKind::PowerSilent => UiText::plural("status.ingest.powerSilent", n, file),
        IngestIssueKind::ArenaDropped => UiText::plural("status.ingest.arenaDropped", n, file),
        IngestIssueKind::LinesSkipped => UiText::plural("status.ingest.linesSkipped", n, file),
        IngestIssueKind::TruncatedMidGame => {
            UiText::plural("status.ingest.truncatedMidGame", n, file)
        }
    }
}

/// 日志摄入行（`app.ts` + `ui/hostIssues.ts` 的 `ingestText` / `ingestTip`，IR-E-05）。
fn ingest_line(hs: &HsVM) -> Option<Line> {
    let issues = hs.log_ingest_issues.as_deref().unwrap_or(&[]);
    let raw = hs.log_ingest_error.as_deref().unwrap_or("");
    let err = if !issues.is_empty() {
        UiText::join_key(
            issues.iter().map(ingest_issue_text).collect(),
            "list.sepClause",
        )
    } else if !raw.is_empty() {
        k("status.ingest.unknown")
    } else {
        return None;
    };
    // 悬停：宿主诊断串 + 各条 detail（已含在诊断串里的不重复）
    let mut tips = Vec::new();
    if !raw.is_empty() {
        tips.push(UiText::raw(raw));
    }
    for detail in issues
        .iter()
        .filter_map(|issue| issue.detail.as_deref())
        .filter(|d| !d.is_empty() && !raw.contains(d))
    {
        tips.push(UiText::raw(detail));
    }
    Some(
        Line::new(
            StatusTone::Err,
            UiText::with_vars("status.logIngestError", [("err", err)]),
        )
        .act(diagnostics_act())
        .tip((!tips.is_empty()).then(|| UiText::join(tips, "\n"))),
    )
}

/// 本地玩家未识别（`app.ts`，L-23）：unknown +「了解原因」。
fn local_unresolved_line(game: &GameVM) -> Option<Line> {
    flag_on(game.local_unresolved).then(|| {
        Line::new(StatusTone::Unknown, k("overlay.localUnresolved")).act(StatusActionVM {
            kind: StatusActionKind::Explain,
            label_key: "act.why".to_string(),
            anchor: None,
            message_key: Some("status.localUnresolved.why".to_string()),
        })
    })
}

/// 「从备份恢复」结论行（`ui/statusRows.ts` 的 `renderRestoreRow`，IR2-E-09；动作 `app.ts`）：
/// 延期 / 丢弃 warn、失败 err；成功只 toast 不占行。行上的 `{error}` 按类别取短因，原文进悬停。
fn restore_line(hs: &HsVM) -> Option<Line> {
    let notice = hs
        .restore_notice
        .as_ref()
        .filter(|n| n.kind != RestoreNoticeKind::Applied)?;
    let error = notice.error.as_ref();
    let vars = [
        ("n", num(notice.attempts)),
        ("error", error.map_or_else(|| UiText::raw(""), err_text)),
    ];
    let (key, tone) = match notice.kind {
        RestoreNoticeKind::Failed => ("status.restoreNotice.failed", StatusTone::Err),
        RestoreNoticeKind::Deferred => ("status.restoreNotice.deferred", StatusTone::Warn),
        RestoreNoticeKind::Discarded | RestoreNoticeKind::Applied => {
            ("status.restoreNotice.discarded", StatusTone::Warn)
        }
    };
    Some(
        Line::new(tone, UiText::with_vars(key, vars))
            .act(act(StatusActionKind::OpenBackups, "act.openBackup"))
            .tip(err_tip(error)),
    )
}

/// 原型库行（`ui/statusRows.ts` 的 `renderArchetypesRow`，D12；动作 `app.ts`）：过期才露出，
/// 补丁号不知道时不写补丁号那半句。
fn archetypes_line(input: &StatusInput<'_>) -> Option<Line> {
    input.archetypes_stale.then(|| {
        let patch = input
            .archetypes_patch
            .map(js_trim)
            .filter(|p| !p.is_empty());
        let text = match patch {
            Some(patch) => {
                UiText::with_vars("status.archetypes.stale", [("p", UiText::raw(patch))])
            }
            None => k("status.archetypes.staleNoPatch"),
        };
        Line::new(StatusTone::Warn, text)
            .act(act(StatusActionKind::OpenArchetypes, "act.archetypes"))
    })
}

/* ───────────────────────────── 集成组 ───────────────────────────── */

/// 密钥问题行属于哪个集成（选文案键用）。
#[derive(Debug, Clone, Copy)]
enum SecretOwner {
    Obs,
    Twitch,
}

/// 密钥问题的文案键。键名逐个写成字面量：拼出来的键 i18n 审计认不到，会被报成未引用，误删就显示裸键。
fn secret_issue_text(issue: SecretIssueKind, owner: SecretOwner) -> UiText {
    k(match (owner, issue) {
        (SecretOwner::Obs, SecretIssueKind::Missing) => "status.obsSecretIssue.missing",
        (SecretOwner::Obs, SecretIssueKind::BackendError) => "status.obsSecretIssue.backendError",
        (SecretOwner::Twitch, SecretIssueKind::Missing) => "status.twitchSecretIssue.missing",
        (SecretOwner::Twitch, SecretIssueKind::BackendError) => {
            "status.twitchSecretIssue.backendError"
        }
    })
}

/// OBS 行（`app.ts`；动作 `obsRowAct`，IR-D-06 / IR2-G-14）。
fn obs_line(hs: &HsVM, f: StatusFlags) -> Option<Line> {
    if !f.obs_enabled {
        return None;
    }
    let auth = text_on(hs.obs_auth_error.as_deref());
    let remote = flag_on(hs.obs_remote_blocked);
    let foreign = flag_on(hs.obs_foreign_recording);
    let connected = flag_on(hs.obs_connected);
    let text = match hs.obs_secret_issue {
        Some(issue) => secret_issue_text(issue, SecretOwner::Obs),
        None if auth => k("status.obsAuthFailed"),
        None if remote => k("status.obsRemoteBlocked"),
        None if foreign => k("status.obsForeign"),
        None if connected => k("status.obsConnected"),
        None => k("status.obsDisconnected"),
    };
    let tone = if hs.obs_secret_issue.is_some() || auth || remote {
        StatusTone::Err
    } else if foreign {
        StatusTone::Warn
    } else if connected {
        StatusTone::Ok
    } else {
        StatusTone::Warn
    };
    let line = Line::new(tone, text);
    // 只有密钥 / 认证问题才「去填密码」；地址被拒去开远程开关；只是没连上去看地址
    let action = if hs.obs_secret_issue.is_some() || auth {
        Some(go("act.fillPassword", "set-obs-password"))
    } else if remote {
        Some(go("act.goSettings", "set-obs-allow-remote"))
    } else if !connected {
        Some(go("act.checkObsAddress", "set-obs-url"))
    } else {
        None
    };
    Some(match action {
        Some(action) => line.act(action),
        None => line,
    })
}

/// Twitch 行（`app.ts`，IR-D-06 / IR2-G-14）。
fn twitch_line(hs: &HsVM, f: StatusFlags) -> Option<Line> {
    if !f.twitch_enabled {
        return None;
    }
    let auth = hs.twitch_auth_error.as_deref().filter(|e| !e.is_empty());
    let connected = flag_on(hs.twitch_connected);
    let text = match (hs.twitch_secret_issue, auth) {
        (Some(issue), _) => secret_issue_text(issue, SecretOwner::Twitch),
        (None, Some(msg)) => {
            UiText::with_vars("status.twitchAuthFailed", [("msg", UiText::raw(msg))])
        }
        (None, None) if connected => k("status.twitch.connected"),
        (None, None) => k("status.twitch.disconnected"),
    };
    let broken = hs.twitch_secret_issue.is_some() || auth.is_some();
    let tone = if broken {
        StatusTone::Err
    } else if connected {
        StatusTone::Ok
    } else {
        StatusTone::Warn
    };
    let line = Line::new(tone, text);
    Some(if broken {
        line.act(go("act.goSettings", "set-twitch-oauth"))
    } else {
        line
    })
}

/// 浏览器源行：就绪时地址由渲染层拉取，宿主只给 info + 空文案（拉到地址前渲染层收起这一行，见模块头）；没就绪时
/// 宿主给了失败原因是启动失败（err，去端口那一行），没给是还在启动（info：不用处理，不计入汇总、不给动作）。
fn http_overlay_line(hs: &HsVM, f: StatusFlags) -> Option<Line> {
    if !f.http_overlay_enabled {
        return None;
    }
    if flag_on(hs.http_overlay_ready) {
        return Some(Line::new(StatusTone::Info, UiText::default()));
    }
    Some(match &hs.http_overlay_error {
        Some(err) => {
            http_overlay_failed_line(err).act(go("act.goSettings", "set-http-overlay-port"))
        }
        None => Line::new(StatusTone::Info, k("status.httpOverlay.starting")),
    })
}

/// 浏览器源启动失败的那句：端口被占说出端口（系统原文进悬停提示），其余复述系统原文。
fn http_overlay_failed_line(err: &HttpOverlayErrorVM) -> Line {
    let detail = UiText::raw(err.detail.as_str());
    match (err.kind, err.port) {
        (HttpOverlayErrorKind::PortInUse, Some(port)) => Line::new(
            StatusTone::Err,
            UiText::with_vars(
                "status.httpOverlay.reason.portInUse",
                [("port", UiText::raw(port.to_string()))],
            ),
        )
        .tip((!err.detail.is_empty()).then_some(detail)),
        _ => Line::new(
            StatusTone::Err,
            UiText::with_vars("status.httpOverlay.reason.other", [("detail", detail)]),
        ),
    }
}

/// 浏览器源 token 重生成（`app.ts`，M-28）。
fn http_token_line(hs: &HsVM) -> Option<Line> {
    flag_on(hs.http_overlay_token_reset).then(|| {
        Line::new(StatusTone::Err, k("status.httpOverlay.tokenReset"))
            .act(go("act.goSettings", "set-http-overlay"))
    })
}

/// 云端数据行（`app.ts` + `ui/statusRows.ts` 的 `renderCloudStatsRow`，D-04 / IR2-G-02）：
/// 降级 info → 只有过期缓存 warn → 有时钟 ok → 拉取中 warn；关闭收起。
fn cloud_line(input: &StatusInput<'_>) -> Option<Line> {
    if !input.flags.cloud_stats_enabled {
        return None;
    }
    let hs = input.hs;
    if input.cloud_degraded {
        return Some(Line::new(StatusTone::Info, k("status.cloudStats.degraded")));
    }
    if let (Some(stale), None) = (hs.cloud_stats_stale_at, hs.cloud_stats_fetched_at) {
        return Some(Line::new(
            StatusTone::Warn,
            UiText::with_vars("status.cloudStats.stale", [("t", local_time(stale))]),
        ));
    }
    // `cloudStatusClock`（`panel.ts`）：源自报 > 0 优先，否则本地抓取 > 0
    let clock = hs
        .cloud_stats_updated_at
        .filter(|t| *t > 0)
        .or(hs.cloud_stats_fetched_at.filter(|t| *t > 0));
    Some(match clock {
        Some(t) => Line::new(
            StatusTone::Ok,
            UiText::with_vars("status.cloudStats.on", [("t", local_time(t))]),
        ),
        None => Line::new(StatusTone::Warn, k("status.cloudStats.pending")),
    })
}

/// 侧车读到的 SceneMgr.Mode 编号 → `scene.*` 后缀（`app.ts` 的 `MEM_SCENE_NAMES`）；认不出的不上屏。
fn mem_scene_name(scene: Option<i64>) -> Option<&'static str> {
    Some(match scene? {
        1 => "STARTUP",
        2 => "LOGIN",
        3 => "HUB",
        4 => "GAMEPLAY",
        5 => "COLLECTIONMANAGER",
        6 => "PACKOPENING",
        7 => "TOURNAMENT",
        8 => "FRIENDLY",
        10 => "DRAFT",
        13 => "ADVENTURE",
        16 => "BACON",
        _ => return None,
    })
}

fn rank_tier_key(tier: RankTier) -> &'static str {
    match tier {
        RankTier::Bronze => "rank.bronze",
        RankTier::Silver => "rank.silver",
        RankTier::Gold => "rank.gold",
        RankTier::Platinum => "rank.platinum",
        RankTier::Diamond => "rank.diamond",
    }
}

/// 单个段位（`ui/rankText.ts` 的 `rankText`）：`钻石 5` / `传说 #1234`；可读段位口径复用
/// w2-host-matches 的 [`hm_core::rank::rank_label`]（= TS `rankMedalParts`，IR2-C-01；WP-2C W3 从 hm-data 下沉）。
fn rank_text(medal: &RankMedal) -> Option<UiText> {
    let label = hm_core::rank::rank_label(medal)?;
    match (label.legend, label.tier, label.n) {
        (Some(legend), _, _) => Some(UiText::join(
            vec![k("slice.legend"), UiText::raw(format!("#{legend}"))],
            " ",
        )),
        (None, Some(tier), Some(n)) => {
            Some(UiText::join(vec![k(rank_tier_key(tier)), num(n)], " "))
        }
        _ => None,
    }
}

/// 标准 / 狂野两档（`ui/rankText.ts` 的 `rankDetailText`）：`标准 钻石 5 / 狂野 传说 #1234`。
fn rank_detail_text(detail: Option<&RankDetail>) -> Option<UiText> {
    let detail = detail?;
    let parts: Vec<UiText> = [
        ("ft.FT_STANDARD", detail.standard.as_ref()),
        ("ft.FT_WILD", detail.wild.as_ref()),
    ]
    .into_iter()
    .filter_map(|(ft, medal)| rank_text(medal?).map(|text| UiText::join(vec![k(ft), text], " ")))
    .collect();
    (!parts.is_empty()).then(|| UiText::join(parts, " / "))
}

/// 内存行里的战棋分（`ui/sessionStrip.ts` 的 `memBgRatingText`，IR-B-06）：Duo 局读 Duo 分，其余读单人分。
fn mem_bg_rating_text(mr: &MemReaderVM, game_type: Option<&str>) -> Option<UiText> {
    if hm_contract::game_type::is_battlegrounds_duo(game_type) {
        mr.bg_duos_rating
            .map(|n| UiText::with_vars("status.memReader.bgDuosRating", [("n", num(n))]))
    } else {
        mr.bg_rating
            .map(|n| UiText::with_vars("status.memReader.bgRating", [("n", num(n))]))
    }
}

/// 内存侧车行（`app.ts`）：未读到 / 权限被拒 / 未附加 warn +「重试」；附加正常时告警短因排在段位之前，
/// 偏移可疑给「关于」。
fn mem_line(input: &StatusInput<'_>) -> Option<Line> {
    if !input.flags.memory_reader_enabled {
        return None;
    }
    let retry = || act(StatusActionKind::RetryMemoryReader, "act.retry");
    let Some(mr) = input.hs.mem_reader.as_ref() else {
        return Some(Line::new(StatusTone::Warn, k("status.memReader.pending")).act(retry()));
    };
    if flag_on(mr.access_denied) {
        return Some(Line::new(StatusTone::Warn, k("status.memReader.accessDenied")).act(retry()));
    }
    if !mr.attached {
        return Some(Line::new(StatusTone::Warn, k(mem_detached_key(input.hs))).act(retry()));
    }
    Some(mem_attached_line(input.hs, mr, input.game))
}

/// 侧车未附加的说法看炉石进程（与 `#st-process` 同一份事实）：在跑 = 等它加载完，确认没在跑 = 炉石未运行；
/// 进程探测失败时不知道在不在跑，只说未附加。
fn mem_detached_key(hs: &HsVM) -> &'static str {
    if hs.process_running {
        "status.memReader.detachedLoading"
    } else if flag_on(hs.process_detection_error) {
        "status.memReader.detached"
    } else {
        "status.memReader.detachedNoGame"
    }
}

fn mem_attached_line(hs: &HsVM, mr: &MemReaderVM, game: &GameVM) -> Line {
    let suspect = flag_on(mr.offsets_suspect);
    let miss = mr.arena_miss.as_deref().filter(|m| !m.is_empty());
    let mut bits = vec![k("status.memReader.attached")];
    if suspect {
        bits.push(k(if hs.update_source_configured {
            "status.memReader.offsetsSuspect"
        } else {
            "status.memReader.offsetsSuspectNoSource"
        }));
    }
    if miss.is_some() {
        bits.push(k("status.memReader.arenaMiss"));
    }
    if let Some(rank) = rank_detail_text(mr.rank_detail.as_ref()) {
        bits.push(rank);
    }
    if let Some(rating) = mem_bg_rating_text(mr, game.game_type.as_deref()) {
        bits.push(rating);
    }
    let tone = if suspect || miss.is_some() {
        StatusTone::Warn
    } else {
        StatusTone::Ok
    };
    let mut line = Line::new(tone, UiText::join(bits, " · "));
    if suspect {
        line = line.act(act(StatusActionKind::OpenAbout, "act.about"));
    }
    // 悬停：与日志不一致的内存场景（按译名）/ 场景编号 / 选秀诊断串
    let mut diag = Vec::new();
    if let Some(name) =
        mem_scene_name(mr.scene).filter(|name| *name != hs.scene.as_deref().unwrap_or(""))
    {
        diag.push(UiText::with_vars(
            "status.memReader.scene",
            [("scene", scene_label(name))],
        ));
    }
    if let Some(scene) = mr.scene {
        diag.push(UiText::raw(format!("scene={scene}")));
    }
    if let Some(miss) = miss {
        diag.push(UiText::raw(miss));
    }
    line.tip((!diag.is_empty()).then(|| UiText::join(diag, "\n")))
}

/// 窗口模式 → （文案键, 悬停里的线上原值）（`app.ts` 的 `hsWindowModeKey`）；模式不知道时 `None`。
fn hs_window_mode(mode: Option<HsWindowMode>) -> Option<(&'static str, &'static str)> {
    match mode? {
        HsWindowMode::Windowed => Some(("status.hsWindow.mode.windowed", "windowed")),
        HsWindowMode::Borderless => Some(("status.hsWindow.mode.borderless", "borderless")),
        HsWindowMode::Fullscreen => Some(("status.hsWindow.mode.fullscreen", "fullscreen")),
        HsWindowMode::Unknown => None,
    }
}

/// 跟窗行（`app.ts`，M2 / O4 / IR-H2-07）。
fn hs_window_line(input: &StatusInput<'_>) -> Option<Line> {
    let f = input.flags;
    let win = input.hs.hs_window.as_ref();
    if !f.overlay_enabled {
        return None;
    }
    let Some(win) = win else {
        return Some(Line::new(StatusTone::Warn, k("status.hsWindow.untracked")));
    };
    if win.mode == Some(HsWindowMode::Fullscreen) {
        return Some(Line::new(StatusTone::Err, k("status.hsWindow.fullscreen")));
    }
    if flag_on(win.minimized) {
        return Some(Line::new(StatusTone::Warn, k("status.hsWindow.minimized")));
    }
    if win.foreground == Some(false) {
        return Some(Line::new(StatusTone::Warn, k("status.hsWindow.background")));
    }
    let w = UiText::raw(win.client.width.to_string());
    let h = UiText::raw(win.client.height.to_string());
    Some(match hs_window_mode(win.mode) {
        Some((key, name)) => Line::new(
            StatusTone::Ok,
            UiText::with_vars(
                "status.hsWindow.tracking",
                [("mode", k(key)), ("w", w), ("h", h)],
            ),
        )
        .tip(Some(UiText::raw(format!("mode={name}")))),
        None => Line::new(
            StatusTone::Ok,
            UiText::with_vars("status.hsWindow.trackingNoMode", [("w", w), ("h", h)]),
        ),
    })
}

/// 侧车牌集帧计数（`app.ts` + `arenaDeckFrameStatsText`，IR2-G-21）：只在专家模式、
/// 侧车开着且有数据时露出；帧数降序（稳定）、`键×帧数` 以 ` · ` 连接，info。
fn mem_arena_line(input: &StatusInput<'_>, s: &StatusPageSettings) -> Option<Line> {
    if !(input.flags.memory_reader_enabled && s.ui_mode == UiMode::Expert) {
        return None;
    }
    let stats = input
        .hs
        .mem_reader
        .as_ref()?
        .arena_deck_frame_stats
        .as_ref()?;
    let mut entries: Vec<(&String, i64)> = stats.iter().map(|(key, v)| (key, v.frames)).collect();
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.1));
    let text = entries
        .iter()
        .map(|(key, frames)| format!("{key}×{frames}"))
        .collect::<Vec<_>>()
        .join(" · ");
    (!text.is_empty()).then(|| Line::new(StatusTone::Info, UiText::raw(text)))
}

/* ───────────────────────────── 系统组 ───────────────────────────── */

/// 热键设置键 → 设置页那一行的控件 id（`ui/hostIssues.ts` 的 `hotkeyRowId`：`SETTING_ROWS.find(key)?.id`）。
/// 直接查同 crate 的设置页行表 `settings_ui_schema::row_id_of_key`（与 `SETTING_SCHEMA` 同源、表驱动测试对拍 TS，
/// NEW-w2-status-04：设置行改 id 时深链跟着走、不再静默漂移）；登记面外的键回落到「显示 / 隐藏悬浮层」。
/// WP-2C W4 / P4-1：设置页元数据下沉后删掉了 W3 / P3-1 留下的过渡表 `HOTKEY_ROW_IDS`。
#[must_use]
pub fn hotkey_row_id(key: &str) -> &'static str {
    crate::settings_ui_schema::row_id_of_key(key).unwrap_or("set-hotkey")
}

/// 热键行正文（`ui/hostIssues.ts` 的 `hotkeyStatusText`，IR2-J-12）：系统拒绝的与本应用内重复的分开说。
fn hotkey_status_text(failures: &[HotkeyRegisterFailure]) -> UiText {
    let accels = |list: Vec<&HotkeyRegisterFailure>| {
        UiText::join_key(
            list.iter().map(|f| UiText::raw(f.accel.as_str())).collect(),
            "list.sep",
        )
    };
    let (dup, other): (Vec<&HotkeyRegisterFailure>, Vec<&HotkeyRegisterFailure>) = failures
        .iter()
        .partition(|f| f.reason == Some(HotkeyFailureReason::Duplicate));
    let mut parts = Vec::new();
    if !other.is_empty() {
        parts.push(UiText::with_vars(
            "status.hotkeyRegisterFailed",
            [("accel", accels(other))],
        ));
    }
    if !dup.is_empty() {
        parts.push(UiText::with_vars(
            "status.hotkeyDuplicate",
            [("accel", accels(dup))],
        ));
    }
    UiText::join_key(parts, "list.sepClause")
}

/// 热键行（`app.ts`，D4 / IR-E-08）：宿主的注册失败清单（`ui/hostIssues.ts` 的 `hotkeyFailuresOf`）
/// 非空才露出，err +「去设置」深链到第一个失败的那一行。
fn hotkey_line(hs: &HsVM) -> Option<Line> {
    let failures = hs.hotkey_register_failures.as_deref()?;
    let anchor = hotkey_row_id(&failures.first()?.key);
    Some(Line::new(StatusTone::Err, hotkey_status_text(failures)).act(go("act.goSettings", anchor)))
}

/// 开机自启行（`app.ts`）。
fn autolaunch_line(hs: &HsVM) -> Option<Line> {
    hs.auto_launch_error.as_ref().map(|err| {
        Line::new(
            StatusTone::Err,
            UiText::with_vars("status.autoLaunchFailed", [("err", err_text(err))]),
        )
        .act(go("act.goSettings", "set-autolaunch"))
        .tip(err_tip(Some(err)))
    })
}

/* ───────────────────────────── 结论条 / 组标题 / 会话条 ───────────────────────────── */

/// 组标题计数（`app.ts` 的 `groupAttentionText`，IR2-E-18）：错误与待处理分开说。
fn group_text(err: i64, pending: i64) -> UiText {
    if err == 0 && pending == 0 {
        return k("status.normal");
    }
    let mut parts = Vec::new();
    if err != 0 {
        parts.push(UiText::plural("status.health.errors", err, no_vars()));
    }
    if pending != 0 {
        parts.push(UiText::with_vars(
            "status.health.pending",
            [("n", num(pending))],
        ));
    }
    UiText::join(parts, " · ")
}

/// 首启旅程卡第 1–3 步逐条列出的状态行（`app.ts`）。
const JOURNEY_ROW_IDS: [&str; 3] = ["st-hspath", "st-logconfig", "st-cards"];

/// err 行 → 「去设置」落到哪一行（`app.ts` 的 `ERR_SETTING_ANCHOR`，IR2-E-27）。
const ERR_SETTING_ANCHOR: [(&str, &str); 8] = [
    ("st-hspath", "set-hspath"),
    ("st-hotkey", "set-hotkey"),
    ("st-obs", "set-obs-password"),
    ("st-twitch", "set-twitch-oauth"),
    ("st-http-overlay", "set-http-overlay"),
    ("st-http-token", "set-http-overlay"),
    ("st-cards", "set-proxy-mode"),
    ("st-autolaunch", "set-autolaunch"),
];

/// 结论条复述 err 行时的修复动作（`app.ts` 的 `layoutHeroActions` 前半）：行上的动作 + 登记了设置行时补
/// 「去设置」。去重口径照 TS（IR2-E-16）：行上已有文案是「去设置」的动作，或带同一锚点的动作——TS 只在
/// 「手动指定」（`hsPathAct`，`app.ts`）上写 `anchor`，所以「同锚点」只认它。
fn hero_fixes(slot: &RowSlot) -> Vec<StatusActionVM> {
    let mut acts = slot
        .line
        .as_ref()
        .map(|line| line.actions.clone())
        .unwrap_or_default();
    let anchor = ERR_SETTING_ANCHOR
        .iter()
        .find(|(id, _)| *id == slot.id)
        .map(|(_, anchor)| *anchor);
    if let Some(anchor) = anchor {
        let covered = acts.iter().any(|a| {
            a.label_key == "act.goSettings"
                || (a.label_key == "act.manualPath" && a.anchor.as_deref() == Some(anchor))
        });
        if !covered {
            acts.push(go("act.goSettings", anchor));
        }
    }
    acts
}

/// 复述行的「{行名}：{短因}」变量。
fn row_vars(slot: &RowSlot) -> [(&'static str, UiText); 2] {
    [
        ("row", k(slot.label_key)),
        (
            "reason",
            slot.line
                .as_ref()
                .map_or_else(|| UiText::raw(""), |line| line.text.clone()),
        ),
    ]
}

/// err 态的结论条文案（`app.ts` 的 `heroErrText`，F2-03 / IR-H2-08）。
fn hero_err_text(health: &StatusHealthVM, first: Option<&RowSlot>, hs: &HsVM) -> UiText {
    let Some(slot) =
        first.filter(|slot| slot.id != "st-hspath" || crate::status_input::hs_path_rejected(hs))
    else {
        return k("status.hero.err");
    };
    if health.err > 1 {
        UiText::plural("status.hero.errRows", health.err, row_vars(slot))
    } else {
        UiText::with_vars("status.hero.errRow", row_vars(slot))
    }
}

/// 没有 err 时的结论条文案（`app.ts` 的 `heroPendingText`，IR2-E-18）：复述首条 warn（其次 unknown）。
fn hero_pending_text(health: &StatusHealthVM, slots: &[RowSlot]) -> UiText {
    let id = health
        .first_warn
        .as_deref()
        .or(health.first_unknown.as_deref());
    let Some(slot) = id.and_then(|id| slots.iter().find(|slot| slot.id == id)) else {
        return k("status.hero.ok");
    };
    let n = health.warn + health.unknown;
    if n > 1 {
        UiText::plural("status.hero.warnRows", n, row_vars(slot))
    } else {
        UiText::with_vars("status.hero.errRow", row_vars(slot))
    }
}

/// 健康总览结论条（`app.ts` 的 `renderStatusHero`，IR2-E-16）：首启旅程卡展开时，安装目录 / 日志配置 /
/// 卡牌数据三行的错误已在旅程卡上，结论条不再复述；错误全在旅程卡上时只说「就绪 n / 5」、不挂修复按钮。
fn hero(
    health: &StatusHealthVM,
    slots: &[RowSlot],
    hs: &HsVM,
    journey_active: bool,
    journey_ready: i64,
) -> StatusHeroVM {
    let err_ids: Vec<&str> = health
        .rows
        .iter()
        .filter(|row| row.kind == StatusRowKind::Err)
        .map(|row| row.id.as_str())
        .filter(|id| !journey_active || !JOURNEY_ROW_IDS.contains(id))
        .collect();
    let first = if health.err > 0 {
        crate::status_input::pick_first_err(&err_ids)
    } else {
        None
    };
    let first_slot = first.and_then(|id| slots.iter().find(|slot| slot.id == id));
    let lead = if health.err > 0 && first.is_none() {
        UiText::with_vars("status.hero.journey", [("n", num(journey_ready))])
    } else if health.err > 0 {
        hero_err_text(health, first_slot, hs)
    } else {
        hero_pending_text(health, slots)
    };
    StatusHeroVM {
        tone: health.kind,
        lead,
        fixes: first_slot.map(hero_fixes).unwrap_or_default(),
    }
}

/// 今日会话看哪个战棋桶（`ui/sessionStrip.ts` 的 `sessionBgBucket`，IR-B-06）：与悬浮层卡组面板「今日」胶囊
/// 同一份口径（`hm_core::deck_panel::session_bg_bucket`，WASM 批 4 O-01 起单源）。
fn session_bg_bucket(
    session: Option<&SessionRecapVM>,
    game_type: Option<&str>,
) -> Option<SessionBgBucket> {
    hm_core::deck_panel::session_bg_bucket(session, game_type)
}

fn metric(metric: &str, label_key: &str, value: Option<String>) -> StatusSessionMetricVM {
    StatusSessionMetricVM {
        metric: metric.to_string(),
        label_key: label_key.to_string(),
        value,
    }
}

/// 三格 mini 指标（`ui/sessionStrip.ts`）：场均（一位小数）/ 前四率（Duo 前二）/ 第一率。
fn session_metrics(s: &SessionRecapVM, bucket: SessionBgBucket) -> Vec<StatusSessionMetricVM> {
    let duo = bucket == SessionBgBucket::Duo;
    let games = if duo {
        s.bg_duo_games.unwrap_or(0)
    } else {
        s.bg_games
    };
    let rate = |n: Option<i64>| {
        n.filter(|_| games > 0)
            .map(|n| format!("{}%", ((n as f64 / games as f64) * 100.0).round()))
    };
    let avg = if duo {
        s.bg_duo_avg_place
    } else {
        s.bg_avg_place
    };
    vec![
        metric(
            "bgAvg",
            if duo {
                "session.metric.duoAvg"
            } else {
                "session.metric.bgAvg"
            },
            avg.map(|avg| js_to_fixed(avg, 1)),
        ),
        metric(
            "bgTop4",
            if duo {
                "session.metric.duoTop2"
            } else {
                "session.metric.bgTop4"
            },
            rate(if duo { s.bg_duo_top2 } else { s.bg_top4 }),
        ),
        metric(
            "bgTop1",
            if duo {
                "session.metric.duoTop1"
            } else {
                "session.metric.bgTop1"
            },
            rate(if duo { s.bg_duo_top1 } else { s.bg_top1 }),
        ),
    ]
}

/// 今日会话指标条（`ui/sessionStrip.ts` 的 `renderSessionStrip` + `app.ts`，IR-E-12 / IR-H2-04）。
fn session_vm(
    session: Option<&SessionRecapVM>,
    game_type: Option<&str>,
    show_session: bool,
) -> StatusSessionVM {
    let session = if show_session { session } else { None };
    let decided = session.map_or(0, |s| s.wins + s.losses + s.tied);
    let bg_today = session.map_or(0, |s| s.bg_games + s.bg_duo_games.unwrap_or(0));
    let bg_only = session.is_some() && decided == 0 && bg_today > 0;
    let value = session.filter(|_| !bg_only).map(|s| {
        if s.tied > 0 {
            UiText::plural(
                "matches.recordWithTies",
                s.tied,
                [("w", num(s.wins)), ("l", num(s.losses))],
            )
        } else {
            UiText::raw(format!("{}-{}", s.wins, s.losses))
        }
    });
    let sub = if !show_session {
        k("session.off")
    } else if session.is_none() {
        k("matches.empty.none")
    } else if bg_only {
        UiText::plural("session.bgOnlyToday", bg_today, no_vars())
    } else if bg_today > 0 {
        UiText::join(
            vec![
                UiText::plural("session.gamesToday", decided, no_vars()),
                UiText::plural("session.bgGamesExtra", bg_today, no_vars()),
            ],
            " · ",
        )
    } else {
        UiText::plural("session.gamesToday", decided, no_vars())
    };
    let bucket = session_bg_bucket(session, game_type);
    let metrics = match (session, bucket) {
        (Some(s), Some(bucket)) => session_metrics(s, bucket),
        _ => Vec::new(),
    };
    StatusSessionVM {
        value,
        sub,
        bucket,
        metrics,
    }
}

/// 结论条「预览」按钮（`app.ts`，IR2-G-12）：总开关关着时写「启用并预览」。
fn preview_vm(f: StatusFlags, s: &StatusPageSettings) -> StatusPreviewVM {
    let disabled = !f.overlay_enabled;
    let on = s.overlay_preview && !disabled;
    let label_key = if disabled {
        "btn.overlayPreview.enable"
    } else if on {
        "btn.overlayPreview.on"
    } else {
        "btn.overlayPreview.off"
    };
    StatusPreviewVM {
        label_key: label_key.to_string(),
        on,
    }
}

/// 页脚「独占全屏下悬浮层无法显示」（`app.ts`，IR2-G-21）：确认是独占全屏才露出，窗口模式不知道时不提示。
fn footer_tip(hs: &HsVM) -> bool {
    hs.hs_window.as_ref().and_then(|w| w.mode) == Some(HsWindowMode::Fullscreen)
}

/// 「从备份恢复」结论 toast（`app.ts` 的 `maybeToastRestoreNotice`，B4-08 / IR2-E-09）：成功 ok、
/// 延期 / 丢弃 warn 常驻、失败 err；按 `ts` 去重由渲染层做。
fn restore_toast(hs: &HsVM) -> Option<StatusToastVM> {
    let notice = hs.restore_notice.as_ref()?;
    let error = notice
        .error
        .as_ref()
        .map_or_else(|| UiText::raw(""), err_toast_text);
    let vars = |error: UiText| [("n", num(notice.attempts)), ("error", error)];
    let (tone, text, sticky) = match notice.kind {
        RestoreNoticeKind::Applied => (
            StatusTone::Ok,
            UiText::plural(
                "status.restoreNotice.applied",
                notice.files,
                [("error", error)],
            ),
            false,
        ),
        RestoreNoticeKind::Deferred => (
            StatusTone::Warn,
            UiText::with_vars("status.restoreNotice.deferred", vars(error)),
            true,
        ),
        RestoreNoticeKind::Discarded => (
            StatusTone::Warn,
            UiText::with_vars("status.restoreNotice.discarded", vars(error)),
            true,
        ),
        RestoreNoticeKind::Failed => (
            StatusTone::Err,
            UiText::with_vars("status.restoreNotice.failed", vars(error)),
            false,
        ),
    };
    Some(StatusToastVM {
        id: notice.ts,
        tone,
        text,
        sticky,
    })
}

/// 状态页整页（`StatusVM.page`）：行（只下发露出的）、组标题、结论条、会话条、预览按钮、页脚、恢复 toast。
pub(crate) fn status_page_vm(
    input: &StatusInput<'_>,
    extras: &StatusPageExtras<'_>,
    slots: Vec<RowSlot>,
    health: &StatusHealthVM,
    journey_active: bool,
    journey_ready: i64,
) -> StatusPageVM {
    let hero = hero(health, &slots, input.hs, journey_active, journey_ready);
    let groups = health
        .groups
        .iter()
        .map(|g| StatusPageGroupVM {
            group: g.group,
            text: group_text(g.err, g.pending),
        })
        .collect();
    let rows = slots
        .into_iter()
        .filter_map(|slot| {
            let line = slot.line?;
            Some(StatusPageRowVM {
                id: slot.id.to_string(),
                group: slot.group,
                tone: line.tone,
                text: line.text,
                tip_raw: line.tip,
                actions: line.actions,
            })
        })
        .collect();
    StatusPageVM {
        rows,
        groups,
        hero,
        session: session_vm(
            extras.session,
            input.game.game_type.as_deref(),
            extras.settings.show_session,
        ),
        preview: preview_vm(input.flags, extras.settings),
        footer_tip: footer_tip(input.hs),
        restore_toast: restore_toast(input.hs),
    }
}

/// 测试用的文案渲染：与 TS 用例同款「键|变量」写法（`src/test/rendererStatusRows.test.ts` 的 `I18N`）——
/// `t` 恒返回键本身、`fmt` 写 `键|k=v,…`、`fmtPlural` 把 `n` 放在最前；分隔文案键写键本身；本地化数值写
/// `T{ms}` / `C{ms}` / `B{n}`。`missing` 里的键当作字典缺键（走 `fallback`）。
#[cfg(test)]
pub(crate) mod test_render {
    use hm_contract::types::{UiText, UiTextFormat};

    pub(crate) fn render(text: &UiText) -> String {
        render_with(text, &[])
    }

    pub(crate) fn render_with(text: &UiText, missing: &[&str]) -> String {
        if let Some(parts) = &text.parts {
            let sep = text
                .sep_key
                .clone()
                .or_else(|| text.sep.clone())
                .unwrap_or_default();
            return parts
                .iter()
                .map(|part| render_with(part, missing))
                .collect::<Vec<_>>()
                .join(&sep);
        }
        if let Some(key) = &text.key {
            if missing.contains(&key.as_str()) {
                if let Some(fallback) = &text.fallback {
                    return render_with(fallback, missing);
                }
            }
            if text.plural.is_none() && text.vars.is_none() {
                return key.clone();
            }
            let mut vars = Vec::new();
            if let Some(n) = text.plural {
                vars.push(format!("n={n}"));
            }
            for (name, value) in text.vars.iter().flatten() {
                vars.push(format!("{name}={}", render_with(value, missing)));
            }
            return format!("{key}|{}", vars.join(","));
        }
        if let Some(raw) = &text.raw {
            return raw.clone();
        }
        match (text.format, text.num) {
            (Some(UiTextFormat::LocalTime), Some(n)) => format!("T{n}"),
            (Some(UiTextFormat::Clock), Some(n)) => format!("C{n}"),
            (Some(UiTextFormat::Bytes), Some(n)) => format!("B{n}"),
            _ => String::new(),
        }
    }
}

/// TS 用例平移：期望值逐条取自 `src/test/rendererStatusRows.test.ts` / `statusR5Dom.test.ts` /
/// `statusHostIssuesDom.test.ts` / `rendererSessionStrip.test.ts` / `rendererCardsStatus.test.ts`（用例名写明出处），
/// 文案按 [`test_render`] 的「键|变量」写法比对。
#[cfg(test)]
#[path = "status_page_tests.rs"]
mod tests;
