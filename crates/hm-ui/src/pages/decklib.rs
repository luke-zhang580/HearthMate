//! M-04 卡组库页 + 环境卡组区（WASM 批 2 A 段，w2-ui-decklib；台账 `ir2/raw/C.md` §1.1 M-04）。
//!
//! 对照 TS：`src/renderer/src/appDeckLib.ts`（列表 / 战绩 / 分析 / 编辑 / 删除 / 页内锚点）、
//! `appMetaDecks.ts`（环境卡组区）、`appDeck.ts` 的卡组库表单段（新增 / 保存当前 / 重试 / 空态主动作）
//! 与 `src/renderer/index.html` 的 `#tab-decklib`。DOM 与类名逐元素对应（验收靠 D2 截图对拍）。
//!
//! 模块划分：
//! - 本文件：页面根、底账（`thread_local`）与刷新信号、列表重载（X-06）、统计补取（IR2-H-02）、新增表单；
//! - [`model`]：纯逻辑（序号 / 文案 / 草稿），原生单测；统计 / 分析缓存与卡组页共用 `pages::analysis_cache`
//!   （两页之间切换不再各发一次 `get-deck-stats` / `analyze-deck`）；
//! - [`row`]：卡组行（战绩三态、「使用」+「更多」菜单、分析面板、编辑表单）与行上动作；
//! - [`meta`]：环境卡组区；
//! - [`dom`]：焦点找回、下拉菜单收起、剪贴板。
//!
//! 页面分三个页签（我的卡组 / 组卡器 / 环境卡组，`#decklib-nav`），一次只显示一个；从组卡器入口
//! （`Tab::Builder`）进来时直接落在组卡器页签。
//!
//! 状态模型：TS 的模块级变量（列表缓存、展开 / 编辑态、草稿、表单值）放进 `thread_local` 底账
//! [`model::LibMemory`]，与 TS 同寿命——壳切页会卸掉页面组件，切回来一切照旧。视图只读底账、按「刷新信号」
//! （[`Tick`]）订阅；事件与异步回包写底账后 [`bump`] 对应信号。统计 / 分析两本账在共用缓存里，订阅与通知走
//! `analysis_cache::{track, touch}`。
//! 异步任务不持有页面信号：回包时经 `MOUNTED` 找到**当前挂载**的那一页的刷新信号（页面切走再切回，
//! 旧任务的回包照样能刷新新页面；页面不在时只写底账）。
//!
//! 组卡器（M-05）由 `pages::builder::BuilderSection` 在本页挂载。

mod dom;
mod meta;
mod model;
mod row;

use std::cell::{Cell, RefCell};

use hm_contract::ipc::{IpcReply, IpcResult};
use hm_contract::types::SavedDeck;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Serialize;
use wasm_bindgen::JsCast;

use self::model::{
    add_err_key, display_rows, save_current_err_key, DeckRow, FormMsg, LibMemory, LoadState,
};
use super::analysis_cache::{self, Part};
use super::builder::BuilderSection;
use super::{db_gen_of, icon, scroll_into_view, NoArgs};
use crate::app::{use_app, AppCtx, MainState, Tab};
use crate::bridge;
use crate::feedback::{toast, ToastKind};
use crate::i18n::Tr;

/* ───────────────────────── 帧切片 ───────────────────────── */

/// 卡组库页从整帧里读的字段（按值比较：热帧里别的字段变了不重建）。
#[derive(Clone, Debug, Default, PartialEq)]
struct LibFrame {
    /// 首帧已到（TS `renderDeckLib` 的 `if (!liveState()) return`）
    ready: bool,
    lang: String,
    matches_revision: i64,
    /// 卡库代次（分析缓存键前缀，D1-16）
    db_gen: String,
    /// 当前有卡组码（「保存当前卡组」可用，TS `syncActionButtons`）
    has_deck_code: bool,
    /// 云统计开关（环境卡组区只在开着时向宿主要数据，D-11）
    cloud_enabled: bool,
}

