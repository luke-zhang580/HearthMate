//! 战棋随从与种族的置顶命令、置顶操作条及行尾图钉（命令式 DOM 渲染）。

use hm_contract::bg_panel::{BgPanelVM, BgPinKind, BgPinOp, BgPinRequest, BgRaceChipVM};
use hm_contract::ipc::IpcReply;
use wasm_bindgen::JsCast;
use web_sys::{Document, Element};

use super::{opt, pressed, ui};
use crate::overlay::ctx::OverlayCtx;
use crate::overlay::dom::{dom_el, dom_svg_use, dom_text, dom_tip};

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

/// 发 `bg-pin`，界面状态等待宿主后续推帧。
fn send(req: BgPinRequest) {
    leptos::task::spawn_local(async move {
        match crate::overlay::host::bg_pin(req).await {
            Ok(IpcReply::Data(_)) => {}
            Ok(IpcReply::Failed(r)) => {
                dev_warn!("[hm-ui] bg-pin 被拒：{:?}", r.error);
            }
            Err(err) => crate::bridge::report_error("bg-pin", &err),
        }
    });
}

/// 委托处理 `.bg-pool-block` 内的全部置顶按钮点击（行尾图钉、种族置顶、等级/机制商店图钉、记住置顶、商店开关）。
pub(super) fn handle_pin_click(ev: &web_sys::MouseEvent) -> bool {
    let Some(target) = ev
        .target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
    else {
        return false;
    };
    if let Some(button) = target.closest(".bg-pin").ok().flatten() {
        ev.stop_propagation();
        if let Some(id) = button
            .closest("[data-card-id]")
            .ok()
            .flatten()
            .and_then(|row| row.get_attribute("data-card-id"))
            .filter(|id| !id.is_empty())
        {
            send(toggle_request(BgPinKind::Minion, id));
        }
        return true;
    }
    if let Some(btn) = target.closest("[data-bg-pin-action]").ok().flatten() {
        ev.stop_propagation();
        match btn.get_attribute("data-bg-pin-action").as_deref() {
            Some("race") => {
                if let Some(id) = btn
                    .get_attribute("data-bg-pin-id")
                    .filter(|s| !s.is_empty())
                {
                    send(toggle_request(BgPinKind::Race, id));
                }
            }
            Some("tier") => {
                if let Some(id) = btn
                    .get_attribute("data-bg-pin-id")
                    .filter(|s| !s.is_empty())
                {
                    send(toggle_request(BgPinKind::Tier, id));
                }
            }
            Some("mechanic") => {
                if let Some(id) = btn
                    .get_attribute("data-bg-pin-id")
                    .filter(|s| !s.is_empty())
                {
                    send(toggle_request(BgPinKind::Mechanic, id));
                }
            }
            Some("remember") => {
                let cur = btn.get_attribute("aria-pressed").as_deref() == Some("true");
                send(remember_request(!cur));
            }
            _ => {}
        }
        return true;
    }
    if let Some(btn) = target.closest("[data-bg-shop-setting]").ok().flatten() {
        ev.stop_propagation();
        if let Some(key) = btn.get_attribute("data-bg-shop-setting") {
            let cur = btn.get_attribute("aria-pressed").as_deref() == Some("true");
            let static_key = match key.as_str() {
                "bgShopHighlightGolden" => Some("bgShopHighlightGolden"),
                "bgShopSuggestCards" => Some("bgShopSuggestCards"),
                "bgShopSuggestTribes" => Some("bgShopSuggestTribes"),
                _ => None,
            };
            if let Some(k) = static_key {
                super::super::tools::set_setting_one(k, serde_json::Value::Bool(!cur));
            }
        }
        return true;
    }
    false
}

