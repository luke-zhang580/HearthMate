//! 设置页「计数器」组：`#tab-settings` 里 `details.settings-fold[data-group="counters"]` 的内容。
//!
//! [`CountersSection`] 渲染计数器组 `<summary>` **之后**的三块（组的折叠外壳 / 组标题 / 导航锚点归设置页骨架）：
//! `p.hnt.hint` 说明、`label.counter-modes-search` 搜索框、`fieldset.counter-modes-wrap`（`#counter-modes-changed`
//! 总述、`#counter-modes` 表头、五个 `details.fold[data-tone]` 小节，每个计数器一行 × 我方 / 对手两个三态下拉）。
//!
//! 规则一律调 `hm_contract::counters_ui`，前端不复刻：
//! - 每格显示值 / 「已改动」/ 小节标题 / 总述 / 首帧展开态 = [`counter_table`]（落盘 ⊕ 待确认层）；
//! - 待确认层是窗口级的同一份（`pages::counter_pending`，首启第 5 步与设置页模式开关的 `set-ui-mode` 也读它）：
//!   下拉 change → `set` 后以 `merged` 整表提交 `set-setting { counterModes }`；失败 `clear` + toast
//!   `settings.saveFailed` + 那一格留 tip；新帧到达先 `reconcile` 撤掉已追平的格；
//! - 搜索逐行命中 = [`counter_row_matches`]；有命中的小节展开、无命中的整节收起。
//!
//! 这一组没有「批量改 / 复位」按钮：成批改写只有两条路，都不在本组的 DOM 里——单格改动按整表提交（上面的
//! `merged`），界面模式切换由模式开关行经 `counter_pending::ui_mode_request` 让宿主整表改写；回退靠 `clear`（提交
//! 失败）与 `reconcile`（宿主回流）。本组在设置 schema 里没有通用行，控件都由本文件渲染。
//!
//! 为省主窗包体积：所有下拉共用一个格函数 [`cell_view`]，change 委托在 `fieldset` 上按
//! `data-counter-id` / `data-counter-side` 分派；行 / 小节各一个函数，列表行先 `.into_any()`。表头之外的结构按
//! 契约常量静态生成一次，帧只驱动细粒度闭包（格值 / 标题 / 总述 / 显隐）。待确认层本身不带响应式，写入后递增页内
//! 修订号 `rev` 让表重算（`counter_pending` 模块头的约定）。

use std::cell::Cell;

use hm_contract::counters_ui::{
    counter_label_key, counter_row_matches, counter_section, counter_side_available, counter_table,
    counter_vis_select_value, side_label_key, vis_label_key, CounterCellVM, CounterSection,
    CounterTableVM, COUNTER_SECTIONS, COUNTER_VIS_OPTIONS,
};
use hm_contract::ipc::CounterSide;
use hm_contract::types::{CounterModes, CounterVis, SpecialCounterId, UiMode, SPECIAL_COUNTER_IDS};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::json;
use wasm_bindgen::JsCast;

use crate::app::use_app;
use crate::i18n::Tr;
use crate::pages::counter_pending::with_pending;
use crate::pages::icon;
use crate::pages::status_page::write_setting;
use crate::tip::set_native_title;
use crate::ui_text;

use super::SettingsMap;

thread_local! {
    /// 五个小节的展开位（bit i = `COUNTER_SECTIONS[i]`）；`None` = 还没按首帧设置定过。
    /// 窗口级：切页卸掉设置页后照样记得，切回来保持用户手动开合。
    static FOLDS: Cell<Option<u64>> = const { Cell::new(None) };
}

/* ───────────────────────── 纯函数（原生单测） ───────────────────────── */

/// `data-counter-side` 字面量。
fn side_str(side: CounterSide) -> &'static str {
    match side {
        CounterSide::Mine => "mine",
        CounterSide::Opp => "opp",
    }
}

/// 回读 `data-counter-side`：只认 `opp`，其余一律按我方。
fn side_from_attr(raw: &str) -> CounterSide {
    if raw == "opp" {
        CounterSide::Opp
    } else {
        CounterSide::Mine
    }
}

