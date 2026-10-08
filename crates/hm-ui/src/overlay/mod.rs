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
//! 启动失败（`get-state` 失败 / 快照解不进投影）走全局致命横幅（`fatal::show_fatal`，`#fatal-banner`）；TS 悬浮层是左上角
//! `#overlay-fatal` 一行——两者只在失败态的 DOM 上不同（报告登记）。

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

use hm_contract::skin::SkinFrameVM;
use leptos::prelude::*;

use self::ctx::{OverlayCtx, OverlayFrame, OverlayUi, PanelName};
use self::frame::OverlayState;
use crate::boot::{Params, Ready};
use crate::i18n::Tr;
use crate::skin;
use crate::state::{self, FrameSignal};

/// 本窗口的皮肤分片（子树记忆：分片没换不通知，皮肤注入的 Effect 只在分片 / 系统深浅色变了时跑）。
fn skin_memo(state: FrameSignal<OverlayState>) -> Memo<Option<SkinFrameVM>> {
    Memo::new_owning(move |prev: Option<Option<SkinFrameVM>>| {
        state.with(|s| {
            let next = s.as_ref().and_then(|s| s.skin.as_ref());
            match prev {
                Some(prev) if prev.as_ref() == next => (prev, false),
                _ => (next.cloned(), true),
            }
        })
    })
}

/// 每帧到达后（rAF：本帧面板渲染副作用已落到 DOM）重涂协同高亮；同一帧多次到达只排一次。
fn install_synergy_repaint(seq: Memo<i64>) {
    let pending = Rc::new(Cell::new(false));
    Effect::new(move |_| {
        seq.track();
        if pending.replace(true) {
            return;
        }
        let pending = Rc::clone(&pending);
        request_animation_frame(move || {
            pending.set(false);
            zoom::synergy_repaint();
        });
    });
}

/// 悬浮层页面（全屏悬浮层与独立面板窗共用）。入口签名同 PoC，`lib.rs` 不改。
pub fn page(params: Params, ready: Rc<Ready>) -> impl IntoView {
    let solo = route::solo_panel();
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

    let skin_frame = skin_memo(state);
    skin::install_with(skin_frame.into(), skin::overlay_vm, tr);
    phase::install(ctx, skin_frame);
    hotkey::install(ctx);
    chime::install(ctx);
    hit::install_hit_testing(ctx.frame.locked, ctx.ui.peek);
    tools::install_tool_delegates();
    tip::install_tips();
    install_synergy_repaint(ctx.frame.seq);

    // 致命兜底的文案随字典（panic 路径不读信号，只读这份抄本）
    Effect::new(move |_| crate::fatal::remember_dict(tr.tracked()));
    state::start_frames(state, tr, params.tauri, &params.lang, move |err| {
        crate::fatal::remember_dict(tr.now());
        crate::fatal::show_fatal(crate::fatal::FatalKind::Init, &err);
    });
    // 就绪闸门：首帧上屏（回放驱动据此开始计时）
    {
        let ready = Rc::clone(&ready);
        Effect::new(move |_| {
            if state.with(Option::is_some) {
                ready.frame_done();
            }
        });
    }
    replay::start(&params, ready, state);

    let deck_solo = solo == Some(PanelName::Deck);
    let opp_solo = solo == Some(PanelName::Opp);
    let bg_solo = solo == Some(PanelName::Bg);
    let arena_solo = solo == Some(PanelName::Arena);
    view! {
        <tools::CalibZones/>
        <tools::StreamerMasks/>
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
