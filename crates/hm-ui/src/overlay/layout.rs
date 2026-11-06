//! 悬浮层面板落位引擎（WASM 批 4 O-00，w4-frame）：落位 / 缩放 / 自动高 / 正文 zoom 适配 / 旧位置迁移 /
//! 留牌期让位 / 奥秘浮窗与卡组面板互避。
//!
//! TS 来源：`overlay.ts` 504–657（`yieldToMulligan` / `layoutPanels` / `placeSecretCands` / `positionsTrusted` /
//! `legacyPosJobs`）、`applyFrameChrome` 里写面板根字号的四行（400–405），以及 `overlayFrame.ts` 172–373
//! （`positionPanel` / `applySize` / `applyAutoMaxHeight` / `measureContentH` / `fitBodiesZoom` / `enqueueZoom` /
//! `bindBodyLoadRefit`）。几何全部走 `overlay/geometry.rs`（w4-geom 平移的 `shared/overlay/geometry.ts`）。
//!
//! **所有权**：面板根节点由面板包创建、经 [`bind_panel`] 交过来；之后根节点的行内样式（`font-size` / `left` / `top` /
//! `width` / `height` / `max-height` / `transform` / `position` / `--body-zoom`）只由本模块写——拖拽 / 拉伸中由
//! `drag.rs` 经同一写入口 [`put`] 写，面板包不在根节点写 `style`。另按 id 写 `#secret-cands` 的 `left` / `width`
//! （TS `placeSecretCands`，节点归 w4-opp-b，它不在该节点写 style）。
//!
//! **时序**：TS 每帧 `renderOverlayFrame` 先落位、再渲染面板、最后测正文缩放。这里每个面板一个 Effect 只跟踪输入
//! （帧序号、设置、阶段 VM、热键收起、客户区尺寸、拖拽纪元），变了就排**一次** `requestAnimationFrame`
//! （[`schedule_pass`]：同一帧多处触发只排一次）。rAF 回调时本帧 Leptos 的渲染副作用（类名 / 行内容）已全部落到
//! DOM，与 TS「先渲染后测量」同序，且在本帧绘制之前。
//!
//! **写入去重**：每块面板按属性记上次写进去的值（[`PanelSlot::cache`]），值没变不碰 `style`。TS 每帧照写七八个属性，
//! 每次写都让命中矩形上报器（`hit.rs` 的 MutationObserver）重采一轮；这里每帧 DOM 变更数只会比 TS 少（验收判据
//! 「变更数 ≤ TS」）。`--body-zoom` 的空值与 `1` 等价（CSS 一律 `var(--body-zoom, 1)`），量自然高前不必先写 `1`。

use std::cell::{Cell, RefCell};

use hm_contract::types::{OverlayPixelPos, OverlaySize};
use leptos::prelude::*;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Element, Event, HtmlElement};

use super::ctx::{use_overlay, OverlayCtx, PanelName};
use super::drag::{self, LegacyJob, StageKey, Target};
use super::geometry::{
    arena_draft_stage_pos, arena_draft_stage_rect, body_zoom_fit, body_zoom_needs_fix,
    body_zoom_refit, clamp_overlay_panel_pos, counter_host_needs_refit, hand_markers_stage_rect,
    measure_visible_span, mulligan_stats_rects, overlay_default_panel_pos, overlay_effective_scale,
    overlay_panel_auto_max_height, overlay_panel_fixed_height, overlay_panel_top_avoiding,
    overlay_panel_width, overlay_panel_zoom_key, overlay_stage_scale, resolve_overlay_panel_pos,
    secret_cands_placement, AnchorMode, MulliganRectsInput, PanelSide, Rect, SecretCandsInput, Xy,
    ZoomKeyInput,
};

/* ───────────────────────── 常量（TS 缺省实参） ───────────────────────── */

/// 面板缺省宽 / 列表面板（战棋 / 竞技场）定宽（TS `overlayPanelWidth` 的 fallback、`'280px'`）。
const PANEL_W: f64 = 280.0;
/// 面板最小高（TS `overlayPanelFixedHeight` / `overlayPanelAutoMaxHeight` 的 `minH`）。
const PANEL_MIN_H: f64 = 160.0;
/// 夹进视口留的可抓边（TS `clampOverlayPanelPos` / `arenaDraftStagePos` / `migrateOverlayPixelPos` 的 `margin`）。
pub(super) const VIEW_MARGIN: f64 = 60.0;
/// 面板上缘让位留的间距（TS `overlayPanelTopAvoiding` 的 `gap`）。
const AVOID_GAP: f64 = 6.0;
/// 面板根字号基数（TS `overlayFontPx` 的 `base`）。
/// 正文缩放二次校正的容差（TS `bodyZoomNeedsFix` 的 `slop`）。
const ZOOM_SLOP: f64 = 2.0;
/// 全屏层竞技场列表面板的缺省左缘下限 / 上缘（TS `Math.max(28, (innerWidth - 280) / 2)`, `28`）。
const ARENA_LIST_EDGE: f64 = 28.0;
/// 贴屏奥秘候选浮窗（TS `placeSecretCands` 的 `getElementById('secret-cands')`）。
const SECRET_CANDS_ID: &str = "secret-cands";
/// 计数徽章宿主（w4-badges 渲染；TS `patchCounters` 的 `deck-counters` / `opp-counters`）。徽章在 `.panel-body`
/// 外，增减会改变正文可用高度：枚数或宿主高度变了，该面板本轮按「内容变了」重测缩放。
const COUNTER_HOSTS: [(PanelName, &str); 2] = [
    (PanelName::Deck, "deck-counters"),
    (PanelName::Opp, "opp-counters"),
];

/// 四块面板，下标 = `PanelName as usize`（与 `OverlayUi::hotkey_hidden` 同口径）。
const PANELS: [PanelName; 4] = [
    PanelName::Deck,
    PanelName::Opp,
    PanelName::Bg,
    PanelName::Arena,
];

/* ───────────────────────── 对外：客户区与缩放 ───────────────────────── */

/// 客户区尺寸（`innerWidth` / `innerHeight`，resize 时更新）与当前有效缩放：几何调用方读它，别自己读 window。
///
/// `scale` = TS `panelScale()`（自动基准 × 用户「悬浮层大小」，`overlay_effective_scale`）；`font_scale` =
/// `settings.overlayFontScale`。首帧前按 1 / 1。舞台格内倍率（字号 × 悬浮层大小）另用 `overlay_stage_scale`。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Viewport {
    pub w: f64,
    pub h: f64,
    pub scale: f64,
    pub font_scale: f64,
}

/// 客户区与缩放的订阅句柄（每次调用在当前 Owner 下建一个 Memo；底层客户区信号全窗口一份）。
pub(crate) fn use_viewport() -> Memo<Viewport> {
    let ctx = use_overlay();
    let size = window_size();
    let settings = ctx.frame.settings;
    Memo::new(move |_| {
        let (w, h) = size.get();
        let (user, font) = settings.with(|s| {
            s.as_ref()
                .map_or((1.0, 1.0), |s| (s.overlay_scale, s.overlay_font_scale))
        });
        Viewport {
            w,
            h,
            scale: overlay_effective_scale(user, h),
            font_scale: font,
        }
    })
}

/* ───────────────────────── 对外：面板绑定与重测 ───────────────────────── */

/// 面板根节点交给落位引擎：之后每帧 / 每次 resize 由引擎写根节点的 left / top / width / height / max-height /
/// transform / font-size（独立窗另写 position）与 `--body-zoom`。在面板组件体里调用一次（节点挂载后生效）。
/// `resizable` = 卡组 / 对手面板（根节点下有直属 `.resize-grip`）；独立窗里不拖不拉（窗口由 OS 拖动 / 缩放）。
pub(crate) fn bind_panel(p: PanelName, node: NodeRef<leptos::html::Div>, resizable: bool) {
    let ctx = use_overlay();
    init(ctx);
    let solo = ctx.solo.is_some();
    // 节点挂载 / 换节点：登记并挂监听（同一节点重复登记是空操作）
    Effect::new(move |_| {
        if let Some(el) = node.get() {
            attach(p, el.unchecked_into::<HtmlElement>(), resizable, solo);
        }
    });
    // 输入变了就排一次落位（TS 每帧 render 都落位；这里订阅帧序号，但只在帧内容纪元 / 热键收起 / 客户区 / 拖拽纪元
    // 变了时才排，见 `pass_step`）
    let size = window_size();
    Effect::new(move |prev| pass_step(prev, ctx.frame, ctx.ui.hotkey_hidden, &size, schedule_pass));
    on_cleanup(move || detach(p));
}

/// 落位 Effect 的早退键（ovl-early）：（帧内容纪元, 热键收起, 客户区, 拖拽纪元）。`settings` / `overlay` 与面板内容、
/// 显隐都随段变而涨纪元；只换 `seq` 的同内容帧键不变、不排落位。
type PassKey = (u32, [bool; 4], (f64, f64), u64);

/// 落位 Effect 的一步：订阅照旧（`seq` / `settings` / `overlay` + 三个源信号读值即订阅），键变了才 `act`（排落位）。
fn pass_step(
    prev: Option<PassKey>,
    frame: super::ctx::OverlayFrame,
    hidden: RwSignal<[bool; 4]>,
    size: &ArcRwSignal<(f64, f64)>,
    act: impl FnOnce(),
) -> PassKey {
    crate::state::track_value(&frame.seq);
    frame.settings.track();
    frame.overlay.track();
    let key = (
        super::ctx::content_epoch(),
        hidden.get(),
        size.get(),
        drag::epoch(),
    );
    crate::state::on_key_change(prev, key, act)
}

/// 内容高度变了（面板包在列表重建 / 折叠翻转 / 徽章数量或宿主高度变化后调用）：排一次正文 zoom 适配
/// （TS `enqueueZoom(…, dirty = true, …)` / `fitBodiesZoom`）。只有卡组 / 对手面板测正文缩放，其余面板是空操作。
pub(crate) fn request_refit(p: PanelName) {
    LAYOUT.with_borrow_mut(|st| st.zoom_dirty[p as usize] = true);
    schedule_pass();
}

