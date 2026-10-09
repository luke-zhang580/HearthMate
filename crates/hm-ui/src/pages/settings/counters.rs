//! 设置页「计数器」组（M-08 ①，WASM 批 3；对照 `src/renderer/src/settingsCounters.ts` 与 `index.html`
//! `#tab-settings` 里 `details.settings-fold[data-group="counters"]` 的内容）。
//!
//! [`CountersSection`] 渲染计数器组 `<summary>` **之后**的三块（组的折叠外壳 / 组标题 / 导航锚点归设置页骨架）：
//! `p.hnt.hint` 说明、`label.counter-modes-search` 搜索框、`fieldset.counter-modes-wrap`（`#counter-modes-changed`
//! 总述、`#counter-modes` 表头、五个 `details.fold[data-tone]` 小节，57 行 × 我方 / 对手两个三态下拉）。
//!
//! 规则一律调 `hm_contract::counters_ui`，前端不复刻：
//! - 每格显示值 / 「已改动」/ 小节标题 / 总述 / 首帧展开态 = [`counter_table`]（落盘 ⊕ 待确认层）；
//! - 待确认层是窗口级的同一份（`pages::counter_pending`，首启第 5 步与设置页模式开关的 `set-ui-mode` 也读它）：
//!   下拉 change → `set` 后以 `merged` 整表提交 `set-setting { counterModes }`；失败 `clear` + toast
//!   `settings.saveFailed` + 那一格留 tip；新帧到达先 `reconcile` 撤掉已追平的格（TS `syncCounterModesUi`）；
//! - 搜索逐行命中 = [`counter_row_matches`]；有命中的小节展开、无命中的整节收起（TS `applyCounterSearch`）。
//!
//! TS 这一组没有「批量改 / 复位」按钮：成批改写只有两条路，都不在本组的 DOM 里——单格改动按整表提交（上面的
//! `merged`），界面模式切换由模式开关行经 `counter_pending::ui_mode_request` 让宿主整表改写；回退靠 `clear`（提交
//! 失败）与 `reconcile`（宿主回流）。DOM 照 TS 1:1，不另加控件。
//!
//! 体积（写法规约 W-0 / W-1 / W-2）：114 个下拉只有一个格函数 [`cell_view`]，change 委托在 `fieldset` 上按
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

use crate::app::{set_native_title, use_app};
use crate::i18n::Tr;
use crate::pages::counter_pending::with_pending;
use crate::pages::icon;
use crate::pages::status_page::write_setting;
use crate::ui_text;

use super::SettingsMap;

