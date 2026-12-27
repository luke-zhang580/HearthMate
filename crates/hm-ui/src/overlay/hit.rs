//! 悬浮层鼠标穿透：`setIgnore` 去重、锁定翻转同步、命中矩形上报、锁定态 Alt 窥视。
//!
//! 命中节点选择、穿透结论与矩形上报在本模块协调，
//! DOM 观察与 rAF 采样避免每个宿主帧都强制布局。
//!
//! Tauri 宿主按上报的可交互矩形以 60 fps 做命中测试（矩形为空一律穿透），webview 自己的结论 `ignore` 一并报上去。
//! 矩形选择器与 webview 判穿透用的白名单是**同一张表**（`geometry::OVERLAY_IGNORE_CLOSEST_SEL`，锁定态去掉两枚拖柄
//! = `overlay_rect_selector(true)`）：webview 认为「可点」而宿主没收到矩形，点击就会穿到游戏里；反之多出一块黑洞。
//!
//! 首次 set_ignore 后开始观察 html 子树的
//! `class` / `style` / `hidden` / `data-locked` 属性与增删节点、`resize`；同一帧合并成一次采样（一律在 rAF 里、一帧至多
//! 一次，两次上报仍隔约 16 ms），结果与上次相同不发。命中元素**内部**的 style 写入（回合计时器每秒写 `--p`、卡条回填背景图）
//! 不挪外框，不触发。
//!
//! 命中节点表缓存到新增命中节点或锁定翻转时重查；
//! 面板内部变更在满足 exempt 条件时交给 ResizeObserver，尺寸变化才排采样（见 impact）。
//!
//! 独立面板窗不走穿透：[`install_hit_testing`] 直接返回，`set_ignore` 也早退。
//!
//! panic 之后（`panic = "abort"`，trap 后观察器 / rAF / `resize` 回调仍会重入 wasm）采样入口一律先看
//! `fatal::panicked()` 早退：panic hook 已经发过一条空矩形让宿主整窗穿透，再报非空矩形会把它盖掉。

use std::cell::RefCell;
use std::time::Duration;

use hm_contract::overlay::{
    OverlayIgnoreRequest, OverlayRectVM, OVERLAY_HIT_RESEND_BACKOFF_MS as RESEND_BACKOFF_MS,
};
use leptos::prelude::*;

use crate::state::AnyMemo as Memo;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    Document, Element, MutationObserver, MutationObserverInit, MutationRecord, ResizeObserver,
};

use super::ctx::use_overlay;
use super::geometry::{
    js_round, next_ignore_send, overlay_rect_selector, IgnoreSendMemo, OVERLAY_IGNORE_CLOSEST_SEL,
};
use super::layout;
use crate::bridge::document;

/// 两次上报之间的最小间隔，约对应 60 fps。
const RECT_MIN_INTERVAL_MS: f64 = 16.0;
/// rAF 对齐后的间隔抖动余量（[`gap_ok`]）。
const FRAME_JITTER_MS: f64 = 4.0;
/// 面板根（落位引擎的四块面板，`ctx::panel_root_class` 恒带 `panel`）：内部变更交给尺寸观察。
const PANEL_SEL: &str = ".panel";
/// 观察的属性：`data-locked` 翻转时拖柄进出上报集合，必须重采一次；`data-side` 改变池浮窗跨缝桥接方向；
/// `data-bridged` 控制浮层跨缝命中矩形的挂入/移出。
const OBSERVED_ATTRS: [&str; 8] = [
    "class",
    "style",
    "hidden",
    "data-locked",
    "data-scroll",
    "data-bridged",
    "data-played-request",
    "data-side",
];

/// 穿透：壳根组件里调用一次，启动「指针命中 → setIgnore」与命中矩形上报（矩形集合变化才发 `overlay-set-ignore`）。
///
/// - locked 对应 settings.clickThroughLocked：首帧设置到达及锁定翻转时同步穿透；
///   与已发锁定值相同则早退。首帧必须发一次，因为宿主对空矩形
///   恒穿透、穿透态 webview 收不到指针事件，只等指针事件就永远等不来。
/// - peek 为锁定态 Alt 窥视：退出时收起该路径唤出的说明；
///   壳还会收起大图，重复收起无害。
pub(crate) fn install_hit_testing(locked: Memo<bool>, peek: RwSignal<bool>) {
    let ctx = use_overlay();
    layout::init(ctx);
    if ctx.solo.is_some() {
        return;
    }
    super::drag::install_pointer_chrome();
    let settings = ctx.frame.settings;
    crate::state::fx(move |_| {
        let ready = settings.with(Option::is_some);
        let now_locked = locked.get();
        if ready {
            sync_click_through_lock(now_locked);
        }
    });
    crate::state::fx(move |prev: Option<bool>| {
        let on = peek.get();
        if prev == Some(true) && !on {
            super::tip::end_alt_peek(last_pointer());
        }
        on
    });
    let leave_ev = hm_contract::ipc::events::OVERLAY_CURSOR_LEAVE;
    if let Err(err) = crate::bridge::listen_event_with(leave_ev, crate::value_de::val_bool, |_| {
        super::tip::on_cursor_leave();
    }) {
        if err != crate::bridge::BridgeError::NoHost {
            dev_warn!("[hm-ui] {leave_ev}: {err}");
        }
    }
}

/* ───────────────────────── 模块状态 ───────────────────────── */

const HOVER_GRID_ID: &str = "hm-pool-tooltip";

#[derive(Clone, Debug, Default, PartialEq)]
struct HitRects {
    regular: Vec<OverlayRectVM>,
    direct: Vec<OverlayRectVM>,
    played_pool: Option<u64>,
}

/// 上报去重键：穿透结论与所有矩形的整数坐标。
type RectKey = (bool, HitRects);

