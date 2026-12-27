//! 自绘 tooltip `#hm-tip` 的两窗共用核心（提示只承接「更多」，见 UI-DESIGN-SPEC §1 第 4 条）：
//!
//! 一处文档级委托接管 `[data-tip] / [data-tip-kv] / [data-tip-legend] / [data-tip-title]` 三种模板（文本 / 键值表 /
//! 图例列表），350 ms 延迟，贴锚点上方居中、越界翻到下方并夹进视口；hover 期间摘掉原生 `title`（移开装回）；
//! `data-tip-overflow` 只在内容真被截断时出、`data-tip-when-iconic` 只在按钮文案被窄宽规则裁掉时出。锚点按 `Element`
//! 处理（`closest()` 的返回类型），**不限 HTML 元素**：卡牌行的品质 / 关联 / 来源图标是 `<svg>`。
//!
//! **350 ms 计时**存 `setTimeout` 原样的 id、收起时原样清（[`crate::timers`]），回调再过一道代次闸（[`TipArming`]）：
//! 收起 / 换锚点之后，先前挂上的计时不会再把 tip 显示出来。悬停期间观察提示属性（[`crate::tip_observer`]），
//! 语言 / 数据变化时更新自绘提示和暂存标题，移开不会恢复旧文案。
//!
//! 两窗的差异留在各自的委托里：主窗（`app::delegates`）按模态框的 inert 口径挡锚点（经 [`set_inert`] 登记判定），Esc
//! 与下拉菜单共用一个 keydown；悬浮层（`overlay::tip`）锁定穿透时按住 Alt 按坐标立即唤出（[`show_now`]），重涂轮跟随
//! 挪位的锚点（[`follow_anchor`]）。两个包各只装一个窗口的委托，本模块的状态在包内只有一份：共用部件（`CardRow`）认锚点、
//! 改原生 `title` 直接走 [`is_tip_anchor`] / [`set_native_title`]。

use std::cell::{Cell, RefCell};
use std::time::Duration;

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::bridge::document;
use crate::tip_observer::{title_to_restore, TipObserver};

/// 悬停出 tip 的延迟（普通按钮/图标/无池徽章）。
const SHOW_DELAY_MS: u64 = 150;
/// 溢出截断文本（`[data-tip-overflow]`）延迟：让位于 200 ms 行内跑马灯与异步池浮窗，仅在无池详情时兜底唤出。
const OVERFLOW_SHOW_DELAY_MS: u64 = 700;
/// 视口边距。
const EDGE: f64 = 8.0;
/// 锚点选择器（交给 `closest(…)`）。
const TIP_SELECTOR: &str = "[data-tip], [data-tip-kv], [data-tip-legend], [data-tip-title]";
const SVG_NS: &str = "http://www.w3.org/2000/svg";

/* ───────────────────────── 纯函数（原生单测） ───────────────────────── */

