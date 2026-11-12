//! 卡组库「环境卡组」区：按需展开 Firestone 构筑牌表，再导入卡组库。
//!
//! 自用口径：
//! - 只在「云统计」开关打开时向宿主要数据；关着只显示说明，**不发 IPC**（宿主那边同样不出网）；
//! - 区块说明与导入后的卡组备注都写明来源（合规说明只在首启引导、设置信息按钮与「关于」里）；
//! - 不自动加载：打开页面不出网，点「加载」才请求（段位 / 时间窗沿用云统计设置）。
//!
//! 导入走既有 `deck-lib-save`（卡组码解码、职业反查与卡组库上限都在宿主那一套里），成功后强制重载列表。
//!
//! DOM：`#meta-decks-body` 下 `p.hint`（关闭 / 未加载 / 加载中 `[role=status]` / 失败
//! `.hint.err[role=alert]` / 数据行 / 空）、`.matches-filters.meta-decks-toolbar`（格式 / 职业两个下拉 +
//! 「加载」）、`.meta-deck-list`（每套独立展开牌表与导入按钮）。

use std::sync::Arc;

use hm_contract::ipc::{IpcReply, IpcResult};
use hm_contract::types::{MetaDeckVM, MetaDecksVM};
use leptos::prelude::*;
use leptos::task::spawn_local;

use super::model::{
    filter_meta_decks, meta_class_options, meta_class_selected, meta_deck_import_note,
    meta_deck_name, meta_deck_stats_text, meta_row_name, meta_updated_line, MetaFormat, MetaPhase,
};
use super::preview::{is_row_click, DeckPreview};
use super::{
    bump, request_reload, with_lib, with_lib_mut, Env, MetaQuery, MetaQueryArgs, SaveArgs,
    SavePayload, Tick,
};
use crate::app::AppCtx;
use crate::bridge;
use crate::feedback::{toast, ToastKind};
use crate::i18n::Tr;
use crate::pages::{fmt_time, icon, lang_or_default, t_enum};

/// 加载环境卡组：开关关着连 IPC 都不发（双保险，宿主那边也会回 `disabled`）。请求带序号，
/// 换格式重拉时旧格式的回包晚到直接丢弃。
async fn load_meta(ctx: AppCtx) {
    let enabled = ctx
        .state
        .with_untracked(|s| s.as_ref().is_some_and(|s| s.settings.cloud_stats_enabled));
    if !enabled {
        return;
    }
    let (seq, format) = with_lib_mut(|m| (m.meta.begin_load(), m.meta.format));
    bump(Tick::Meta);
    let args = MetaQueryArgs {
        query: MetaQuery {
            format: format.as_str(),
        },
    };
    let res = bridge::cmd_reply_with("get_meta_decks", &args, crate::tree_de::meta_decks).await;
    if let Err(err) = &res {
        bridge::report_error("get-meta-decks", err);
    }
    // 失败原因码（disabled / unavailable / forbidden）不显示，一律「取不到」
    let phase = match res {
        Ok(IpcReply::Data(reply)) if reply.ok => MetaPhase::Ready(Arc::new(reply.data)),
        _ => MetaPhase::Failed,
    };
    if with_lib_mut(|m| m.meta.settle_load(seq, phase)) {
        bump(Tick::Meta);
    }
}

/// 导入一套环境卡组：名称取原型名、标签「环境卡组」、备注如实写来源。
fn import_meta(tr: Tr, deck: &MetaDeckVM, data: &MetaDecksVM, busy: RwSignal<bool>) {
    if busy.get_untracked() {
        return;
    }
    busy.set(true);
    let payload = SavePayload {
        name: meta_deck_name(tr, deck),
        code: deck.deck_code.clone(),
        tags: Some(vec![tr.get("metaDecks.tag")]),
        notes: Some(meta_deck_import_note(tr, deck, data)),
    };
    spawn_local(async move {
        let res: Result<IpcResult, _> = bridge::cmd("deck_lib_save", &SaveArgs { payload }).await;
        if matches!(res, Ok(ref r) if r.ok) {
            toast(ToastKind::Ok, tr.get("metaDecks.imported"));
            // 变更后必须 force 重载；与组卡器保存同走一个入口
            request_reload();
        } else {
            if let Err(err) = &res {
                bridge::report_error("deck-lib-save", err);
            }
            toast(ToastKind::Err, tr.get("metaDecks.importFailed"));
        }
        let _ = busy.try_set(false);
    });
}

