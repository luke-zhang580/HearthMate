//! 悬浮层拖拽 / 拉伸 / 待回显（WASM 批 4，w4-frame）：TS `overlayFrame.ts` 104–175（`isPointerHeld` /
//! `resolvePendingPos` / 待回显记忆）、409–606（`startDrag` / `bindDrag` / `bindResize` / `commitDrag` /
//! `commitResize` / `migrateLegacyPositions` / `commitPointerOps`）与 630–699 的指针收尾（`bindOverlayPointerChrome`；
//! 其中穿透 / Alt 窥视两条分支调 `hit.rs`）。
//!
//! - **面板**（[`super::layout::bind_panel`] 登记）：标题栏（`.panel-header`，没有就整块）拖动位置、直属
//!   `.resize-grip` 拉伸尺寸。拖动 / 拉伸中位置与尺寸归指针管（UI-04），落位引擎整帧不碰这块节点。
//! - **舞台与遮罩**（[`bind_stage_drag`]）：留牌 / 三选一 / 手牌标记三枚专属拖柄（相对居中缺省记 `center` 锚点），
//!   主播遮罩两片（整块即拖柄，比例键存 0–1 屏幕比例，TS `RATIO_POS_KEYS`）。舞台 / 遮罩的落位由调用方按几何写，
//!   调用方在自己的落位里先问 [`pointer_held`]（拖动中不写）、再过 [`resolve_pending_ratio`]（比例键；松手到回显之间
//!   用提交值，不闪回）。像素键的舞台（留牌 / 手牌标记 / 三选一等）与落位引擎一样走
//!   [`pending_pixel_untracked`]（不订阅，rAF 内用）。
//! - **待回显**（TS `pendingPos` / `pendingSize`，按节点身份记）：`set-setting` 是异步的，松手后的头几帧设置里还是
//!   旧值；写入请求在途时一直保留提交值，回包后才启动 [`PENDING_ECHO_TIMEOUT_MS`] 等待回显；拒写立即让位。
//!   TS 是惰性的（下一帧渲染时才判超时），这里另挂一次定时器在超时后通知订阅方重算（没有新帧也会让位）。
//!
//! 锁定穿透态（D-8 / D-12）不开始拖拽与拉伸。独立面板窗不绑任何拖拽（窗口由 OS / `-webkit-app-region` 拖动）。

use std::cell::{Cell, RefCell};
use std::time::Duration;

use hm_contract::types::{OverlayPixelPos, OverlayRatioPos, OverlaySize};
use leptos::prelude::*;
use serde::Serialize;
use serde_json::{Map, Value};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::{Element, Event, EventTarget, HtmlElement, MouseEvent, Node, PointerEvent};

use super::ctx::{use_overlay, PanelName};
use super::geometry::{
    migrate_overlay_pixel_pos, overlay_anchor_from_pixel, overlay_drag_pos, overlay_resize_width,
    AnchorMode, Xy,
};
use super::layout::{self, Prop, VIEW_MARGIN};

/* ───────────────────────── 常量（TS 同名） ───────────────────────── */

/// 拖拽门槛（IR2-F-14）：按下后任一轴位移 ≥3px 才算拖；不到门槛松手 = 单击，不挪面板、不提交。
pub(crate) const DRAG_THRESHOLD_PX: f64 = 3.0;
/// 回显等待上限：超过即认为主进程没照写（拒写 / 夹取），回到设置值。
pub(crate) const PENDING_ECHO_TIMEOUT_MS: f64 = 1500.0;
/// 拉伸后的宽度区间（TS `overlayResizeWidth` 缺省 `minW` / `maxW`）。
const RESIZE_MIN_W: f64 = 220.0;
const RESIZE_MAX_W: f64 = 420.0;
/// 拉伸的最小高（TS `Math.max(160, …)`）与「动过高度」的门槛（TS `Math.abs(dh) >= 3`）。
const RESIZE_MIN_H: f64 = 160.0;
const RESIZE_H_TOUCH_PX: f64 = 3.0;
/// 比例坐标落盘后的浮点抖动容差（TS `samePoint`）。
const SAME_POINT_EPS: f64 = 1e-6;

/* ───────────────────────── 对外接口 ───────────────────────── */

/// 贴屏舞台 / 遮罩的拖拽键：决定提交写哪一个设置键、按像素 + 锚点还是按 0–1 屏幕比例写。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StageKey {
    /// 留牌贴牌舞台 `#mulligan-stage`（拖柄 `#mulligan-handle`）→ `overlayPosMulligan`
    Mulligan,
    /// 竞技场三选一舞台 `#arena-draft-stage`（拖柄 `#arena-draft-handle`）→ `overlayPosArena`
    Arena,
    /// 对手手牌标记层 `#opp-hand-markers`（拖柄 `#opp-hand-markers-handle`）→ `overlayPosOppHandMarkers`
    OppHandMarkers,
    /// 主播遮罩主贴片 `#streamer-mask`（整块即拖柄）→ `overlayPosStreamerMask`（0–1 比例）
    StreamerMask,
    /// 主播遮罩战棋贴片 `#streamer-mask-bg`（整块即拖柄）→ `overlayPosStreamerMaskBg`（0–1 比例）
    StreamerMaskBg,
}

const STAGE_COUNT: usize = 5;

/// 贴屏舞台（留牌 / 竞技场三选一 / 手牌标记层）与主播遮罩的拖柄：拖动改位置并写回 `key` 对应的设置。
/// 舞台落位本身由调用方按几何算好写 style（拖动中先问 [`pointer_held`]、松手后过 `resolve_pending_*`）。
/// 遮罩没有专属拖柄：`stage` 与 `handle` 传同一个 `NodeRef`。独立面板窗里不绑（TS `bindDrag` 在 solo 早退）。
pub(crate) fn bind_stage_drag(
    key: StageKey,
    stage: NodeRef<leptos::html::Div>,
    handle: NodeRef<leptos::html::Div>,
) {
    let ctx = use_overlay();
    layout::init(ctx);
    if ctx.solo.is_some() {
        return;
    }
    install_pointer_chrome();
    Effect::new(move |_| {
        if let (Some(st), Some(h)) = (stage.get(), handle.get()) {
            attach_stage(
                key,
                st.unchecked_into::<HtmlElement>(),
                h.unchecked_into::<HtmlElement>(),
            );
        }
    });
    on_cleanup(move || detach_stage(key));
}

