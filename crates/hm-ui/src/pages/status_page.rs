//! M-01 状态页（`#tab-status`，对照 `src/renderer/index.html` 2253–2569 与 `app.ts` 的 `renderStatus` /
//! `renderStatusHero` / `layoutHeroActions` / `renderSessionMetrics` / `bindStatusEvents`）。
//!
//! 数据全读宿主 `StatusVM.page`（`StatusPageVM`，宿主契约 `impl/r9/reports/w2-host-status.md` §1.3）：每行说哪句、
//! 什么色档、显不显、给什么动作、结论条复述哪行、会话条三格看哪个桶，宿主都判定好了——这里**只排版**，不重判。
//! 渲染层自己做的只有宿主报告 §7 列明的几件：
//! - `st-http-overlay` 就绪时宿主给 info + 空文案（地址带 token、不进广播帧）：这里拉 `get-http-overlay-url`，拉到前
//!   这一行收起，拿到后改写成 ok + 脱敏地址（TS `maybeRefetchHttpOverlayUrl` + `maskedHttpOverlayUrl`）；
//! - 结论条「≤3 颗平铺、溢出不止一颗才进『更多』」与常驻四颗（预览 / 刷新 / 日志 / 诊断）的排版；
//! - 首启卡的会话记忆（`pages::onboarding`）、恢复通知 toast 的去重（`sidebar`）。
//!
//! 页面是首页：页头（标题旁写今天的日期 + 预览）→ `#onboard-card` → `.status-hero`（只在警告 / 出错时出现）→ 当前卡组 +
//! 今日会话（`#status-session-strip`）→ 上一局 + 快捷操作 → 今日会话回顾 → 「系统状态」抬头 → 四个
//! `.st-group`（28 行 `.kv`，DOM 顺序固定，不在 VM 里的行加 `.hidden`；正常时随抬头收起）→ `#status-tip`。
//! 28 行走同一个行组件（[`row_view`]），卡片在 [`home`]。首帧前保持 index.html 的初值（骨架 `.skel`、初始显隐）。
//!
//! 对外接口：[`StatusPage`]（壳的 `Tab::Status` 路由）、[`sidebar_status`]（侧栏健康胶囊 / 就绪进度 + 状态页全局钩子）、
//! [`open_about`]（「关于」对话框：侧栏版本号 / 更新横幅也用）；给 `pages::onboarding` 用的 [`Env`] /
//! [`action_button`] / [`write_setting`] / [`set_ui_mode`]。

mod about;
mod actions;
mod home;
mod model;
mod sidebar;

use hm_contract::ipc::IpcReply;
use hm_contract::types::{
    StatusActionVM, StatusGroup, StatusHealthKind, StatusPageRowVM, StatusPageVM, StatusTone,
    UiText,
};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;
use wasm_bindgen::JsCast;

pub(crate) use self::about::open_about;
pub(crate) use self::actions::{action_button, report_refused, set_ui_mode, write_setting, Env};
// 「打开日志目录」不带按钮 loading 态（壳的「战绩没能保存」toast 动作，C8）
pub(crate) use self::actions::open_logs_dir;
// 浏览器源地址脱敏（设置页主播组同用）
pub(crate) use self::model::masked_http_overlay_url;
pub(crate) use self::sidebar::sidebar_status;

use self::actions::{export_diagnostics, open_logs, refresh_cards, toggle_preview};
use self::model::{HeroSlot, HeroStatic};
use super::matches::MatchesSessionCard;
use super::{icon, lang_or_default, onboarding};
use crate::app::{use_app, AppCtx, Tab};
use crate::bridge;
use crate::i18n::Tr;
use crate::ui_text;

/* ───────────────────────── 行表（index.html 的 DOM 顺序） ───────────────────────── */

/// 一行 `.kv`：外层 id（只有部分行有）、`.v` 的 id（= 宿主 `StatusPageRowVM.id`）、`.k` 的文案键、首帧前是否露出。
struct RowSpec {
    row_id: Option<&'static str>,
    v_id: &'static str,
    key: &'static str,
    shown: bool,
}

const fn row(
    row_id: Option<&'static str>,
    v_id: &'static str,
    key: &'static str,
    shown: bool,
) -> RowSpec {
    RowSpec {
        row_id,
        v_id,
        key,
        shown,
    }
}

