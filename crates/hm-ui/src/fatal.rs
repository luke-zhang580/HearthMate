//! 全局致命兜底：窗口异常、未处理拒绝、入口初始化失败与 Rust panic。
//!
//!
//! - `window` 的 `error` / `unhandledrejection` → 顶部致命横幅「Unexpected error: …」，同时经 `renderer-log`
//!   落宿主日志（release 包没有 stderr，渲染层异常只在 devtools 里可见）；
//! - panic：在 `console_error_panic_hook`（控制台打栈）之后再挂一层 hook，把 panic 文本交给同一条横幅；
//! - 入口初始化失败由壳的 start_frames 回调调用 show_fatal(FatalKind::Init, …)。
//!
//! **panic 路径的约束**：hm-ui 两档 profile 都是 `panic = "abort"`，hook 返回后 wasm 立刻 trap，实例此后
//! 不能再可靠运行（借用标记、响应式图都停在半途）。所以 hook 里只做**同步**的 DOM 写入和一次**同步发出**
//! 的 invoke：不 spawn、不 await、不读信号、RefCell 只用 `try_borrow`（借用冲突时退回英文文案，不再 panic）。
//! `renderer-log` 的 Promise 交给 JS 内建 `Boolean` 收尾（[`crate::bridge::invoke_detached`]），落定时不回 wasm；
//! 「关闭」按钮的点击处理是 `classList.toggle.bind(classList, "hidden", true)`——纯 JS 绑定函数，trap 之后也能关。
//! panic 之后再来的 `error`（trap 本身会以 `RuntimeError: unreachable` 冒到 window）不再改写横幅。
//! trap 后 wasm 无法可靠继续处理帧与交互，所以 panic 横幅在文案后追加
//! 「界面已停止响应」，并在「关闭」前加一颗「重新载入」，点击处理是 `location.reload.bind(location)`（同样是纯 JS
//! 绑定函数）。普通（非 panic）错误的横幅不变。
//!
//! 页面已有 #fatal-banner 时复用，没有时创建静态横幅：
//! banner err fatal fatal-banner hidden 类、role="alert"、图标、.txt 文案与
//! .btn.ghost 关闭按钮；最小兜底样式通过 CSSOM 设置。字典就绪时使用 fatal.init / fatal.unhandled /
//! fatal.dismiss，否则使用英文回退；壳在字典变化时调用 remember_dict 保存快照。
//!
//! **悬浮层分支**：壳调用 set_overlay_host 后，错误改走左上角致命提示行
//! #overlay-fatal（role="alert"，文案为 head: msg，不创建按钮）。
//! overlay.css 使用 pointer-events:none，不挡游戏点击；运行期错误 8 s 后收起，启动失败与
//! panic 常驻；不复用主窗的通栏 `#fatal-banner`（44 px 整宽、不在命中白名单里、锁定时点不到「关闭」）。全屏穿透层
//! panic 时先发一条空矩形的 `overlay-set-ignore`（宿主对空矩形恒穿透），再画提示：trap 之后命中矩形不再上报，
//! 宿主若沿用最后一次的矩形，面板区域会一直吞掉游戏点击。独立面板窗不走穿透，不发。trap 之后观察器 / rAF / 事件回调
//! 仍会重入 wasm，命中矩形的采样与上报都先看 [`panicked`] 早退，免得报出非空矩形盖掉这条。
//!
//! **悬浮层 panic 的恢复**：悬浮层没有可点击的重载按钮，因此 hook 在 trap 前
//! 先隐藏 body 下除 #overlay-fatal 外的节点，
//! （[`conceal_overlay`]：过期的牌表 / 计数不能继续挂在游戏画面上），再按退避排一次 `location.reload`
//! （[`schedule_overlay_reload`]）：重载函数是 `location.reload.bind(location)` 交给 `setTimeout`——纯 JS 绑定函数，
//! trap 之后由浏览器自己执行、不回 wasm；CSP 没有 `unsafe-eval`，不用 `eval` / `new Function` / 字符串 setTimeout。
//! 退避记账在 sessionStorage（同窗口重载后还在；不可用时退到 `window.name`，按首次起算）：5 分钟内第 1 / 2 / 3 次分别等 1 s / 5 s / 30 s，再多就不重载，
//! 致命行第二行改写「已停止自动恢复，请重启 HearthMate」（[`plan_overlay_reload`] / [`overlay_recovery_text`]）。
//!
//! **主窗 panic 自动恢复**：复用同一套退避（auto_reload_main），记账使用独立键
//! [`MAIN_RELOAD_KEY`]，两窗不互相计数。横幅文案后接一句倒计时，「重新载入」之后加「取消自动重载」（撤计时、删倒计时句、
//! 删自己，都是纯 JS 绑定函数）。页面上还有看得见的未保存输入（[`MAIN_EDITING_SELECTOR`]）时至少等 15 s，倒计时句提醒先
//! 抄走或取消。退避用尽后不再排，横幅停在原样，手动「重新载入」照旧。

use std::cell::{Cell, RefCell};

use hm_contract::overlay::OVERLAY_PANIC_RELOAD_KEY as OVERLAY_RELOAD_KEY;
use js_sys::{Array, Function, Object, Reflect};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::i18n::I18n;

/// 单条渲染层上报的长度上限；宿主另做截断。
pub const RENDERER_LOG_MAX_CHARS: usize = 4000;
/// 横幅与状态页失败 toast 共用的错误文本展示长度上限。
pub(crate) const DETAIL_MAX_CHARS: usize = 200;
const SVG_NS: &str = "http://www.w3.org/2000/svg";
/// 动态横幅的最小 CSSOM 兜底样式，使缺少页面对应 CSS 时仍可见。
const FALLBACK_CSS: &str =
    "position:fixed;top:0;left:0;right:0;z-index:var(--z-fatal,1100);display:flex;\
align-items:center;gap:12px;min-height:44px;padding:0 16px;\
background:var(--hm-err-soft,rgba(120,24,32,.94));color:var(--hm-err-text,#fff);\
border-bottom:1px solid var(--hm-err-line,transparent);\
font:13px/1.4 var(--hm-font,sans-serif)";

/// 致命错误的来源。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FatalKind {
    /// 入口初始化失败。
    Init,
    /// 未处理的 Promise 拒绝或未捕获异常。
    Unhandled,
    /// Rust panic（横幅文案同 `Unhandled`；日志里单独标出）
    Panic,
}

impl FatalKind {
    /// 写入日志正文的错误种类名。
    pub fn label(self) -> &'static str {
        match self {
            Self::Init => "init",
            Self::Unhandled => "unhandled",
            Self::Panic => "panic",
        }
    }
}

/// 悬浮层致命行 id，对应 overlay.css 中的 #overlay-fatal。
const OVERLAY_FATAL_ID: &str = "overlay-fatal";
/// 运行期错误提示在 8 秒后收起，避免持续遮挡游戏画面。
const OVERLAY_HIDE_MS: i32 = 8000;

/// 自动重载退避：统计窗内前三次分别等待 1、5、30 秒，之后停止自动重载。
const OVERLAY_RELOAD_BACKOFF_MS: [u32; 3] = [1_000, 5_000, 30_000];
/// 自动重载统计窗为 5 分钟；账中使用整数毫秒，避免浮点格式化与解析。
const OVERLAY_RELOAD_WINDOW_MS: u64 = 300_000;
/// sessionStorage 不可用时将账记在 window.name，前缀为
/// [`OVERLAY_RELOAD_KEY`]（契约常量；sessionStorage 跟着窗口走，同窗口 `location.reload` 之后还在，重启应用 / 宿主
/// 重建窗口后清零）加 `=`；不带这个前缀的 name 不是我们的，当空账。
const OVERLAY_RELOAD_NAME_PREFIX: &str = "hmOverlayPanicReloads=";
/// panic 时隐藏 body 下除致命行外的子节点，包括面板、校准、遮罩、大图和 tooltip。
const OVERLAY_CONCEAL_SELECTOR: &str = "body > :not(#overlay-fatal)";

/// 主窗自动重载使用独立记账键，与悬浮层不共享次数。
const MAIN_RELOAD_KEY: &str = "hmMainPanicReloads";
/// 主窗在 window.name 中的记账前缀，规则同 OVERLAY_RELOAD_NAME_PREFIX。
const MAIN_RELOAD_NAME_PREFIX: &str = "hmMainPanicReloads=";
/// 主窗存在未保存输入时的最短自动重载等待时间，留出取消或抄录的机会。
const MAIN_EDIT_GRACE_MS: u32 = 15_000;
/// 判断主窗是否有可见且重载后会丢失的输入：panic 路径不读取信号，只同步查询 DOM（
/// 不派发事件）：卡组 / 对手卡组导入框、卡组库新增表单里打了字（`:placeholder-shown` 不成立）；卡组库行内编辑展开着；
/// 组卡器草稿非空；有打开着的对话框；焦点停在可输入的框里。设置页逐项即存，只按焦点算。
const MAIN_EDITING_SELECTOR: &str = "#deck-import:not(:placeholder-shown),\
#opp-deck-import:not(:placeholder-shown),#decklib-form [placeholder]:not(:placeholder-shown),\
.decklib-edit-form,#builder-list>*,dialog[open],textarea:focus:not([readonly]),\
input:focus:not([type=checkbox]):not([type=radio]):not([type=range])";