impl LibFrame {
    fn of(state: Option<&MainState>) -> Self {
        let Some(s) = state else {
            return Self::default();
        };
        Self {
            ready: true,
            lang: s.lang.clone(),
            matches_revision: s.matches_revision,
            db_gen: db_gen_of(&s.cards_db),
            has_deck_code: s
                .deck
                .as_ref()
                .and_then(|d| d.code.as_deref())
                .is_some_and(|c| !c.is_empty()),
            cloud_enabled: s.settings.cloud_stats_enabled,
        }
    }
}

/* ───────────────────────── 底账与刷新信号 ───────────────────────── */

/// 刷新信号的种类：底账哪一块变了，就只刷新读它的那几处视图（统计 / 分析缓存的通知在
/// `analysis_cache::Part`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tick {
    /// 列表 / 加载态
    List,
    /// 展开 / 编辑态
    Rows,
    /// `#decklib-msg`
    Msg,
    /// 环境卡组区
    Meta,
}

/// 页面的刷新信号（`Copy`，可放进视图闭包）。
#[derive(Clone, Copy)]
struct Ticks {
    list: RwSignal<u64>,
    rows: RwSignal<u64>,
    msg: RwSignal<u64>,
    meta: RwSignal<u64>,
}

impl Ticks {
    fn new() -> Self {
        Self {
            list: RwSignal::new(0),
            rows: RwSignal::new(0),
            msg: RwSignal::new(0),
            meta: RwSignal::new(0),
        }
    }

    fn of(self, tick: Tick) -> RwSignal<u64> {
        match tick {
            Tick::List => self.list,
            Tick::Rows => self.rows,
            Tick::Msg => self.msg,
            Tick::Meta => self.meta,
        }
    }
}

/// 页面各处共用的句柄（全是 `Copy`）。
#[derive(Clone, Copy)]
struct Env {
    ctx: AppCtx,
    tr: Tr,
    frame: Memo<LibFrame>,
    /// 卡库代次（单独一个 Memo：matchesRevision 等别的帧字段变了，分析面板不跟着重画）
    card_gen: Memo<String>,
    ticks: Ticks,
}

thread_local! {
    static LIB: RefCell<LibMemory> = RefCell::new(LibMemory::default());
    /// 当前挂载的那一页：(挂载代次, 刷新信号)
    static MOUNTED: Cell<Option<(u64, Ticks)>> = const { Cell::new(None) };
    static MOUNT_GEN: Cell<u64> = const { Cell::new(0) };
    /// 取词句柄（主窗根上建的，整个会话有效）：页面挂过一次就记下，供 [`request_reload`] 在页外重载时用
    static PAGE_TR: Cell<Option<Tr>> = const { Cell::new(None) };
}

fn with_lib<R>(f: impl FnOnce(&LibMemory) -> R) -> R {
    LIB.with_borrow(f)
}

fn with_lib_mut<R>(f: impl FnOnce(&mut LibMemory) -> R) -> R {
    LIB.with_borrow_mut(f)
}

/// 底账某一块变了：刷新当前挂载页的对应信号（页面不在时什么都不做，下次挂载直接读底账）。
fn bump(tick: Tick) {
    if let Some((_, ticks)) = MOUNTED.get() {
        ticks.of(tick).update(|n| *n = n.wrapping_add(1));
    }
}

/// 登记当前挂载页；卸载时只撤销自己这一代（新页可能已经挂上）。
fn mount(ticks: Ticks) {
    let epoch = MOUNT_GEN.get().wrapping_add(1);
    MOUNT_GEN.set(epoch);
    MOUNTED.set(Some((epoch, ticks)));
    on_cleanup(move || {
        if MOUNTED.get().is_some_and(|(e, _)| e == epoch) {
            MOUNTED.set(None);
        }
    });
}