static GAME_ROWS: [RowSpec; 7] = [
    row(None, "st-hspath", "status.hsPath", true),
    row(None, "st-logsdir", "status.logsDir", true),
    row(None, "st-process", "status.process", true),
    row(None, "st-scene", "status.scene", true),
    row(None, "st-logconfig", "status.logConfig", true),
    row(
        Some("st-clientconfig-row"),
        "st-clientconfig",
        "status.clientConfig",
        false,
    ),
    row(
        Some("st-overlay-row"),
        "st-overlay",
        "status.overlay",
        false,
    ),
];

static DATA_ROWS: [RowSpec; 11] = [
    row(None, "st-cards", "status.cards", true),
    row(Some("st-update-row"), "st-update", "status.update", false),
    row(Some("st-store-row"), "st-store", "status.storeIssue", false),
    row(
        Some("st-pending-matches-row"),
        "st-pending-matches",
        "status.pendingMatches",
        false,
    ),
    row(Some("st-loops-row"), "st-loops", "status.loops", false),
    row(Some("st-net-row"), "st-net", "status.net", false),
    row(
        Some("st-catchup-row"),
        "st-catchup",
        "status.catchup",
        false,
    ),
    row(
        Some("st-ingest-row"),
        "st-ingest",
        "status.logIngest",
        false,
    ),
    row(
        Some("st-local-unresolved-row"),
        "st-local-unresolved",
        "status.localUnresolved",
        false,
    ),
    row(
        Some("st-restore-row"),
        "st-restore",
        "btn.restoreData",
        false,
    ),
    row(
        Some("st-archetypes-row"),
        "st-archetypes",
        "status.archetypes",
        false,
    ),
];

static INTEGRATION_ROWS: [RowSpec; 8] = [
    row(Some("st-obs-row"), "st-obs", "status.obs", false),
    row(Some("st-twitch-row"), "st-twitch", "status.twitch", false),
    row(
        Some("st-http-overlay-row"),
        HTTP_OVERLAY_ROW,
        "status.httpOverlay",
        false,
    ),
    row(
        Some("st-http-token-row"),
        "st-http-token",
        "status.httpOverlay",
        false,
    ),
    row(Some("st-cloud-row"), "st-cloud", "status.cloudStats", true),
    row(Some("st-mem-row"), "st-mem", "status.memReader", false),
    row(
        Some("st-hswindow-row"),
        "st-hswindow",
        "status.hsWindow",
        false,
    ),
    row(
        Some("st-mem-arena-row"),
        "st-mem-arena",
        "status.memReader.arenaDeckFrames",
        false,
    ),
];

static SYSTEM_ROWS: [RowSpec; 2] = [
    row(Some("st-hotkey-row"), "st-hotkey", "status.hotkey", false),
    row(
        Some("st-autolaunch-row"),
        "st-autolaunch",
        "status.autoLaunch",
        false,
    ),
];

/// 一组 `.st-group`：宿主分组、`data-group`、组标题键、行表。
struct GroupSpec {
    group: StatusGroup,
    attr: &'static str,
    key: &'static str,
    rows: &'static [RowSpec],
}

static GROUPS: [GroupSpec; 4] = [
    GroupSpec {
        group: StatusGroup::Game,
        attr: "game",
        key: "status.group.game",
        rows: &GAME_ROWS,
    },
    GroupSpec {
        group: StatusGroup::Data,
        attr: "data",
        key: "status.group.data",
        rows: &DATA_ROWS,
    },
    GroupSpec {
        group: StatusGroup::Integrations,
        attr: "integrations",
        key: "status.group.integrations",
        rows: &INTEGRATION_ROWS,
    },
    GroupSpec {
        group: StatusGroup::System,
        attr: "system",
        key: "status.group.system",
        rows: &SYSTEM_ROWS,
    },
];

/// 浏览器源一行的 `.v` id（就绪时由渲染层改写成脱敏地址）。
const HTTP_OVERLAY_ROW: &str = "st-http-overlay";

/// 会话条右侧三格：`data-metric`、单人桶标签键（没有桶时的标签，TS `setMetricLabels(false)`）、值的 id。
const SESSION_METRICS: [(&str, &str, &str); 3] = [
    ("bgAvg", "session.metric.bgAvg", "st-session-bgavg"),
    ("bgTop4", "session.metric.bgTop4", "st-session-bgtop4"),
    ("bgTop1", "session.metric.bgTop1", "st-session-bgtop1"),
];

/* ───────────────────────── 帧切片 ───────────────────────── */

/// 整页 VM（按值比较：热帧里别的字段变了不重排本页）。
type PageMemo = Memo<Option<StatusPageVM>>;

/// 一行渲染时要的值（文案已取词插值）。
#[derive(Clone, Debug, PartialEq)]
struct RowModel {
    tone: StatusTone,
    text: String,
    /// `.v` 的悬停全文（含 `tipRaw` 补的原文）
    tip: String,
    actions: Vec<StatusActionVM>,
}

