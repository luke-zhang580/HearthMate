//! 卡组库一行（TS `rebuildDeckLibList` 的循环体）与行上动作：使用 / 复制 / 分析 / 编辑 / 删除。
//!
//! DOM：
//! `.decklib-item[.is-expanded] > .decklib-klass-bar.klass-tile[data-klass] + .decklib-body >`
//! `.decklib-head(.decklib-name / .decklib-klass / .decklib-record / .decklib-actions)`
//! `+ [.deck-analysis] + [.decklib-edit-form]`；`.decklib-actions` = 「使用」主按钮 +
//! `details.decklib-more > summary + .menu[role=menu] > 4 × button.item`。
//!
//! 与 TS 的差别：TS 任一处变了就整表重建（再靠 `data-focus-key` 找回焦点）；这里每行的战绩格 / 展开态 /
//! 分析面板 / 编辑表单各自订阅，只重画变了的那一块，编辑中的输入框不会被战绩回包打断。

use hm_contract::ipc::IpcResult;
use hm_contract::types::{DeckRunes, UiText};
use leptos::prelude::*;
use leptos::task::spawn_local;

use super::dom;
use super::model::{
    analysis_key, import_err_key, klass_attr, name_tip, rarity_sub, record_model, rune_chips,
    stats_key, type_breakdown, DeckRow, DraftField, EditDraft, PanelState, RecordBody, RecordModel,
};
use super::{
    bump, fail, reload, retry_stats, set_msg, with_lib, with_lib_mut, Env, IdArgs, TextArgs, Tick,
    UpdateArgs, UpdatePatch, UpdatePayload,
};
use crate::app::MainDeckAnalysis as DeckAnalysis;
use crate::bridge;
use crate::feedback::{confirm, toast, ConfirmSpec, ToastKind};
use crate::i18n::Tr;
use crate::pages::analysis_cache::{self, Part};
use crate::pages::{curve_chart, icon, metric, note, t_enum, tip_kv_attrs, MetricModel, NoteTone};

/* ───────────────────────── 行上动作 ───────────────────────── */

/// 「使用」：导入为当前卡组（三个「导入为当前卡组」入口同一套反馈，IR2-G-08）。
fn use_deck(tr: Tr, code: String) {
    spawn_local(async move {
        let res: Result<IpcResult, _> = bridge::cmd("import_deck", &TextArgs { text: code }).await;
        match res {
            Ok(r) if r.ok => {
                let text = tr.get("decklib.used");
                set_msg(true, text.clone());
                toast(ToastKind::Ok, text);
            }
            Ok(r) => fail(tr.get(import_err_key(r.error.as_deref()))),
            Err(err) => {
                bridge::report_error("import-deck", &err);
                fail(tr.get("deck.import.err"));
            }
        }
    });
}

/// 「复制卡组码」：复制失败是剪贴板的事，不报「保存失败」（IR-E-15）。
async fn copy_code(tr: Tr, code: String) {
    if dom::write_clipboard(&code).await {
        set_msg(true, tr.get("decklib.copied"));
        toast(ToastKind::Ok, tr.get("toast.copied"));
    } else {
        fail(tr.get("decklib.err.copy"));
    }
}

/// 「分析」展开 / 收起：未缓存时发一次 `analyze-deck`（回 `null` 也缓存；IPC 拒绝不缓存、可重试并报失败，R-07）。
/// 分析账与卡组页共用：卡组页分析过的这套直接命中，在途的不重复发。
fn toggle_analysis(id: &str) {
    if with_lib_mut(|m| m.expanded.remove(id)) {
        bump(Tick::Rows);
        return;
    }
    with_lib_mut(|m| m.expanded.insert(id.to_owned()));
    bump(Tick::Rows);
}

fn ensure_analysis(tr: Tr, key: String, code: String) {
    let start = analysis_cache::with_cache_mut(|c| c.analysis.claim(&key));
    analysis_cache::touch(Part::Analysis);
    if !start {
        return;
    }
    spawn_local(async move {
        if analysis_cache::fetch_analysis(key, code, false).await {
            fail(tr.get("decklib.analyzeFailed"));
        }
    });
}