fn hint(text: String, class: &'static str, role: Option<&'static str>) -> impl IntoView {
    view! { <p class=class role=role>{text}</p> }
}

/// 工具条：格式 / 职业两个下拉 +「加载」。
fn toolbar(
    env: Env,
    data: Option<&MetaDecksVM>,
    format: MetaFormat,
    klass: &str,
    loading: bool,
) -> impl IntoView {
    let tr = env.tr;
    let ctx = env.ctx;
    let formats = [
        (MetaFormat::Standard, "ft.FT_STANDARD"),
        (MetaFormat::Wild, "ft.FT_WILD"),
    ]
    .into_iter()
    .map(|(f, key)| {
        let value = f.as_str();
        let selected = f == format;
        view! { <option value=value selected=selected>{tr.get(key)}</option> }
    })
    .map(IntoAny::into_any)
    .collect_view();
    let classes = data
        .map(|d| meta_class_options(&d.decks))
        .unwrap_or_default();
    let shown = meta_class_selected(&classes, klass);
    let all_selected = shown.is_empty();
    let class_options = classes
        .into_iter()
        .map(|k| {
            let label = t_enum(tr, "class", Some(k.as_str()));
            let selected = k == shown;
            view! { <option value=k selected=selected>{label}</option> }
        })
        .map(IntoAny::into_any)
        .collect_view();
    // 换格式要重新拉；已加载过的直接按新格式拉，没加载过的只记住选择
    let on_format = move |ev: web_sys::Event| {
        let value = event_target::<web_sys::HtmlSelectElement>(&ev).value();
        let next = MetaFormat::of_value(&value);
        let idle = with_lib_mut(|m| {
            m.meta.format = next;
            matches!(m.meta.phase, MetaPhase::Idle)
        });
        if idle {
            bump(Tick::Meta);
        } else {
            spawn_local(load_meta(ctx));
        }
    };
    // 按职业筛只筛本地，不再出网
    let on_class = move |ev: web_sys::Event| {
        let value = event_target::<web_sys::HtmlSelectElement>(&ev).value();
        with_lib_mut(|m| m.meta.klass = value);
        bump(Tick::Meta);
    };
    view! {
        <div class="matches-filters meta-decks-toolbar">
            <label>
                <span>{tr.get("builder.format")}</span>
                <select data-meta-decks="format" on:change=on_format>
                    {formats}
                </select>
            </label>
            <label>
                <span>{tr.get("metaDecks.class")}</span>
                <select data-meta-decks="class" on:change=on_class>
                    <option value="" selected=all_selected>
                        {tr.get("matches.filter.all")}
                    </option>
                    {class_options}
                </select>
            </label>
            <button
                type="button"
                class="btn secondary"
                data-meta-decks="load"
                disabled=loading
                on:click=move |_| spawn_local(load_meta(ctx))
            >
                {icon("i-refresh", "ic")}
                <span>{tr.get("metaDecks.load")}</span>
            </button>
        </div>
    }
}

fn meta_row(
    env: Env,
    index: usize,
    deck: MetaDeckVM,
    data: Arc<MetaDecksVM>,
    selected: RwSignal<Option<usize>>,
) -> impl IntoView {
    let tr = env.tr;
    let busy = RwSignal::new(false);
    let open = move || selected.get() == Some(index);
    let preview = DeckPreview::new(env.card_gen, deck.deck_code.clone(), open);

    let name = meta_row_name(tr, &deck);
    let title = name.clone();
    let stats = meta_deck_stats_text(tr, &deck);
    let on_import = move |_| import_meta(tr, &deck, &data, busy);
    let panel_id = format!("meta-deck-preview-{index}");
    let toggle = move || {
        selected.update(|current| {
            *current = (*current != Some(index)).then_some(index);
        });
    };
    view! {
        <div class="meta-deck-entry">
            <div class="meta-deck-row" on:click=move |ev| {
                if is_row_click(&ev) {
                    toggle();
                }
            }>
                <button
                    type="button"
                    class="meta-deck-name deck-preview-toggle"
                    title=title
                    data-meta-decks="preview"
                    aria-controls=panel_id.clone()
                    aria-expanded=move || open().to_string()
                    on:click=move |_| toggle()
                >
                    {name}
                </button>
                <span class="meta-deck-stats hint">{stats}</span>
            </div>
            <div class="deck-preview meta-deck-preview" id=panel_id hidden=move || !open()>
                {move || open().then(|| preview.body(tr))}
                <div class="meta-deck-preview-actions" hidden=move || !preview.ready()>
                    <button
                        type="button"
                        class="btn primary"
                        data-meta-decks="import"
                        class:is-loading=move || busy.get()
                        disabled=move || busy.get()
                        on:click=on_import
                    >
                        {icon("i-download", "ic")}
                        <span>{tr.get("metaDecks.import")}</span>
                    </button>
                </div>
            </div>
        </div>
    }
}