/// 一行的三态：首帧前（index.html 初值）/ 收起 / 露出。
#[derive(Clone, Debug, PartialEq)]
enum RowState {
    Pending,
    Hidden,
    Shown(RowModel),
}

/// 浏览器源就绪、地址还没拉到：宿主给的是 info + 空文案，这一行先收起（同「VM 没给的行」）。
fn awaiting_http_url(row: &StatusPageRowVM, http_url: Option<&str>) -> bool {
    row.id == HTTP_OVERLAY_ROW
        && row.tone == StatusTone::Info
        && row.text == UiText::default()
        && http_url.is_none()
}

fn row_model(tr: Tr, row: &StatusPageRowVM, lang: &str, http_url: Option<&str>) -> RowModel {
    // 就绪时地址拉到后渲染层改写成 ok + 脱敏地址（不计入汇总）
    if let (HTTP_OVERLAY_ROW, StatusTone::Info, Some(url)) = (row.id.as_str(), row.tone, http_url) {
        let text = model::masked_http_overlay_url(url);
        return RowModel {
            tone: StatusTone::Ok,
            tip: text.clone(),
            text,
            actions: row.actions.clone(),
        };
    }
    let text = ui_text::render(tr, &row.text, lang);
    let raw = row
        .tip_raw
        .as_ref()
        .map(|raw| ui_text::render(tr, raw, lang));
    RowModel {
        tone: row.tone,
        tip: model::tip_with_raw(&text, raw.as_deref()),
        text,
        actions: row.actions.clone(),
    }
}

fn skel() -> impl IntoView {
    view! { <span class="skel"></span> }
}

/// OBS 浏览器源地址（拉取式，TS `maybeRefetchHttpOverlayUrl`）：开关 / 就绪 / 端口变了才重拉，序号丢弃乱序旧回包。
/// 设置页主播组的浏览器源地址同用这一份（批 3，w3-ui-settings-core）。
pub(crate) fn http_overlay_url(ctx: AppCtx) -> RwSignal<Option<String>> {
    let url = RwSignal::new(None::<String>);
    let seq = RwSignal::new(0_u64);
    let key = Memo::new(move |_| {
        ctx.state.with(|s| {
            s.as_deref().map(|s| {
                (
                    s.settings.http_overlay_enabled && s.hs.http_overlay_ready == Some(true),
                    s.settings.http_overlay_port,
                )
            })
        })
    });
    Effect::new(move |_| {
        let Some((ready, _port)) = key.get() else {
            return;
        };
        let mine = seq.get_untracked() + 1;
        seq.set(mine);
        if !ready {
            url.set(None);
            return;
        }
        spawn_local(async move {
            let res =
                bridge::cmd_reply::<Value, Option<String>>("get-http-overlay-url", &Value::Null)
                    .await;
            // 页面已卸载（信号已释放）或又换了一轮条件：丢弃
            if seq.try_get_untracked() != Some(mine) {
                return;
            }
            url.set(match res {
                Ok(IpcReply::Data(found)) => found,
                // 失败信封照旧当「无地址」，但落日志（NEW-hmui-b2-01）
                Ok(IpcReply::Failed(refused)) => {
                    report_refused("get-http-overlay-url", refused.error.as_deref());
                    None
                }
                Err(err) => {
                    bridge::report_error("get-http-overlay-url", &err);
                    None
                }
            });
        });
    });
    url
}

/* ───────────────────────── 状态行 ───────────────────────── */