struct HitState {
    /// 穿透状态去重记忆：clickThroughLocked 翻转时上次已发值失效
    memo: IgnoreSendMemo,
    /// 最近一次指针位置：解锁时据此立刻重算穿透，不等下一次移动
    last_pointer: Option<(f64, f64)>,
    /// 上报器：最近一次 `setIgnore` 的结论（缺省穿透）
    ignore: bool,
    /// 上次发出内容的去重记录；符合重试条件的宿主拒绝会使其失效。
    last_sent: Option<RectKey>,
    last_sent_at: f64,
    /// 宿主连续拒绝后已排下的补排次数（成功即清零，[`settle_record`]）
    resends: u8,
    scheduled: bool,
    observing: bool,
    /// 命中节点表（文档序；`None` = 要重查：首次、新增命中节点、锁定翻转）
    nodes: Option<Vec<Element>>,
    /// 命中节点的尺寸观察器（节点表重查时整份换新）
    sizes: Option<ResizeObserver>,
    /// 面板内部的变更可交给尺寸观察（有观察器、且没有命中节点嵌在面板里；节点表作废时一并作废）
    exempt: bool,
    /// 锁定态下当前是否由 Alt 立即唤出了说明气泡（松开 Alt 时收起，普通悬停移动不误关浮窗）
    alt_tip_active: bool,
}

impl Default for HitState {
    fn default() -> Self {
        Self {
            memo: IgnoreSendMemo::default(),
            last_pointer: None,
            ignore: true,
            last_sent: None,
            last_sent_at: 0.0,
            resends: 0,
            scheduled: false,
            observing: false,
            nodes: None,
            sizes: None,
            exempt: false,
            alt_tip_active: false,
        }
    }
}

thread_local! {
    static HIT: RefCell<HitState> = RefCell::new(HitState::default());
}

/* ───────────────────────── 纯函数（原生单测） ───────────────────────── */

/// 锁定翻转的动作。
#[derive(Clone, Copy, Debug, PartialEq)]
enum LockSync {
    /// 与上次已发的锁定值相同：什么都不做
    Skip,
    /// 锁上：立即穿透
    Ignore,
    /// 解锁 / 首帧未锁：记忆作废，按最后的指针位置重算；没有指针位置就报穿透（命中交给宿主按矩形判）
    Recompute(Option<(f64, f64)>),
}

fn lock_sync(memo: &IgnoreSendMemo, locked: bool, pointer: Option<(f64, f64)>) -> LockSync {
    if memo.last_locked == Some(locked) {
        return LockSync::Skip;
    }
    if locked {
        return LockSync::Ignore;
    }
    LockSync::Recompute(pointer)
}

/// 一个命中元素的上报矩形：零尺寸 = 隐藏（`.hidden` 是 display:none），不占命中面积；
/// 坐标按 JS `Math.round` 取整。
fn rounded_rect(left: f64, top: f64, width: f64, height: f64) -> Option<[f64; 4]> {
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    Some([
        js_round(left),
        js_round(top),
        js_round(width),
        js_round(height),
    ])
}

/// 上报用的选择器：窗壳 `html[data-locked='true']`（壳每帧写）时去掉拖柄，否则整张白名单。
fn rect_selector(locked_attr: Option<&str>) -> &'static str {
    overlay_rect_selector(locked_attr == Some("true"))
}

/* ───────────────────────── 穿透判定 ───────────────────────── */

/// 按锁定态和去重记忆决定是否上报；上报器同时采集矩形。
pub(super) fn set_ignore(ignore: bool) {
    if layout::is_solo() {
        return;
    }
    let locked = layout::locked_now();
    let send = HIT.with_borrow_mut(|h| {
        let next = next_ignore_send(&h.memo, locked, ignore);
        h.memo = next.memo;
        next.send.then_some(next.value)
    });
    if let Some(value) = send {
        report(value);
    }
}

/// 穿透锁翻转时立刻同步，不等待下一次指针移动。
fn sync_click_through_lock(locked: bool) {
    let action = HIT.with_borrow(|h| lock_sync(&h.memo, locked, h.last_pointer));
    match action {
        LockSync::Skip => {}
        LockSync::Ignore => set_ignore(true),
        LockSync::Recompute(pointer) => {
            HIT.with_borrow_mut(|h| {
                h.memo = IgnoreSendMemo {
                    last_sent: None,
                    last_locked: Some(locked),
                };
            });
            match pointer {
                Some((x, y)) => update_ignore_at(x, y),
                None => set_ignore(true),
            }
        }
    }
}

/// 指针下元素的 closest 命中白名单时，不穿透。
pub(super) fn update_ignore_at(x: f64, y: f64) {
    HIT.with_borrow_mut(|h| h.last_pointer = Some((x, y)));
    // elementFromPoint 收 f32（web-sys 签名）；客户区坐标远小于 f32 精度上限
    let (fx, fy) = (x as f32, y as f32);
    let hit = document()
        .and_then(|d| d.element_from_point(fx, fy))
        .is_some_and(|el| matches!(el.closest(OVERLAY_IGNORE_CLOSEST_SEL), Ok(Some(_))));
    set_ignore(!hit);
}

pub(super) fn last_pointer() -> Option<(f64, f64)> {
    HIT.with_borrow(|h| h.last_pointer)
}

/// 锁定态的「按住 Alt 立即看解释」：常态直达悬停走 `overlay::tip` 的标准委托，按住 Alt 时按坐标 0ms 唤出；
/// 仅在刚退出 Alt 唤出态时按当前指针位置收起非直达提示，避免误杀正悬停在面板行上的池浮窗与跑马灯。
pub(super) fn update_alt_tip(alt: bool, x: f64, y: f64) {
    if layout::is_solo() || !layout::locked_now() {
        HIT.with_borrow_mut(|h| h.alt_tip_active = false);
        return;
    }
    if alt {
        HIT.with_borrow_mut(|h| h.alt_tip_active = true);
        let _shown = super::tip::show_tip_at_point(x, y);
    } else if HIT.with_borrow_mut(|h| std::mem::replace(&mut h.alt_tip_active, false)) {
        super::tip::end_alt_peek(Some((x, y)));
    }
}