struct TipJson<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> TipJson<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len()
            && matches!(self.bytes[self.pos], b' ' | b'\t' | b'\n' | b'\r')
        {
            self.pos += 1;
        }
    }

    fn eat(&mut self, b: u8) -> bool {
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&b) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn parse_string(&mut self) -> Option<String> {
        self.skip_ws();
        if self.bytes.get(self.pos) != Some(&b'"') {
            return None;
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                return Some(out);
            }
            if b == b'\\' {
                self.pos += 1;
                let esc = *self.bytes.get(self.pos)?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\x08'),
                    b'f' => out.push('\x0c'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hex =
                            std::str::from_utf8(self.bytes.get(self.pos..self.pos + 4)?).ok()?;
                        let code = u16::from_str_radix(hex, 16).ok()?;
                        self.pos += 4;
                        if (0xD800..=0xDBFF).contains(&code)
                            && self.bytes.get(self.pos..self.pos + 2) == Some(b"\\u")
                        {
                            let low_hex =
                                std::str::from_utf8(self.bytes.get(self.pos + 2..self.pos + 6)?)
                                    .ok()?;
                            let low = u16::from_str_radix(low_hex, 16).ok()?;
                            if (0xDC00..=0xDFFF).contains(&low) {
                                self.pos += 6;
                                let cp = 0x10000
                                    + (((u32::from(code) - 0xD800) << 10)
                                        | (u32::from(low) - 0xDC00));
                                out.push(char::from_u32(cp)?);
                                continue;
                            }
                        }
                        out.push(char::from_u32(u32::from(code))?);
                    }
                    _ => return None,
                }
            } else {
                let start = self.pos;
                while self.pos < self.bytes.len()
                    && self.bytes[self.pos] != b'"'
                    && self.bytes[self.pos] != b'\\'
                {
                    self.pos += 1;
                }
                out.push_str(std::str::from_utf8(&self.bytes[start..self.pos]).ok()?);
            }
        }
        None
    }

    fn parse_value_text(&mut self) -> Option<String> {
        self.skip_ws();
        let start = self.pos;
        match *self.bytes.get(self.pos)? {
            b'"' => self.parse_string(),
            b'[' => {
                self.pos += 1;
                if !self.eat(b']') {
                    loop {
                        self.parse_value_text()?;
                        if self.eat(b']') {
                            break;
                        }
                        if !self.eat(b',') {
                            return None;
                        }
                    }
                }
                std::str::from_utf8(&self.bytes[start..self.pos])
                    .ok()
                    .map(str::to_owned)
            }
            b'{' => {
                self.pos += 1;
                if !self.eat(b'}') {
                    loop {
                        self.parse_string()?;
                        if !self.eat(b':') {
                            return None;
                        }
                        self.parse_value_text()?;
                        if self.eat(b'}') {
                            break;
                        }
                        if !self.eat(b',') {
                            return None;
                        }
                    }
                }
                std::str::from_utf8(&self.bytes[start..self.pos])
                    .ok()
                    .map(str::to_owned)
            }
            _ => {
                while self.pos < self.bytes.len()
                    && !matches!(
                        self.bytes[self.pos],
                        b',' | b']' | b'}' | b' ' | b'\t' | b'\n' | b'\r'
                    )
                {
                    self.pos += 1;
                }
                let tok = std::str::from_utf8(&self.bytes[start..self.pos]).ok()?;
                if tok.is_empty() {
                    return None;
                }
                Some(tok.to_owned())
            }
        }
    }

    fn parse_pairs(&mut self) -> Option<Vec<(String, String)>> {
        if !self.eat(b'[') {
            return None;
        }
        let mut out = Vec::new();
        if !self.eat(b']') {
            loop {
                self.skip_ws();
                if self.eat(b'[') {
                    let mut items = Vec::new();
                    if !self.eat(b']') {
                        loop {
                            items.push(self.parse_value_text()?);
                            if self.eat(b']') {
                                break;
                            }
                            if !self.eat(b',') {
                                return None;
                            }
                        }
                    }
                    if items.len() >= 2 {
                        let mut it = items.into_iter();
                        if let (Some(k), Some(v)) = (it.next(), it.next()) {
                            out.push((k, v));
                        }
                    }
                } else {
                    self.parse_value_text()?;
                }
                if self.eat(b']') {
                    break;
                }
                if !self.eat(b',') {
                    return None;
                }
            }
        }
        self.skip_ws();
        (self.pos == self.bytes.len()).then_some(out)
    }
}

/// 安全解析 `data-tip-kv` / `data-tip-legend`：坏 JSON 当没写；只收长度 ≥ 2 的数组项，取前两项转字符串。
#[inline(never)]
fn tip_pairs(raw: Option<&str>) -> Vec<(String, String)> {
    let Some(raw) = raw.filter(|r| !r.is_empty()) else {
        return Vec::new();
    };
    TipJson {
        bytes: raw.as_bytes(),
        pos: 0,
    }
    .parse_pairs()
    .unwrap_or_default()
}

/// tip 落位：锚点上方居中，左右夹进视口；上方放不下翻到下方，再夹进视口。
/// `anchor` = (left, top, width, height)，`tip` = (width, height)，`viewport` = (width, height)。
/// 结果已取整（夹过之后恒 ≥ [`EDGE`]，正数上 `f64::round` 与 JS `Math.round` 同值；冒烟 `A10-W-20` 按同一公式复算落位）。
fn place_tip(anchor: (f64, f64, f64, f64), tip: (f64, f64), viewport: (f64, f64)) -> (f64, f64) {
    let (a_left, a_top, a_w, a_h) = anchor;
    let (t_w, t_h) = tip;
    let (v_w, v_h) = viewport;
    let left = (a_left + a_w / 2.0 - t_w / 2.0)
        .min(v_w - t_w - EDGE)
        .max(EDGE);
    let mut top = a_top - t_h - 8.0;
    if top < EDGE {
        top = a_top + a_h + 8.0;
    }
    let top = top.min(v_h - t_h - EDGE).max(EDGE);
    (left.round(), top.round())
}

/// 已取整的像素值 → `"<n>px"`（整数格式化：`cargo xtask ui-size` 查，两个 wasm 包都不得链入 Rust 浮点格式化）。
pub(crate) fn int_px(v: f64) -> String {
    // 取整后的有限值；越界 / NaN 时 `as` 饱和成 0 或边界值，与 CSSOM 拒收非法值的结果一样无害
    format!("{}px", v as i64)
}

/// `data-tip-overflow` 的判定（[`hidden_unless_truncated`]）：挂了该属性且内容没溢出（`scrollWidth <= clientWidth`）时
/// 不出自绘 tip；没挂属性的锚点不受影响。
fn truncation_hides(overflow_attr: bool, scroll_width: i32, client_width: i32) -> bool {
    overflow_attr && scroll_width <= client_width
}

/// 共用部件改原生 `title` 的一笔怎么落（[`set_native_title`]）。
#[derive(Debug, PartialEq, Eq)]
enum TitleWrite<'a> {
    /// 元素正是当前锚点：新值只进暂存（`None` = 提示变空、清空暂存），属性保持摘掉——不叠系统气泡
    Stash(Option<&'a str>),
    /// 其余元素：照常写（`Some`）/ 删（`None`）属性
    Attr(Option<&'a str>),
}

fn title_write(on_anchor: bool, title: Option<&str>) -> TitleWrite<'_> {
    if on_anchor {
        TitleWrite::Stash(title)
    } else {
        TitleWrite::Attr(title)
    }
}

