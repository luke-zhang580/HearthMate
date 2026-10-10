//! 主窗状态页结论条 PoC：复刻 `src/renderer/index.html` 的主窗壳（侧栏 / 内容区）与
//! `#tab-status` 页头 + `.status-hero`（§5.2 ②）在 ok / warn 态下 `app.ts` `layoutHeroActions` 摆好之后
//! 的 DOM：常驻三颗按钮在行内，其余三颗进「更多」菜单（`.btn.item[role=menuitem]`）。CSS 零改动。
//!
//! 结论条文案口径同 `app.ts` 的 `renderStatusHero` / `heroErrText`（err → 复述第一条 err 行；
//! 无 err 有 unknown → 复述 unknown 行；否则 warn 计数；否则「一切正常」）。
//!
//! 未覆盖：四组状态行、首启引导、会话条、err 态的修复动作按钮、侧栏健康胶囊、横幅（只留隐藏的致命横幅
//! 骨架）。健康汇总宿主暂无 VM（台账 M-00：TS 扫 DOM 算出），PoC 一律读 `fixtures/status-frame.json`；
//! 有宿主时只从 `get_state` 取字典。

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use leptos::prelude::*;

use serde::{Deserialize, Serialize};

use crate::boot::{Mode, Params, Ready};
use crate::bridge;
use crate::i18n::{I18n, Tr};
use crate::perf::{self, FrameHooks};

/* ───────────────────────── PoC 帧形状 ───────────────────────── */
//
// 健康汇总宿主暂无契约类型（台账 M-00 的 VM 缺口 `StatusVM.health`，w1-host 在补）。PoC 保留自己的
// 样例帧形状；正式状态页（批 2）读宿主 VM。

/// 结论条复述的那一行（对应 TS `app.ts` 的 `ErrRowSummary`：行名 + 短因）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RowSummary {
    row: String,
    reason: String,
}

/// 状态页健康汇总（对应 TS `app.ts` 的 `HealthCounts`）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct HealthVM {
    err: i64,
    warn: i64,
    unknown: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    first_err: Option<RowSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    first_unknown: Option<RowSummary>,
}

/// 状态页 PoC 的样例帧。`sampleErr` 只给帧驱动用：合成帧切到 err 态时复述这一行。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct StatusFrame {
    seq: i64,
    lang: String,
    health: HealthVM,
    #[serde(skip_serializing_if = "Option::is_none")]
    sample_err: Option<RowSummary>,
}

/// `get_state` 回包里 PoC 只取语言与字典（宽松读，其余字段忽略）。
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct DictFrame {
    lang: String,
    i18n: HashMap<String, String>,
}

/// 汇总档位（同 `app.ts` 的 `healthKind`：unknown 与 warn 同档）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Ok,
    Warn,
    Err,
}

fn kind_of(h: &HealthVM) -> Kind {
    if h.err > 0 {
        Kind::Err
    } else if h.warn > 0 || h.unknown > 0 {
        Kind::Warn
    } else {
        Kind::Ok
    }
}

/// 同 `app.ts` 的 `STATE_ICON`。
fn kind_icon(kind: Kind) -> &'static str {
    match kind {
        Kind::Ok => "#i-ok-f",
        Kind::Warn => "#i-warn-f",
        Kind::Err => "#i-err-f",
    }
}

fn row_vars(row: &RowSummary) -> [(&str, &str); 2] {
    [("row", row.row.as_str()), ("reason", row.reason.as_str())]
}

/// 结论条文案（同 `renderStatusHero` + `heroErrText`）。
fn lead_text(tr: Tr, h: &HealthVM) -> String {
    if h.err > 0 {
        return match &h.first_err {
            Some(first) if h.err > 1 => {
                tr.fmt_plural("status.hero.errRows", h.err, &row_vars(first))
            }
            Some(first) => tr.fmt("status.hero.errRow", &row_vars(first)),
            None => tr.t("status.hero.err")(),
        };
    }
    if let Some(unknown) = &h.first_unknown {
        return tr.fmt("status.hero.errRow", &row_vars(unknown));
    }
    if h.warn > 0 {
        return tr.fmt_plural("status.hero.warn", h.warn, &[]);
    }
    tr.t("status.hero.ok")()
}