/// 某一节的计数器（`SPECIAL_COUNTER_IDS` 顺序）——与 [`counter_table`] 的行序同一口径，`(节序, 行序)` 即表里的下标。
fn section_ids(section: CounterSection) -> impl Iterator<Item = SpecialCounterId> {
    SPECIAL_COUNTER_IDS
        .into_iter()
        .filter(move |&id| counter_section(id) == section)
}

/// 搜索掩码按节分（下标同 `COUNTER_SECTIONS`）：bit j = 本节第 j 行（`(节序, 行序)` 的行序）。按节而不用跨全表的
/// 大数组，让行与小节的闭包只捕获本节一个 `u128` 信号。单节上限扩至 128 行，由 `each_section_fits_its_mask` 守卫。
type SearchMasks = [u128; COUNTER_SECTIONS.len()];

/// 一节全部行的位。
fn section_bits(section: CounterSection) -> u128 {
    section_ids(section)
        .enumerate()
        .fold(0, |m, (j, _)| m | (1u128 << j))
}

fn counter_matches_with_keywords(
    id: SpecialCounterId,
    name: &str,
    extra: &str,
    query: &str,
) -> bool {
    if counter_row_matches(id, name, query) {
        return true;
    }
    let q = query.trim().to_lowercase();
    !q.is_empty() && extra.to_lowercase().contains(&q)
}

/// 搜索要藏起的行，按节给：名字、id 与关联卡牌关键词都不含查询的行藏起；空查询（去首尾空白后）一行都不藏。
fn search_masks(
    query: &str,
    name_of: impl Fn(SpecialCounterId) -> String,
    extra_of: impl Fn(SpecialCounterId) -> String,
) -> SearchMasks {
    let mut masks = [0; COUNTER_SECTIONS.len()];
    if query.trim().is_empty() {
        return masks;
    }
    for (mask, &section) in masks.iter_mut().zip(&COUNTER_SECTIONS) {
        *mask = section_ids(section)
            .enumerate()
            .filter(|&(_, id)| {
                !counter_matches_with_keywords(id, &name_of(id), &extra_of(id), query)
            })
            .fold(0, |m, (j, _)| m | (1u128 << j));
    }
    masks
}

/// 批量操作的目标计数器：有搜索词时仅作用于当前可见的过滤命中项，空搜索时作用于全表。
fn bulk_target_ids(query: &str, masks: &SearchMasks) -> Vec<SpecialCounterId> {
    if query.trim().is_empty() {
        return SPECIAL_COUNTER_IDS.to_vec();
    }
    let mut out = Vec::new();
    for (&section, &mask) in COUNTER_SECTIONS.iter().zip(masks) {
        for (j, id) in section_ids(section).enumerate() {
            if (mask & (1u128 << j)) == 0 {
                out.push(id);
            }
        }
    }
    out
}

/// 当前界面模式下的「恢复默认」目标态：专家模式可用侧默认 `Always`，普通模式默认 `Auto`
///（与 `hm_contract::counters_ui::ui_mode_counter_modes` 基线一致）。
const fn mode_default_vis(mode: UiMode) -> CounterVis {
    match mode {
        UiMode::Expert => CounterVis::Always,
        UiMode::Normal => CounterVis::Auto,
    }
}

fn apply_bulk_pending(
    pending: &mut hm_contract::counters_ui::PendingCounterModes,
    targets: &[SpecialCounterId],
    vis: CounterVis,
) {
    for &id in targets {
        pending.set(id, CounterSide::Mine, vis);
        if counter_side_available(id, CounterSide::Opp) {
            pending.set(id, CounterSide::Opp, vis);
        }
    }
}

/// 小节整节收起：本节的行全被搜索藏掉（空查询掩码为 0）。
fn fold_hidden(mask: u128, bits: u128) -> bool {
    bits != 0 && (mask & bits) == bits
}

/// 搜索期间还有命中行的小节（查询非空时把这些节展开）。
fn folds_with_hits(masks: &SearchMasks) -> u64 {
    COUNTER_SECTIONS
        .iter()
        .zip(masks)
        .enumerate()
        .filter(|&(_, (&s, &mask))| (section_bits(s) & !mask) != 0)
        .fold(0, |m, (i, _)| m | (1u64 << i))
}