/// `#decklib-msg`（TS `setDeckLibMsg`）。
fn set_msg(ok: bool, text: String) {
    with_lib_mut(|m| m.msg = Some(FormMsg { ok, text }));
    bump(Tick::Msg);
}

/// 失败反馈两件套：`#decklib-msg` 失败态 + err toast（同一句）。
fn fail(text: String) {
    set_msg(false, text.clone());
    toast(ToastKind::Err, text);
}

/* ───────────────────────── IPC 入参（形状同 TS `IPC_ARG_NAMES`） ───────────────────────── */

#[derive(Debug, Serialize)]
struct IdArgs {
    id: String,
}

/// `deck-lib-save` 的载荷：表单新增只带名称 / 卡组码；环境卡组导入另带标签与来源备注。
#[derive(Debug, Serialize)]
struct SavePayload {
    name: String,
    code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    tags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    notes: Option<String>,
}

#[derive(Debug, Serialize)]
struct SaveArgs {
    payload: SavePayload,
}

#[derive(Debug, Serialize)]
struct UpdatePatch {
    name: String,
    tags: Vec<String>,
    notes: String,
}

#[derive(Debug, Serialize)]
struct UpdatePayload {
    id: String,
    patch: UpdatePatch,
}

#[derive(Debug, Serialize)]
struct UpdateArgs {
    payload: UpdatePayload,
}

#[derive(Debug, Serialize)]
struct MetaQuery {
    format: &'static str,
}

#[derive(Debug, Serialize)]
struct MetaQueryArgs {
    query: MetaQuery,
}

/* ───────────────────────── 列表重载（X-06） ───────────────────────── */

/// 重载卡组库（TS `reloadDeckLib`）：默认复用在途请求（切页 / 重试 / 只读加载）；变更后重载必须
/// `force`，否则会拿到变更前发出的旧回包。旧请求晚回按序号整体忽略。
async fn reload(tr: Tr, force: bool) {
    let Some(seq) = with_lib_mut(|m| m.begin_reload(force)) else {
        return;
    };
    bump(Tick::List);
    // 重载开始清统计失败记忆（TS `onStart`；共用缓存，卡组页的「本套对阵」同样重取）
    if analysis_cache::with_cache_mut(|c| c.stats.clear_failures()) {
        analysis_cache::touch(Part::Stats);
    }
    let res: Result<IpcReply<Vec<SavedDeck>>, _> =
        bridge::cmd_reply_with("deck_lib_list", &NoArgs {}, crate::tree_de::saved_decks).await;
    // 越权 / 存储不可用的失败信封与 IPC 拒绝同按「加载失败」；IPC 本身失败另落主进程日志（w-d2）
    let list = match res {
        Ok(IpcReply::Data(list)) => Some(list),
        Ok(IpcReply::Failed(_)) => None,
        Err(err) => {
            bridge::report_error("deck-lib-list", &err);
            None
        }
    };
    let focus = dom::capture_focus();
    let failed = with_lib_mut(|m| m.finish_reload(seq, list));
    if failed {
        fail(tr.get("decklib.loadFailed"));
    }
    bump(Tick::List);
    // 被删掉 / 改过的行会重建：焦点按 data-focus-key 找回，找不到落到第一张卡组的「使用」（UI-10）
    dom::restore_focus_later(focus);
}

/// 卡组库外的变更（组卡器「保存到卡组库」、环境卡组导入）成功后让列表重拉（TS 各处
/// `reloadDeckLib({ force: true })`）：变更后必须 force（X-06），统计失败记忆随之清空。
///
/// 接口约定见 `impl/r9/WASM-BRIEF-w2B.md` §3（w2-ui-builder 调用）。卡组库页还没挂过时什么都不做——
/// 列表仍是未就绪，下次进页按 [`LoadState`] 自然重拉。
pub(crate) fn request_reload() {
    if let Some(tr) = PAGE_TR.get() {
        spawn_local(reload(tr, true));
    }
}

/* ───────────────────────── 战绩统计补取（IR2-H-02） ───────────────────────── */

