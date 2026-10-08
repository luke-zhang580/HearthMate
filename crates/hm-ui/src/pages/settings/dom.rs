//! 设置页对 DOM 的命令式小段（与 TS 同算法）：搜索过滤（TS `applySettingsFilter` / `settingUnits`）与命中词高亮槽
//! （TS `highlightUnit`）、深链露出与收回（TS `revealSettingAnchor` / `clearRevealedSettingFolds`）、左侧导航随滚动高亮
//! （TS `bindSettingsNav` 的 IntersectionObserver 观察带）、按钮 loading、剪贴板、底图缩略图地址（改写交
//! `crate::skin::host_bg_image_css`）。
//!
//! 过滤单元里有计数器 / 皮肤两包渲染的节点，只能按选择器扫；`querySelectorAll` / `scrollIntoView(options)` /
//! `navigator.clipboard` / `IntersectionObserver` 这些 web-sys 没开特性的 API 一律经 `js_sys::Reflect` 调，不改 Cargo.toml。

use std::cell::{Cell, RefCell};

use js_sys::{Array, Function, Object, Promise, Reflect};
use leptos::prelude::*;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::Element;

use super::SettingsCtx;
use crate::bridge;
use crate::i18n::I18n;
use crate::pages::{attr_selector, js_num};

/// 过滤单元（TS `settingUnits`）：整行优先，行内的说明不单独藏。
const UNIT_SELECTOR: &str =
    ".setting-row, .row, .hint, .btn-row, .counter-modes-wrap, .skin-presets, .fold";

thread_local! {
    /// 当前设置页的导航高亮信号（页面卸载时清掉；滚动监听只装一次、伴随整个页面生命周期）
    static NAV: Cell<Option<RwSignal<String>>> = const { Cell::new(None) };
    static NAV_BOUND: Cell<bool> = const { Cell::new(false) };
    /// 点导航后的「导航锁」截止时刻（ms，IR2-E-14）：平滑滚动途中不让观察带把高亮改回途经的组
    static NAV_LOCK: Cell<f64> = const { Cell::new(0.0) };
    /// 设置页在时观察分组折叠块的 IntersectionObserver（回调与它同寿命；页面卸载时断开）
    static NAV_IO: RefCell<Option<NavObserver>> = const { RefCell::new(None) };
    /// 元数据回包前到达的深链锚点（行还没铺出来）
    static DEFERRED: RefCell<Option<String>> = const { RefCell::new(None) };
    /// 上一次过滤时的形态（普通 → 专家那一下摘掉深链露出的标记，TS `exitNormalLayout`）
    static WAS_NORMAL: Cell<bool> = const { Cell::new(false) };
}

/// 深链临时露出的标记（TS `dataset.hmRevealed`）。
const REVEALED_ATTR: &str = "data-hm-revealed";
/// 打了露出标记的全部节点（TS `querySelectorAll('[data-hm-revealed]')`，全文档）。
const REVEALED_SEL: &str = "[data-hm-revealed]";
/// 普通形态下「另有 N 项在专家模式下」要数的组：藏着的折叠组，深链临时露出的那组已经可见、不算（TS `hiddenMatchCount`）。
const HIDDEN_FOLDS_SEL: &str = "#tab-settings .settings-fold:not([data-hm-revealed])";
/// 普通形态下保持露出的组（TS `enterNormalLayout` 只藏 `:not([data-hm-revealed])` 的组）。
const REVEALED_FOLDS_SEL: &str = "#tab-settings .settings-fold[data-hm-revealed]";

pub(super) fn document() -> Option<web_sys::Document> {
    web_sys::window()?.document()
}

fn js_call(target: &JsValue, method: &str, args: &[&JsValue]) -> Option<JsValue> {
    let list = Array::new();
    for arg in args {
        list.push(arg);
    }
    bridge::call_js_method(target, method, &list).ok()
}

/// `root.querySelectorAll(selector)`（文档序）。
fn select_all(root: &JsValue, selector: &str) -> Vec<Element> {
    js_call(root, "querySelectorAll", &[&JsValue::from_str(selector)])
        .map(|list| {
            Array::from(&list)
                .iter()
                .filter_map(|n| n.dyn_into::<Element>().ok())
                .collect()
        })
        .unwrap_or_default()
}

/// 直接子元素。
pub(super) fn children(el: &Element) -> Vec<Element> {
    let list = el.children();
    (0..list.length()).filter_map(|i| list.item(i)).collect()
}

/// 藏 / 露（TS `setHidden`：`hidden` 属性压不过作者样式里的 `display`，同时挂 `.hidden`）。
pub(super) fn set_hidden(el: &Element, hide: bool) {
    let _toggled = el.toggle_attribute_with_force("hidden", hide);
    let _class = el.class_list().toggle_with_force("hidden", hide);
}

fn is_hidden(el: &Element) -> bool {
    el.has_attribute("hidden") || el.class_list().contains("hidden")
}

/* ───────────────────────── 搜索过滤 ───────────────────────── */

/// 命中词高亮的纯文本槽（TS `highlightUnit` 画过滤单元**后代**里的 `.lbl` / `.hnt` / `.name` / `.desc`；口径同 TS：搜索词
/// 已去首尾空白转小写，原文小写后找第一处，不做拼音）：文字随取词闭包与搜索词更新，命中段包 `<mark>`。
///
/// 文字闭包先装箱，所有槽共用这一个响应式闭包类型（体积：每个不同类型的 `move ||` 子节点都要单独实例化一份 RenderEffect）。
/// TS 只在露出的单元里画；这里命中即画——藏着的单元看不见，差别只在普通形态下深链露出的组（TS 不把它当过滤宿主，
/// 不过滤也不画；这里同样不过滤，但命中词照画）。
pub(super) fn hl_slot(
    query: RwSignal<String>,
    text: impl Fn() -> String + Send + 'static,
) -> AnyView {
    let text: Box<dyn Fn() -> String + Send> = Box::new(text);
    (move || super::rows::hl(text(), &query.get())).into_any()
}