/// 首帧展开位：只展开含「已改动」项的小节（`CounterSectionVM.default_open`）。
fn default_open_bits(t: &CounterTableVM) -> u64 {
    t.sections
        .iter()
        .enumerate()
        .filter(|(_, s)| s.default_open)
        .fold(0, |m, (i, _)| m | (1u64 << i))
}

/// 改一位展开态。
fn with_fold(bits: u64, i: usize, open: bool) -> u64 {
    let bit = 1u64 << i;
    if open {
        bits | bit
    } else {
        bits & !bit
    }
}

/// 表里的一格（`(节序, 行序)` 见 [`section_ids`]）。
fn cell_of(t: &CounterTableVM, at: (usize, usize), side: CounterSide) -> Option<&CounterCellVM> {
    let row = t.sections.get(at.0)?.rows.get(at.1)?;
    Some(match side {
        CounterSide::Mine => &row.mine,
        CounterSide::Opp => &row.opp,
    })
}

/* ───────────────────────── 展开态（窗口级） ───────────────────────── */

fn folds() -> u64 {
    FOLDS.with(|f| f.get().unwrap_or(0))
}

/// 首帧（有设置的第一张表）定一次展开态，之后尊重用户手动开合。
fn init_folds(t: &CounterTableVM) {
    FOLDS.with(|f| {
        if f.get().is_none() {
            f.set(Some(default_open_bits(t)));
        }
    });
}

fn set_folds(bits: u64) {
    FOLDS.with(|f| f.set(Some(bits)));
}

/* ───────────────────────── 视图 ───────────────────────── */

/// 一格三态下拉。值随表（落盘 ⊕ 待确认层）回显；change 不在这里挂，由 `fieldset` 委托。
///
/// 初值另写进 `<option selected>`：tachys 先建属性后挂子节点（`html/element/mod.rs:349-360`），建 `prop:value` 时
/// 选项还不在，首次赋值落空；之后的回显照常走 `prop:value`。
fn cell_view(
    tr: Tr,
    table: Memo<CounterTableVM>,
    id: SpecialCounterId,
    side: CounterSide,
    at: (usize, usize),
) -> impl IntoView {
    let value = move || table.with(|t| cell_of(t, at, side).map_or(CounterVis::Auto, |c| c.value));
    let init = untrack(value);
    let aria = move || {
        format!(
            "{} {}",
            tr.get(&counter_label_key(id)),
            tr.get(side_label_key(side))
        )
    };
    let options = COUNTER_VIS_OPTIONS.map(|vis| {
        view! {
            <option value=vis.as_str() selected={vis == init}>
                {tr.t(vis_label_key(vis))}
            </option>
        }
    });
    view! {
        <select
            data-counter-id=id.as_str()
            data-counter-side=side_str(side)
            aria-label=aria
            disabled={!counter_side_available(id, side)}
            prop:value=move || value().as_str()
        >
            {options}
        </select>
    }
}

/// 一行：搜索藏行时 `hidden` 属性与 `.hidden` 类一起挂（作者样式给
/// `.cm-row` 写了 `display: contents`，光靠 `hidden` 盖不住）。
fn row_view(
    tr: Tr,
    table: Memo<CounterTableVM>,
    masked: RwSignal<u128>,
    id: SpecialCounterId,
    at: (usize, usize),
) -> impl IntoView {
    let key = id.as_str();
    let bit = 1u128 << at.1;
    let off = move || (masked.get() & bit) != 0;
    let name = move || tr.get(&counter_label_key(id));
    view! {
        <div
            class="cm-row"
            class:hidden=off
            hidden=off
            data-counter-row=key
            data-counter-tone=counter_section(id).as_str()
        >
            <span class="cm-label" data-counter-label=key id=format!("cm-label-{key}")>
                {name}
            </span>
            {cell_view(tr, table, id, CounterSide::Mine, at)}
            {cell_view(tr, table, id, CounterSide::Opp, at)}
        </div>
    }
}