/// 每套卡组的统计按需补取（TS `refreshDeckLibStats` → `ensureDeckStats`）：matchesRevision 变了只作废
/// 失败记忆、旧值照显，缺失或过期的逐套重取；在途的不重复发（共用缓存：卡组页取过的这里直接命中）。
fn ensure_all_stats(rev: i64) {
    let decks = with_lib(|m| m.decks.clone());
    analysis_cache::ensure_stats(
        rev,
        decks.iter().map(|d| (d.code.as_str(), d.name.as_str())),
    );
}

/// 战绩格「重试」（TS `retryDeckStats`）：清掉该键的失败记忆，重新补取。
fn retry_stats(key: &str, rev: i64) {
    analysis_cache::with_cache_mut(|c| c.stats.retry(key));
    analysis_cache::touch(Part::Stats);
    ensure_all_stats(rev);
}

/* ───────────────────────── 新增卡组表单（TS appDeck.ts 卡组库段） ───────────────────────── */

/// 「保存」（`#btn-decklib-add`）：成功清空表单并强制重载。
fn add_deck(tr: Tr, name: RwSignal<String>, code: RwSignal<String>, busy: RwSignal<bool>) {
    let name_value = name.get_untracked().trim().to_owned();
    let code_value = code.get_untracked();
    if code_value.trim().is_empty() || busy.get_untracked() {
        return;
    }
    busy.set(true);
    spawn_local(async move {
        let args = SaveArgs {
            payload: SavePayload {
                name: name_value,
                code: code_value,
                tags: None,
                notes: None,
            },
        };
        let res: Result<IpcResult, _> = bridge::cmd("deck_lib_save", &args).await;
        match res {
            Ok(r) if r.ok => {
                with_lib_mut(|m| {
                    m.add_name.clear();
                    m.add_code.clear();
                });
                name.set(String::new());
                code.set(String::new());
                set_msg(true, tr.get("decklib.saved"));
                toast(ToastKind::Ok, tr.get("toast.saved"));
                reload(tr, true).await;
            }
            Ok(r) => fail(tr.get(add_err_key(r.error.as_deref()))),
            Err(err) => {
                bridge::report_error("deck-lib-save", &err);
                fail(tr.get("decklib.err"));
            }
        }
        busy.set(false);
    });
}

/// 「保存当前卡组」（`#btn-decklib-save-current`）。
fn save_current(tr: Tr, busy: RwSignal<bool>) {
    if busy.get_untracked() {
        return;
    }
    busy.set(true);
    spawn_local(async move {
        let res: Result<IpcResult, _> = bridge::cmd("deck_lib_save_current", &NoArgs {}).await;
        match res {
            Ok(r) if r.ok => {
                set_msg(true, tr.get("decklib.saved"));
                toast(ToastKind::Ok, tr.get("toast.saved"));
                reload(tr, true).await;
            }
            Ok(r) => fail(tr.get(save_current_err_key(r.error.as_deref()))),
            Err(err) => {
                bridge::report_error("deck-lib-save-current", &err);
                fail(tr.get("decklib.err"));
            }
        }
        busy.set(false);
    });
}

/// 空态主动作「新增卡组」：把焦点送进右侧表单的卡组码框（§5.4，IR2-E-36）。
fn focus_code_input() {
    let Some(input) = bridge::document().and_then(|d| d.get_element_by_id("decklib-code")) else {
        return;
    };
    let target = input
        .closest(".card")
        .ok()
        .flatten()
        .unwrap_or_else(|| input.clone());
    scroll_into_view(&target, "center");
    if let Some(el) = input.dyn_ref::<web_sys::HtmlElement>() {
        let _ = el.focus();
    }
}

/* ───────────────────────── 视图 ───────────────────────── */

/// 新增卡组表单卡片的 id：致命兜底的「编辑中」判定（`fatal::MAIN_EDITING_SELECTOR`）按它找没提交的输入。
pub(crate) const FORM_ID: &str = "decklib-form";