/// 迷你曲线用的后台补取：和「分析」面板共用分析账（已缓存 / 在途的不重发），失败不提示、不记成空结果，
/// 展开面板时还能重试。
pub(super) fn prefetch_analysis(key: String, code: String) {
    if !analysis_cache::with_cache_mut(|c| c.analysis.claim(&key)) {
        return;
    }
    analysis_cache::touch(Part::Analysis);
    spawn_local(async move {
        let _rejected = analysis_cache::fetch_analysis(key, code, false).await;
    });
}

/// 迷你费用曲线：0–6 费与 7+ 共 8 根柱，高度按本套最多的那一桶归一；全空时不画。
fn mini_curve(buckets: &[i64]) -> Option<impl IntoView> {
    let max = buckets.iter().copied().max().filter(|m| *m > 0)?;
    let bars = buckets
        .iter()
        .map(|n| {
            let h = (*n).clamp(0, max) * 100 / max;
            view! { <i style:height=format!("{h}%")></i> }
        })
        .collect_view();
    Some(view! { <span class="mini-curve" aria-hidden="true">{bars}</span> })
}

/// 「编辑」展开 / 收起（草稿规则见 [`super::model::LibMemory::toggle_edit`]）。
fn toggle_edit(id: &str) {
    with_lib_mut(|m| m.toggle_edit(id));
    bump(Tick::Rows);
}

/// 删除的二次确认框（外部审阅 U13）：danger，正文点名卡组。
fn delete_confirm_spec(tr: Tr, name: &str) -> ConfirmSpec {
    ConfirmSpec {
        title: tr.get("decklib.delete"),
        body: tr.fmt("decklib.deleteConfirm", &[("name", name)]),
        // 没有 modal.deleteDeck.* 键：确认键用通用「确定」（同 TS confirmModal 不传 confirmLabel）
        confirm_label: String::new(),
        danger: true,
    }
}

/// 删除成功的提示：「已删除卡组」，不是通用的「已清除」（外部审阅 U13）。
fn deleted_toast_text(tr: Tr) -> String {
    tr.get("decklib.deleted")
}

/// 删除失败的提示（外审 U5）：宿主回了短因写 `decklib.err.deleteWhy{err}`，否则照旧 `decklib.err.delete`。
fn delete_failed_text(tr: Tr, reason: Option<&UiText>) -> String {
    let dict = tr.now();
    crate::ui_text::failed_why_text(
        &dict,
        "decklib.err.deleteWhy",
        reason,
        |r| crate::ui_text::render(tr, r, ""),
        || dict.text("decklib.err.delete"),
    )
}

/// 「删除」：danger + 二次确认（§4.3），确认框点名卡组（外部审阅 U13）；成功后清掉该卡组的编辑 / 展开态并强制重载。
fn delete_deck(tr: Tr, id: String, name: String) {
    spawn_local(async move {
        if !confirm(delete_confirm_spec(tr, &name)).await {
            return;
        }
        let res: Result<IpcResult, _> =
            bridge::cmd("deck_lib_delete", &IdArgs { id: id.clone() }).await;
        // 删不到（`{ ok: false, error: null }`）与写失败同说「删除失败」（IR-E-15）；桥失败另落宿主日志。
        // 外审 U5：宿主给了短因（写盘失败 / 启动读失败拒写）就拼进句子
        if !matches!(res, Ok(ref r) if r.ok) {
            let reason = match res {
                Ok(r) => r.reason,
                Err(err) => {
                    bridge::report_error("deck-lib-delete", &err);
                    None
                }
            };
            fail(delete_failed_text(tr, reason.as_deref()));
            return;
        }
        toast(ToastKind::Ok, deleted_toast_text(tr));
        with_lib_mut(|m| m.forget_deck(&id));
        bump(Tick::Rows);
        reload(tr, true).await;
    });
}