/* ───────────────────────── 矩形上报器 ───────────────────────── */

/// 记录穿透结论、幂等安装观察器并排采样；穿透结论变化时重新测量矩形。
fn report(ignore: bool) {
    HIT.with_borrow_mut(|h| h.ignore = ignore);
    observe();
    schedule();
}

/// 排下一帧 rAF 采样；已排时不重复，一帧最多测量一次，
/// 不额外安排帧外强制布局。
fn schedule() {
    if crate::fatal::panicked() {
        return;
    }
    if !HIT.with_borrow_mut(|h| std::mem::replace(&mut h.scheduled, true)) {
        layout::on_frame(send);
    }
}

/// elapsed 为距上次实际 IPC 的毫秒数。rAF 随刷新对齐，Date.now()
/// 取整到毫秒，60 Hz 下相邻两帧量出来是 15–18 ms：留 [`FRAME_JITTER_MS`] 的抖动，60 Hz 不跳帧，高刷屏上压回约 60 次 / 秒。
fn gap_ok(elapsed: f64) -> bool {
    elapsed >= RECT_MIN_INTERVAL_MS - FRAME_JITTER_MS
}

/// 立即重查节点表并同步发送最新命中矩形（用于 `#counter-ctx-menu` / `.tools-pop` 打开瞬间，避开 16ms 节流导致锁定态边缘丢失命中）。
pub(super) fn flush_rects_now() {
    if layout::is_solo() || crate::fatal::panicked() {
        return;
    }
    HIT.with_borrow_mut(|h| {
        h.nodes = None;
        h.last_sent_at = 0.0;
    });
    send();
}

/// rAF 中采样发送；内容与上次相同时不发。发送落定交给
/// on_report_settled：符合条件的拒绝按退避作废记录后重发。
fn send() {
    if crate::fatal::panicked() {
        return;
    }
    let soon = HIT.with_borrow_mut(|h| {
        h.scheduled = false;
        !gap_ok(js_sys::Date::now() - h.last_sent_at)
    });
    if soon {
        schedule();
        return;
    }
    super::synergy::pool_tooltip::sync_played_anchor();
    let rects = collect_rects();
    let key = HIT.with_borrow_mut(|h| claim_send(h, rects, js_sys::Date::now()));
    let Some(key) = key else {
        return;
    };
    let req = OverlayIgnoreRequest {
        ignore: key.0,
        rects: key.1.regular.clone(),
        direct_rects: key.1.direct.clone(),
        played_pool: key.1.played_pool,
    };
    super::host::report_ignore(&req, move |resend| on_report_settled(key, resend));
}

/// [`send`] 的去重（原生单测）：这次采样的内容（穿透结论 + 矩形）与去重记录相同就不发（`None`：不发 IPC、也就不会
/// 有失败日志）；不同就记下、返回要发的内容。
fn claim_send(h: &mut HitState, rects: HitRects, now: f64) -> Option<RectKey> {
    let key: RectKey = (h.ignore, rects);
    if h.last_sent.as_ref() == Some(&key) {
        return None;
    }
    h.last_sent = Some(key.clone());
    h.last_sent_at = now;
    Some(key)
}

/// host::report_ignore 回调：宿主拒绝且记录仍对应本次内容时，按
/// [`RESEND_BACKOFF_MS`] 退避；到点时记录仍是这次的内容才作废——下一次采样必然重发——并排一次采样（静止画面不会再有
/// 其他触发）。退避期间同内容自然触发仍被 claim_send 拦住；内容变化可正常发。
/// 无宿主时 resend 恒为 false，去重记录
/// 留着、同内容采样照旧挡住，不会每帧空转。
fn on_report_settled(key: RectKey, resend: bool) {
    if crate::fatal::panicked() {
        return;
    }
    let Some(ms) = HIT.with_borrow_mut(|h| settle_record(h, &key, resend)) else {
        return;
    };
    let fire = move || {
        if HIT.with_borrow_mut(|h| reopen_record(h, &key)) {
            schedule();
        }
    };
    // setTimeout 挂不上（实际不会）就不补：记录留着，内容变了照常发
    let _ = crate::timers::timeout(fire, Duration::from_millis(ms));
}

/// [`on_report_settled`] 的记账（原生单测），返回补排前要等的毫秒数（`None`：不补排）。
///
/// - 不用重发（成功；无宿主 / 编码 / 解码这类重发无益的失败）：连续补排计数清零，记录不动。
/// - 宿主拒绝，但之后已发过别的内容：不动记录（那次自己回报成败）。
/// - 宿主拒绝、记录还是这次的内容：计数加一，按 [`RESEND_BACKOFF_MS`] 退避（记录到点才作废，[`reopen_record`]）。
///   补排用尽后保留记录，不再作废：
///   之后同内容的自然触发被 [`claim_send`] 挡住，不再每次发 IPC、打日志；内容真变了（变更 / 尺寸 / 穿透结论翻转）
///   照常发。
fn settle_record(h: &mut HitState, key: &RectKey, resend: bool) -> Option<u64> {
    if !resend {
        h.resends = 0;
        return None;
    }
    if h.last_sent.as_ref() != Some(key) {
        return None;
    }
    let ms = *RESEND_BACKOFF_MS.get(usize::from(h.resends))?;
    h.resends += 1;
    Some(ms)
}

/// 补排退避到点（原生单测）：去重记录还是被拒的那次内容就作废，返回要不要排一次采样；其间已发过别的内容就不动
/// （那次自己回报成败）。
fn reopen_record(h: &mut HitState, key: &RectKey) -> bool {
    let stale = h.last_sent.as_ref() == Some(key);
    if stale {
        h.last_sent = None;
    }
    stale
}

