//! 页头 IO（对照 `appMatches/io.ts`：导出 CSV / 分享图 / `#matches-io-msg` 行内提示；备份 / 恢复按
//! IR2-G-05 只在设置页）、范围说明 `#matches-scope`（`syncMatchesScopeNote`，IR-E-09）与页顶加载失败横幅
//! `#matches-load-error`（IR2-E-08）。
//!
//! 按钮可用性照 `app.ts` 的 `syncActionButtons`：导出要有已加载记录；分享图只画摘要（全量口径，IR2-A-01），
//! 摘要就绪前禁用。分享图本体是 M-10 的 [`build_share_image`]（批 1 交付，这里接上按钮）。

use crate::app::MainMatchSummary as MatchSummary;
use hm_contract::ipc::{IpcErrorCode, IpcSavedPath};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Serialize;
use wasm_bindgen::JsCast;

use super::fetch;
use super::metrics::bg_games;
use super::store::{load_failed, sto, IoKind, MatchView};
use super::{finish_export, Env, MatchQuery};
use crate::bridge::{self, BridgeError};
use crate::feedback::{toast, ToastKind};
use crate::i18n::Tr;
use crate::pages::icon;
use crate::pages::share::build_share_image;

/// 分享图 data URL 的前缀与体积守卫（与 TS 桥 `saveShareImage` 同口径：坏数据不占一次 IPC）。
const SHARE_PREFIX: &str = "data:image/png;base64,";
const SHARE_MAX_CHARS: usize = 12 * 1024 * 1024;

/// `export-matches-csv` 的 `opts`（TS `{ filter, includeArchived, preserveRealNames }`）。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CsvOpts {
    filter: MatchQuery,
    include_archived: bool,
    preserve_real_names: bool,
}

#[derive(Serialize)]
struct CsvArgs {
    opts: CsvOpts,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ShareArgs {
    data_url: String,
}

/// 结果双写：`#matches-io-msg` 行内（详细路径留在页面上）+ toast（§4.3 四通道）。
fn announce(kind: IoKind, line: String, toast_text: String) {
    let toast_kind = match kind {
        IoKind::Ok => ToastKind::Ok,
        IoKind::Err => ToastKind::Err,
        IoKind::Info => ToastKind::Info,
    };
    sto(|s| s.io_msg.set(Some((kind, line))));
    toast(toast_kind, toast_text);
}

/// 存盘类结果（CSV / 分享图共用）：成功写带路径的一行 + 成功 toast；取消 info；其余失败。
fn announce_saved(
    env: Env,
    res: Result<IpcSavedPath, BridgeError>,
    command: &str,
    keys: SavedKeys,
) {
    let dict = env.tr.now();
    match res {
        Ok(IpcSavedPath {
            ok: true,
            path: Some(path),
            ..
        }) => announce(
            IoKind::Ok,
            dict.format(keys.ok, &[("path", path.as_str())]),
            dict.text(keys.toast_ok),
        ),
        Ok(reply) if reply.error.as_deref() == Some("cancel") => {
            let text = dict.text(keys.cancel);
            announce(IoKind::Info, text.clone(), text);
        }
        Ok(_) => {
            let text = dict.text(keys.err);
            announce(IoKind::Err, text.clone(), text);
        }
        Err(err) => {
            bridge::report_error(command, &err);
            let text = dict.text(keys.err);
            announce(IoKind::Err, text.clone(), text);
        }
    }
}

/// 一组存盘文案键。
#[derive(Clone, Copy)]
struct SavedKeys {
    ok: &'static str,
    toast_ok: &'static str,
    cancel: &'static str,
    err: &'static str,
}

/// 导出 CSV：导出的就是页面上看到的那一份（筛选 + 统计范围，D4）。
async fn export_csv(env: Env) {
    let (filter, include_archived, preserve) = sto(|s| {
        (
            s.query.get_untracked(),
            s.include_archived.get_untracked(),
            s.preserve_names.get_untracked(),
        )
    });
    // 带筛选时换一条文案：否则「导出了 12 行」看着像丢数据
    let ok_key = if filter.any_active() {
        "matches.export.okFiltered"
    } else {
        "matches.export.ok"
    };
    let args = CsvArgs {
        opts: CsvOpts {
            filter,
            include_archived,
            preserve_real_names: preserve,
        },
    };
    let res = bridge::cmd_with("export-matches-csv", &args, crate::tree_de::saved_path).await;
    announce_saved(
        env,
        res,
        "export-matches-csv",
        SavedKeys {
            ok: ok_key,
            toast_ok: "toast.exported",
            cancel: "matches.export.cancel",
            err: "matches.export.err",
        },
    );
}

/// 分享图：画摘要、落盘（`save-share-image` 回 `IpcSavedPath`）。
async fn share_image(env: Env, summary: &MatchSummary, lang: &str) {
    let data_url = build_share_image(summary, env.tr, lang).unwrap_or_default();
    let res = if data_url.starts_with(SHARE_PREFIX) && data_url.len() <= SHARE_MAX_CHARS {
        let args = ShareArgs { data_url };
        bridge::cmd_with("save-share-image", &args, crate::tree_de::saved_path).await
    } else {
        Ok(IpcSavedPath::failure(IpcErrorCode::BadData))
    };
    // 宿主落盘后再写剪贴板；只有写剪贴板失败时回包才带 `error: "clipboard"`（落盘仍算成功）
    let ok = if matches!(&res, Ok(r) if r.ok && r.error.as_deref() != Some("clipboard")) {
        "matches.share.okCopied"
    } else {
        "matches.share.ok"
    };
    announce_saved(
        env,
        res,
        "save-share-image",
        SavedKeys {
            ok,
            toast_ok: "toast.shared",
            cancel: "matches.share.cancel",
            err: "matches.share.err",
        },
    );
}

fn export_button(env: Env) -> impl IntoView {
    let tr = env.tr;
    let busy = RwSignal::new(false);
    let disabled = move || busy.get() || sto(|s| s.rows.with(|r| r.is_empty()));
    let on_click = move |ev: web_sys::MouseEvent| {
        if busy.get_untracked() {
            return;
        }
        let trigger = ev
            .current_target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok());
        busy.set(true);
        spawn_local(async move {
            export_csv(env).await;
            finish_export(busy, trigger);
        });
    };
    view! {
        <button
            type="button"
            id="btn-export-csv"
            class="btn secondary"
            class:is-loading=move || busy.get()
            disabled=disabled
            data-i18n-tip="btn.exportCsv"
            data-tip=tr.t("btn.exportCsv")
            data-tip-when-iconic=""
            on:click=on_click
        >
            {icon("i-download", "ic")}
            <span data-i18n="btn.exportCsv">{tr.t("btn.exportCsv")}</span>
        </button>
    }
}