/// 编辑表单「保存」：先记草稿（失败可重试且不丢稿），成功后收起、清草稿并强制重载。
fn save_edit(tr: Tr, row: DeckRow, busy: RwSignal<bool>) {
    if busy.get_untracked() {
        return;
    }
    let focus = dom::capture_focus();
    let (seq, draft) = with_lib_mut(|m| m.begin_edit_save(&row));
    let (name, tags, notes) = draft.patch(&row.name);
    busy.set(true);
    spawn_local(async move {
        let args = UpdateArgs {
            payload: UpdatePayload {
                id: row.id,
                patch: UpdatePatch { name, tags, notes },
            },
        };
        let res: Result<IpcResult, _> = bridge::cmd("deck_lib_update", &args).await;
        if matches!(res, Ok(ref r) if r.ok) {
            let closed = with_lib_mut(|m| m.finish_edit_save(seq, &draft));
            if closed {
                bump(Tick::Rows);
            }
            set_msg(true, tr.get("decklib.saved"));
            toast(ToastKind::Ok, tr.get("toast.saved"));
            reload(tr, true).await;
            // 表单收起：焦点回到该卡组的「更多」（data-focus-return）
            if closed {
                dom::restore_focus_later(focus);
            }
        } else {
            if let Err(err) = &res {
                bridge::report_error("deck-lib-update", err);
            }
            // 保留编辑态与草稿，用户可重试且不会丢稿
            fail(tr.get("decklib.err"));
        }
        busy.set(false);
    });
}

/* ───────────────────────── 战绩格（§5.4 三态） ───────────────────────── */

fn record_view(env: Env, model: RecordModel, key: String) -> AnyView {
    let tr = env.tr;
    let RecordModel { tip, body } = model;
    // 有数时整格挂键值表（`setTipKv`：data-tip-kv / data-tip-title / 逐行 title）；其余只挂 data-tip + title
    let (kv_json, kv_title) = match &body {
        RecordBody::Stats { kv, .. } => tip_kv_attrs(kv).unzip(),
        _ => (None, None),
    };
    let title = kv_title.unwrap_or_else(|| tip.clone());
    let tip_title = kv_json.as_ref().map(|_| tip.clone());
    let content = match body {
        RecordBody::Failed => {
            let retry = tr.t("act.retry");
            let on_retry = move |ev: web_sys::MouseEvent| {
                ev.stop_propagation();
                let rev = env.frame.with_untracked(|f| f.matches_revision);
                retry_stats(&key, rev);
            };
            view! {
                {icon("i-warn-f", "ic sm")}
                <span>{tr.t("state.statsFailed")}</span>
                <button
                    type="button"
                    class="btn ghost icon sm"
                    aria-label=retry
                    data-tip=retry
                    title=retry
                    on:click=on_retry
                >
                    {icon("i-refresh", "ic")}
                </button>
            }
            .into_any()
        }
        RecordBody::Loading => view! { <span class="skel"></span> }.into_any(),
        RecordBody::Empty => {
            let text = tip.clone();
            view! { <span>{text}</span> }.into_any()
        }
        RecordBody::Stats {
            wl,
            rate_class,
            rate_text,
            rate,
            tone,
            ..
        } => view! {
            <span class="pill">{wl}</span>
            <span class=rate_class>{rate_text}</span>
            <span class="wr-bar" aria-hidden="true">
                <i class=format!("bar-fill {tone}") style:width=format!("{rate}%")></i>
            </span>
        }
        .into_any(),
    };
    view! {
        <div
            class="decklib-record"
            data-tip=tip
            data-tip-kv=kv_json
            data-tip-title=tip_title
            title=title
        >
            {content}
        </div>
    }
    .into_any()
}

/* ───────────────────────── 「使用」+「更多」菜单 ───────────────────────── */

/// 菜单里的一项（`mkIconButton` + `asMenuItem`）。
struct MenuItem {
    tr: Tr,
    glyph: &'static str,
    label_key: &'static str,
    danger: bool,
    /// 「分析」「编辑」带 `aria-expanded`
    expanded: Option<Memo<bool>>,
    /// 菜单点完即收起，重建 / 收起后焦点回到「更多」
    focus_return: String,
}

