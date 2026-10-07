//! 状态页整页的宿主 VM（`StatusVM.page`，WASM 重写批 2；台账 `ir2/raw/C.md` §1.1 M-01）。
//!
//! # 从 `app.ts` 下沉了什么
//!
//! TS 主窗的状态页（`app.ts` 的 `renderStatus` 与它调用的 `ui/statusRows.ts` / `ui/cardsStatus.ts` /
//! `ui/hostIssues.ts` / `ui/sessionStrip.ts` / `ui/rankText.ts` / `ui/errText.ts`）每一行「说哪一句、什么色档、
//! 显不显、给什么修复动作、悬停补什么原文」都是渲染层现算。批 2 起由这里逐行判定：每个 `*_line` 函数的文档
//! 写明 TS 出处（`app.ts` 行号以 cc01af80 为准），文案一律是 [`UiText`]（键 + 变量），渲染层只取词插值。
//!
//! 结论条（`renderStatusHero` / `layoutHeroActions` / `heroErrText` / `heroPendingText`）、组标题计数文案
//! （`groupAttentionText`）、会话条（`renderSessionStrip`）、预览按钮态、页脚提示与「从备份恢复」toast 也在这里。
//!
//! # 与健康汇总同一份判定
//!
//! 侧栏胶囊 / 结论条的计数（[`crate::status::status_health`]，WASM 批 1）由本模块的 [`row_slots`] 派生：
//! 行的档位与显隐只在这里写一次（此前批 1 在 `status.rs` 里另抄了一份只定档位的判定）。[`StatusPageSettings`]
//! 只影响文案与动作，不影响任何行的档位与显隐，所以健康汇总用缺省设置算出的结果与整页一致。
//!
//! # 留在渲染层的
//!
//! - 本地化格式化：时间（`toLocaleString`）、时钟、字节数（[`UiTextFormat`]）；
//! - 浏览器源地址：`get-http-overlay-url` 拉取（地址带 token，不进广播帧）——`#st-http-overlay` 就绪时宿主给
//!   `info` + 「—」，渲染层拉到地址后改写成 `ok` + `maskedHttpOverlayUrl(url)`（两档都不计入汇总）；
//! - 结论条按钮的排版（≤3 颗平铺、溢出不止一颗才进「更多」）、toast 按 `id` 去重的会话记忆。

use std::sync::LazyLock;

use hm_core::types::{
    CardsDbRelatedError, CardsDbStatus, CardsDbVM, CatchupPhase, GameVM, HotkeyFailureReason,
    HotkeyRegisterFailure, HsVM, HsWindowMode, IngestIssue, IngestIssueKind, MemReaderVM,
    RankDetail, RankMedal, RankTier, RestoreNoticeKind, SecretIssueKind, SessionBgBucket,
    SessionRecapVM, StatusActionKind, StatusActionVM, StatusGroup, StatusHealthVM, StatusHeroVM,
    StatusPageGroupVM, StatusPageRowVM, StatusPageVM, StatusPreviewVM, StatusRowKind,
    StatusSessionMetricVM, StatusSessionVM, StatusToastVM, StatusTone, StoreIssue, StoreIssueKind,
    StoreKind, UiMode, UiText, UiTextFormat,
};
use regex::Regex;

use crate::status::{flag_on, text_on, StatusFlags, StatusInput};

/* ───────────────────────────── 输入 ───────────────────────────── */