/// 一行 `.kv`（TS `setV`）：值文案 + `.v` 上色（只 warn / err / unknown）+ 行类 + 行首图标 + `.kv-act` 修复动作；
/// 悬停看全文（`data-tip` + `title`）。
fn row_view(
    env: Env,
    spec: &'static RowSpec,
    page: PageMemo,
    ready: Memo<bool>,
    lang: Memo<String>,
    http: RwSignal<Option<String>>,
) -> impl IntoView {
    let tr = env.ctx.tr;
    let state = Memo::new(move |_| {
        let lang = lang.get();
        let url = if spec.v_id == HTTP_OVERLAY_ROW {
            http.get()
        } else {
            None
        };
        page.with(|p| match p {
            None => RowState::Pending,
            Some(p) => match p.rows.iter().find(|r| r.id == spec.v_id) {
                Some(r) if awaiting_http_url(r, url.as_deref()) => RowState::Hidden,
                Some(r) => RowState::Shown(row_model(tr, r, &lang, url.as_deref())),
                None => RowState::Hidden,
            },
        })
    });
    let kv_class = move || {
        state.with(|s| match s {
            RowState::Shown(r) => model::kv_class(r.tone),
            RowState::Pending if spec.shown => "kv",
            RowState::Pending | RowState::Hidden => "kv hidden",
        })
    };
    let icon_href = move || {
        state.with(|s| match s {
            RowState::Shown(r) => model::tone_icon(r.tone),
            _ => "#i-ok-f",
        })
    };
    let v_class = move || {
        state.with(|s| match s {
            RowState::Shown(r) => model::v_class(r.tone),
            _ => "v",
        })
    };
    let tip = move || {
        state.with(|s| match s {
            RowState::Shown(r) if !r.tip.is_empty() => Some(r.tip.clone()),
            _ => None,
        })
    };
    let label = tr.t(spec.key);
    let k = move || {
        if ready.get() {
            label().into_any()
        } else {
            skel().into_any()
        }
    };
    let value = move || {
        state.with(|s| match s {
            RowState::Shown(r) => r.text.clone().into_any(),
            _ => skel().into_any(),
        })
    };
    let acts = move || {
        state
            .with(|s| match s {
                RowState::Shown(r) => r.actions.clone(),
                _ => Vec::new(),
            })
            .into_iter()
            .map(|a| action_button(env, a, "btn ghost", None))
            .map(IntoAny::into_any)
            .collect_view()
    };
    view! {
        <div class=kv_class id=spec.row_id>
            <svg class="ic state" aria-hidden="true">
                <use href=icon_href></use>
            </svg>
            <span class="k" data-i18n=spec.key>{k}</span>
            <span class=v_class id=spec.v_id data-tip=tip title=tip>{value}</span>
            <span class="kv-act">{acts}</span>
        </div>
    }
}

/// 一组 `.st-group`（`h2` 组名 + `.normal` 计数文案 + 行）；「系统状态」收起时整组收起。
fn group_view(
    env: Env,
    g: &'static GroupSpec,
    page: PageMemo,
    ready: Memo<bool>,
    lang: Memo<String>,
    http: RwSignal<Option<String>>,
    open: RwSignal<bool>,
) -> impl IntoView {
    let tr = env.ctx.tr;
    let normal = move || {
        let lang = lang.get();
        page.with(|p| {
            p.as_ref()
                .and_then(|p| p.groups.iter().find(|x| x.group == g.group))
                .map(|x| ui_text::render(tr, &x.text, &lang))
                .unwrap_or_default()
        })
    };
    let rows = g
        .rows
        .iter()
        .map(|spec| row_view(env, spec, page, ready, lang, http))
        .map(IntoAny::into_any)
        .collect_view();
    view! {
        <section class="st-group col-12" class:hidden=move || !open.get() data-group=g.attr>
            <h2>
                <span data-i18n=g.key>{tr.t(g.key)}</span>
                <span class="normal">{normal}</span>
            </h2>
            {rows}
        </section>
    }
}

/* ───────────────────────── 结论条 ───────────────────────── */

/// 页头「预览」按钮（`#btn-preview`）：开关态 / 文案 / 主次样式 / 图标都在按钮内就地更新，点它翻转预览后焦点
/// 留在按钮上。预览开着是次要样式；首帧前（键为空）不出。
fn preview_button(env: Env, on: Memo<bool>, label_key: Memo<String>) -> impl IntoView {
    let tr = env.ctx.tr;
    let label = move || {
        label_key.with(|k| {
            if k.is_empty() {
                String::new()
            } else {
                tr.get(k)
            }
        })
    };
    let pressed = move || {
        label_key.with(|k| (!k.is_empty()).then(|| if on.get() { "true" } else { "false" }))
    };
    let play_icon = move || if on.get() { "#i-eye-off" } else { "#i-play" };
    let busy = env.preview_busy;
    view! {
        <button
            type="button"
            id="btn-preview"
            class="btn"
            class:primary=move || !on.get()
            class:secondary=move || on.get()
            class:hidden=move || label_key.with(String::is_empty)
            class:is-loading=move || busy.get()
            disabled=move || busy.get()
            aria-pressed=pressed
            on:click=move |_| toggle_preview(env)
        >
            <svg class="ic" aria-hidden="true">
                <use href=play_icon></use>
            </svg>
            <span>{label}</span>
        </button>
    }
}