/// 这块节点正被指针拖着 / 拉着（TS `isPointerHeld`，UI-04）：每帧落位会按设置值重写位置与尺寸，而设置值要等
/// 松手提交、主进程回显之后才更新——拖动中照写就会把它一帧一帧拽回旧位置，所以拖动 / 拉伸中的节点整帧不碰。
/// 在 Effect / Memo 里调用时订阅拖拽纪元（松手、待回显超时后会再通知一次）。
pub(crate) fn pointer_held(el: &Element) -> bool {
    track_epoch();
    held_untracked(el)
}

/// 本帧该用的比例位置（TS `resolvePendingPos` 的比例键版本，主播遮罩用）：有未回显的提交值且设置还没追上 → 用
/// 提交值；设置已回显同值或已超时 → 清掉记忆、用设置值。订阅拖拽纪元（同 [`pointer_held`]）。
pub(crate) fn resolve_pending_ratio(el: &Element, saved: OverlayRatioPos) -> OverlayRatioPos {
    track_epoch();
    match take_pending(el, (saved.x, saved.y), js_sys::Date::now()) {
        Some(p) => OverlayRatioPos { x: p.x, y: p.y },
        None => saved,
    }
}

/// 本帧该用的像素位置（TS `resolvePendingPos` 的像素键版本），不订阅（落位引擎在 rAF 里用：响应式上下文之外读信号，
/// debug 构建会告警）：同 [`resolve_pending_ratio`]；提交值带锚点（D-7），合并口径同 TS `{ ...saved, ...pending }`。
pub(super) fn pending_pixel_untracked(el: &Element, saved: OverlayPixelPos) -> OverlayPixelPos {
    match take_pending(el, (saved.x, saved.y), js_sys::Date::now()) {
        Some(p) => OverlayPixelPos {
            x: p.x,
            y: p.y,
            anchor: p.anchor.or(saved.anchor),
        },
        None => saved,
    }
}

/* ───────────────────────── 拖拽目标 ───────────────────────── */

/// 一次拖拽落在谁身上：决定写哪个设置键、记哪种锚点 / 量纲。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Panel(PanelName),
    Stage(StageKey),
}

impl Target {
    /// 提交时写的位置设置键（TS `DragPosKey`）。
    pub(super) const fn setting_key(self) -> &'static str {
        match self {
            Self::Panel(PanelName::Deck) => "overlayPosDeck",
            Self::Panel(PanelName::Opp) => "overlayPosOpp",
            Self::Panel(PanelName::Bg) => "overlayPosBg",
            Self::Panel(PanelName::Arena) | Self::Stage(StageKey::Arena) => "overlayPosArena",
            Self::Stage(StageKey::Mulligan) => "overlayPosMulligan",
            Self::Stage(StageKey::OppHandMarkers) => "overlayPosOppHandMarkers",
            Self::Stage(StageKey::StreamerMask) => "overlayPosStreamerMask",
            Self::Stage(StageKey::StreamerMaskBg) => "overlayPosStreamerMaskBg",
        }
    }

    /// 比例键（TS `RATIO_POS_KEYS`）：存 0–1 屏幕比例、分辨率无关；其余存像素 + 锚点。
    const fn is_ratio(self) -> bool {
        matches!(
            self,
            Self::Stage(StageKey::StreamerMask | StageKey::StreamerMaskBg)
        )
    }

    /// 提交时记哪种锚点（D-7）：有专属手柄的三类舞台记 `center`，其余（标题栏拖的面板、遮罩）记 `edge`。
    const fn anchor(self) -> AnchorMode {
        match self {
            Self::Stage(StageKey::Mulligan | StageKey::Arena | StageKey::OppHandMarkers) => {
                AnchorMode::Center
            }
            Self::Panel(_) | Self::Stage(StageKey::StreamerMask | StageKey::StreamerMaskBg) => {
                AnchorMode::Edge
            }
        }
    }
}

/// 拉伸写的尺寸键与一并重记的位置键（TS `SIZE_POS_KEY`，D-7）。只有卡组 / 对手面板可拉伸。
const fn size_keys(p: PanelName) -> Option<(&'static str, &'static str)> {
    match p {
        PanelName::Deck => Some(("overlaySizeDeck", "overlayPosDeck")),
        PanelName::Opp => Some(("overlaySizeOpp", "overlayPosOpp")),
        PanelName::Bg | PanelName::Arena => None,
    }
}

const fn stage_index(key: StageKey) -> usize {
    match key {
        StageKey::Mulligan => 0,
        StageKey::Arena => 1,
        StageKey::OppHandMarkers => 2,
        StageKey::StreamerMask => 3,
        StageKey::StreamerMaskBg => 4,
    }
}

/* ───────────────────────── 模块状态 ───────────────────────── */

#[derive(Clone)]
struct DragOp {
    target: Target,
    el: HtmlElement,
    capture: Element,
    pointer_id: i32,
    dx: f64,
    dy: f64,
    start_x: f64,
    start_y: f64,
    moved: bool,
}

#[derive(Clone)]
struct ResizeOp {
    panel: PanelName,
    el: HtmlElement,
    capture: Element,
    pointer_id: i32,
    start_x: f64,
    start_y: f64,
    start_w: f64,
    start_h: f64,
    h_touched: bool,
    fixed_h: bool,
}

/// 已提交、尚未回显的位置（比例键也存这里，`anchor` 为 None）。
struct PendingPos {
    el: Element,
    key: &'static str,
    request: u64,
    value: OverlayPixelPos,
    at: f64,
}

struct PendingSize {
    el: Element,
    key: &'static str,
    request: u64,
    w: f64,
    h: f64,
    at: f64,
}

struct StageSlot {
    el: HtmlElement,
    handle: HtmlElement,
}

#[derive(Default)]
struct DragState {
    request: u64,
    drag: Option<DragOp>,
    resize: Option<ResizeOp>,
    pending_pos: Vec<PendingPos>,
    pending_size: Vec<PendingSize>,
    /// 本会话已迁移（或已被用户拖过）的像素位置键（TS `migratedPosKeys`，D-7）
    migrated: Vec<&'static str>,
    stages: [Option<StageSlot>; STAGE_COUNT],
    /// 待回显超时定时器已挂
    expiry_armed: bool,
}

