//! 战棋随从与种族的置顶命令、置顶操作条及行尾图钉。
//!
//! 本局置顶与「记住置顶」设置由宿主管理；渲染层通过类型化命令 `bg-pin` 指定「翻转哪一项 /
//! 开还是关」；按下态与描边读取宿主后续推帧的 `bgPanel.pins` / `bgPanel.pool`。
//! 本局置顶生命周期与有效置顶集合都由宿主维护，前端不另存置顶状态。

use hm_contract::bg_panel::{BgPanelVM, BgPinKind, BgPinOp, BgPinRequest, BgRaceChipVM};
use hm_contract::ipc::IpcReply;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use super::{opt, pressed, ui};
use crate::overlay::ctx::OverlayCtx;

/// `bg-pin` 的「翻转一项」入参。
fn toggle_request(kind: BgPinKind, id: String) -> BgPinRequest {
    BgPinRequest {
        op: BgPinOp::Toggle,
        kind: Some(kind),
        id: Some(id),
        on: None,
    }
}

/// `bg-pin` 的「开关『记住置顶』」入参。
fn remember_request(on: bool) -> BgPinRequest {
    BgPinRequest {
        op: BgPinOp::Remember,
        kind: None,
        id: None,
        on: Some(on),
    }
}

/// 发 `bg-pin`，界面状态等待宿主后续推帧；失败信封记前端告警，桥接错误交给 `bridge::report_error`。
fn send(req: BgPinRequest) {
    leptos::task::spawn_local(async move {
        match crate::overlay::host::bg_pin(req).await {
            Ok(IpcReply::Data(_)) => {}
            Ok(IpcReply::Failed(r)) => {
                leptos::logging::warn!("[hm-ui] bg-pin 被拒：{:?}", r.error);
            }
            Err(err) => crate::bridge::report_error("bg-pin", &err),
        }
    });
}

/// 随从池行尾图钉的点击委托（挂在 `.bg-pool-block` 上一个 `on:click`）：点中 `.bg-pin` 时按所在行的
/// `data-card-id`（池里的原 cardId，宿主按根 id 归一）翻转置顶。
pub(super) fn row_pin_click(ev: web_sys::MouseEvent) {
    let Some(target) = ev
        .target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
    else {
        return;
    };
    let Some(button) = target.closest(".bg-pin").ok().flatten() else {
        return;
    };
    ev.stop_propagation();
    let card_id = button
        .closest("[data-card-id]")
        .ok()
        .flatten()
        .and_then(|row| row.get_attribute("data-card-id"))
        .filter(|id| !id.is_empty());
    if let Some(id) = card_id {
        send(toggle_request(BgPinKind::Minion, id));
    }
}

/// 「置顶该种族」按钮的数据：种族原名、是否已置顶、显示名（只在选中某个种族时有）。
fn race_button(
    effective: Option<&str>,
    races: &[BgRaceChipVM],
) -> Option<(String, bool, hm_contract::types::UiText)> {
    let race = effective?;
    races
        .iter()
        .find(|c| c.race == race)
        .map(|c| (c.race.clone(), c.pinned, c.text.clone()))
}

const fn race_button_class(on: bool) -> &'static str {
    if on {
        "bg-pin-race on"
    } else {
        "bg-pin-race"
    }
}

const fn remember_class(on: bool) -> &'static str {
    if on {
        "bg-pin-remember on"
    } else {
        "bg-pin-remember"
    }
}

fn shop_setting_button(
    ctx: OverlayCtx,
    key: &'static str,
    label: &'static str,
    selected: fn(&BgPanelVM) -> Option<bool>,
) -> impl IntoView {
    let active = Memo::new(move |_| {
        ctx.frame
            .bg_panel
            .with(|p| p.as_ref().and_then(selected) == Some(true))
    });
    view! {
        <button type="button"
            data-bg-shop-setting=key
            data-bg-shop-golden=(key == "bgShopHighlightGolden").then_some("1")
            class=move || remember_class(active.get())
            aria-pressed=move || pressed(active.get())
            on:click=move |ev: web_sys::MouseEvent| {
                ev.stop_propagation();
                super::super::tools::set_setting_one(key, serde_json::Value::Bool(!active.get_untracked()));
            }
        >
            {ctx.tr.t(label)}
        </button>
    }
}

pub(super) fn shop_pin_button(
    ctx: OverlayCtx,
    kind: BgPinKind,
    id: String,
    name_key: &'static str,
    icon_only: bool,
) -> impl IntoView {
    let check_id = id.clone();
    let enabled = Memo::new(move |_| {
        ctx.frame.bg_panel.with(|panel| {
            let Some(p) = panel else {
                return false;
            };
            let list = match kind {
                BgPinKind::Tier => &p.pins.tiers,
                BgPinKind::Mechanic => &p.pins.mechanics,
                BgPinKind::Minion => &p.pins.minions,
                BgPinKind::Race => &p.pins.races,
            };
            list.contains(&check_id)
        })
    });
    let label_id = id.clone();
    let label = move || {
        let name = if kind == BgPinKind::Tier {
            ctx.tr.fmt(name_key, &[("n", label_id.as_str())])
        } else {
            ctx.tr.get(name_key)
        };
        ctx.tr.fmt(
            if enabled.get() {
                "bg.pin.shopOff"
            } else {
                "bg.pin.shopOn"
            },
            &[("name", name.as_str())],
        )
    };
    let title = label.clone();
    let aria = label.clone();
    let selector = if kind == BgPinKind::Tier {
        "tier"
    } else {
        "mechanic"
    };
    view! {
        <button type="button"
            class=move || race_button_class(enabled.get())
            aria-label=aria
            aria-pressed=move || pressed(enabled.get())
            title=title
            data-bg-shop-pin=selector
            on:click=move |ev: web_sys::MouseEvent| {
                ev.stop_propagation();
                send(toggle_request(kind, id.clone()));
            }
        >
            <svg class="ic xs" aria-hidden="true"><use href="#i-pin"/></svg>
            {(!icon_only).then(|| view! { <span>{label}</span> })}
        </button>
    }
}