/// 订阅样式纪元（chip 量宽、对手手牌错排这类按文本宽度量的 Effect 里调：样式环境每换一代重跑一次，见 [`restyle`]）。
pub(super) fn track_settled() {
    SETTLED.with(|s| s.track());
}

/// 样式纪元的当前值（不订阅；rAF 回调里给量宽缓存换代用）。
pub(super) fn settled_epoch() -> u32 {
    SETTLED.with(|s| s.get_untracked())
}

/// 样式环境换代：文本不变、同一段文本量出来的宽高却会变的那几样变了——样式表落定（[`settle_once`]）、`html[lang]`
/// 换值（UI10 按 `html[lang^='zh']` 换 `--hm-font`，`phase.rs` 写 lang 时调）、强制配色开 / 关（`@media (forced-colors)`
/// 改胶囊 / 头部边框宽，`mod.rs` 的 `matchMedia` 监听）。纪元加一：订阅 [`track_settled`] 的量宽 Effect 重跑、胶囊量宽
/// 缓存整表作废、计数徽章签名变；并让卡组 / 对手正文 zoom 重测（NEW-r15a-ovl-perf-1-01）。
pub(super) fn restyle() {
    SETTLED.with(|s| s.update(|n| *n = n.wrapping_add(1)));
    request_refit(PanelName::Deck);
    request_refit(PanelName::Opp);
}

/// 样式表落定后补量一次（r15 ②）：换一代样式（[`restyle`]）。TS 的样式表是阻塞渲染的静态 `<link>`（`overlay.html`
/// 16–18），首次测量就是成品样式；这里样式表由 `boot::prepare_document` 异步插入，落定前量的是 UA 缺省样式下的文本盒
/// （没有 `--hm-font`、胶囊内边距与字号规则），之后若没有别的输入变化就不再重量。悬浮层没有 `@font-face`（CSP 禁外部
/// 字体，`--hm-font` 只是系统字体栈），不存在「Web 字体晚到」。只有第一次调用生效；与 [`restyle`] 的其它触发互不吞
/// （首帧换语言先换过代，样式表落定照样补这一次）。
pub(super) fn settle_once() {
    if SETTLE_DONE.replace(true) {
        return;
    }
    restyle();
}

/* ───────────────────────── 模块状态 ───────────────────────── */

/// 引擎写的面板根节点属性（缓存下标 = `Prop as usize`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Prop {
    FontSize,
    Left,
    Top,
    Width,
    Height,
    MaxHeight,
    Transform,
    Position,
    BodyZoom,
}

const PROP_COUNT: usize = 9;

impl Prop {
    const fn css(self) -> &'static str {
        match self {
            Self::FontSize => "font-size",
            Self::Left => "left",
            Self::Top => "top",
            Self::Width => "width",
            Self::Height => "height",
            Self::MaxHeight => "max-height",
            Self::Transform => "transform",
            Self::Position => "position",
            Self::BodyZoom => "--body-zoom",
        }
    }
}

/// 一块已登记的面板：根节点 + 各属性上次写进去的值（空串 = 未写 / 已摘掉）。
struct PanelSlot {
    el: HtmlElement,
    cache: [String; PROP_COUNT],
}

#[derive(Default)]
struct LayoutState {
    panels: [Option<PanelSlot>; 4],
    /// 本帧内容重建过（[`request_refit`]）
    zoom_dirty: [bool; 4],
    /// 正文里有图片加载完成（TS `scheduleFitFromLoad` 的 `zoomDirty`）
    load_dirty: [bool; 4],
    /// 上次排过缩放的指纹（TS `lastZoomKey`；只用卡组 / 对手两格）
    zoom_keys: [String; 4],
    /// 上次写进奥秘浮窗的 (left, width)（TS `lastSecretGeom`）
    last_secret: Option<(f64, f64)>,
    /// 计数徽章宿主上次的输入签名与读数（TS `host.dataset.count` / `dataset.h`，见 [`CounterSlot`]）
    counters: [CounterSlot; 4],
    /// 已排 rAF、尚未执行
    scheduled: bool,
}

/// 计数徽章宿主一格：上次量时的输入签名（[`counter_sig`]）+ 读数 (子元素数, 高)（`None` = 首帧，必重测）。
#[derive(Default)]
struct CounterSlot {
    sig: String,
    key: Option<(usize, f64)>,
}

impl CounterSlot {
    /// 本轮是否按「内容变了」重测缩放。签名与上次相同（且量过）就沿用上次读数、不调 `measure`——不读 `offsetHeight`、
    /// 不强制布局（TS `patchCounters` 的 `plan === 'none'` 零布局读）；签名变了才量一次，按 [`counter_host_needs_refit`]
    /// 判。读数只在变了时记（同 TS `dataset.count` / `dataset.h`），所以签名不变时的判定与每轮都量完全一致。
    fn refit(&mut self, sig: String, measure: impl FnOnce() -> (usize, f64)) -> bool {
        if self.key.is_some() && self.sig == sig {
            return false;
        }
        self.sig = sig;
        let next = measure();
        let changed = self
            .key
            .is_none_or(|prev| counter_host_needs_refit(prev, next));
        if changed {
            self.key = Some(next);
        }
        changed
    }
}

thread_local! {
    static LAYOUT: RefCell<LayoutState> = RefCell::new(LayoutState::default());
    /// 悬浮层上下文（首个 [`bind_panel`] / `bind_stage_drag` / `install_hit_testing` 时记下；根组件上建的，整个会话有效）
    static CTX: Cell<Option<OverlayCtx>> = const { Cell::new(None) };
    /// 客户区尺寸（`resize` 监听只挂一次，见 [`window_size`]）
    static WIN_SIZE: ArcRwSignal<(f64, f64)> = ArcRwSignal::new((0.0, 0.0));
    static SIZE_LISTENING: Cell<bool> = const { Cell::new(false) };
    /// 样式纪元（[`restyle`] 每次加一；量文本宽度的 Effect 经 [`track_settled`] 订阅，换代后重量一次）
    static SETTLED: ArcRwSignal<u32> = ArcRwSignal::new(0);
    /// 样式表落定的补量做过了（[`settle_once`] 只做一次）
    static SETTLE_DONE: Cell<bool> = const { Cell::new(false) };
    /// 下一动画帧要执行的任务（[`on_frame`]；非空 = 已排 rAF）
    static FRAME_JOBS: RefCell<Vec<Box<dyn FnOnce()>>> = const { RefCell::new(Vec::new()) };
}

/// 记下上下文（幂等）。三个入口各调一次，谁先到谁记。
pub(super) fn init(ctx: OverlayCtx) {
    if CTX.get().is_none() {
        CTX.set(Some(ctx));
    }
}

/// 客户区尺寸信号（全窗口一份，`resize` 时写）。只要尺寸、不要缩放的读者（校准层）直接订阅它，不经 [`use_viewport`]
/// ——后者还订阅整份 `settings` 子树，每帧都会被标脏。
pub(super) fn window_size() -> ArcRwSignal<(f64, f64)> {
    let size = WIN_SIZE.with(Clone::clone);
    if !SIZE_LISTENING.replace(true) {
        size.set(inner_size());
        let on_resize = size.clone();
        // 页面生命期内常驻（TS `window.addEventListener('resize', scheduleRender)`）
        let _listener = window_event_listener_untyped("resize", move |_| {
            on_resize.set(inner_size());
        });
    }
    size
}

fn attach(p: PanelName, el: HtmlElement, resizable: bool, solo: bool) {
    let fresh = LAYOUT.with_borrow_mut(|st| {
        let slot = &mut st.panels[p as usize];
        if slot.as_ref().is_some_and(|s| s.el == el) {
            return false;
        }
        *slot = Some(PanelSlot {
            el: el.clone(),
            cache: Default::default(),
        });
        // 新节点：缩放指纹作废，下一轮按需重测
        st.zoom_keys[p as usize].clear();
        true
    });
    if !fresh {
        return;
    }
    bind_load_refit(p, &el);
    if !solo {
        drag::bind_panel_pointer(p, &el, resizable);
    }
    schedule_pass();
}

fn detach(p: PanelName) {
    LAYOUT.with_borrow_mut(|st| st.panels[p as usize] = None);
}

/* ───────────────────────── 给 drag.rs / hit.rs 的内部接口 ───────────────────────── */

/// 面板根节点（已登记时）。
pub(super) fn panel_el(p: PanelName) -> Option<HtmlElement> {
    LAYOUT.with_borrow(|st| st.panels[p as usize].as_ref().map(|s| s.el.clone()))
}

/// 面板根节点写一个样式属性（按值去重；空串 = 摘掉）。拖拽 / 拉伸中 `drag.rs` 也经这里写，缓存始终与 DOM 一致。
pub(super) fn put(p: PanelName, prop: Prop, value: &str) {
    let el = LAYOUT.with_borrow_mut(|st| {
        let slot = st.panels[p as usize].as_mut()?;
        let cur = &mut slot.cache[prop as usize];
        if cur.as_str() == value {
            return None;
        }
        cur.clear();
        cur.push_str(value);
        Some(slot.el.clone())
    });
    if let Some(el) = el {
        write_style(&el, prop.css(), value);
    }
}

fn cached(p: PanelName, prop: Prop) -> String {
    LAYOUT.with_borrow(|st| {
        st.panels[p as usize]
            .as_ref()
            .map(|s| s.cache[prop as usize].clone())
            .unwrap_or_default()
    })
}

/// 行内样式写入 / 摘除（`value` 为空 = `removeProperty`，同 TS `style.x = ''`）。
pub(super) fn write_style(el: &HtmlElement, name: &str, value: &str) {
    let style = el.style();
    let res = if value.is_empty() {
        style.remove_property(name).map(drop)
    } else {
        style.set_property(name, value)
    };
    if let Err(err) = res {
        leptos::logging::warn!("[hm-ui] 悬浮层落位写 {name} 失败：{err:?}");
    }
}