/// 行内编辑表单的类名：展开着就算「编辑中」（`fatal::MAIN_EDITING_SELECTOR`），panic 后的自动重载至少等宽限。
pub(crate) const EDIT_FORM_CLASS: &str = "decklib-edit-form";

/// 页内三个分页签：同一时刻只显示一个，切走的照常挂着（组卡器的草稿、环境卡组的筛选都不丢）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LibView {
    /// 卡组列表 + 新增 / 保存表单
    Mine,
    Builder,
    Meta,
}

const LIB_VIEWS: [(LibView, &str, &str); 3] = [
    (LibView::Mine, "mine", "decklib.nav.list"),
    (LibView::Builder, "builder", "decklib.nav.builder"),
    (LibView::Meta, "meta", "decklib.nav.meta"),
];

/// `#decklib-nav`：分页签按钮。
fn nav_view(tr: Tr, active: RwSignal<LibView>) -> impl IntoView {
    LIB_VIEWS
        .into_iter()
        .map(|(v, name, key)| {
            let on = move || active.get() == v;
            view! {
                <button
                    type="button"
                    role="tab"
                    class="seg-item"
                    class:active=on
                    aria-selected=move || on().to_string()
                    data-view=name
                    on:click=move |_| {
                        if active.get_untracked() != v {
                            active.set(v);
                        }
                    }
                >
                    <span data-i18n=key>{tr.t(key)}</span>
                </button>
            }
        })
        .map(IntoAny::into_any)
        .collect_view()
}

/// 左栏：卡组列表（骨架 / 行）+ 空态。
fn list_block(env: Env) -> impl IntoView {
    let tr = env.tr;
    let ticks = env.ticks;
    let skeleton = move || {
        ticks.list.track();
        with_lib(LibMemory::skeleton)
    };
    // 首次加载（缓存还空）：3 条 `.skel-row` 占位，别闪一下空态再闪出列表（§5.4）
    let skeleton_rows = move || {
        skeleton().then(|| {
            (0..3)
                .map(|_| view! { <div class="skel-row"></div> })
                .map(IntoAny::into_any)
                .collect_view()
        })
    };
    let rows = move || {
        ticks.list.track();
        with_lib(|m| {
            if m.skeleton() {
                Vec::new()
            } else {
                display_rows(&m.decks)
            }
        })
    };
    let empty_hidden = move || {
        ticks.list.track();
        with_lib(|m| m.skeleton() || !m.decks.is_empty())
    };
    view! {
        <div class="card-grid col-8">
            <div id="decklib-list">
                {skeleton_rows}
                <For
                    each=rows
                    key=|row: &DeckRow| row.fp.clone()
                    children=move |item: DeckRow| row::deck_item(env, item).into_any()
                />
            </div>
            // 空态只留一句说明 + 一颗「新增卡组」（IR2-E-36）：「保存当前卡组」就在右侧表单里
            <div id="decklib-empty" class="empty-state" class:hidden=empty_hidden>
                {icon("i-library", "ic")}
                <div class="title" data-i18n="decklib.empty">{tr.t("decklib.empty")}</div>
                <div class="btn-row">
                    <button
                        type="button"
                        id="btn-decklib-empty-add"
                        class="btn primary"
                        on:click=move |_| focus_code_input()
                    >
                        {icon("i-plus", "ic")}
                        <span data-i18n="decklib.add">{tr.t("decklib.add")}</span>
                    </button>
                </div>
            </div>
        </div>
    }
}