thread_local! {
    static DRAG: RefCell<DragState> = RefCell::new(DragState::default());
    /// 拖拽纪元：松手提交、待回显超时时 +1（舞台 / 遮罩 / 面板的落位订阅它重算）
    static EPOCH: ArcRwSignal<u64> = ArcRwSignal::new(0);
    /// document 级指针监听已挂（页面生命期内一次）
    static CHROME: Cell<bool> = const { Cell::new(false) };
}

/// 订阅拖拽纪元（落位 Effect 里调）。
pub(super) fn track_epoch() {
    EPOCH.with(|e| e.track());
}

/// 拖拽纪元的当前值（读值即订阅；跟帧 Effect 的早退键，ovl-early）。
pub(super) fn epoch() -> u64 {
    EPOCH.with(|e| e.get())
}

fn touch_epoch() {
    EPOCH.with(|e| e.update(|n| *n = n.wrapping_add(1)));
}

/// 不订阅的 [`pointer_held`]（落位引擎在 rAF 里用）。
pub(super) fn held_untracked(el: &Element) -> bool {
    DRAG.with_borrow(|d| {
        let is = |e: &HtmlElement| AsRef::<Element>::as_ref(e) == el;
        d.drag.as_ref().is_some_and(|o| is(&o.el)) || d.resize.as_ref().is_some_and(|o| is(&o.el))
    })
}

fn has_pending_pos(el: &Element) -> bool {
    DRAG.with_borrow(|d| d.pending_pos.iter().any(|p| p.el == *el))
}

/// 已登记的舞台节点（留牌期让位、旧位置迁移用）。
pub(super) fn stage_el(key: StageKey) -> Option<HtmlElement> {
    DRAG.with_borrow(|d| d.stages[stage_index(key)].as_ref().map(|s| s.el.clone()))
}

/// 拉伸刚提交、尚未回显的宽（TS `pendingSize.get(panel)?.value.w`，不判超时，同 TS `positionPanel`）。
pub(super) fn pending_size_w(el: &Element) -> Option<f64> {
    DRAG.with_borrow(|d| d.pending_size.iter().find(|p| p.el == *el).map(|p| p.w))
}

/// 本帧该用的尺寸（TS `resolvePendingSize`）：设置已回显同值或超时 → 清掉、用设置值。
pub(super) fn resolve_pending_size(el: &Element, saved: &OverlaySize) -> (f64, f64) {
    let now = js_sys::Date::now();
    DRAG.with_borrow_mut(|d| {
        let Some(i) = d.pending_size.iter().position(|p| p.el == *el) else {
            return (saved.w, saved.h);
        };
        let p = &d.pending_size[i];
        if (saved.w == p.w && saved.h == p.h) || pending_expired(p.at, now) {
            d.pending_size.swap_remove(i);
            return (saved.w, saved.h);
        }
        (p.w, p.h)
    })
}

/// 取一条仍有效的待回显位置；回显同值或超时的就地清掉（TS `resolvePendingPos` 的判定）。
fn take_pending(el: &Element, saved: (f64, f64), now: f64) -> Option<OverlayPixelPos> {
    DRAG.with_borrow_mut(|d| {
        let i = d.pending_pos.iter().position(|p| p.el == *el)?;
        let p = &d.pending_pos[i];
        if !pending_alive((p.value.x, p.value.y), Some(saved), p.at, now) {
            d.pending_pos.swap_remove(i);
            return None;
        }
        Some(p.value.clone())
    })
}

fn remember_pos(el: &Element, key: &'static str, value: OverlayPixelPos, now: f64) {
    DRAG.with_borrow_mut(|d| {
        d.pending_pos.retain(|p| p.el != *el);
        d.pending_pos.push(PendingPos {
            el: el.clone(),
            key,
            request: 0,
            value,
            at: now,
        });
    });
}

fn remember_size(el: &Element, key: &'static str, w: f64, h: f64, now: f64) {
    DRAG.with_borrow_mut(|d| {
        d.pending_size.retain(|p| p.el != *el);
        d.pending_size.push(PendingSize {
            el: el.clone(),
            key,
            request: 0,
            w,
            h,
            at: now,
        });
    });
}

fn mark_migrated(key: &'static str) {
    DRAG.with_borrow_mut(|d| {
        if !d.migrated.contains(&key) {
            d.migrated.push(key);
        }
    });
}

/// 提交后挂一次超时通知：到点清掉已超时的待回显并让订阅方重算；还有没到点的就再挂一次。
fn arm_expiry() {
    if DRAG.with_borrow_mut(|d| std::mem::replace(&mut d.expiry_armed, true)) {
        return;
    }
    // 多等 20ms：到点时 `now - at` 一定已 > 上限（TS 判据是严格大于）
    set_timeout(
        on_expiry,
        Duration::from_millis(PENDING_ECHO_TIMEOUT_MS as u64 + 20),
    );
}

fn on_expiry() {
    let now = js_sys::Date::now();
    let remaining = DRAG.with_borrow_mut(|d| {
        d.expiry_armed = false;
        d.pending_pos.retain(|p| !pending_expired(p.at, now));
        d.pending_size.retain(|p| !pending_expired(p.at, now));
        d.pending_pos.iter().any(|p| p.at.is_finite())
            || d.pending_size.iter().any(|p| p.at.is_finite())
    });
    touch_epoch();
    if remaining {
        arm_expiry();
    }
}

/* ───────────────────────── 纯函数（原生单测） ───────────────────────── */

/// TS `samePoint`：1e-6 以内算同值（比例坐标落盘后的浮点抖动；像素坐标是整数，不受影响）。
fn same_point(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < SAME_POINT_EPS && (a.1 - b.1).abs() < SAME_POINT_EPS
}

/// 超过回显等待上限（TS `Date.now() - p.at > PENDING_ECHO_TIMEOUT_MS`）。
fn pending_expired(at: f64, now: f64) -> bool {
    now - at > PENDING_ECHO_TIMEOUT_MS
}