/// 固定文字的高亮槽（皮肤卡的名称 / 说明）：同一个闭包类型，多处共用一份实例化。
pub(super) fn hl_owned(query: RwSignal<String>, text: String) -> AnyView {
    hl_slot(query, move || text.clone())
}

/// 一个宿主里的过滤单元：命中选择器、且不在另一个单元里面的（文档序里祖先先出现，只比最近收下的那个即可）。
fn units(host: &Element) -> Vec<Element> {
    let mut out: Vec<Element> = Vec::new();
    for el in select_all(host.as_ref(), UNIT_SELECTOR) {
        if out
            .last()
            .is_some_and(|last| last.contains(Some(el.as_ref())))
        {
            continue;
        }
        out.push(el);
    }
    out
}

/// 单元是否命中当前查询面（TS `unitMatches`：可见文字 + `data-keywords` + `data-keywords-key` 的别名，且「只看新增」时
/// 单元本身或里面有 `data-new-current`）。
fn unit_matches(unit: &Element, q: &str, new_only: bool, dict: &I18n) -> bool {
    if new_only
        && !unit.has_attribute("data-new-current")
        && unit
            .query_selector("[data-new-current]")
            .ok()
            .flatten()
            .is_none()
    {
        return false;
    }
    if q.is_empty() {
        return true;
    }
    let alias = unit
        .get_attribute("data-keywords-key")
        .map(|k| dict.text(&k))
        .unwrap_or_default();
    let text = format!(
        "{} {} {alias}",
        unit.text_content().unwrap_or_default(),
        unit.get_attribute("data-keywords").unwrap_or_default()
    );
    text.to_lowercase().contains(q)
}

/// 过滤一遍（TS `applySettingsFilter`）：专家形态逐组扫、没有命中的组整组收起、有命中的组展开；普通形态只扫平铺容器，
/// 另数藏起来的组里还有多少条命中（深链临时露出的组不算），交给过滤脚注。
///
/// 形态刚切换时先照 TS `applyUiModeLayout` 处置深链露出的标记（R12-X3，见 [`reveal_upkeep`]）：设置页的过滤 Effect 订阅
/// `normal`，每次切形态都会在 DOM 落定后的 rAF 里跑到这里。
pub(super) fn apply_filter(env: SettingsCtx) {
    let (Some(q), Some(new_only), Some(normal)) = (
        env.query.try_get_untracked(),
        env.new_only.try_get_untracked(),
        env.normal.try_get_untracked(),
    ) else {
        return;
    };
    let Some(doc) = document() else {
        return;
    };
    let (drop_marks, reshow) = reveal_upkeep(WAS_NORMAL.replace(normal), normal);
    if drop_marks {
        unreveal(&doc, false);
    }
    if reshow {
        for fold in select_all(doc.as_ref(), REVEALED_FOLDS_SEL) {
            set_hidden(&fold, false);
        }
    }
    let dict = env.app.tr.now();
    let filtering = !q.is_empty() || new_only;
    let hosts = if normal {
        doc.get_element_by_id("settings-normal")
            .into_iter()
            .collect::<Vec<_>>()
    } else {
        select_all(doc.as_ref(), "#tab-settings .settings-fold")
    };
    let mut shown: usize = 0;
    for host in &hosts {
        let mut any = false;
        for unit in units(host) {
            let show = unit_matches(&unit, &q, new_only, &dict);
            set_hidden(&unit, !show);
            if show {
                any = true;
                shown += 1;
            }
        }
        // 平铺容器本身不整体收起：普通模式只有它一个宿主，收了就是白屏
        if let Some(fold) = host.dyn_ref::<web_sys::HtmlDetailsElement>() {
            set_hidden(host, filtering && !any);
            if filtering && any {
                fold.set_open(true);
            }
        }
    }
    let hidden: usize = if normal {
        select_all(doc.as_ref(), HIDDEN_FOLDS_SEL)
            .iter()
            .map(|fold| {
                units(fold)
                    .iter()
                    .filter(|u| unit_matches(u, &q, new_only, &dict))
                    .count()
            })
            .sum()
    } else {
        0
    };
    env.note.try_set((filtering, shown, hidden));
}

/* ───────────────────────── 深链 ───────────────────────── */

/// 深链前就地露出锚点（TS `revealSettingAnchor`；壳在 `highlight_anchor` 之前调）：祖先链上的 `<details>` 展开；在设置页
/// 范围内摘掉 `.hidden`（普通模式整组收起）并打 `data-hm-revealed`——不改 uiMode、不落盘，排障入口不必先懂「模式」。
/// 设置页别处的 `.hidden` 各有理由，不碰。锚点不在（设置页首次打开、元数据还在路上）时记下，元数据到了重发一次深链。
///
/// 收回（R12-X3，与 TS 同时机）：壳的切页入口每次先调 [`clear_revealed`]（TS `activateTab` → `clearRevealedSettingFolds`，
/// 含同页再点、同页深链），退出普通形态时在 [`apply_filter`] 里摘标（TS `exitNormalLayout`）；离开设置页整页卸载。
/// 「查看」（TS `revealExpertActive`）连露几行、不先收回，同 TS。
pub(crate) fn reveal_anchor(anchor: &str) -> bool {
    let Some(doc) = document() else {
        return false;
    };
    let Some(el) = doc.get_element_by_id(anchor) else {
        if doc.get_element_by_id("tab-settings").is_some() && !super::schema_cached() {
            DEFERRED.with_borrow_mut(|slot| *slot = Some(anchor.to_owned()));
        }
        return false;
    };
    let in_settings = el.closest("#tab-settings").ok().flatten().is_some();
    let mut node = Some(el);
    while let Some(p) = node {
        if let Some(details) = p.dyn_ref::<web_sys::HtmlDetailsElement>() {
            details.set_open(true);
        }
        if in_settings && p.class_list().contains("hidden") {
            let _marked = p.set_attribute(REVEALED_ATTR, "1");
            set_hidden(&p, false);
        }
        if p.id() == "tab-settings" {
            break;
        }
        node = p.parent_element();
    }
    true
}