/// 置顶操作条 `.bg-pin-bar`：选中某个种族时给「置顶该种族」开关；「记住置顶」开关常驻
/// （关 = 置顶只在本局有效，开 = 存进设置跨局保留）。
pub(super) fn pin_bar(
    ctx: OverlayCtx,
    races: Memo<Vec<BgRaceChipVM>>,
    effective: Memo<Option<String>>,
    mechanic: RwSignal<Option<&'static str>>,
) -> impl IntoView {
    let tr = ctx.tr;
    let race_btn =
        Memo::new(move |_| effective.with(|e| races.with(|rs| race_button(e.as_deref(), rs))));
    let remembered = Memo::new(move |_| {
        ctx.frame
            .bg_panel
            .with(|p| p.as_ref().is_some_and(|p| p.pins.remember))
    });
    let hint = move || opt(tr.get("bg.pin.rememberHint"));
    view! {
        <div class="bg-pin-bar">
            {move || {
                race_btn
                    .get()
                    .map(|(race, on, text)| {
                        let name = ui(ctx, &text);
                        let key = if on { "bg.pin.raceOff" } else { "bg.pin.raceOn" };
                        let label = tr.fmt(key, &[("race", name.as_str())]);
                        view! {
                            <button
                                type="button"
                                class=race_button_class(on)
                                aria-pressed=pressed(on)
                                on:click=move |ev: web_sys::MouseEvent| {
                                    ev.stop_propagation();
                                    send(toggle_request(BgPinKind::Race, race.clone()));
                                }
                            >
                                <svg class="ic xs" aria-hidden="true">
                                    <use href="#i-pin"></use>
                                </svg>
                                <span>{label}</span>
                            </button>
                        }
                    })
            }}
            {move || mechanic.get().and_then(|id| {
                hm_contract::bg::BG_POOL_MECHANICS.iter().find(|(tag, _)| *tag == id)
                    .map(|(_, label)| shop_pin_button(ctx, BgPinKind::Mechanic,
                        id.to_owned(), label, false))
            })}
            <button
                type="button"
                class=move || remember_class(remembered.get())
                aria-pressed=move || pressed(remembered.get())
                data-tip=hint
                title=hint
                on:click=move |ev: web_sys::MouseEvent| {
                    ev.stop_propagation();
                    send(remember_request(!remembered.get_untracked()));
                }
            >
                <span>{tr.t("bg.pin.remember")}</span>
            </button>
            {shop_setting_button(ctx, "bgShopHighlightGolden", "bg.pin.highlightGolden", |p| p.highlight_golden)}
            {shop_setting_button(ctx, "bgShopSuggestCards", "bg.pin.suggestCards", |p| p.suggest_cards)}
            {shop_setting_button(ctx, "bgShopSuggestTribes", "bg.pin.suggestTribes", |p| p.suggest_tribes)}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_contract::types::UiText;

    fn chip(race: &str, pinned: bool) -> BgRaceChipVM {
        BgRaceChipVM {
            race: race.to_owned(),
            text: UiText::raw(race),
            pinned,
        }
    }

    /// 仅当前有效的选中种族显示「置顶该种族」；没选或已轮空时不出，按下态读取宿主 chip 的 pinned。
    #[test]
    fn race_button_only_for_selected_race() {
        let races = [chip("MURLOC", true), chip("BEAST", false)];
        assert_eq!(race_button(None, &races), None);
        assert_eq!(race_button(Some("DEMON"), &races), None);
        let (race, on, _) = race_button(Some("MURLOC"), &races).expect("鱼人已选中");
        assert_eq!((race.as_str(), on), ("MURLOC", true));
        assert_eq!(race_button_class(true), "bg-pin-race on");
        assert_eq!(remember_class(false), "bg-pin-remember");
    }

    /// 入参形状同宿主 `bg-pin` 契约（hm-contract `wire_literals_and_request_shape`）：翻转带 kind + id，记住带 on。
    #[test]
    fn pin_requests_match_contract() {
        let toggle = serde_json::to_value(toggle_request(BgPinKind::Minion, "BG_A_G".to_owned()))
            .expect("序列化");
        assert_eq!(
            toggle,
            serde_json::json!({ "op": "toggle", "kind": "minion", "id": "BG_A_G" })
        );
        let remember = serde_json::to_value(remember_request(true)).expect("序列化");
        assert_eq!(
            remember,
            serde_json::json!({ "op": "remember", "on": true })
        );
    }
}