fn static_button(
    env: Env,
    which: HeroStatic,
    logs_busy: RwSignal<bool>,
    in_menu: bool,
) -> impl IntoView {
    let tr = env.ctx.tr;
    let (id, href, key, busy) = match which {
        HeroStatic::Refresh => (
            "btn-refresh-cards",
            "#i-refresh",
            "btn.refreshCards",
            env.refresh_busy,
        ),
        HeroStatic::Logs => ("btn-open-logs", "#i-folder", "btn.openLogs", logs_busy),
        HeroStatic::Diag => (
            "btn-export-diagnostics",
            "#i-download",
            "btn.exportDiagnostics",
            env.diag_busy,
        ),
    };
    let run = move |_| match which {
        HeroStatic::Refresh => refresh_cards(env),
        HeroStatic::Logs => open_logs(tr, logs_busy),
        HeroStatic::Diag => export_diagnostics(env),
    };
    view! {
        <button
            type="button"
            id=id
            class=model::static_class(in_menu)
            class:is-loading=move || busy.get()
            disabled=move || busy.get()
            role=in_menu.then_some("menuitem")
            on:click=run
        >
            <svg class="ic" aria-hidden="true">
                <use href=href></use>
            </svg>
            <span data-i18n=key>{tr.t(key)}</span>
        </button>
    }
}

/// 结论条的一组按钮（平铺的或进「更多」的，排版见 [`model::hero_items`]）。
fn hero_buttons(
    env: Env,
    logs_busy: RwSignal<bool>,
    fixes: &[StatusActionVM],
    inline: bool,
) -> impl IntoView {
    model::hero_items(fixes, inline)
        .into_iter()
        .map(|item| {
            let in_menu = item.in_menu;
            match item.slot {
                HeroSlot::Fix { first, action } => {
                    action_button(env, action, model::fix_class(first, in_menu), Some(in_menu))
                        .into_any()
                }
                HeroSlot::Static(which) => static_button(env, which, logs_busy, in_menu).into_any(),
            }
        })
        .collect_view()
}

/// 「更多」菜单：点完一项即收起（TS `heroMenu` 的 click → `heroMore.open = false`）。
fn close_details(ev: &web_sys::MouseEvent) {
    let details = ev
        .current_target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        .and_then(|el| el.closest("details").ok().flatten());
    if let Some(details) = details {
        let _closed = details.remove_attribute("open");
    }
}

/// `.status-hero`：档位类 + 图标 + 复述文案（单行省略，悬停看全文）+ 按钮行。只在警告 / 出错时出现，
/// 正常时的结论由「系统状态」抬头那一句承担。
fn hero(env: Env, page: PageMemo, lang: Memo<String>) -> impl IntoView {
    let tr = env.ctx.tr;
    let tone = Memo::new(move |_| page.with(|p| p.as_ref().map(|p| p.hero.tone)));
    // 「就绪 n / 5」与侧栏进度条同一口径（含本会话「开过又关掉预览」那一步，NEW-w2-status-03）
    let ready = Memo::new(move |_| {
        env.ctx.state.with(|s| {
            let s = s.as_deref()?;
            let ob = s.status.as_ref()?.onboarding.as_ref()?;
            Some(onboarding::session_ready(
                ob.ready,
                onboarding::preview_step_done(ob),
                s.settings.overlay_preview,
            ))
        })
    });
    let lead = Memo::new(move |_| {
        let lang = lang.get();
        page.with(|p| {
            p.as_ref()
                .map(|p| {
                    let journey = ready
                        .get()
                        .and_then(|n| model::journey_lead(&p.hero.lead, n));
                    ui_text::render(tr, journey.as_ref().unwrap_or(&p.hero.lead), &lang)
                })
                .unwrap_or_default()
        })
    });
    // 按钮行只随修复动作重建
    let fixes = Memo::new(move |_| {
        page.with(|p| p.as_ref().map(|p| p.hero.fixes.clone()).unwrap_or_default())
    });
    // 档位类整串重写，`hidden` 也拼在这一串里，免得被重写冲掉
    let hero_class = move || {
        let kind = tone.get();
        let class = model::hero_class(kind);
        if matches!(kind, Some(StatusHealthKind::Warn | StatusHealthKind::Err)) {
            class.to_owned()
        } else {
            format!("{class} hidden")
        }
    };
    let logs_busy = RwSignal::new(false);
    let lead_tip = move || lead.with(|t| (!t.is_empty()).then(|| t.clone()));
    let more_hidden = move || fixes.with(Vec::is_empty);
    // 菜单不再用时顺手收起（TS `if (!menuUsed) more.open = false`）
    Effect::new(move |_| {
        if more_hidden() {
            if let Some(more) = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.get_element_by_id("status-hero-more"))
            {
                let _closed = more.remove_attribute("open");
            }
        }
    });
    view! {
        <div class=hero_class>
            <svg class="ic lg" aria-hidden="true">
                <use href=move || model::health_icon(tone.get())></use>
            </svg>
            <span class="lead" id="status-hero-lead" data-tip=lead_tip title=lead_tip>
                {move || lead.get()}
            </span>
            <div class="btn-row">
                {move || fixes.with(|f| hero_buttons(env, logs_busy, f, true))}
                // 主动作最多 3 个，其余挪进这里（D2-30 #7）
                <details class="hero-more" class:hidden=more_hidden id="status-hero-more">
                    <summary class="btn ghost" aria-haspopup="menu">
                        {icon("i-more", "ic")}
                        <span data-i18n="status.hero.more">{tr.t("status.hero.more")}</span>
                    </summary>
                    <div class="menu" role="menu" on:click=move |ev| close_details(&ev)>
                        {move || fixes.with(|f| hero_buttons(env, logs_busy, f, false))}
                    </div>
                </details>
            </div>
        </div>
    }
}