/// 待回显的提交值本帧还该不该压着设置值：设置已回显同值、或已超时 → 让位。
fn pending_alive(pending: (f64, f64), saved: Option<(f64, f64)>, at: f64, now: f64) -> bool {
    let echoed = saved.is_some_and(|s| same_point(s, pending));
    !echoed && !pending_expired(at, now)
}

/// 位移到了拖拽门槛（IR2-F-14）：任一轴 ≥3px。
fn past_threshold(start: (f64, f64), now: (f64, f64)) -> bool {
    (now.0 - start.0).abs() >= DRAG_THRESHOLD_PX || (now.1 - start.1).abs() >= DRAG_THRESHOLD_PX
}

/// 遮罩提交的屏幕比例（TS `Math.max(0, Math.min(1, offset / Math.max(1, inner)))`）。
fn ratio_of(offset: f64, inner: f64) -> f64 {
    (offset / inner.max(1.0)).clamp(0.0, 1.0)
}

/// 拉伸跟手的高（TS `Math.max(160, Math.min(startH + dh, maxH))`）。
fn resize_height(start_h: f64, dh: f64, max_h: f64) -> f64 {
    (start_h + dh).min(max_h).max(RESIZE_MIN_H)
}

/// 拉伸提交的高（TS `hTouched ? Math.max(160, el.offsetHeight) : (prev?.h ?? -1)`）。
fn committed_height(h_touched: bool, offset_h: f64, prev_h: Option<f64>) -> f64 {
    if h_touched {
        offset_h.max(RESIZE_MIN_H)
    } else {
        prev_h.unwrap_or(-1.0)
    }
}

/// 元素此刻位置的「像素 + 锚点」（TS `anchoredPos`，D-7）：像素照写给旧构建（R2 双向），锚点给本版落位。
fn anchored(px: Xy, width: f64, vw: f64, vh: f64, mode: AnchorMode) -> OverlayPixelPos {
    OverlayPixelPos {
        x: px.x,
        y: px.y,
        anchor: Some(overlay_anchor_from_pixel(px, width, vw, vh, mode)),
    }
}

/// 一条旧像素位置迁移任务（TS `LegacyPosJob`）：键、它落位的元素（没登记 = 本窗口没有这个宿主，不迁）、屏上实际宽、锚点口径。
pub(super) struct LegacyJob<'a> {
    pub(super) target: Target,
    pub(super) el: Option<HtmlElement>,
    pub(super) pos: &'a OverlayPixelPos,
    pub(super) width: f64,
    pub(super) mode: AnchorMode,
}

/// [`legacy_patch`] 的一项：`busy` = 正被拖着 / 刚提交还没回显（那一帧的设置还是旧的）。
struct LegacyView<'a> {
    key: &'static str,
    pos: &'a OverlayPixelPos,
    width: f64,
    mode: AnchorMode,
    busy: bool,
}