fn menu_item(spec: MenuItem, action: impl Fn() + 'static) -> impl IntoView {
    let MenuItem {
        tr,
        glyph,
        label_key,
        danger,
        expanded,
        focus_return,
    } = spec;
    let label = tr.t(label_key);
    let class = if danger { "item danger" } else { "item" };
    let aria_expanded = move || expanded.map(|m| m.get().to_string());
    let on_click = move |ev: web_sys::MouseEvent| {
        dom::close_menu(&ev);
        action();
    };
    view! {
        <button
            type="button"
            class=class
            role="menuitem"
            aria-label=label
            aria-expanded=aria_expanded
            data-tip=label
            title=label
            data-focus-return=focus_return
            on:click=on_click
        >
            {icon(glyph, "ic")}
            <span>{label}</span>
        </button>
    }
}

/// `.decklib-actions`：主操作「使用」直出，四个次级动作收进 `i-more` 菜单（D2-30 #2：并入头行，单行 56px）。
fn actions_view(
    env: Env,
    row: &DeckRow,
    expanded: Memo<bool>,
    editing: Memo<bool>,
) -> impl IntoView {
    let tr = env.tr;
    let use_key = format!("decklib:use:{}", row.id);
    let more_key = format!("decklib:more:{}", row.id);
    let more_label = tr.t("tools.moreSettings");
    let on_use = {
        let code = row.code.clone();
        move |_| use_deck(tr, code.clone())
    };
    let copy = {
        let code = row.code.clone();
        move || spawn_local(copy_code(tr, code.clone()))
    };
    let analyze = {
        let id = row.id.clone();
        move || toggle_analysis(&id)
    };
    let edit = {
        let id = row.id.clone();
        move || toggle_edit(&id)
    };
    let delete = {
        let (id, name) = (row.id.clone(), row.name.clone());
        move || delete_deck(tr, id.clone(), name.clone())
    };
    let item = |glyph: &'static str,
                label_key: &'static str,
                danger: bool,
                expanded: Option<Memo<bool>>| MenuItem {
        tr,
        glyph,
        label_key,
        danger,
        expanded,
        focus_return: more_key.clone(),
    };
    let items = view! {
        {menu_item(item("i-copy", "decklib.copy", false, None), copy)}
        {menu_item(item("i-layers", "decklib.analyze", false, Some(expanded)), analyze)}
        {menu_item(item("i-edit", "decklib.edit", false, Some(editing)), edit)}
        {menu_item(item("i-trash", "decklib.delete", true, None), delete)}
    };
    view! {
        <div class="decklib-actions">
            <button type="button" class="btn primary" data-focus-key=use_key on:click=on_use>
                {icon("i-play", "ic")}
                <span>{tr.t("decklib.use")}</span>
            </button>
            <details class="decklib-more">
                <summary
                    class="btn ghost icon"
                    data-focus-key=more_key
                    aria-label=more_label
                    aria-haspopup="menu"
                    data-tip=more_label
                    title=more_label
                >
                    {icon("i-more", "ic")}
                </summary>
                <div class="menu" role="menu">
                    {items}
                </div>
            </details>
        </div>
    }
}

/* ───────────────────────── 分析面板（§5.4：四块 .metric.mini + 法力曲线） ───────────────────────── */

fn metric_text(label: String, value: String, sub: Option<String>) -> impl IntoView {
    metric(MetricModel {
        label,
        value,
        sub,
        tip: None,
    })
}

/// 符文指标卡：有符文时值是 `.deck-analysis-runes` chip 组，否则「—」。
fn runes_metric(tr: Tr, runes: &DeckRunes) -> AnyView {
    let label = tr.get("deck.runes");
    let Some((chips, tip)) = rune_chips(tr, runes) else {
        return metric_text(label, String::new(), None).into_any();
    };
    let chips = chips
        .into_iter()
        .map(|(cls, text)| view! { <span class=format!("rune-chip {cls}")>{text}</span> })
        .map(IntoAny::into_any)
        .collect_view();
    let title = tip.clone();
    view! {
        <div class="metric mini">
            <div class="label">{label}</div>
            <div class="value">
                <span class="deck-analysis-runes" data-tip=tip title=title>
                    {chips}
                </span>
            </div>
        </div>
    }
    .into_any()
}