/// 从命中节点缓存取视口矩形，跳过零尺寸或已摘下的节点。
/// 新增命中节点或锁定翻转时重查缓存；已退出白名单的节点
/// 这里按当前选择器 `matches` 滤掉，结果与现查一遍相同。
fn pool_bridged_rect(el: &Element, id: &str, x: f64, y: f64, w: f64, h: f64) -> OverlayRectVM {
    if id != HOVER_GRID_ID {
        return OverlayRectVM { x, y, w, h };
    }
    match el.get_attribute("data-side").as_deref() {
        Some("left") => OverlayRectVM {
            x,
            y,
            w: w + 8.0,
            h,
        },
        Some("below") => {
            if el.get_attribute("data-valign").as_deref() == Some("bottom") {
                OverlayRectVM {
                    x,
                    y,
                    w,
                    h: h + 8.0,
                }
            } else {
                OverlayRectVM {
                    x,
                    y: (y - 8.0).max(0.0),
                    w,
                    h: h + 8.0,
                }
            }
        }
        _ => OverlayRectVM {
            x: (x - 8.0).max(0.0),
            y,
            w: w + 8.0,
            h,
        },
    }
}

fn push_pool_column_rects(el: &Element, direct: bool, regular: bool, hit: &mut HitRects) -> bool {
    let bridged = el.has_attribute("data-bridged");
    let native = el.has_attribute("data-native");
    let mut cols: Vec<OverlayRectVM> = Vec::with_capacity(2);
    for (sel, skip) in [
        (
            ":scope > .hm-pool-shell > .hm-pool-main:not([hidden])",
            native,
        ),
        (
            ":scope > .hm-pool-shell > .hm-pool-side-col:not([hidden])",
            false,
        ),
    ] {
        if skip {
            continue;
        }
        if let Ok(Some(col)) = el.query_selector(sel) {
            let r = col.get_bounding_client_rect();
            if let Some([x, y, w, h]) = rounded_rect(r.left(), r.top(), r.width(), r.height()) {
                cols.push(OverlayRectVM { x, y, w, h });
            }
        }
    }
    if cols.is_empty() {
        return false;
    }
    let mut out: Vec<OverlayRectVM> = Vec::with_capacity(3);
    if cols.len() == 2 {
        let (a, b) = (cols[0], cols[1]);
        let (left_c, right_c) = if a.x <= b.x { (a, b) } else { (b, a) };
        let gap_x = left_c.x + left_c.w;
        let gap_w = right_c.x - gap_x;
        let top = left_c.y.max(right_c.y);
        let bot = (left_c.y + left_c.h).min(right_c.y + right_c.h);
        if gap_w > 0.0 && gap_w <= 24.0 && bot > top {
            out.push(OverlayRectVM {
                x: gap_x,
                y: top,
                w: gap_w,
                h: bot - top,
            });
        }
    }
    for c in cols {
        let rect = if bridged {
            pool_bridged_rect(el, HOVER_GRID_ID, c.x, c.y, c.w, c.h)
        } else {
            c
        };
        out.push(rect);
    }
    for rect in out {
        if direct {
            hit.direct.push(rect);
        }
        if regular {
            hit.regular.push(rect);
        }
    }
    true
}

fn collect_rects() -> HitRects {
    let Some(doc) = document() else {
        return HitRects::default();
    };
    let locked_attr = doc
        .document_element()
        .and_then(|root| root.get_attribute("data-locked"));
    let sel = rect_selector(locked_attr.as_deref());
    if HIT.with_borrow(|h| h.nodes.is_none()) {
        requery(&doc);
    }
    HIT.with_borrow(|h| {
        let mut hit = HitRects::default();
        for el in h.nodes.iter().flatten() {
            let id = el.id();
            let regular = el.matches(sel).unwrap_or(false);
            let played_req = (id == HOVER_GRID_ID)
                .then(|| {
                    el.get_attribute("data-played-request")
                        .and_then(|value| value.parse().ok())
                })
                .flatten();
            let direct = locked_attr.as_deref() == Some("true")
                && (played_req.is_some()
                    || (regular && !el.class_list().contains("streamer-mask")));
            if !direct && !regular {
                continue;
            }
            if id == HOVER_GRID_ID && push_pool_column_rects(el, direct, regular, &mut hit) {
                if played_req.is_some() {
                    hit.played_pool = played_req;
                }
                continue;
            }
            let rect = el.get_bounding_client_rect();
            let Some([x, y, w, h]) =
                rounded_rect(rect.left(), rect.top(), rect.width(), rect.height())
            else {
                continue;
            };
            if played_req.is_some() {
                hit.played_pool = played_req;
            }
            let bridged = pool_bridged_rect(el, &id, x, y, w, h);
            if direct {
                hit.direct.push(bridged);
            }
            if regular {
                hit.regular.push(bridged);
            }
        }
        hit
    })
}

/// 面板滚动改变可见行位置（不改变面板外尺寸）：立即同步被钉住浮窗锚点，并在全屏层排一次命中采样。
pub(super) fn opponent_body_scrolled() {
    super::synergy::pool_tooltip::sync_played_anchor();
    if !layout::is_solo() {
        schedule();
    }
}

/// 重查命中节点表（整张白名单，锁定态的拖柄由 [`collect_rects`] 滤掉），尺寸观察器整份换成新表；并判面板内部的变更能不能
/// 交给尺寸观察（`HitState.exempt`：有观察器、且没有命中节点嵌在某块面板里——嵌着的话面板内的增删可能只挪它不改面板尺寸）。
fn requery(doc: &Document) {
    let nodes: Vec<Element> = match doc.query_selector_all(OVERLAY_IGNORE_CLOSEST_SEL) {
        Ok(list) => (0..list.length())
            .filter_map(|i| list.item(i)?.dyn_into::<Element>().ok())
            .collect(),
        Err(_) => Vec::new(),
    };
    let nested = nodes.iter().any(|n| {
        n.parent_element()
            .is_some_and(|p| matches!(p.closest(PANEL_SEL), Ok(Some(_))))
    });
    HIT.with_borrow_mut(|h| {
        if let Some(sizes) = &h.sizes {
            sizes.disconnect();
            for n in &nodes {
                sizes.observe(n);
            }
        }
        h.exempt = h.sizes.is_some() && !nested;
        h.nodes = Some(nodes);
    });
}

