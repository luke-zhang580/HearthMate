//! 设置页对 DOM 的命令式小段（与 TS 同算法）：搜索过滤（TS `applySettingsFilter` / `settingUnits`）、深链露出（TS
//! `revealSettingAnchor`）、左侧导航随滚动高亮（TS `bindSettingsNav` 的 IntersectionObserver 观察带）、按钮 loading、剪贴板、
//! 系统深浅色、底图缩略图地址。
//!
//! 过滤单元里有计数器 / 皮肤两包渲染的节点，只能按选择器扫；`querySelectorAll` / `scrollIntoView(options)` /
//! `navigator.clipboard` / `matchMedia` 这些 web-sys 没开特性的 API 一律经 `js_sys::Reflect` 调，不改 Cargo.toml。

use std::cell::{Cell, RefCell};

use js_sys::{Array, Object, Promise, Reflect};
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
    /// 元数据回包前到达的深链锚点（行还没铺出来）
    static DEFERRED: RefCell<Option<String>> = const { RefCell::new(None) };
}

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
        select_all(
            doc.as_ref(),
            "#tab-settings .settings-fold:not([data-hm-revealed])",
        )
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
            let _marked = p.set_attribute("data-hm-revealed", "1");
            set_hidden(&p, false);
        }
        if p.id() == "tab-settings" {
            break;
        }
        node = p.parent_element();
    }
    true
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

/// 此刻该高亮的组：滚到底时是最后一个露着的组（再短的末组也够不到观察带）；否则是与观察带
/// （吸顶避让量 ~ 视口 40%，TS IntersectionObserver 的 `rootMargin: -offset 0 -60% 0`）相交的最上面一组。
fn current_group() -> Option<String> {
    let doc = document()?;
    let win = web_sys::window()?;
    let folds: Vec<Element> = select_all(doc.as_ref(), "#tab-settings .settings-fold[data-group]")
        .into_iter()
        .filter(|f| !is_hidden(f))
        .collect();
    let content = doc.get_element_by_id("content")?;
    let (top, height, client) = (
        content.scroll_top(),
        content.scroll_height(),
        content.client_height(),
    );
    if height > client && top + client >= height - 2 {
        return folds.last()?.get_attribute("data-group");
    }
    let offset = sticky_offset(&doc, &win);
    let band = win.inner_height().ok()?.as_f64()? * 0.4;
    folds
        .iter()
        .filter_map(|f| {
            let r = f.get_bounding_client_rect();
            (r.bottom() > offset && r.top() < band).then_some((r.top(), f))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .and_then(|(_, f)| f.get_attribute("data-group"))
}

fn sync_nav() {
    let Some(nav) = NAV.get() else {
        return;
    };
    if let Some(group) = current_group() {
        nav.try_set(group);
    }
}

fn on_scroll() {
    let now = js_sys::Date::now();
    let lock = NAV_LOCK.get();
    if now < lock {
        // 滚动还在进行就顺延，停下 200 ms 后才解锁
        NAV_LOCK.set(lock.max(now + 200.0));
        return;
    }
    sync_nav();
}

/// 设置页挂载时调：导航高亮跟随 `#content` 滚动；首帧上屏后先算一次。
pub(super) fn track_nav(nav: RwSignal<String>) {
    NAV.set(Some(nav));
    on_cleanup(|| NAV.set(None));
    request_animation_frame(|| {
        if !NAV_BOUND.get() {
            let content = document().and_then(|d| d.get_element_by_id("content"));
            if let Some(content) = content {
                let cb = Closure::<dyn FnMut()>::new(on_scroll);
                if content
                    .add_event_listener_with_callback("scroll", cb.as_ref().unchecked_ref())
                    .is_ok()
                {
                    NAV_BOUND.set(true);
                    // 监听伴随页面整个生命周期（只装一次，回调里按当前设置页的信号写）
                    cb.forget();
                }
            }
        }
        sync_nav();
    });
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
    NAV_LOCK.set(js_sys::Date::now() + 900.0);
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

/// 系统是否偏好浅色（`matchMedia('(prefers-color-scheme: light)')`；取不到按深色）。
pub(super) fn prefers_light() -> bool {
    web_sys::window()
        .and_then(|w| {
            js_call(
                w.as_ref(),
                "matchMedia",
                &[&JsValue::from_str("(prefers-color-scheme: light)")],
            )
        })
        .and_then(|mql| Reflect::get(&mql, &JsValue::from_str("matches")).ok())
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// 底图缩略图的 `background-image`（TS `skinImageCss` → `hostBgImageCss`）：内置纹理 `asset:<名>` 换成页面同源的
/// `assets/skins/<名>`；用户选图 `file://…` 经 `convertFileSrc` 换成资产协议地址（webview 不许 `file://`）；空串不画。
pub(super) fn thumb_css(src: &str) -> String {
    let src: String = src
        .chars()
        .filter(|c| !matches!(c, '"' | '\\' | '\n' | '\r'))
        .collect();
    if src.is_empty() {
        return String::new();
    }
    let url = if let Some(name) = asset_name(&src) {
        let base = document()
            .and_then(|d| d.base_uri().ok().flatten())
            .unwrap_or_default();
        let dir = base.rfind('/').map_or("", |i| &base[..=i]);
        format!("{dir}assets/skins/{name}")
    } else if let Some(path) = src.strip_prefix("file://") {
        convert_file_src(path).unwrap_or_else(|| src.clone())
    } else {
        src.clone()
    };
    format!("url(\"{url}\")")
}

/// `asset:<名>`（名字只许 `[A-Za-z0-9._-]{1,64}`）。
fn asset_name(src: &str) -> Option<&str> {
    let name = src.strip_prefix("asset:")?;
    let ok = (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'));
    ok.then_some(name)
}

/// `file:///C:/x` → `C:/x`（百分号解码）→ `window.__TAURI__.core.convertFileSrc(path)`；无宿主为 `None`。
fn convert_file_src(path: &str) -> Option<String> {
    let b = path.as_bytes();
    let path = if b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' {
        &path[1..]
    } else {
        path
    };
    let decoded = js_sys::decode_uri_component(path)
        .map(String::from)
        .unwrap_or_else(|_| path.to_owned());
    let core = Reflect::get(&web_sys::window()?, &JsValue::from_str("__TAURI__"))
        .ok()
        .and_then(|t| Reflect::get(&t, &JsValue::from_str("core")).ok())
        .filter(|c| !c.is_undefined())?;
    js_call(&core, "convertFileSrc", &[&JsValue::from_str(&decoded)])?.as_string()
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
    use super::asset_name;

    #[test]
    fn asset_names_are_whitelisted() {
        assert_eq!(asset_name("asset:paper.jpg"), Some("paper.jpg"));
        assert_eq!(asset_name("asset:"), None);
        assert_eq!(asset_name("asset:../x"), None, "斜杠不收");
        assert_eq!(asset_name("file:///C:/a.png"), None);
        assert_eq!(asset_name(&format!("asset:{}", "a".repeat(65))), None);
    }
}
