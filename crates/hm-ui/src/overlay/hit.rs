//! 悬浮层鼠标穿透（WASM 批 4，w4-frame）：`setIgnore` 去重、锁定翻转同步、命中矩形上报、锁定态 Alt 窥视。
//!
//! TS 来源：`overlayFrame.ts` 376–407（`setIgnore` / `syncClickThroughLock`）、607–628（`updateIgnoreAt` /
//! `updateAltTip`），`tauri/api.ts` 595–760（`collectOverlayRects` / `ignoreKey` / `createIgnoreReporter`）。
//!
//! Tauri 宿主按上报的可交互矩形以 60 fps 做命中测试（矩形为空一律穿透），webview 自己的结论 `ignore` 一并报上去。
//! 矩形选择器与 webview 判穿透用的白名单是**同一张表**（`geometry::OVERLAY_IGNORE_CLOSEST_SEL`，锁定态去掉三枚拖柄
//! = `overlay_rect_selector(true)`）：webview 认为「可点」而宿主没收到矩形，点击就会穿到游戏里；反之多出一块黑洞。
//!
//! 上报触发面同 TS（风险 7：不每帧采样，采样会强制布局）：首次 `setIgnore` 起观察 `<html>` 子树的
//! `class` / `style` / `hidden` / `data-locked` 属性与增删节点、`resize`；同一帧合并成一次采样（≥16ms 间隔），
//! 结果与上次相同不发。命中元素**内部**的 style 写入（回合计时器每秒写 `--p`、卡条回填背景图）不挪外框，不触发。
//!
//! 独立面板窗不走穿透：[`install_hit_testing`] 直接返回，`set_ignore` 也早退（TS `ui.soloPanel`）。

use std::cell::RefCell;
use std::time::Duration;

use hm_contract::overlay::{OverlayIgnoreRequest, OverlayRectVM};
use leptos::prelude::*;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Document, Element, MutationObserver, MutationObserverInit, MutationRecord, Node};

use super::ctx::use_overlay;
use super::geometry::{
    js_round, next_ignore_send, overlay_rect_selector, IgnoreSendMemo, OVERLAY_IGNORE_CLOSEST_SEL,
};
use super::layout;

/// 两次上报之间的最小间隔（~60 fps，TS `OVERLAY_RECT_MIN_INTERVAL_MS`）。
const RECT_MIN_INTERVAL_MS: f64 = 16.0;
/// 观察的属性（TS `attributeFilter`）：`data-locked` 翻转时拖柄进出上报集合（D-8），必须重采一次。
const OBSERVED_ATTRS: [&str; 4] = ["class", "style", "hidden", "data-locked"];

/// 穿透：壳根组件里调用一次，启动「指针命中 → setIgnore」与命中矩形上报（矩形集合变化才发 `overlay-set-ignore`）。
///
/// - `locked` = `settings.clickThroughLocked`：首帧（设置到达）与每次翻转时同步一次穿透（TS 每帧
///   `syncClickThroughLock`，按上次已发的锁定值早退，所以只在翻转时真干活）。IR-F-01：首帧必须发一次——宿主对空矩形
///   恒穿透、穿透态 webview 收不到指针事件，只等指针事件就永远等不来。
/// - `peek` = 锁定态按住 Alt 的窥视（`overlay-peek`）：退出时收起 Alt 唤出的说明（TS `handleOverlayPeek` 的
///   `hideTip`；壳的同一处理里还收卡牌大图，重复收起无害）。
pub(crate) fn install_hit_testing(locked: Memo<bool>, peek: RwSignal<bool>) {
    let ctx = use_overlay();
    layout::init(ctx);
    if ctx.solo.is_some() {
        return;
    }
    super::drag::install_pointer_chrome();
    let settings = ctx.frame.settings;
    Effect::new(move |_| {
        let ready = settings.with(Option::is_some);
        let now_locked = locked.get();
        if ready {
            sync_click_through_lock(now_locked);
        }
    });
    Effect::new(move |prev: Option<bool>| {
        let on = peek.get();
        if prev == Some(true) && !on {
            super::tip::hide_tip();
        }
        on
    });
}

/* ───────────────────────── 模块状态 ───────────────────────── */

/// 一次上报的内容（去重键：TS `ignoreKey` = ignore + 全部矩形的整数坐标）。
type RectKey = (bool, Vec<[f64; 4]>);