/// 收回上一次深链临时露出的节点（TS `clearRevealedSettingFolds`）：壳的切页入口 `activate` 每次都先调（导航点击、深链，
/// 含同页再点 / 同页深链），本次深链要露的在页签上屏后的 rAF 里重新露。摘标；仍是普通形态（平铺容器 `#settings-normal`
/// 只在普通形态渲染）时藏回去——折叠组的 `class:hidden` 记着的正是「藏」，这里把 [`reveal_anchor`] 命令式摘掉的补回。
/// 不在设置页时文档里没有标记，空转。
pub(crate) fn clear_revealed() {
    if let Some(doc) = document() {
        let normal = doc.get_element_by_id("settings-normal").is_some();
        unreveal(&doc, normal);
    }
}

/// 摘掉全部深链露出标记；`rehide` 时把节点藏回去（TS `setHidden(el, true)`）。
fn unreveal(doc: &web_sys::Document, rehide: bool) {
    for el in select_all(doc.as_ref(), REVEALED_SEL) {
        let _removed = el.remove_attribute(REVEALED_ATTR);
        if rehide {
            set_hidden(&el, true);
        }
    }
}

/// 过滤时（形态可能刚变）对深链露出标记的处置，返回（摘掉全部标记, 让打了标的折叠组露出）——TS `applyUiModeLayout`：
/// - 普通 → 专家：`exitNormalLayout` 摘掉全部标记（专家形态折叠组本来都露着；留着会让下次切回普通时那一组被
///   `class:hidden` 藏回去、却又不算进「另有 N 项」）；
/// - 普通形态下：`enterNormalLayout` 只藏 `:not([data-hm-revealed])` 的组；这里的 `class:hidden` 一切到普通就整组都藏，
///   对打了标的组补一次露出（平时它们本来就露着，空转）。
fn reveal_upkeep(was_normal: bool, normal: bool) -> (bool, bool) {
    (was_normal && !normal, normal)
}

/// 取走延后的深链锚点。
pub(super) fn take_deferred() -> Option<String> {
    DEFERRED.with_borrow_mut(Option::take)
}

/// `el.scrollIntoView({ block, behavior })`。
fn scroll_to(el: &Element, block: &str, smooth: bool) {
    let opts = Object::new();
    let _block = Reflect::set(
        &opts,
        &JsValue::from_str("block"),
        &JsValue::from_str(block),
    );
    if smooth {
        let _behavior = Reflect::set(
            &opts,
            &JsValue::from_str("behavior"),
            &JsValue::from_str("smooth"),
        );
    }
    let opts: JsValue = opts.into();
    let _scrolled = js_call(el.as_ref(), "scrollIntoView", &[&opts]);
}

/// 把锚点所在的设置行滚到视口中间（「查看」正在生效的专家设置）。
pub(super) fn scroll_row_into_view(anchor: &str) {
    let row = document()
        .and_then(|d| d.get_element_by_id(anchor))
        .and_then(|el| el.closest(".setting-row").ok().flatten());
    if let Some(row) = row {
        scroll_to(&row, "center", false);
    }
}

/* ───────────────────────── 导航 ───────────────────────── */

/// 页头吸顶时的避让量（TS `pageStickyOffsetPx('tab-settings')`，IR-E2-10）：取不到为 72；页头不 sticky 只留 16；
/// 否则页头高 + 栅格间距（CSS 变量，读不到 / 为 0 时 56 / 16）。
fn sticky_offset(doc: &web_sys::Document, win: &web_sys::Window) -> f64 {
    let tab = doc.get_element_by_id("tab-settings");
    let head = tab
        .as_ref()
        .and_then(|t| t.query_selector(".page-head").ok().flatten());
    let (Some(tab), Some(head)) = (tab, head) else {
        return 72.0;
    };
    let style = |el: &Element, prop: &str| {
        win.get_computed_style(el)
            .ok()
            .flatten()
            .and_then(|s| s.get_property_value(prop).ok())
            .unwrap_or_default()
    };
    if style(&head, "position") != "sticky" {
        return 16.0;
    }
    let px = |raw: String, fallback: f64| {
        raw.trim()
            .trim_end_matches("px")
            .parse::<f64>()
            .ok()
            .filter(|v| *v != 0.0)
            .unwrap_or(fallback)
    };
    px(style(&tab, "--hm-page-head-h"), 56.0) + px(style(&tab, "--hm-tab-gap"), 16.0)
}

/// 设置页的分组折叠块（导航高亮的观察对象，文档序）。
const FOLDS_SEL: &str = "#tab-settings .settings-fold[data-group]";
/// 点导航后锁多久（TS `NAV_LOCK_MS`）。
const NAV_LOCK_MS: f64 = 900.0;
/// 锁定期间仍在滚动就顺延到停下后多久（TS `NAV_LOCK_SETTLE_MS`）。
const NAV_LOCK_SETTLE_MS: f64 = 200.0;

/// 观察带（TS `bindSettingsNav` 的 `rootMargin`）：上沿让开吸顶页头，下沿收到视口上 40%。
fn nav_margin(offset: f64) -> String {
    format!("-{}px 0px -60% 0px", js_num(offset))
}

/// `#content` 是否已滚到底（TS `settingsScrolledToBottom`：没有可滚动余量——内容不足一屏——不算到底）。
fn at_bottom(top: i32, height: i32, client: i32) -> bool {
    height > client && top + client >= height - 2
}

fn scrolled_to_bottom() -> bool {
    document()
        .and_then(|d| d.get_element_by_id("content"))
        .is_some_and(|c| at_bottom(c.scroll_top(), c.scroll_height(), c.client_height()))
}