/// 旧版绝对像素 → 锚边 + 比例的一次性迁移（TS `migrateLegacyPositions` 的判定；单键判定在 `migrate_overlay_pixel_pos`）：
/// 每键每会话至多一次；回写的对象里原 `x` / `y` 照留。
fn legacy_patch(
    jobs: &[LegacyView<'_>],
    migrated: &mut Vec<&'static str>,
    vw: f64,
    vh: f64,
) -> Vec<(&'static str, OverlayPixelPos)> {
    let mut out = Vec::new();
    for job in jobs {
        if migrated.contains(&job.key) || job.busy {
            continue;
        }
        let Some(next) =
            migrate_overlay_pixel_pos(Some(job.pos), job.width, vw, vh, job.mode, VIEW_MARGIN)
        else {
            continue;
        };
        migrated.push(job.key);
        out.push((job.key, next));
    }
    out
}

/* ───────────────────────── 设置写回 ───────────────────────── */

fn patch_insert(patch: &mut Map<String, Value>, key: &str, value: &impl Serialize) {
    match serde_json::to_value(value) {
        Ok(v) => {
            patch.insert(key.to_owned(), v);
        }
        Err(err) => leptos::logging::warn!("[hm-ui] 悬浮层位置序列化失败（{key}）：{err}"),
    }
}

fn send_patch(patch: Map<String, Value>) {
    if patch.is_empty() {
        return;
    }
    // IPC 排队、设置锁与建帧都可能超过 1.5 秒。未收到写入结果前不能把旧设置当成拒写。
    let request = DRAG.with_borrow_mut(|d| {
        d.request += 1;
        for p in &mut d.pending_pos {
            if patch.contains_key(p.key) {
                p.request = d.request;
                p.at = f64::INFINITY;
            }
        }
        for p in &mut d.pending_size {
            if patch.contains_key(p.key) {
                p.request = d.request;
                p.at = f64::INFINITY;
            }
        }
        d.request
    });
    leptos::task::spawn_local(async move {
        let accepted = super::host::set_setting_accepted(patch).await;
        let now = js_sys::Date::now();
        DRAG.with_borrow_mut(|d| {
            d.pending_pos.retain_mut(|p| {
                if p.request != request {
                    return true;
                }
                p.at = now;
                accepted
            });
            d.pending_size.retain_mut(|p| {
                if p.request != request {
                    return true;
                }
                p.at = now;
                accepted
            });
        });
        arm_expiry();
        touch_epoch();
    });
}

/// 旧位置迁移（落位引擎在客户区可信时每轮调一次）。
pub(super) fn migrate_legacy(jobs: &[LegacyJob<'_>], vw: f64, vh: f64) {
    let views: Vec<LegacyView<'_>> = jobs
        .iter()
        .filter_map(|j| {
            let el: &Element = j.el.as_ref()?.as_ref();
            Some(LegacyView {
                key: j.target.setting_key(),
                pos: j.pos,
                width: j.width,
                mode: j.mode,
                busy: held_untracked(el) || has_pending_pos(el),
            })
        })
        .collect();
    let next = DRAG.with_borrow_mut(|d| legacy_patch(&views, &mut d.migrated, vw, vh));
    if next.is_empty() {
        return;
    }
    let mut patch = Map::new();
    for (key, pos) in &next {
        patch_insert(&mut patch, key, pos);
    }
    send_patch(patch);
}

/* ───────────────────────── 绑定 ───────────────────────── */

/// 面板根节点的指针入口（TS `bindDrag(panel, key)` + `bindResize(panel, key)`；落位引擎登记新节点时调）：
/// 按下点在直属 `.resize-grip` 里 → 拉伸；在 `.panel-header` 里（工具条 `.panel-tools` 除外，TS 那里
/// `stopPropagation`）→ 拖动；面板没有标题栏时整块可拖。
pub(super) fn bind_panel_pointer(p: PanelName, el: &HtmlElement, resizable: bool) {
    install_pointer_chrome();
    let panel = el.clone();
    let cb = Closure::<dyn FnMut(Event)>::new(move |ev: Event| {
        on_panel_pointerdown(p, &panel, resizable, &ev);
    });
    add_listener(el, "pointerdown", &cb);
    // 面板节点常驻 DOM（只切 hidden），回调与节点同寿
    cb.forget();
}

fn attach_stage(key: StageKey, el: HtmlElement, handle: HtmlElement) {
    let fresh = DRAG.with_borrow_mut(|d| {
        let slot = &mut d.stages[stage_index(key)];
        if slot
            .as_ref()
            .is_some_and(|s| s.el == el && s.handle == handle)
        {
            return false;
        }
        *slot = Some(StageSlot {
            el: el.clone(),
            handle: handle.clone(),
        });
        true
    });
    if !fresh {
        return;
    }
    let (stage, grip) = (el, handle.clone());
    let cb = Closure::<dyn FnMut(Event)>::new(move |ev: Event| {
        on_stage_pointerdown(key, &stage, &grip, &ev);
    });
    add_listener(&handle, "pointerdown", &cb);
    cb.forget();
}

fn detach_stage(key: StageKey) {
    DRAG.with_borrow_mut(|d| d.stages[stage_index(key)] = None);
}

fn add_listener(target: &EventTarget, name: &str, cb: &Closure<dyn FnMut(Event)>) {
    if let Err(err) = target.add_event_listener_with_callback(name, cb.as_ref().unchecked_ref()) {
        leptos::logging::warn!("[hm-ui] 悬浮层 {name} 监听失败：{err:?}");
    }
}

fn closest(el: &Element, sel: &str) -> Option<Element> {
    el.closest(sel).ok().flatten()
}

/// `outer.contains(inner)`（`Node::contains` 收 `Option<&Node>`，`Option` 里不做解引用强转）。
fn contains(outer: &Element, inner: &Element) -> bool {
    let node: &Node = inner.as_ref();
    outer.contains(Some(node))
}

fn on_panel_pointerdown(p: PanelName, panel: &HtmlElement, resizable: bool, ev: &Event) {
    let Some(pe) = ev.dyn_ref::<PointerEvent>() else {
        return;
    };
    // 锁定穿透态（D-8 / D-12）：按住 Alt 落到面板上是看说明 / 滚列表，不是校准
    if pe.button() != 0 || layout::locked_now() {
        return;
    }
    let Some(target) = ev.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
        return;
    };
    let root: &Element = panel.as_ref();
    if resizable && size_keys(p).is_some() {
        let grip = closest(&target, ".resize-grip")
            .filter(|g| g.parent_element().is_some_and(|parent| parent == *root));
        if let Some(grip) = grip {
            ev.prevent_default();
            ev.stop_propagation();
            start_resize(p, panel, grip, pe);
            return;
        }
    }
    // 默认用标题栏作把手（TS `panel.querySelector('.panel-header') ?? panel`）
    let handle = match panel.query_selector(".panel-header").ok().flatten() {
        Some(_) => {
            let Some(header) = closest(&target, ".panel-header").filter(|h| contains(root, h))
            else {
                return;
            };
            // 工具条落在标题栏内：按下按钮不能顺带开始拖面板
            if closest(&target, ".panel-tools").is_some_and(|bar| contains(&header, &bar)) {
                return;
            }
            header
        }
        None => root.clone(),
    };
    ev.prevent_default();
    start_drag(Target::Panel(p), panel, handle, pe);
}

fn on_stage_pointerdown(key: StageKey, stage: &HtmlElement, handle: &HtmlElement, ev: &Event) {
    let Some(pe) = ev.dyn_ref::<PointerEvent>() else {
        return;
    };
    if pe.button() != 0 || layout::locked_now() {
        return;
    }
    ev.prevent_default();
    let capture: &Element = handle.as_ref();
    start_drag(Target::Stage(key), stage, capture.clone(), pe);
}

/// 以指针捕获开始拖拽（TS `startDrag`）：指针移出窗口仍持续收到 move / up，不会卡在拖拽态。
fn start_drag(target: Target, el: &HtmlElement, capture: Element, pe: &PointerEvent) {
    // 捕获失败（指针已失效等）退化为无捕获拖拽，仍有 buttons 自愈兜底
    let _captured = capture.set_pointer_capture(pe.pointer_id());
    // 拖动中画出避让区（UX-1，CSS html[data-dragging]）：校准就发生在这一刻
    set_dragging(true);
    let (x, y) = (f64::from(pe.client_x()), f64::from(pe.client_y()));
    let op = DragOp {
        target,
        el: el.clone(),
        capture,
        pointer_id: pe.pointer_id(),
        dx: x - f64::from(el.offset_left()),
        dy: y - f64::from(el.offset_top()),
        start_x: x,
        start_y: y,
        moved: false,
    };
    DRAG.with_borrow_mut(|d| d.drag = Some(op));
    if let Target::Panel(p) = target {
        layout::set_pointer_op(Some(p));
    }
}

/// TS `bindResize` 的 pointerdown 体。
fn start_resize(p: PanelName, el: &HtmlElement, grip: Element, pe: &PointerEvent) {
    let _captured = grip.set_pointer_capture(pe.pointer_id());
    set_dragging(true);
    let fixed_h = el
        .style()
        .get_property_value("height")
        .is_ok_and(|v| !v.is_empty());
    let op = ResizeOp {
        panel: p,
        el: el.clone(),
        capture: grip,
        pointer_id: pe.pointer_id(),
        start_x: f64::from(pe.client_x()),
        start_y: f64::from(pe.client_y()),
        start_w: f64::from(el.offset_width()),
        start_h: f64::from(el.offset_height()),
        h_touched: false,
        fixed_h,
    };
    DRAG.with_borrow_mut(|d| d.resize = Some(op));
    layout::set_pointer_op(Some(p));
}

fn set_dragging(on: bool) {
    let Some(root) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element())
    else {
        return;
    };
    let res = if on {
        root.set_attribute("data-dragging", "true")
    } else {
        root.remove_attribute("data-dragging")
    };
    if let Err(err) = res {
        leptos::logging::warn!("[hm-ui] data-dragging 写入失败：{err:?}");
    }
}