fn share_button(env: Env) -> impl IntoView {
    let tr = env.tr;
    let busy = RwSignal::new(false);
    let disabled = move || {
        busy.get() || env.m.summary.with(Option::is_none) || sto(|s| s.rows.with(|r| r.is_empty()))
    };
    let on_click = move |ev: web_sys::MouseEvent| {
        if busy.get_untracked() {
            return;
        }
        // IR2-A-01：摘要未到时按钮本就禁用，这里再兜一次
        let Some(summary) = env.m.summary.get_untracked() else {
            return;
        };
        let lang = env.lang.get_untracked();
        let trigger = ev
            .current_target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok());
        busy.set(true);
        spawn_local(async move {
            share_image(env, &summary, &lang).await;
            finish_export(busy, trigger);
        });
    };
    view! {
        <button
            type="button"
            id="btn-share-image"
            class="btn secondary"
            class:is-loading=move || busy.get()
            disabled=disabled
            data-i18n-tip="matches.shareImage"
            data-tip=tr.t("matches.shareImage")
            data-tip-when-iconic=""
            on:click=on_click
        >
            {icon("i-share", "ic")}
            <span data-i18n="matches.shareImage">{tr.t("matches.shareImage")}</span>
        </button>
    }
}

/// `#matches-io-msg`（`setIoMsg`）：16px 状态图标 + 文字，成功与失败视觉必不同；完整文本进 tooltip
/// （长路径在 56px 定高页头里单行省略，IR-E2-04）。
fn io_msg() -> impl IntoView {
    move || match sto(|s| s.io_msg.get()) {
        None => view! { <span id="matches-io-msg" class="hint"></span> }.into_any(),
        Some((kind, text)) => {
            let (class, ic) = match kind {
                IoKind::Ok => ("form-msg ok", "i-ok-f"),
                IoKind::Err => ("form-msg err", "i-err-f"),
                IoKind::Info => ("form-msg info", "i-info-f"),
            };
            let tip = text.clone();
            view! {
                <span id="matches-io-msg" class=class data-tip=tip.clone() title=tip>
                    {icon(ic, "ic sm f")}
                    <span>{text}</span>
                </span>
            }
            .into_any()
        }
    }
}