/// 一个小节 `details.fold[data-tone]`：`<summary>` 是标题（「回合（5）· 已改动 1 项」），
/// `data-changed` 是本节已改动行数；展开态读窗口级记录（首帧按「有改动才展开」定），用户开合经 `toggle` 记回去。
fn fold_view(
    tr: Tr,
    table: Memo<CounterTableVM>,
    masked: RwSignal<u128>,
    i: usize,
    section: CounterSection,
) -> impl IntoView {
    let tone = section.as_str();
    let bits = section_bits(section);
    let rows = section_ids(section)
        .enumerate()
        .map(|(j, id)| row_view(tr, table, masked, id, (i, j)).into_any())
        .collect_view();
    let summary = move || {
        table.with(|t| {
            t.sections
                .get(i)
                .map(|s| ui_text::render(tr, &s.summary, ""))
                .unwrap_or_default()
        })
    };
    let changed = move || {
        table
            .with(|t| t.sections.get(i).map_or(0, |s| s.changed))
            .to_string()
    };
    // 先读表（逼表算出来，首帧展开态在表的 Memo 里定），再跟着搜索掩码重放窗口级记录
    let open = move || {
        let bits_now = table.with(|_| folds());
        masked.track();
        (bits_now & (1u64 << i)) != 0
    };
    let folded_away = move || fold_hidden(masked.get(), bits);
    let on_toggle = move |ev: web_sys::Event| {
        let details = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::HtmlDetailsElement>().ok());
        if let Some(details) = details {
            set_folds(with_fold(folds(), i, details.open()));
        }
    };
    view! {
        <details
            class="fold"
            class:hidden=folded_away
            data-tone=tone
            data-changed=changed
            prop:open=open
            on:toggle=on_toggle
        >
            <summary data-i18n=section.label_key()>{summary}</summary>
            <div class="counter-tone-rows" data-tone=tone>
                {rows}
            </div>
        </details>
    }
}

/// 只随落盘设置重算的记忆：订阅 `frame`（按值去重的落盘设置，热帧里设置没变就不通知）与 `also`
/// （页内别的依赖，如待确认层修订号），整帧只经 `with_untracked` 交给 `build`——热帧不重建、不克隆、不解析。
pub(super) fn settled_memo<S, T>(
    frame: Memo<SettingsMap>,
    state: RwSignal<S>,
    also: impl Fn() + Send + Sync + 'static,
    build: impl Fn(&S) -> T + Send + Sync + 'static,
) -> Memo<T>
where
    S: Send + Sync + 'static,
    T: PartialEq + Send + Sync + 'static,
{
    Memo::new(move |_| {
        // 读一次而不是 `track()`：`track()` 只登记订阅、不先求值，`frame` 若还没人读过就没订阅上游，落盘设置变了传不到这里
        frame.with(|_| ());
        also();
        state.with_untracked(&build)
    })
}