/// 悬浮层模式（[`set_overlay_host`]）。悬浮层专属代码走函数指针、只经 [`set_overlay_host`] 装进来：主窗包不调它，
/// 专属的隐藏内容与自动重载函数仅从这份登记表进入调用图，主窗未登记时可由链接器剥除。
#[derive(Clone, Copy)]
struct OverlayFatal {
    /// 全屏穿透层（非独立面板窗）：panic 时要先放开宿主的命中矩形
    click_through: bool,
    /// 画悬浮层致命行（[`overlay_line`]；panic 时顺带排自动重载）
    paint: fn(&I18n, FatalKind, &str),
    /// 放开命中矩形（[`release_click_through`]）
    release: fn(),
    /// panic 时隐藏悬浮层内容（conceal_overlay）。
    conceal: fn(),
}

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
    /// 已经因 panic 挂过横幅：之后的 `error`（多半就是 trap 冒出来的 `unreachable`）不再改写它
    static PANICKED: Cell<bool> = const { Cell::new(false) };
    /// 壳最近一次的字典快照（[`remember_dict`]）
    static DICT: RefCell<Option<I18n>> = const { RefCell::new(None) };
    /// 悬浮层模式：`None` = 主窗 / 状态页（通栏 `#fatal-banner`）
    static OVERLAY: Cell<Option<OverlayFatal>> = const { Cell::new(None) };
    /// `#overlay-fatal` 的自动收起计时：(setTimeout 句柄, 到点时刻 epoch ms)。句柄存 JS 原样的 id（[`crate::timers`]，
    /// 不经 i32）；到点时刻用来判断句柄是否还活着（回调是纯 JS 绑定函数，到点后不回 wasm 清这一格）
    static OVERLAY_HIDE_TIMER: Cell<Option<(crate::timers::Timer, f64)>> = const { Cell::new(None) };
}

/// 本实例已经 panic 过（[`on_panic`] 第一步置位；TLS 不可用按已 panic）。悬浮层命中矩形的采样与上报据此早退
/// （`overlay/hit.rs`、`overlay/host.rs` `report_ignore`）；panic 那条空矩形走 [`release_click_through`] 直发，不经这道门。
pub(crate) fn panicked() -> bool {
    PANICKED.try_with(Cell::get).unwrap_or(true)
}

/// 单测：把本线程标成已 panic（libtest 每个用例一条线程，互不串）。
#[cfg(test)]
pub(crate) fn mark_panicked() {
    PANICKED.with(|p| p.set(true));
}

/* ───────────────────────── 纯函数（原生单测） ───────────────────────── */

/// 错误展示文本：折叠连续空白并去首尾，空串用 Unknown error。
/// 超长时保留 max−1 个 Unicode 标量值并加省略号；计数按 Rust chars，不按 UTF-16 码元。
pub fn error_text(raw: &str, max: usize) -> String {
    let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return "Unknown error".to_owned();
    }
    if text.chars().count() <= max {
        return text;
    }
    let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// 横幅文案按错误种类取词，字典缺键时使用英文回退。
pub fn banner_text(dict: &I18n, kind: FatalKind, detail: &str) -> String {
    let vars = [("err", detail)];
    match kind {
        FatalKind::Init => dict.format_or(
            "fatal.init",
            "HearthMate failed to initialize: {err}",
            &vars,
        ),
        FatalKind::Unhandled | FatalKind::Panic => {
            dict.format_or("fatal.unhandled", "Unexpected error: {err}", &vars)
        }
    }
}

/// 悬浮层提示为 head: msg，panic 使用运行期错误标题。
/// 不追加主窗的重新载入指引，因为悬浮层提示不提供可点击按钮。
fn overlay_fatal_text(dict: &I18n, kind: FatalKind, detail: &str) -> String {
    let head = match kind {
        FatalKind::Init => dict.text_or("overlay.fatalBoot", "HearthMate overlay failed to start"),
        FatalKind::Unhandled | FatalKind::Panic => {
            dict.text_or("overlay.fatalUnhandled", "HearthMate overlay error")
        }
    };
    format!("{head}: {detail}")
}

/// 仅运行期错误自动收起；初始化失败和 panic 保持显示。
fn overlay_auto_hide(kind: FatalKind) -> bool {
    kind == FatalKind::Unhandled
}

/// 上一只收起计时还没到点（到点后句柄已失效，不再 `clearTimeout`，免得误清别人复用的句柄）。
fn hide_timer_live(due_ms: f64, now_ms: f64) -> bool {
    now_ms < due_ms
}

/// panic 横幅追加的一句与「重新载入」钮的文案。字典里没有这两个键（panic 早于首个字典、借用冲突退回空字典、
/// 首帧前的启动字典）时用内置双语，英文在前、中文在后。
fn panic_texts(dict: &I18n) -> (String, String) {
    (
        dict.text_or(
            "fatal.stalled",
            "The interface has stopped responding; reload to continue. 界面已停止响应，请重新载入。",
        ),
        dict.text_or("fatal.reload", "Reload · 重新载入"),
    )
}

/// 记账时刻先 trim，再解析纯十进制数字；空串、符号、小数点、非数字或溢出均拒绝。
fn ledger_ms(s: &str) -> Option<u64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    s.bytes().try_fold(0_u64, |acc, b| {
        let digit = b.wrapping_sub(b'0');
        if digit > 9 {
            return None;
        }
        acc.checked_mul(10)?.checked_add(u64::from(digit))
    })
}

/// 保留与当前时刻相差小于统计窗的重载记录；坏数及两个方向越界的时刻都丢弃，
/// 「未来」很远的旧账也丢，免得一次回拨把自动重载封死。重复的时刻只算一次：两份账（sessionStorage / `window.name`）
/// 合起来读时同一次重载可能两边都有，而两次重载之间至少隔 1 s，不会撞在同一毫秒。
fn recent_reloads(ledger: &str, now_ms: u64) -> Vec<u64> {
    let mut recent = Vec::new();
    for t in ledger.split(',').filter_map(ledger_ms) {
        if t.abs_diff(now_ms) < OVERLAY_RELOAD_WINDOW_MS && !recent.contains(&t) {
            recent.push(t);
        }
    }
    recent
}

/// 按统计窗内已有次数选择退避档，并将当前时刻追加到账；
/// 满档返回 `None`（不再重载，致命行常驻）。返回 (等待毫秒, 写回的新账)。整数格式化与包内其他整数共用一份实现。
fn plan_overlay_reload(ledger: &str, now_ms: u64) -> Option<(u32, String)> {
    let mut recent = recent_reloads(ledger, now_ms);
    let delay = *OVERLAY_RELOAD_BACKOFF_MS.get(recent.len())?;
    recent.push(now_ms);
    let next = recent
        .iter()
        .map(u64::to_string)
        .collect::<Vec<_>>()
        .join(",");
    Some((delay, next))
}

/// 主窗复用 plan_overlay_reload 的记账与退避；存在未保存输入时至少等待
/// [`MAIN_EDIT_GRACE_MS`]。满档照样不重载（编辑中也不放宽次数）。
fn plan_main_reload(ledger: &str, now_ms: u64, editing: bool) -> Option<(u32, String)> {
    let (delay, next) = plan_overlay_reload(ledger, now_ms)?;
    let floor = if editing { MAIN_EDIT_GRACE_MS } else { 0 };
    Some((delay.max(floor), next))
}

/// 合并 sessionStorage 与当前窗口 name 中带指定前缀的记账；存储不可用或读取失败视为缺省，
/// 未记账时为空串，重复时刻由 recent_reloads 去重。
/// 写账时 sessionStorage 写不进去才退到 `window.name`，所以「读得到、写不进」时次数也照样累计。两边都没有就是空账——
/// 按首次处理，不因记不了账就把第一次 panic 说成「反复出错」。
/// prefix 区分主窗与悬浮层在 window.name 中的记账。
fn pick_ledger(stored: Option<String>, name: Option<String>, prefix: &str) -> String {
    let mut ledger = stored.unwrap_or_default();
    if let Some(rest) = name.as_deref().and_then(|n| n.strip_prefix(prefix)) {
        ledger.push(',');
        ledger.push_str(rest);
    }
    ledger
}

/// 悬浮层恢复提示：已排重载时显示静态等待秒数，否则显示手动恢复方式。缺少字典时
/// 使用内置双语，英文在前、中文在后。托盘的悬浮层开关只改设置，
/// 不重建窗口，不能恢复已 trap 的实例，因此提示重启应用。托盘可以关闭，
/// 恢复说明同时提供关闭主窗及任务管理器的退出路径。
fn overlay_recovery_text(dict: &I18n, delay_ms: Option<u32>) -> String {
    match delay_ms {
        Some(ms) => {
            let sec = (ms / 1000).max(1).to_string();
            dict.format_or(
                "overlay.fatalReloading",
                "Recovering: reloading the overlay in {sec} s… · 正在自动恢复：{sec} 秒后重新载入悬浮层…",
                &[("sec", sec.as_str())],
            )
        }
        None => dict.text_or(
            "overlay.fatalStopped",
            "The overlay kept failing, so automatic recovery has stopped. Restart HearthMate: right-click the \
tray icon and choose Quit; if there is no tray icon, close the main window to quit (if the main window is not \
open, end the HearthMate process in Task Manager), then open it again. 悬浮层反复出错，已停止自动恢复。请重启 \
HearthMate：右键托盘图标选「退出」；没有托盘图标时关闭主窗即可退出（主窗不在时可在任务管理器里结束 HearthMate \
进程），再重新打开。",
        ),
    }
}

/// 主窗重载提示使用静态秒数；trap 后不逐秒刷新，检测到未保存输入时提醒抄录或取消。
/// 字典里没有这两个键时用内置双语（同 [`panic_texts`]）。
fn main_reload_text(dict: &I18n, delay_ms: u32, editing: bool) -> String {
    let sec = (delay_ms / 1000).max(1).to_string();
    let vars = [("sec", sec.as_str())];
    if editing {
        dict.format_or(
            "fatal.autoReloadEditing",
            "Reloading in {sec} s; unsaved input will be lost, so copy it first or cancel. \
{sec} 秒后自动重新载入，未保存的输入会丢失，请先复制或取消。",
            &vars,
        )
    } else {
        dict.format_or(
            "fatal.autoReload",
            "Reloading in {sec} s. {sec} 秒后自动重新载入。",
            &vars,
        )
    }
}

/// 一条异常的上报正文：`[hm-ui] <种类>: <正文>`，截到 [`RENDERER_LOG_MAX_CHARS`]。
pub fn log_text(kind: FatalKind, body: &str) -> String {
    format!("[hm-ui] {}: {body}", kind.label())
        .chars()
        .take(RENDERER_LOG_MAX_CHARS)
        .collect()
}

