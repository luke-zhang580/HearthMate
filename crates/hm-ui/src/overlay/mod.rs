//! 悬浮层正式实现（WASM 批 4 / 批 5 悬浮层面板，WASM-BRIEF-w4）：全屏悬浮层 + 4 扇独立面板窗（`?panel=deck|opp|bg|arena`）
//! 共用这一个入口 [`page`]。r15 起这就是出货悬浮层：TS 悬浮层（原 `src/renderer/overlay.html` + `overlay.entry.ts`）与试用开关
//! `overlayEngine` 已删，宿主 `OVERLAY_PAGE` 恒为 hm-ui 的 `overlay.html`（`crates/hm-app/src/windows.rs`）。
//!
//! 壳（w4-shell，本文件 + `frame` / `ctx` / `phase` / `route` / `host` / `hotkey` / `chime` / `replay`）只做接线：
//! 整帧 → 悬浮层投影 [`frame::OverlayState`]（合帧器只拷它的 25 个键）→ 子树记忆 [`ctx::OverlayFrame`] → 经
//! [`ctx::OverlayCtx`] 交给各面板；根属性（`html[data-locked]` / `body[data-phase]` …）、折叠表的跨局记账、热键收起、
//! Alt 窥视、提示音、皮肤注入（`skin::install_with` + `skin::overlay_vm`）、回放驱动都在壳里。面板内部交给面板包：
//!
//! | 模块 | 包 | 内容 |
//! | --- | --- | --- |
//! | `layout` / `drag` / `hit` | w4-frame | 落位 / 缩放 / 正文 zoom、拖拽 / 拉伸（`drag::bind_stage_drag`）、穿透与命中矩形 |
//! | `geometry` | w4-geom | `shared/overlay/geometry.ts` 纯函数 |
//! | `tools` / `tools_pop` / `legend` / `calib` / `streamer` / `tip` | w4-tools | 工具条与弹层、图例、校准层、主播遮罩、`#hm-tip` |
//! | `deck/` | w4-deck | `#deck-panel` |
//! | `opp/` | w4-opp-a | `#opp-panel` |
//! | `hud/` | w4-opp-b | HUD 区块（奥秘 / 墓地 / 持续物 / 入场序 / 发现 / 血量）+ `#secret-cands` |
//! | `badges` | w4-badges | `#deck-counters` / `#opp-counters` |
//! | `stage/` | w4-stage | `#mulligan-stage`、`#opp-hand-markers` |
//! | `zoom` | w4-zoom | `#card-pop`（卡牌大图悬浮层版、协同高亮、内存读卡悬停、meta 行） |
//! | `bg/` | w5-bg | `#bg-panel` |
//! | `arena/` | w5-arena | `#arena-draft-panel`、`#arena-draft-stage` |
//!
//! 面板包需要新子模块时在自己目录的 `mod.rs` 里声明，不改本文件。
//!
//! body 直接子节点的顺序同 TS `overlay.html` 2147 行起：图标 sprite（`boot` 注入）→ `#calib-zones` → `#streamer-mask` →
//! `#streamer-mask-bg` → `#deck-panel` → `#opp-panel` → `#arena-draft-panel` → `#arena-draft-stage` → `#mulligan-stage` →
//! `#bg-panel` → `#opp-hand-markers` → `#secret-cands` → `#card-pop` → `#hm-tip`。独立面板窗是同一份 DOM：别的面板照样
//! 留在 DOM 里带 `hidden`（`ctx::panel_root_class`）。`?frames=N`（N > 0）时另有回放打点节点 `#hm-perf`（`replay`，只在测量包里：feature `replay`，W10）。
//!
//! 致命兜底走悬浮层分支（[`page`] 开头 `fatal::set_overlay_host`，r14 对等审计 a #7 / #8）：启动失败（`get-state` 失败 /
//! 快照解不进投影）、运行期异常与 panic 都落 TS 同形的左上角 `#overlay-fatal` 一行（穿透、不造按钮，运行期异常 8 s 收起），
//! 不用主窗的通栏 `#fatal-banner`；全屏层 panic 时先发一条空矩形的 `overlay-set-ignore` 放开宿主命中矩形。