/// 350 ms 计时的代次闸（收起 / 换锚点之后，先前挂上的计时**不再**出 tip）。不只靠清计时：计时回调先核对自己
/// 仍是在途的那一次再显示，清计时没生效时旧回调照样到点，也只会被这道闸挡掉。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct TipArming {
    last: u64,
    pending: Option<u64>,
}

impl TipArming {
    const fn new() -> Self {
        Self {
            last: 0,
            pending: None,
        }
    }

    /// 挂一次新计时，返回它的代次；之前在途的那次随之作废。
    fn arm(&mut self) -> u64 {
        self.last = self.last.wrapping_add(1);
        self.pending = Some(self.last);
        self.last
    }

    /// 收起：在途的计时作废。
    fn cancel(&mut self) {
        self.pending = None;
    }

    /// 计时到点：是在途的那一次才放行（放行即消费，同一代次只出一次）。
    fn fire(&mut self, token: u64) -> bool {
        if self.pending != Some(token) {
            return false;
        }
        self.pending = None;
        true
    }
}

/// 重涂轮里 tip 怎么跟锚点。
#[derive(Debug, PartialEq)]
enum Follow {
    Stay,
    /// 锚点挪了位：按新矩形重新落位（内容不变——锚点是同一个节点，属性改写另由观察器管）
    Place,
    /// 锚点已摘出文档（行没了）或不再渲染（面板被热键收起，矩形全 0）：收起（脱离时含计时中的）
    Hide,
}

/// 纯函数：`connected` = 锚点还在文档里；`placed` = 上次落位时锚点的矩形（`None` = 没显示：计时中 / 截断判定没出）；
/// `now` 取锚点此刻的矩形，只在显示中才调（不白强制布局）。
fn follow(connected: bool, placed: Option<[f64; 4]>, now: impl FnOnce() -> [f64; 4]) -> Follow {
    if !connected {
        return Follow::Hide;
    }
    let Some(at) = placed else {
        return Follow::Stay;
    };
    let now = now();
    if now[2] <= 0.0 && now[3] <= 0.0 {
        Follow::Hide
    } else if now != at {
        Follow::Place
    } else {
        Follow::Stay
    }
}

/* ───────────────────────── 会话状态 ───────────────────────── */

/// 锚点 inert 的判定（[`set_inert`]）。
type InertFn = fn(&web_sys::Element) -> bool;

thread_local! {
    /// 当前锚点（悬停 / 聚焦中、计时中或已显示）
    static ANCHOR: RefCell<Option<web_sys::Element>> = const { RefCell::new(None) };
    /// hover 期间摘下的原生 `title`
    static STASHED_TITLE: RefCell<Option<String>> = const { RefCell::new(None) };
    static ANCHOR_OBSERVER: RefCell<TipObserver> = const { RefCell::new(TipObserver::new()) };
    /// 在途 350 ms 计时
    static TIMER: Cell<Option<crate::timers::Timer>> = const { Cell::new(None) };
    static ARMING: Cell<TipArming> = const { Cell::new(TipArming::new()) };
    /// 上次落位时锚点的矩形 `[x, y, w, h]`（`None` = tip 没显示）：重涂轮据此判断锚点挪没挪（[`follow_anchor`]）
    static PLACED_AT: Cell<Option<[f64; 4]>> = const { Cell::new(None) };
    /// 本窗口登记的 inert 判定（[`set_inert`]）；没登记 = 锚点从不 inert
    static INERT: Cell<Option<InertFn>> = const { Cell::new(None) };
}

/// 登记本窗口的 inert 判定（主窗：开着模态框时框外的锚点）。被判 inert 的锚点到点不出 tip、改属性时收起。
pub(crate) fn set_inert(inert: InertFn) {
    INERT.set(Some(inert));
}

fn inert(el: &web_sys::Element) -> bool {
    INERT.get().is_some_and(|f| f(el))
}

/// 代次闸的读改写（`Cell` 里存的是 `Copy` 值）。
fn with_arming<R>(f: impl FnOnce(&mut TipArming) -> R) -> R {
    ARMING.with(|cell| {
        let mut arming = cell.get();
        let out = f(&mut arming);
        cell.set(arming);
        out
    })
}

fn tip_el() -> Option<web_sys::HtmlElement> {
    document()?
        .get_element_by_id("hm-tip")?
        .dyn_into::<web_sys::HtmlElement>()
        .ok()
}

fn is_same(a: &web_sys::Element, b: &web_sys::Element) -> bool {
    let b: &web_sys::Node = b.as_ref();
    a.is_same_node(Some(b))
}

/// 当前锚点（计时中或 tip 已显示）。
pub(crate) fn anchor() -> Option<web_sys::Element> {
    ANCHOR.with_borrow(Clone::clone)
}