/// 最后一个露着的组（TS `lastVisibleGroup`：滚到底时高亮它，再短的末组也够不到观察带）。
fn last_visible_group() -> Option<String> {
    let doc = document()?;
    select_all(doc.as_ref(), FOLDS_SEL)
        .iter()
        .rev()
        .find(|f| !is_hidden(f))
        .and_then(|f| f.get_attribute("data-group"))
        .filter(|g| !g.is_empty())
}

/// 观察回调里该高亮的组（TS：正在相交的条目按 `boundingClientRect.top` 升序取首个的 `data-group`；并列取先到的，同 JS 的
/// 稳定排序）。条目 = (相交, 上沿, 组)。
fn topmost_group(entries: impl IntoIterator<Item = (bool, f64, Option<String>)>) -> Option<String> {
    entries
        .into_iter()
        .filter(|(hit, ..)| *hit)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .and_then(|(.., group)| group)
        .filter(|g| !g.is_empty())
}

/// 高亮切到 `group`：值没变不通知（导航七个按钮的高亮闭包不随每次回调重跑）；页面已卸载时空转。
fn mark_nav(group: String) {
    if let Some(nav) = NAV.get() {
        nav.maybe_update(|cur| {
            let changed = *cur != group;
            if changed {
                *cur = group;
            }
            changed
        });
    }
}

fn js_prop(target: &JsValue, key: &str) -> Option<JsValue> {
    Reflect::get(target, &JsValue::from_str(key)).ok()
}

/// IntersectionObserver 回调（TS `bindSettingsNav`）：导航锁期间不动；滚到底高亮最后一个露着的组；否则高亮这批条目里正在相交的
/// 最上面一组。条目的 `boundingClientRect` 由浏览器随回调算好，读它不强制布局。
fn on_intersect(entries: JsValue) {
    if js_sys::Date::now() < NAV_LOCK.get() {
        return;
    }
    if scrolled_to_bottom() {
        if let Some(last) = last_visible_group() {
            mark_nav(last);
            return;
        }
    }
    let entries = Array::from(&entries);
    let group = topmost_group(entries.iter().map(|entry| {
        let hit = js_prop(&entry, "isIntersecting").and_then(|v| v.as_bool());
        let top = js_prop(&entry, "boundingClientRect")
            .and_then(|r| js_prop(&r, "top"))
            .and_then(|v| v.as_f64());
        let group = js_prop(&entry, "target")
            .and_then(|t| t.dyn_into::<Element>().ok())
            .and_then(|t| t.get_attribute("data-group"));
        (hit == Some(true), top.unwrap_or(0.0), group)
    }));
    if let Some(group) = group {
        mark_nav(group);
    }
}

/// `#content` 的滚动（TS `bindSettingsNav` 的 scroll 监听）：导航锁期间顺延锁；否则只在设置页上、且已滚到底时高亮最后一组
/// （IR2-E-14）。各组的几何交给 IntersectionObserver——LOG-r12 §6.2 P3：此前每个滚动事件都 querySelectorAll、最多 7 次
/// `getBoundingClientRect`、2 次 `getComputedStyle`，值没变也通知导航按钮重跑。
fn on_scroll() {
    let now = js_sys::Date::now();
    let lock = NAV_LOCK.get();
    if now < lock {
        // 滚动还在进行就顺延，停下 200 ms 后才解锁
        NAV_LOCK.set(lock.max(now + NAV_LOCK_SETTLE_MS));
        return;
    }
    // 设置页只在 `Tab::Settings` 时挂载，NAV 在 = TS 的 `#tab-settings.active`
    if NAV.get().is_none() || !scrolled_to_bottom() {
        return;
    }
    if let Some(last) = last_visible_group() {
        mark_nav(last);
    }
}

/// 观察回调闭包与观察器同寿命。
struct NavObserver {
    observer: JsValue,
    _callback: Closure<dyn FnMut(JsValue)>,
}

/// 观察全部分组折叠块（TS `bindSettingsNav`：`rootMargin` 见 [`nav_margin`]、`threshold: 0`）：开始观察时浏览器即回调一次，就是
/// 进页时的初始高亮。没有 IntersectionObserver 的环境只剩点击高亮与滚到底（同 TS）。折叠组随宿主元数据一起铺出：设置页在
/// 元数据到了之后的 DOM 落定帧里调（与延后深链重发同一个 Effect，不另起一个）。
pub(super) fn observe_folds() {
    unobserve_folds();
    // rAF 晚到时设置页可能已卸载
    if NAV.get().is_none() {
        return;
    }
    let (Some(doc), Some(win)) = (document(), web_sys::window()) else {
        return;
    };
    let folds = select_all(doc.as_ref(), FOLDS_SEL);
    let ctor =
        js_prop(win.as_ref(), "IntersectionObserver").and_then(|c| c.dyn_into::<Function>().ok());
    let Some(ctor) = ctor.filter(|_| !folds.is_empty()) else {
        return;
    };
    let callback = Closure::<dyn FnMut(JsValue)>::new(on_intersect);
    let opts = Object::new();
    let _margin = Reflect::set(
        &opts,
        &JsValue::from_str("rootMargin"),
        &JsValue::from_str(&nav_margin(sticky_offset(&doc, &win))),
    );
    let _threshold = Reflect::set(
        &opts,
        &JsValue::from_str("threshold"),
        &JsValue::from_f64(0.0),
    );
    let args = Array::new();
    args.push(callback.as_ref());
    args.push(&opts);
    let Ok(observer) = Reflect::construct(&ctor, &args) else {
        return;
    };
    for fold in &folds {
        let target: &JsValue = fold.as_ref();
        let _observed = js_call(&observer, "observe", &[target]);
    }
    NAV_IO.with_borrow_mut(|slot| {
        *slot = Some(NavObserver {
            observer,
            _callback: callback,
        });
    });
}

/// 断开观察并释放回调（设置页卸载、或重新观察之前）。
fn unobserve_folds() {
    if let Some(io) = NAV_IO.with_borrow_mut(Option::take) {
        let _disconnected = js_call(&io.observer, "disconnect", &[]);
    }
}