/// TS `panelScale()`：自动基准 × 用户倍率（首帧前按 1）。
pub(super) fn panel_scale() -> f64 {
    let user = CTX
        .get()
        .and_then(|c| {
            c.frame
                .settings
                .try_with_untracked(|s| s.as_ref().map(|s| s.overlay_scale))
        })
        .flatten()
        .unwrap_or(1.0);
    overlay_effective_scale(user, inner_size().1)
}

/// 拉伸提交读设置里的旧尺寸（TS `liveState()?.settings.overlaySizeDeck`）。
pub(super) fn saved_size(p: PanelName) -> Option<OverlaySize> {
    let ctx = CTX.get()?;
    ctx.frame
        .settings
        .try_with_untracked(|s| {
            s.as_ref().and_then(|s| match p {
                PanelName::Deck => Some(s.overlay_size_deck.clone()),
                PanelName::Opp => Some(s.overlay_size_opp.clone()),
                PanelName::Bg | PanelName::Arena => None,
            })
        })
        .flatten()
}

/// TS `liveState()?.settings.clickThroughLocked`（首帧前 false）。
pub(super) fn locked_now() -> bool {
    CTX.get()
        .and_then(|c| c.frame.locked.try_get_untracked())
        .unwrap_or(false)
}

/// 本窗口是独立面板窗（TS `ui.soloPanel`）。上下文还没记下时按全屏层算。
pub(super) fn is_solo() -> bool {
    CTX.get().is_some_and(|c| c.solo.is_some())
}

/// 拖拽 / 拉伸进行中的面板（`OverlayUi::pointer_op`，面板根 class 与命中上报读）。
pub(super) fn set_pointer_op(v: Option<PanelName>) {
    if let Some(ctx) = CTX.get() {
        ctx.ui.pointer_op.set(v);
    }
}

/// 拉伸跟手：固定高度下实时缩放正文（TS `fitBodyZoom(resize.el, true)`）。
pub(super) fn fit_panel_zoom_now(p: PanelName) {
    fit_bodies_zoom(&[(p, true)]);
}

/// 客户区尺寸（TS `innerWidth` / `innerHeight`）。
pub(super) fn inner_size() -> (f64, f64) {
    let Some(win) = web_sys::window() else {
        return (0.0, 0.0);
    };
    let num = |v: Result<JsValue, JsValue>| v.ok().and_then(|v| v.as_f64()).unwrap_or(0.0);
    (num(win.inner_width()), num(win.inner_height()))
}

/// 像素值的 CSS 文本（同 TS `${x}px`）。
pub(super) fn px(v: f64) -> String {
    let mut s = css_num(v);
    s.push_str("px");
    s
}

/// 数字的 JS `String(x)`：整数走整型格式化（不链入浮点格式化，W-7），其余交给 JS `Number#toString`——全 crate
/// 同一份 [`crate::pages::js_num`]（原生单测里非整数退回 Rust `Display`，不再碰 JS）。
pub(super) fn css_num(v: f64) -> String {
    crate::pages::js_num(v)
}

/// `z.toFixed(3)`（TS `--body-zoom` 的写法）。
fn fixed3(z: f64) -> String {
    js_sys::Number::from(z)
        .to_fixed(3)
        .map_or_else(|_| css_num(z), String::from)
}

fn is_hidden(el: &Element) -> bool {
    el.class_list().contains("hidden")
}

fn offset_of(el: &HtmlElement) -> Xy {
    Xy {
        x: f64::from(el.offset_left()),
        y: f64::from(el.offset_top()),
    }
}

fn hotkey_hidden(ctx: OverlayCtx, p: PanelName) -> bool {
    ctx.ui
        .hotkey_hidden
        .try_with_untracked(|h| h[p as usize])
        .unwrap_or(false)
}

/* ───────────────────────── 纯函数（原生单测） ───────────────────────── */

/// 本轮落位用到的设置（取一份再放开 Memo 的读锁，避免在锁里做 DOM 读写）。
#[derive(Clone, Debug)]
struct Geo {
    user_scale: f64,
    font_scale: f64,
    preview: bool,
    pos_deck: OverlayPixelPos,
    pos_opp: OverlayPixelPos,
    pos_bg: OverlayPixelPos,
    pos_arena: OverlayPixelPos,
    pos_mulligan: OverlayPixelPos,
    pos_ohm: OverlayPixelPos,
    size_deck: OverlaySize,
    size_opp: OverlaySize,
}

impl Geo {
    fn of(s: &crate::overlay::frame::OvlSettings) -> Self {
        Self {
            user_scale: s.overlay_scale,
            font_scale: s.overlay_font_scale,
            preview: s.overlay_preview,
            pos_deck: s.overlay_pos_deck.clone(),
            pos_opp: s.overlay_pos_opp.clone(),
            pos_bg: s.overlay_pos_bg.clone(),
            pos_arena: s.overlay_pos_arena.clone(),
            pos_mulligan: s.overlay_pos_mulligan.clone(),
            pos_ohm: s.overlay_pos_opp_hand_markers.clone(),
            size_deck: s.overlay_size_deck.clone(),
            size_opp: s.overlay_size_opp.clone(),
        }
    }
}

/// 客户区与面板实际缩放（本轮一份）。
#[derive(Clone, Copy, Debug)]
struct Env {
    vw: f64,
    vh: f64,
    scale: f64,
}

/// [`place_xy`] 的输入（TS `positionPanel` 去掉 DOM 的部分 + `yieldToMulligan`）。
struct PlaceInput<'a> {
    /// 本帧该用的位置（已过待回显：`resolvePendingPos(panel, pos) ?? pos`）
    saved: &'a OverlayPixelPos,
    /// 缺省落位（`overlayDefaultPanelPos` 或竞技场列表面板的居中缺省）
    def: Xy,
    /// 屏上实际宽（设置宽 × 实际缩放）
    width: f64,
    /// 拉伸刚提交、尚未回显的宽（TS `pendingSize.get(panel)?.value.w`）
    pending_w: Option<f64>,
    scale: f64,
    vw: f64,
    vh: f64,
    /// 留牌评分格（IR2-F-04）：压住的面板本帧让到它下方
    avoid: &'a [Rect],
}

/// 面板本帧左上角：锚点折算 → 夹进视口；只有缺省位置自动避让留牌评分格，手动落点优先。
fn place_xy(i: &PlaceInput<'_>) -> Xy {
    // 拉伸刚提交：按提交的宽折算锚点（D-7）——贴右的面板这几帧不整块错开 Δw
    let w = i
        .pending_w
        .map_or(i.width, |pw| overlay_panel_width(pw, PANEL_W) * i.scale);
    let px = resolve_overlay_panel_pos(i.saved, w, i.vw, i.vh);
    let pos = clamp_overlay_panel_pos(px, i.def.x, i.def.y, i.vw, i.vh, VIEW_MARGIN);
    if i.avoid.is_empty() || (px.x >= 0.0 && px.y >= 0.0) {
        return pos;
    }
    let y = overlay_panel_top_avoiding(
        Rect {
            x: pos.x,
            y: pos.y,
            w: i.width,
            h: 0.0,
        },
        i.avoid,
        AVOID_GAP,
    );
    Xy { x: pos.x, y }
}

/// 面板高度规则（TS `applySize`）：`h > 0` 整体固定高，否则自动高 + 按上缘折算的上限。
#[derive(Clone, Copy, Debug, PartialEq)]
enum HeightRule {
    /// `height: Npx; max-height: none`
    Fixed(f64),
    /// `height: ''; max-height: Npx`
    Auto(f64),
}

fn height_rule(h: f64, top: f64, vh: f64, scale: f64) -> HeightRule {
    if h > 0.0 {
        HeightRule::Fixed(overlay_panel_fixed_height(h, top, vh, scale, PANEL_MIN_H))
    } else {
        HeightRule::Auto(overlay_panel_auto_max_height(top, vh, scale, PANEL_MIN_H))
    }
}

/// 客户区可信（D-7 迁移的前提，TS `positionsTrusted`）：对局中或预览中，且尺寸像样。
fn positions_trusted(in_game: bool, preview: bool, vw: f64, vh: f64) -> bool {
    (in_game || preview) && vw >= 400.0 && vh >= 300.0
}

/// 独立卡组 / 对手窗、或面板被拖成固定高度时才测正文缩放（TS `scheduleFitFromLoad` 的 explicitH 判定）。
fn load_explicit_h(solo: Option<PanelName>, p: PanelName, deck_h: f64, opp_h: f64) -> bool {
    match solo {
        Some(PanelName::Deck | PanelName::Opp) => true,
        _ => match p {
            PanelName::Deck => deck_h > 0.0,
            PanelName::Opp => opp_h > 0.0,
            PanelName::Bg | PanelName::Arena => false,
        },
    }
}

/// TS `parseFloat(..) || 0`：NaN（与 0）一律按 0（解析交给 JS `parseFloat`，不链入 Rust 的浮点解析）。
fn or_zero(v: f64) -> f64 {
    if v.is_nan() {
        0.0
    } else {
        v
    }
}

/* ───────────────────────── 每帧一轮 ───────────────────────── */

/// 下一动画帧执行 `job`（r15 s3）：悬浮层自己排的 rAF——落位轮次、对手手牌错排、命中矩形采样、卡组 / 对手副标题量宽——
/// 合进同一个 `requestAnimationFrame` 回调，按登记先后执行（与各自排 rAF 的先后相同，#11「先落位、再量宽」不变）。
///
/// 读写分离：各任务经信号写回的 DOM（错排的 `margin-top`、副标题 chip 删减）在 Leptos 的微任务里落地。改前每个 rAF
/// 回调之间都有一次微任务检查点，前一个任务的写回先落地、后一个任务再读布局就得重排一次版；合进一个回调后，这些写回
/// 都排在本帧全部读之后（一次微任务检查点、一次排版），也少几次 `requestAnimationFrame` 登记与 JS 闭包。回调执行中
/// 再登记的任务进下一帧（同 rAF 语义）；队列先整条取出再执行，不在 `RefCell` 借用里跑任务。
pub(super) fn on_frame(job: impl FnOnce() + 'static) {
    push_frame_job(Box::new(job), arm_frame);
}