/// `el` 正是 hover 中的 tip 锚点（350 ms 计时中或 tip 已显示）：它的原生 `title` 归委托管（已摘下暂存或即将摘下）。
pub(crate) fn is_tip_anchor(el: &web_sys::Element) -> bool {
    ANCHOR.with_borrow(|a| a.as_ref().is_some_and(|a| is_same(a, el)))
}

fn tip_delay_ms(overflow_attr: bool) -> u64 {
    if overflow_attr {
        OVERFLOW_SHOW_DELAY_MS
    } else {
        SHOW_DELAY_MS
    }
}

/// 当前已登记的 `#hm-tip` 悬停锚点（供上层池浮窗决定是否需要收起盒体，不触发重入借用）。
pub(crate) fn current_anchor() -> Option<web_sys::Element> {
    anchor()
}

/// 仅收起 `#hm-tip` 盒体并取消在途计时，保留当前 `ANCHOR` 与已摘除的 `STASHED_TITLE`（供 `#hm-pool-tooltip`
/// 抑制 `#hm-tip` 期间持续压制浏览器原生白框 `title` 气泡，直到指针真正移出锚点再由 [`hide_tip`] 恢复）。
pub(crate) fn dismiss_tip_box() {
    with_arming(TipArming::cancel);
    if let Some(timer) = TIMER.take() {
        timer.clear();
    }
    PLACED_AT.set(None);
    if let Some(el) = tip_el() {
        let _removed = el.class_list().remove_1("show");
        el.set_hidden(true);
    }
}

/// 悬停到被上层浮窗（`#hm-pool-tooltip`）接管的锚点：收起 `#hm-tip` 盒体，同时登记锚点并摘除原生 `title`。
pub(crate) fn suppress_on(target: web_sys::Element) {
    if is_tip_anchor(&target) {
        dismiss_tip_box();
        stash_native_title(&target);
        return;
    }
    hide_tip();
    ANCHOR.with_borrow_mut(|a| *a = Some(target.clone()));
    stash_native_title(&target);
    watch_anchor(&target);
}

/// 收起 tip：作废在途计时、收完尚未投递的标题改写再断开观察、装回原生 `title`、`#hm-tip` 去 `.show`
/// 并 `hidden`。滚动 / 失焦 / Esc / 锁定翻转 / 收起浮层时由各窗口调用。
pub(crate) fn hide_tip() {
    dismiss_tip_box();
    let anchor = ANCHOR.with_borrow_mut(Option::take);
    if let Some(stash) = ANCHOR_OBSERVER.with_borrow(|o| o.finish(anchor.as_ref())) {
        STASHED_TITLE.with_borrow_mut(|s| *s = stash);
    }
    let stashed = STASHED_TITLE.with_borrow_mut(Option::take);
    if let Some(anchor) = anchor {
        if let Some(title) = title_to_restore(stashed, anchor.has_attribute("title")) {
            let _restored = anchor.set_attribute("title", &title);
        }
    }
}

fn new_el(doc: &web_sys::Document, tag: &str, class: &str) -> Option<web_sys::Element> {
    let el = doc.create_element(tag).ok()?;
    if !class.is_empty() {
        el.set_class_name(class);
    }
    Some(el)
}

/// tip 里的小图标。
fn small_icon(doc: &web_sys::Document, name: &str) -> Option<web_sys::Element> {
    let svg = doc.create_element_ns(Some(SVG_NS), "svg").ok()?;
    svg.set_attribute("class", "ic sm").ok()?;
    svg.set_attribute("aria-hidden", "true").ok()?;
    let use_el = doc.create_element_ns(Some(SVG_NS), "use").ok()?;
    use_el.set_attribute("href", &format!("#{name}")).ok()?;
    svg.append_child(&use_el).ok()?;
    Some(svg)
}

fn append_text(
    doc: &web_sys::Document,
    parent: &web_sys::Element,
    tag: &str,
    class: &str,
    text: &str,
) {
    if let Some(node) = new_el(doc, tag, class) {
        node.set_text_content(Some(text));
        let _appended = parent.append_child(&node);
    }
}

/// 多行值判定：含换行符或按 CJK×2 / ASCII×1 折算宽度超过 48 列时启用多行折行。
fn tip_multiline(text: &str) -> bool {
    text.contains('\n')
        || text
            .chars()
            .map(|c| if c.is_ascii() { 1usize } else { 2usize })
            .sum::<usize>()
            > 48
}