/// 滚动监听只装一次、伴随整个应用（回调里按当前设置页的信号写）。
fn bind_scroll() {
    if NAV_BOUND.get() {
        return;
    }
    let Some(content) = document().and_then(|d| d.get_element_by_id("content")) else {
        return;
    };
    let cb = Closure::<dyn FnMut()>::new(on_scroll);
    if content
        .add_event_listener_with_callback("scroll", cb.as_ref().unchecked_ref())
        .is_ok()
    {
        NAV_BOUND.set(true);
        cb.forget();
    }
}

/// 设置页挂载时调（TS `bindSettingsNav`）：滚动监听首帧上屏后装（只装一次）；观察器由 [`observe_folds`] 装，页面卸载时断开。
pub(super) fn track_nav(nav: RwSignal<String>) {
    NAV.set(Some(nav));
    on_cleanup(|| {
        NAV.set(None);
        unobserve_folds();
    });
    request_animation_frame(bind_scroll);
}

/// 点左栏分组（TS `bindSettingsNav`）：展开该组、按吸顶避让量平滑滚过去、锁 900 ms、高亮它。
pub(super) fn nav_click(env: SettingsCtx, ev: &web_sys::MouseEvent) {
    let btn = ev
        .target()
        .and_then(|t| t.dyn_into::<Element>().ok())
        .and_then(|t| t.closest(".nav-btn[data-group]").ok().flatten());
    let Some(group) = btn.and_then(|b| b.get_attribute("data-group")) else {
        return;
    };
    let (Some(doc), Some(win)) = (document(), web_sys::window()) else {
        return;
    };
    let selector = format!(".settings-fold{}", attr_selector("data-group", &group));
    let Some(fold) = doc.query_selector(&selector).ok().flatten() else {
        return;
    };
    if let Some(details) = fold.dyn_ref::<web_sys::HtmlDetailsElement>() {
        details.set_open(true);
    }
    if let Some(el) = fold.dyn_ref::<web_sys::HtmlElement>() {
        let margin = format!("{}px", js_num(sticky_offset(&doc, &win)));
        let _set = el.style().set_property("scroll-margin-top", &margin);
    }
    NAV_LOCK.set(js_sys::Date::now() + NAV_LOCK_MS);
    scroll_to(&fold, "start", true);
    env.nav.set(group);
}

/* ───────────────────────── 杂项 ───────────────────────── */

/// 按钮 loading（TS `setButtonLoading`，不量宽写 `min-width`，同 `pages/status_page/actions.rs`）：开启时返回原先的
/// `disabled`，关闭时还原它。
pub(super) fn loading(btn: &Element, on: bool, was_disabled: bool) -> bool {
    let Some(button) = btn.dyn_ref::<web_sys::HtmlButtonElement>() else {
        return was_disabled;
    };
    let before = button.disabled();
    let _class = btn.class_list().toggle_with_force("is-loading", on);
    button.set_disabled(if on { true } else { was_disabled });
    before
}

/// `navigator.clipboard.writeText(text)`；不可用或被拒为 `false`。
pub(super) async fn write_clipboard(text: &str) -> bool {
    let Some(win) = web_sys::window() else {
        return false;
    };
    let clipboard = Reflect::get(&win, &JsValue::from_str("navigator"))
        .ok()
        .and_then(|n| Reflect::get(&n, &JsValue::from_str("clipboard")).ok())
        .filter(|c| !c.is_undefined() && !c.is_null());
    let Some(promise) = clipboard
        .and_then(|c| js_call(&c, "writeText", &[&JsValue::from_str(text)]))
        .and_then(|p| p.dyn_into::<Promise>().ok())
    else {
        return false;
    };
    bridge::promise_future(&promise).await.is_ok()
}

/// 底图缩略图的 `background-image`（TS `syncAppearanceUi`：去掉 `"` `\\` 换行后 `skinImageCss(src)`）：地址改写（`asset:` →
/// 页面同源、`file://` → `convertFileSrc`）与皮肤注入同一份 `crate::skin::host_bg_image_css`；空串不画。
pub(super) fn thumb_css(src: &str) -> String {
    let src: String = src
        .chars()
        .filter(|c| !matches!(c, '"' | '\\' | '\n' | '\r'))
        .collect();
    if src.is_empty() {
        return String::new();
    }
    crate::skin::host_bg_image_css(&format!("url(\"{src}\")"))
}

/// 切模式重排会重建模式开关：原先聚焦在它上面，重排落定后送回去（TS `applyUiModeLayout` 的焦点还原）。
pub(super) fn keep_focus(id: &'static str) {
    let focused = document()
        .and_then(|d| d.active_element())
        .is_some_and(|a| a.id() == id);
    if !focused {
        return;
    }
    request_animation_frame(move || {
        let el = document()
            .and_then(|d| d.get_element_by_id(id))
            .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok());
        if let Some(el) = el {
            let _focused = el.focus();
        }
    });
}

/// 直接写一个输入框的值（「浏览…」选中的目录：宿主已写设置，帧回来前先回显）。
pub(super) fn set_input_value(id: &str, value: &str) {
    let input = document()
        .and_then(|d| d.get_element_by_id(id))
        .and_then(|e| e.dyn_into::<web_sys::HtmlInputElement>().ok());
    if let Some(input) = input {
        input.set_value(value);
    }
}