/// 首次 report 时安装属性、子树和 resize 观察；独立面板窗不报告，也不自启。
/// 另挂尺寸观察器（命中节点的尺寸变了就排一次采样：面板内容增删撑高 / 缩矮面板走这条，见 [`impact`]）。
fn observe() {
    if HIT.with_borrow_mut(|h| std::mem::replace(&mut h.observing, true)) {
        return;
    }
    let Some(root) = document().and_then(|d| d.document_element()) else {
        return;
    };
    let cb = Closure::<dyn FnMut(JsValue)>::new(move |records: JsValue| on_mutations(&records));
    match MutationObserver::new(cb.as_ref().unchecked_ref()) {
        Ok(observer) => {
            let init = MutationObserverInit::new();
            init.set_subtree(true);
            init.set_child_list(true);
            init.set_attributes(true);
            let filter = js_sys::Array::new();
            for name in OBSERVED_ATTRS {
                filter.push(&JsValue::from_str(name));
            }
            init.set_attribute_filter(&JsValue::from(filter));
            if let Err(err) = observer.observe_with_options(&root, &init) {
                dev_warn!("[hm-ui] 命中矩形观察启动失败：{err:?}");
            }
        }
        // 无 MutationObserver 的宿主：退化为「只在 report() 时采样」
        Err(err) => dev_warn!("[hm-ui] 命中矩形观察不可用：{err:?}"),
    }
    // 观察器与回调与页面同寿
    cb.forget();
    let sized = Closure::<dyn FnMut(JsValue)>::new(move |_: JsValue| schedule());
    match ResizeObserver::new(sized.as_ref().unchecked_ref()) {
        // 节点表在首次采样时查（`requery` 挂观察）
        Ok(sizes) => HIT.with_borrow_mut(|h| h.sizes = Some(sizes)),
        // 没有 ResizeObserver 时 exempt 恒假，面板内部变更也重采。
        Err(err) => dev_warn!("[hm-ui] 命中节点尺寸观察不可用：{err:?}"),
    }
    sized.forget();
    let _resize = window_event_listener_untyped("resize", |_| schedule());
}

/// 逐条判断 DOM 变更对矩形的影响；需移动时排采样，新增命中节点时作废缓存。
fn on_mutations(records: &JsValue) {
    if crate::fatal::panicked() {
        return;
    }
    let Some(list) = records.dyn_ref::<js_sys::Array>() else {
        HIT.with_borrow_mut(|h| {
            h.nodes = None;
            h.exempt = false;
        });
        schedule();
        return;
    };
    let total = HIT.with_borrow(|h| {
        let nodes = h.nodes.as_deref().unwrap_or_default();
        let mut total = Impact::default();
        for rec in list.iter() {
            let rec: MutationRecord = rec.unchecked_into();
            let one = match rec.target().and_then(|t| t.dyn_into::<Element>().ok()) {
                Some(el) => impact(&DomRec { rec, el, nodes }, h.exempt),
                None => Impact {
                    moves: true,
                    stale: true,
                },
            };
            total.moves |= one.moves;
            total.stale |= one.stale;
            if total.moves && total.stale {
                break;
            }
        }
        total
    });
    if total.stale {
        HIT.with_borrow_mut(|h| {
            h.nodes = None;
            h.exempt = false;
        });
    }
    if total.moves {
        schedule();
    }
}

/// 变更记录的种类（`attributeFilter` 之外的属性观察不到）。
#[derive(Clone, Copy, Debug, PartialEq)]
enum RecKind {
    /// 增删子节点
    Children,
    /// `style`
    Style,
    /// `class`
    Class,
    /// `hidden`
    Hidden,
    /// `data-locked` or `data-scroll`, which change the hit-test selector.
    Locked,
    /// The same grid has switched to a different request.
    PlayedRequest,
}

/// 一条变更记录的影响：`moves` = 命中矩形可能变了（排一次采样），`stale` = 可能新增了命中节点（节点表重查）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Impact {
    moves: bool,
    stale: bool,
}

/// 分类要问 DOM 的几件事（每件都是 JS 调用，[`impact`] 按需短路着问）；原生单测用假实现锁规则。
trait RecFacts {
    fn kind(&self) -> RecKind;
    /// 目标节点本身在白名单里
    fn target_is_hit(&self) -> bool;
    /// 目标节点已在缓存的节点表里
    fn target_cached(&self) -> bool;
    /// 目标节点的后代里有白名单节点
    fn holds_hit(&self) -> bool;
    /// 新增节点（或其后代）里有白名单节点
    fn added_hit(&self) -> bool;
    /// 目标节点在某块 `.panel` 里（含面板根本身）
    fn in_panel(&self) -> bool;
    /// style 写在命中元素或其祖先上（[`style_moves_rects`]）
    fn style_moves(&self) -> bool;
}

/// DOM 变更影响：exempt 表示已有尺寸观察且面板里没有嵌套命中节点，此时
/// **面板内部**不涉及命中节点的增删 / 改类 / 显隐不排采样——它们只可能改面板自己的尺寸，尺寸真变了由 ResizeObserver 排；
/// 面板根本身的 class / style / hidden（显隐、折叠、落位）照旧排。数据帧的行增删、行类名都落在面板内部，不再每帧整轮重量。
/// 新增命中节点（增删或改类让节点进白名单，含 `.ohm-chips .ohm-chip` 这类按祖先类名命中的）作废节点表。
fn impact(r: &impl RecFacts, exempt: bool) -> Impact {
    let kind = r.kind();
    match kind {
        RecKind::Locked => Impact {
            moves: true,
            stale: true,
        },
        RecKind::PlayedRequest => Impact {
            moves: true,
            stale: false,
        },
        RecKind::Style => Impact {
            moves: r.style_moves(),
            stale: false,
        },
        RecKind::Children => {
            let stale = r.added_hit();
            Impact {
                moves: stale || !(exempt && r.in_panel()),
                stale,
            }
        }
        RecKind::Class | RecKind::Hidden => {
            let hit = r.target_is_hit();
            let stale = kind == RecKind::Class && (r.holds_hit() || (hit && !r.target_cached()));
            Impact {
                moves: hit || stale || !(exempt && r.in_panel()),
                stale,
            }
        }
    }
}