/// [`on_frame`] 的非泛型部分（各调用点只单态化装箱，入队与排 rAF 只有一份代码）。`arm` 只在本帧第一个任务入队时调
/// （生产 = [`arm_frame`] 排一次 rAF；原生单测换成计数函数）。
fn push_frame_job(job: Box<dyn FnOnce()>, arm: fn()) {
    let first = FRAME_JOBS.with_borrow_mut(|q| {
        q.push(job);
        q.len() == 1
    });
    if first {
        arm();
    }
}

fn arm_frame() {
    request_animation_frame(run_frame);
}

fn run_frame() {
    for job in FRAME_JOBS.with_borrow_mut(std::mem::take) {
        job();
    }
}

fn schedule_pass() {
    let already = LAYOUT.with_borrow_mut(|st| std::mem::replace(&mut st.scheduled, true));
    if !already {
        on_frame(run_pass);
    }
}

fn run_pass() {
    LAYOUT.with_borrow_mut(|st| st.scheduled = false);
    let Some(ctx) = CTX.get() else {
        return;
    };
    let Some(geo) = ctx
        .frame
        .settings
        .try_with_untracked(|s| s.as_ref().map(Geo::of))
        .flatten()
    else {
        // 首帧前：TS 不渲染
        return;
    };
    let (vw, vh) = inner_size();
    let env = Env {
        vw,
        vh,
        scale: overlay_effective_scale(geo.user_scale, vh),
    };
    // 保留字号 token；用户倍率只乘一次，子节点经 --hm-type-scale 使用同一倍率。
    let font = format!(
        "max(calc(var(--hm-fs-11) / var(--hm-type-transform)), calc(var(--hm-fs-13) * {}))",
        css_num(super::phase::font_scale_var(geo.font_scale))
    );
    for p in PANELS {
        put(p, Prop::FontSize, &font);
    }
    match ctx.solo {
        Some(solo) => layout_solo(solo),
        None => layout_full(ctx, &geo, &env),
    }
    fit_zoom(ctx, &geo, &env);
}

/// 独立面板窗：本面板铺满窗口（TS `layoutPanels` 的 solo 分支；其余面板的 `hidden` 归壳的 `panel_root_class`）。
fn layout_solo(solo: PanelName) {
    put(solo, Prop::Transform, "");
    put(solo, Prop::Width, "100%");
    put(solo, Prop::Height, "100%");
    put(solo, Prop::MaxHeight, "none");
    put(solo, Prop::Left, "");
    put(solo, Prop::Top, "");
    put(solo, Prop::Position, "static");
}

/// 全屏层（TS `layoutPanels` 的非 solo 分支 + 旧位置迁移 + `placeSecretCands`）。
fn layout_full(ctx: OverlayCtx, g: &Geo, env: &Env) {
    // UI-06：屏上实际宽 = 设置宽 × 实际缩放；带锚点的位置按它折算（D-7）
    let deck_w = overlay_panel_width(g.size_deck.w, PANEL_W) * env.scale;
    let opp_w = overlay_panel_width(g.size_opp.w, PANEL_W) * env.scale;
    let list_w = PANEL_W * env.scale;
    let avoid = mulligan_avoid_rects(ctx, g, env);
    let deck_def = overlay_default_panel_pos(PanelSide::Right, deck_w, env.vw, env.vh);
    let opp_def = overlay_default_panel_pos(PanelSide::Left, opp_w, env.vw, env.vh);
    let deck = place(PanelName::Deck, &g.pos_deck, deck_def, deck_w, env, &avoid);
    let opp = place(PanelName::Opp, &g.pos_opp, opp_def, opp_w, env, &avoid);
    let transform = format!("scale({})", css_num(env.scale));
    if let Some(bg_el) = panel_el(PanelName::Bg) {
        let bg_def = overlay_default_panel_pos(PanelSide::Left, list_w, env.vw, env.vh);
        let bg = place(PanelName::Bg, &g.pos_bg, bg_def, list_w, env, &avoid);
        put(PanelName::Bg, Prop::Width, "280px");
        put(PanelName::Bg, Prop::Transform, &transform);
        // 战棋面板只有自动高度：上限按上缘与缩放折算，拖低 / 放大后底部不掉出屏外（IR-F-08）
        let top = bg.map_or_else(|| f64::from(bg_el.offset_top()), |b| b.y);
        let max_h = overlay_panel_auto_max_height(top, env.vh, env.scale, PANEL_MIN_H);
        put(PanelName::Bg, Prop::MaxHeight, &px(max_h));
    }
    // 全屏选秀用卡下舞台；列表面板只在显示时（独立窗之外几乎不会）才落位，不让位
    if panel_el(PanelName::Arena).is_some_and(|el| !is_hidden(&el)) {
        let def = Xy {
            x: f64::max(ARENA_LIST_EDGE, (env.vw - PANEL_W) / 2.0),
            y: ARENA_LIST_EDGE,
        };
        let _arena = place(PanelName::Arena, &g.pos_arena, def, list_w, env, &[]);
        put(PanelName::Arena, Prop::Width, "280px");
        put(PanelName::Arena, Prop::Transform, &transform);
    }
    apply_size(PanelName::Deck, &g.size_deck, deck.map(|d| d.y), env);
    apply_size(PanelName::Opp, &g.size_opp, opp.map(|o| o.y), env);
    put(PanelName::Deck, Prop::Transform, &transform);
    put(PanelName::Opp, Prop::Transform, &transform);
    let in_game = ctx
        .frame
        .game
        .try_with_untracked(|g| g.as_ref().is_some_and(|g| g.in_game))
        .unwrap_or(false);
    if positions_trusted(in_game, g.preview, env.vw, env.vh) {
        migrate_legacy(g, env, [deck_w, opp_w, list_w]);
    }
    place_secret_cands(ctx, g, env, deck);
}

/// TS `positionPanel` + `yieldToMulligan`：返回本帧面板左上角（未登记时 None）。拖动 / 拉伸中位置归指针管，
/// 不写、按节点当前位置算（UI-04）。
fn place(
    p: PanelName,
    saved: &OverlayPixelPos,
    def: Xy,
    width: f64,
    env: &Env,
    avoid: &[Rect],
) -> Option<Xy> {
    let el = panel_el(p)?;
    let node: &Element = el.as_ref();
    if drag::held_untracked(node) {
        return Some(offset_of(&el));
    }
    let want = drag::pending_pixel_untracked(node, saved.clone());
    let pos = place_xy(&PlaceInput {
        saved: &want,
        def,
        width,
        pending_w: drag::pending_size_w(node),
        scale: env.scale,
        vw: env.vw,
        vh: env.vh,
        avoid,
    });
    put(p, Prop::Left, &px(pos.x));
    put(p, Prop::Top, &px(pos.y));
    Some(pos)
}

/// TS `applySize`：宽默认 280；固定高夹进视口；自动高按上缘与缩放写上限。拉伸中不碰。
fn apply_size(p: PanelName, saved: &OverlaySize, top: Option<f64>, env: &Env) {
    let Some(el) = panel_el(p) else {
        return;
    };
    let node: &Element = el.as_ref();
    if drag::held_untracked(node) {
        return;
    }
    let (w, h) = drag::resolve_pending_size(node, saved);
    put(p, Prop::Width, &px(overlay_panel_width(w, PANEL_W)));
    let top = top.unwrap_or_else(|| f64::from(el.offset_top()));
    match height_rule(h, top, env.vh, env.scale) {
        HeightRule::Fixed(fixed) => {
            put(p, Prop::Height, &px(fixed));
            put(p, Prop::MaxHeight, "none");
        }
        HeightRule::Auto(max_h) => {
            put(p, Prop::Height, "");
            put(p, Prop::MaxHeight, &px(max_h));
        }
    }
}

/// 留牌期评分格：优先量实际内容，兼容纵向指标、最小字号及不同语言；首帧节点未就绪时按公式兜底。
/// 将实测矩形换算到本轮舞台目标位置，避免拖动或视口变化时使用上一帧坐标。
fn mulligan_avoid_rects(ctx: OverlayCtx, g: &Geo, env: &Env) -> Vec<Rect> {
    let count = ctx
        .frame
        .overlay
        .try_with_untracked(|o| {
            o.as_ref()
                .filter(|o| o.panels.mulligan_stage)
                .and_then(|o| o.mulligan.as_ref())
                .map_or(0, |m| m.cards.len())
        })
        .unwrap_or(0);
    if count == 0 {
        return Vec::new();
    }
    let Some(stage) = drag::stage_el(StageKey::Mulligan) else {
        return Vec::new();
    };
    let node: &Element = stage.as_ref();
    let pos = if drag::held_untracked(node) {
        offset_of(&stage)
    } else {
        let saved = drag::pending_pixel_untracked(node, g.pos_mulligan.clone());
        arena_draft_stage_pos(
            Some(&saved),
            &arena_draft_stage_rect(env.vw, env.vh),
            env.vw,
            env.vh,
            VIEW_MARGIN,
        )
    };
    if let Ok(cells) = stage.query_selector_all(".mulligan-card-stats") {
        let stage_rect = stage.get_bounding_client_rect();
        let measured: Vec<Rect> = (0..cells.length())
            .filter_map(|i| {
                let cell = cells.item(i)?.dyn_into::<Element>().ok()?;
                let rect = cell.get_bounding_client_rect();
                if rect.width() <= 0.0 || rect.height() <= 0.0 {
                    return None;
                }
                let top = cell.parent_element()?.get_bounding_client_rect().top();
                Some(Rect {
                    x: rect.left() - stage_rect.left() + pos.x,
                    y: top - stage_rect.top() + pos.y,
                    w: rect.width(),
                    h: rect.bottom() - top,
                })
            })
            .collect();
        if measured.len() == count.min(4) {
            return measured;
        }
    }
    mulligan_stats_rects(&MulliganRectsInput {
        inner_h: env.vh,
        stage_x: pos.x,
        stage_y: pos.y,
        count,
        scale: overlay_stage_scale(g.font_scale, g.user_scale),
    })
}