/// 计数器组（见模块头）。数据只读帧里的 `settings.counterModes` / `settings.uiMode`。
#[component]
pub(crate) fn CountersSection() -> impl IntoView {
    let ctx = use_app();
    let tr = ctx.tr;
    let env = super::use_settings();
    // 待确认层写入后的页内修订号（层本身不带响应式）
    let rev = RwSignal::new(0u64);
    // 每节搜索藏起的行（[`SearchMasks`]）与当前搜索词
    let masked = COUNTER_SECTIONS.map(|_| RwSignal::new(0u128));
    let search_q = RwSignal::new(String::new());

    // 整张表：先按帧里的落盘值撤掉已追平的格，再派生。
    // 只随落盘设置（`env.frame` 按值去重）与待确认层修订号重算
    let table = settled_memo(
        env.frame,
        ctx.state,
        move || rev.track(),
        move |s| {
            let s = s.as_deref();
            let empty = CounterModes::default();
            let (saved, mode) = match s {
                Some(s) => (&s.settings.counter_modes, s.settings.ui_mode),
                None => (&empty, UiMode::Normal),
            };
            let table = with_pending(|p| {
                if s.is_some() {
                    p.reconcile(saved);
                }
                counter_table(saved, mode, p)
            });
            if s.is_some() {
                init_folds(&table);
            }
            table
        },
    );

    let note = move || table.with(|t| ui_text::render(tr, &t.note, ""));
    // `#counter-modes-changed` 在 `.counter-modes-wrap` 单元里，是设置页搜索要标亮的 `.hnt` 槽（`dom::hl_slot`）
    let query = env.query;

    // 一个 change 委托管全部下拉
    let on_change = move |ev: web_sys::Event| {
        let Some(sel) = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::HtmlSelectElement>().ok())
        else {
            return;
        };
        let Some(id) = sel
            .get_attribute("data-counter-id")
            .and_then(|k| SpecialCounterId::from_key(&k))
        else {
            return;
        };
        let side = side_from_attr(&sel.get_attribute("data-counter-side").unwrap_or_default());
        let vis = counter_vis_select_value(&sel.value());
        // 以「落盘 ⊕ 待确认层」为底重建全表：只有本格与其它未回流的改动是差量
        let merged = ctx.state.with_untracked(|s| {
            let empty = CounterModes::default();
            let saved = match s.as_deref() {
                Some(s) => &s.settings.counter_modes,
                None => &empty,
            };
            with_pending(|p| {
                p.set(id, side, vis);
                p.merged(saved)
            })
        });
        // 小节标题里的「已改动 n 项」跟着待确认层先变，不等 IPC 往返
        rev.update(|r| *r += 1);
        spawn_local(async move {
            // 失败已由 write_setting 落日志并 toast `settings.saveFailed`
            if write_setting(tr, json!({ "counterModes": merged })).await {
                return;
            }
            with_pending(|p| p.clear(id, side));
            rev.update(|r| *r += 1);
            // 就地留一条 tip
            let msg = tr
                .now()
                .text_or("settings.saveFailed", "Failed to save setting");
            let _tip = sel.set_attribute("data-tip", &msg);
            set_native_title(&sel, Some(msg.as_str()));
        });
    };

    let run_search = move |q: &str| {
        let dict = tr.now();
        let kw_map = env
            .schema
            .with_untracked(|s| s.as_deref().map(|sc| sc.counter_keywords.clone()));
        let masks = search_masks(
            q,
            |id| dict.text(&counter_label_key(id)),
            |id| {
                let tip = dict.text(&format!("counterTip.{}", id.as_str()));
                let kw = kw_map
                    .as_ref()
                    .and_then(|m| m.get(id.as_str()))
                    .map(String::as_str)
                    .unwrap_or_default();
                if kw.is_empty() {
                    tip
                } else {
                    format!("{tip} {kw}")
                }
            },
        );
        if !q.trim().is_empty() {
            set_folds(folds() | folds_with_hits(&masks));
        }
        for (sig, mask) in masked.into_iter().zip(masks) {
            sig.set(mask);
        }
    };

    // 搜索：只露命中的行；有命中的小节自动展开、无命中的整节收起
    let on_search = move |ev: web_sys::Event| {
        let q = event_target_value(&ev);
        search_q.set(q.clone());
        run_search(&q);
    };

    // 元数据首次回包时，若搜索框已有输入，补跑一次把双语关联卡名关键词纳入命中
    Effect::new(move |_| {
        env.schema.track();
        let q = search_q.get_untracked();
        if !q.trim().is_empty() {
            run_search(&q);
        }
    });

    let on_bulk_click = move |ev: leptos::ev::MouseEvent| {
        let Some(btn) = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|el| el.closest("[data-bulk-vis]").ok().flatten())
        else {
            return;
        };
        let raw = btn.get_attribute("data-bulk-vis").unwrap_or_default();
        let explicit_vis = match raw.as_str() {
            "always" => Some(CounterVis::Always),
            "never" => Some(CounterVis::Never),
            "auto" => Some(CounterVis::Auto),
            "reset" => None,
            _ => return,
        };
        let cur_masks = masked.map(|s| s.get_untracked());
        let targets = bulk_target_ids(&search_q.get_untracked(), &cur_masks);
        if targets.is_empty() {
            return;
        }
        let (backup, merged) = ctx.state.with_untracked(|s| {
            let empty = CounterModes::default();
            let (saved, ui_mode) = match s.as_deref() {
                Some(s) => (&s.settings.counter_modes, s.settings.ui_mode),
                None => (&empty, UiMode::Normal),
            };
            let vis = explicit_vis.unwrap_or_else(|| mode_default_vis(ui_mode));
            with_pending(|p| {
                let backup = p.clone();
                apply_bulk_pending(p, &targets, vis);
                (backup, p.merged(saved))
            })
        });
        rev.update(|r| *r += 1);
        spawn_local(async move {
            if write_setting(tr, json!({ "counterModes": merged })).await {
                return;
            }
            with_pending(|p| *p = backup);
            rev.update(|r| *r += 1);
        });
    };

    let folds_view = COUNTER_SECTIONS
        .iter()
        .enumerate()
        .map(|(i, &section)| fold_view(tr, table, masked[i], i, section).into_any())
        .collect_view();

    view! {
        <p class="hnt hint" data-i18n="settings.counterModesHint">
            {tr.t("settings.counterModesHint")}
        </p>
        <label class="counter-modes-search">
            <span class="t-meta t-3" data-i18n="settings.counterSearch">
                {tr.t("settings.counterSearch")}
            </span>
            <span class="input-wrap">
                {icon("i-search", "ic prefix")}
                <input
                    type="search"
                    id="counter-modes-search"
                    data-i18n-placeholder="settings.counterSearchPh"
                    placeholder=tr.t("settings.counterSearchPh")
                    on:input=on_search
                />
            </span>
        </label>
        <fieldset class="counter-modes-wrap" on:change=on_change>
            <legend data-i18n="settings.counterModes">{tr.t("settings.counterModes")}</legend>
            <p class="hnt hint" id="counter-modes-changed">
                {super::dom::hl_slot(query, note)}
            </p>
            <div class="counter-modes-bulk" role="group" on:click=on_bulk_click>
                <button
                    type="button"
                    class="btn ghost xs"
                    data-bulk-vis="auto"
                    data-i18n="settings.counterBulkAuto"
                >
                    {tr.t("settings.counterBulkAuto")}
                </button>
                <button
                    type="button"
                    class="btn ghost xs"
                    data-bulk-vis="always"
                    data-i18n="settings.counterBulkAlways"
                >
                    {tr.t("settings.counterBulkAlways")}
                </button>
                <button
                    type="button"
                    class="btn ghost xs"
                    data-bulk-vis="never"
                    data-i18n="settings.counterBulkNever"
                >
                    {tr.t("settings.counterBulkNever")}
                </button>
                <button
                    type="button"
                    class="btn ghost xs"
                    data-bulk-vis="reset"
                    data-i18n="settings.counterBulkReset"
                >
                    {tr.t("settings.counterBulkReset")}
                </button>
            </div>
            <div id="counter-modes" class="counter-modes">
                <span class="cm-head"></span>
                <span>{tr.t(side_label_key(CounterSide::Mine))}</span>
                <span>{tr.t(side_label_key(CounterSide::Opp))}</span>
            </div>
            {folds_view}
        </fieldset>
    }
}