/// 随从池右键快捷置顶委托：右键快捷等级 `T1..T6`、种族 chip 或随从行直接翻转置顶。
pub(super) fn pool_context_pin(ev: web_sys::MouseEvent) {
    let Some(target) = ev
        .target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
    else {
        return;
    };
    if let Some(tier) = target
        .closest("[data-bg-tier]")
        .ok()
        .flatten()
        .and_then(|el| el.get_attribute("data-bg-tier"))
        .filter(|s| !s.is_empty())
    {
        ev.prevent_default();
        ev.stop_propagation();
        send(toggle_request(BgPinKind::Tier, tier));
        return;
    }
    if let Some(race) = target
        .closest("[data-bg-race]")
        .ok()
        .flatten()
        .and_then(|el| el.get_attribute("data-bg-race"))
        .filter(|s| !s.is_empty() && s != "ALL")
    {
        ev.prevent_default();
        ev.stop_propagation();
        send(toggle_request(BgPinKind::Race, race));
        return;
    }
    if let Some(id) = target
        .closest(".row[data-card-id]")
        .ok()
        .flatten()
        .and_then(|el| el.get_attribute("data-card-id"))
        .filter(|s| !s.is_empty())
    {
        ev.prevent_default();
        ev.stop_propagation();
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

#[inline(never)]
pub(super) fn append_shop_pin_button(
    parent: &Element,
    ctx: OverlayCtx,
    panel: Option<&BgPanelVM>,
    kind: BgPinKind,
    id: &str,
    name_key: &'static str,
    icon_only: bool,
) {
    let Some(doc) = parent.owner_document() else {
        return;
    };
    let doc = &doc;
    let enabled = panel.is_some_and(|p| {
        let list = match kind {
            BgPinKind::Tier => &p.pins.tiers,
            BgPinKind::Mechanic => &p.pins.mechanics,
            BgPinKind::Minion => &p.pins.minions,
            BgPinKind::Race => &p.pins.races,
        };
        list.iter().any(|x| x == id)
    });
    let name = if kind == BgPinKind::Tier {
        ctx.tr.fmt(name_key, &[("n", id)])
    } else {
        ctx.tr.get(name_key)
    };
    let label = ctx.tr.fmt(
        if enabled {
            "bg.pin.shopOff"
        } else {
            "bg.pin.shopOn"
        },
        &[("name", name.as_str())],
    );
    let selector = if kind == BgPinKind::Tier {
        "tier"
    } else {
        "mechanic"
    };
    let Some(btn) = dom_el(doc, "button", race_button_class(enabled)) else {
        return;
    };
    let _ = btn.set_attribute("type", "button");
    let _ = btn.set_attribute("aria-label", &label);
    let _ = btn.set_attribute("aria-pressed", pressed(enabled));
    let _ = btn.set_attribute("title", &label);
    let _ = btn.set_attribute("data-bg-shop-pin", selector);
    let _ = btn.set_attribute("data-bg-pin-action", selector);
    let _ = btn.set_attribute("data-bg-pin-id", id);
    if let Some(svg) = dom_svg_use(doc, "ic xs", "#i-pin") {
        let _ = btn.append_child(&svg);
    }
    if !icon_only {
        if let Some(sp) = dom_text(doc, "span", "", &label) {
            let _ = btn.append_child(&sp);
        }
    }
    let _ = parent.append_child(&btn);
}

#[inline(never)]
fn append_shop_setting_button(
    doc: &Document,
    parent: &Element,
    ctx: OverlayCtx,
    panel: Option<&BgPanelVM>,
    key: &'static str,
    label_key: &'static str,
    selected: fn(&BgPanelVM) -> Option<bool>,
) {
    let active = panel.and_then(selected) == Some(true);
    let Some(btn) = dom_text(
        doc,
        "button",
        remember_class(active),
        &ctx.tr.get(label_key),
    ) else {
        return;
    };
    let _ = btn.set_attribute("type", "button");
    let _ = btn.set_attribute("data-bg-shop-setting", key);
    if key == "bgShopHighlightGolden" {
        let _ = btn.set_attribute("data-bg-shop-golden", "1");
    }
    let _ = btn.set_attribute("aria-pressed", pressed(active));
    let _ = parent.append_child(&btn);
}

/// 命令式构建置顶操作条 `.bg-pin-bar`。
#[inline(never)]
pub(super) fn append_pin_bar(
    doc: &Document,
    parent: &Element,
    ctx: OverlayCtx,
    panel: Option<&BgPanelVM>,
    races: &[BgRaceChipVM],
    effective: Option<&str>,
    mechanic: Option<&'static str>,
) {
    let Some(bar) = dom_el(doc, "div", "bg-pin-bar") else {
        return;
    };
    let tr = ctx.tr;
    if let Some((race, on, text)) = race_button(effective, races) {
        let name = ui(ctx, &text);
        let key = if on {
            "bg.pin.raceOff"
        } else {
            "bg.pin.raceOn"
        };
        let label = tr.fmt(key, &[("race", name.as_str())]);
        if let Some(btn) = dom_el(doc, "button", race_button_class(on)) {
            let _ = btn.set_attribute("type", "button");
            let _ = btn.set_attribute("aria-pressed", pressed(on));
            let _ = btn.set_attribute("data-bg-pin-action", "race");
            let _ = btn.set_attribute("data-bg-pin-id", &race);
            if let Some(svg) = dom_svg_use(doc, "ic xs", "#i-pin") {
                let _ = btn.append_child(&svg);
            }
            if let Some(sp) = dom_text(doc, "span", "", &label) {
                let _ = btn.append_child(&sp);
            }
            let _ = bar.append_child(&btn);
        }
    }
    if let Some(id) = mechanic {
        if let Some((_, label)) = hm_contract::bg::BG_POOL_MECHANICS
            .iter()
            .find(|(tag, _)| *tag == id)
        {
            append_shop_pin_button(&bar, ctx, panel, BgPinKind::Mechanic, id, label, false);
        }
    }
    let remembered = panel.is_some_and(|p| p.pins.remember);
    if let Some(btn) = dom_el(doc, "button", remember_class(remembered)) {
        let _ = btn.set_attribute("type", "button");
        let _ = btn.set_attribute("aria-pressed", pressed(remembered));
        let _ = btn.set_attribute("data-bg-pin-action", "remember");
        let hint = opt(tr.get("bg.pin.rememberHint"));
        dom_tip(&btn, hint.as_deref());
        if let Some(sp) = dom_text(doc, "span", "", &tr.get("bg.pin.remember")) {
            let _ = btn.append_child(&sp);
        }
        let _ = bar.append_child(&btn);
    }
    append_shop_setting_button(
        doc,
        &bar,
        ctx,
        panel,
        "bgShopHighlightGolden",
        "bg.pin.highlightGolden",
        |p| p.highlight_golden,
    );
    append_shop_setting_button(
        doc,
        &bar,
        ctx,
        panel,
        "bgShopSuggestCards",
        "bg.pin.suggestCards",
        |p| p.suggest_cards,
    );
    append_shop_setting_button(
        doc,
        &bar,
        ctx,
        panel,
        "bgShopSuggestTribes",
        "bg.pin.suggestTribes",
        |p| p.suggest_tribes,
    );
    let _ = parent.append_child(&bar);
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