/// panic 载荷里的消息（`panic!("…")` 是 `&str`，带格式参数的是 `String`）。
fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "panic".to_owned()
    }
}

/* ───────────────────────── 字典 ───────────────────────── */

/// 壳在换字典时抄一份进来（`Effect` 里调，随字典重跑）；致命路径只读、不订阅。
pub fn remember_dict(dict: I18n) {
    DICT.with(|d| {
        if let Ok(mut slot) = d.try_borrow_mut() {
            *slot = Some(dict);
        }
    });
}

/// 当前字典快照；没有 / 借用冲突（panic 正好发生在写字典途中）时用空字典 → 全部英文回退。
fn dict_snapshot() -> I18n {
    DICT.try_with(|d| d.try_borrow().ok().and_then(|slot| slot.clone()))
        .ok()
        .flatten()
        .unwrap_or_default()
}

/* ───────────────────────── 横幅 ───────────────────────── */

fn svg_icon(doc: &web_sys::Document, name: &str, class: &str) -> Option<web_sys::Element> {
    let svg = doc.create_element_ns(Some(SVG_NS), "svg").ok()?;
    svg.set_attribute("class", class).ok()?;
    svg.set_attribute("aria-hidden", "true").ok()?;
    let use_el = doc.create_element_ns(Some(SVG_NS), "use").ok()?;
    use_el.set_attribute("href", &format!("#{name}")).ok()?;
    svg.append_child(&use_el).ok()?;
    Some(svg)
}

/// `target[method].bind(target, ...args)`：纯 JS 绑定函数。挂到按钮的 `onclick` 后点击不经 wasm，trap 之后照样能用。
fn js_bound(target: &JsValue, method: &str, args: &[JsValue]) -> Option<Function> {
    let func = Reflect::get(target, &JsValue::from_str(method)).ok()?;
    let bind: Function = Reflect::get(&func, &JsValue::from_str("bind"))
        .ok()?
        .dyn_into()
        .ok()?;
    let list = Array::new();
    list.push(target);
    for arg in args {
        list.push(arg);
    }
    Reflect::apply(&bind, &func, &list)
        .ok()?
        .dyn_into::<Function>()
        .ok()
}

/// 「关闭」：`banner.classList.toggle.bind(banner.classList, "hidden", true)` 挂到按钮的 `onclick`
/// （纯 JS 绑定函数，trap 之后也能关；属性赋值天然幂等，重复挂不会叠监听）。
fn bind_dismiss(button: &web_sys::Element, banner: &web_sys::Element) {
    let Some(button) = button.dyn_ref::<web_sys::HtmlElement>() else {
        return;
    };
    let list: JsValue = banner.class_list().into();
    let args = [JsValue::from_str("hidden"), JsValue::TRUE];
    if let Some(hide) = js_bound(&list, "toggle", &args) {
        button.set_onclick(Some(&hide));
    }
}

/// panic 横幅的「重新载入」：`.btn.secondary`（同更新横幅的动作钮）+ 刷新图标 + 文案，点击处理是
/// `location.reload.bind(location)`。`margin-left: auto` 经 CSSOM 写，把它和「关闭」并到右侧（主窗 `.fatal-banner`
/// 是 `justify-content: space-between`，三个子节点时它会落在正中）。
fn reload_button(doc: &web_sys::Document, label: &str) -> Option<web_sys::Element> {
    let button = doc.create_element("button").ok()?;
    button.set_attribute("type", "button").ok()?;
    button.set_id("fatal-banner-reload");
    button.set_class_name("btn secondary");
    let icon = svg_icon(doc, "i-refresh", "ic")?;
    let text = doc.create_element("span").ok()?;
    text.set_text_content(Some(label));
    button.append_child(&icon).ok()?;
    button.append_child(&text).ok()?;
    let html = button.dyn_ref::<web_sys::HtmlElement>()?;
    let _margin = html.style().set_property("margin-left", "auto");
    let location: JsValue = web_sys::window()?.location().into();
    html.set_onclick(Some(&js_bound(&location, "reload", &[])?));
    Some(button)
}

/// 「重新载入」插在「关闭」之前（已经有就不再加：每个实例只 panic 一次，这里只是防御）。
fn add_reload(doc: &web_sys::Document, banner: &web_sys::Element, label: &str) {
    if doc.get_element_by_id("fatal-banner-reload").is_some() {
        return;
    }
    let Some(button) = reload_button(doc, label) else {
        return;
    };
    let dismiss = doc.get_element_by_id("fatal-banner-dismiss");
    if banner.insert_before(&button, dismiss.as_deref()).is_err() {
        let _appended = banner.append_child(&button);
    }
}

/// 横幅两个节点：外框与文案槽。
struct BannerNodes {
    banner: web_sys::Element,
    text: web_sys::Element,
}

/// 复用页面中的 #fatal-banner；没有时创建并插到 body 最前。
fn ensure_banner(doc: &web_sys::Document, dismiss_label: &str) -> Option<BannerNodes> {
    if let (Some(banner), Some(text)) = (
        doc.get_element_by_id("fatal-banner"),
        doc.get_element_by_id("fatal-banner-text"),
    ) {
        if let Some(button) = doc.get_element_by_id("fatal-banner-dismiss") {
            bind_dismiss(&button, &banner);
        }
        return Some(BannerNodes { banner, text });
    }
    let banner = doc.create_element("div").ok()?;
    banner.set_id("fatal-banner");
    // 两窗共用的横幅 .banner + 状态类 .err（tokens.css）；旧类名 .fatal-banner 保留（各窗口 CSS 与测试都认它）
    banner.set_class_name("banner err fatal fatal-banner hidden");
    banner.set_attribute("role", "alert").ok()?;
    if let Some(html) = banner.dyn_ref::<web_sys::HtmlElement>() {
        html.style().set_css_text(FALLBACK_CSS);
    }
    let icon = svg_icon(doc, "i-err-f", "ic lg f")?;
    let text = doc.create_element("span").ok()?;
    text.set_id("fatal-banner-text");
    text.set_class_name("txt");
    let button = doc.create_element("button").ok()?;
    button.set_attribute("type", "button").ok()?;
    button.set_id("fatal-banner-dismiss");
    button.set_class_name("btn ghost");
    // 图标为外层兄弟 svg，文案位于 .txt 内的 span。
    let close = svg_icon(doc, "i-close", "ic")?;
    let label = doc.create_element("span").ok()?;
    label.set_text_content(Some(dismiss_label));
    button.append_child(&close).ok()?;
    button.append_child(&label).ok()?;
    banner.append_child(&icon).ok()?;
    banner.append_child(&text).ok()?;
    banner.append_child(&button).ok()?;
    doc.body()?.prepend_with_node_1(&banner).ok()?;
    bind_dismiss(&button, &banner);
    Some(BannerNodes { banner, text })
}

/// 写横幅（同步，只碰 DOM）：重复调用覆盖为最新一条。`reload_label` 有值（panic）时加「重新载入」。
fn paint_banner(text: &str, dismiss_label: &str, reload_label: Option<&str>) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let Some(nodes) = ensure_banner(&doc, dismiss_label) else {
        return;
    };
    nodes.text.set_text_content(Some(text));
    if let Some(label) = reload_label {
        add_reload(&doc, &nodes.banner, label);
    }
    let _shown = nodes.banner.class_list().remove_1("hidden");
    // 由页面 CSS 控制 hidden；显示动态横幅时清除其内联 display 兜底。
    if let Some(html) = nodes.banner.dyn_ref::<web_sys::HtmlElement>() {
        let _cleared = html.style().set_property("display", "");
    }
}

/* ───────────────────────── 悬浮层分支 ───────────────────────── */

/// 悬浮层壳挂载前登记（`overlay::page` 开头调一次）：之后的致命错误走 `#overlay-fatal` 一行。
/// `click_through` = 全屏穿透层（独立面板窗为 false：不走穿透，panic 时不发空矩形）。
pub fn set_overlay_host(click_through: bool) {
    let mode = OverlayFatal {
        click_through,
        paint: overlay_line,
        release: release_click_through,
        conceal: conceal_overlay,
    };
    let _set = OVERLAY.try_with(|o| o.set(Some(mode)));
}

/// 悬浮层致命行按 overlay_fatal_text 取文案；运行期错误 8 秒后收起。panic 时
/// 按退避安排重载，并在 pre-wrap 的第二行显示重载等待或手动恢复说明。
fn overlay_line(dict: &I18n, kind: FatalKind, detail: &str) {
    let mut text = overlay_fatal_text(dict, kind, detail);
    if kind == FatalKind::Panic {
        text.push('\n');
        text.push_str(&overlay_recovery_text(dict, schedule_overlay_reload()));
    }
    paint_overlay_line(&text, overlay_auto_hide(kind));
}

/// panic hook 在 trap 前、绘制致命行前隐藏悬浮层内容，避免过期牌表和计数继续覆盖游戏画面。
/// body 下除 #overlay-fatal 外的子节点统一设置 display: none !important；内联
/// `!important` 压得过面板自己的 `display` 规则（`hidden` 属性压不住 `.panel { display: flex }`），整棵子树一起藏。
/// 同步、只写样式，不派发事件；样式变动触发的命中观察器回调重入 wasm 后先看 [`panicked`] 早退。还没造的
/// `#overlay-fatal` 随后追加在 body 末尾，不受影响。
fn conceal_overlay() {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let Ok(nodes) = doc.query_selector_all(OVERLAY_CONCEAL_SELECTOR) else {
        return;
    };
    for i in 0..nodes.length() {
        let Some(node) = nodes.item(i) else {
            continue;
        };
        if let Some(el) = node.dyn_ref::<web_sys::HtmlElement>() {
            let _hidden = el
                .style()
                .set_property_with_priority("display", "none", "important");
        } else if let Some(el) = node.dyn_ref::<web_sys::Element>() {
            // 顶层 SVG 等非 HTML 元素：整条内联样式换掉（页面已冻，不必保留原样式）
            let _hidden = el.set_attribute("style", "display:none !important");
        }
    }
}