/// `#decklib-msg`（§4.1：成功与失败永远不能长得一样——图标 + 色 + 文案三件套）。
fn msg_view(ticks: Ticks) -> impl IntoView {
    let msg = move || {
        ticks.msg.track();
        with_lib(|m| m.msg.clone())
    };
    let class = move || match msg() {
        Some(FormMsg { ok: true, .. }) => "form-msg ok",
        Some(_) => "form-msg err",
        None => "form-msg",
    };
    let body = move || {
        msg().map(|m| {
            let glyph = if m.ok { "i-ok-f" } else { "i-err-f" };
            view! {
                {icon(glyph, "ic")}
                <span>{m.text}</span>
            }
        })
    };
    view! { <span id="decklib-msg" class=class>{body}</span> }
}

/// 右栏：新增卡组表单（名称 / 卡组码 + 保存 / 保存当前卡组 / 重试 + 提示）。
fn form_card(env: Env) -> impl IntoView {
    let tr = env.tr;
    let frame = env.frame;
    let ticks = env.ticks;
    let name = RwSignal::new(with_lib(|m| m.add_name.clone()));
    let code = RwSignal::new(with_lib(|m| m.add_code.clone()));
    let add_busy = RwSignal::new(false);
    let current_busy = RwSignal::new(false);
    let on_name = move |ev: web_sys::Event| {
        let value = event_target_value(&ev);
        with_lib_mut(|m| m.add_name = value.clone());
        name.set(value);
    };
    let on_code = move |ev: web_sys::Event| {
        let value = event_target_value(&ev);
        with_lib_mut(|m| m.add_code = value.clone());
        code.set(value);
    };
    // IR2-E-36：「保存」只在填了卡组码时可用；「保存当前卡组」只在有当前卡组时可用（TS syncActionButtons）
    let add_disabled = move || add_busy.get() || code.with(|c| c.trim().is_empty());
    let current_disabled = move || current_busy.get() || !frame.with(|f| f.has_deck_code);
    let retry_hidden = move || {
        ticks.list.track();
        with_lib(|m| m.load != LoadState::Error)
    };
    view! {
        <aside class="card-grid is-sticky col-4">
            <div class="card" id=FORM_ID>
                <h2 data-i18n="decklib.add">{tr.t("decklib.add")}</h2>
                <div class="decklib-form">
                    <label>
                        <span data-i18n="decklib.name">{tr.t("decklib.name")}</span>
                        <input
                            type="text"
                            id="decklib-name"
                            data-i18n-placeholder="decklib.namePlaceholder"
                            placeholder=tr.t("decklib.namePlaceholder")
                            prop:value=move || name.get()
                            on:input=on_name
                        />
                    </label>
                    <label>
                        <span data-i18n="decklib.code">{tr.t("decklib.code")}</span>
                        <textarea
                            id="decklib-code"
                            rows="2"
                            data-i18n-placeholder="decklib.codePlaceholder"
                            placeholder=tr.t("decklib.codePlaceholder")
                            prop:value=move || code.get()
                            on:input=on_code
                        ></textarea>
                    </label>
                    <div class="btn-row">
                        <button
                            type="button"
                            id="btn-decklib-add"
                            class="btn primary"
                            class:is-loading=move || add_busy.get()
                            disabled=add_disabled
                            on:click=move |_| add_deck(tr, name, code, add_busy)
                        >
                            {icon("i-plus", "ic")}
                            <span data-i18n="decklib.save">{tr.t("decklib.save")}</span>
                        </button>
                        <button
                            type="button"
                            id="btn-decklib-save-current"
                            class="btn"
                            class:is-loading=move || current_busy.get()
                            disabled=current_disabled
                            on:click=move |_| save_current(tr, current_busy)
                        >
                            {icon("i-download", "ic")}
                            <span data-i18n="decklib.saveCurrent">{tr.t("decklib.saveCurrent")}</span>
                        </button>
                        <button
                            type="button"
                            id="btn-decklib-retry"
                            class="btn ghost"
                            class:hidden=retry_hidden
                            on:click=move |_| spawn_local(reload(tr, false))
                        >
                            {icon("i-refresh", "ic")}
                            <span data-i18n="decklib.retry">{tr.t("decklib.retry")}</span>
                        </button>
                    </div>
                    {msg_view(ticks)}
                </div>
            </div>
        </aside>
    }
}