/// 状态页 / 首启引导要读、[`StatusFlags`] 里没有的设置。只影响文案与动作，**不影响**任何行的档位与显隐
/// （健康汇总因此可以用 [`Default`] 算）。帧装配的壳层段在 `Ctx` 锁内抄一份（微秒级）。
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
    pub fn from_settings(settings: &crate::settings::SettingsStore) -> Self {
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
        // ── 游戏 ──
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
            Some(Line::new(
                StatusTone::Info,
                scene_label(hs.scene.as_deref()),
            )),
        ),
        slot(
            "st-logconfig",
            Game,
            "status.logConfig",
            Some(log_config_line(hs, s)),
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

/// 「反复出现请导出诊断包反馈」一类行的动作（`app.ts:2392-2395` 的 `DIAGNOSTICS_ACT`）。
fn diagnostics_act() -> StatusActionVM {
    act(StatusActionKind::ExportDiagnostics, "btn.exportDiagnostics")
}

fn local_time(ms: i64) -> UiText {
    UiText::localized(UiTextFormat::LocalTime, ms as f64)
}

/// JS `String.prototype.trim`（多认一个 U+FEFF，`char::is_whitespace` 不含它）。
pub(crate) fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

/// TS `tipRaw(sel, raw)` 的「原文」半边（`app.ts:153-160`）：去掉首尾空白，空串不补。是否已含在 `.v` 文案里
/// 由渲染层在取词后判断（`StatusPageRowVM.tipRaw` 的口径）。
fn tip_of(raw: Option<&str>) -> Option<UiText> {
    raw.map(js_trim).filter(|t| !t.is_empty()).map(UiText::raw)
}

/// JS `Number.prototype.toFixed(1)`：按**精确十进制展开**四舍五入、恰好一半时取大的那个（Rust 的 `{:.1}` 在恰好
/// 一半时取偶数，`3.25` 会写成 `3.2`，JS 写 `3.3`）。只用于有限的小数（场均名次 / MB 数）。
pub(crate) fn js_fixed1(x: f64) -> String {
    if !x.is_finite() {
        return if x.is_nan() {
            "NaN".to_string()
        } else if x > 0.0 {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    // 双精度的精确十进制展开：对本用途的量级（< 2^53）60 位小数足够把全部有效位写出来
    let exact = format!("{:.60}", x.abs());
    let (int_part, frac) = exact.split_once('.').unwrap_or((exact.as_str(), ""));
    let mut digits = frac.chars().map(|c| c.to_digit(10).unwrap_or(0));
    let first = digits.next().unwrap_or(0);
    let second = digits.next().unwrap_or(0);
    let mut tenths = int_part.parse::<u128>().unwrap_or(0) * 10 + u128::from(first);
    if second >= 5 {
        tenths += 1;
    }
    let text = format!("{}.{}", tenths / 10, tenths % 10);
    // 规范：x < 0 时先记负号再按 −x 算（`(-0.04).toFixed(1)` 是 "-0.0"）
    if x < 0.0 {
        format!("-{text}")
    } else {
        text
    }
}

/// 字节 → MB（一位小数，`app.ts:1417-1419` 的 `mbText`）。
fn mb_text(bytes: i64) -> String {
    js_fixed1(bytes.max(0) as f64 / (1024.0 * 1024.0))
}

/* ───────────────────────────── 宿主错误原文 → 短因（`ui/errText.ts`） ───────────────────────────── */

fn compile(pattern: &str) -> Regex {
    Regex::new(pattern).expect("状态页短因正则（编译期常量）")
}

/// `ERR_KINDS`（`errText.ts:19-42`）：按顺序匹配，超时排在网络之前。JS 的 `\b` 是 ASCII 词界，这里写 `(?-u:\b)`。
static ERR_KINDS: LazyLock<[(Regex, &'static str); 6]> = LazyLock::new(|| {
    [
        (
            compile(
                r"(?i)(?-u:\b)EPERM(?-u:\b)|(?-u:\b)EACCES(?-u:\b)|permission denied|access is denied|operation not permitted|拒绝访问",
            ),
            "err.kind.perm",
        ),
        (
            compile(
                r"(?i)(?-u:\b)EBUSY(?-u:\b)|resource busy|being used by another process|另一个程序正在使用",
            ),
            "err.kind.busy",
        ),
        (
            compile(
                r"(?i)(?-u:\b)ENOSPC(?-u:\b)|disk full|no space left|not enough space|磁盘空间不足",
            ),
            "err.kind.disk",
        ),
        (
            compile(r"(?i)(?-u:\b)ETIMEDOUT(?-u:\b)|timed? ?out(?-u:\b)"),
            "err.kind.timeout",
        ),
        (
            compile(
                r"(?i)getaddrinfo|(?-u:\b)ENOTFOUND(?-u:\b)|(?-u:\b)EAI_AGAIN(?-u:\b)|(?-u:\b)ECONNREFUSED(?-u:\b)|(?-u:\b)ECONNRESET(?-u:\b)|(?-u:\b)ENETUNREACH(?-u:\b)|(?-u:\b)EHOSTUNREACH(?-u:\b)|dns error|connection refused|network is unreachable|failed to connect|error sending request",
            ),
            "err.kind.net",
        ),
        (
            compile(
                r"(?i)(?-u:\b)ENOENT(?-u:\b)|no such file|cannot find the (?:file|path)|系统找不到",
            ),
            "err.kind.missing",
        ),
    ]
});

/// `SYSTEM_ERROR_SHAPE`（`errText.ts:45`）：`EXXXX:` 错误码，或带 Windows 路径（盘符 / UNC）。区分大小写。
static SYSTEM_ERROR_SHAPE: LazyLock<Regex> =
    LazyLock::new(|| compile(r"(?-u:\b)E[A-Z]{3,}(?-u:\b):|(?-u:\b)[A-Za-z]:\\|\\\\"));

/// `CN_FALLBACK_KINDS`（`errText.ts:66-70`）。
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

/// `HTTP_SHORT_CODE`（`errText.ts:73`；JS 的 `\d` 只认 ASCII 数字）。
static HTTP_SHORT_CODE: LazyLock<Regex> = LazyLock::new(|| compile(r"^HTTP [0-9]{3}$"));

static ASCII_PRINTABLE: LazyLock<Regex> = LazyLock::new(|| compile(r"^[\x20-\x7E]+$"));

/// `userErrText`（`errText.ts:57-63`）：认得出的换成短因键，认不出但像系统错误串的换成 `err.kind.other`，
/// 其余原样（去首尾空白）。
pub(crate) fn user_err(raw: &str) -> UiText {
    let text = js_trim(raw);
    if text.is_empty() {
        return UiText::raw("");
    }
    if let Some((_, key)) = ERR_KINDS.iter().find(|(re, _)| re.is_match(text)) {
        return k(key);
    }
    if SYSTEM_ERROR_SHAPE.is_match(text) {
        k("err.kind.other")
    } else {
        UiText::raw(text)
    }
}

/// 宿主错误串「有值」时的短因（TS 先换短因再判真值：只剩空白即视为没有，`app.ts:1611`）。
fn shown_err(raw: Option<&str>) -> Option<UiText> {
    raw.filter(|e| !js_trim(e).is_empty()).map(user_err)
}

/// `cnFallbackErrText`（`errText.ts:84-93`）：国服兜底失败的宿主英文 Display → 短因。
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

/// `#st-hspath`（`app.ts:1585-1591`）：`hs.hsPath ?? hsPathMissingText()`，有值 ok、否则 err + `hsPathAct()`。
fn hs_path_line(hs: &HsVM, s: &StatusPageSettings) -> Line {
    match hs.hs_path.as_deref() {
        Some(path) if !path.is_empty() => Line::new(StatusTone::Ok, UiText::raw(path)),
        // 空串：`??` 不回退，照写空串（JS 语义），档位按假值 err
        Some(path) => Line::new(StatusTone::Err, UiText::raw(path)).act(hs_path_act(hs)),
        None => Line::new(StatusTone::Err, hs_path_missing_text(hs, s)).act(hs_path_act(hs)),
    }
}

/// `hsPathRejectedCode`（`app.ts:211-214`）：只在确实没找到炉石时算数。
fn hs_path_rejected_code(hs: &HsVM) -> Option<&str> {
    if text_on(hs.hs_path.as_deref()) {
        return None;
    }
    hs.hs_path_rejected.as_deref().filter(|c| !c.is_empty())
}

/// `hsPathMissingText` + `hsPathRejectedText`（`app.ts:217-231`）：被拒说原因并复述设置里那条路径，否则「未找到」。
pub(crate) fn hs_path_missing_text(hs: &HsVM, s: &StatusPageSettings) -> UiText {
    match hs_path_rejected_code(hs) {
        None => k("status.notFound"),
        Some(code) => {
            let key = match code {
                "shape" => "status.hsPathRejected.shape",
                "missing" => "status.hsPathRejected.missing",
                _ => "status.hsPathRejected.notHs",
            };
            UiText::with_vars(key, [("path", UiText::raw(s.hs_path.as_str()))])
        }
    }
}

/// `hsPathAct`（`app.ts:234-238`）：被拒 →「重新选择」；未指定 →「手动指定」（深链设置页安装目录行）。
pub(crate) fn hs_path_act(hs: &HsVM) -> StatusActionVM {
    if hs_path_rejected_code(hs).is_some() {
        act(StatusActionKind::RepickHsPath, "act.repick")
    } else {
        go("act.manualPath", "set-hspath")
    }
}

/// `#st-logsdir`（`app.ts:1592`）。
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

/// `#st-process`（`app.ts:1593-1602` + `shared/overlay/panel.ts:337-340` 的 `statusProcessKind`）。
fn process_line(hs: &HsVM) -> Line {
    if flag_on(hs.process_detection_error) && !hs.process_running {
        Line::new(StatusTone::Err, k("status.processError"))
    } else if hs.process_running {
        Line::new(StatusTone::Ok, k("status.running"))
    } else {
        Line::new(StatusTone::Info, k("status.notRunning"))
    }
}

/// `sceneLabel`（`app.ts:163-167` + `panel.ts:71-73` 的 `sceneI18nKey`）：缺省 `misc.unknown`；字典里没有
/// `scene.<raw>` 时回退「未知场景（{raw}）」。
fn scene_label(raw: Option<&str>) -> UiText {
    match raw.filter(|r| !r.is_empty()) {
        None => k("misc.unknown"),
        Some(raw) => k(&format!("scene.{raw}")).or_missing(UiText::with_vars(
            "scene.unknown",
            [("raw", UiText::raw(raw))],
        )),
    }
}

/// 日志配置行（`app.ts:1288-1311` 的 `renderLogConfigRow`，F2-01）。
fn log_config_line(hs: &HsVM, s: &StatusPageSettings) -> Line {
    if let Some(err) = hs.log_config_error.as_deref().filter(|e| !e.is_empty()) {
        return Line::new(
            StatusTone::Err,
            UiText::with_vars("logConfig.error", [("err", user_err(err))]),
        )
        .act(act(StatusActionKind::Recheck, "act.retry"))
        .act(act(StatusActionKind::CopyLogConfig, "act.copyConfig"))
        .tip(tip_of(Some(err)));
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

/// 悬浮层开关 / 锁定行（`app.ts:1334-1354` 的 `renderOverlaySwitchRow`，F2-02）。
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

/// `#st-cards`（`app.ts:1607-1630`）：就绪走 [`cards_ready_row`]，下载中 info，失败 err +「重试」，未开始 info。
fn cards_line(db: &CardsDbVM) -> Line {
    match db.status {
        CardsDbStatus::Ready => {
            let (text, tone, refresh) = cards_ready_row(db);
            let line = Line::new(tone, text).tip(tip_of(db.error.as_deref()));
            if refresh {
                line.act(act(StatusActionKind::RefreshCards, "act.refreshNow"))
            } else {
                line
            }
        }
        CardsDbStatus::Downloading => Line::new(StatusTone::Info, cards_downloading_text(db)),
        CardsDbStatus::Error => Line::new(
            StatusTone::Err,
            UiText::with_vars(
                "cards.error",
                [("err", user_err(db.error.as_deref().unwrap_or("?")))],
            ),
        )
        .act(act(StatusActionKind::RefreshCards, "act.retry"))
        .tip(tip_of(db.error.as_deref())),
        CardsDbStatus::Idle => Line::new(StatusTone::Info, k("cards.idle")),
    }
}

/// 卡库就绪时的状态行（`ui/cardsStatus.ts:189-233` 的 `cardsReadyRow`，IR-C-09 ③ / IR-E-13 / IR2-E-18）：
/// 文案、档位、要不要「立即刷新」。原因先换成短因（`app.ts:1611`）。
fn cards_ready_row(db: &CardsDbVM) -> (UiText, StatusTone, bool) {
    let err = shown_err(db.error.as_deref());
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
        let vars = |err: Option<UiText>| {
            let mut vars = vec![
                ("count", num(db.count)),
                ("game", num(game)),
                ("cards", db.build.map_or_else(|| UiText::raw("?"), num)),
            ];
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

/// 卡库下载在途（`ui/cardsStatus.ts:143-162` 的 `cardsDownloadingText`）：真实字节 + 可算时的百分比。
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

/// `#st-update`（`app.ts:1746-1754`）：有新版本才露出，info。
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

/// `#st-store`（`app.ts:1856-1873`）：各条按 `list.sepClause` 连起来，err +「打开备份目录」；原文进悬停。
fn store_line(hs: &HsVM) -> Option<Line> {
    let issues = hs.store_issues.as_deref().filter(|v| !v.is_empty())?;
    let details: Vec<&str> = issues
        .iter()
        .filter_map(|issue| issue.detail.as_deref())
        .filter(|d| !d.is_empty())
        .collect();
    let joined = details.join("\n");
    Some(
        Line::new(
            StatusTone::Err,
            UiText::join_key(
                issues.iter().map(store_issue_text).collect(),
                "list.sepClause",
            ),
        )
        .act(act(StatusActionKind::OpenBackups, "act.openBackup"))
        .tip(tip_of(Some(joined.as_str()))),
    )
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

/// `storeIssueText`（`app.ts:1450-1476`）。
fn store_issue_text(issue: &StoreIssue) -> UiText {
    let detail = issue.detail.as_deref().unwrap_or("");
    let mut vars = vec![
        (
            "store",
            k(&format!("status.store.{}", store_kind_name(issue.store))),
        ),
        ("backup", UiText::raw(issue.backup.as_deref().unwrap_or(""))),
        ("dropped", num(issue.dropped.unwrap_or(0))),
        ("total", num(issue.total.unwrap_or(0))),
        ("detail", user_err(detail)),
    ];
    // IR-C-06：用户可编辑的配置文件不是 UTF-8——已有损读入，不是拒写
    if let Some(file) = detail.strip_prefix("invalid-utf8:") {
        vars.push(("file", UiText::raw(js_trim(file))));
        return UiText::with_vars("status.storeIssue.invalidUtf8", vars);
    }
    let key = match issue.kind {
        StoreIssueKind::Corrupt if !text_on(issue.backup.as_deref()) => {
            "status.storeIssue.corruptNoBackup"
        }
        StoreIssueKind::Corrupt if issue.dropped.is_some() => "status.storeIssue.corruptElements",
        StoreIssueKind::Corrupt => "status.storeIssue.corrupt",
        // B4-01：归档读失败不拒写，只是「含归档」的视图暂缺归档记录
        StoreIssueKind::ReadError if detail.starts_with("archive:") => {
            "status.storeIssue.archiveReadError"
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

/// `#st-pending-matches`（`app.ts:1832-1853`，T-02）：有挂起才露出；永久失败 / spill 异常 err，其余 warn。
fn pending_matches_line(hs: &HsVM) -> Option<Line> {
    let p = hs.pending_match_writes.as_ref()?;
    let detail = UiText::with_vars(
        "status.pendingMatchesDetail",
        [("retrying", num(p.retrying)), ("failed", num(p.failed))],
    );
    let spill = p.spill_error.as_deref().filter(|e| !e.is_empty());
    let text = match spill {
        Some(err) => UiText::join(
            vec![
                detail,
                UiText::with_vars("status.pendingMatchesSpillError", [("err", user_err(err))]),
            ],
            "; ",
        ),
        None => detail,
    };
    let tone = if p.failed != 0 || spill.is_some() {
        StatusTone::Err
    } else {
        StatusTone::Warn
    };
    Some(
        Line::new(tone, text)
            .act(act(StatusActionKind::OpenDataDir, "act.openDataDir"))
            .tip(tip_of(p.spill_error.as_deref())),
    )
}

/// `#st-loops`（`ui/statusRows.ts:112-127` 的 `renderLoopHealthRow`，AR-05；动作 `app.ts:1815-1820`）。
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

/// 衍生关系失败的诊断串（`app.ts:1381-1387`）：原文 + 有页码时的尾注。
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

/// 网络行（`app.ts:1376-1414` 的 `renderNetRow` + `ui/statusRows.ts:154-188` 的 `renderNetHealthRow`，IR2-G-02）：
/// 离线快照 / 国服兜底不可用 / 衍生关系 · 云统计 · 更新检查失败合成一行，一律 warn；宿主原文只进悬停。
fn net_line(input: &StatusInput<'_>) -> Option<Line> {
    let hs = input.hs;
    let net = hs.net_health.as_ref();
    let slow = net.is_some_and(|n| n.slow);
    let cn = net
        .and_then(|n| n.cn_fallback_error.as_deref())
        .filter(|e| !e.is_empty());
    let related = input
        .cards_db
        .related_error
        .as_ref()
        .filter(|e| !e.message.is_empty() || e.page.is_some());
    // `cloudStatusDegraded(enabled, cloud?.degraded)`（`panel.ts:342-344`）
    let cloud = input.flags.cloud_stats_enabled && input.cloud_degraded;
    let update_err = hs.update_check_error.as_deref().filter(|e| !e.is_empty());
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
        parts.push(k("status.net.slow"));
    }
    if let Some(err) = cn {
        parts.push(UiText::with_vars(
            "status.net.cnFallbackUnavailable",
            [("err", cn_fallback_err(err))],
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
    if let Some(err) = cn {
        tips.push(UiText::raw(err));
    }
    if let Some(e) = related {
        tips.push(related_error_text(e));
    }
    if let Some(err) = update_err {
        tips.push(UiText::raw(err));
    }
    Some(line.tip((!tips.is_empty()).then(|| UiText::join(tips, "\n"))))
}

/// 冷启动追赶进度（`app.ts:1426-1447` 的 `renderCatchupRow`，C2-08）：过程提示，info。
fn catchup_line(hs: &HsVM) -> Option<Line> {
    let c = hs.catchup.as_ref()?;
    let total = c.bytes_total.max(0);
    let pct = if total > 0 {
        ((c.bytes_done as f64 / total as f64) * 100.0)
            .floor()
            .min(100.0)
    } else {
        0.0
    };
    let phase = match c.phase {
        CatchupPhase::Scan => "status.catchup.scan",
        CatchupPhase::Replay => "status.catchup.replay",
    };
    Some(Line::new(
        StatusTone::Info,
        UiText::with_vars(
            "status.catchup.progress",
            [
                ("phase", k(phase)),
                ("done", UiText::raw(mb_text(c.bytes_done))),
                ("total", UiText::raw(mb_text(total))),
                ("pct", UiText::raw(pct.to_string())),
            ],
        ),
    ))
}

/// 一条日志摄入故障（`ui/hostIssues.ts:247-262` 的 `ingestIssueText`）：五句都带计数，走复数。
fn ingest_issue_text(issue: &IngestIssue) -> UiText {
    let key = match issue.kind {
        IngestIssueKind::CatchupSkipped => "status.ingest.catchupSkipped",
        IngestIssueKind::ReadFailing => "status.ingest.readFailing",
        IngestIssueKind::ParseErrors => "status.ingest.parseErrors",
        IngestIssueKind::PowerSilent => "status.ingest.powerSilent",
        IngestIssueKind::ArenaDropped => "status.ingest.arenaDropped",
    };
    UiText::plural(
        key,
        issue.n,
        [("file", UiText::raw(issue.file.as_deref().unwrap_or("")))],
    )
}

/// 日志摄入行（`app.ts:1803-1811` + `ui/hostIssues.ts:268-284` 的 `ingestText` / `ingestTip`，IR-E-05）。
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

/// 本地玩家未识别（`app.ts:1669-1680`，L-23）：unknown +「了解原因」。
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

/// 「从备份恢复」结论行（`ui/statusRows.ts:203-223` 的 `renderRestoreRow`，IR2-E-09；动作 `app.ts:1823-1826`）：
/// 延期 / 丢弃 warn、失败 err；成功只 toast 不占行。行上的 `{error}` 是原文（与 TS 同，toast 才换短因）。
fn restore_line(hs: &HsVM) -> Option<Line> {
    let notice = hs
        .restore_notice
        .as_ref()
        .filter(|n| n.kind != RestoreNoticeKind::Applied)?;
    let vars = [
        ("n", num(notice.attempts)),
        ("error", UiText::raw(notice.error.as_deref().unwrap_or(""))),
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
            .act(act(StatusActionKind::OpenBackups, "act.openBackup")),
    )
}

/// 原型库行（`ui/statusRows.ts:87-106` 的 `renderArchetypesRow`，D12；动作 `app.ts:1892-1901`）：过期才露出，
/// 补丁号缺省写「—」。
fn archetypes_line(input: &StatusInput<'_>) -> Option<Line> {
    input.archetypes_stale.then(|| {
        Line::new(
            StatusTone::Warn,
            UiText::with_vars(
                "status.archetypes.stale",
                [("p", UiText::raw(input.archetypes_patch.unwrap_or("—")))],
            ),
        )
        .act(act(StatusActionKind::OpenAbout, "act.about"))
    })
}

/* ───────────────────────────── 集成组 ───────────────────────────── */

fn secret_issue_text(issue: SecretIssueKind, prefix: &str) -> UiText {
    let suffix = match issue {
        SecretIssueKind::ElectronCiphertext => "electronCiphertext",
        SecretIssueKind::Missing => "missing",
        SecretIssueKind::BackendError => "backendError",
    };
    k(&format!("{prefix}.{suffix}"))
}

/// OBS 行（`app.ts:1632-1666`；动作 `obsRowAct` :1361-1369，IR-D-06 / IR2-G-14）。
fn obs_line(hs: &HsVM, f: StatusFlags) -> Option<Line> {
    if !f.obs_enabled {
        return None;
    }
    let auth = text_on(hs.obs_auth_error.as_deref());
    let remote = flag_on(hs.obs_remote_blocked);
    let foreign = flag_on(hs.obs_foreign_recording);
    let connected = flag_on(hs.obs_connected);
    let text = match hs.obs_secret_issue {
        Some(issue) => secret_issue_text(issue, "status.obsSecretIssue"),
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

/// Twitch 行（`app.ts:1699-1725`，IR-D-06 / IR2-G-14）。
fn twitch_line(hs: &HsVM, f: StatusFlags) -> Option<Line> {
    if !f.twitch_enabled {
        return None;
    }
    let auth = hs.twitch_auth_error.as_deref().filter(|e| !e.is_empty());
    let connected = flag_on(hs.twitch_connected);
    let text = match (hs.twitch_secret_issue, auth) {
        (Some(issue), _) => secret_issue_text(issue, "status.twitchSecretIssue"),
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

/// 浏览器源行（`app.ts:1727-1744`）：启动失败 err（多半端口被占，去端口那一行）；就绪时地址由渲染层拉取，
/// 宿主给拉取中的占位（info +「—」，见模块头）。
fn http_overlay_line(hs: &HsVM, f: StatusFlags) -> Option<Line> {
    if !f.http_overlay_enabled {
        return None;
    }
    Some(if flag_on(hs.http_overlay_ready) {
        Line::new(StatusTone::Info, UiText::raw("—"))
    } else {
        Line::new(StatusTone::Err, k("status.httpOverlay.failed"))
            .act(go("act.goSettings", "set-http-overlay-port"))
    })
}

/// 浏览器源 token 重生成（`app.ts:1787-1797`，M-28）。
fn http_token_line(hs: &HsVM) -> Option<Line> {
    flag_on(hs.http_overlay_token_reset).then(|| {
        Line::new(StatusTone::Err, k("status.httpOverlay.tokenReset"))
            .act(go("act.goSettings", "set-http-overlay"))
    })
}

/// 云端数据行（`app.ts:1875-1889` + `ui/statusRows.ts:57-81` 的 `renderCloudStatsRow`，D-04 / IR2-G-02）：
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
    // `cloudStatusClock`（`panel.ts:347-355`）：源自报 > 0 优先，否则本地抓取 > 0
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

/// 侧车读到的 SceneMgr.Mode 编号 → `scene.*` 后缀（`app.ts:173-190` 的 `MEM_SCENE_NAMES`）；认不出的不上屏。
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

/// 单个段位（`ui/rankText.ts:355-360` 的 `rankText`）：`钻石 5` / `传说 #1234`；可读段位口径复用
/// w2-host-matches 的 [`hm_data::matches::record::rank_label`]（= TS `rankMedalParts`，IR2-C-01）。
fn rank_text(medal: &RankMedal) -> Option<UiText> {
    let label = hm_data::matches::record::rank_label(medal)?;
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

/// 标准 / 狂野两档（`ui/rankText.ts:363-374` 的 `rankDetailText`）：`标准 钻石 5 / 狂野 传说 #1234`。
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

/// 内存行里的战棋分（`ui/sessionStrip.ts:121-133` 的 `memBgRatingText`，IR-B-06）：Duo 局读 Duo 分，其余读单人分。
fn mem_bg_rating_text(mr: &MemReaderVM, game_type: Option<&str>) -> Option<UiText> {
    if hm_core::game_type::is_battlegrounds_duo(game_type) {
        mr.bg_duos_rating
            .map(|n| UiText::with_vars("status.memReader.bgDuosRating", [("n", num(n))]))
    } else {
        mr.bg_rating
            .map(|n| UiText::with_vars("status.memReader.bgRating", [("n", num(n))]))
    }
}

/// 内存侧车行（`app.ts:1903-1972`；IR-H-10 / F2-10 / IR-H2-07 / IR2-G-02 / IR2-G-21）：未读到 / 出错 / 权限被拒 /
/// 未附加 warn +「重试」；附加正常时告警短因排在段位之前，偏移可疑给「关于」。
fn mem_line(input: &StatusInput<'_>) -> Option<Line> {
    if !input.flags.memory_reader_enabled {
        return None;
    }
    let retry = || act(StatusActionKind::RetryMemoryReader, "act.retry");
    let Some(mr) = input.hs.mem_reader.as_ref() else {
        return Some(Line::new(StatusTone::Warn, k("status.memReader.pending")).act(retry()));
    };
    if let Some(err) = mr.error.as_deref().filter(|e| !e.is_empty()) {
        // 宿主给的是英文诊断常量：正文按 i18n 说，原文进悬停
        return Some(
            Line::new(StatusTone::Warn, k("status.memReader.sidecarError"))
                .act(retry())
                .tip(Some(UiText::raw(err))),
        );
    }
    if flag_on(mr.access_denied) {
        return Some(Line::new(StatusTone::Warn, k("status.memReader.accessDenied")).act(retry()));
    }
    if !mr.attached {
        return Some(Line::new(StatusTone::Warn, k("status.memReader.detached")).act(retry()));
    }
    Some(mem_attached_line(input.hs, mr, input.game))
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
            [("scene", scene_label(Some(name)))],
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

/// 窗口模式 → 文案键（`app.ts:193-205` 的 `hsWindowModeKey`）。
fn hs_window_mode_key(mode: Option<HsWindowMode>) -> &'static str {
    match mode {
        Some(HsWindowMode::Windowed) => "status.hsWindow.mode.windowed",
        Some(HsWindowMode::Borderless) => "status.hsWindow.mode.borderless",
        Some(HsWindowMode::Fullscreen) => "status.hsWindow.mode.fullscreen",
        Some(HsWindowMode::Unknown) | None => "status.hsWindow.mode.unknown",
    }
}

/// 窗口模式的线上原值（悬停 `mode=…`，缺省 `?`）。
fn hs_window_mode_name(mode: Option<HsWindowMode>) -> &'static str {
    match mode {
        Some(HsWindowMode::Windowed) => "windowed",
        Some(HsWindowMode::Borderless) => "borderless",
        Some(HsWindowMode::Fullscreen) => "fullscreen",
        Some(HsWindowMode::Unknown) => "unknown",
        None => "?",
    }
}

/// 跟窗行（`app.ts:1974-1998`，M2 / O4 / IR-H2-07）。
fn hs_window_line(input: &StatusInput<'_>) -> Option<Line> {
    let f = input.flags;
    let win = input.hs.hs_window.as_ref();
    if !(f.overlay_enabled && (win.is_some() || f.memory_reader_enabled)) {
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
    let text = UiText::with_vars(
        "status.hsWindow.tracking",
        [
            ("mode", k(hs_window_mode_key(win.mode))),
            ("w", UiText::raw(win.client.width.to_string())),
            ("h", UiText::raw(win.client.height.to_string())),
        ],
    );
    Some(
        Line::new(StatusTone::Ok, text).tip(Some(UiText::raw(format!(
            "mode={}",
            hs_window_mode_name(win.mode)
        )))),
    )
}

/// 侧车牌集帧计数（`app.ts:2005-2018` + `arenaDeckFrameStatsText` :2037-2043，IR2-G-21）：只在专家模式、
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

/// 热键设置键 → 设置页那一行的控件 id（`ui/hostIssues.ts:301-303` 的 `hotkeyRowId`，表取自 `settingsMeta.ts`
/// 的 `SETTING_ROWS`）；登记面外的键回落到「显示 / 隐藏悬浮层」。
const HOTKEY_ROWS: [(&str, &str); 7] = [
    ("hotkeyToggleOverlay", "set-hotkey"),
    ("hotkeyToggleLock", "set-hotkey-lock"),
    ("hotkeyPanelDeck", "set-hotkey-panel-deck"),
    ("hotkeyPanelOpp", "set-hotkey-panel-opp"),
    ("hotkeyPanelBg", "set-hotkey-panel-bg"),
    ("hotkeyPanelArena", "set-hotkey-panel-arena"),
    ("hotkeyNextDeck", "set-hotkey-next-deck"),
];

fn hotkey_row_id(key: &str) -> &'static str {
    HOTKEY_ROWS
        .iter()
        .find(|(k, _)| *k == key)
        .map_or("set-hotkey", |(_, id)| *id)
}

/// 注册失败的热键清单（`ui/hostIssues.ts:290-298` 的 `hotkeyFailuresOf`）：旧宿主只给 `hotkeyRegisterError` 时
/// 退化成「显示 / 隐藏悬浮层」那一条。
fn hotkey_failures_of(hs: &HsVM) -> Vec<HotkeyRegisterFailure> {
    if let Some(failures) = hs
        .hotkey_register_failures
        .as_ref()
        .filter(|f| !f.is_empty())
    {
        return failures.clone();
    }
    hs.hotkey_register_error
        .as_deref()
        .filter(|e| !e.is_empty())
        .map(|accel| {
            vec![HotkeyRegisterFailure {
                key: "hotkeyToggleOverlay".to_string(),
                accel: accel.to_string(),
                ..HotkeyRegisterFailure::default()
            }]
        })
        .unwrap_or_default()
}

/// 热键行正文（`ui/hostIssues.ts:320-329` 的 `hotkeyStatusText`，IR2-J-12）：系统拒绝的与本应用内重复的分开说。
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

/// 热键行（`app.ts:1756-1774`，D4 / IR-E-08）：失败才露出，err +「去设置」深链到第一个失败的那一行。
fn hotkey_line(hs: &HsVM) -> Option<Line> {
    let failures = hotkey_failures_of(hs);
    let anchor = hotkey_row_id(&failures.first()?.key);
    Some(
        Line::new(StatusTone::Err, hotkey_status_text(&failures)).act(go("act.goSettings", anchor)),
    )
}

/// 开机自启行（`app.ts:1775-1785`）。
fn autolaunch_line(hs: &HsVM) -> Option<Line> {
    hs.auto_launch_error
        .as_deref()
        .filter(|e| !e.is_empty())
        .map(|_| {
            Line::new(StatusTone::Err, k("status.autoLaunchFailed"))
                .act(go("act.goSettings", "set-autolaunch"))
        })
}

/* ───────────────────────────── 结论条 / 组标题 / 会话条 ───────────────────────────── */

/// 组标题计数（`app.ts:608-614` 的 `groupAttentionText`，IR2-E-18）：错误与待处理分开说。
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

/// 首启旅程卡第 1–3 步逐条列出的状态行（`app.ts:709`）。
const JOURNEY_ROW_IDS: [&str; 3] = ["st-hspath", "st-logconfig", "st-cards"];

/// err 行 → 「去设置」落到哪一行（`app.ts:765-775` 的 `ERR_SETTING_ANCHOR`，IR2-E-27）。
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

/// 结论条复述 err 行时的修复动作（`app.ts:792-809` 的 `layoutHeroActions` 前半）：行上的动作 + 登记了设置行时补
/// 「去设置」。去重口径照 TS（IR2-E-16）：行上已有文案是「去设置」的动作，或带同一锚点的动作——TS 只在
/// 「手动指定」（`hsPathAct`，`app.ts:237`）上写 `anchor`，所以「同锚点」只认它。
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

/// err 态的结论条文案（`app.ts:675-683` 的 `heroErrText`，F2-03 / IR-H2-08）。
fn hero_err_text(health: &StatusHealthVM, first: Option<&RowSlot>, hs: &HsVM) -> UiText {
    let Some(slot) =
        first.filter(|slot| slot.id != "st-hspath" || crate::status::hs_path_rejected(hs))
    else {
        return k("status.hero.err");
    };
    if health.err > 1 {
        UiText::plural("status.hero.errRows", health.err, row_vars(slot))
    } else {
        UiText::with_vars("status.hero.errRow", row_vars(slot))
    }
}

/// 没有 err 时的结论条文案（`app.ts:689-695` 的 `heroPendingText`，IR2-E-18）：复述首条 warn（其次 unknown）。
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

/// 健康总览结论条（`app.ts:724-746` 的 `renderStatusHero`，IR2-E-16）：首启旅程卡展开时，安装目录 / 日志配置 /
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
        crate::status::pick_first_err(&err_ids)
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

/// 今日会话看哪个战棋桶（`ui/sessionStrip.ts:50-60` 的 `sessionBgBucket`，IR-B-06）。
fn session_bg_bucket(
    session: Option<&SessionRecapVM>,
    game_type: Option<&str>,
) -> Option<SessionBgBucket> {
    let session = session?;
    let solo = session.bg_games;
    let duo = session.bg_duo_games.unwrap_or(0);
    if duo > 0 && hm_core::game_type::is_battlegrounds_duo(game_type) {
        return Some(SessionBgBucket::Duo);
    }
    if solo > 0 {
        return Some(SessionBgBucket::Solo);
    }
    (duo > 0).then_some(SessionBgBucket::Duo)
}

fn metric(metric: &str, label_key: &str, value: Option<String>) -> StatusSessionMetricVM {
    StatusSessionMetricVM {
        metric: metric.to_string(),
        label_key: label_key.to_string(),
        value,
    }
}

/// 三格 mini 指标（`ui/sessionStrip.ts:101-114`）：场均（一位小数）/ 前四率（Duo 前二）/ 第一率。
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
            avg.map(js_fixed1),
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

/// 今日会话指标条（`ui/sessionStrip.ts:68-115` 的 `renderSessionStrip` + `app.ts:836-845`，IR-E-12 / IR-H2-04）。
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

/// 结论条「预览」按钮（`app.ts:1682-1697`，IR2-G-12）：总开关关着时写「启用并预览」。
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

/// 页脚「独占全屏下悬浮层无法显示」（`app.ts:1999-2004`，IR2-G-21）：窗口模式未知或确为独占全屏才露出。
fn footer_tip(hs: &HsVM) -> bool {
    !matches!(
        hs.hs_window.as_ref().and_then(|w| w.mode),
        Some(HsWindowMode::Windowed | HsWindowMode::Borderless)
    )
}

/// 「从备份恢复」结论 toast（`app.ts:1483-1505` 的 `maybeToastRestoreNotice`，B4-08 / IR2-E-09）：成功 ok、
/// 延期 / 丢弃 warn 常驻、失败 err；按 `ts` 去重由渲染层做。
fn restore_toast(hs: &HsVM) -> Option<StatusToastVM> {
    let notice = hs.restore_notice.as_ref()?;
    let error = user_err(notice.error.as_deref().unwrap_or(""));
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