/* ───────────────────────── 今日会话指标条 ───────────────────────── */

/// `#status-session-strip`（首页的「今日会话」卡，TS `renderSessionStrip`）：首格 W-L 大数 + 副行；其后三格战棋指标
/// （今天没打战棋时整组收起，Duo 桶换标签）。
fn session_strip(tr: Tr, page: PageMemo, ready: Memo<bool>, lang: Memo<String>) -> impl IntoView {
    let session = Memo::new(move |_| page.with(|p| p.as_ref().map(|p| p.session.clone())));
    let label = tr.t("session.title");
    let k = move || {
        if ready.get() {
            label().into_any()
        } else {
            skel().into_any()
        }
    };
    let value_class = move || {
        session.with(|s| match s {
            Some(s) if s.value.is_none() => "v empty",
            _ => "v",
        })
    };
    let value = move || {
        let lang = lang.get();
        session.with(|s| match s {
            None => skel().into_any(),
            Some(s) => s
                .value
                .as_ref()
                .map(|v| ui_text::render(tr, v, &lang))
                .unwrap_or_default()
                .into_any(),
        })
    };
    let sub = move || {
        let lang = lang.get();
        session.with(|s| {
            s.as_ref()
                .map(|s| ui_text::render(tr, &s.sub, &lang))
                .unwrap_or_default()
        })
    };
    let minis = SESSION_METRICS
        .iter()
        .map(|&(metric, solo_key, value_id)| {
            let cell = move || {
                session.with(|s| {
                    s.as_ref()
                        .and_then(|s| s.metrics.iter().find(|m| m.metric == metric))
                        .map(|m| (m.label_key.clone(), m.value.clone()))
                })
            };
            let hidden = move || session.with(|s| s.as_ref().is_some_and(|s| s.bucket.is_none()));
            let label_key = move || cell().map_or_else(|| solo_key.to_owned(), |(key, _)| key);
            let value = move || cell().and_then(|(_, v)| v);
            view! {
                <div class="metric mini" class:hidden=hidden data-metric=metric>
                    <div class="label" data-i18n=label_key>
                        {move || tr.get(&label_key())}
                    </div>
                    <div
                        class=move || if value().is_some() { "value" } else { "value empty" }
                        id=value_id
                    >
                        {move || value().unwrap_or_default()}
                    </div>
                </div>
            }
        })
        .map(IntoAny::into_any)
        .collect_view();
    view! {
        <div class="card col-5" id="status-session-strip">
            <div class="metric" data-metric="session">
                <div class="kv" id="st-session-row">
                    <span class="k" data-i18n="session.title">{k}</span>
                    <span class=value_class id="st-session">{value}</span>
                </div>
                <div class="sub" id="st-session-sub">{sub}</div>
            </div>
            {minis}
        </div>
    }
}

/// 页脚「独占全屏下悬浮层无法显示」只在宿主确认独占全屏时露出（IR2-G-21）；首帧前收起
fn footer_tip_hidden(page: Option<&StatusPageVM>) -> bool {
    !page.is_some_and(|p| p.footer_tip)
}

/* ───────────────────────── 页面 ───────────────────────── */

