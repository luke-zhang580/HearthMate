//! 贴屏奥秘候选浮窗 `#secret-cands`（TS `overlayBoard.ts` `renderSecretCandidates`）：普通模式下对手奥秘的候选贴在
//! 战场对手一侧（落位与避让归 w4-frame `placeSecretCands`，尺寸全在 CSS）。
//!
//! 行构建与交互与专家面板的奥秘助手同一套（`secrets.rs`：已确认行 / 候选行 / 左键与回车排除恢复）；浮窗不在卡牌大图的
//! 悬停委托容器里，多一个右键出大图。穿透：外层 `.secret-cands` 照旧 `pointer-events: none`，内层可滚动列表
//! `.secret-cands-list` 进穿透白名单（w4-geom `OVERLAY_IGNORE_CLOSEST_SEL`），交互委托挂在它上面。
//!
//! 门：全屏层（不是独立面板窗）、`OverlayPanelsVM.secretCands`（普通模式、悬浮层开着、对局中、showSecrets、非选秀）、
//! `OppSecretsVM.floatReady`（对手场上仍有未破的奥秘且有已确认 / 候选的牌；演示数据不进浮窗）。门关着时 `hidden`
//! 且清空（TS 同）。

use leptos::prelude::*;
use wasm_bindgen::JsCast;

use super::secrets::{on_row_click, on_row_key, SecretSource, SecretToggle};
use super::{hud_row, rows_shape, swap_block, HudRowData};
use crate::components::card_zoom::show_card_zoom;
use crate::overlay::ctx::use_overlay;
use crate::ui_text;

#[derive(Clone, Debug, PartialEq)]
struct FloatModel {
    /// 标题行「可能 x/y」（宿主 `OppSecretsVM.possible`，与专家面板那枚胶囊同一个数）；候选为空（只有已确认的）时不出
    head: Option<String>,
    rows: Vec<HudRowData>,
}

/// 右键出大图并吃掉系统菜单（TS `bindContextPop`）；已确认行与候选行都有。
fn on_row_menu(ev: &web_sys::MouseEvent) {
    let row = ev
        .target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        .and_then(|el| el.closest(".secret-row").ok().flatten());
    let Some(row) = row else {
        return;
    };
    let Some(card_id) = row.get_attribute("data-card-id") else {
        return;
    };
    ev.prevent_default();
    ev.stop_propagation();
    show_card_zoom(&card_id, row.get_bounding_client_rect());
}

fn float_view(m: FloatModel, toggle: SecretToggle, source: Memo<Option<SecretSource>>) -> AnyView {
    let FloatModel { head, rows } = m;
    let head = head.map(|text| view! { <div class="secret-cands-head">{text}</div> });
    let rows = rows
        .into_iter()
        .map(|r| hud_row(r).into_any())
        .collect_view();
    view! {
        {head}
        <div
            class="secret-cands-list"
            on:click=move |ev| on_row_click(&ev, toggle, source)
            on:keydown=move |ev| on_row_key(&ev, toggle, source)
            on:contextmenu=move |ev| on_row_menu(&ev)
        >
            {rows}
        </div>
    }
    .into_any()
}

/// 贴屏奥秘候选浮窗：渲染骨架里的 `#secret-cands` 整个节点（壳把它放在 body 子节点序里 `#opp-hand-markers` 之后）。
/// 首帧前带 `hidden`（同 TS `overlay.html`）。
#[component]
pub(crate) fn SecretCandsFloat() -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let toggle = SecretToggle::new();
    let shown = Memo::new(move |_| {
        ctx.solo.is_none()
            && ctx
                .frame
                .overlay
                .with(|o| o.as_ref().is_some_and(|o| o.panels.secret_cands))
            && ctx.frame.opp_panel.with(|p| {
                p.as_ref()
                    .and_then(|p| p.secrets.as_ref())
                    .is_some_and(|s| s.float_ready)
            })
    });
    let source = Memo::new(move |_| -> Option<SecretSource> {
        if !shown.get() {
            return None;
        }
        ctx.frame
            .secrets
            .with(|s| s.as_ref().map(SecretSource::live))
    });
    let model = Memo::new(move |_| -> Option<FloatModel> {
        let rows = source.with(|s| s.as_ref().map(|s| s.rows(tr, toggle)))?;
        let lang = ctx.frame.lang.get();
        let head = ctx.frame.opp_panel.with(|p| {
            p.as_ref()
                .and_then(|p| p.secrets.as_ref())
                .and_then(|s| s.possible.as_ref())
                .map(|t| ui_text::render(tr, t, &lang))
        });
        Some(FloatModel { head, rows })
    });
    // 浮窗不在面板里：没有正文 zoom 适配要排（落位由 w4-frame 按实测矩形避让）
    let body = swap_block(
        model,
        |m: &FloatModel| rows_shape(false, m.rows.iter().map(|r| r.card_id.as_str())),
        move |m| float_view(m, toggle, source),
        &[],
    );
    view! {
        <div id="secret-cands" class="secret-cands" data-card-side="opp" class:hidden=move || !shown.get()>
            {body}
        </div>
    }
}