struct HitState {
    /// 穿透状态去重记忆：clickThroughLocked 翻转时上次已发值失效（O-22）
    memo: IgnoreSendMemo,
    /// 最近一次指针位置：解锁时据此立刻重算穿透，不等下一次移动
    last_pointer: Option<(f64, f64)>,
    /// 上报器：最近一次 `setIgnore` 的结论（缺省穿透）
    ignore: bool,
    last_sent: Option<RectKey>,
    last_sent_at: f64,
    scheduled: bool,
    observing: bool,
}

impl Default for HitState {
    fn default() -> Self {
        Self {
            memo: IgnoreSendMemo::default(),
            last_pointer: None,
            ignore: true,
            last_sent: None,
            last_sent_at: 0.0,
            scheduled: false,
            observing: false,
        }
    }
}

thread_local! {
    static HIT: RefCell<HitState> = RefCell::new(HitState::default());
}

/* ───────────────────────── 纯函数（原生单测） ───────────────────────── */

/// 锁定翻转时该做什么（TS `syncClickThroughLock` 的分支）。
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

/// 一个命中元素的上报矩形（TS `collectOverlayRects`）：零尺寸 = 隐藏（`.hidden` 是 display:none），不占命中面积；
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

/// 上报用的选择器：窗壳 `html[data-locked='true']`（壳每帧写）时去掉拖柄（D-8），否则整张白名单。
fn rect_selector(locked_attr: Option<&str>) -> &'static str {
    overlay_rect_selector(locked_attr == Some("true"))
}

/* ───────────────────────── 穿透判定 ───────────────────────── */

/// TS `setIgnore`：按锁定态与去重记忆决定发不发；要发就交给上报器（矩形一并采）。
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

/// TS `syncClickThroughLock`：穿透锁翻转时立刻按锁定值重发一次，不等下一次鼠标移动才自愈。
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

/// TS `updateIgnoreAt`：指针下的元素在白名单里（`closest`）就不穿透。
pub(super) fn update_ignore_at(x: f64, y: f64) {
    HIT.with_borrow_mut(|h| h.last_pointer = Some((x, y)));
    // elementFromPoint 收 f32（web-sys 签名）；客户区坐标远小于 f32 精度上限
    let (fx, fy) = (x as f32, y as f32);
    let hit = document()
        .and_then(|d| d.element_from_point(fx, fy))
        .is_some_and(|el| matches!(el.closest(OVERLAY_IGNORE_CLOSEST_SEL), Ok(Some(_))));
    set_ignore(!hit);
}

/// 锁定穿透态的「按住 Alt 看解释」（TS `updateAltTip`，D-12）：宿主在按住 Alt 且光标压在面板矩形上时临时取消
/// 穿透，这里才收得到 mousemove；按住 Alt 就是「我现在就要看」，按坐标立即命中带 `data-tip` 的节点（不等 350ms）。
/// 未锁定时不接管（那时 hover 本来就能用，多一条路只会打架）。
pub(super) fn update_alt_tip(alt: bool, x: f64, y: f64) {
    if layout::is_solo() || !layout::locked_now() {
        return;
    }
    if alt {
        let _shown = super::tip::show_tip_at_point(x, y);
    } else {
        super::tip::hide_tip();
    }
}

fn document() -> Option<Document> {
    web_sys::window().and_then(|w| w.document())
}

/* ───────────────────────── 矩形上报器 ───────────────────────── */

/// TS `IgnoreReporter.report`：记下结论，开始观察（幂等），排一次采样。
fn report(ignore: bool) {
    HIT.with_borrow_mut(|h| h.ignore = ignore);
    observe();
    schedule();
}

/// 排一次采样：距上次发送不足 16ms 就等到点，否则下一帧（rAF）；已排的不重复排。
fn schedule() {
    let wait = HIT.with_borrow_mut(|h| {
        if std::mem::replace(&mut h.scheduled, true) {
            return None;
        }
        Some(RECT_MIN_INTERVAL_MS - (js_sys::Date::now() - h.last_sent_at))
    });
    let Some(wait) = wait else {
        return;
    };
    if wait > 0.0 {
        set_timeout(send, Duration::from_millis(wait.ceil() as u64));
    } else {
        request_animation_frame(send);
    }
}