/* ───────────────────────── document 级指针收尾 ───────────────────────── */

/// 挂 document 级指针监听（TS `bindOverlayPointerChrome`；页面生命期内一次）：拖拽 / 拉伸跟手、丢 up 自愈、
/// 统一提交；不在拖的时候按指针算穿透（`hit.rs`）与锁定态 Alt 窥视。独立面板窗不挂（那里不拖、不穿透）。
pub(super) fn install_pointer_chrome() {
    if CHROME.replace(true) {
        return;
    }
    let Some(win) = web_sys::window() else {
        return;
    };
    let Some(doc) = win.document() else {
        return;
    };
    listen(&doc, "pointermove", on_pointermove);
    // 兜底：仅收到转发 mouse-move 的穿透场景下，穿透开关仍能切换（setIgnore 幂等去重）
    listen(&doc, "mousemove", on_mousemove);
    // up / cancel / 窗口失焦：统一提交，杜绝拖拽态残留
    listen(&doc, "pointerup", on_release);
    listen(&doc, "pointercancel", on_release);
    listen(&doc, "mouseup", on_release);
    listen(&win, "blur", on_release);
    listen(&doc, "mouseleave", on_mouseleave);
}

fn listen(target: &EventTarget, name: &str, handler: fn(&Event)) {
    let cb = Closure::<dyn FnMut(Event)>::new(move |ev: Event| handler(&ev));
    add_listener(target, name, &cb);
    cb.forget();
}

fn pointer_ops_active() -> (bool, bool) {
    DRAG.with_borrow(|d| (d.drag.is_some(), d.resize.is_some()))
}

fn on_pointermove(ev: &Event) {
    let Some(me) = ev.dyn_ref::<MouseEvent>() else {
        return;
    };
    let (x, y) = (f64::from(me.client_x()), f64::from(me.client_y()));
    let (dragging, resizing) = pointer_ops_active();
    // 左键已松开却仍处于拖拽态（如出窗时丢了 up 事件）：就地提交，面板不再黏住指针
    if (dragging || resizing) && (me.buttons() & 1) == 0 {
        commit_pointer_ops();
        return;
    }
    if dragging {
        drag_move(x, y);
        return;
    }
    if resizing {
        resize_move(x, y);
        return;
    }
    super::hit::update_ignore_at(x, y);
    super::hit::update_alt_tip(me.alt_key(), x, y);
}

fn on_mousemove(ev: &Event) {
    let Some(me) = ev.dyn_ref::<MouseEvent>() else {
        return;
    };
    if pointer_ops_active() != (false, false) {
        return;
    }
    let (x, y) = (f64::from(me.client_x()), f64::from(me.client_y()));
    super::hit::update_ignore_at(x, y);
    super::hit::update_alt_tip(me.alt_key(), x, y);
}

fn on_release(_ev: &Event) {
    commit_pointer_ops();
}

fn on_mouseleave(ev: &Event) {
    let buttons = ev.dyn_ref::<MouseEvent>().map_or(0, MouseEvent::buttons);
    // 按住左键出窗时指针捕获仍在跟踪，不提交；松开状态下出窗才收尾并恢复穿透
    if (buttons & 1) == 0 {
        commit_pointer_ops();
    }
    if pointer_ops_active() == (false, false) {
        super::hit::set_ignore(true);
    }
}

fn drag_move(x: f64, y: f64) {
    let step = DRAG.with_borrow_mut(|d| {
        let op = d.drag.as_mut()?;
        if !op.moved {
            // 门槛以内不挪面板：单击不抖、也不留 1–2px 的偏移等下一帧才被设置值拽回
            if !past_threshold((op.start_x, op.start_y), (x, y)) {
                return None;
            }
            op.moved = true;
        }
        Some((op.target, op.el.clone(), op.dx, op.dy))
    });
    let Some((target, el, dx, dy)) = step else {
        return;
    };
    let (vw, vh) = layout::inner_size();
    let pos = overlay_drag_pos(x, y, dx, dy, vw, vh, VIEW_MARGIN);
    let (left, top) = (layout::px(pos.x), layout::px(pos.y));
    match target {
        // 面板经落位引擎的写入口（缓存与 DOM 一致）
        Target::Panel(p) => {
            layout::put(p, Prop::Left, &left);
            layout::put(p, Prop::Top, &top);
        }
        Target::Stage(_) => {
            layout::write_style(&el, "left", &left);
            layout::write_style(&el, "top", &top);
        }
    }
}

fn resize_move(x: f64, y: f64) {
    let Some(op) = DRAG.with_borrow(|d| d.resize.clone()) else {
        return;
    };
    let scale = layout::panel_scale();
    let dw = (x - op.start_x) / scale;
    let dh = (y - op.start_y) / scale;
    let w = overlay_resize_width(op.start_w, dw, RESIZE_MIN_W, RESIZE_MAX_W);
    layout::put(op.panel, Prop::Width, &layout::px(w));
    let touched = op.h_touched || dh.abs() >= RESIZE_H_TOUCH_PX;
    if touched && !op.h_touched {
        DRAG.with_borrow_mut(|d| {
            if let Some(r) = d.resize.as_mut() {
                r.h_touched = true;
            }
        });
    }
    if touched {
        let (_, vh) = layout::inner_size();
        let max_h = (vh - f64::from(op.el.offset_top())) / scale;
        let h = resize_height(op.start_h, dh, max_h);
        layout::put(op.panel, Prop::Height, &layout::px(h));
        layout::put(op.panel, Prop::MaxHeight, "none");
    }
    // 固定高度下拖拽时实时缩放内容，跟手
    if touched || op.fixed_h {
        layout::fit_panel_zoom_now(op.panel);
    }
}

