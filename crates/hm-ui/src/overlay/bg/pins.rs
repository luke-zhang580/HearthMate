//! 战棋随从 / 种族置顶（WP-4C，F1-05；TS `overlayBg/pins.ts` + `pool.ts` 的 `renderBgPinBar` / 行尾图钉）。
//!
//! 本局置顶已挪进宿主（战棋会话），「记住置顶」的设置读写也在宿主：渲染层只经类型化命令 `bg-pin` 说「翻转哪一项 /
//! 开还是关」，宿主写完推一帧，按下态与描边读随后那一帧的 `bgPanel.pins` / `bgPanel.pool`。TS 的 `syncBgPinsSession`
//! （离开战棋 / 换局清空本局置顶）与 `bgPinsToggle` / `bgPinsEffective` 一并由宿主承担，这里不再有任何置顶状态。

use hm_contract::bg_panel::{BgPinKind, BgPinOp, BgPinRequest, BgRaceChipVM};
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

/// 发 `bg-pin`、不等界面：结果随宿主推来的下一帧到达。失败经 `renderer-log` 落主进程日志（TS 此处 `void setSetting`，
/// 失败无声；这里至少留痕）。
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

/// 随从池行尾图钉的点击委托（W-2：挂在 `.bg-pool-block` 上一个 `on:click`）：点中 `.bg-pin` 时按所在行的
/// `data-card-id`（池里的原 cardId，宿主按根 id 归一）翻转随从置顶，并止住冒泡（同 TS 按钮上的 `stopPropagation`，
/// 免得同一下点击被卡牌大图的委托当成「点击行即钉住」）。其余点击放行。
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

/// 置顶操作条 `.bg-pin-bar`（TS `renderBgPinBar`）：选中某个种族时给「置顶该种族」开关；「记住置顶」开关常驻
/// （关 = 置顶只在本局有效，开 = 存进设置跨局保留）。
pub(super) fn pin_bar(
    ctx: OverlayCtx,
    races: Memo<Vec<BgRaceChipVM>>,
    effective: Memo<Option<String>>,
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

    /// bgPinsDom「选中种族才出『置顶该种族』」：没选 / 选中的不在池里时不出；按下态取宿主 chip 的 pinned。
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