/// `.note.warn` 单行提示（卡库查不到的牌，IR-G1c-11）。
fn warn_note(text: String) -> impl IntoView {
    view! {
        <p class="note warn">
            {icon("i-warn-f", "ic")}
            <span>{text}</span>
        </p>
    }
}

fn analysis_panel(tr: Tr, a: &DeckAnalysis) -> impl IntoView {
    let types_sub = type_breakdown(tr, &a.types);
    let dust = metric_text(tr.get("analysis.dust"), a.dust.to_string(), None);
    let types = metric_text(
        tr.get("analysis.types"),
        format!("{}/{}", a.types.minion, a.types.spell),
        (!types_sub.is_empty()).then_some(types_sub),
    );
    let rarity = metric_text(
        tr.get("analysis.rarity.legendary"),
        a.rarity.legendary.to_string(),
        Some(rarity_sub(tr, &a.rarity)),
    );
    let runes = runes_metric(tr, &a.runes);
    let curve = curve_chart(tr.get("analysis.curve"), &a.curve, "");
    // 卡库查不到的牌不进曲线 / 类型 / 尘：数字偏少要说清楚
    let unknown = a
        .unknown_cards
        .filter(|n| *n != 0)
        .map(|n| warn_note(tr.fmt_plural("analysis.unknownCards", n, &[])));
    view! {
        <div class="deck-analysis">
            <div class="metric-row">{dust} {types} {rarity} {runes}</div>
            {curve}
            {unknown}
        </div>
    }
}

/// 展开区：在途先不画（TS 等回包才重绘）；没有可用分析写「分析失败」。
fn analysis_view(env: Env, key: Option<String>, requested: Option<String>) -> Option<AnyView> {
    let key = key?;
    // 新源尚未进入请求账本时属于待加载，不能把缓存未命中画成失败。
    if requested.as_deref() != Some(key.as_str()) {
        return None;
    }
    analysis_cache::track(Part::Analysis);
    let tr = env.tr;
    match analysis_cache::with_cache(|c| c.analysis.panel(&key)) {
        PanelState::Pending => None,
        PanelState::Missing => Some(
            view! {
                <div class="deck-analysis">{note(NoteTone::Err, tr.get("analysis.fail"), None)}</div>
            }
            .into_any(),
        ),
        PanelState::Ready(a) => Some(analysis_panel(tr, &a).into_any()),
    }
}

/* ───────────────────────── 编辑表单 ───────────────────────── */

fn edit_form(env: Env, row: DeckRow) -> impl IntoView {
    let tr = env.tr;
    let init = with_lib(|m| EditDraft::current(m.draft.as_ref(), &row));
    let busy = RwSignal::new(false);
    let focus_return = format!("decklib:more:{}", row.id);
    // 输入即记草稿：中途重建时回填，未保存内容不被旧值覆盖
    let field = |kind: DraftField| {
        let row = row.clone();
        move |ev: web_sys::Event| {
            let value = event_target_value(&ev);
            with_lib_mut(|m| m.edit_input(&row, kind, value));
        }
    };
    let on_name = field(DraftField::Name);
    let on_tags = field(DraftField::Tags);
    let on_notes = field(DraftField::Notes);
    let on_save = {
        let row = row.clone();
        move |_| save_edit(tr, row.clone(), busy)
    };
    // 取消：就地收起（草稿保留，重新展开还在）；焦点回到「更多」
    let on_cancel = move |_| {
        let focus = dom::capture_focus();
        with_lib_mut(|m| m.cancel_edit());
        bump(Tick::Rows);
        dom::restore_focus_later(focus);
    };
    let save_return = focus_return.clone();
    view! {
        <div class="decklib-edit-form">
            <label>{tr.t("decklib.editName")}</label>
            <input type="text" data-focus-key=format!("decklib:edit-name:{}", init.id) prop:value=init.name on:input=on_name />
            <label>{tr.t("decklib.tags")}</label>
            <input type="text" data-focus-key=format!("decklib:edit-tags:{}", init.id) prop:value=init.tags on:input=on_tags />
            <label>{tr.t("decklib.notes")}</label>
            <textarea rows="2" data-focus-key=format!("decklib:edit-notes:{}", init.id) prop:value=init.notes on:input=on_notes></textarea>
            <div class="btn-row">
                <button
                    type="button"
                    class="btn primary"
                    data-focus-return=save_return
                    class:is-loading=move || busy.get()
                    disabled=move || busy.get()
                    on:click=on_save
                >
                    <span>{tr.t("decklib.save")}</span>
                </button>
                <button
                    type="button"
                    class="btn"
                    data-focus-return=focus_return
                    on:click=on_cancel
                >
                    <span>{tr.t("modal.cancel")}</span>
                </button>
            </div>
        </div>
    }
}