mod arena;
mod badges;
mod bg;
mod calib;
mod chime;
mod ctx;
mod deck;
mod drag;
mod frame;
mod geometry;
mod hit;
mod host;
mod hotkey;
mod hud;
mod layout;
mod legend;
mod opp;
mod phase;
// 回放驱动只进测量包（feature `replay`，W10）与原生单测；出货包不带，生产路径不调它
#[cfg(any(test, feature = "replay"))]
mod replay;
mod route;
mod stage;
mod streamer;
mod tip;
mod tools;
mod tools_pop;
mod zoom;

use std::cell::Cell;
use std::rc::Rc;

use leptos::prelude::*;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Element, MutationObserver, MutationObserverInit, MutationRecord, Node};

use self::ctx::{OverlayCtx, OverlayFrame, OverlayUi, PanelName};
pub(crate) use self::frame::{
    OverlayState, OvlBoard, OvlBoardMinion, OvlDeck, OvlGame, OvlOpp, OvlSettings,
};
use crate::boot::{Params, Ready};
use crate::i18n::Tr;
use crate::skin;
use crate::state::{self, FrameSignal};

/// 协同高亮重涂 / 卡牌大图锚点核对的排期（TS `renderOverlayFrame` 末尾 `anyDirty` 时的 `reconcileCardPop` +
/// `popSynergy.repaint` + `applyMemHover`）：同一帧多次请求只排一只 rAF。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct RepaintPlan {
    /// 已排 rAF、尚未执行
    scheduled: bool,
    /// 本轮有宿主帧到达：锚点核对由卡牌大图宿主按同一帧 seq 做（`OverlayCardZoomHost`），这里不重复
    frame: bool,
    /// 本轮有本地重建（不经宿主帧的面板 DOM 增删，[`observe_local_rebuilds`]）
    local: bool,
}

impl RepaintPlan {
    /// 记一次请求；返回要不要新排一只 rAF。
    fn request(&mut self, local: bool) -> bool {
        if local {
            self.local = true;
        } else {
            self.frame = true;
        }
        !std::mem::replace(&mut self.scheduled, true)
    }

    /// rAF 到点：复位，返回这一轮要不要由这里核对卡牌大图锚点（只有本地重建、没有宿主帧时）。
    fn take(&mut self) -> bool {
        let reconcile = self.local && !self.frame;
        *self = Self::default();
        reconcile
    }
}

thread_local! {
    static REPAINT: Cell<RepaintPlan> = const {
        Cell::new(RepaintPlan {
            scheduled: false,
            frame: false,
            local: false,
        })
    };
}

/// 排一次重涂（rAF：本帧面板渲染副作用已落到 DOM）。`local` = 本地重建（顺带核对卡牌大图锚点）。
fn request_repaint(local: bool) {
    let mut plan = REPAINT.get();
    let arm = plan.request(local);
    REPAINT.set(plan);
    if arm {
        request_animation_frame(run_repaint);
    }
}

/// TS 同序：先核对卡牌大图锚点（跟随 / 找回 / 锚点丢了收起），再按缓存键重涂协同高亮与内存读卡悬停；最后核对自绘 tip
/// 的锚点（悬停行被带键 `<For>` 挪位就跟、被摘掉就收，NEW-r15a-ovl-perf-2-03）。
fn run_repaint() {
    let mut plan = REPAINT.get();
    let reconcile = plan.take();
    REPAINT.set(plan);
    if reconcile {
        zoom::reconcile_card_pop();
    }
    zoom::synergy_repaint();
    tip::follow_anchor();
}