/// 合成帧：每帧 warn 计数 1..=9 轮转（改一处文案）；每 50 帧在 ok/warn ↔ err 之间切一次
/// （改类名、图标、文案三处）。
struct StatusSim {
    frame: StatusFrame,
    tick: u64,
    json: String,
}

impl StatusSim {
    fn advance(&mut self) {
        self.tick += 1;
        let h = &mut self.frame.health;
        h.warn = (self.tick % 9) as i64 + 1;
        if (self.tick / 50) % 2 == 1 {
            h.err = 1;
            h.first_err = self.frame.sample_err.clone();
        } else {
            h.err = 0;
            h.first_err = None;
        }
        self.frame.seq += 1;
    }
}

fn frame_hooks(
    mode: Mode,
    health: RwSignal<HealthVM>,
    rebuild: RwSignal<u64>,
    sim: Rc<RefCell<Option<StatusSim>>>,
) -> FrameHooks {
    let prepare: Box<dyn FnMut()> = {
        let sim = Rc::clone(&sim);
        Box::new(move || {
            if let Some(s) = sim.borrow_mut().as_mut() {
                s.advance();
                if mode == Mode::Json {
                    s.json = serde_json::to_string(&s.frame).unwrap_or_default();
                }
            }
        })
    };
    let apply: Box<dyn FnMut()> = Box::new(move || {
        let guard = sim.borrow();
        let Some(s) = guard.as_ref() else {
            return;
        };
        match mode {
            Mode::Fine => health.set(s.frame.health.clone()),
            Mode::Json => match serde_json::from_str::<StatusFrame>(&s.json) {
                Ok(frame) => health.set(frame.health),
                Err(err) => leptos::logging::warn!("[hm-ui] 合成帧反序列化失败：{err}"),
            },
            Mode::Rebuild => {
                health.set(s.frame.health.clone());
                rebuild.update(|n| *n += 1);
            }
        }
    });
    FrameHooks { prepare, apply }
}

/// 数据：健康汇总恒读样例帧；字典有宿主时取 `get_state` 回包的 `i18n`，否则读 `locales/<lang>.json`。
fn start_data(
    params: &Params,
    tr: Tr,
    health: RwSignal<HealthVM>,
    sim: Rc<RefCell<Option<StatusSim>>>,
    ready: Rc<Ready>,
) {
    let load_fixture = move || {
        bridge::fetch_text("./fixtures/status-frame.json", move |res| match res {
            Ok(text) => match serde_json::from_str::<StatusFrame>(&text) {
                Ok(frame) => {
                    health.set(frame.health.clone());
                    *sim.borrow_mut() = Some(StatusSim {
                        frame,
                        tick: 0,
                        json: String::new(),
                    });
                    ready.frame_done();
                }
                Err(err) => leptos::logging::warn!("[hm-ui] 样例帧解析失败：{err}"),
            },
            Err(err) => leptos::logging::warn!("[hm-ui] 读取样例帧失败：{err:?}"),
        });
    };
    if params.tauri {
        match bridge::invoke("get_state") {
            Ok(promise) => bridge::on_settle(&promise, move |res| {
                let state = res.ok().and_then(|payload| {
                    let text = bridge::to_json_text(&payload)?;
                    serde_json::from_str::<DictFrame>(&text).ok()
                });
                match state {
                    Some(state) if !state.i18n.is_empty() => {
                        // `<html lang>` 随宿主语言（boot.rs 只按 URL 参数写了缺省；UI10 按 `html[lang^='zh']` 换字体栈）
                        if !state.lang.is_empty() {
                            crate::boot::set_root_attr("lang", &state.lang);
                        }
                        tr.set(I18n::new(state.lang, state.i18n))
                    }
                    _ => leptos::logging::warn!("[hm-ui] get_state 没有带回字典"),
                }
                load_fixture();
            }),
            Err(err) => {
                leptos::logging::warn!("[hm-ui] get_state 失败：{err:?}");
                load_fixture();
            }
        }
        return;
    }
    let lang = params.lang.clone();
    bridge::fetch_text(&format!("./locales/{lang}.json"), move |res| {
        match res.map(|text| serde_json::from_str::<HashMap<String, String>>(&text)) {
            Ok(Ok(dict)) => tr.set(I18n::new(lang, dict)),
            Ok(Err(err)) => leptos::logging::warn!("[hm-ui] 字典解析失败：{err}"),
            Err(err) => leptos::logging::warn!("[hm-ui] 读取字典失败：{err:?}"),
        }
        load_fixture();
    });
}

