//! 外观编辑器的牌桌示意。只复用皮肤 VM 与字号，不挂载游戏悬浮层或读取对局。

use std::cell::RefCell;

use hm_contract::skin::{SkinTone, SkinVM};
use leptos::prelude::*;

use super::{draft_result, use_settings};
use crate::pages::js_num;

#[derive(Clone, PartialEq)]
struct PreviewInput {
    opacity: f64,
    font_scale: f64,
}

#[component]
pub(super) fn SkinPreview() -> AnyView {
    let env = use_settings();
    let tr = env.app.tr;
    let dark = RwSignal::new(false);
    // 与控件共用宿主值 ⊕ pending：拖动立即可见，旧失败不能撤销较新的预览。
    let input = Memo::new(move |_| {
        env.settings.with(|settings| PreviewInput {
            opacity: settings
                .get("overlayOpacity")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.94),
            font_scale: settings
                .get("overlayFontScale")
                .and_then(|v| v.as_f64())
                .unwrap_or(1.0),
        })
    });
    let vm = Memo::new(move |_| {
        draft_result()
            .map(|reply| reply.overlay.clone())
            .unwrap_or_else(|| {
                env.app.state.with_untracked(|state| {
                    state
                        .as_ref()
                        .and_then(|s| s.skin.as_ref())
                        .map(|frame| {
                            if crate::skin::prefers_light() {
                                frame
                                    .auto_light
                                    .as_ref()
                                    .map_or(&frame.overlay, |v| &v.overlay)
                                    .clone()
                            } else {
                                frame.overlay.clone()
                            }
                        })
                        .unwrap_or_else(SkinVM::default)
                })
            })
    });
    let alpha = Memo::new(move |_| {
        let floor = draft_result().map(|r| r.overlay_min_alpha);
        input.with(|i| {
            floor.map_or_else(
                || vm.with(|v| v.panel_alpha.unwrap_or(i.opacity)),
                // 不用 clamp：下界不是常量时它的断言消息会把 f64 Debug 链进主窗包（W-7）
                |floor| i.opacity.max(floor).min(1.0),
            )
        })
    });
    let panel = NodeRef::<leptos::html::Div>::new();
    let last_keys = RefCell::new(Vec::new());
    Effect::new(move |_| {
        let Some(panel) = panel.get() else { return };
        let panel: &web_sys::HtmlElement = &panel;
        vm.with(|vm| {
            crate::skin::write_scoped_vars(
                panel,
                &crate::skin::with_host_bg_image(&vm.css_vars),
                &mut last_keys.borrow_mut(),
            );
            // 元素自己的内联样式不是只读的，setProperty 不会抛
            let _set = panel
                .style()
                .set_property("--panel-alpha", &js_num(alpha.get()));
        });
    });
    let sample = |cost: &'static str, key: &'static str, count: &'static str, drawn: bool| {
        view! {
            <div class="skin-preview-row" class:drawn=drawn>
                <span class="skin-preview-cost">{cost}</span>
                <span class="skin-preview-name">{move || tr.get(key)}</span>
                <span class="skin-preview-count">{count}</span>
            </div>
        }
        .into_any()
    };
    view! {
        <aside class="skin-preview" id="skin-preview" aria-label=move || tr.get("skin.preview.title")>
            <div class="skin-preview-toolbar">
                <strong>{move || tr.get("skin.preview.title")}</strong>
                <div class="skin-preview-backgrounds" role="group" aria-label=move || tr.get("skin.preview.background")>
                    <button type="button" aria-pressed=move || (!dark.get()).to_string() on:click=move |_| dark.set(false)>
                        {move || tr.get("skin.preview.bright")}
                    </button>
                    <button type="button" aria-pressed=move || dark.get().to_string() on:click=move |_| dark.set(true)>
                        {move || tr.get("skin.preview.dark")}
                    </button>
                </div>
            </div>
            <div class="skin-preview-table" class:dark=move || dark.get()>
                <div class="skin-preview-board" aria-hidden="true"><span></span><span></span><span></span></div>
                <div class="skin-preview-panel" node_ref=panel
                    data-tile-tone=move || vm.with(|vm| if vm.tile_tone == SkinTone::Light { "light" } else { "dark" })
                    class:skin-preview-halo=move || alpha.get() < 0.7
                    class:skin-preview-image=move || vm.with(|vm| vm.css_vars.get("--hm-panel-image").is_some_and(|image| image != "none"))
                    style=("--preview-font-scale", move || input.with(|input| js_num(input.font_scale)))>
                    <div class="skin-preview-heading">
                        <strong>{move || tr.get("overlay.deck")}</strong><span>"18/30"</span>
                    </div>
                    <div class="skin-preview-body">
                        {sample("2", "skin.preview.frostbolt", "×2", false)}
                        {sample("4", "skin.preview.fireball", "×1", false)}
                        {sample("7", "skin.preview.flamestrike", "×0", true)}
                        <div class="skin-preview-states">
                            <span class="skin-preview-ready">{move || tr.get("skin.preview.ready")}</span>
                        </div>
                    </div>
                </div>
            </div>
            <p class="skin-preview-caption">{move || tr.get("skin.preview.caption")}</p>
        </aside>
    }.into_any()
}