/// [`RecFacts`] 的 DOM 实现：`nodes` = 缓存的节点表（没查过时为空）。
struct DomRec<'a> {
    rec: MutationRecord,
    el: Element,
    nodes: &'a [Element],
}

fn has_hit(el: &Element) -> bool {
    matches!(el.query_selector(OVERLAY_IGNORE_CLOSEST_SEL), Ok(Some(_)))
}

fn is_hit(el: &Element) -> bool {
    el.matches(OVERLAY_IGNORE_CLOSEST_SEL).unwrap_or(true)
}

impl RecFacts for DomRec<'_> {
    fn kind(&self) -> RecKind {
        if self.rec.type_() != "attributes" {
            return RecKind::Children;
        }
        match self.rec.attribute_name().as_deref() {
            Some("style") => RecKind::Style,
            Some("class") => RecKind::Class,
            Some("hidden") => RecKind::Hidden,
            Some("data-played-request" | "data-side") => RecKind::PlayedRequest,
            Some("data-locked" | "data-scroll" | "data-bridged") => RecKind::Locked,
            _ => RecKind::Locked,
        }
    }
    fn target_is_hit(&self) -> bool {
        is_hit(&self.el)
    }
    fn target_cached(&self) -> bool {
        self.nodes.contains(&self.el)
    }
    fn holds_hit(&self) -> bool {
        has_hit(&self.el)
    }
    fn added_hit(&self) -> bool {
        let added = self.rec.added_nodes();
        (0..added.length()).any(|i| {
            added.item(i).is_some_and(|n| {
                n.dyn_ref::<Element>()
                    .is_some_and(|el| is_hit(el) || has_hit(el))
            })
        })
    }
    fn in_panel(&self) -> bool {
        // Changes in an earlier opponent section can move the play list within a fixed-height body.
        matches!(self.el.closest(PANEL_SEL), Ok(Some(_)))
            && !matches!(self.el.closest("#opp-body"), Ok(Some(_)))
    }
    fn style_moves(&self) -> bool {
        style_moves_rects(&self.el)
    }
}