/// 从 overlay_line 安排悬浮层 panic 自动重载，使用 OVERLAY_RELOAD_KEY，返回等待毫秒。
fn schedule_overlay_reload() -> Option<u32> {
    schedule_reload(
        OVERLAY_RELOAD_KEY,
        OVERLAY_RELOAD_NAME_PREFIX,
        plan_overlay_reload,
    )
    .map(|(delay, _)| delay)
}

/// 按指定窗口的 key / prefix 记账并安排一次重载；plan 返回
/// (等待毫秒, 新账)。返回等待毫秒与计时句柄，`None` = 不再自动重载。
/// - 记账：sessionStorage 的 `key`，经 `Reflect` 取、`getItem` / `setItem` 读写（异常都收成 `Err`，不 panic）。
///   sessionStorage 不可用 / 读写失败时退到 `window.name`（[`pick_ledger`]），按首次起算；两边都写不进去才放弃：
///   记不了账就可能 1 s 一次无限刷；
/// - 重载：`location.reload.bind(location)` 得到的原生绑定函数交给 `setTimeout`——trap 之后由浏览器自己执行，不回
///   wasm（不用 Rust 闭包）；CSP 无 `unsafe-eval`，不用 `eval` / `new Function` / 字符串 setTimeout。
fn schedule_reload(
    key: &str,
    prefix: &str,
    plan: impl FnOnce(&str, u64) -> Option<(u32, String)>,
) -> Option<(u32, crate::timers::Timer)> {
    let win = web_sys::window()?;
    let storage = Reflect::get(win.as_ref(), &JsValue::from_str("sessionStorage"))
        .ok()
        .filter(|s| s.is_object());
    let key = JsValue::from_str(key);
    let stored = storage.as_ref().and_then(|s| {
        crate::bridge::call_js_method(s, "getItem", &Array::of1(&key))
            .ok()
            .map(|v| v.as_string().unwrap_or_default())
    });
    let ledger = pick_ledger(stored, win.name().ok(), prefix);
    // 时刻取整数毫秒（`as` 是饱和截断，不经浮点格式化）
    let (delay, next) = plan(&ledger, js_sys::Date::now() as u64)?;
    let write = Array::of2(&key, &JsValue::from_str(&next));
    let saved = storage
        .as_ref()
        .is_some_and(|s| crate::bridge::call_js_method(s, "setItem", &write).is_ok());
    if !saved {
        let mut name = String::from(prefix);
        name.push_str(&next);
        win.set_name(&name).ok()?;
    }
    let location: JsValue = win.location().into();
    let reload = js_bound(&location, "reload", &[])?;
    let timer = crate::timers::timeout_js(&reload, f64::from(delay)).ok()?;
    Some((delay, timer))
}

/// 主窗 panic 在横幅创建后、关闭对话框前调用；先检查编辑状态，避免漏掉对话框内的输入。
/// 按退避排一次重载（账在 [`MAIN_RELOAD_KEY`]，与悬浮层分开），横幅文案后接一句倒计时（[`main_reload_text`]），
/// 「关闭」前加「取消自动重载」。取消钮挂三只纯 JS 绑定函数：撤计时（`clearTimeout`）、删倒计时句、删自己——trap
/// 之后照样能点（绑定函数被事件调用时多收的 event 参数这三个方法都不看）。「编辑中」（[`MAIN_EDITING_SELECTOR`]）至少等
/// [`MAIN_EDIT_GRACE_MS`]。退避用尽 / 记不了账就不排，横幅停在原样，只有手动「重新载入」。
fn auto_reload_main(doc: &web_sys::Document, dict: &I18n) {
    let editing = matches!(doc.query_selector(MAIN_EDITING_SELECTOR), Ok(Some(_)));
    let Some((delay, timer)) = schedule_reload(MAIN_RELOAD_KEY, MAIN_RELOAD_NAME_PREFIX, |l, t| {
        plan_main_reload(l, t, editing)
    }) else {
        return;
    };
    let (Some(win), Some(banner), Some(txt)) = (
        web_sys::window(),
        doc.get_element_by_id("fatal-banner"),
        doc.get_element_by_id("fatal-banner-text"),
    ) else {
        return;
    };
    let (Ok(note), Ok(cancel)) = (doc.create_element("span"), doc.create_element("button")) else {
        return;
    };
    let mut sentence = String::from(" ");
    sentence.push_str(&main_reload_text(dict, delay, editing));
    note.set_text_content(Some(&sentence));
    if txt.append_child(&note).is_err() {
        return;
    }
    let _typed = cancel.set_attribute("type", "button");
    cancel.set_id("fatal-banner-cancel-reload");
    cancel.set_class_name("btn ghost");
    cancel.set_text_content(Some(
        &dict.text_or("fatal.cancelReload", "Cancel auto-reload · 取消自动重载"),
    ));
    // 撤不了计时就不给取消钮（点了也拦不住重载）
    let Some(stop) = js_bound(
        win.as_ref(),
        "clearTimeout",
        &[JsValue::from_f64(timer.id())],
    ) else {
        return;
    };
    let handlers = [
        Some(stop),
        js_bound(note.as_ref(), "remove", &[]),
        js_bound(cancel.as_ref(), "remove", &[]),
    ];
    for handler in handlers.iter().flatten() {
        let _bound = cancel.add_event_listener_with_callback("click", handler);
    }
    let dismiss = doc.get_element_by_id("fatal-banner-dismiss");
    if banner.insert_before(&cancel, dismiss.as_deref()).is_err() {
        let _appended = banner.append_child(&cancel);
    }
}

fn overlay_mode() -> Option<OverlayFatal> {
    OVERLAY.try_with(Cell::get).ok().flatten()
}

/// 同步写悬浮层致命行：#overlay-fatal 不存在时创建并追加到 body
/// 末尾（`role="alert"`），写文案、摘 `hidden`；上一条的收起计时作废；`auto_hide` 时 8 s 后加回 `hidden`——回调是
/// `classList.add.bind(classList, "hidden")` 纯 JS 绑定函数（不回 wasm，panic 路径也安全）。
fn paint_overlay_line(text: &str, auto_hide: bool) {
    let Some(win) = web_sys::window() else {
        return;
    };
    let Some(doc) = win.document() else {
        return;
    };
    let el = match doc.get_element_by_id(OVERLAY_FATAL_ID) {
        Some(el) => el,
        None => {
            let (Ok(el), Some(body)) = (doc.create_element("div"), doc.body()) else {
                return;
            };
            el.set_id(OVERLAY_FATAL_ID);
            let _role = el.set_attribute("role", "alert");
            if body.append_child(&el).is_err() {
                return;
            }
            el
        }
    };
    el.set_text_content(Some(text));
    let _shown = el.class_list().remove_1("hidden");
    let now = js_sys::Date::now();
    if let Some((handle, due)) = OVERLAY_HIDE_TIMER.try_with(Cell::take).ok().flatten() {
        if hide_timer_live(due, now) {
            handle.clear();
        }
    }
    if !auto_hide {
        return;
    }
    let list: JsValue = el.class_list().into();
    let Some(hide) = js_bound(&list, "add", &[JsValue::from_str("hidden")]) else {
        return;
    };
    if let Ok(handle) = crate::timers::timeout_js(&hide, f64::from(OVERLAY_HIDE_MS)) {
        let due = now + f64::from(OVERLAY_HIDE_MS);
        let _armed = OVERLAY_HIDE_TIMER.try_with(|t| t.set(Some((handle, due))));
    }
}

/// panic 时放开全屏穿透层的命中矩形：`overlay-set-ignore { payload: { ignore: true, rects: [] } }`（宿主对空矩形恒
/// 穿透；同 `overlay/host.rs` `report_ignore` 的通道与载荷形状）。同步发出、不等回包、不回 wasm。
fn release_click_through() {
    let payload = Object::new();
    let _ignore = Reflect::set(&payload, &JsValue::from_str("ignore"), &JsValue::TRUE);
    let _rects = Reflect::set(&payload, &JsValue::from_str("rects"), &Array::new());
    let args = Object::new();
    let _payload = Reflect::set(&args, &JsValue::from_str("payload"), &payload);
    let _sent = crate::bridge::invoke_detached("overlay-set-ignore", &args);
}

/// panic 横幅挂出后让它看得见、点得到。只在 panic 时做：trap 之后整窗冻住，只剩横幅上的纯 JS 按钮能点；
/// 普通错误只更新原位置的横幅，不执行这里的滚动或关框操作。
/// - 主窗横幅在 `#content` 滚动区顶端：用户下滚过就看不到「界面已停止响应 / 重新载入」——同步滚回顶部（只写
///   `scrollTop`，`scroll` 事件异步派发，不重入 wasm）；
/// - 模态框（`showModal()`）开着时框外是 inert 的，横幅上的按钮点不到——把打开着的 `<dialog>` 关掉。`close()` 会同步
///   派发焦点事件（委托的 focusout 在 wasm 里），hook 里不能重入，所以交给 `setTimeout` + 纯 JS 绑定函数
///   （`dialog.close.bind(dialog)`），trap 之后由 JS 自己执行，与按 Esc 走原生 `cancel` 相同；关框还焦点之后再滚回顶部一次
///   （同样是绑定函数 `content.scrollTo.bind(content, 0, 0)`）。
fn bring_banner_into_reach(doc: &web_sys::Document) {
    let content = doc.get_element_by_id("content");
    if let Some(content) = &content {
        content.set_scroll_top(0);
    }
    let Some(win) = web_sys::window() else {
        return;
    };
    let selector = Array::new();
    selector.push(&JsValue::from_str("dialog[open]"));
    let Ok(open) = crate::bridge::call_js_method(doc.as_ref(), "querySelectorAll", &selector)
    else {
        return;
    };
    let mut closing = false;
    for dialog in Array::from(&open).iter() {
        if let Some(close) = js_bound(&dialog, "close", &[]) {
            closing |= win.set_timeout_with_callback(&close).is_ok();
        }
    }
    let zero = JsValue::from_f64(0.0);
    let rescroll = content
        .filter(|_| closing)
        .and_then(|c| js_bound(c.as_ref(), "scrollTo", &[zero.clone(), zero]));
    if let Some(rescroll) = rescroll {
        let _timer = win.set_timeout_with_callback(&rescroll);
    }
}