/// 按三模板渲染内容；返回是否真的有东西可显示。
fn render_tip(el: &web_sys::HtmlElement, target: &web_sys::Element) -> bool {
    let Some(doc) = document() else {
        return false;
    };
    el.set_text_content(None);
    let title = target
        .get_attribute("data-tip-title")
        .filter(|t| !t.is_empty())
        .or_else(|| {
            target
                .query_selector("[data-tip-overflow][data-tip]")
                .ok()
                .flatten()
                .filter(|child| !hidden_unless_truncated(child))
                .and_then(|child| child.get_attribute("data-tip"))
                .filter(|t| !t.is_empty())
        });
    if let Some(title) = &title {
        append_text(&doc, el, "div", "tip-title", title);
    }
    let kv = tip_pairs(target.get_attribute("data-tip-kv").as_deref());
    if !kv.is_empty() {
        if let Some(tbl) = new_el(&doc, "div", "kv-tbl") {
            for (k, v) in &kv {
                append_text(&doc, &tbl, "span", "key", k);
                let class = if tip_multiline(v) {
                    "val tip-multiline"
                } else {
                    "val"
                };
                append_text(&doc, &tbl, "span", class, v);
            }
            let _appended = el.append_child(&tbl);
        }
        return true;
    }
    let legend = tip_pairs(target.get_attribute("data-tip-legend").as_deref());
    if !legend.is_empty() {
        for (icon, text) in &legend {
            if let Some(row) = new_el(&doc, "div", "legend-row") {
                if let Some(svg) = small_icon(&doc, icon) {
                    let _appended = row.append_child(&svg);
                }
                append_text(&doc, &row, "span", "", text);
                let _appended = el.append_child(&row);
            }
        }
        return true;
    }
    if let Some(text) = target.get_attribute("data-tip").filter(|t| !t.is_empty()) {
        let class = if tip_multiline(&text) {
            "tip-multiline"
        } else {
            ""
        };
        append_text(&doc, el, "div", class, &text);
        return true;
    }
    title.is_some()
}

fn viewport() -> (f64, f64) {
    let Some(win) = web_sys::window() else {
        return (0.0, 0.0);
    };
    let read = |v: Result<JsValue, JsValue>| v.ok().and_then(|v| v.as_f64()).unwrap_or(0.0);
    (read(win.inner_width()), read(win.inner_height()))
}

/// 锚点此刻的视口矩形 `[x, y, w, h]`。
fn rect_of(target: &web_sys::Element) -> [f64; 4] {
    let r = target.get_bounding_client_rect();
    [r.x(), r.y(), r.width(), r.height()]
}

/// 贴着锚点定位（先临时显形量自身尺寸；left / top 走 CSSOM，CSP 安全）。记下锚点矩形（[`follow_anchor`]）。
fn place(el: &web_sys::HtmlElement, target: &web_sys::Element) {
    let at = rect_of(target);
    PLACED_AT.set(Some(at));
    let style = el.style();
    let _l = style.set_property("left", "0px");
    let _t = style.set_property("top", "0px");
    let _shown = el.class_list().add_1("show");
    let b = el.get_bounding_client_rect();
    let (left, top) = place_tip(
        (at[0], at[1], at[2], at[3]),
        (b.width(), b.height()),
        viewport(),
    );
    let _l = style.set_property("left", &int_px(left));
    let _t = style.set_property("top", &int_px(top));
}

/// `data-tip-overflow`：内容没被截断时不出 tip。
fn hidden_unless_truncated(target: &web_sys::Element) -> bool {
    truncation_hides(
        target.has_attribute("data-tip-overflow"),
        target.scroll_width(),
        target.client_width(),
    )
}

/// `data-tip-when-iconic`：按钮文案（直接子 span）可见时不出 tip。
fn hidden_while_label_shown(target: &web_sys::Element) -> bool {
    if !target.has_attribute("data-tip-when-iconic") {
        return false;
    }
    target
        .query_selector(":scope > span")
        .ok()
        .flatten()
        .is_some_and(|label| label.get_bounding_client_rect().width() > 1.0)
}

/// hover 期间摘掉原生 title（[`hide_tip`] 装回去）：自绘 tip 与系统气泡不能同时 / 替补出现。
fn stash_native_title(target: &web_sys::Element) {
    if let Some(native) = target.get_attribute("title") {
        STASHED_TITLE.with_borrow_mut(|s| *s = Some(native));
        let _removed = target.remove_attribute("title");
    }
}

/// 反应式改原生 `title` 的入口（卡牌行等「行数据会变」的锚点用）：元素正是 hover 中的 tip 锚点时
/// 只改暂存值、属性保持摘掉——自绘 tip 期间不冒系统气泡，移开时 [`hide_tip`] 装回的是新值而不是 hover 前的旧值；
/// 提示变空即清空暂存。其余照常写 / 删属性。
pub(crate) fn set_native_title(el: &web_sys::Element, title: Option<&str>) {
    let _written = match title_write(is_tip_anchor(el), title) {
        TitleWrite::Stash(t) => {
            STASHED_TITLE.with_borrow_mut(|s| *s = t.map(str::to_owned));
            el.remove_attribute("title")
        }
        TitleWrite::Attr(Some(t)) => el.set_attribute("title", t),
        TitleWrite::Attr(None) => el.remove_attribute("title"),
    };
}

/// 在锚点上出 tip；锚点已 inert（计时期间开了模态框或池浮窗已接管）则仅收起盒体并保持摘除原生 `title`。
fn show_for(target: &web_sys::Element) {
    if inert(target) {
        dismiss_tip_box();
        stash_native_title(target);
        return;
    }
    let Some(el) = tip_el() else {
        return;
    };
    if hidden_unless_truncated(target) || hidden_while_label_shown(target) {
        // 不出自绘 tip，也不让原生 title 在 ~1 s 后顶上来当替补
        stash_native_title(target);
        return;
    }
    el.set_hidden(false);
    if !render_tip(&el, target) {
        el.set_hidden(true);
        return;
    }
    place(&el, target);
    stash_native_title(target);
}