/// 采样并发送（TS `send`）：与上次发送的内容相同就不发（静止时零流量，拖拽时 60 fps 跟手）。
fn send() {
    let rects = collect_rects();
    let key = HIT.with_borrow_mut(|h| {
        h.scheduled = false;
        let key: RectKey = (h.ignore, rects);
        if h.last_sent.as_ref() == Some(&key) {
            return None;
        }
        h.last_sent = Some(key.clone());
        h.last_sent_at = js_sys::Date::now();
        Some(key)
    });
    let Some((ignore, rects)) = key else {
        return;
    };
    let req = OverlayIgnoreRequest {
        ignore,
        rects: rects
            .iter()
            .map(|r| OverlayRectVM {
                x: r[0],
                y: r[1],
                w: r[2],
                h: r[3],
            })
            .collect(),
    };
    super::host::report_ignore(&req);
}

/// TS `collectOverlayRects`：按选择器逐个命中节点取视口矩形（零尺寸跳过）。
fn collect_rects() -> Vec<[f64; 4]> {
    let Some(doc) = document() else {
        return Vec::new();
    };
    let locked_attr = doc
        .document_element()
        .and_then(|root| root.get_attribute("data-locked"));
    let Ok(list) = doc.query_selector_all(rect_selector(locked_attr.as_deref())) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for i in 0..list.length() {
        let Some(el) = list.item(i).and_then(|n| n.dyn_into::<Element>().ok()) else {
            continue;
        };
        let r = el.get_bounding_client_rect();
        if let Some(rect) = rounded_rect(r.left(), r.top(), r.width(), r.height()) {
            out.push(rect);
        }
    }
    out
}

/// TS `observe`：MutationObserver（属性 + 子树）与 `resize`，从第一次 `report()` 起（独立面板窗从不报，不自启）。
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
                leptos::logging::warn!("[hm-ui] 命中矩形观察启动失败：{err:?}");
            }
        }
        // 无 MutationObserver 的宿主：退化为「只在 report() 时采样」
        Err(err) => leptos::logging::warn!("[hm-ui] 命中矩形观察不可用：{err:?}"),
    }
    // 观察器与回调与页面同寿
    cb.forget();
    let _resize = window_event_listener_untyped("resize", |_| schedule());
}

/// TS `onMutations`：只要有一条不是「命中元素内部的 style 写入」就排一次采样。
fn on_mutations(records: &JsValue) {
    let Some(list) = records.dyn_ref::<js_sys::Array>() else {
        schedule();
        return;
    };
    for rec in list.iter() {
        let rec: MutationRecord = rec.unchecked_into();
        let style_only =
            rec.type_() == "attributes" && rec.attribute_name().as_deref() == Some("style");
        if !style_only || rec.target().is_none_or(|t| style_moves_rects(&t)) {
            schedule();
            return;
        }
    }
}

/// 这条 style 变更会不会改动命中矩形（TS `styleMovesRects`，IR2-H-17）：只有命中元素自己、或它的祖先（舞台 / 浮窗
/// 宿主、窗壳 html / body）上的样式写入才可能挪动矩形。拿不准一律按「会」。
fn style_moves_rects(target: &Node) -> bool {
    let Some(el) = target.dyn_ref::<Element>() else {
        return true;
    };
    if let Some(doc) = document() {
        let is_root = doc.document_element().is_some_and(|r| r == *el);
        let is_body = doc
            .body()
            .is_some_and(|b| AsRef::<Element>::as_ref(&b) == el);
        if is_root || is_body {
            return true;
        }
    }
    if el.matches(OVERLAY_IGNORE_CLOSEST_SEL).unwrap_or(true) {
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

    #[test]
    fn lock_sync_follows_ts_branches() {
        let fresh = IgnoreSendMemo::default();
        // 首帧未锁、没有指针位置：记忆作废后报穿透（IR-F-01，必须发一次）
        assert_eq!(lock_sync(&fresh, false, None), LockSync::Recompute(None));
        // 首帧未锁、有指针位置：按它重算
        assert_eq!(
            lock_sync(&fresh, false, Some((10.0, 20.0))),
            LockSync::Recompute(Some((10.0, 20.0)))
        );
        // 锁上：立即穿透
        assert_eq!(lock_sync(&fresh, true, None), LockSync::Ignore);
        // 与上次已发的锁定值相同：早退（TS 每帧调用，只在翻转时干活）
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

    /// 命中矩形选择器与穿透白名单同表（TS overlayRectSel.test）；锁定态只去掉三枚拖柄（D-8）。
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
        assert_eq!(OBSERVED_ATTRS, ["class", "style", "hidden", "data-locked"]);
    }
}