/* ───────────────────────── 一行 ───────────────────────── */

/// 卡组库一行（`<For>` 的子项；键是行内容指纹，内容变了才重建这一行）。
pub(super) fn deck_item(env: Env, row: DeckRow) -> impl IntoView {
    let tr = env.tr;
    let skey = stats_key(&row.code, &row.name);
    // 战绩格：只在这一套的统计形态真变了时重画（Memo 按值比较）
    let record = {
        let skey = skey.clone();
        Memo::new(move |_| {
            analysis_cache::track(Part::Stats);
            analysis_cache::with_cache(|c| record_model(tr, c.stats.view(&skey)))
        })
    };
    let expanded = {
        let id = row.id.clone();
        Memo::new(move |_| {
            env.ticks.rows.track();
            with_lib(|m| m.expanded.contains(&id))
        })
    };
    let editing = {
        let id = row.id.clone();
        Memo::new(move |_| {
            env.ticks.rows.track();
            with_lib(|m| m.editing.as_deref() == Some(id.as_str()))
        })
    };
    // 职业色一律走 [data-klass]（§3.1 一张表在 tokens.css）
    let klass_data = klass_attr(row.klass.as_deref());
    let klass_raw = row.klass.clone();
    let klass_label = move || t_enum(tr, "class", klass_raw.as_deref());
    // D2-30 #2：标签 / 备注折进名称 tip
    let tip = name_tip(&row.name, &row.tags, &row.notes);
    let tip_title = tip.clone();
    let name = row.name.clone();
    let record_cell = move || record_view(env, record.get(), skey.clone());
    let code = row.code.clone();
    let source = Memo::new(move |_| {
        expanded
            .get()
            .then(|| analysis_key(&env.card_gen.get(), &code))
    });
    let requested = RwSignal::new(None::<String>);
    let code = row.code.clone();
    Effect::new(move |_| {
        let key = source.get();
        if let Some(key) = &key {
            ensure_analysis(tr, key.clone(), code.clone());
        }
        requested.set(key);
    });
    let panel = move || analysis_view(env, source.get(), requested.get());
    let curve_code = row.code.clone();
    let curve = move || {
        analysis_cache::track(Part::Analysis);
        let key = analysis_key(&env.card_gen.get(), &curve_code);
        analysis_cache::with_cache(|c| match c.analysis.panel(&key) {
            PanelState::Ready(a) => Some(a.curve),
            _ => None,
        })
        .and_then(|buckets| mini_curve(&buckets))
    };
    let actions = actions_view(env, &row, expanded, editing);
    let form = move || editing.get().then(|| edit_form(env, row.clone()));
    view! {
        // 展开态（分析面板 / 编辑表单）行要长高：CSS 靠 is-expanded 把 align-items 改成 flex-start
        <div class="decklib-item" class:is-expanded=move || expanded.get() || editing.get()>
            <div class="decklib-klass-bar klass-tile" data-klass=klass_data></div>
            <div class="decklib-body">
                <div class="decklib-head">
                    <div class="decklib-name" data-tip=tip title=tip_title>
                        {name}
                    </div>
                    <div class="decklib-klass">{klass_label}</div>
                    {curve}
                    {record_cell}
                    {actions}
                </div>
                {panel}
                {form}
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::{delete_confirm_spec, delete_failed_text, deleted_toast_text};
    use crate::i18n::{I18n, Tr};
    use hm_contract::types::UiText;

    /// 外部审阅 U13（小的一半）：删除确认框点名卡组，成功提示是「已删除卡组」而不是通用的「已清除」。A10 起由源码锁改为
    /// 驱动抽出的 `delete_confirm_spec` / `deleted_toast_text`（确认框与 toast 本身走异步 + DOM，原生跑不到）。
    #[test]
    fn delete_confirm_names_the_deck_and_toast_says_deleted() {
        let tr = Tr::default();
        tr.set(I18n::new(
            "zh-CN".to_owned(),
            [
                ("decklib.delete", "删除卡组"),
                ("decklib.deleteConfirm", "确定删除「{name}」？"),
                ("decklib.deleted", "已删除卡组"),
                ("toast.cleared", "已清除"),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
        ));
        let spec = delete_confirm_spec(tr, "快攻贼");
        assert_eq!(spec.body, "确定删除「快攻贼」？", "确认框正文没有点名卡组");
        assert_eq!(spec.title, "删除卡组");
        assert!(spec.danger, "删除走 danger 确认");
        assert_eq!(
            deleted_toast_text(tr),
            "已删除卡组",
            "成功提示应为「已删除卡组」"
        );
        for locale in [
            include_str!("../../../../../locales/zh-CN.json"),
            include_str!("../../../../../locales/en-US.json"),
        ] {
            let line = locale
                .lines()
                .find(|l| l.contains(r#""decklib.deleteConfirm":"#))
                .expect("缺 decklib.deleteConfirm");
            assert!(line.contains("{name}"), "确认文案没有 {{name}} 占位");
            assert!(
                locale.contains(r#""decklib.deleted":"#),
                "缺 decklib.deleted"
            );
        }
    }

    /// 外审 U5：删除失败的 toast 带宿主短因（写盘失败按 IO 原文换的 `err.kind.*`、启动读失败拒写 `err.kind.readOnly`）；
    /// 通用短因换 toast 措辞；没有短因（删不到 / 桥失败）照旧笼统一句。
    #[test]
    fn delete_failure_toast_carries_the_host_reason() {
        let tr = Tr::default();
        tr.set(I18n::new(
            "zh-CN".to_owned(),
            [
                ("decklib.err.delete", "删除卡组失败"),
                ("decklib.err.deleteWhy", "删除卡组失败：{err}"),
                ("err.kind.perm", "权限不足"),
                ("err.kind.other", "发生系统错误（悬停查看详情）"),
                ("err.kind.otherToast", "发生系统错误（详情已记入日志）"),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
        ));
        assert_eq!(
            delete_failed_text(tr, Some(&UiText::key("err.kind.perm"))),
            "删除卡组失败：权限不足"
        );
        assert_eq!(
            delete_failed_text(tr, Some(&UiText::key("err.kind.other"))),
            "删除卡组失败：发生系统错误（详情已记入日志）",
            "toast 里没法悬停：通用短因换 toast 措辞"
        );
        assert_eq!(delete_failed_text(tr, None), "删除卡组失败");
        for locale in [
            include_str!("../../../../../locales/zh-CN.json"),
            include_str!("../../../../../locales/en-US.json"),
        ] {
            for key in ["decklib.err.deleteWhy", "toast.settingFailedWhy"] {
                let line = locale
                    .lines()
                    .find(|l| l.contains(&format!("\"{key}\":")))
                    .unwrap_or_else(|| panic!("缺 {key}"));
                assert!(line.contains("{err}"), "{key} 没有 {{err}} 占位");
            }
            assert!(
                locale.contains(r#""err.kind.readOnly":"#),
                "缺 err.kind.readOnly"
            );
        }
    }
}