#[cfg(test)]
mod tests {
    use hm_contract::counters_ui::PendingCounterModes;
    use hm_contract::types::CounterSideModes;

    use super::*;

    /// 渲染用的 `(节序, 行序)` 与 `counter_table` 的下标逐项对上（格值按下标取，错一位整列串行）；
    /// 当前五节行数为 5 / 25 / 7 / 12 / 40；TwoMana 归入对局节。
    #[test]
    fn render_order_matches_the_table_indices() {
        let table = counter_table(
            &CounterModes::default(),
            UiMode::Normal,
            &PendingCounterModes::default(),
        );
        let mut counts = Vec::new();
        for (i, &section) in COUNTER_SECTIONS.iter().enumerate() {
            let ids: Vec<SpecialCounterId> = section_ids(section).collect();
            let rows: Vec<SpecialCounterId> = table.sections[i].rows.iter().map(|r| r.id).collect();
            assert_eq!(ids, rows, "第 {i} 节");
            assert_eq!(table.sections[i].section, section);
            counts.push(ids.len());
        }
        assert_eq!(counts, [12, 34, 11, 13, 52]);
    }

    /// 搜索掩码按节：每节的位恰是本节行序 0..n，单节不过 128 行（见 [`SearchMasks`]），各节合起来是全部计数器。
    #[test]
    fn each_section_fits_its_mask() {
        let mut total = 0;
        for &section in &COUNTER_SECTIONS {
            let n = section_ids(section).count();
            assert!(
                n <= u128::BITS as usize,
                "{section:?} 有 {n} 行，超过一节掩码的位数"
            );
            let bits = section_bits(section);
            assert_eq!(
                (bits.trailing_ones() as usize, bits.count_ones() as usize),
                (n, n)
            );
            total += n;
        }
        assert_eq!(total, SPECIAL_COUNTER_IDS.len());
    }