/// 拖动 / 拉伸收尾（TS `commitPointerOps`）：pointerup / cancel / blur / 丢 up 的自愈路径统一走这里，幂等。
fn commit_pointer_ops() {
    commit_drag();
    commit_resize();
    // 避让区跟着收起（幂等，没在拖也照删）
    set_dragging(false);
}

fn commit_drag() {
    let Some(op) = DRAG.with_borrow_mut(|d| d.drag.take()) else {
        return;
    };
    let _released = op.capture.release_pointer_capture(op.pointer_id);
    if let Target::Panel(_) = op.target {
        layout::set_pointer_op(None);
    }
    // 单击（位移不到门槛）：没挪过，什么都不写（IR2-F-14）。但仍涨拖拽纪元：按住期间落位 / 遮罩的跟帧 Effect 因
    // `held_untracked` / `pointer_held` 跳过了写位置，ovl-early 后同内容帧不再重排，松手要靠纪元把那一拍补回来（work-fe 预审 P3）
    if !op.moved {
        touch_epoch();
        return;
    }
    let (vw, vh) = layout::inner_size();
    let now = js_sys::Date::now();
    let key = op.target.setting_key();
    let node: &Element = op.el.as_ref();
    let mut patch = Map::new();
    if op.target.is_ratio() {
        // 主播遮罩按屏幕比例（0–1）记忆，分辨率无关（量纲由类型区分，O-12）
        let ratio = OverlayRatioPos {
            x: ratio_of(f64::from(op.el.offset_left()), vw),
            y: ratio_of(f64::from(op.el.offset_top()), vh),
        };
        remember_pos(
            node,
            key,
            OverlayPixelPos {
                x: ratio.x,
                y: ratio.y,
                anchor: None,
            },
            now,
        );
        patch_insert(&mut patch, key, &ratio);
    } else {
        // 像素位置键：像素 + 锚边比例一起写（D-7）；拖过的键不再参与旧像素迁移
        let px = Xy {
            x: f64::from(op.el.offset_left()),
            y: f64::from(op.el.offset_top()),
        };
        let mode = op.target.anchor();
        let ow = f64::from(op.el.offset_width());
        // 屏上实际宽：面板 = offsetWidth × 实际缩放；舞台不缩放，就是自身宽
        let width = if mode == AnchorMode::Center {
            ow
        } else {
            ow * layout::panel_scale()
        };
        let pos = anchored(px, width, vw, vh, mode);
        mark_migrated(key);
        remember_pos(node, key, pos.clone(), now);
        patch_insert(&mut patch, key, &pos);
    }
    send_patch(patch);
    arm_expiry();
    touch_epoch();
}