/// 每帧到达后重涂协同高亮（锚点核对由卡牌大图宿主按同一 seq 做）。ovl-early：只换 seq 的同内容帧不重涂（键 = 帧内容
/// 纪元，与卡牌大图宿主同键，`RepaintPlan` 的「有宿主帧」两边一致；本地重建另由 [`observe_local_rebuilds`] 排）。内存
/// 读卡悬停在 rAF 里现查整帧的 `hs.memReader`：先把 `hs` 段读一次登记进分段器，悬停换牌必涨纪元。
fn install_synergy_repaint(seq: Memo<i64>) {
    if let Some(ctx) = use_context::<OverlayCtx>() {
        ctx.frame.hs.with_untracked(|_| ());
    }
    Effect::new(move |prev| repaint_step(prev, seq, || request_repaint(false)));
}

/// 协同重涂 Effect 的一步：订阅 `seq`，帧内容纪元变了才 `act`。
fn repaint_step(prev: Option<u32>, seq: Memo<i64>, act: impl FnOnce()) -> u32 {
    crate::state::track_value(&seq);
    crate::state::on_key_change(prev, ctx::content_epoch(), act)
}

/// 自己会增删子节点、又不是面板内容的子树：卡牌大图（裁行、文字浮窗）、自绘 tip、回放打点。它们的变化由重涂 / 核对 /
/// 悬停本身引起，不算本地重建（防自激）。回放打点 `#hm-perf` 只在测量包里有（feature `replay`，W10），出货包的选择器
/// 不带它（审阅 work-fe：出货悬浮层包里不留测量件的字样）。
#[cfg(not(feature = "replay"))]
const SELF_MANAGED_SEL: &str = "#card-pop, #hm-tip";
#[cfg(feature = "replay")]
const SELF_MANAGED_SEL: &str = "#card-pop, #hm-tip, #hm-perf";

/// 本地重建（r14 对等审计 a #136、c C-75）：折叠头、区块弹层翻格、墓地折叠、战棋随从池档 / 切种族 / 「上次战斗」展开
/// 这类纯视图状态变化会增删面板行，却不经宿主帧——新建的行没有 `.synergy*` 与内存悬停高亮，钉住的卡牌大图还按旧矩形
/// 停在被摘掉的行旁，要等下一条宿主推送（安静回合可能数秒）。TS 这些路径都同步 `render()`，帧末 `anyDirty` 时重涂。
///
/// 这里不逐个接视图信号（各面板的视图状态是面板包私有的），而是观察 `<body>` 子树的**子节点增删**：有一条不在
/// [`SELF_MANAGED_SEL`] 里就排一次重涂 + 锚点核对；与宿主帧落在同一帧时合并成一次（核对交给卡牌大图宿主）。不看属性：
/// 重涂只改 class、核对只改 `#card-pop` 的 style，看属性会自激。热键收起只翻面板根的 class、不增删行，协同 class 原样留着，
/// 不需要重涂。
fn observe_local_rebuilds() {
    let Some(body) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.body())
    else {
        return;
    };
    let cb = Closure::<dyn FnMut(JsValue)>::new(move |records: JsValue| {
        on_local_mutations(&records);
    });
    match MutationObserver::new(cb.as_ref().unchecked_ref()) {
        Ok(observer) => {
            let init = MutationObserverInit::new();
            init.set_subtree(true);
            init.set_child_list(true);
            if let Err(err) = observer.observe_with_options(&body, &init) {
                leptos::logging::warn!("[hm-ui] 本地重建观察启动失败：{err:?}");
            }
        }
        // 无 MutationObserver 的宿主：退化为只跟宿主帧
        Err(err) => leptos::logging::warn!("[hm-ui] 本地重建观察不可用：{err:?}"),
    }
    // 观察器与回调与页面同寿
    cb.forget();
}

fn on_local_mutations(records: &JsValue) {
    let Some(list) = records.dyn_ref::<js_sys::Array>() else {
        return;
    };
    let local = list.iter().any(|rec| {
        rec.unchecked_into::<MutationRecord>()
            .target()
            .is_some_and(|t| !self_managed(&t))
    });
    if local {
        request_repaint(true);
    }
}

