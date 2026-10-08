//! 悬浮层正式实现（WASM 批 4 / 批 5 悬浮层面板，WASM-BRIEF-w4）：全屏悬浮层 + 4 扇独立面板窗（`?panel=deck|opp|bg|arena`）
//! 共用这一个入口 [`page`]。本波不切发布——出货仍是 TS 悬浮层（`src/renderer/overlay.html` + `overlay.entry.ts`）。
//!
//! 壳（w4-shell，本文件 + `frame` / `ctx` / `phase` / `route` / `host` / `hotkey` / `chime` / `replay`）只做接线：
//! 整帧 → 悬浮层投影 [`frame::OverlayState`]（合帧器只拷它的 24 个键）→ 子树记忆 [`ctx::OverlayFrame`] → 经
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
//! 留在 DOM 里带 `hidden`（`ctx::panel_root_class`）。`?frames=N`（N > 0）时另有回放打点节点 `#hm-perf`（`replay`）。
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
use self::frame::OverlayState;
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

/// TS 同序：先核对卡牌大图锚点（跟随 / 找回 / 锚点丢了收起），再按缓存键重涂协同高亮与内存读卡悬停。
fn run_repaint() {
    let mut plan = REPAINT.get();
    let reconcile = plan.take();
    REPAINT.set(plan);
    if reconcile {
        zoom::reconcile_card_pop();
    }
    zoom::synergy_repaint();
}

/// 每帧到达后重涂协同高亮（锚点核对由卡牌大图宿主按同一 seq 做）。
fn install_synergy_repaint(seq: Memo<i64>) {
    Effect::new(move |_| {
        seq.track();
        request_repaint(false);
    });
}

/// 自己会增删子节点、又不是面板内容的子树：卡牌大图（裁行、文字浮窗）、自绘 tip、回放打点。它们的变化由重涂 / 核对 /
/// 悬停本身引起，不算本地重建（防自激）。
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

/// `document.fonts.ready` 落定后补量一次（[`layout::settle_once`]）。经 `Reflect` 取，不新增 web-sys 的
/// `FontFaceSet` 特性；取不到 `fonts`（不支持 CSS Font Loading）或 `ready` 不是 Promise 时直接补量。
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
    // 样式表 / 字体就绪后补量一次（chip 宽、正文 zoom、对手手牌错排；r15 ②）：TS 的样式表是阻塞渲染的静态 `<link>`，
    // resize 时 `scheduleRender` 整体重量；这里闸门全开后的下一帧再等 `document.fonts.ready` 落定
    ready.on_all(|| request_animation_frame(settle_after_fonts));
    replay::start(&params, ready, state);

    let deck_solo = solo == Some(PanelName::Deck);
    let opp_solo = solo == Some(PanelName::Opp);
    let bg_solo = solo == Some(PanelName::Bg);
    let arena_solo = solo == Some(PanelName::Arena);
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
        for sel in ["#card-pop", "#hm-tip", "#hm-perf"] {
            assert!(SELF_MANAGED_SEL.split(", ").any(|s| s == sel), "{sel}");
        }
        assert!(fn_body("on_local_mutations").contains("request_repaint(true)"));
        let run = fn_body("run_repaint");
        let reconcile = run.find("zoom::reconcile_card_pop()");
        let repaint = run.find("zoom::synergy_repaint()");
        assert!(
            matches!((reconcile, repaint), (Some(c), Some(r)) if c < r),
            "先核对锚点再重涂"
        );
    }

    /// r15 ②（源码锁）：闸门全开后的下一帧等 `document.fonts.ready` 落定再补量；取不到时直接补量。
    #[test]
    fn page_settles_layout_after_fonts_are_ready() {
        assert!(fn_body("page")
            .contains("ready.on_all(|| request_animation_frame(settle_after_fonts))"));
        let settle = fn_body("settle_after_fonts");
        for needle in [
            "\"fonts\"",
            "\"ready\"",
            "bridge::on_settle(",
            "None => layout::settle_once()",
        ] {
            assert!(settle.contains(needle), "{needle}");
        }
    }

    /// r15 ④（源码锁）：就绪 Effect 首次见到帧、报过 `frame_done` 后置位并提前返回，不再读 `state`（自动退订）。
    #[test]
    fn ready_effect_retires_after_the_first_frame() {
        let page = fn_body("page");
        let retired = page.find("if framed.get() {");
        let read = page.find("state.with(Option::is_some)");
        let mark = page.find("framed.set(true);");
        assert!(
            matches!((retired, read, mark), (Some(a), Some(b), Some(c)) if a < b && b < c),
            "先判退订标记、再读 state、见到帧后置位"
        );
        assert!(page.contains("ready.frame_done();"));
    }
}