/// 首页（`?page=main` 的 `Tab::Status`）。
#[component]
pub fn StatusPage() -> impl IntoView {
    let ctx = use_app();
    let tr = ctx.tr;
    let env = Env::new(ctx);
    let page: PageMemo = Memo::new(move |_| {
        ctx.state.with(|s| {
            s.as_deref()
                .and_then(|s| s.status.as_ref())
                .and_then(|st| st.page.clone())
        })
    });
    let ready = Memo::new(move |_| page.with(Option::is_some));
    let lang = Memo::new(move |_| {
        ctx.state
            .with(|s| lang_or_default(s.as_deref().map_or("", |s| s.lang.as_str())))
    });
    let health = Memo::new(move |_| {
        ctx.state.with(|s| {
            s.as_deref()
                .and_then(|s| s.status.as_ref())
                .map(|st| st.health.clone())
        })
    });
    let kind = Memo::new(move |_| health.with(|h| h.as_ref().map(|h| h.kind)));
    let summary = Memo::new(move |_| {
        health.with(|h| {
            h.as_ref()
                .map(|h| sidebar::pill_text(tr, &h.pill))
                .unwrap_or_default()
        })
    });
    // 首帧前键为空（预览按钮不出）
    let preview = (
        Memo::new(move |_| page.with(|p| p.as_ref().is_some_and(|p| p.preview.on))),
        Memo::new(move |_| {
            page.with(|p| {
                p.as_ref()
                    .map(|p| p.preview.label_key.clone())
                    .unwrap_or_default()
            })
        }),
    );
    let open = home::system_open(kind);
    let last = home::last_match(ctx);
    let http = http_overlay_url(ctx);
    let groups = GROUPS
        .iter()
        .map(|g| group_view(env, g, page, ready, lang, http, open))
        .map(IntoAny::into_any)
        .collect_view();
    let tip_hidden = move || !open.get() || page.with(|p| footer_tip_hidden(p.as_ref()));
    view! {
        <section
            id="tab-status"
            class="tab"
            class:active=move || ctx.tab.with(|t| *t == Tab::Status)
        >
            <div class="page-head">
                <div class="home-title">
                    <h1 data-i18n="status.title">{tr.t("status.title")}</h1>
                    <span class="hint">{move || home::today_text(&lang.get())}</span>
                </div>
                <div class="page-tools">{preview_button(env, preview.0, preview.1)}</div>
            </div>
            // 首启引导完成前始终置顶
            {onboarding::onboard_card(env, lang)}
            {hero(env, page, lang)}
            {home::deck_card(ctx)}
            {session_strip(tr, page, ready, lang)}
            {home::last_card(ctx, last, lang)}
            {home::actions_card(env)}
            <MatchesSessionCard/>
            // 健康明细：正常时收起，异常时自动展开；宽屏两组并列，窄屏保持文档顺序
            {home::system_head(tr, open, kind, summary)}
            {groups}
            <p class="note info col-12" id="status-tip" class:hidden=tip_hidden>
                {icon("i-info-f", "ic")}
                <span data-i18n="status.tip">{tr.t("status.tip")}</span>
            </p>
        </section>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use hm_contract::types::StatusActionKind;

    use super::*;
    use crate::test_support::tr_with;

    /// 行表与宿主 `hm_domain::status_page::row_slots`（WP-2C 下沉）同序同组（28 个 `.v` id，index.html 的 DOM 顺序）
    #[test]
    fn row_table_matches_host_slots() {
        let ids: Vec<(&str, StatusGroup)> = GROUPS
            .iter()
            .flat_map(|g| g.rows.iter().map(move |r| (r.v_id, g.group)))
            .collect();
        let expect = [
            ("st-hspath", StatusGroup::Game),
            ("st-logsdir", StatusGroup::Game),
            ("st-process", StatusGroup::Game),
            ("st-scene", StatusGroup::Game),
            ("st-logconfig", StatusGroup::Game),
            ("st-clientconfig", StatusGroup::Game),
            ("st-overlay", StatusGroup::Game),
            ("st-cards", StatusGroup::Data),
            ("st-update", StatusGroup::Data),
            ("st-store", StatusGroup::Data),
            ("st-pending-matches", StatusGroup::Data),
            ("st-loops", StatusGroup::Data),
            ("st-net", StatusGroup::Data),
            ("st-catchup", StatusGroup::Data),
            ("st-ingest", StatusGroup::Data),
            ("st-local-unresolved", StatusGroup::Data),
            ("st-restore", StatusGroup::Data),
            ("st-archetypes", StatusGroup::Data),
            ("st-obs", StatusGroup::Integrations),
            ("st-twitch", StatusGroup::Integrations),
            ("st-http-overlay", StatusGroup::Integrations),
            ("st-http-token", StatusGroup::Integrations),
            ("st-cloud", StatusGroup::Integrations),
            ("st-mem", StatusGroup::Integrations),
            ("st-hswindow", StatusGroup::Integrations),
            ("st-mem-arena", StatusGroup::Integrations),
            ("st-hotkey", StatusGroup::System),
            ("st-autolaunch", StatusGroup::System),
        ];
        assert_eq!(ids, expect);
        // 外层 id 一律是 `<.v id>-row`；首帧前露出的只有 index.html 里不带 hidden 的七行
        for g in &GROUPS {
            for r in g.rows {
                if let Some(row_id) = r.row_id {
                    assert_eq!(row_id, format!("{}-row", r.v_id));
                }
            }
        }
        let shown: HashSet<&str> = GROUPS
            .iter()
            .flat_map(|g| g.rows.iter().filter(|r| r.shown).map(|r| r.v_id))
            .collect();
        let expect_shown: HashSet<&str> = [
            "st-hspath",
            "st-logsdir",
            "st-process",
            "st-scene",
            "st-logconfig",
            "st-cards",
            "st-cloud",
        ]
        .into_iter()
        .collect();
        assert_eq!(shown, expect_shown);
    }

    #[test]
    fn footer_tip_shows_only_when_host_says_so() {
        assert!(footer_tip_hidden(None), "首帧前收起");
        let mut page = StatusPageVM::default();
        assert!(footer_tip_hidden(Some(&page)));
        page.footer_tip = true;
        assert!(!footer_tip_hidden(Some(&page)));
    }

    fn vm_row(id: &str, tone: StatusTone, text: UiText) -> StatusPageRowVM {
        StatusPageRowVM {
            id: id.to_owned(),
            tone,
            text,
            ..StatusPageRowVM::default()
        }
    }

    /// 浏览器源就绪（info + 空文案）拉到地址前收起、拉到后改写成 ok + 脱敏地址；启动中（info，没在监听就不拉地址）
    /// 与启动失败（err）照宿主文案
    #[test]
    fn http_overlay_row_is_rewritten_only_when_ready() {
        let tr = tr_with(&[
            ("status.httpOverlay.starting", "启动中"),
            (
                "status.httpOverlay.reason.portInUse",
                "端口 {port} 已被占用",
            ),
        ]);
        let ready = vm_row(HTTP_OVERLAY_ROW, StatusTone::Info, UiText::default());
        let url = "http://127.0.0.1:8765/overlay?token=abcdef123456";
        assert!(!awaiting_http_url(&ready, Some(url)));
        let m = row_model(tr, &ready, "zh-CN", Some(url));
        assert_eq!(m.tone, StatusTone::Ok);
        assert_eq!(m.text, "http://127.0.0.1:8765/overlay?token=••••••123456");
        assert_eq!(m.tip, m.text);
        assert!(awaiting_http_url(&ready, None), "地址没拉到先收起");
        let starting = vm_row(
            HTTP_OVERLAY_ROW,
            StatusTone::Info,
            UiText::key("status.httpOverlay.starting"),
        );
        assert!(!awaiting_http_url(&starting, None));
        let m = row_model(tr, &starting, "zh-CN", None);
        assert_eq!((m.tone, m.text.as_str()), (StatusTone::Info, "启动中"));
        let mut failed = vm_row(
            HTTP_OVERLAY_ROW,
            StatusTone::Err,
            UiText::with_vars(
                "status.httpOverlay.reason.portInUse",
                [("port", UiText::raw("9666"))],
            ),
        );
        failed.actions.push(StatusActionVM {
            kind: StatusActionKind::DeepLink,
            label_key: "act.goSettings".to_owned(),
            anchor: Some("set-http-overlay-port".to_owned()),
            message_key: None,
        });
        let m = row_model(tr, &failed, "zh-CN", Some(url));
        assert_eq!(
            (m.tone, m.text.as_str()),
            (StatusTone::Err, "端口 9666 已被占用")
        );
        assert_eq!(m.actions.len(), 1);
    }

    /// TS `tipRaw`：原文进悬停（可见文案已含时不补）
    #[test]
    fn row_tip_appends_raw_diagnostics() {
        let tr = tr_with(&[
            ("logConfig.error", "日志配置写入失败：{err}"),
            ("err.kind.perm", "权限不足"),
        ]);
        let mut row = vm_row(
            "st-logconfig",
            StatusTone::Err,
            UiText::with_vars("logConfig.error", [("err", UiText::key("err.kind.perm"))]),
        );
        row.tip_raw = Some(UiText::raw("EPERM: operation not permitted"));
        let m = row_model(tr, &row, "zh-CN", None);
        assert_eq!(m.text, "日志配置写入失败：权限不足");
        assert_eq!(
            m.tip,
            "日志配置写入失败：权限不足\nEPERM: operation not permitted"
        );
    }
}