/// M-04 卡组库页（`#tab-decklib`；组卡器 `Tab::Builder` 也落在这一页）。
#[component]
pub fn DeckLibPage() -> impl IntoView {
    let ctx = use_app();
    let tr = ctx.tr;
    let frame = Memo::new(move |_| ctx.state.with(|s| LibFrame::of(s.as_deref())));
    let card_gen = Memo::new(move |_| frame.with(|f| f.db_gen.clone()));
    let ticks = Ticks::new();
    let env = Env {
        ctx,
        tr,
        frame,
        card_gen,
        ticks,
    };
    mount(ticks);
    PAGE_TR.set(Some(tr));

    // 切到本页（含 组卡器 ↔ 卡组库）：列表未就绪就拉（TS activateTab：`deckLibLoadState() !== 'ready'`）
    Effect::new(move |prev: Option<Tab>| {
        let current = ctx.tab.get();
        let entered = prev != Some(current) && current.page() == Tab::DeckLib;
        if entered && with_lib(|m| m.load != LoadState::Ready) {
            spawn_local(reload(tr, false));
        }
        current
    });

    // 统计按需补取：列表变了 / matchesRevision 变了（版本号变化本身不重建，IR2-H-02）；在途被拒的那几套由回包
    // 就地追平，本页挂着才追（A05，`analysis_cache::hold_stats`）
    analysis_cache::hold_stats();
    let store_rev = Memo::new(move |_| frame.with(|f| f.ready.then_some(f.matches_revision)));
    Effect::new(move |_| {
        ticks.list.track();
        if let Some(rev) = store_rev.get() {
            ensure_all_stats(rev);
        }
    });
    // 行内迷你曲线：列表或卡库代次变了，给每套补取一次分析
    Effect::new(move |_| {
        ticks.list.track();
        let gen = card_gen.get();
        let codes = with_lib(|m| m.decks.iter().map(|d| d.code.clone()).collect::<Vec<_>>());
        for code in codes {
            row::prefetch_analysis(model::analysis_key(&gen, &code), code);
        }
    });

    // 侧栏 / 深链落到 `Tab::Builder` 时先切到组卡器页签，锚点滚动随后才找得到可见的区块；从组卡器入口点回
    // 「卡组库」入口时回到我的卡组
    let current = RwSignal::new(LibView::Mine);
    Effect::new(move |prev: Option<Tab>| {
        let tab = ctx.tab.get();
        if tab == Tab::Builder {
            current.set(LibView::Builder);
        } else if tab == Tab::DeckLib && prev == Some(Tab::Builder) {
            current.set(LibView::Mine);
        }
        tab
    });
    let shown = move |v: LibView| current.get() == v;

    view! {
        <section
            id="tab-decklib"
            class="tab"
            class:active=move || ctx.tab.with(|t| t.page() == Tab::DeckLib)
        >
            <div class="page-head">
                <h1 data-i18n="nav.decklib">{tr.t("nav.decklib")}</h1>
                <div class="page-tools"></div>
            </div>
            <div class="seg col-12" id="decklib-nav" role="tablist">
                {nav_view(tr, current)}
            </div>
            // 外层 .lib-view 是 display:contents：区块照样排进页面网格，切走的那组由 .hidden 收起。
            // 区块因此不是 .tab 的直接子节点：main.css 里按 `.tab > …` 写的窄宽 / 矮窗规则都得另列 `.tab > .lib-view > …`
            <div class="lib-view" class:hidden=move || !shown(LibView::Mine)>
                {list_block(env)}
                {form_card(env)}
            </div>
            <div class="lib-view" class:hidden=move || !shown(LibView::Builder)>
                <BuilderSection/>
            </div>
            <div class="lib-view" class:hidden=move || !shown(LibView::Meta)>
                {meta::meta_section(env)}
            </div>
        </section>
    }
    .into_any()
}