/// `#matches-views`：三个视图的分段切换。筛选三者共用；切走的视图隐藏，一次只显示一个。
fn view_tabs(tr: Tr) -> impl IntoView {
    const VIEWS: [(MatchView, &str, &str); 3] = [
        (MatchView::Games, "games", "matches.view.games"),
        (MatchView::Stats, "stats", "matches.view.stats"),
        (MatchView::Bg, "bg", "matches.view.bg"),
    ];
    let tabs = VIEWS
        .into_iter()
        .map(|(v, name, key)| {
            let on = move || sto(|s| s.view.get()) == v;
            let pick = move |_| {
                sto(|s| {
                    if s.view.get_untracked() != v {
                        s.view.set(v);
                    }
                });
            };
            view! {
                <button
                    type="button"
                    role="tab"
                    data-view=name
                    class:on=on
                    aria-selected=move || on().to_string()
                    on:click=pick
                >
                    <span data-i18n=key>{tr.t(key)}</span>
                </button>
            }
        })
        .collect_view();
    view! { <div id="matches-views" class="seg matches-views" role="tablist">{tabs}</div> }
}

/// 统计 / 战棋视图在当前范围里没有可算的局时的一行说明（统计只算构筑局，战棋只算战棋局）。
pub(super) fn view_empty(env: Env, view: MatchView) -> impl IntoView {
    let key = if view == MatchView::Bg {
        "matches.view.bgEmpty"
    } else {
        "matches.view.statsEmpty"
    };
    let empty = move || {
        env.m.summary.with(|s| {
            s.as_deref().is_some_and(|s| match view {
                MatchView::Bg => bg_games(s) == 0,
                _ => s.total == 0,
            })
        })
    };
    view! {
        <p class="note info col-12 matches-view-empty" class:hidden=move || !empty()>
            {icon("i-info-f", "ic")}
            <span data-i18n=key>{env.tr.t(key)}</span>
        </p>
    }
}

/// `.page-head`：标题 + 视图切换 + 页头工具（保留真实名称 / 导出 CSV / 分享图 / 行内提示）。
pub(super) fn page_head(env: Env) -> impl IntoView {
    let tr = env.tr;
    let on_preserve = move |ev: web_sys::Event| {
        let on = event_target_checked(&ev);
        sto(|s| s.preserve_names.set(on));
    };
    view! {
        <div class="page-head">
            <h1 data-i18n="matches.title">{tr.t("matches.title")}</h1>
            {view_tabs(tr)}
            <div class="page-tools">
                <label class="fb-check-row matches-export-names">
                    <input
                        id="matches-preserve-real-names"
                        type="checkbox"
                        prop:checked=move || sto(|s| s.preserve_names.get())
                        on:change=on_preserve
                    />
                    // TS index.html 里 input 与 span 之间的换行缩进是一个行内空白（≈3.6px 间隙，
                    // `.page-tools .fb-check-row` 是 flex 项、内部为行内格式化上下文）；
                    // view! 不保留源码空白，显式写一个 " " 文本节点（w-d2b D-1）
                    " "
                    <span data-i18n="matches.preserveRealNames">
                        {tr.t("matches.preserveRealNames")}
                    </span>
                </label>
                {export_button(env)}
                {share_button(env)}
                {io_msg()}
            </div>
        </div>
    }
}

/// `#matches-scope`：勾上「含归档」后胜率 / 筛选 / 导出 / 分享都含归档，说明随之换键（IR-E-09）。
pub(super) fn scope_note(env: Env) -> impl IntoView {
    let key = move || {
        if env.m.include_archived.get() {
            "stats.archivedScopeHint"
        } else {
            "stats.activeScopeHint"
        }
    };
    view! {
        <p id="matches-scope" class="note info col-12">
            {icon("i-info-f", "ic")}
            <span data-i18n=key>{move || env.tr.get(key())}</span>
        </p>
    }
}

/// `#matches-load-error`：首页拉取失败且手上没有记录——页顶出错误与「重试」（IR2-E-08）。
pub(super) fn load_error_banner(env: Env) -> impl IntoView {
    let tr = env.tr;
    view! {
        <div
            id="matches-load-error"
            class="banner err col-12"
            class:hidden=move || !load_failed()
            role="alert"
        >
            {icon("i-err-f", "ic")}
            <span class="txt" data-i18n="matches.empty.loadFailed">
                {tr.t("matches.empty.loadFailed")}
            </span>
            <button
                type="button"
                id="btn-matches-load-retry"
                class="btn secondary"
                on:click=move |_| fetch::retry_now(env.ctx)
            >
                {icon("i-refresh", "ic")}
                <span data-i18n="act.retry">{tr.t("act.retry")}</span>
            </button>
        </div>
    }
}