/// 变更落在 [`SELF_MANAGED_SEL`] 的子树里（文本节点按父元素判）。
fn self_managed(node: &Node) -> bool {
    let el = match node.dyn_ref::<Element>() {
        Some(el) => Some(el.clone()),
        None => node.parent_element(),
    };
    el.is_some_and(|el| matches!(el.closest(SELF_MANAGED_SEL), Ok(Some(_))))
}

/// `document.fonts.ready` 落定后补量一次（[`layout::settle_once`]）。悬浮层没有 `@font-face`（CSP 禁外部字体，
/// `--hm-font` 只是系统字体栈），`ready` 实际随即落定；真正晚到的是 `boot::prepare_document` 异步插入的样式表（闸门
/// 全开才调这里）。留着这一拍只为日后引入 Web 字体时不漏量。经 `Reflect` 取，不新增 web-sys 的 `FontFaceSet` 特性；
/// 取不到 `fonts`（不支持 CSS Font Loading）或 `ready` 不是 Promise 时直接补量。
fn settle_after_fonts() {
    let fonts_ready = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| js_sys::Reflect::get(&d, &JsValue::from_str("fonts")).ok())
        .filter(JsValue::is_object)
        .and_then(|f| js_sys::Reflect::get(&f, &JsValue::from_str("ready")).ok())
        .and_then(|r| r.dyn_into::<js_sys::Promise>().ok());
    match fonts_ready {
        Some(promise) => crate::bridge::on_settle(&promise, |_settled| layout::settle_once()),
        None => layout::settle_once(),
    }
}