    /// 一行有没有被搜索藏起（按 `(节序, 行序)` 查本节掩码）。
    fn hidden(masks: &SearchMasks, id: SpecialCounterId) -> bool {
        COUNTER_SECTIONS.iter().zip(masks).any(|(&s, &mask)| {
            section_ids(s)
                .position(|c| c == id)
                .is_some_and(|j| mask & (1u128 << j) != 0)
        })
    }

    /// 名字、id 或双语关联卡名命中即露；空白查询全露；批量切换按过滤范围写入且对手不可用格保持 Auto。
    #[test]
    fn search_hides_rows_and_folds_like_ts() {
        let zh = |id: SpecialCounterId| match id {
            SpecialCounterId::Dragons => "龙".to_owned(),
            SpecialCounterId::DragonsSummoned => "召唤龙".to_owned(),
            SpecialCounterId::DragonsInHand => "手牌龙".to_owned(),
            other => other.as_str().to_owned(),
        };
        let extra = |id: SpecialCounterId| match id {
            SpecialCounterId::Protoss => "阿塔尼斯 Artanis 高阶圣堂武士".to_owned(),
            _ => String::new(),
        };
        assert_eq!(search_masks("   ", zh, extra), [0; 5]);
        let masks = search_masks(" 龙 ", zh, extra);
        let tribe = section_bits(CounterSection::Tribe);
        let visible: Vec<SpecialCounterId> = SPECIAL_COUNTER_IDS
            .into_iter()
            .filter(|&id| !hidden(&masks, id))
            .collect();
        assert_eq!(
            visible,
            [
                SpecialCounterId::Dragons,
                SpecialCounterId::DragonsSummoned,
                SpecialCounterId::DragonsInHand
            ]
        );
        assert!(!fold_hidden(masks[3], tribe));
        assert!(fold_hidden(masks[0], section_bits(CounterSection::Turn)));
        assert_eq!(folds_with_hits(&masks), 1 << 3, "只有部落一节有命中");
        assert_eq!(bulk_target_ids(" 龙 ", &masks), visible);
        assert_eq!(bulk_target_ids("", &masks).len(), SPECIAL_COUNTER_IDS.len());

        let mut pending = PendingCounterModes::default();
        apply_bulk_pending(&mut pending, &visible, CounterVis::Always);
        let merged = pending.merged(&CounterModes::default());
        assert_eq!(merged[&SpecialCounterId::Dragons].mine, CounterVis::Always);
        assert_eq!(merged[&SpecialCounterId::Dragons].opp, CounterVis::Always);
        assert_eq!(
            merged[&SpecialCounterId::DragonsInHand].mine,
            CounterVis::Always
        );
        assert_eq!(
            merged[&SpecialCounterId::DragonsInHand].opp,
            CounterVis::Auto,
            "对手不可得侧批量写仍保持 Auto"
        );

        let by_kw = search_masks("artanis", zh, extra);
        assert!(!hidden(&by_kw, SpecialCounterId::Protoss));
        assert!(hidden(&by_kw, SpecialCounterId::Fatigue));

        // id 也算（英文 id 小写包含）
        let by_id = search_masks("CORPSES", |_| String::new(), |_| String::new());
        assert!(!hidden(&by_id, SpecialCounterId::Corpses));
        assert!(!hidden(&by_id, SpecialCounterId::CorpsesSpent));
        assert!(hidden(&by_id, SpecialCounterId::Fatigue));
        assert_eq!(folds_with_hits(&[0; 5]), 0b1_1111, "空查询五节都算有行");
    }

