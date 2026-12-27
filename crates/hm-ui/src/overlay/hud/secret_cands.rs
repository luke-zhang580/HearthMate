//! 贴屏奥秘候选浮窗 `#secret-cands`：普通模式下对手奥秘的候选贴在
//! 战场对手一侧（落位与避让归 `layout.rs` 的 `place_secret_cands`，尺寸全在 CSS）。
//!
//! 行构建与交互和专家面板的奥秘助手相同。穿透：外层 `.secret-cands` 照旧 `pointer-events: none`，内层可滚动列表
//! `.secret-cands-list` 进穿透白名单（`geometry::OVERLAY_IGNORE_CLOSEST_SEL`），交互委托挂在它上面。
//!
//! 门：全屏层（不是独立面板窗）、`OverlayPanelsVM.secretCands`（普通模式、悬浮层开着、对局中、showSecrets、非选秀）、
//! `OppSecretsVM.floatReady`（对手场上仍有未破的奥秘且有已确认 / 候选的牌）。门关着时 `hidden`
//! 且清空。

use leptos::prelude::*;

use crate::state::AnyMemo as Memo;

use super::secrets::{on_row_click, on_row_contextmenu, on_row_key, SecretSource, SecretToggle};
use super::{hud_row, rows_shape, swap_block, HudRowData};
use crate::overlay::ctx::use_overlay;
use crate::overlay::drag::{bind_stage_drag, StageKey};
use crate::overlay::stage::dom_svg_use;
use crate::ui_text;

#[derive(Clone, Debug, PartialEq)]
struct FloatModel {
    /// 标题行文案（优先「可能 x/y」，仅剩已确认奥秘时显示「奥秘」）
    head: String,
    /// 单奥秘球悬停过滤提示横幅
    filter_hint: Option<String>,
    /// 列表收起态（本组件会话内点击切换）
    collapsed: bool,
    rows: Vec<HudRowData>,
}

fn float_view(m: FloatModel, toggle: SecretToggle, source: Memo<Option<SecretSource>>) -> AnyView {
    if m.collapsed {
        return ().into_any();
    }
    let rows = m
        .rows
        .into_iter()
        .map(|r| hud_row(r).into_any())
        .collect_view();
    view! {
        <div
            id="secret-cands-list"
            class="secret-cands-list"
            on:click=move |ev| on_row_click(&ev, toggle, source)
            on:contextmenu=move |ev| on_row_contextmenu(&ev, toggle, source)
            on:keydown=move |ev| on_row_key(&ev, toggle, source)
        >
            {rows}
        </div>
    }
    .into_any()
}