/// 经 `renderer-log` 落宿主日志（同步发出、不等回包；无宿主时什么都不做）。
fn report(message: &str) {
    let payload = Object::new();
    let _level = Reflect::set(
        &payload,
        &JsValue::from_str("level"),
        &JsValue::from_str("error"),
    );
    let _message = Reflect::set(
        &payload,
        &JsValue::from_str("message"),
        &JsValue::from_str(message),
    );
    let args = Object::new();
    let _payload = Reflect::set(&args, &JsValue::from_str("payload"), &payload);
    let _sent = crate::bridge::invoke_detached("renderer_log", &args);
}

/// 致命错误的统一出口：控制台、宿主日志、顶部横幅。
/// detail 是展示原文，折叠空白并按字符截断；log 是可包含栈信息的日志正文。
fn raise(kind: FatalKind, detail: &str, log: &str) {
    if kind != FatalKind::Panic {
        if panicked() {
            return;
        }
        leptos::logging::error!("[hm-ui] fatal {}: {detail}", kind.label());
    }
    report(&log_text(kind, log));
    let dict = dict_snapshot();
    if let Some(mode) = overlay_mode() {
        // 悬浮层使用左上穿透提示，不创建按钮；运行期错误 8 秒后收起。
        (mode.paint)(&dict, kind, &error_text(detail, DETAIL_MAX_CHARS));
        return;
    }
    let mut text = banner_text(&dict, kind, &error_text(detail, DETAIL_MAX_CHARS));
    // panic = "abort"：hook 返回即 trap，界面从此冻住——说清楚，并给一颗 trap 后仍能点的「重新载入」
    let reload = (kind == FatalKind::Panic).then(|| {
        let (stalled, reload) = panic_texts(&dict);
        text.push(' ');
        text.push_str(&stalled);
        reload
    });
    paint_banner(
        &text,
        &dict.text_or("fatal.dismiss", "Dismiss"),
        reload.as_deref(),
    );
    if kind == FatalKind::Panic {
        if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
            // 先检查是否编辑中，再安排退避重载和取消按钮，最后才关闭对话框。
            auto_reload_main(&doc, &dict);
            bring_banner_into_reach(&doc);
        }
    }
}

/// 悬浮层专用致命出口：不引用主窗通栏横幅与主窗自动重载子树，供链接期彻底剥离主窗死代码。
fn raise_overlay(kind: FatalKind, detail: &str, log: &str) {
    if kind != FatalKind::Panic {
        if panicked() {
            return;
        }
        leptos::logging::error!("[hm-ui] fatal {}: {detail}", kind.label());
    }
    report(&log_text(kind, log));
    let dict = dict_snapshot();
    if let Some(mode) = overlay_mode() {
        (mode.paint)(&dict, kind, &error_text(detail, DETAIL_MAX_CHARS));
    }
}

/// 页面主动报致命错误（壳的入口初始化失败等）。
pub fn show_fatal(kind: FatalKind, detail: &str) {
    raise(kind, detail, detail);
}

/// 悬浮层主动报致命错误（入口初始化失败等）。
pub fn show_overlay_fatal(kind: FatalKind, detail: &str) {
    raise_overlay(kind, detail, detail);
}

/* ───────────────────────── 事件与 panic hook ───────────────────────── */

/// 异常或拒绝值转文本：null / undefined 为空，其余交给 bridge::js_error_text。
fn js_detail(value: &JsValue) -> String {
    if value.is_null() || value.is_undefined() {
        return String::new();
    }
    crate::bridge::js_error_text(value)
}

/// 日志正文保留错误文本；对象有字符串 stack 时另起一行追加。
fn js_log(value: &JsValue, detail: &str) -> String {
    let stack = if value.is_object() {
        Reflect::get(value, &JsValue::from_str("stack"))
            .ok()
            .and_then(|s| s.as_string())
    } else {
        None
    };
    match stack {
        Some(stack) => format!("{detail}\n{stack}"),
        None => detail.to_owned(),
    }
}

/// 浏览器规范定义的良性 `ResizeObserver` 同帧未投递完通知警告，不代表应用崩溃，不弹红条也不记 ERROR。
fn is_benign_resize_observer_error(detail: &str) -> bool {
    detail.contains("ResizeObserver loop completed with undelivered notifications")
        || detail.contains("ResizeObserver loop limit exceeded")
}

#[inline(never)]
fn error_event_payload(ev: &web_sys::Event) -> Option<(JsValue, String)> {
    let ev_js: &JsValue = ev.as_ref();
    let error = Reflect::get(ev_js, &JsValue::from_str("error"))
        .ok()
        .filter(|e| !e.is_null() && !e.is_undefined());
    let value = error.unwrap_or_else(|| {
        Reflect::get(ev_js, &JsValue::from_str("message")).unwrap_or(JsValue::UNDEFINED)
    });
    let detail = js_detail(&value);
    (!is_benign_resize_observer_error(&detail)).then_some((value, detail))
}

/// 窗口 error 优先读取非 null/undefined 的 error，缺少时回退 message。
fn on_error(ev: web_sys::Event) {
    if let Some((value, detail)) = error_event_payload(&ev) {
        raise(FatalKind::Unhandled, &detail, &js_log(&value, &detail));
    }
}

/// 窗口 unhandledrejection 使用事件的 reason。
fn on_rejection(ev: web_sys::Event) {
    let ev_js: &JsValue = ev.as_ref();
    let reason = Reflect::get(ev_js, &JsValue::from_str("reason")).unwrap_or(JsValue::UNDEFINED);
    let detail = js_detail(&reason);
    raise(FatalKind::Unhandled, &detail, &js_log(&reason, &detail));
}

/// panic hook 的第二层（第一层 `console_error_panic_hook` 已把完整栈打到控制台）。
fn on_panic(info: &std::panic::PanicHookInfo<'_>) {
    if PANICKED.try_with(|p| p.replace(true)).unwrap_or(true) {
        // 同一实例第二次 panic（或 TLS 不可用）：不再碰 DOM
        return;
    }
    if let Some(mode) = overlay_mode() {
        // 全屏穿透层先发送空命中矩形，避免 trap 后最后一份面板矩形继续吞掉游戏点击。
        if mode.click_through {
            (mode.release)();
        }
        // 两类悬浮层窗口都先隐藏旧内容，随后画致命行时安排自动重载。
        (mode.conceal)();
    }
    let detail = panic_message(info.payload());
    raise(FatalKind::Panic, &detail, &info.to_string());
}

fn add_window_listener(win: &web_sys::Window, event: &str, handler: fn(web_sys::Event)) {
    let cb = Closure::<dyn FnMut(JsValue)>::new(move |ev: JsValue| {
        handler(ev.unchecked_into::<web_sys::Event>());
    });
    let target: &web_sys::EventTarget = win.as_ref();
    match target.add_event_listener_with_callback(event, cb.as_ref().unchecked_ref()) {
        // 兜底伴随页面整个生命周期，回调交给 JS GC
        Ok(()) => cb.forget(),
        Err(err) => leptos::logging::warn!("[hm-ui] 绑定 window.{event} 失败：{err:?}"),
    }
}

/// 全局兜底：入口在 `console_error_panic_hook::set_once()` 之后、挂载之前调一次（幂等）。
pub fn install() {
    if INSTALLED.replace(true) {
        return;
    }
    let console_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        console_hook(info);
        on_panic(info);
    }));
    let Some(win) = web_sys::window() else {
        return;
    };
    add_window_listener(&win, "unhandledrejection", on_rejection);
    add_window_listener(&win, "error", on_error);
}

#[cfg(not(any(test, feature = "replay")))]
fn on_error_overlay(ev: web_sys::Event) {
    if let Some((value, detail)) = error_event_payload(&ev) {
        raise_overlay(FatalKind::Unhandled, &detail, &js_log(&value, &detail));
    }
}

#[cfg(not(any(test, feature = "replay")))]
fn on_rejection_overlay(ev: web_sys::Event) {
    let ev_js: &JsValue = ev.as_ref();
    let reason = Reflect::get(ev_js, &JsValue::from_str("reason")).unwrap_or(JsValue::UNDEFINED);
    let detail = js_detail(&reason);
    raise_overlay(FatalKind::Unhandled, &detail, &js_log(&reason, &detail));
}

#[cfg(not(any(test, feature = "replay")))]
fn on_panic_overlay(info: &std::panic::PanicHookInfo<'_>) {
    if PANICKED.try_with(|p| p.replace(true)).unwrap_or(true) {
        return;
    }
    if let Some(mode) = overlay_mode() {
        if mode.click_through {
            (mode.release)();
        }
        (mode.conceal)();
    }
    let detail = panic_message(info.payload());
    raise_overlay(FatalKind::Panic, &detail, &info.to_string());
}