/// 事件目标 → tip 锚点（是 `Element` 才找，`closest` 含自身）。
/// 若命中的是未截断的溢出提示 / 标签已显示的提示，且祖先另有 `[data-tip]`，则让位于祖先（如竞技场行提示）。
pub(crate) fn tip_target(node: Option<web_sys::EventTarget>) -> Option<web_sys::Element> {
    let el = node?.dyn_into::<web_sys::Element>().ok()?;
    let first = el.closest(TIP_SELECTOR).ok().flatten()?;
    let mut cur = first.clone();
    while hidden_unless_truncated(&cur) || hidden_while_label_shown(&cur) {
        let Some(next) = cur
            .parent_element()
            .and_then(|p| p.closest(TIP_SELECTOR).ok().flatten())
        else {
            return Some(first);
        };
        cur = next;
    }
    // 内层仅为省略截断标签而外层带有富数据表时，合并到外层展示（完整名自动升为 tip-title）。
    if cur.has_attribute("data-tip-overflow")
        && !cur.has_attribute("data-tip-kv")
        && !cur.has_attribute("data-tip-legend")
    {
        if let Some(rich) = cur
            .parent_element()
            .and_then(|p| p.closest("[data-tip-kv], [data-tip-legend]").ok().flatten())
        {
            return Some(rich);
        }
    }
    Some(cur)
}

fn watch_anchor(target: &web_sys::Element) {
    ANCHOR_OBSERVER.with_borrow_mut(|o| o.watch(target, on_anchor_mutations));
}

/// 悬停 / 聚焦到一个锚点：换锚点、摘原生 `title`、开始观察提示属性、挂 350 ms 计时。
/// 已是当前锚点时什么都不做。
pub(crate) fn hover(target: web_sys::Element) {
    if is_tip_anchor(&target) {
        return;
    }
    hide_tip();
    ANCHOR.with_borrow_mut(|a| *a = Some(target.clone()));
    stash_native_title(&target);
    watch_anchor(&target);
    let delay_ms = tip_delay_ms(target.has_attribute("data-tip-overflow"));
    let token = with_arming(TipArming::arm);
    let armed = crate::timers::timeout(
        move || {
            // 已收起 / 已换锚点的旧计时：什么都不做（不碰新计时的 id，也不出 tip）
            if !with_arming(|a| a.fire(token)) {
                return;
            }
            TIMER.set(None);
            show_for(&target);
        },
        Duration::from_millis(delay_ms),
    );
    if let Some(timer) = armed {
        TIMER.set(Some(timer));
    }
}

/// 立即在 `target` 上出 tip（不等 350 ms）。已是当前锚点时什么都不做。
pub(crate) fn show_now(target: web_sys::Element) {
    if is_tip_anchor(&target) {
        return;
    }
    hide_tip();
    ANCHOR.with_borrow_mut(|a| *a = Some(target.clone()));
    watch_anchor(&target);
    show_for(&target);
}

/// 离开锚点（mouseout / focusout，捕获阶段）：`relatedTarget` 仍在锚点里不算离开。
pub(crate) fn on_out(ev: web_sys::Event) {
    // MouseEvent / FocusEvent 都有 relatedTarget：经 Reflect 取，两种事件一份处理
    let ev_js: &JsValue = ev.as_ref();
    let related = js_sys::Reflect::get(ev_js, &JsValue::from_str("relatedTarget"))
        .ok()
        .and_then(|r| r.dyn_into::<web_sys::Node>().ok());
    if let Some(related) = related {
        let inside = ANCHOR.with_borrow(|a| a.as_ref().is_some_and(|a| a.contains(Some(&related))));
        if inside {
            return;
        }
    }
    hide_tip();
}

/// 当前锚点的提示属性被原位改写了（hm-ui 原位 patch，悬停中的锚点不随之脱离文档）：新 `title` 收进暂存
/// 并从节点上摘掉（不叠系统气泡，移开时 [`hide_tip`] 装回的是新值），已显示的 tip 按新属性重绘、没东西可显示就收起；
/// 计时中的到点由 [`show_for`] 读新属性。锚点已脱离文档或已 inert 时收起。
fn on_anchor_mutations(records: &JsValue) {
    let Some(anchor) = anchor() else {
        return;
    };
    if let Some(stash) = ANCHOR_OBSERVER.with_borrow(|o| o.title_change(records, &anchor)) {
        STASHED_TITLE.with_borrow_mut(|s| *s = stash);
    }
    if !anchor.is_connected() {
        hide_tip();
        return;
    }
    if inert(&anchor) {
        dismiss_tip_box();
        stash_native_title(&anchor);
        return;
    }
    let Some(tip) = tip_el() else {
        return;
    };
    if tip.hidden() {
        return;
    }
    if render_tip(&tip, &anchor) {
        place(&tip, &anchor);
    } else {
        hide_tip();
    }
}