/// 六个像素位置键各自的迁移口径（TS `legacyPosJobs`）：列表面板贴边、三类舞台相对居中缺省；本窗口没有这个宿主
/// （面板 / 舞台没登记）的键不迁——落位与迁移必须是同一个元素。
fn migrate_legacy(g: &Geo, env: &Env, [deck_w, opp_w, list_w]: [f64; 3]) {
    let stage_w = arena_draft_stage_rect(env.vw, env.vh).width;
    let ohm_w = hand_markers_stage_rect(env.vw, env.vh).width;
    let jobs = [
        LegacyJob {
            target: Target::Panel(PanelName::Deck),
            el: panel_el(PanelName::Deck),
            pos: &g.pos_deck,
            width: deck_w,
            mode: AnchorMode::Edge,
        },
        LegacyJob {
            target: Target::Panel(PanelName::Opp),
            el: panel_el(PanelName::Opp),
            pos: &g.pos_opp,
            width: opp_w,
            mode: AnchorMode::Edge,
        },
        LegacyJob {
            target: Target::Panel(PanelName::Bg),
            el: panel_el(PanelName::Bg),
            pos: &g.pos_bg,
            width: list_w,
            mode: AnchorMode::Edge,
        },
        // 全屏层里 overlayPosArena 落的是三选一舞台（列表面板只在独立窗出现，独立窗不迁移）
        LegacyJob {
            target: Target::Stage(StageKey::Arena),
            el: drag::stage_el(StageKey::Arena),
            pos: &g.pos_arena,
            width: stage_w,
            mode: AnchorMode::Center,
        },
        LegacyJob {
            target: Target::Stage(StageKey::Mulligan),
            el: drag::stage_el(StageKey::Mulligan),
            pos: &g.pos_mulligan,
            width: stage_w,
            mode: AnchorMode::Center,
        },
        LegacyJob {
            target: Target::Stage(StageKey::OppHandMarkers),
            el: drag::stage_el(StageKey::OppHandMarkers),
            pos: &g.pos_ohm,
            width: ohm_w,
            mode: AnchorMode::Center,
        },
    ];
    drag::migrate_legacy(&jobs, env.vw, env.vh);
}

/// 奥秘候选浮窗与我方面板互避（TS `placeSecretCands`，IR2-F-03）：浮窗在显示时按 `secret_cands_placement` 写
/// `left` / `width`，结果没变且节点上已有 `left` 就不碰（样式写入会触发命中矩形重采）。
fn place_secret_cands(ctx: OverlayCtx, g: &Geo, env: &Env, deck: Option<Xy>) {
    let Some(el) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id(SECRET_CANDS_ID))
    else {
        return;
    };
    if is_hidden(&el) {
        return;
    }
    let deck_on_screen = deck.is_some()
        && panel_el(PanelName::Deck).is_some_and(|d| !is_hidden(&d))
        && !hotkey_hidden(ctx, PanelName::Deck);
    let p = secret_cands_placement(&SecretCandsInput {
        inner_w: env.vw,
        inner_h: env.vh,
        font_scale: g.font_scale,
        user_scale: g.user_scale,
        avoid: deck.filter(|_| deck_on_screen),
        gap: None,
    });
    let Ok(host) = el.dyn_into::<HtmlElement>() else {
        return;
    };
    let has_left = host
        .style()
        .get_property_value("left")
        .is_ok_and(|v| !v.is_empty());
    let geom = (p.left, p.width);
    let same = LAYOUT.with_borrow_mut(|st| st.last_secret.replace(geom) == Some(geom));
    if same && has_left {
        return;
    }
    write_style(&host, "left", &px(p.left));
    write_style(&host, "width", &px(p.width));
}

/* ───────────────────────── 正文 zoom 适配 ───────────────────────── */

/// TS `enqueueZoom` × 2 + `scheduleFitFromLoad` 的合并：本轮要测缩放的面板与它是否固定高度。
fn fit_zoom(ctx: OverlayCtx, g: &Geo, env: &Env) {
    let (mut dirty, loads) = LAYOUT.with_borrow_mut(|st| {
        (
            std::mem::take(&mut st.zoom_dirty),
            std::mem::take(&mut st.load_dirty),
        )
    });
    for (p, refit) in counters_refit(ctx.solo, g, env) {
        dirty[p as usize] |= refit;
    }
    let mut jobs: Vec<(PanelName, bool)> = Vec::new();
    match ctx.solo {
        Some(p @ (PanelName::Deck | PanelName::Opp)) => {
            enqueue_zoom(p, dirty[p as usize], true, g, env, &mut jobs);
        }
        Some(PanelName::Bg | PanelName::Arena) => {}
        None => {
            // 与 [`counters_refit`] 同一口径（[`load_explicit_h`]，非独立窗 = 设置高度 > 0）
            let deck_h = load_explicit_h(None, PanelName::Deck, g.size_deck.h, g.size_opp.h);
            let opp_h = load_explicit_h(None, PanelName::Opp, g.size_deck.h, g.size_opp.h);
            let (deck, opp) = (PanelName::Deck, PanelName::Opp);
            enqueue_zoom(deck, dirty[deck as usize], deck_h, g, env, &mut jobs);
            enqueue_zoom(opp, dirty[opp as usize], opp_h, g, env, &mut jobs);
        }
    }
    for p in PANELS {
        if loads[p as usize] && !jobs.iter().any(|j| j.0 == p) {
            let explicit = load_explicit_h(ctx.solo, p, g.size_deck.h, g.size_opp.h);
            jobs.push((p, explicit));
        }
    }
    if !jobs.is_empty() {
        fit_bodies_zoom(&jobs);
    }
}

/// 计数徽章宿主的 refit 判定（TS `patchCounters` 返回的 `{ deck, opp }`）：独立对手窗不看我方徽章、独立卡组窗
/// 不看对手徽章；宿主不在 DOM 里的不算。读 `offsetHeight` 会强制布局——只在输入签名变了时读（[`CounterSlot::refit`]，
/// r15：改前每轮都读，300 帧回放里这一处强制布局占 244 ms），且放在本轮写完落位之后、测缩放之前，与测缩放共用一次布局。
///
/// 自动高的面板（非独立窗、未拖成固定高，[`load_explicit_h`] 为假）不测正文缩放：重测判定落到 [`fit_bodies_zoom`] 只写
/// 空 `--body-zoom`，而自动高下它本就是空（切成自动高那一轮缩放指纹变了、已写过空值）——判定用不上，签名（宿主
/// `outerHTML` + 各级祖先属性）也不算、高也不读（r15 s3）。格子清回首帧态：切成固定高后第一次量按「必重测」算，不拿
/// 自动高期间过期的读数比，不会少测。
fn counters_refit(solo: Option<PanelName>, g: &Geo, env: &Env) -> Vec<(PanelName, bool)> {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
        return Vec::new();
    };
    // 量在借用外做（不在 RefCell 借用里碰 DOM）：整组格子先取出、判完再放回
    let mut slots = LAYOUT.with_borrow_mut(|st| std::mem::take(&mut st.counters));
    let out = counters_refit_with(
        solo,
        (g.size_deck.h, g.size_opp.h),
        &mut slots,
        |id| {
            doc.get_element_by_id(id)
                .and_then(|el| el.dyn_into::<HtmlElement>().ok())
        },
        |host: &HtmlElement| counter_sig(host, env),
        |host: &HtmlElement| {
            (
                host.child_element_count() as usize,
                f64::from(host.offset_height()),
            )
        },
    );
    LAYOUT.with_borrow_mut(|st| st.counters = slots);
    out
}

