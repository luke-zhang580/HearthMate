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

mod errors;
pub(crate) use errors::cn_fallback_err;
pub use errors::{err_text, err_toast_text, user_err, user_err_toast};
use errors::{err_tip, kind_text};

mod game;
pub(crate) use game::hs_path_missing_text;
use game::{
    client_config_line, hs_path_line, hs_path_rejected_code, log_config_line, logs_dir_line,
    overlay_switch_line, process_line, scene_label,
};

mod data;
use data::{
    archetypes_line, cards_line, catchup_line, ingest_line, local_unresolved_line, loops_line,
    pending_matches_line, related_error_text, restore_line, store_line, update_line,
};
pub(crate) use data::{cards_downloading_text, cards_error_text};
#[cfg(test)]
use data::{cards_ready_row, ingest_issue_text, store_issue_text, store_issue_tip};

mod integrations;
use integrations::{
    cloud_line, hs_window_line, http_overlay_failed_line, mem_arena_line, mem_line,
    secret_issue_text, SecretOwner,
};

mod system;
use system::hotkey_line;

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

/// `hsPathAct`（`app.ts`）：被拒 →「重新选择」；未指定 →「手动指定」（深链设置页安装目录行）。
pub(crate) fn hs_path_act(hs: &HsVM) -> StatusActionVM {
    if hs_path_rejected_code(hs).is_some() {
        act(StatusActionKind::RepickHsPath, "act.repick")
    } else {
        go("act.manualPath", "set-hspath")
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

/// 浏览器源 token 重生成（`app.ts`，M-28）。
fn http_token_line(hs: &HsVM) -> Option<Line> {
    flag_on(hs.http_overlay_token_reset).then(|| {
        Line::new(StatusTone::Err, k("status.httpOverlay.tokenReset"))
            .act(go("act.goSettings", "set-http-overlay"))
    })
}

/// 热键设置键 → 设置页那一行的控件 id（`ui/hostIssues.ts` 的 `hotkeyRowId`：`SETTING_ROWS.find(key)?.id`）。
/// 直接查同 crate 的设置页行表 `settings_ui_schema::row_id_of_key`（与 `SETTING_SCHEMA` 同源、表驱动测试对拍 TS，
/// NEW-w2-status-04：设置行改 id 时深链跟着走、不再静默漂移）；登记面外的键回落到「显示 / 隐藏悬浮层」。
/// WP-2C W4 / P4-1：设置页元数据下沉后删掉了 W3 / P3-1 留下的过渡表 `HOTKEY_ROW_IDS`。
#[must_use]
pub fn hotkey_row_id(key: &str) -> &'static str {
    crate::settings_ui_schema::row_id_of_key(key).unwrap_or("set-hotkey")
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