/// 悬浮层出货包专用兜底入口：预置悬浮层模式并走 [`raise_overlay`]，不拉入主窗横幅代码。
#[cfg(not(any(test, feature = "replay")))]
pub fn install_overlay() {
    if INSTALLED.replace(true) {
        return;
    }
    set_overlay_host(true);
    let console_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        console_hook(info);
        on_panic_overlay(info);
    }));
    let Some(win) = web_sys::window() else {
        return;
    };
    add_window_listener(&win, "unhandledrejection", on_rejection_overlay);
    add_window_listener(&win, "error", on_error_overlay);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::locale;

    fn dict(pairs: &[(&str, &str)]) -> I18n {
        crate::test_support::i18n_with("zh-CN", pairs)
    }

    /// 「编辑中」选择器点名的页面节点（四个 id 与卡组库行内编辑表单的类名）与页面渲染用的是同一份常量：页面改名时这里先红，
    /// panic 后的编辑宽限不会悄悄失效。
    #[test]
    fn editing_selector_names_the_page_nodes() {
        let ids = [
            crate::pages::deck::IMPORT_INPUT_ID,
            crate::pages::deck::OPP_IMPORT_INPUT_ID,
            crate::pages::decklib::FORM_ID,
            crate::pages::builder::LIST_ID,
        ]
        .map(|id| format!("#{id}"));
        let classes = [crate::pages::decklib::EDIT_FORM_CLASS].map(|c| format!(".{c}"));
        for sel in ids.iter().chain(&classes) {
            let named = MAIN_EDITING_SELECTOR
                .match_indices(sel.as_str())
                .any(|(at, hit)| {
                    !MAIN_EDITING_SELECTOR[at + hit.len()..]
                        .starts_with(|c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                });
            assert!(named, "{sel}");
        }
    }

    /// wasm 起不来时 `boot.js` 自己造启动失败横幅：兜底内联样式与这里动态造的横幅逐字相同。
    #[test]
    fn fallback_css_matches_boot_js() {
        const BOOT_JS: &str = include_str!("../boot.js");
        let head = "const FALLBACK_CSS =";
        let start = BOOT_JS.find(head).expect("boot.js 声明了 FALLBACK_CSS") + head.len();
        let mut rest = &BOOT_JS[start..];
        let mut css = String::new();
        loop {
            let body = rest.trim_start().strip_prefix('\'').expect("单引号串");
            let end = body.find('\'').expect("串收尾");
            css.push_str(&body[..end]);
            rest = body[end + 1..].trim_start();
            match rest.strip_prefix('+') {
                Some(next) => rest = next,
                None => break,
            }
        }
        assert!(rest.starts_with(';'), "声明以分号收尾");
        assert_eq!(css, FALLBACK_CSS);
    }

    /// 字典未就绪时使用固定英文回退文案。
    #[test]
    fn banner_text_falls_back_to_ts_english() {
        let empty = I18n::default();
        assert_eq!(
            banner_text(&empty, FatalKind::Init, "boom"),
            "HearthMate failed to initialize: boom"
        );
        assert_eq!(
            banner_text(&empty, FatalKind::Unhandled, "boom"),
            "Unexpected error: boom"
        );
        assert_eq!(
            banner_text(&empty, FatalKind::Panic, "index out of bounds"),
            "Unexpected error: index out of bounds",
            "panic 走 unhandled 文案"
        );
    }

    #[test]
    fn banner_text_uses_locale_when_ready() {
        let zh = dict(&[
            ("fatal.init", "HearthMate 初始化失败：{err}。"),
            ("fatal.unhandled", "发生未处理的错误：{err}"),
        ]);
        assert_eq!(
            banner_text(&zh, FatalKind::Init, "x"),
            "HearthMate 初始化失败：x。"
        );
        assert_eq!(
            banner_text(&zh, FatalKind::Panic, "y"),
            "发生未处理的错误：y"
        );
    }

    /// panic 横幅的追加句与「重新载入」——字典有键用译文，没有（含首帧前的启动字典）用内置双语。
    #[test]
    fn panic_texts_use_locale_or_bilingual_fallback() {
        let (stalled, reload) = panic_texts(&I18n::default());
        assert!(stalled.contains("stopped responding") && stalled.contains("界面已停止响应"));
        assert!(reload.contains("Reload") && reload.contains("重新载入"));
        let zh = dict(&[
            ("fatal.stalled", "界面已停止响应，请重新载入。"),
            ("fatal.reload", "重新载入"),
        ]);
        assert_eq!(
            panic_texts(&zh),
            (
                "界面已停止响应，请重新载入。".to_owned(),
                "重新载入".to_owned()
            )
        );
    }

    /// 错误文本折叠空白、去首尾，空串兜底，超长截断并加省略号。
    #[test]
    fn error_text_matches_ts_error_text() {
        assert_eq!(error_text("  a \n\t b  ", 200), "a b");
        assert_eq!(error_text("   ", 200), "Unknown error");
        assert_eq!(error_text("", 200), "Unknown error");
        assert_eq!(error_text("abcdef", 6), "abcdef");
        assert_eq!(error_text("abcdefg", 6), "abcde…");
        assert_eq!(
            error_text("中文错误原文很长", 4),
            "中文错…",
            "按字符截，不切坏 UTF-8"
        );
    }

    #[test]
    fn log_text_prefixes_kind_and_caps_length() {
        assert_eq!(log_text(FatalKind::Init, "x"), "[hm-ui] init: x");
        assert_eq!(log_text(FatalKind::Unhandled, "x"), "[hm-ui] unhandled: x");
        assert_eq!(log_text(FatalKind::Panic, "x"), "[hm-ui] panic: x");
        let long = "长".repeat(RENDERER_LOG_MAX_CHARS * 2);
        assert_eq!(
            log_text(FatalKind::Panic, &long).chars().count(),
            RENDERER_LOG_MAX_CHARS
        );
    }

    /// 本文件里某个函数的源码（`fn name(` 到下一个顶格 `}`），源码锁用（只给下面四条 A10 白名单用例用；守卫按调用它的
    /// 用例归属，白名单不单列本助手）。
    fn fn_body(name: &str) -> &'static str {
        const SRC: &str = include_str!("fatal.rs");
        let head = format!("fn {name}(");
        let start = SRC.find(&head).unwrap_or_else(|| panic!("找不到 {head}"));
        let len = SRC[start..].find("\n}\n").unwrap_or(SRC.len() - start);
        &SRC[start..start + len]
    }

    /// 悬浮层错误文案为 head: msg，初始化与运行期使用不同标题；
    /// 英文回退与 `locales/en-US.json` 同文；panic 用运行期那档、不追加「请重新载入」。
    #[test]
    fn overlay_fatal_text_matches_ts() {
        let empty = I18n::default();
        assert_eq!(
            overlay_fatal_text(&empty, FatalKind::Init, "boom"),
            "HearthMate overlay failed to start: boom"
        );
        assert_eq!(
            overlay_fatal_text(&empty, FatalKind::Unhandled, "boom"),
            "HearthMate overlay error: boom"
        );
        assert_eq!(
            overlay_fatal_text(&empty, FatalKind::Panic, "index out of bounds"),
            "HearthMate overlay error: index out of bounds"
        );
        let zh = dict(&[
            ("overlay.fatalBoot", "HearthMate 悬浮层启动失败"),
            ("overlay.fatalUnhandled", "HearthMate 悬浮层出错"),
        ]);
        assert_eq!(
            overlay_fatal_text(&zh, FatalKind::Init, "x"),
            "HearthMate 悬浮层启动失败: x"
        );
        assert_eq!(
            overlay_fatal_text(&zh, FatalKind::Panic, "y"),
            "HearthMate 悬浮层出错: y"
        );
        let en = locale("en-US");
        assert_eq!(
            en.get("overlay.fatalBoot").map(String::as_str),
            Some("HearthMate overlay failed to start")
        );
        assert_eq!(
            en.get("overlay.fatalUnhandled").map(String::as_str),
            Some("HearthMate overlay error")
        );
    }

    /// 初始化失败与 panic 保持显示，只有运行期错误自动收起；已到点句柄不再清除。
    #[test]
    fn overlay_line_auto_hides_only_runtime_errors() {
        assert!(overlay_auto_hide(FatalKind::Unhandled));
        assert!(!overlay_auto_hide(FatalKind::Init));
        assert!(!overlay_auto_hide(FatalKind::Panic));
        assert_eq!(OVERLAY_HIDE_MS, 8000);
        assert!(hide_timer_live(10_000.0, 9_999.0));
        assert!(!hide_timer_live(10_000.0, 10_000.0));
        assert!(!hide_timer_live(10_000.0, 12_000.0));
    }

    /// A10 白名单：K（wasm 中止后安全）——悬浮层致命行的收起回调须是交给 `timeout_js` 的纯 JS 绑定函数（计时可能在 trap
    /// 之后到点，不能回 wasm），原生测不到。
    /// DOM 骨架（悬浮层不用通栏横幅、致命行挂 body 下、不创建按钮、8 秒后收起）
    /// 由 hm-browser cascade-smoke `A10-W-02` 在真页面里断言，这里只留收起回调不经 wasm 的那一半。
    #[test]
    fn overlay_mode_paints_ts_overlay_line() {
        let paint = fn_body("paint_overlay_line");
        for needle in [
            "js_bound(&list, \"add\"",
            "crate::timers::timeout_js(&hide",
            "handle.clear()",
        ] {
            assert!(paint.contains(needle), "{needle}");
        }
    }

    /// A10 白名单：K（wasm 中止后安全）——panic hook 里先置位、再同步发空矩形放开穿透、再画提示，trap 之后命中上报早退、
    /// 不回 wasm；通道 / 载荷与 `report_ignore` 同形。panic = abort 的 hook 原生测不到。
    /// 检查先发送 overlay-set-ignore 空矩形再绘制提示，通道及载荷形状与
    /// `overlay/host.rs` 的 `report_ignore`（`{ payload: { ignore, rects } }`）。
    #[test]
    fn panic_releases_click_through_before_painting() {
        let hook = fn_body("on_panic");
        let release = hook.find("(mode.release)()");
        let paint = hook.find("raise(FatalKind::Panic");
        assert!(
            matches!((release, paint), (Some(r), Some(p)) if r < p),
            "先放开命中矩形再画提示"
        );
        assert!(hook.contains("if mode.click_through {"), "独立面板窗不发");
        // 先置位再放开（之后的命中上报一律早退），空矩形本身直发、不经 `panicked()` 门
        let set = hook.find("p.replace(true)");
        assert!(
            matches!((set, release), (Some(s), Some(r)) if s < r),
            "先置位再放开"
        );
        assert!(fn_body("set_overlay_host").contains("release: release_click_through"));
        let body = fn_body("release_click_through");
        for needle in [
            "invoke_detached(\"overlay-set-ignore\"",
            "\"ignore\"",
            "JsValue::TRUE",
            "\"rects\"",
            "Array::new()",
            "\"payload\"",
        ] {
            assert!(body.contains(needle), "{needle}");
        }
        assert!(!body.contains("panicked()"), "空矩形不经早退门");
        let host = include_str!("overlay/host.rs");
        assert!(host.contains("bridge::call(\"overlay-set-ignore\""));
        assert!(host.contains("\"payload\": req"));
        let page = include_str!("overlay/mod.rs");
        assert!(
            page.contains("crate::fatal::set_overlay_host(solo.is_none())"),
            "悬浮层壳登记悬浮层模式（全屏层才穿透）"
        );
    }

    /// A10 白名单：K（wasm 中止后安全）——panic hook 里不同步 `close()`（同步派发焦点事件会重入 wasm），关框 / 再滚回交给
    /// `setTimeout` + 纯 JS 绑定函数；悬浮层分支先 return。
    /// panic 横幅挂出之后（只在 panic 时）`#content` 滚回顶部、打开着的 `<dialog>` 经 `setTimeout` + 纯 JS 绑定
    /// 函数关掉；hook 内不同步 close，避免焦点事件重入 wasm。原生测试只检查这条接线，
    /// 对应的行为目标是下滚或存在模态框时，panic 后仍能操作恢复按钮。
    #[test]
    fn panic_banner_is_brought_into_view_and_out_of_inert() {
        let raise = fn_body("raise");
        let paint = raise.find("paint_banner(").expect("raise 挂横幅");
        let reach = raise
            .find("bring_banner_into_reach(&doc)")
            .expect("panic 横幅挂出后没有滚回 / 关框");
        assert!(paint < reach, "先挂横幅，再滚回 / 关框");
        let gate = raise[..reach]
            .rfind("if kind == FatalKind::Panic {")
            .expect("只在 panic 时做（普通错误界面照常可用，同 TS 不动）");
        assert!(paint < gate);
        // 悬浮层分支在此之前返回，不滚动主窗内容或关闭主窗对话框。
        let overlay = raise.find("(mode.paint)(").expect("悬浮层分支");
        assert!(
            overlay < paint && raise[overlay..paint].contains("return;"),
            "悬浮层分支须在主窗横幅（及滚回 / 关框）之前 return"
        );

        let reach_fn = fn_body("bring_banner_into_reach");
        assert!(
            reach_fn.contains(r#"get_element_by_id("content")"#)
                && reach_fn.contains("set_scroll_top(0)"),
            "#content 滚回顶部"
        );
        assert!(reach_fn.contains(r#""dialog[open]""#), "关掉所有打开着的框");
        assert!(
            reach_fn.contains(r#"js_bound(&dialog, "close", &[])"#)
                && reach_fn.contains("set_timeout_with_callback(&close)"),
            "关框交给 setTimeout + 纯 JS 绑定函数"
        );
        assert!(
            !reach_fn.contains(".close()"),
            "hook 里不同步 close()（同步派发焦点事件会重入 wasm）"
        );
        assert!(
            reach_fn.contains(r#""scrollTo""#),
            "关框还焦点后再滚回顶部一次"
        );
    }

    /// 退避为 1、5、30 秒，5 分钟内第4次停止且账不变；滑出统计窗的记录不再计数。
    #[test]
    fn overlay_reload_backs_off_then_gives_up() {
        assert_eq!(OVERLAY_RELOAD_BACKOFF_MS, [1_000, 5_000, 30_000]);
        assert_eq!(OVERLAY_RELOAD_WINDOW_MS, 300_000);
        // 一串连续 panic：每次重载后没多久又 panic
        let t0 = 1_700_000_000_000_u64;
        let mut ledger = String::new();
        let mut delays = Vec::new();
        for dt in [0, 2_000, 10_000, 45_000] {
            let plan = plan_overlay_reload(&ledger, t0 + dt);
            delays.push(plan.as_ref().map(|(delay, _)| *delay));
            if let Some((_, next)) = plan {
                ledger = next;
            }
        }
        assert_eq!(delays, [Some(1_000), Some(5_000), Some(30_000), None]);
        assert_eq!(ledger, "1700000000000,1700000002000,1700000010000");
        // 最早那次滑出 5 分钟统计窗：还剩两次，按第 3 档再重载一次
        assert_eq!(
            plan_overlay_reload(&ledger, t0 + 300_001),
            Some((
                30_000,
                "1700000002000,1700000010000,1700000300001".to_owned()
            ))
        );
        // 全部滑出：从第 1 档重来
        assert_eq!(
            plan_overlay_reload(&ledger, t0 + 400_000),
            Some((1_000, "1700000400000".to_owned()))
        );
    }

    /// 记账容错：坏数丢弃，边界 5 分钟不计；时钟回拨后统计窗内的未来时刻仍计入，
    /// 内的照算（宁可少重载），很远的丢掉；同一时刻只算一次。
    #[test]
    fn recent_reloads_tolerates_garbage_and_clock_skew() {
        let now = 1_000_000_u64;
        assert_eq!(recent_reloads("", now), Vec::<u64>::new());
        assert_eq!(recent_reloads("x, NaN,inf,,999000", now), vec![999_000]);
        assert_eq!(
            recent_reloads("999000.5,-999000,+999000,1e6,99999999999999999999999", now),
            Vec::<u64>::new()
        );
        assert_eq!(
            recent_reloads(" 999000 ,999000,999001", now),
            vec![999_000, 999_001]
        );
        assert_eq!(recent_reloads("700000,700001", now), vec![700_001]);
        assert_eq!(recent_reloads("1060000,9000000", now), vec![1_060_000]);
        assert_eq!(ledger_ms("18446744073709551615"), Some(u64::MAX));
        assert_eq!(ledger_ms("18446744073709551616"), None);
        assert_eq!(
            plan_overlay_reload("garbage", now),
            Some((1_000, "1000000".to_owned()))
        );
    }

    /// sessionStorage 不可用时，空账按首次处理；可写 window.name 时将账持久到窗口重载，
    /// 账改记在 `window.name`，之后照样 1 / 5 / 30 s 退避、第 4 次放弃。别人的 name（不带前缀）当空账。
    #[test]
    fn overlay_reload_without_session_storage_starts_at_first_tier() {
        let t0 = 1_700_000_000_000_u64;
        assert_eq!(OVERLAY_RELOAD_NAME_PREFIX, format!("{OVERLAY_RELOAD_KEY}="));
        // 两边都读不到：空账，按首次
        assert_eq!(pick_ledger(None, None, OVERLAY_RELOAD_NAME_PREFIX), "");
        assert_eq!(
            plan_overlay_reload(&pick_ledger(None, None, OVERLAY_RELOAD_NAME_PREFIX), t0),
            Some((1_000, "1700000000000".to_owned()))
        );
        assert_eq!(
            pick_ledger(
                None,
                Some("devtools".to_owned()),
                OVERLAY_RELOAD_NAME_PREFIX
            ),
            ""
        );
        // sessionStorage 读不到也写不进：账在 window.name 里累计
        let mut name: Option<String> = None;
        let mut delays = Vec::new();
        for dt in [0, 2_000, 10_000, 45_000] {
            let plan = plan_overlay_reload(
                &pick_ledger(None, name.clone(), OVERLAY_RELOAD_NAME_PREFIX),
                t0 + dt,
            );
            delays.push(plan.as_ref().map(|(delay, _)| *delay));
            if let Some((_, next)) = plan {
                name = Some(format!("{OVERLAY_RELOAD_NAME_PREFIX}{next}"));
            }
        }
        assert_eq!(delays, [Some(1_000), Some(5_000), Some(30_000), None]);
        // sessionStorage 读得到但写不进（账一直是空串）：window.name 里的照样算上
        let mut name: Option<String> = None;
        let mut delays = Vec::new();
        for dt in [0, 2_000, 10_000, 45_000] {
            let plan = plan_overlay_reload(
                &pick_ledger(
                    Some(String::new()),
                    name.clone(),
                    OVERLAY_RELOAD_NAME_PREFIX,
                ),
                t0 + dt,
            );
            delays.push(plan.as_ref().map(|(delay, _)| *delay));
            if let Some((_, next)) = plan {
                name = Some(format!("{OVERLAY_RELOAD_NAME_PREFIX}{next}"));
            }
        }
        assert_eq!(delays, [Some(1_000), Some(5_000), Some(30_000), None]);
        // 两份账合读：同一次重载两边都有只算一次
        let both = pick_ledger(
            Some("1700000000000".to_owned()),
            Some(format!(
                "{OVERLAY_RELOAD_NAME_PREFIX}1700000000000,1700000002000"
            )),
            OVERLAY_RELOAD_NAME_PREFIX,
        );
        assert_eq!(
            plan_overlay_reload(&both, t0 + 10_000),
            Some((
                30_000,
                "1700000000000,1700000002000,1700000010000".to_owned()
            ))
        );
        // 未满档时第二行是「n 秒后自动重新载入」，不是「反复出错」
        let first = overlay_recovery_text(&I18n::default(), Some(1_000));
        assert!(first.contains("1 秒后") && !first.contains("反复"));
    }

    /// 恢复提示优先使用字典并填入 sec；缺译用内置双语，两份字典的键与占位一致。放弃时只提示
    /// 重启应用（托盘「悬浮层」开关不重建窗口，救不回冻住的页面），退出项的叫法同托盘菜单。
    /// 无托盘时也提供关闭主窗或任务管理器的退出路径。
    #[test]
    fn overlay_recovery_text_uses_locale_or_bilingual_fallback() {
        let empty = I18n::default();
        let reloading = overlay_recovery_text(&empty, Some(5_000));
        assert!(reloading.contains("in 5 s") && reloading.contains("5 秒后"));
        assert!(overlay_recovery_text(&empty, Some(1_000)).contains("1 秒后"));
        let stopped = overlay_recovery_text(&empty, None);
        assert!(stopped.contains("Restart HearthMate") && stopped.contains("choose Quit"));
        assert!(stopped.contains("已停止自动恢复") && stopped.contains("选「退出」"));
        assert!(stopped.contains("no tray icon") && stopped.contains("Task Manager"));
        assert!(stopped.contains("没有托盘图标") && stopped.contains("任务管理器"));
        let zh = dict(&[
            ("overlay.fatalReloading", "{sec} 秒后重新载入"),
            ("overlay.fatalStopped", "已停止自动恢复"),
        ]);
        assert_eq!(overlay_recovery_text(&zh, Some(30_000)), "30 秒后重新载入");
        assert_eq!(overlay_recovery_text(&zh, None), "已停止自动恢复");
        let locales = [
            (
                "zh-CN",
                ["「退出」", "没有托盘图标", "关闭主窗", "任务管理器"],
            ),
            (
                "en-US",
                [
                    "Quit",
                    "no tray icon",
                    "close the main window",
                    "Task Manager",
                ],
            ),
        ];
        for (lang, needles) in locales {
            let map = locale(lang);
            let text = |key: &str| map.get(key).cloned().unwrap_or_default();
            let reloading = text("overlay.fatalReloading");
            assert!(reloading.contains("{sec}"), "{reloading:?}");
            let stopped = text("overlay.fatalStopped");
            assert!(
                stopped.contains("HearthMate") && needles.iter().all(|n| stopped.contains(n)),
                "{stopped:?}"
            );
        }
    }

    /// A10 白名单：K（CSP / wasm 中止后安全）——悬浮层 panic 的自动重载是 `location.reload` 原生绑定函数交给 `setTimeout`，
    /// 不经 Rust 闭包；生产代码无 `eval` / `Function::new` / 字符串计时（CSP 无 unsafe-eval）。
    /// 源码锁验证置位、释放命中、隐藏内容、绘制提示的顺序；重载只在 panic 时安排，
    /// `location.reload` 的原生绑定函数交给 `setTimeout`（不经 Rust 闭包；不用 eval / new Function / 字符串计时），
    /// 记账与主窗共用 schedule_reload，主窗手动重新载入按钮仍为原生绑定函数。
    #[test]
    fn overlay_panic_conceals_then_reloads_without_wasm() {
        let hook = fn_body("on_panic");
        let order = [
            hook.find("p.replace(true)"),
            hook.find("(mode.release)()"),
            hook.find("(mode.conceal)()"),
            hook.find("raise(FatalKind::Panic"),
        ];
        assert!(
            matches!(order, [Some(s), Some(r), Some(c), Some(p)] if s < r && r < c && c < p),
            "置位 → 放开命中矩形 → 藏内容 → 画提示：{order:?}"
        );
        assert!(fn_body("set_overlay_host").contains("conceal: conceal_overlay"));

        assert_eq!(OVERLAY_CONCEAL_SELECTOR, "body > :not(#overlay-fatal)");
        let conceal = fn_body("conceal_overlay");
        for needle in [
            "query_selector_all(OVERLAY_CONCEAL_SELECTOR)",
            r#"set_property_with_priority("display", "none", "important")"#,
        ] {
            assert!(conceal.contains(needle), "{needle}");
        }

        let line = fn_body("overlay_line");
        let gate = line.find("if kind == FatalKind::Panic {");
        let sched = line.find("schedule_overlay_reload()");
        assert!(
            matches!((gate, sched), (Some(g), Some(s)) if g < s),
            "只在 panic 时排重载"
        );

        let reload = fn_body("schedule_reload");
        for needle in [
            r#""sessionStorage""#,
            r#""getItem""#,
            r#""setItem""#,
            "plan(&ledger,",
            r#"js_bound(&location, "reload", &[])"#,
            "crate::timers::timeout_js(&reload",
        ] {
            assert!(reload.contains(needle), "{needle}");
        }
        for forbidden in [
            "eval",
            "Function::new",
            "Closure",
            "timers::timeout(",
            "set_timeout_with_str",
            ".reload()",
        ] {
            assert!(!reload.contains(forbidden), "重载路径不许出现 {forbidden}");
        }
        // 整个文件的生产代码（去掉注释行）也不许有 eval / new Function / 字符串计时（CSP 无 unsafe-eval）
        const SRC: &str = include_str!("fatal.rs");
        let prod = SRC.split("#[cfg(test)]\nmod tests").next().unwrap_or(SRC);
        for line in prod.lines().filter(|l| !l.trim_start().starts_with("//")) {
            for forbidden in ["eval(", "Function::new", "set_timeout_with_str"] {
                assert!(!line.contains(forbidden), "{forbidden}：{line}");
            }
        }
        // 主窗手动重新载入同样使用 location.reload 的原生绑定函数。
        assert!(fn_body("reload_button").contains(r#"js_bound(&location, "reload", &[])"#));
    }

    /// 主窗与悬浮层的记账键及 name 前缀分别独立；退避均为 1、5、30 秒，
    /// 第 4 次放弃；「编辑中」至少等 15 s（30 s 档不变），满档照样放弃、不因编辑中多给次数。
    #[test]
    fn main_reload_backs_off_on_its_own_ledger() {
        assert_ne!(MAIN_RELOAD_KEY, OVERLAY_RELOAD_KEY);
        assert_eq!(MAIN_RELOAD_NAME_PREFIX, format!("{MAIN_RELOAD_KEY}="));
        assert_eq!(MAIN_EDIT_GRACE_MS, 15_000);
        let overlay_name = format!("{OVERLAY_RELOAD_NAME_PREFIX}1700000000000,1700000002000");
        let main_name = format!("{MAIN_RELOAD_NAME_PREFIX}1700000000000");
        // 悬浮层记满的账不占主窗的档，反之亦然
        assert_eq!(
            pick_ledger(None, Some(overlay_name), MAIN_RELOAD_NAME_PREFIX),
            ""
        );
        assert_eq!(
            pick_ledger(None, Some(main_name.clone()), OVERLAY_RELOAD_NAME_PREFIX),
            ""
        );
        let t0 = 1_700_000_000_000_u64;
        assert_eq!(
            plan_main_reload(
                &pick_ledger(None, Some(main_name), MAIN_RELOAD_NAME_PREFIX),
                t0 + 2_000,
                false
            ),
            Some((5_000, "1700000000000,1700000002000".to_owned()))
        );
        for (editing, want) in [
            (false, [Some(1_000), Some(5_000), Some(30_000), None]),
            (true, [Some(15_000), Some(15_000), Some(30_000), None]),
        ] {
            let mut ledger = String::new();
            let mut delays = Vec::new();
            for dt in [0, 2_000, 10_000, 45_000] {
                let plan = plan_main_reload(&ledger, t0 + dt, editing);
                delays.push(plan.as_ref().map(|(delay, _)| *delay));
                if let Some((_, next)) = plan {
                    ledger = next;
                }
            }
            assert_eq!(delays, want, "editing = {editing}");
            assert_eq!(ledger, "1700000000000,1700000002000,1700000010000");
        }
    }

    /// 主窗倒计时优先取字典并填 sec，不足1秒记1；缺译使用双语，编辑态提示保留未保存输入，
    /// 两份字典均需提供 sec 占位与取消自动重载文案。
    #[test]
    fn main_reload_text_uses_locale_or_bilingual_fallback() {
        let empty = I18n::default();
        let plain = main_reload_text(&empty, 5_000, false);
        assert!(
            plain.contains("in 5 s") && plain.contains("5 秒后自动重新载入"),
            "{plain}"
        );
        assert!(!plain.contains("未保存"));
        let editing = main_reload_text(&empty, 15_000, true);
        assert!(
            editing.contains("in 15 s")
                && editing.contains("15 秒后")
                && editing.contains("未保存的输入"),
            "{editing}"
        );
        assert!(main_reload_text(&empty, 500, false).contains("1 秒后"));
        let zh = dict(&[
            ("fatal.autoReload", "{sec} 秒后重新载入"),
            (
                "fatal.autoReloadEditing",
                "有未保存的输入，{sec} 秒后重新载入",
            ),
        ]);
        assert_eq!(main_reload_text(&zh, 30_000, false), "30 秒后重新载入");
        assert_eq!(
            main_reload_text(&zh, 15_000, true),
            "有未保存的输入，15 秒后重新载入"
        );
        for lang in ["zh-CN", "en-US"] {
            let map = locale(lang);
            for key in ["fatal.autoReload", "fatal.autoReloadEditing"] {
                let text = map.get(key).map(String::as_str).unwrap_or_default();
                assert!(text.contains("{sec}"), "{key}: {text:?}");
            }
            assert!(map.get("fatal.cancelReload").is_some_and(|t| !t.is_empty()));
        }
    }

    #[test]
    fn panic_message_reads_static_and_formatted_payloads() {
        let s: Box<dyn std::any::Any + Send> = Box::new("static msg");
        assert_eq!(panic_message(&*s), "static msg");
        let f: Box<dyn std::any::Any + Send> = Box::new(format!("idx {}", 3));
        assert_eq!(panic_message(&*f), "idx 3");
        let other: Box<dyn std::any::Any + Send> = Box::new(42_u8);
        assert_eq!(panic_message(&*other), "panic");
    }

    #[test]
    fn benign_resize_observer_loop_warnings_are_filtered() {
        assert!(is_benign_resize_observer_error(
            "ResizeObserver loop completed with undelivered notifications."
        ));
        assert!(is_benign_resize_observer_error(
            "Error: ResizeObserver loop limit exceeded"
        ));
        assert!(!is_benign_resize_observer_error(
            "TypeError: Cannot read properties of null"
        ));
        assert!(!is_benign_resize_observer_error("unreachable executed"));
    }
}