/// 侧栏导航按钮（同 index.html 的 `.nav-btn`；文案 `data-i18n` 由 TS 回写，这里直接取词）。
fn nav_button(
    tr: Tr,
    tab: &'static str,
    icon: &'static str,
    key: &'static str,
    active: bool,
) -> impl IntoView {
    let class = if active { "nav-btn active" } else { "nav-btn" };
    view! {
        <button
            type="button"
            class=class
            data-tab=tab
            aria-current=active.then_some("page")
        >
            <svg class="ic" aria-hidden="true">
                <use href=icon></use>
            </svg>
            <span data-i18n=key>{tr.t(key)}</span>
        </button>
    }
}

/// 结论条里的一颗按钮：图标 + 文案 `<span data-i18n>`（`in_menu` 时是「更多」菜单项）。
fn hero_button(
    tr: Tr,
    id: &'static str,
    icon: &'static str,
    key: &'static str,
    in_menu: bool,
) -> impl IntoView {
    let class = if in_menu { "btn item" } else { "btn" };
    view! {
        <button
            type="button"
            id=id
            class=class
            role=in_menu.then_some("menuitem")
        >
            <svg class="ic" aria-hidden="true">
                <use href=icon></use>
            </svg>
            <span data-i18n=key>{tr.t(key)}</span>
        </button>
    }
}

/// `.status-hero`：档位类 / 图标 / 文案三处随健康汇总细粒度更新。
fn status_hero(tr: Tr, health: RwSignal<HealthVM>) -> impl IntoView {
    let is = move |kind: Kind| move || health.with(|h| kind_of(h) == kind);
    let icon = move || health.with(|h| kind_icon(kind_of(h)));
    let lead = move || health.with(|h| lead_text(tr, h));
    view! {
        <div
            class="card status-hero col-12"
            class:ok=is(Kind::Ok)
            class:warn=is(Kind::Warn)
            class:err=is(Kind::Err)
        >
            <svg class="ic lg" aria-hidden="true">
                <use href=icon></use>
            </svg>
            <span class="lead" id="status-hero-lead" data-tip=lead title=lead>
                {lead}
            </span>
            <div class="btn-row">
                <button type="button" id="btn-preview" class="btn primary">
                    <svg class="ic" aria-hidden="true">
                        <use href="#i-play"></use>
                    </svg>
                    <span>{tr.t("btn.overlayPreview.off")}</span>
                </button>
                {hero_button(tr, "btn-refresh-cards", "#i-refresh", "btn.refreshCards", false)}
                {hero_button(tr, "btn-open-logs", "#i-folder", "btn.openLogs", false)}
                <details class="hero-more" id="status-hero-more">
                    <summary class="btn ghost" aria-haspopup="menu">
                        <svg class="ic" aria-hidden="true">
                            <use href="#i-more"></use>
                        </svg>
                        <span data-i18n="status.hero.more">{tr.t("status.hero.more")}</span>
                    </summary>
                    <div class="menu" role="menu">
                        {hero_button(tr, "btn-open-backups", "#i-folder", "btn.openBackups", true)}
                        {hero_button(
                            tr,
                            "btn-export-diagnostics",
                            "#i-download",
                            "btn.exportDiagnostics",
                            true,
                        )}
                        {hero_button(tr, "btn-restore-data", "#i-upload", "btn.restoreData", true)}
                    </div>
                </details>
            </div>
        </div>
    }
}