/// 重涂轮核对 tip 锚点（悬浮层：宿主帧 / 本地增删行之后的 rAF）。属性观察器只看锚点属性：带键 `<For>` 把悬停行整个
/// 挪位（打出前面一张，行跟着身份上移）时没有属性记录，tip 停在旧位置；行被摘掉时 tip 也一直挂着。这里挪了位就按新矩形
/// 重落位，脱离文档就收起。tip 显示中每轮多读一次锚点矩形，没显示不读。
pub(crate) fn follow_anchor() {
    let Some(anchor) = anchor() else {
        return;
    };
    match follow(anchor.is_connected(), PLACED_AT.get(), || rect_of(&anchor)) {
        Follow::Stay => {}
        Follow::Hide => hide_tip(),
        Follow::Place => {
            if let Some(el) = tip_el() {
                place(&el, &anchor);
            }
        }
    }
}

/// 挂一个伴随窗口整个生命周期的监听（回调交给 JS GC）。
pub(crate) fn add_listener(
    target: &web_sys::EventTarget,
    event: &str,
    capture: bool,
    handler: fn(web_sys::Event),
) {
    let cb = Closure::<dyn FnMut(JsValue)>::new(move |ev: JsValue| {
        handler(ev.unchecked_into::<web_sys::Event>());
    });
    let res = target.add_event_listener_with_callback_and_bool(
        event,
        cb.as_ref().unchecked_ref(),
        capture,
    );
    match res {
        Ok(()) => cb.forget(),
        Err(err) => dev_warn!("[hm-ui] 绑定 {event} 失败：{err:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tip_observer::TIP_ATTRS;

    #[test]
    fn tip_pairs_accepts_pairs_and_ignores_garbage() {
        assert_eq!(
            tip_pairs(Some(r#"[["样本量","1,204 局"],["护甲",0],["x"],[3,4]]"#)),
            vec![
                ("样本量".to_owned(), "1,204 局".to_owned()),
                ("护甲".to_owned(), "0".to_owned()),
                ("3".to_owned(), "4".to_owned()),
            ]
        );
        assert!(tip_pairs(Some("not json")).is_empty());
        assert!(tip_pairs(Some(r#"{"a":1}"#)).is_empty());
        assert!(tip_pairs(Some("")).is_empty());
        assert!(tip_pairs(None).is_empty());
    }

    /// 锚点选择器与 [`TIP_ATTRS`]（观察器看的提示属性）一一对应：只有原生 title / aria-label 的不算锚点。
    #[test]
    fn tip_selector_lists_exactly_the_tip_attributes() {
        let listed: Vec<&str> = TIP_SELECTOR
            .split(", ")
            .map(|s| s.trim_start_matches('[').trim_end_matches(']'))
            .collect();
        assert_eq!(listed, TIP_ATTRS);
    }

    /// 锚点类型锁：事件目标与锚点都按 `Element` 处理，SVG 图标与 HTML 元素一样是合法锚点（改回 `HtmlElement`
    /// 会在这里编不过）。
    #[test]
    fn tip_target_is_typed_on_element() {
        let _typed: fn(Option<web_sys::EventTarget>) -> Option<web_sys::Element> = tip_target;
    }

    /// 收起（hide_tip）之后到点的旧计时不放行；换锚点后旧计时作废、新计时放行且只放行一次。
    #[test]
    fn tip_arming_drops_cancelled_and_superseded_timers() {
        let mut a = TipArming::new();
        // 悬停 ⋯ → 350 ms 内点到菜单外（mouseout / focusout → hide_tip）→ 旧计时到点
        let t1 = a.arm();
        a.cancel();
        assert!(!a.fire(t1), "收起后旧计时不得再出 tip");
        // 悬停 A → 移到 B：A 的计时作废，B 的放行一次
        let ta = a.arm();
        let tb = a.arm();
        assert!(!a.fire(ta), "换锚点后旧计时作废");
        assert!(a.fire(tb), "当前计时放行");
        assert!(!a.fire(tb), "同一代次只放行一次");
        // 旧计时晚到不影响随后挂上的新计时
        let tc = a.arm();
        assert!(!a.fire(tb));
        assert!(a.fire(tc));
    }

    #[test]
    fn tip_sits_above_anchor_centered() {
        // 锚点 (100,200) 40×20，tip 60×30，视口 1000×800
        assert_eq!(
            place_tip((100.0, 200.0, 40.0, 20.0), (60.0, 30.0), (1000.0, 800.0)),
            (90.0, 162.0)
        );
    }

    #[test]
    fn tip_flips_below_when_no_room_above() {
        assert_eq!(
            place_tip((100.0, 10.0, 40.0, 20.0), (60.0, 30.0), (1000.0, 800.0)),
            (90.0, 38.0)
        );
    }

    #[test]
    fn tip_is_clamped_into_viewport() {
        // 贴右缘：left 夹到 1000 − 60 − 8
        let (left, _) = place_tip((990.0, 400.0, 10.0, 10.0), (60.0, 30.0), (1000.0, 800.0));
        assert_eq!(left, 932.0);
        // 贴左缘：left 夹到 8
        let (left, _) = place_tip((0.0, 400.0, 4.0, 10.0), (60.0, 30.0), (1000.0, 800.0));
        assert_eq!(left, 8.0);
        // 翻到下方仍越过底边：top 夹到 800 − 30 − 8
        let (_, top) = place_tip((100.0, 5.0, 40.0, 790.0), (60.0, 30.0), (1000.0, 800.0));
        assert_eq!(top, 762.0);
    }

    /// 落位已取整且不小于 8，整数格式化写出的像素串与 f64 `Display` 的写法逐字相同。
    #[test]
    fn tip_px_text_matches_display_for_rounded_positions() {
        let placed = [
            place_tip((100.0, 200.0, 40.0, 20.0), (60.0, 30.0), (1000.0, 800.0)),
            place_tip((0.0, 400.0, 4.0, 10.0), (60.0, 30.0), (1000.0, 800.0)),
            place_tip((133.7, 12.25, 41.5, 19.6), (61.3, 29.9), (1000.0, 800.0)),
            place_tip(
                (3790.4, 2100.6, 33.3, 18.8),
                (240.5, 64.4),
                (3840.0, 2160.0),
            ),
        ];
        for (left, top) in placed {
            assert_eq!(int_px(left), format!("{left}px"));
            assert_eq!(int_px(top), format!("{top}px"));
        }
    }

    /// 共用部件改原生 `title` 时，元素正是当前锚点就只进暂存（提示变空即清空暂存，
    /// 移开时 [`hide_tip`] 不再装回 hover 前的旧值）；其余元素照常写 / 删属性。
    #[test]
    fn native_title_writes_on_the_anchor_only_restash() {
        assert_eq!(title_write(true, Some("新")), TitleWrite::Stash(Some("新")));
        assert_eq!(
            title_write(true, None),
            TitleWrite::Stash(None),
            "变空即清空暂存"
        );
        assert_eq!(title_write(false, Some("新")), TitleWrite::Attr(Some("新")));
        assert_eq!(title_write(false, None), TitleWrite::Attr(None));
    }

    /// 卡名 tip「没截断不出，截断了才出完整卡名」的两处判定：
    /// `data-tip-overflow` 只在内容真被截断时放行；移开时暂存的原生 `title` 只在锚点此刻没有 `title` 时装回。
    #[test]
    fn name_tip_only_when_truncated_and_title_is_restored() {
        assert!(truncation_hides(true, 80, 80), "没截断：不出");
        assert!(truncation_hides(true, 40, 80));
        assert!(!truncation_hides(true, 81, 80), "截断了：出完整卡名");
        assert!(
            !truncation_hides(false, 40, 80),
            "没挂 data-tip-overflow 的锚点不受影响"
        );
        let s = |v: &str| Some(v.to_owned());
        assert_eq!(title_to_restore(s("旧名"), false), s("旧名"));
        assert_eq!(
            title_to_restore(s("旧名"), true),
            None,
            "hover 期间已被写上新 title：不拿旧值盖回"
        );
        assert_eq!(title_to_restore(None, false), None);
    }

    /// 悬停行被带键 `<For>` 挪位时 tip 跟到新位置，没挪不重排；行被摘掉时收起（计时中的
    /// 一并收）；没显示 / 已脱离都不读锚点矩形。
    #[test]
    fn tip_follows_a_moved_anchor_and_hides_a_detached_one() {
        let row = [10.0, 200.0, 180.0, 24.0];
        let moved_up = [10.0, 176.0, 180.0, 24.0];
        let reads = Cell::new(0_u32);
        let at = |r: [f64; 4]| {
            reads.set(reads.get() + 1);
            r
        };
        assert_eq!(follow(true, Some(row), || at(row)), Follow::Stay, "没挪");
        assert_eq!(
            follow(true, Some(row), || at(moved_up)),
            Follow::Place,
            "打出前面一张：行上移一格"
        );
        assert_eq!(
            follow(true, Some(row), || at([10.0, 200.0, 200.0, 24.0])),
            Follow::Place,
            "变宽也重排"
        );
        assert_eq!(
            follow(true, Some(row), || at([0.0; 4])),
            Follow::Hide,
            "面板被热键收起（display:none）：不贴到左上角"
        );
        assert_eq!(reads.get(), 4);
        assert_eq!(follow(true, None, || at(moved_up)), Follow::Stay, "没显示");
        assert_eq!(follow(false, Some(row), || at(row)), Follow::Hide, "行没了");
        assert_eq!(
            follow(false, None, || at(row)),
            Follow::Hide,
            "计时中行没了：连计时一起收"
        );
        assert_eq!(reads.get(), 4, "没显示 / 已脱离不读布局");
    }

    #[test]
    fn overflow_tip_uses_marquee_friendly_delay() {
        assert_eq!(tip_delay_ms(false), 150);
        assert_eq!(tip_delay_ms(true), 700);
    }
}