/// 悬浮层页面（全屏悬浮层与独立面板窗共用）。入口签名同 PoC，`lib.rs` 不改。
pub fn page(params: Params, ready: Rc<Ready>) -> impl IntoView {
    let solo = route::solo_panel();
    // 致命兜底改走悬浮层分支（`#overlay-fatal` 一行；全屏层 panic 时放开命中矩形）
    crate::fatal::set_overlay_host(solo.is_none());
    // 首帧前用启动字典：缺键写空串，不把键名闪给用户（面板首帧前都带 hidden）
    let tr = Tr::boot();
    let state: FrameSignal<OverlayState> = RwSignal::new(None);
    let ctx = OverlayCtx {
        state,
        tr,
        solo,
        frame: OverlayFrame::new(state),
        ui: OverlayUi::new(),
    };
    provide_context(ctx);
    // 两窗通用的取词句柄（`components::use_tr()`，卡牌行 / 卡牌大图用）
    provide_context(tr);

    // 本窗口的皮肤分片（子树记忆：分片没换不通知，皮肤注入的 Effect 只在分片 / 系统深浅色变了时跑）
    let skin_frame = ctx::subtree(state, |s| s.skin.as_ref());
    skin::install_with(skin_frame.into(), skin::overlay_vm, tr);
    phase::install(ctx, skin_frame);
    hotkey::install(ctx);
    chime::install(ctx);
    hit::install_hit_testing(ctx.frame.locked, ctx.ui.peek);
    tools::install_tool_delegates();
    tip::install_tips();
    install_synergy_repaint(ctx.frame.seq);
    observe_local_rebuilds();

    // 致命兜底的文案随字典（panic 路径不读信号，只读这份抄本）
    Effect::new(move |_| crate::fatal::remember_dict(tr.tracked()));
    state::start_frames(state, tr, params.tauri, &params.lang, move |err| {
        crate::fatal::remember_dict(tr.now());
        crate::fatal::show_fatal(crate::fatal::FatalKind::Init, &err);
    });
    // 就绪闸门：首帧上屏（回放驱动据此开始计时）。报过一次就不再读 `state`——本轮没有订阅任何信号，Effect 自动退订，
    // 不再每帧为幂等的 `frame_done` 跑一遍（r15 ④）
    {
        let ready = Rc::clone(&ready);
        let framed = Cell::new(false);
        Effect::new(move |_| {
            if framed.get() {
                return;
            }
            if state.with(Option::is_some) {
                framed.set(true);
                ready.frame_done();
            }
        });
    }
    // 样式表落定后补量一次（胶囊宽、头部胶囊摘除、正文 zoom、对手手牌错排、计数徽章；r15 ②）：TS 的样式表是阻塞渲染的
    // 静态 `<link>`，resize 时 `scheduleRender` 整体重量；这里样式表由 `prepare_document` 异步插入，闸门全开（样式表
    // 落定 + 图标注入 + 首帧上屏）后的下一帧补量（`document.fonts.ready` 见 [`settle_after_fonts`]）
    ready.on_all(|| request_animation_frame(settle_after_fonts));
    // 对局中开 / 关 Windows 高对比（`@media (forced-colors)`：胶囊已知态左边框 1px → 3px 等）：文本不变、盒子变了，
    // 换一代样式让量宽读者重量（NEW-r15a-ovl-perf-1-01）
    crate::skin::on_media_change("(forced-colors: active)", layout::restyle);
    // 回放驱动（`?frames=N`）：只在测量包里（W10）
    #[cfg(any(test, feature = "replay"))]
    replay::start(&params, ready, state);

    let deck_solo = solo == Some(PanelName::Deck);
    let opp_solo = solo == Some(PanelName::Opp);
    let bg_solo = solo == Some(PanelName::Bg);
    let arena_solo = solo == Some(PanelName::Arena);
    // 面板与舞台各自返回 AnyView：根的 build/rebuild 不再展开所有面板的泛型子树。
    // 边界只在常驻组件初始化时建立；内部 Memo、For 和按显隐更新的粒度保持不变。
    view! {
        <calib::CalibZones/>
        <streamer::StreamerMasks/>
        <deck::DeckPanel solo=deck_solo/>
        <opp::OppPanel solo=opp_solo/>
        <arena::ArenaDraftPanel solo=arena_solo/>
        <arena::ArenaStage/>
        <stage::MulliganStage/>
        <bg::BgPanel solo=bg_solo/>
        <stage::OppHandMarkers/>
        <hud::SecretCandsFloat/>
        <zoom::OverlayZoom/>
        // 自绘 tooltip（§6.10）：锁定穿透时按住 Alt 由 w4-frame 按坐标唤出；pointer-events: none，不参与穿透判定
        <div id="hm-tip" class="tip" role="tooltip" hidden></div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 本文件里某个函数的源码（`fn name(` 到下一个顶格 `}`），源码锁用。
    fn fn_body(name: &str) -> &'static str {
        const SRC: &str = include_str!("mod.rs");
        let head = format!("fn {name}(");
        let Some(start) = SRC.find(&head) else {
            panic!("找不到 {head}");
        };
        let rest = &SRC[start..];
        &rest[..rest.find("\n}\n").unwrap_or(rest.len())]
    }

    /// 审计 a #136 / c C-75：同一帧的请求合并成一只 rAF；只有本地重建时由这里核对卡牌大图锚点，有宿主帧时交给卡牌大图
    /// 宿主（不重复核对）；每轮执行后复位。
    #[test]
    fn repaint_plan_merges_and_reconciles_only_local_rebuilds() {
        let mut plan = RepaintPlan::default();
        assert!(plan.request(false), "首个请求排 rAF");
        assert!(!plan.request(true), "同一帧合并");
        assert!(!plan.take(), "有宿主帧：锚点核对交给卡牌大图宿主");
        assert_eq!(plan, RepaintPlan::default());
        assert!(plan.request(true));
        assert!(!plan.request(true));
        assert!(plan.take(), "只有本地重建：这里核对锚点");
        assert!(plan.request(false));
        assert!(!plan.take(), "只有宿主帧：只重涂");
    }

    /// A10 白名单：W 待 hm-browser 场景替代：本地重建（展开 / 折叠一块面板）→ 下一帧卡牌大图锚点被核对、协同高亮重涂一次，
    /// 改 `data-*` 属性不触发（不自激）。
    ///
    /// 审计 a #136 / c C-75（源码锁）：壳装上本地重建观察；只看子节点增删、不看属性（防自激），卡牌大图 / tip / 回放打点
    /// 子树排除；rAF 里先核对锚点再重涂（TS 同序）。
    #[test]
    fn local_rebuilds_trigger_repaint_and_reconcile() {
        let page = fn_body("page");
        assert!(page.contains("install_synergy_repaint(ctx.frame.seq)"));
        assert!(page.contains("observe_local_rebuilds()"));
        let observe = fn_body("observe_local_rebuilds");
        assert!(observe.contains("set_subtree(true)") && observe.contains("set_child_list(true)"));
        assert!(!observe.contains("set_attributes"), "看属性会自激");
        for sel in ["#card-pop", "#hm-tip"] {
            assert!(SELF_MANAGED_SEL.split(", ").any(|s| s == sel), "{sel}");
        }
        // 回放打点节点只在测量包里有：开 `replay` 时排除它，出货包的选择器不带这个字样
        assert_eq!(
            SELF_MANAGED_SEL.split(", ").any(|s| s == "#hm-perf"),
            cfg!(feature = "replay"),
            "#hm-perf 只随 feature replay 进选择器"
        );
        assert!(fn_body("on_local_mutations").contains("request_repaint(true)"));
        let run = fn_body("run_repaint");
        let reconcile = run.find("zoom::reconcile_card_pop()");
        let repaint = run.find("zoom::synergy_repaint()");
        assert!(
            matches!((reconcile, repaint), (Some(c), Some(r)) if c < r),
            "先核对锚点再重涂"
        );
    }

    /// ovl-early：协同重涂只在帧内容纪元变了时排（只换 seq 的同内容帧不排）；`hs` 段登记后内存读卡悬停换牌也涨纪元。
    #[test]
    fn synergy_repaint_skips_frames_with_unchanged_content() {
        use std::sync::atomic::{AtomicU32, Ordering};
        use std::sync::Arc;
        static REPAINTS: AtomicU32 = AtomicU32::new(0);
        let owner = Owner::new();
        owner.with(|| {
            let state: FrameSignal<OverlayState> = RwSignal::new(None);
            let frame = OverlayFrame::new(state);
            frame.hs.with_untracked(|_| ());
            let seq = frame.seq;
            let probe = Memo::new(move |prev: Option<&u32>| {
                repaint_step(prev.copied(), seq, || {
                    REPAINTS.fetch_add(1, Ordering::Relaxed);
                })
            });
            let repaints = || {
                probe.get();
                REPAINTS.load(Ordering::Relaxed)
            };
            assert_eq!(repaints(), 1, "首跑");
            state.set(ctx::epoch_test_frame(1, 5));
            assert_eq!(repaints(), 2, "首帧");
            let before = ctx::content_epoch();
            state.set(ctx::epoch_test_frame(2, 5));
            assert_eq!(ctx::content_epoch(), before, "只换 seq：纪元不涨");
            assert_eq!(repaints(), 2, "只换 seq：不重涂");
            let mut hover = (*ctx::epoch_test_frame(3, 5).expect("有帧")).clone();
            hover.hs.mem_reader =
                serde_json::from_value(serde_json::json!({ "hoverCardId": "CS2_029" })).ok();
            state.set(Some(Arc::new(hover)));
            assert_eq!(repaints(), 3, "内存读卡悬停换牌：重涂");
            state.set(ctx::epoch_test_frame(4, 5));
            assert_eq!(repaints(), 4, "悬停撤掉：重涂");
            state.set(ctx::epoch_test_frame(5, 5));
            assert_eq!(repaints(), 4, "同内容：不重涂");
        });
    }
}