thread_local! {
    /// 五个小节的展开位（bit i = `COUNTER_SECTIONS[i]`）；`None` = 还没按首帧设置定过（TS `toneFoldsInitialized`）。
    /// 窗口级：TS 的折叠是常驻 DOM，切页再回来保持用户手动开合；这里页面卸掉后照样记得。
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

/// 回读 `data-counter-side`（TS `sel.dataset.counterSide === 'opp' ? 'opp' : 'mine'`）。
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

/// 一行在搜索掩码里的位（`SPECIAL_COUNTER_IDS` 的下标；57 < 64）。
fn row_bit(id: SpecialCounterId) -> u64 {
    SPECIAL_COUNTER_IDS
        .iter()
        .position(|&c| c == id)
        .map_or(0, |i| 1u64 << i)
}

/// 一节全部行的位。
fn section_bits(section: CounterSection) -> u64 {
    section_ids(section).fold(0, |m, id| m | row_bit(id))
}

/// 搜索要藏起的行（TS `applyCounterSearch`：`!!q && !name.includes(q) && !id.includes(q)`）。`name_of` 给按界面语言
/// 取好的计数器名；空查询（去首尾空白后）一行都不藏。
fn search_mask(query: &str, name_of: impl Fn(SpecialCounterId) -> String) -> u64 {
    if query.trim().is_empty() {
        return 0;
    }
    SPECIAL_COUNTER_IDS
        .into_iter()
        .enumerate()
        .filter(|&(_, id)| !counter_row_matches(id, &name_of(id), query))
        .fold(0, |m, (i, _)| m | (1u64 << i))
}

/// 小节整节收起：本节的行全被搜索藏掉（TS `fold.classList.toggle('hidden', !!q && !any)`；空查询掩码为 0）。
fn fold_hidden(mask: u64, bits: u64) -> bool {
    bits != 0 && (mask & bits) == bits
}

/// 搜索期间还有命中行的小节（TS `if (q && any) fold.open = true`）。
fn folds_with_hits(mask: u64) -> u64 {
    COUNTER_SECTIONS
        .iter()
        .enumerate()
        .filter(|&(_, &s)| (section_bits(s) & !mask) != 0)
        .fold(0, |m, (i, _)| m | (1u64 << i))
}

/// 首帧展开位：只展开含「已改动」项的小节（规范 §5.7，`CounterSectionVM.default_open`）。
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

/// 一格三态下拉（TS `visSelect`）。值随表（落盘 ⊕ 待确认层）回显；change 不在这里挂，由 `fieldset` 委托。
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

/// 一行（TS `ensureCounterModesUi` 的 `.cm-row`）：搜索藏行时 `hidden` 属性与 `.hidden` 类一起挂（作者样式给
/// `.cm-row` 写了 `display: contents`，光靠 `hidden` 盖不住）。
fn row_view(
    tr: Tr,
    table: Memo<CounterTableVM>,
    masked: RwSignal<u64>,
    id: SpecialCounterId,
    at: (usize, usize),
) -> impl IntoView {
    let key = id.as_str();
    let bit = row_bit(id);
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

/// 一个小节 `details.fold[data-tone]`（TS `syncToneFolds`）：`<summary>` 是标题（「回合（3）· 已改动 1 项」），
/// `data-changed` 是本节已改动行数；展开态读窗口级记录（首帧按「有改动才展开」定），用户开合经 `toggle` 记回去。
fn fold_view(
    tr: Tr,
    table: Memo<CounterTableVM>,
    masked: RwSignal<u64>,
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

/// 只随落盘设置重算的记忆（LOG-r12 §6.2 P4）：订阅 `frame`（按值去重的落盘设置，热帧里设置没变就不通知）与 `also`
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
        frame.track();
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
    // 搜索藏起的行（bit = `SPECIAL_COUNTER_IDS` 下标）；只在搜索框输入时改写（TS 换语言不重放搜索）
    let masked = RwSignal::new(0u64);

    // 整张表：先按帧里的落盘值撤掉已追平的格，再派生（TS 同一轮 `syncCounterModesUi` 里先撤层再 `syncToneFolds`）。
    // 只随落盘设置（`env.frame` 按值去重）与待确认层修订号重算——LOG-r12 §6.2 P4：此前订阅整帧，每个热帧都重建 57 行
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
    // `#counter-modes-changed` 在 `.counter-modes-wrap` 单元里，是 TS `highlightUnit` 会画的 `.hnt` 槽（LOG-r12 §6.2 ④）
    let query = env.query;

    // 一个 change 委托管 114 个下拉（TS `visSelect` 的 change）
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
            // 失败已由 write_setting 落日志并 toast `settings.saveFailed`（TS `counterModeSaveFailed` 的 toast）
            if write_setting(tr, json!({ "counterModes": merged })).await {
                return;
            }
            with_pending(|p| p.clear(id, side));
            rev.update(|r| *r += 1);
            // 就地留一条 tip（TS `setTip(sel, msg)`）
            let msg = tr
                .now()
                .text_or("settings.saveFailed", "Failed to save setting");
            let _tip = sel.set_attribute("data-tip", &msg);
            set_native_title(&sel, Some(msg.as_str()));
        });
    };

    // 搜索（TS `applyCounterSearch`）：只露命中的行；有命中的小节自动展开、无命中的整节收起
    let on_search = move |ev: web_sys::Event| {
        let query = event_target_value(&ev);
        let dict = tr.now();
        let mask = search_mask(&query, |id| dict.text(&counter_label_key(id)));
        if !query.trim().is_empty() {
            set_folds(folds() | folds_with_hits(mask));
        }
        masked.set(mask);
    };

    let folds_view = COUNTER_SECTIONS
        .iter()
        .enumerate()
        .map(|(i, &section)| fold_view(tr, table, masked, i, section).into_any())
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
    /// 节内行数 3 / 16 / 7 / 11 / 20（settingsR5Dom「57 行按 tone 分进五个小节」）。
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
        assert_eq!(counts, [3, 16, 7, 11, 20]);
    }

    /// 搜索掩码：五节的位互不相交、合起来正好 57 行。
    #[test]
    fn section_bits_partition_the_rows() {
        let mut all = 0u64;
        for &section in &COUNTER_SECTIONS {
            let bits = section_bits(section);
            assert_eq!(all & bits, 0, "{section:?} 与前面的节重叠");
            all |= bits;
        }
        assert_eq!(all, (1u64 << SPECIAL_COUNTER_IDS.len()) - 1);
        assert_eq!(row_bit(SpecialCounterId::Fatigue), 1);
        assert_eq!(row_bit(SpecialCounterId::Died), 2);
    }

    /// TS `applyCounterSearch`：名字或 id 命中即露；空白查询全露；命中的小节展开、整节无命中的收起。
    #[test]
    fn search_hides_rows_and_folds_like_ts() {
        let zh = |id: SpecialCounterId| match id {
            SpecialCounterId::Dragons => "龙".to_owned(),
            SpecialCounterId::DragonsSummoned => "召唤龙".to_owned(),
            SpecialCounterId::DragonsInHand => "手牌龙".to_owned(),
            other => other.as_str().to_owned(),
        };
        assert_eq!(search_mask("   ", zh), 0);
        let mask = search_mask(" 龙 ", zh);
        let tribe = section_bits(CounterSection::Tribe);
        let visible: Vec<SpecialCounterId> = SPECIAL_COUNTER_IDS
            .into_iter()
            .filter(|&id| (mask & row_bit(id)) == 0)
            .collect();
        assert_eq!(
            visible,
            [
                SpecialCounterId::Dragons,
                SpecialCounterId::DragonsSummoned,
                SpecialCounterId::DragonsInHand
            ]
        );
        assert!(!fold_hidden(mask, tribe));
        assert!(fold_hidden(mask, section_bits(CounterSection::Turn)));
        assert_eq!(folds_with_hits(mask), 1 << 3, "只有部落一节有命中");
        // id 也算（英文 id 小写包含）
        let by_id = search_mask("CORPSES", |_| String::new());
        assert_eq!(by_id & row_bit(SpecialCounterId::Corpses), 0);
        assert_eq!(by_id & row_bit(SpecialCounterId::CorpsesSpent), 0);
        assert_ne!(by_id & row_bit(SpecialCounterId::Fatigue), 0);
        assert_eq!(folds_with_hits(0), 0b1_1111, "空查询五节都算有行");
    }

    /// 首帧展开态只看含已改动的节；之后手动开合按位改（TS `toneFoldsInitialized`）。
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

    /// 格值按 `(节序, 行序)` 取：待确认层优先于落盘（R-16），对手侧不可得的格照样有值（下拉 disabled 由契约判）。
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

    /// `data-counter-side` 往返；认不出的一律按我方（TS 口径）。
    #[test]
    fn side_attribute_round_trips() {
        for side in [CounterSide::Mine, CounterSide::Opp] {
            assert_eq!(side_from_attr(side_str(side)), side);
        }
        assert_eq!(side_from_attr(""), CounterSide::Mine);
        assert_eq!(side_from_attr("OPP"), CounterSide::Mine);
    }

    /// 源码里从 `from` 起到其后第一个 `to` 之间的一段（源码锁用）。
    fn between<'a>(src: &'a str, from: &str, to: &str) -> &'a str {
        let start = src
            .find(from)
            .unwrap_or_else(|| panic!("源码里找不到 `{from}`"));
        let rest = &src[start..];
        &rest[..rest.find(to).unwrap_or(rest.len())]
    }

    /// LOG-r12 §6.2 P4（A10 计数器表部分由源码锁改行为）：[`settled_memo`] 热帧（整帧换了、设置没变）不重算；落盘设置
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

    /// A10 待裁（非 K）：B 需把 skin.rs / gallery.rs 的记忆改用 [`settled_memo`]（不在 R2 范围）。
    /// LOG-r12 §6.2 P4 余下两处：
    /// 皮肤原因行签名、画廊三个标记只订阅落盘设置，整帧只 `with_untracked` 读；「恢复上一个」从快照槽位派生。
    #[test]
    fn skin_memos_follow_only_settled_settings() {
        let notes = between(
            include_str!("skin.rs"),
            "fn install_live_notes(",
            "Effect::new(",
        );
        assert!(
            notes.contains("env.frame.track();"),
            "原因行签名没订阅落盘设置"
        );
        assert!(notes.contains("env.app.tr.tracked()"), "换语言不重算原因行");
        assert!(notes.contains("state.with_untracked("));
        assert!(!notes.contains("state.with(|"), "原因行签名又订阅整帧了");

        let marks = between(
            include_str!("skin/gallery.rs"),
            "pub(super) fn gallery(",
            "let cards =",
        );
        assert_eq!(marks.matches("frame.track();").count(), 2, "槽位 / 选中项");
        assert!(!marks.contains("state.with(|"), "画廊标记又订阅整帧了");
        let restore = between(marks, "restore_on:", "query:");
        assert!(
            restore.contains("slot.with(") && !restore.contains("state"),
            "「恢复上一个」可用态要从快照槽位派生"
        );
    }
}