/// 点一下页面上的某颗按钮（说明框里的「从备份恢复」= 同页「数据与备份」一行的同一颗按钮）。
pub(super) fn click_id(id: &str) {
    let btn = document()
        .and_then(|d| d.get_element_by_id(id))
        .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok());
    if let Some(btn) = btn {
        btn.click();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 源码里从 `sig` 起到第一个顶格 `}` 的函数体（源码锁用）。
    fn fn_body<'a>(src: &'a str, sig: &str) -> &'a str {
        let start = src
            .find(sig)
            .unwrap_or_else(|| panic!("源码里找不到 `{sig}`"));
        let body = &src[start..];
        let end = body.find("\n}\n").map_or(body.len(), |e| e + 3);
        &body[..end]
    }

    /// R12-X3 / TS `applyUiModeLayout`：普通 → 专家摘掉全部标记（`exitNormalLayout`）；普通形态下打了标的组保持露出
    /// （`enterNormalLayout` 只藏 `:not([data-hm-revealed])`）；专家形态里不动标记（TS 只在上面两处与 `activateTab` 动）。
    #[test]
    fn reveal_upkeep_follows_ts_apply_ui_mode_layout() {
        assert_eq!(reveal_upkeep(true, false), (true, false), "普通 → 专家");
        assert_eq!(reveal_upkeep(false, false), (false, false), "一直专家");
        assert_eq!(reveal_upkeep(false, true), (false, true), "专家 → 普通");
        assert_eq!(reveal_upkeep(true, true), (false, true), "一直普通");
    }

    /// 打标 / 摘标 / 数「另有 N 项」/ 保持露出四处认同一个属性（属性名一处改了别处没跟，收回就会漏）。
    #[test]
    fn reveal_selectors_share_one_attribute() {
        assert_eq!(
            REVEALED_ATTR, "data-hm-revealed",
            "与 TS `dataset.hmRevealed` 同名"
        );
        assert_eq!(REVEALED_SEL, format!("[{REVEALED_ATTR}]"));
        assert_eq!(
            HIDDEN_FOLDS_SEL,
            format!("#tab-settings .settings-fold:not({REVEALED_SEL})")
        );
        assert_eq!(
            REVEALED_FOLDS_SEL,
            format!("#tab-settings .settings-fold{REVEALED_SEL}")
        );
    }

    /// R12-X3 收回时机的接线锁（DOM 副作用跑不到原生单测里，同 `port_tests` 的源码锁口径），逐条对照 TS：
    /// - `activateTab` 每次先 `clearRevealedSettingFolds`（`app.ts:455`）→ 壳的 `activate` 在 `tab.set` 之前调
    ///   `clear_revealed`；导航点击与深链（toast「去设置」、悬浮层「更多设置…」、托盘提示、延后重发）都经 `activate`；
    /// - `exitNormalLayout` 摘标（`appSettings.ts:3068-3070`）→ 设置页过滤 Effect 订阅 `normal` 并跑 `apply_filter`；
    /// - `revealExpertActive`（「查看」）连露、不收回 → `reveal_expert_active` 不调 `clear_revealed`。
    #[test]
    fn reveal_marks_are_cleared_at_the_ts_trigger_points() {
        let shell = include_str!("../../app/shell.rs");
        let activate = fn_body(shell, "fn activate(ctx: AppCtx, tab: Tab)");
        let clear = activate
            .find("clear_revealed()")
            .expect("切页入口没有收回深链露出");
        let set = activate
            .find(".tab.set(tab)")
            .expect("切页入口没有 tab.set");
        assert!(clear < set, "收回要在切页之前（本次深链在 rAF 里重新露）");
        assert!(
            fn_body(shell, "pub(crate) fn deep_link(").contains("activate(ctx, tab)"),
            "深链没走切页入口"
        );
        assert!(
            fn_body(shell, "fn nav_button(").contains("activate(ctx, tab)"),
            "导航点击没走切页入口"
        );

        let page = include_str!("mod.rs");
        assert!(
            page.lines()
                .any(|l| l.starts_with("pub(crate) use dom::") && l.contains("clear_revealed")),
            "设置页没把 clear_revealed 交给壳"
        );
        let filter = fn_body(page, "pub fn SettingsPage()");
        assert!(
            filter.contains("env.normal.track();") && filter.contains("dom::apply_filter(env)"),
            "过滤 Effect 不再随形态重跑：退出普通形态时摘不掉标记"
        );

        let actions = include_str!("actions.rs");
        let view_all = fn_body(actions, "fn reveal_expert_active(");
        assert!(view_all.contains("dom::reveal_anchor("));
        assert!(
            !view_all.contains("clear_revealed"),
            "「查看」连露几行、不先收回（TS revealExpertActive）"
        );
    }

    /// TS `highlightUnit` 画的四种纯文本槽。
    fn is_slot_class(class: &str) -> bool {
        class
            .split_whitespace()
            .any(|c| matches!(c, "lbl" | "hnt" | "name" | "desc"))
    }

    /// 源码里每个字面量 `class="…"` 带高亮槽类的节点：从类名起到下一个 `</` 的源码片段。
    fn slot_literals(src: &str) -> Vec<&str> {
        let mut out = Vec::new();
        let mut rest = src;
        while let Some(at) = rest.find("class=\"") {
            let tail = &rest[at + "class=\"".len()..];
            let Some(end) = tail.find('"') else {
                break;
            };
            if is_slot_class(&tail[..end]) {
                out.push(&tail[..tail.find("</").unwrap_or(tail.len())]);
            }
            rest = &tail[end..];
        }
        out
    }

    /// LOG-r12 §6.2 ④ 的守卫：设置页每个字面量高亮槽（`.lbl` / `.hnt` / `.name` / `.desc`）都经 `hl_slot` / `hl_owned` 出字，
    /// 除了 TS 也不画的四处——TS `highlightUnit` 只扫过滤单元的**后代**，槽本身就是单元（`p.hnt.hint` 直接挂在组 / 行宿主里）
    /// 的不画，不在过滤宿主里的过滤脚注也不画。新加槽忘了接高亮、或豁免项被删改，这里就红。
    #[test]
    fn search_highlight_covers_the_ts_highlight_unit_slots() {
        // (标记, 为什么 TS 不画)
        const EXEMPT: [(&str, &str); 4] = [
            ("\"settings.hint1\"", "系统组末尾的 p.hnt.hint 本身是单元"),
            (
                "\"settings.counterModesHint\"",
                "计数器组的说明 p.hnt.hint 本身是单元",
            ),
            (
                "data-i18n=label_key.clone()",
                "行宿主里的小节说明（TS asideNode）本身是单元",
            ),
            ("{text}", "过滤脚注挂在卡片末尾、不在任何过滤宿主里"),
        ];
        let sources = [
            ("mod.rs", include_str!("mod.rs")),
            ("rows.rs", include_str!("rows.rs")),
            ("counters.rs", include_str!("counters.rs")),
            ("hotkey.rs", include_str!("hotkey.rs")),
            ("actions.rs", include_str!("actions.rs")),
            ("skin.rs", include_str!("skin.rs")),
            ("skin/gallery.rs", include_str!("skin/gallery.rs")),
            ("skin/advanced.rs", include_str!("skin/advanced.rs")),
        ];
        let mut lit = 0;
        let mut exempt_hits = [0usize; EXEMPT.len()];
        let mut misses = Vec::new();
        for (file, src) in sources {
            for body in slot_literals(src) {
                if ["hl_slot(", "hl_owned(", "hl("]
                    .iter()
                    .any(|f| body.contains(f))
                {
                    lit += 1;
                } else if let Some(i) = EXEMPT.iter().position(|(m, _)| body.contains(m)) {
                    exempt_hits[i] += 1;
                } else {
                    misses.push(format!("{file}: {}", body.lines().next().unwrap_or("")));
                }
            }
        }
        assert!(misses.is_empty(), "这些高亮槽没接搜索高亮：{misses:#?}");
        for ((marker, why), hits) in EXEMPT.iter().zip(exempt_hits) {
            assert_eq!(hits, 1, "豁免项 `{marker}`（{why}）应恰好命中一处");
        }
        // 通用行 `.lbl`、密钥「已设置」、备份说明 3 段、计数器改动说明、皮肤卡名称 / 说明
        assert!(lit >= 8, "扫到的已高亮槽只有 {lit} 处，扫描失灵了？");
        // 通用行说明槽的类名是拼出来的（`hint_class`），不在字面量里：单独锁住它也走 hl_slot
        let rows = include_str!("rows.rs");
        assert!(rows.contains("String::from(\"hnt\")"));
        assert!(fn_body(rows, "fn hint_view(").contains("dom::hl_slot(env.query"));
    }

    /// LOG-r12 §6.2 P3「导航高亮每次滚动强制布局」改走 IntersectionObserver 后的纯函数部分，对照 TS `bindSettingsNav`：观察带
    /// `rootMargin: -避让量 0 -60% 0`；滚到底同 `settingsScrolledToBottom`（差 2 px 以内算到底、内容不足一屏不算）；回调取正在
    /// 相交的条目里上沿最小的那一组，并列取先到的（JS 稳定排序取 [0]），那一条没有组名就不改高亮。
    #[test]
    fn nav_highlight_follows_ts_bind_settings_nav() {
        assert_eq!(nav_margin(72.0), "-72px 0px -60% 0px");
        assert_eq!(nav_margin(16.0), "-16px 0px -60% 0px");
        assert!(at_bottom(600, 1000, 400));
        assert!(at_bottom(598, 1000, 400), "差 2 px 以内算到底");
        assert!(!at_bottom(597, 1000, 400));
        assert!(!at_bottom(0, 400, 400), "没有可滚动余量不算到底");
        let g = |s: &str| Some(s.to_owned());
        assert_eq!(
            topmost_group([
                (true, 120.0, g("system")),
                (true, -40.0, g("overlay")),
                (false, -300.0, g("appearance")),
            ]),
            g("overlay")
        );
        assert_eq!(
            topmost_group([(true, 10.0, g("modules")), (true, 10.0, g("counters"))]),
            g("modules"),
            "并列取先到的"
        );
        assert_eq!(
            topmost_group([(false, 0.0, g("data"))]),
            None,
            "没有相交的不改高亮"
        );
        assert_eq!(
            topmost_group([(true, 0.0, None), (true, 5.0, g("data"))]),
            None,
            "最上面那条没有组名：同 TS 不改高亮"
        );
        assert_eq!(topmost_group(Vec::new()), None);
    }

    /// 滚动回调不再逐组量几何、不读计算样式（交给 IntersectionObserver，条目几何由浏览器随回调给出）；高亮值没变不通知；
    /// 观察器随设置页挂载 / 卸载装上 / 断开。DOM / 观察器跑不到原生单测里，源码锁。
    #[test]
    fn scrolling_no_longer_measures_every_group() {
        let src = include_str!("dom.rs");
        let prod = src.split("#[cfg(test)]").next().unwrap_or(src);
        assert!(
            !prod.contains("get_bounding_client_rect"),
            "导航高亮又在逐组量几何"
        );
        let scroll = fn_body(prod, "fn on_scroll()");
        for banned in [
            "sticky_offset",
            "get_computed_style",
            "select_all",
            "try_set",
        ] {
            assert!(!scroll.contains(banned), "滚动回调里不该有 `{banned}`");
        }
        assert!(fn_body(prod, "fn mark_nav(").contains("maybe_update"));
        assert!(fn_body(prod, "pub(super) fn track_nav(").contains("unobserve_folds()"));
        assert!(fn_body(prod, "fn observe_folds()").contains("\"IntersectionObserver\""));
        let page = fn_body(include_str!("mod.rs"), "pub fn SettingsPage()");
        assert!(
            page.contains("dom::observe_folds()"),
            "元数据到了之后没装导航观察器"
        );
        assert!(fn_body(prod, "fn on_intersect(").contains("NAV_LOCK"));
    }

    /// 命中口径同 TS（`original.toLowerCase().indexOf(q)`，`q` 已去首尾空白转小写）：只画第一处、不分大小写、不做拼音。
    #[test]
    fn highlight_hits_the_first_occurrence_like_ts() {
        use super::super::rows::hit_range;
        assert_eq!(hit_range("Overlay · overlay", "overlay"), Some((0, 7)));
        assert_eq!(hit_range("备份文件夹里的备份", "备份"), Some((0, 6)));
        assert_eq!(hit_range("备份", "beifen"), None, "不做拼音");
        assert_eq!(
            hit_range("Backup", "BACK"),
            None,
            "搜索词由页头转小写后才来"
        );
    }

    /// r13 w3-parity-fix P2-3（8a0fa057；R13-X5 补用例）的接线锁（异步拉取 + 定时器 + DOM，原生单测里跑不到，同上一条
    /// 的源码锁口径）：设置页元数据拉取失败（拒绝 / 失败信封 / 解码失败）时，进页那一拉先静默等 1 s 自动再拉一次，仍失败
    /// 才置 `schema_failed` 并 err toast；卡片里挂 `.note.err` +「重试」，点了先收起再拉（不再自动重试）；页面卸载后回包 /
    /// 定时器到点不 panic（一律 `try_*`）。
    #[test]
    fn schema_failure_retries_once_then_shows_note_with_retry() {
        let page = include_str!("mod.rs");
        let load = fn_body(page, "fn load_schema(env: SettingsCtx, auto_retry: bool)");
        assert!(
            load.contains("env.schema.try_with_untracked("),
            "页面卸载后定时器到点会 panic"
        );
        let retry = load
            .find("set_timeout(move || load_schema(env, false), Duration::from_secs(1))")
            .expect("首轮失败没有 1 s 后自动再拉一次");
        let failed = load
            .find("env.schema_failed.try_set(true)")
            .expect("重拉仍失败没有置 schema_failed");
        assert!(retry < failed, "只有自动重试那一轮之后才挂提示");
        assert!(
            load.contains(
                r#"feedback::toast(ToastKind::Err, env.app.tr.get("settings.schemaFailed"))"#
            ),
            "最终失败要 err toast"
        );
        assert!(
            fn_body(page, "pub fn SettingsPage()").contains("load_schema(env, true)"),
            "进页那一拉才自动重试"
        );
        let note = fn_body(page, "fn schema_note(env: SettingsCtx)");
        assert!(
            note.contains("NoteTone::Err")
                && note.contains(r#"tr.get("settings.schemaFailed")"#)
                && note.contains(r#"tr.get("act.retry")"#),
            "页内提示是 .note.err +「重试」"
        );
        let hide = note
            .find("env.schema_failed.set(false)")
            .expect("点「重试」没有先收起提示");
        let reload = note
            .find("load_schema(env, false)")
            .expect("点「重试」没有重拉（且不再自动重试）");
        assert!(hide < reload);
        assert!(
            fn_body(page, "fn card_view(env: SettingsCtx)").contains("{schema_note(env)}"),
            "提示挂在设置卡片里"
        );
        for locale in [
            include_str!("../../../../../locales/zh-CN.json"),
            include_str!("../../../../../locales/en-US.json"),
        ] {
            assert!(
                locale.contains(r#""settings.schemaFailed":"#),
                "两种语言都有提示文案"
            );
        }
    }

    /// r13 §6.2 用户裁定：设置页的搜索框原文、「只看新增」、手动收起的折叠组切页不丢（TS 隐藏页签保留 DOM）。底账与深链
    /// 临时露出（R12-X3 的 `data-hm-revealed` 标记，随切页收回）分开记：露出 / 收回的代码不碰开合底账。
    #[test]
    fn search_new_only_and_closed_folds_survive_leaving_the_page() {
        use super::super::{
            fold_open, normalize_query, remember_fold, remember_search, search_raw, CLOSED_FOLDS,
            NEW_ONLY,
        };

        remember_search("  OBS 浏览器源 ");
        assert_eq!(search_raw(), "  OBS 浏览器源 ", "输入框回填原文");
        assert_eq!(
            normalize_query(&search_raw()),
            "obs 浏览器源",
            "过滤口径同 TS filterSettings"
        );
        remember_search("");
        assert_eq!(search_raw(), "", "Esc 清空即清底账");

        assert!(fold_open("system"), "出厂展开");
        remember_fold("system", false);
        remember_fold("data", false);
        assert!(!fold_open("system") && !fold_open("data") && fold_open("overlay"));
        remember_fold("system", true);
        assert!(fold_open("system"), "再展开即删");
        remember_fold("data", false);
        assert_eq!(
            CLOSED_FOLDS.with_borrow(Vec::len),
            1,
            "重复收起不重复记，各组各记各的"
        );

        let page = Owner::new();
        page.with(|| RwSignal::from(NEW_ONLY.with(Clone::clone)).set(true));
        page.cleanup();
        assert!(
            NEW_ONLY.with(|only| only.get_untracked()),
            "「只看新增」页面销毁后还在"
        );

        let page_src = include_str!("mod.rs");
        let ctx_new = fn_body(page_src, "fn new(app: AppCtx) -> Self");
        assert!(ctx_new.contains("query: RwSignal::new(normalize_query(&search_raw()))"));
        assert!(ctx_new.contains("new_only: RwSignal::from(NEW_ONLY.with(Clone::clone))"));
        let head = fn_body(page_src, "fn page_head(");
        assert!(head.contains("prop:value=search_raw()"), "输入框按底账回填");
        assert_eq!(
            head.matches("remember_search(").count(),
            2,
            "输入与 Esc 都写回"
        );
        let fold = fn_body(page_src, "fn fold_view(");
        assert!(
            fold.contains("open=fold_open(key)") && fold.contains("on:toggle=on_toggle"),
            "折叠组按底账开合、toggle 记下"
        );
        let dom_prod = include_str!("dom.rs")
            .split("#[cfg(test)]")
            .next()
            .unwrap_or_default();
        assert!(
            !dom_prod.contains("remember_fold") && !dom_prod.contains("CLOSED_FOLDS"),
            "深链露出 / 收回不碰手动开合底账"
        );
    }
}