    /// 首帧展开态只看含已改动的节；之后手动开合按位改。
    #[test]
    fn first_frame_opens_only_changed_sections() {
        let saved: CounterModes = [(
            SpecialCounterId::Dragons,
            CounterSideModes {
                mine: CounterVis::Auto,
                opp: CounterVis::Never,
            },
        )]
        .into_iter()
        .collect();
        let table = counter_table(&saved, UiMode::Normal, &PendingCounterModes::default());
        assert_eq!(default_open_bits(&table), 1 << 3);
        assert_eq!(with_fold(1 << 3, 0, true), 0b1001);
        assert_eq!(with_fold(0b1001, 3, false), 0b0001);
        assert_eq!(with_fold(0b0001, 0, true), 0b0001);
    }

    /// 格值按 `(节序, 行序)` 取：待确认层优先于落盘，对手侧不可得的格照样有值（下拉 disabled 由契约判）。
    #[test]
    fn cells_read_saved_merged_with_pending() {
        let saved: CounterModes = [(
            SpecialCounterId::Spells,
            CounterSideModes {
                mine: CounterVis::Always,
                opp: CounterVis::Auto,
            },
        )]
        .into_iter()
        .collect();
        let mut pending = PendingCounterModes::default();
        pending.set(
            SpecialCounterId::Spells,
            CounterSide::Opp,
            CounterVis::Never,
        );
        let table = counter_table(&saved, UiMode::Normal, &pending);
        let turn: Vec<SpecialCounterId> = section_ids(CounterSection::Turn).collect();
        let at = (
            0,
            turn.iter()
                .position(|&id| id == SpecialCounterId::Spells)
                .unwrap(),
        );
        let mine = cell_of(&table, at, CounterSide::Mine).unwrap();
        let opp = cell_of(&table, at, CounterSide::Opp).unwrap();
        assert_eq!((mine.value, mine.pending), (CounterVis::Always, false));
        assert_eq!((opp.value, opp.pending), (CounterVis::Never, true));
        assert!(cell_of(&table, (5, 0), CounterSide::Mine).is_none());
        assert!(cell_of(&table, (0, 99), CounterSide::Mine).is_none());
    }

    /// `data-counter-side` 往返；认不出的一律按我方。
    #[test]
    fn side_attribute_round_trips() {
        for side in [CounterSide::Mine, CounterSide::Opp] {
            assert_eq!(side_from_attr(side_str(side)), side);
        }
        assert_eq!(side_from_attr(""), CounterSide::Mine);
        assert_eq!(side_from_attr("OPP"), CounterSide::Mine);
    }

    /// [`settled_memo`] 热帧（整帧换了、设置没变）不重算；落盘设置
    /// 变了、待确认层修订号变了才重算，且读到的是最新一帧。
    #[test]
    fn hot_frames_do_not_rerun_settings_memos() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let owner = Owner::new();
        owner.with(|| {
            let saved = RwSignal::new(SettingsMap::default());
            let frame = Memo::new(move |_| saved.get());
            let state = RwSignal::new(Some(Arc::new(1_u32)));
            let rev = RwSignal::new(0_u64);
            let runs = Arc::new(AtomicUsize::new(0));
            let memo = settled_memo(frame, state, move || rev.track(), {
                let runs = Arc::clone(&runs);
                move |s: &Option<Arc<u32>>| {
                    runs.fetch_add(1, Ordering::Relaxed);
                    s.as_deref().copied()
                }
            });
            let runs = move || runs.load(Ordering::Relaxed);

            assert_eq!((memo.get(), runs()), (Some(1), 1));
            state.set(Some(Arc::new(2)));
            assert_eq!((memo.get(), runs()), (Some(1), 1), "热帧：设置没变不重算");
            let mut changed = serde_json::Map::new();
            changed.insert("uiMode".to_owned(), json!("expert"));
            saved.set(Arc::new(changed.clone()));
            assert_eq!(
                (memo.get(), runs()),
                (Some(2), 2),
                "落盘设置变：重算、读最新帧"
            );
            saved.set(Arc::new(changed));
            assert_eq!(
                (memo.get(), runs()),
                (Some(2), 2),
                "同内容的落盘设置（按值去重）不重算"
            );
            rev.update(|r| *r += 1);
            state.set(None);
            assert_eq!((memo.get(), runs()), (None, 3), "待确认层修订号变：重算");
        });
    }
}