/// [`counters_refit`] 去掉 DOM 的部分（A10：原生单测用记录读次的替身驱动）：`host_of` 按元素 id 取宿主，`sig_of` 算输入
/// 签名（只读文本 / 属性），`read` 读 (子元素数, `offsetHeight`)——只在 [`CounterSlot::refit`] 判定签名变了时调。
/// `explicit_h` = (卡组, 对手) 面板的设置高度。
fn counters_refit_with<H>(
    solo: Option<PanelName>,
    explicit_h: (f64, f64),
    slots: &mut [CounterSlot; 4],
    host_of: impl Fn(&'static str) -> Option<H>,
    sig_of: impl Fn(&H) -> String,
    read: impl Fn(&H) -> (usize, f64),
) -> Vec<(PanelName, bool)> {
    let mut out = Vec::with_capacity(COUNTER_HOSTS.len());
    for (p, id) in COUNTER_HOSTS {
        let slot = &mut slots[p as usize];
        if !load_explicit_h(solo, p, explicit_h.0, explicit_h.1) {
            *slot = CounterSlot::default();
            continue;
        }
        let skip = matches!(
            (solo, p),
            (Some(PanelName::Opp), PanelName::Deck) | (Some(PanelName::Deck), PanelName::Opp)
        );
        let Some(host) = (!skip).then(|| host_of(id)).flatten() else {
            continue;
        };
        let refit = slot.refit(sig_of(&host), || read(&host));
        out.push((p, refit));
    }
    out
}

/// 计数徽章宿主高度的输入签名（只读 DOM 文本 / 属性，不读布局）：宿主子树（徽章集合 / 文案 / 数值 / 展开态 / 隐藏类，
/// `outerHTML`）、各级祖先的全部属性（面板根的行内宽 / 字号 / `--body-zoom` / class、`body[data-phase]`、`html` 的皮肤
/// 变量 / `lang` / 字号倍率…）、客户区与像素比、样式表 / 字体就绪纪元。这些都没变，宿主的高就不会变。
fn counter_sig(host: &HtmlElement, env: &Env) -> String {
    let mut sig = host.outer_html();
    let mut up = host.parent_element();
    while let Some(el) = up {
        sig.push('\u{1}');
        for name in el
            .get_attribute_names()
            .iter()
            .filter_map(|n| n.as_string())
        {
            let value = el.get_attribute(&name).unwrap_or_default();
            sig.push_str(&name);
            sig.push('=');
            sig.push_str(&value);
            sig.push('\u{2}');
        }
        up = el.parent_element();
    }
    let dpr = web_sys::window().map_or(1.0, |w| w.device_pixel_ratio());
    // 浮点按位进签名（整数格式化，不链 Rust 的 f64 格式化，W-7）
    sig.push_str(&format!(
        "\u{1}{}x{}@{}#{}",
        env.vw.to_bits(),
        env.vh.to_bits(),
        dpr.to_bits(),
        settled_epoch()
    ));
    sig
}

/// TS `enqueueZoom`：隐藏的面板不测；内容没重建且缩放指纹没变就跳过。
fn enqueue_zoom(
    p: PanelName,
    dirty: bool,
    explicit_h: bool,
    g: &Geo,
    env: &Env,
    jobs: &mut Vec<(PanelName, bool)>,
) {
    let Some(el) = panel_el(p) else {
        return;
    };
    if is_hidden(&el) {
        return;
    }
    let width = cached(p, Prop::Width);
    let height = cached(p, Prop::Height);
    let key = overlay_panel_zoom_key(&ZoomKeyInput {
        explicit_h,
        font_scale: g.font_scale,
        overlay_scale: env.scale,
        width: &width,
        height: &height,
        inner_w: env.vw,
        inner_h: env.vh,
    });
    let changed = LAYOUT.with_borrow_mut(|st| {
        let last = &mut st.zoom_keys[p as usize];
        if !dirty && *last == key {
            return false;
        }
        *last = key;
        true
    });
    if changed && !jobs.iter().any(|j| j.0 == p) {
        jobs.push((p, explicit_h));
    }
}

/// TS `fitBodiesZoom`：先全部写 1、再全部读自然高、再全部写目标 zoom、再校正——多面板同一轮内不交错读写。
/// 只缩不放：装得下就摘掉变量（= 1），缩到 0.7 也装不下也摘掉（滚动）。
fn fit_bodies_zoom(jobs: &[(PanelName, bool)]) {
    let Some(win) = web_sys::window() else {
        return;
    };
    let mut active: Vec<(PanelName, HtmlElement)> = Vec::new();
    for &(p, explicit_h) in jobs {
        let Some(body) = panel_el(p).and_then(|el| panel_body(&el)) else {
            continue;
        };
        if !explicit_h {
            put(p, Prop::BodyZoom, "");
            continue;
        }
        active.push((p, body));
    }
    if active.is_empty() {
        return;
    }
    // 量自然高前回到 1（空值与 1 等价，见模块头注释）
    for (p, _) in &active {
        if !cached(*p, Prop::BodyZoom).is_empty() {
            put(*p, Prop::BodyZoom, "1");
        }
    }
    let measured: Vec<(PanelName, HtmlElement, f64, f64)> = active
        .into_iter()
        .map(|(p, body)| {
            let natural = measure_content_h(&win, &body);
            let avail = f64::from(body.client_height());
            (p, body, natural, avail)
        })
        .collect();
    let mut second: Vec<(PanelName, HtmlElement, f64, f64)> = Vec::new();
    for (p, body, natural, avail) in measured {
        let z = body_zoom_fit(avail, natural);
        if z >= 1.0 {
            put(p, Prop::BodyZoom, "");
            continue;
        }
        put(p, Prop::BodyZoom, &fixed3(z));
        second.push((p, body, z, avail));
    }
    // 偏差 > 2px 才二次校正；校正后仍只缩不放
    let fixes: Vec<(PanelName, f64)> = second
        .iter()
        .filter_map(|(p, body, z, avail)| {
            let now = measure_content_h(&win, body);
            body_zoom_needs_fix(now, *avail, ZOOM_SLOP)
                .then(|| (*p, body_zoom_refit(*z, *avail, now)))
        })
        .collect();
    for (p, z) in fixes {
        put(p, Prop::BodyZoom, &fixed3(z));
    }
}

fn panel_body(panel: &HtmlElement) -> Option<HtmlElement> {
    panel
        .query_selector(".panel-body")
        .ok()
        .flatten()
        .and_then(|el| el.dyn_into::<HtmlElement>().ok())
}

/// TS `measureContentH`：可见子元素跨度 + 上下内距（IR2-F-06；判据 `measure_visible_span`）。
fn measure_content_h(win: &web_sys::Window, body: &HtmlElement) -> f64 {
    let kids = body.children();
    let mut items: Vec<(f64, f64, bool)> = Vec::with_capacity(kids.length() as usize);
    for i in 0..kids.length() {
        let Some(el) = kids
            .item(i)
            .and_then(|el| el.dyn_into::<HtmlElement>().ok())
        else {
            continue;
        };
        let visible = win
            .get_computed_style(&el)
            .ok()
            .flatten()
            .and_then(|cs| cs.get_property_value("display").ok())
            .is_none_or(|d| d != "none");
        items.push((
            f64::from(el.offset_top()),
            f64::from(el.offset_height()),
            visible,
        ));
    }
    if items.is_empty() {
        return 0.0;
    }
    let pad = win
        .get_computed_style(body)
        .ok()
        .flatten()
        .map_or(0.0, |cs| {
            let read = |name: &str| {
                cs.get_property_value(name)
                    .map_or(0.0, |v| or_zero(js_sys::parse_float(&v)))
            };
            read("padding-top") + read("padding-bottom")
        });
    measure_visible_span(&items, pad)
}

/// 正文里卡图异步 load 后合并到下一帧再测缩放（TS `bindBodyLoadRefit`：load 不冒泡，用捕获）。
fn bind_load_refit(p: PanelName, el: &HtmlElement) {
    let panel = el.clone();
    let cb = Closure::<dyn FnMut(Event)>::new(move |ev: Event| {
        let is_img = ev
            .target()
            .and_then(|t| t.dyn_into::<Element>().ok())
            .is_some_and(|t| t.tag_name() == "IMG");
        if !is_img || is_hidden(&panel) {
            return;
        }
        LAYOUT.with_borrow_mut(|st| st.load_dirty[p as usize] = true);
        schedule_pass();
    });
    if let Err(err) =
        el.add_event_listener_with_callback_and_bool("load", cb.as_ref().unchecked_ref(), true)
    {
        leptos::logging::warn!("[hm-ui] 悬浮层面板 load 监听失败：{err:?}");
    }
    // 面板节点的生命期 = 页面生命期（面板常驻 DOM，只切 hidden），回调常驻
    cb.forget();
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_contract::types::{OverlayAnchor, OverlayAnchorEdge};

    fn pos(x: f64, y: f64) -> OverlayPixelPos {
        OverlayPixelPos { x, y, anchor: None }
    }

    fn input(saved: &OverlayPixelPos, def: Xy, width: f64, vw: f64, vh: f64) -> PlaceInput<'_> {
        PlaceInput {
            saved,
            def,
            width,
            pending_w: None,
            scale: 1.0,
            vw,
            vh,
            avoid: &[],
        }
    }

    /// overlayFrameDom「D-7：带锚点的位置换分辨率后仍贴原来那条边」逐条对拍。
    #[test]
    fn anchored_pos_keeps_its_edge_across_resolutions() {
        let saved = OverlayPixelPos {
            x: 1612.0,
            y: 110.0,
            anchor: Some(OverlayAnchor {
                h: OverlayAnchorEdge::Right,
                x: 0.01458,
                y: 0.10185,
            }),
        };
        let origin = Xy { x: 0.0, y: 0.0 };
        let p = place_xy(&input(&saved, origin, 280.0, 1920.0, 1080.0));
        assert_eq!((p.x, p.y), (1612.0, 110.0));
        // 1280×720（自动基准 0.8 → 屏上宽 224）：仍贴右、离右缘约 19px，上缘按比例 73px
        let p = place_xy(&input(&saved, origin, 224.0, 1280.0, 720.0));
        assert_eq!((p.x, p.y), (1037.0, 73.0));
        // 对照：同一个旧像素值在 1280 宽上被夹到 1220
        let legacy = pos(1612.0, 110.0);
        let p = place_xy(&input(&legacy, origin, 224.0, 1280.0, 720.0));
        assert_eq!(p.x, 1220.0);
    }

    /// overlayFrameDom「IR2-F-14」前半：没拖过的面板（{-1,-1}）落在缺省位置。
    #[test]
    fn sentinel_pos_falls_back_to_default() {
        let saved = pos(-1.0, -1.0);
        let p = place_xy(&input(
            &saved,
            Xy {
                x: 1634.0,
                y: 108.0,
            },
            280.0,
            1920.0,
            1080.0,
        ));
        assert_eq!((p.x, p.y), (1634.0, 108.0));
        // 拖动 / 回显后的设置值照常生效（overlayFrameDom 首条末尾）
        let saved = pos(50.0, 60.0);
        let p = place_xy(&input(&saved, Xy { x: 0.0, y: 0.0 }, 280.0, 1920.0, 1080.0));
        assert_eq!((p.x, p.y), (50.0, 60.0));
    }

    #[test]
    fn pending_resize_width_drives_anchor_conversion() {
        // 贴右锚点：提交宽 320（×1）时右缘仍贴住，左缘比按 280 算的左移 40
        let saved = OverlayPixelPos {
            x: 0.0,
            y: 0.0,
            anchor: Some(OverlayAnchor {
                h: OverlayAnchorEdge::Right,
                x: 0.0,
                y: 0.0,
            }),
        };
        let mut i = input(&saved, Xy::default(), 280.0, 1920.0, 1080.0);
        assert_eq!(place_xy(&i).x, 1640.0);
        i.pending_w = Some(320.0);
        assert_eq!(place_xy(&i).x, 1600.0);
    }

    #[test]
    fn mulligan_rects_push_overlapping_panel_below() {
        let saved = pos(-1.0, -1.0);
        let rects = [Rect {
            x: 50.0,
            y: 80.0,
            w: 200.0,
            h: 100.0,
        }];
        let mut i = input(&saved, Xy { x: 100.0, y: 100.0 }, 280.0, 1920.0, 1080.0);
        i.avoid = &rects;
        // 底边 180 + 间距 6
        assert_eq!(place_xy(&i).y, 186.0);
        // 横向不相交：不动
        let far = [Rect {
            x: 600.0,
            y: 80.0,
            w: 200.0,
            h: 100.0,
        }];
        i.avoid = &far;
        assert_eq!(place_xy(&i).y, 100.0);
    }

    #[test]
    fn manual_panel_positions_stay_put_while_mulligan_stats_are_visible() {
        let rects = [Rect {
            x: 50.0,
            y: 80.0,
            w: 200.0,
            h: 100.0,
        }];
        let manual = [
            pos(100.0, 100.0),
            OverlayPixelPos {
                x: -1.0,
                y: -1.0,
                anchor: Some(OverlayAnchor {
                    h: OverlayAnchorEdge::Left,
                    x: 100.0 / 1920.0,
                    y: 100.0 / 1080.0,
                }),
            },
        ];
        for saved in manual {
            let mut i = input(&saved, Xy::default(), 280.0, 1920.0, 1080.0);
            i.avoid = &rects;
            assert_eq!(place_xy(&i), Xy { x: 100.0, y: 100.0 });
        }
    }

    /// overlayR7Dom「IR2-F-04」：1280×800 调度期，缺省对手面板（屏上宽 224）让到留牌评分格下方；调度结束回 80。
    #[test]
    fn opp_panel_yields_below_mulligan_cells_at_1280x800() {
        let (vw, vh) = (1280.0, 800.0);
        let scale = overlay_effective_scale(1.0, vh);
        let w = PANEL_W * scale;
        assert_eq!(w, 224.0);
        let sentinel = pos(-1.0, -1.0);
        let stage = arena_draft_stage_pos(
            Some(&sentinel),
            &arena_draft_stage_rect(vw, vh),
            vw,
            vh,
            VIEW_MARGIN,
        );
        let rects = mulligan_stats_rects(&MulliganRectsInput {
            inner_h: vh,
            stage_x: stage.x,
            stage_y: stage.y,
            count: 4,
            scale: overlay_stage_scale(1.0, 1.0),
        });
        let def = overlay_default_panel_pos(PanelSide::Left, w, vw, vh);
        let mut i = input(&sentinel, def, w, vw, vh);
        i.scale = scale;
        // 调度结束（没有评分格）：上缘 10%
        assert_eq!(place_xy(&i).y, 80.0);
        i.avoid = &rects;
        let want = overlay_panel_top_avoiding(
            Rect {
                x: def.x,
                y: 80.0,
                w,
                h: 0.0,
            },
            &rects,
            AVOID_GAP,
        );
        assert!(want > 80.0, "前置：缺省对手面板压着最左一格");
        assert_eq!(place_xy(&i).y, want);
    }

    /// overlayPanelsIrDom「IR-F-08」：自动高度上限按缩放与上缘折算，放大 / 拖低之后底栏仍在屏内。
    #[test]
    fn auto_max_height_keeps_footer_on_screen() {
        let vh = 1080.0;
        for (top, user) in [(108.0, 1.6), (500.0, 1.3)] {
            let scale = overlay_effective_scale(user, vh);
            let HeightRule::Auto(max_h) = height_rule(-1.0, top, vh, scale) else {
                panic!("自动高度应写上限");
            };
            assert!(
                top + max_h * scale <= vh,
                "top {top} × {user}：底栏落到屏外"
            );
        }
        // 固定高度的面板走自己的夹高路径，上限解除（max-height: none）
        assert!(matches!(
            height_rule(400.0, 108.0, vh, 1.0),
            HeightRule::Fixed(_)
        ));
    }

    #[test]
    fn height_rule_matches_apply_size() {
        // h > 0：固定高，夹进视口剩余 / scale
        assert_eq!(
            height_rule(500.0, 100.0, 1080.0, 1.0),
            HeightRule::Fixed(500.0)
        );
        assert_eq!(
            height_rule(5000.0, 80.0, 1080.0, 2.0),
            HeightRule::Fixed(500.0)
        );
        assert_eq!(
            height_rule(100.0, 100.0, 1080.0, 1.0),
            HeightRule::Fixed(160.0)
        );
        // h <= 0：自动高，上限 = min(82%H, H − top − 边距) / scale，向下取整
        assert_eq!(
            height_rule(-1.0, 108.0, 1080.0, 1.0),
            HeightRule::Auto(885.0)
        );
        assert_eq!(
            height_rule(0.0, 900.0, 1080.0, 1.0),
            HeightRule::Auto(174.0)
        );
    }

    #[test]
    fn trusted_client_area_for_migration() {
        assert!(positions_trusted(true, false, 1920.0, 1080.0));
        assert!(positions_trusted(false, true, 400.0, 300.0));
        assert!(!positions_trusted(false, false, 1920.0, 1080.0));
        assert!(!positions_trusted(true, false, 399.0, 1080.0));
        assert!(!positions_trusted(true, false, 1920.0, 299.0));
    }

    #[test]
    fn load_refit_explicit_height_rule() {
        let d = PanelName::Deck;
        assert!(load_explicit_h(
            Some(PanelName::Opp),
            PanelName::Bg,
            -1.0,
            -1.0
        ));
        assert!(!load_explicit_h(
            Some(PanelName::Bg),
            PanelName::Bg,
            500.0,
            500.0
        ));
        assert!(load_explicit_h(None, d, 500.0, -1.0));
        assert!(!load_explicit_h(None, d, -1.0, 500.0));
        assert!(load_explicit_h(None, PanelName::Opp, -1.0, 500.0));
        assert!(!load_explicit_h(None, PanelName::Bg, 500.0, 500.0));
    }

    #[test]
    fn parse_float_fallback_is_zero_for_nan() {
        assert_eq!(or_zero(f64::NAN), 0.0);
        assert_eq!(or_zero(4.5), 4.5);
        assert_eq!(or_zero(0.0), 0.0);
    }

    #[test]
    fn integral_css_numbers_format_without_float_machinery() {
        assert_eq!(css_num(100.0), "100");
        assert_eq!(css_num(-3.0), "-3");
        assert_eq!(css_num(-0.0), "0");
        assert_eq!(px(1612.0), "1612px");
    }

    #[test]
    fn prop_names_are_the_css_properties_ts_writes() {
        let names: Vec<&str> = [
            Prop::FontSize,
            Prop::Left,
            Prop::Top,
            Prop::Width,
            Prop::Height,
            Prop::MaxHeight,
            Prop::Transform,
            Prop::Position,
            Prop::BodyZoom,
        ]
        .iter()
        .map(|p| p.css())
        .collect();
        assert_eq!(names.len(), PROP_COUNT);
        assert_eq!(
            names,
            [
                "font-size",
                "left",
                "top",
                "width",
                "height",
                "max-height",
                "transform",
                "position",
                "--body-zoom"
            ]
        );
    }

    #[test]
    fn panel_index_order_matches_hotkey_table() {
        for (i, p) in PANELS.iter().enumerate() {
            assert_eq!(*p as usize, i);
        }
    }

    /// r15 ②：`settle_once` 幂等——连调两次纪元只加一，首次调用让卡组 / 对手正文 zoom 重测。
    /// 先占住 rAF 排程位（`scheduled = true`），`request_refit` 只记脏、不在原生测试里调 `requestAnimationFrame`。
    #[test]
    fn settle_once_bumps_the_epoch_only_once() {
        LAYOUT.with_borrow_mut(|st| {
            st.scheduled = true;
            st.zoom_dirty = [false; 4];
        });
        let settled = SETTLED.with(Clone::clone);
        assert_eq!(settled.get_untracked(), 0);
        settle_once();
        settle_once();
        assert_eq!(settled.get_untracked(), 1, "只加一次");
        let dirty = LAYOUT.with_borrow(|st| st.zoom_dirty);
        assert!(dirty[PanelName::Deck as usize] && dirty[PanelName::Opp as usize]);
        LAYOUT.with_borrow_mut(|st| st.zoom_dirty = [false; 4]);
        settle_once();
        assert_eq!(
            LAYOUT.with_borrow(|st| st.zoom_dirty),
            [false; 4],
            "第二次起不再排重测"
        );
        assert_eq!(settled.get_untracked(), 1);
        LAYOUT.with_borrow_mut(|st| st.scheduled = false);
    }

    /// NEW-r15a-ovl-perf-1-01：换语言 / 强制配色开关经 `restyle` 每次都换一代——订阅纪元的量宽读者重跑（这里用 Memo
    /// 代 Effect）、卡组 / 对手正文 zoom 排重测；与「样式表落定只补一次」互不吞：首帧先换过语言，落定照样再换一代。
    #[test]
    fn restyle_bumps_every_time_and_settle_once_still_fires() {
        LAYOUT.with_borrow_mut(|st| {
            st.scheduled = true;
            st.zoom_dirty = [false; 4];
        });
        let owner = Owner::new();
        owner.with(|| {
            let runs = Memo::new(move |prev: Option<&u32>| {
                track_settled();
                prev.map_or(0, |n| n + 1)
            });
            assert_eq!(runs.get(), 0);
            restyle();
            assert_eq!(settled_epoch(), 1);
            assert_eq!(runs.get(), 1, "换语言：量宽读者重跑");
            let dirty = LAYOUT.with_borrow(|st| st.zoom_dirty);
            assert!(dirty[PanelName::Deck as usize] && dirty[PanelName::Opp as usize]);
            settle_once();
            assert_eq!(settled_epoch(), 2, "样式表落定不因先换过代被吞");
            settle_once();
            assert_eq!(settled_epoch(), 2, "落定只补一次");
            restyle();
            assert_eq!(settled_epoch(), 3, "强制配色开关：再换一代");
            assert_eq!(runs.get(), 2, "中间没人读：脏了只重跑一次");
        });
        LAYOUT.with_borrow_mut(|st| st.scheduled = false);
    }

    /// r15（布局抖动）：签名不变就不量（`measure` 不被调用 = 不读 `offsetHeight`、不强制布局）；签名变了才量一次。
    #[test]
    fn counter_slot_measures_only_when_the_signature_changes() {
        let calls = std::cell::Cell::new(0_u32);
        let read = |v: (usize, f64)| {
            calls.set(calls.get() + 1);
            v
        };
        let mut slot = CounterSlot::default();
        assert!(
            slot.refit("a".to_owned(), || read((3, 40.0))),
            "首帧必量、必重测"
        );
        assert_eq!(calls.get(), 1);
        assert!(
            !slot.refit("a".to_owned(), || read((9, 99.0))),
            "签名不变：沿用读数"
        );
        assert_eq!(calls.get(), 1, "签名不变不读布局");
        assert!(
            !slot.refit("b".to_owned(), || read((3, 40.0))),
            "纯数值刷新：量了、高没变"
        );
        assert_eq!(calls.get(), 2);
        assert!(slot.refit("c".to_owned(), || read((3, 58.0))), "高变了");
        assert!(!slot.refit("c".to_owned(), || read((3, 58.0))));
        assert_eq!(calls.get(), 3);
    }

    /// r15（布局抖动）：读数是签名的函数时（签名覆盖宿主高度的全部输入），逐轮判定与改前「每轮都量」完全一致——
    /// 落到 `fit_bodies_zoom` 的任务集合不变，最终 zoom 不变。
    #[test]
    fn counter_slot_matches_measuring_every_pass() {
        let reading = |sig: &str| (sig.len() % 3, if sig.contains('x') { 58.0 } else { 40.0 });
        let seq = ["a", "a", "ab", "ax", "ax", "a", "abc", "abc", "x", "a", "a"];
        let mut slot = CounterSlot::default();
        let mut every_pass: Option<(usize, f64)> = None;
        for sig in seq {
            let next = reading(sig);
            let want = every_pass.is_none_or(|prev| counter_host_needs_refit(prev, next));
            if want {
                every_pass = Some(next);
            }
            assert_eq!(slot.refit(sig.to_owned(), || reading(sig)), want, "{sig}");
        }
    }

    /// r15（布局抖动）+ s3（A10 由源码锁改行为）：计数徽章宿主先算签名、签名变了才读高（`read` = `offsetHeight`，强制
    /// 布局）；自动高的面板不算签名、不读高，格子清回首帧态（切成固定高后第一次量必重测）；独立窗不看另一侧徽章。
    #[test]
    fn counter_reads_happen_only_behind_the_signature() {
        let log = RefCell::new(Vec::<String>::new());
        let content = Cell::new("a");
        let run =
            |solo: Option<PanelName>, explicit_h: (f64, f64), slots: &mut [CounterSlot; 4]| {
                counters_refit_with(
                    solo,
                    explicit_h,
                    slots,
                    Some,
                    |id| {
                        log.borrow_mut().push(format!("sig {id}"));
                        format!("{id}:{}", content.get())
                    },
                    |id| {
                        log.borrow_mut().push(format!("read {id}"));
                        (2, 40.0)
                    },
                )
            };
        let (deck, opp) = (PanelName::Deck, PanelName::Opp);
        let fixed = (300.0, 300.0);
        let mut slots: [CounterSlot; 4] = Default::default();
        assert_eq!(run(None, fixed, &mut slots), [(deck, true), (opp, true)]);
        assert_eq!(
            log.take(),
            [
                "sig deck-counters",
                "read deck-counters",
                "sig opp-counters",
                "read opp-counters"
            ],
            "签名 → 量闭包里读"
        );
        assert_eq!(run(None, fixed, &mut slots), [(deck, false), (opp, false)]);
        assert_eq!(
            log.take(),
            ["sig deck-counters", "sig opp-counters"],
            "签名不变不读高"
        );
        content.set("b");
        assert_eq!(run(None, fixed, &mut slots), [(deck, false), (opp, false)]);
        assert_eq!(log.take().len(), 4, "签名变了才读，高没变不重测");
        // 卡组面板切成自动高：不算签名、不读高、格子清回首帧态
        assert_eq!(run(None, (0.0, 300.0), &mut slots), [(opp, false)]);
        assert_eq!(log.take(), ["sig opp-counters"]);
        assert!(slots[deck as usize].key.is_none() && slots[deck as usize].sig.is_empty());
        // 切回固定高后第一次量必重测
        assert_eq!(run(None, fixed, &mut slots), [(deck, true), (opp, false)]);
        assert_eq!(
            log.take(),
            [
                "sig deck-counters",
                "read deck-counters",
                "sig opp-counters"
            ]
        );
        // 独立对手窗：不看我方徽章（也不清它的格子）
        assert_eq!(run(Some(opp), (0.0, 0.0), &mut slots), [(opp, false)]);
        assert_eq!(log.take(), ["sig opp-counters"]);
        assert!(slots[deck as usize].key.is_some());
        // 判定口径同 `fit_zoom` 排缩放任务（同一个 `load_explicit_h`）
        assert!(load_explicit_h(Some(opp), opp, 0.0, 0.0));
        assert!(!load_explicit_h(None, deck, 0.0, 300.0));
        assert!(load_explicit_h(None, opp, 0.0, 300.0));
    }

    /// r15 s3（A10 由源码锁改行为）：[`on_frame`] 同一帧登记的任务只排一次 rAF、在一个回调里按登记先后执行（#11
    /// 「先落位、再量宽」）；队列先整条取出再执行（回调里再登记不撞 `RefCell` 借用），回调里登记的进下一帧、另排一次。
    /// 各调用点（落位 / 命中采样 / 错排 / 副标题量宽）经 `on_frame` 排而不各自排 rAF 是写法约束，不再锁源码文本。
    #[test]
    fn frame_jobs_share_one_animation_frame() {
        thread_local! {
            static ARMED: Cell<u32> = const { Cell::new(0) };
            static RAN: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
        }
        fn arm() {
            ARMED.set(ARMED.get() + 1);
        }
        fn job(name: &'static str) -> Box<dyn FnOnce()> {
            Box::new(move || RAN.with_borrow_mut(|r| r.push(name)))
        }
        push_frame_job(job("落位"), arm);
        push_frame_job(job("错排"), arm);
        push_frame_job(
            Box::new(|| {
                RAN.with_borrow_mut(|r| r.push("量宽"));
                push_frame_job(job("下一帧"), arm);
            }),
            arm,
        );
        assert_eq!(ARMED.get(), 1, "同一帧只排一次 rAF");
        run_frame();
        assert_eq!(RAN.with_borrow(Clone::clone), ["落位", "错排", "量宽"]);
        assert_eq!(ARMED.get(), 2, "回调里登记的任务进下一帧、另排一次");
        run_frame();
        assert_eq!(
            RAN.with_borrow(Clone::clone),
            ["落位", "错排", "量宽", "下一帧"]
        );
        assert!(FRAME_JOBS.with_borrow(Vec::is_empty));
        assert_eq!(ARMED.get(), 2);
    }

    /// ovl-early：落位 Effect 只换 `seq` 的同内容帧不排落位；段内容 / 热键收起 / 客户区变了才排。探针 Memo 拉取写法
    /// （`ImmediateEffect` 体内首次读 Memo 会同步重入卡死，见 ctx.rs `frame_seq_subscribers_follow_every_frame`）。
    #[test]
    fn layout_pass_skips_frames_with_unchanged_inputs() {
        use std::sync::atomic::{AtomicU32, Ordering};
        static PASSES: AtomicU32 = AtomicU32::new(0);
        let owner = Owner::new();
        owner.with(|| {
            let state: crate::state::FrameSignal<super::super::frame::OverlayState> =
                RwSignal::new(None);
            let frame = super::super::ctx::OverlayFrame::new(state);
            // 面板读过 `counters` 段：分段器替它比
            frame.counters.with_untracked(|_| ());
            let hidden = RwSignal::new([false; 4]);
            let size = ArcRwSignal::new((800.0, 600.0));
            let sz = size.clone();
            let probe = Memo::new(move |prev: Option<&PassKey>| {
                pass_step(prev.copied(), frame, hidden, &sz, || {
                    PASSES.fetch_add(1, Ordering::Relaxed);
                })
            });
            let passes = || {
                probe.get();
                PASSES.load(Ordering::Relaxed)
            };
            assert_eq!(passes(), 1, "首跑排一次");
            state.set(super::super::ctx::epoch_test_frame(1, 5));
            assert_eq!(passes(), 2, "首帧：有无帧翻转");
            state.set(super::super::ctx::epoch_test_frame(2, 5));
            assert_eq!(passes(), 2, "只换 seq：不排");
            state.set(super::super::ctx::epoch_test_frame(3, 6));
            assert_eq!(passes(), 3, "段内容变了：排");
            hidden.set([true, false, false, false]);
            assert_eq!(passes(), 4, "热键收起变了：排");
            size.set((1024.0, 768.0));
            assert_eq!(passes(), 5, "客户区变了：排");
            state.set(super::super::ctx::epoch_test_frame(4, 6));
            assert_eq!(passes(), 5, "又一帧同内容：不排");
        });
    }
}