fn commit_resize() {
    let Some(op) = DRAG.with_borrow_mut(|d| d.resize.take()) else {
        return;
    };
    let _released = op.capture.release_pointer_capture(op.pointer_id);
    layout::set_pointer_op(None);
    let Some((size_key, pos_key)) = size_keys(op.panel) else {
        return;
    };
    let (vw, vh) = layout::inner_size();
    let now = js_sys::Date::now();
    let w = overlay_resize_width(
        f64::from(op.el.offset_width()),
        0.0,
        RESIZE_MIN_W,
        RESIZE_MAX_W,
    );
    let prev_h = layout::saved_size(op.panel).map(|s| s.h);
    let h = committed_height(op.h_touched, f64::from(op.el.offset_height()), prev_h);
    // 位置按新宽重记锚点（D-7）：贴右的面板拉宽后若只改宽不改锚点，下一帧右缘回到旧锚点、整块往左一跳
    let px = Xy {
        x: f64::from(op.el.offset_left()),
        y: f64::from(op.el.offset_top()),
    };
    let pos = anchored(px, w * layout::panel_scale(), vw, vh, AnchorMode::Edge);
    let node: &Element = op.el.as_ref();
    mark_migrated(pos_key);
    remember_size(node, size_key, w, h, now);
    remember_pos(node, pos_key, pos.clone(), now);
    let mut patch = Map::new();
    patch_insert(&mut patch, size_key, &OverlaySize { w, h });
    patch_insert(&mut patch, pos_key, &pos);
    send_patch(patch);
    arm_expiry();
    touch_epoch();
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_contract::types::{OverlayAnchor, OverlayAnchorEdge};

    #[test]
    fn drag_threshold_is_three_px_on_either_axis() {
        // overlayFrameDom「IR2-F-14」：手抖 2px 不算拖，10px 算
        assert!(!past_threshold((1700.0, 122.0), (1702.0, 123.0)));
        assert!(past_threshold((1700.0, 122.0), (1690.0, 122.0)));
        assert!(past_threshold((0.0, 0.0), (0.0, -3.0)));
        assert!(!past_threshold((0.0, 0.0), (2.9, 2.9)));
    }

    #[test]
    fn pending_value_yields_on_echo_or_timeout() {
        let at = 1_000.0;
        // 回显到达之前：压着
        assert!(pending_alive(
            (400.0, 300.0),
            Some((100.0, 100.0)),
            at,
            at + 10.0
        ));
        // 回显同值：让位（overlayFrameDom 首条末尾）
        assert!(!pending_alive(
            (400.0, 300.0),
            Some((400.0, 300.0)),
            at,
            at + 10.0
        ));
        // 比例坐标的浮点抖动 1e-6 以内算同值
        assert!(!pending_alive(
            (0.25, 0.5),
            Some((0.250_000_5, 0.5)),
            at,
            at
        ));
        // 超时：让位（overlayFrameDom 第二条）；恰好 1500 仍压着（严格大于）
        assert!(pending_alive(
            (400.0, 300.0),
            Some((100.0, 100.0)),
            at,
            at + PENDING_ECHO_TIMEOUT_MS
        ));
        assert!(!pending_alive(
            (400.0, 300.0),
            Some((100.0, 100.0)),
            at,
            at + PENDING_ECHO_TIMEOUT_MS + 1.0
        ));
        assert!(pending_alive((1.0, 1.0), None, at, at));
        // 请求尚未落定（IPC / 设置锁繁忙），不能按松手时间过早回到旧位置。
        assert!(pending_alive(
            (400.0, 300.0),
            Some((100.0, 100.0)),
            f64::INFINITY,
            at + 60_000.0
        ));
    }

    /// overlayFrameDom 首条：拖到 (400, 300)、屏上宽 280 → 像素照写 + 贴左锚点 0.20833 / 0.27778。
    #[test]
    fn drag_commit_writes_pixel_and_anchor() {
        let pos = anchored(
            Xy { x: 400.0, y: 300.0 },
            280.0,
            1920.0,
            1080.0,
            AnchorMode::Edge,
        );
        assert_eq!(
            pos,
            OverlayPixelPos {
                x: 400.0,
                y: 300.0,
                anchor: Some(OverlayAnchor {
                    h: OverlayAnchorEdge::Left,
                    x: 0.20833,
                    y: 0.27778,
                }),
            }
        );
    }

    /// overlayFrameDom「D-7：旧像素位置迁移一次」：只有旧像素那一项要写；哨兵与已有锚点的不动；每键每会话至多一次。
    #[test]
    fn legacy_positions_migrate_once_per_key() {
        let deck = OverlayPixelPos {
            x: 1600.0,
            y: 120.0,
            anchor: None,
        };
        let opp = OverlayPixelPos {
            x: -1.0,
            y: -1.0,
            anchor: None,
        };
        let bg = OverlayPixelPos {
            x: 30.0,
            y: 100.0,
            anchor: Some(OverlayAnchor {
                h: OverlayAnchorEdge::Left,
                x: 0.01563,
                y: 0.09259,
            }),
        };
        let view = |key, pos, busy| LegacyView {
            key,
            pos,
            width: 280.0,
            mode: AnchorMode::Edge,
            busy,
        };
        let jobs = [
            view("overlayPosDeck", &deck, false),
            view("overlayPosOpp", &opp, false),
            view("overlayPosBg", &bg, false),
        ];
        let mut migrated = Vec::new();
        let out = legacy_patch(&jobs, &mut migrated, 1920.0, 1080.0);
        assert_eq!(
            out,
            vec![(
                "overlayPosDeck",
                OverlayPixelPos {
                    x: 1600.0,
                    y: 120.0,
                    anchor: Some(OverlayAnchor {
                        h: OverlayAnchorEdge::Right,
                        x: 0.02083,
                        y: 0.11111,
                    }),
                }
            )]
        );
        assert!(legacy_patch(&jobs, &mut migrated, 1920.0, 1080.0).is_empty());
        // 正被拖着 / 待回显的不迁，也不记账（下一轮还能迁）
        let mut fresh = Vec::new();
        let busy = [view("overlayPosDeck", &deck, true)];
        assert!(legacy_patch(&busy, &mut fresh, 1920.0, 1080.0).is_empty());
        assert!(fresh.is_empty());
    }

    #[test]
    fn mask_ratio_is_clamped_screen_fraction() {
        assert!((ratio_of(480.0, 1920.0) - 0.25).abs() < 1e-12);
        assert_eq!(ratio_of(-5.0, 1920.0), 0.0);
        assert_eq!(ratio_of(5000.0, 1920.0), 1.0);
        // 客户区为 0 时按 1 除，不出 NaN / ∞
        assert_eq!(ratio_of(0.0, 0.0), 0.0);
    }

    #[test]
    fn resize_height_rules() {
        assert_eq!(resize_height(300.0, 50.0, 1000.0), 350.0);
        assert_eq!(resize_height(300.0, 900.0, 1000.0), 1000.0);
        assert_eq!(resize_height(300.0, -250.0, 1000.0), RESIZE_MIN_H);
        assert_eq!(committed_height(true, 120.0, Some(400.0)), RESIZE_MIN_H);
        assert_eq!(committed_height(true, 420.0, Some(400.0)), 420.0);
        assert_eq!(committed_height(false, 420.0, Some(400.0)), 400.0);
        assert_eq!(committed_height(false, 420.0, None), -1.0);
    }

    #[test]
    fn drag_targets_map_to_ts_setting_keys() {
        let cases = [
            (
                Target::Panel(PanelName::Deck),
                "overlayPosDeck",
                false,
                AnchorMode::Edge,
            ),
            (
                Target::Panel(PanelName::Opp),
                "overlayPosOpp",
                false,
                AnchorMode::Edge,
            ),
            (
                Target::Panel(PanelName::Bg),
                "overlayPosBg",
                false,
                AnchorMode::Edge,
            ),
            (
                Target::Panel(PanelName::Arena),
                "overlayPosArena",
                false,
                AnchorMode::Edge,
            ),
            (
                Target::Stage(StageKey::Arena),
                "overlayPosArena",
                false,
                AnchorMode::Center,
            ),
            (
                Target::Stage(StageKey::Mulligan),
                "overlayPosMulligan",
                false,
                AnchorMode::Center,
            ),
            (
                Target::Stage(StageKey::OppHandMarkers),
                "overlayPosOppHandMarkers",
                false,
                AnchorMode::Center,
            ),
            (
                Target::Stage(StageKey::StreamerMask),
                "overlayPosStreamerMask",
                true,
                AnchorMode::Edge,
            ),
            (
                Target::Stage(StageKey::StreamerMaskBg),
                "overlayPosStreamerMaskBg",
                true,
                AnchorMode::Edge,
            ),
        ];
        for (t, key, ratio, mode) in cases {
            assert_eq!(t.setting_key(), key);
            assert_eq!(t.is_ratio(), ratio, "{key}");
            assert_eq!(t.anchor(), mode, "{key}");
        }
        assert_eq!(
            size_keys(PanelName::Deck),
            Some(("overlaySizeDeck", "overlayPosDeck"))
        );
        assert_eq!(
            size_keys(PanelName::Opp),
            Some(("overlaySizeOpp", "overlayPosOpp"))
        );
        assert_eq!(size_keys(PanelName::Bg), None);
        assert_eq!(size_keys(PanelName::Arena), None);
    }

    #[test]
    fn stage_slots_are_distinct() {
        let keys = [
            StageKey::Mulligan,
            StageKey::Arena,
            StageKey::OppHandMarkers,
            StageKey::StreamerMask,
            StageKey::StreamerMaskBg,
        ];
        let mut seen: Vec<usize> = keys.iter().map(|k| stage_index(*k)).collect();
        seen.sort_unstable();
        assert_eq!(seen, (0..STAGE_COUNT).collect::<Vec<_>>());
    }
}