/// 这条 style 变更会不会改动命中矩形：只有命中元素自己、或它的祖先（舞台 / 浮窗
/// 宿主、窗壳 html / body）上的样式写入才可能挪动矩形。拿不准一律按「会」。
fn style_moves_rects(el: &Element) -> bool {
    if let Some(doc) = document() {
        let is_root = doc.document_element().is_some_and(|r| r == *el);
        let is_body = doc
            .body()
            .is_some_and(|b| AsRef::<Element>::as_ref(&b) == el);
        if is_root || is_body {
            return true;
        }
    }
    if is_hit(el) {
        return true;
    }
    match el.query_selector(OVERLAY_IGNORE_CLOSEST_SEL) {
        Ok(found) => found.is_some(),
        Err(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::super::geometry::OVERLAY_DRAG_HANDLE_SELS;
    use super::*;

    fn regular_rect(x: f64, y: f64, w: f64, h: f64) -> HitRects {
        HitRects {
            regular: vec![OverlayRectVM { x, y, w, h }],
            ..HitRects::default()
        }
    }

    #[test]
    fn lock_sync_follows_ts_branches() {
        let fresh = IgnoreSendMemo::default();
        // 首帧未锁、没有指针位置：记忆作废后报穿透（必须发一次）
        assert_eq!(lock_sync(&fresh, false, None), LockSync::Recompute(None));
        // 首帧未锁、有指针位置：按它重算
        assert_eq!(
            lock_sync(&fresh, false, Some((10.0, 20.0))),
            LockSync::Recompute(Some((10.0, 20.0)))
        );
        // 锁上：立即穿透
        assert_eq!(lock_sync(&fresh, true, None), LockSync::Ignore);
        // 已发送相同锁定值时早退。
        let locked = IgnoreSendMemo {
            last_sent: Some(true),
            last_locked: Some(true),
        };
        assert_eq!(lock_sync(&locked, true, None), LockSync::Skip);
        assert_eq!(lock_sync(&locked, false, None), LockSync::Recompute(None));
    }

    #[test]
    fn hidden_nodes_do_not_report_and_coords_round_like_js() {
        assert_eq!(rounded_rect(0.0, 0.0, 0.0, 10.0), None);
        assert_eq!(rounded_rect(0.0, 0.0, 10.0, 0.0), None);
        assert_eq!(rounded_rect(0.0, 0.0, -1.0, 10.0), None);
        assert_eq!(
            rounded_rect(10.5, -0.5, 279.6, 300.4),
            Some([11.0, 0.0, 280.0, 300.0])
        );
    }

    /// 命中矩形选择器与穿透白名单同表；锁定态只去掉三枚拖柄。
    #[test]
    fn rect_selector_is_the_click_through_whitelist() {
        assert_eq!(rect_selector(None), OVERLAY_IGNORE_CLOSEST_SEL);
        assert_eq!(rect_selector(Some("false")), OVERLAY_IGNORE_CLOSEST_SEL);
        let locked = rect_selector(Some("true"));
        let all: Vec<&str> = OVERLAY_IGNORE_CLOSEST_SEL.split(", ").collect();
        let kept: Vec<&str> = locked.split(", ").collect();
        for sel in &all {
            let is_handle = OVERLAY_DRAG_HANDLE_SELS.contains(sel);
            assert_eq!(!kept.contains(sel), is_handle, "{sel}");
        }
        // [LOCK] 手牌标记层宿主不挂 .panel：白名单里只有胶囊与拖柄
        assert!(!all.contains(&"#opp-hand-markers"));
        assert!(all.contains(&".ohm-chips .ohm-chip"));
    }

    #[test]
    fn observed_attributes_match_ts_filter() {
        assert_eq!(
            OBSERVED_ATTRS,
            [
                "class",
                "style",
                "hidden",
                "data-locked",
                "data-scroll",
                "data-bridged",
                "data-played-request",
                "data-side"
            ]
        );
    }

    /// 假的变更记录：每件事直接给答案，`asked` 记下问过哪些（锁「按需短路」：面板外的记录不问在不在面板里）。
    #[derive(Default)]
    struct Fake {
        kind: Option<RecKind>,
        hit: bool,
        cached: bool,
        holds: bool,
        added: bool,
        panel: bool,
        style: bool,
        asked: std::cell::RefCell<Vec<&'static str>>,
    }

    impl Fake {
        fn of(kind: RecKind) -> Self {
            Self {
                kind: Some(kind),
                ..Self::default()
            }
        }
        fn ask(&self, what: &'static str, v: bool) -> bool {
            self.asked.borrow_mut().push(what);
            v
        }
    }

    impl RecFacts for Fake {
        fn kind(&self) -> RecKind {
            self.kind.unwrap_or(RecKind::Children)
        }
        fn target_is_hit(&self) -> bool {
            self.ask("hit", self.hit)
        }
        fn target_cached(&self) -> bool {
            self.ask("cached", self.cached)
        }
        fn holds_hit(&self) -> bool {
            self.ask("holds", self.holds)
        }
        fn added_hit(&self) -> bool {
            self.ask("added", self.added)
        }
        fn in_panel(&self) -> bool {
            self.ask("panel", self.panel)
        }
        fn style_moves(&self) -> bool {
            self.ask("style", self.style)
        }
    }

    const MOVES: Impact = Impact {
        moves: true,
        stale: false,
    };
    const BOTH: Impact = Impact {
        moves: true,
        stale: true,
    };
    const NONE: Impact = Impact {
        moves: false,
        stale: false,
    };

    /// 面板内部变更交给尺寸观察；面板外、面板根及新增命中节点仍排采样。
    #[test]
    fn panel_inner_changes_wait_for_the_size_observer() {
        for kind in [RecKind::Children, RecKind::Class, RecKind::Hidden] {
            let inner = Fake {
                panel: true,
                ..Fake::of(kind)
            };
            assert_eq!(impact(&inner, true), NONE, "{kind:?}");
            // 无尺寸观察或存在嵌套命中节点时，内部变更仍重采。
            assert_eq!(impact(&inner, false), MOVES, "{kind:?}");
            // 面板外变更仍重采。
            assert_eq!(impact(&Fake::of(kind), true), MOVES, "{kind:?}");
        }
        // 面板根自身改类（显隐 / 折叠 / 淡入）：照排；已在表里不重查
        let root = Fake {
            hit: true,
            cached: true,
            panel: true,
            ..Fake::of(RecKind::Class)
        };
        assert_eq!(impact(&root, true), MOVES);
        let shown = Fake {
            hit: true,
            panel: true,
            ..Fake::of(RecKind::Hidden)
        };
        assert_eq!(impact(&shown, true), MOVES);
    }

    #[test]
    fn new_hit_nodes_invalidate_the_node_table() {
        // 新增节点里有命中节点：面板里也要重查 + 重采
        let added = Fake {
            added: true,
            panel: true,
            ..Fake::of(RecKind::Children)
        };
        assert_eq!(impact(&added, true), BOTH);
        // 改类后新进白名单（不在表里）
        let joined = Fake {
            hit: true,
            ..Fake::of(RecKind::Class)
        };
        assert_eq!(impact(&joined, true), BOTH);
        // 祖先改类让后代按 `.ohm-chips .ohm-chip` 命中
        let ancestor = Fake {
            holds: true,
            panel: true,
            ..Fake::of(RecKind::Class)
        };
        assert_eq!(impact(&ancestor, true), BOTH);
        // hidden 不改匹配：不重查
        let hidden = Fake {
            hit: true,
            holds: true,
            ..Fake::of(RecKind::Hidden)
        };
        assert_eq!(impact(&hidden, true), MOVES);
        // 锁定翻转：拖柄进出白名单
        assert_eq!(impact(&Fake::of(RecKind::Locked), true), BOTH);
    }

    #[test]
    fn style_records_keep_the_ts_rule() {
        let moves = Fake {
            style: true,
            panel: true,
            ..Fake::of(RecKind::Style)
        };
        assert_eq!(impact(&moves, true), MOVES);
        assert_eq!(impact(&Fake::of(RecKind::Style), false), NONE);
        assert_eq!(*moves.asked.borrow(), ["style"]);
    }

    /// 按需短路：不需要尺寸观察时（`exempt` 假）不问在不在面板里；面板外的增删只问一次新增节点。
    #[test]
    fn facts_are_asked_lazily() {
        let outside = Fake::of(RecKind::Children);
        let _ = impact(&outside, false);
        assert_eq!(*outside.asked.borrow(), ["added"]);
        let row = Fake {
            panel: true,
            ..Fake::of(RecKind::Class)
        };
        let _ = impact(&row, true);
        assert_eq!(*row.asked.borrow(), ["hit", "holds", "panel"]);
    }

    /// 一帧至多一次、两次上报隔约 16 ms：60 Hz 相邻帧（Date.now 取整后 15–18 ms）不跳帧，144 Hz（≈7 ms）隔帧发。
    #[test]
    fn rect_gap_tolerates_frame_jitter() {
        for elapsed in [15.0, 16.0, 17.0, 18.0, 1_000.0] {
            assert!(gap_ok(elapsed), "{elapsed}");
        }
        for elapsed in [0.0, 6.9, 7.0, 11.9] {
            assert!(!gap_ok(elapsed), "{elapsed}");
        }
        assert!(gap_ok(13.9));
    }

    /// panic 后（trap 后 JS 回调仍会重入 wasm）采样入口什么都不做——rAF 回调 `send`、
    /// MutationObserver 回调 `on_mutations`、ResizeObserver 与 `resize` 共用的 `schedule`、上报落定回调
    /// `on_report_settled`（最终发 IPC 的 `host::report_ignore` 由它自己的用例锁）。哪个入口少了这道门：`send` /
    /// `on_mutations` 会碰 JS（原生环境直接 panic），`schedule` 会把 `scheduled` 置上，`on_report_settled` 会挂退避计时。
    #[test]
    fn sampling_entries_stop_after_panic() {
        let key: RectKey = (false, regular_rect(1.0, 2.0, 3.0, 4.0));
        HIT.with_borrow_mut(|h| h.last_sent = Some(key.clone()));
        crate::fatal::mark_panicked();
        send();
        schedule();
        on_mutations(&JsValue::NULL);
        on_report_settled(key.clone(), true);
        HIT.with_borrow(|h| {
            assert!(!h.scheduled, "不排采样");
            assert_eq!(h.last_sent, Some(key), "宿主拒绝也不动去重记录");
        });
    }

    /// 拒绝后按 50 / 200 / 800 ms 退避；到点记录仍为本次内容时才作废并重发。
    /// 旧内容的失败、或退避期内已发过别的内容，都不动新内容的记录；一直拒绝时补排至多三次、之后记录留着（同内容不再
    /// 重发）；成功 / 无宿主不动记录并清零计数。
    #[test]
    fn rejected_report_is_resent_on_next_sample() {
        let a: RectKey = (false, regular_rect(1.0, 2.0, 3.0, 4.0));
        let b: RectKey = (true, HitRects::default());
        let mut h = HitState {
            last_sent: Some(a.clone()),
            ..HitState::default()
        };
        assert_eq!(
            settle_record(&mut h, &a, false),
            None,
            "成功 / 无宿主：不补排"
        );
        assert_eq!(h.last_sent, Some(a.clone()), "记录留着，同内容照旧挡住");
        assert_eq!(
            settle_record(&mut h, &a, true),
            Some(50),
            "宿主拒绝：退避后补排"
        );
        assert_eq!(
            h.last_sent,
            Some(a.clone()),
            "退避期内记录留着，同内容不提前重发"
        );
        assert!(reopen_record(&mut h, &a), "到点：排一次采样");
        assert_eq!(h.last_sent, None, "记录作废，下一次采样必然重发");
        h.last_sent = Some(b.clone());
        assert_eq!(settle_record(&mut h, &a, true), None, "旧内容的失败");
        assert!(!reopen_record(&mut h, &a), "退避期内发过别的内容：到点不动");
        assert_eq!(h.last_sent, Some(b), "不动新内容的记录");

        let mut h = HitState::default();
        let mut waits = Vec::new();
        for _ in 0..RESEND_BACKOFF_MS.len() {
            h.last_sent = Some(a.clone());
            waits.extend(settle_record(&mut h, &a, true));
        }
        assert_eq!(waits, [50, 200, 800], "递增退避，不在几帧内用光");
        assert_eq!(settle_record(&mut h, &a, true), None, "一直拒绝：不再补排");
        assert_eq!(h.last_sent, Some(a.clone()), "补排用尽：记录留着");
        assert_eq!(settle_record(&mut h, &a, false), None);
        assert_eq!(
            settle_record(&mut h, &a, true),
            Some(50),
            "成功一次后计数清零"
        );
    }

    /// 宿主一直拒绝时，补排用尽后同内容自然触发不再发 IPC；
    /// 内容变了照常发一次，被拒也不再补排、同内容不再重发；成功一次后计数清零，又能补排。
    #[test]
    fn exhausted_resends_stop_sending_the_same_rects() {
        let rects = regular_rect(1.0, 2.0, 3.0, 4.0);
        let mut h = HitState {
            ignore: false,
            ..HitState::default()
        };
        // 一直拒绝：首发 + 三次补排，每次都真发；退避期内同内容不发，到点才放行
        let mut sent = 0;
        let mut settles = Vec::new();
        for _ in 0..=RESEND_BACKOFF_MS.len() {
            let key = claim_send(&mut h, rects.clone(), 0.0).expect("真发");
            sent += 1;
            let wait = settle_record(&mut h, &key, true);
            if wait.is_some() {
                assert_eq!(claim_send(&mut h, rects.clone(), 0.0), None, "退避期内");
                assert!(reopen_record(&mut h, &key));
            }
            settles.push(wait);
        }
        assert_eq!(sent, RESEND_BACKOFF_MS.len() + 1);
        assert_eq!(settles, [Some(50), Some(200), Some(800), None]);
        // 之后的自然触发（变更 / 尺寸观察 / 指针）：同内容一律不发
        for _ in 0..10 {
            assert_eq!(claim_send(&mut h, rects.clone(), 0.0), None);
        }
        // 穿透结论翻转 = 内容变了：照常发；又被拒，不补排、同内容不再发
        h.ignore = true;
        let flipped = claim_send(&mut h, rects.clone(), 0.0).expect("内容变了照常发");
        assert_eq!(settle_record(&mut h, &flipped, true), None);
        assert_eq!(claim_send(&mut h, rects.clone(), 0.0), None);
        // 矩形变了：照常发；这次成功，计数清零
        let moved = regular_rect(5.0, 6.0, 7.0, 8.0);
        let key = claim_send(&mut h, moved.clone(), 0.0).expect("矩形变了照常发");
        assert_eq!(settle_record(&mut h, &key, false), None);
        assert_eq!(h.resends, 0);
        // 之后再被拒又能补排
        let back = claim_send(&mut h, rects, 0.0).expect("内容变了照常发");
        assert_eq!(settle_record(&mut h, &back, true), Some(50));
        assert!(reopen_record(&mut h, &back));
        assert_eq!(h.last_sent, None);
    }
}