/// 贴屏奥秘候选浮窗：渲染骨架里的 `#secret-cands` 整个节点（壳把它放在 body 子节点序里 `#opp-hand-markers` 之后）。
/// 首帧前带 `hidden`，拖柄常驻以便锁态探针与跨帧拖拽稳固识别。
#[component]
pub(crate) fn SecretCandsFloat() -> AnyView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let toggle = SecretToggle::new();
    let collapsed = RwSignal::new(false);
    let root_ref = NodeRef::<leptos::html::Div>::new();
    let grip_ref = NodeRef::<leptos::html::Div>::new();
    let hint_ref = NodeRef::<leptos::html::Div>::new();
    let head_txt_ref = NodeRef::<leptos::html::Span>::new();
    let fold_ref = NodeRef::<leptos::html::Button>::new();
    bind_stage_drag(StageKey::SecretCands, root_ref, grip_ref);

    // 跨对局自动恢复展开态
    crate::state::fx(move |prev: Option<String>| {
        let mk = ctx
            .frame
            .overlay
            .with(|o| o.as_ref().map(|o| o.match_key.clone()).unwrap_or_default());
        if prev.as_deref() != Some(mk.as_str()) {
            collapsed.set(false);
        }
        mk
    });

    let shown = crate::state::memo(move |_| {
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
    let source = crate::state::memo(move |_| -> Option<SecretSource> {
        if !shown.get() {
            return None;
        }
        let (active_slots, meta) = ctx.frame.opp_panel.with(|p| {
            p.as_ref()
                .and_then(|p| p.secrets.as_ref())
                .map(|s| (s.active_slots, s.cand_meta.clone()))
                .unwrap_or((None, Vec::new()))
        });
        ctx.frame.secrets.with(|s| {
            s.as_ref()
                .map(|vm| SecretSource::live(vm, active_slots, meta))
        })
    });
    let model = crate::state::memo(move |_| -> Option<FloatModel> {
        let is_collapsed = collapsed.get();
        let rows = source.with(|s| {
            let s = s.as_ref()?;
            Some(if is_collapsed {
                Vec::new()
            } else {
                s.rows(tr, toggle)
            })
        })?;
        let lang = ctx.frame.lang.get();
        let (head, filter_hint) = ctx.frame.opp_panel.with(|p| {
            let sec = p.as_ref().and_then(|p| p.secrets.as_ref());
            (
                sec.and_then(|s| s.possible.as_ref())
                    .map(|t| ui_text::render(tr, t, &lang))
                    .unwrap_or_else(|| tr.get("overlay.secrets")),
                sec.and_then(|s| s.filter_hint.as_ref())
                    .map(|t| ui_text::render(tr, t, &lang)),
            )
        });
        Some(FloatModel {
            head,
            filter_hint,
            collapsed: is_collapsed,
            rows,
        })
    });
    crate::state::fx(move |_| {
        let is_collapsed = collapsed.get();
        let (head, hint) = model.with(|m| match m {
            Some(m) => (m.head.clone(), m.filter_hint.clone()),
            None => (String::new(), None),
        });
        if let Some(sp) = head_txt_ref.get() {
            sp.set_text_content(Some(&head));
        }
        if let Some(h_el) = hint_ref.get() {
            match hint {
                Some(t) => {
                    h_el.set_class_name("secret-filter-hint");
                    h_el.set_text_content(Some(&t));
                }
                None => {
                    h_el.set_class_name("secret-filter-hint hidden");
                    h_el.set_text_content(None);
                }
            }
        }
        if let Some(btn) = fold_ref.get() {
            let _dict = tr.tracked();
            let node: &web_sys::Element = &btn;
            let lbl = tr.get(if is_collapsed {
                "a11y.secretCandsExpand"
            } else {
                "a11y.secretCandsCollapse"
            });
            let _ =
                node.set_attribute("aria-expanded", if is_collapsed { "false" } else { "true" });
            let _ = node.set_attribute("aria-controls", "secret-cands-list");
            let _ = node.set_attribute("aria-label", &lbl);
            let _ = node.set_attribute("title", &lbl);
            let _ = node.set_attribute("data-tip", &lbl);
            node.set_text_content(None);
            if let Some(doc) = node.owner_document() {
                let chev = if is_collapsed {
                    "#i-chevron-right"
                } else {
                    "#i-chevron-down"
                };
                if let Some(svg) = dom_svg_use(&doc, "ic xs", chev) {
                    let _ = node.append_child(&svg);
                }
            }
        }
    });
    // 浮窗不在面板里：没有正文 zoom 适配要排（落位由 `layout.rs` 按实测矩形避让）
    let body = swap_block(
        model,
        |m: &FloatModel| rows_shape(m.collapsed, m.rows.iter().map(|r| r.card_id.as_str())),
        move |m| float_view(m, toggle, source),
        &[],
    );
    view! {
        <div
            id="secret-cands"
            class="secret-cands"
            data-card-side="opp"
            data-focused=move || model.with(|m| m.as_ref().and_then(|m| m.filter_hint.as_ref()).map(|_| "1"))
            class:hidden=move || !shown.get()
            node_ref=root_ref
        >
            <div class="secret-filter-hint hidden" node_ref=hint_ref></div>
            <div class="secret-cands-head">
                <div
                    class="secret-cands-grip"
                    id="secret-cands-handle"
                    role="button"
                    tabindex="0"
                    node_ref=grip_ref
                >
                    <svg class="ic xs" aria-hidden="true">
                        <use href="#i-drag"></use>
                    </svg>
                </div>
                <span class="secret-cands-title" node_ref=head_txt_ref></span>
                <button
                    type="button"
                    class="secret-cands-fold"
                    on:click=move |ev| {
                        ev.stop_propagation();
                        collapsed.update(|c| *c = !*c);
                    }
                    node_ref=fold_ref
                ></button>
            </div>
            {body}
        </div>
    }
    .into_any()
}