/// 已加载：数据行（更新时间 · 段位 · 时间窗 [· 已过期]）+ 按职业筛过的列表（或「空」）。
fn ready_view(env: Env, data: &Arc<MetaDecksVM>, klass: &str, lang: &str) -> AnyView {
    let tr = env.tr;
    let time = fmt_time(
        &lang_or_default(lang),
        data.updated_at.unwrap_or(data.fetched_at),
    );
    let line = hint(meta_updated_line(tr, &time, data), "hint", None);
    let decks = filter_meta_decks(&data.decks, klass);
    if decks.is_empty() {
        let empty = hint(tr.get("metaDecks.empty"), "hint", None);
        return view! {
            {line}
            {empty}
        }
        .into_any();
    }
    let selected = RwSignal::new(None);
    let rows = decks
        .into_iter()
        .enumerate()
        .map(|(index, deck)| meta_row(env, index, deck.clone(), Arc::clone(data), selected))
        .map(IntoAny::into_any)
        .collect_view();
    view! {
        {line}
        <div class="meta-deck-list">{rows}</div>
    }
    .into_any()
}

/// `#meta-decks-body` 的内容：语言 / 开关 / 阶段 / 格式 / 职业任一变了整块重建
/// （matchesRevision 等无关帧字段不触发）。
fn meta_body(env: Env, enabled: bool, lang: &str) -> AnyView {
    let tr = env.tr;
    if !enabled {
        return hint(tr.get("metaDecks.disabled"), "hint", None).into_any();
    }
    let (phase, format, klass) =
        with_lib(|m| (m.meta.phase.clone(), m.meta.format, m.meta.klass.clone()));
    let data = match &phase {
        MetaPhase::Ready(d) => Some(Arc::clone(d)),
        _ => None,
    };
    let loading = matches!(phase, MetaPhase::Loading);
    let bar = toolbar(env, data.as_deref(), format, &klass, loading);
    let rest = match phase {
        MetaPhase::Idle => hint(tr.get("metaDecks.idle"), "hint", None).into_any(),
        MetaPhase::Loading => hint(tr.get("metaDecks.loading"), "hint", Some("status")).into_any(),
        MetaPhase::Failed => hint(tr.get("metaDecks.failed"), "hint err", Some("alert")).into_any(),
        MetaPhase::Ready(d) => ready_view(env, &d, &klass, lang),
    };
    view! {
        {bar}
        {rest}
    }
    .into_any()
}

/// `#meta-decks-section`（区块标题 / 说明静态，正文按状态重建）。
pub(super) fn meta_section(env: Env) -> impl IntoView {
    let tr = env.tr;
    let frame = env.frame;
    let enabled = Memo::new(move |_| frame.with(|f| f.cloud_enabled));
    let lang = Memo::new(move |_| frame.with(|f| f.lang.clone()));
    let body = move || {
        env.ticks.meta.track();
        let lang = lang.get();
        meta_body(env, enabled.get(), &lang)
    };
    view! {
        <section id="meta-decks-section" class="col-12">
            <div class="card">
                <h2 data-i18n="metaDecks.title">{tr.t("metaDecks.title")}</h2>
                <p class="hint" data-i18n="metaDecks.hint">{tr.t("metaDecks.hint")}</p>
                <div id="meta-decks-body">{body}</div>
            </div>
        </section>
    }
}