/// 状态页 PoC 页面。
pub fn page(params: Params, ready: Rc<Ready>) -> impl IntoView {
    let tr = Tr::default();
    let health = RwSignal::new(HealthVM::default());
    let rebuild = RwSignal::new(0_u64);
    let sim: Rc<RefCell<Option<StatusSim>>> = Rc::new(RefCell::new(None));
    start_data(&params, tr, health, Rc::clone(&sim), Rc::clone(&ready));
    perf::start(
        &params,
        ready,
        frame_hooks(params.mode, health, rebuild, sim),
    );

    // mode=rebuild：每帧整块重建结论条（对照 TS 现状的整段重写）
    let hero = move || {
        rebuild.track();
        status_hero(tr, health)
    };

    view! {
        <div id="app">
            <aside id="sidebar">
                <div id="logo">
                    <div class="logo-gem">
                        <svg class="ic" aria-hidden="true">
                            <use href="#i-deck"></use>
                        </svg>
                    </div>
                    <span data-i18n="app.title">{tr.t("app.title")}</span>
                </div>
                <nav>
                    {nav_button(tr, "status", "#i-status", "nav.status", true)}
                    {nav_button(tr, "deck", "#i-deck", "nav.deck", false)}
                    {nav_button(tr, "decklib", "#i-library", "nav.decklib", false)}
                    {nav_button(tr, "matches", "#i-matches", "nav.matches", false)}
                    {nav_button(tr, "arena", "#i-arena", "nav.arena", false)}
                    {nav_button(tr, "settings", "#i-settings", "nav.settings", false)}
                </nav>
                <button type="button" id="health-pill" class="health-pill hidden">
                    <svg class="ic" aria-hidden="true">
                        <use href="#i-ok-f"></use>
                    </svg>
                    <span class="txt"></span>
                </button>
                <div class="readiness hidden">
                    <span class="txt"></span>
                    <div class="readiness-bar">
                        <i></i>
                    </div>
                </div>
                <div id="sidebar-footer">
                    <span class="version-wrap">
                        <button
                            type="button"
                            id="version"
                            data-i18n-tip="about.versionTip"
                            data-tip=tr.t("about.versionTip")
                        >
                            "v0.9.0"
                        </button>
                        <button type="button" id="btn-update-dot" class="update-dot hidden"></button>
                    </span>
                    <button
                        type="button"
                        id="btn-lang-quick"
                        class="btn icon xs"
                        data-i18n-aria="a11y.langSwitch"
                        data-i18n-tip="a11y.langSwitch"
                        aria-label=tr.t("a11y.langSwitch")
                        data-tip=tr.t("a11y.langSwitch")
                    >
                        <svg class="ic" aria-hidden="true">
                            <use href="#i-external"></use>
                        </svg>
                    </button>
                </div>
            </aside>
            <main id="content">
                <div id="banner-stack">
                    <div id="fatal-banner" class="fatal-banner hidden" role="alert">
                        <span id="fatal-banner-text"></span>
                        <button type="button" id="fatal-banner-dismiss" class="btn ghost">
                            <svg class="ic" aria-hidden="true">
                                <use href="#i-close"></use>
                            </svg>
                            <span data-i18n="fatal.dismiss">{tr.t("fatal.dismiss")}</span>
                        </button>
                    </div>
                </div>
                <section id="tab-status" class="tab active">
                    <div class="page-head">
                        <h1 data-i18n="status.title">{tr.t("status.title")}</h1>
                        <div class="page-tools"></div>
                    </div>
                    {hero}
                </section>
            </main>
        </div>
    }
}
