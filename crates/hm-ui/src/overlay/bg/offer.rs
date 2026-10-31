//! 选择时刻的候选表（TS `overlayBg/main.ts` 的 `renderBgHeroPicks` / `renderBgOffer`）：选人阶段的候选英雄与
//! 饰品 / 黑暗赠礼候选。每行文案（云端场均 / 前四 / 冠军 / 样本、Firestone 与本机两栏、样本不足、云统计关闭）全是宿主
//! 拼好的 `UiText`（`BgPanelVM.heroPicks` / `.offer`）；块只在选择窗口打开时出现，内容很少变，变了整块重建。

use hm_contract::types::BgOfferKind;
use leptos::prelude::*;

use super::{opt, panel_memo, ui};
use crate::overlay::ctx::use_overlay;

/// 候选块的 `data-kind`（TS `block.dataset.kind = offer.kind`）。
const fn offer_kind(kind: BgOfferKind) -> &'static str {
    match kind {
        BgOfferKind::Trinket => "trinket",
        BgOfferKind::DarkGift => "darkGift",
    }
}

/// 本机一栏的 class（没见过 / 不足 3 次挂 `.low`）。
const fn mine_class(low: bool) -> &'static str {
    if low {
        "bg-offer-mine low"
    } else {
        "bg-offer-mine"
    }
}

/// `.bg-hero-picks`：选人阶段候选英雄，每行「英雄名 · 场均 · 前四 · 冠军 · 样本」（缺云端数据写「无云端数据」）。
#[component]
pub(super) fn HeroPicks() -> impl IntoView {
    let ctx = use_overlay();
    let picks = panel_memo(ctx, |p| p.hero_picks.clone().filter(|v| !v.is_empty()));
    move || {
        picks.get().map(|rows| {
            let tr = ctx.tr;
            let hint = opt(tr.get("bg.heroPicksHint"));
            let rows = rows
                .into_iter()
                .map(|r| {
                    view! {
                        <div class="bg-env-races" data-card-id=r.hero_card_id>
                            <span class="bg-env-label">{r.name}</span>
                            <span>{ui(ctx, &r.stat)}</span>
                        </div>
                    }
                    .into_any()
                })
                .collect_view();
            view! {
                <div class="bg-hero-picks">
                    <div class="sep" data-tip=hint.clone() title=hint>
                        {tr.get("bg.heroPicks")}
                    </div>
                    {rows}
                </div>
            }
        })
    }
}

/// `.bg-hero-picks.bg-offer`：饰品 / 黑暗赠礼选择窗口打开期间的候选（WP-4C，F1-07）；数据来源写进标题提示（D-11）。
#[component]
pub(super) fn OfferBlock() -> impl IntoView {
    let ctx = use_overlay();
    let offer = panel_memo(ctx, |p| p.offer.clone().filter(|o| !o.rows.is_empty()));
    move || {
        offer.get().map(|o| {
            let hint = opt(ui(ctx, &o.hint));
            let rows = o
                .rows
                .into_iter()
                .map(|r| {
                    let label = ui(ctx, &r.label);
                    let tip = opt(label.clone());
                    view! {
                        <div class="bg-offer-row" data-card-id=r.card_id>
                            <span class="bg-env-label bg-offer-name" data-tip=tip.clone() title=tip>
                                {label}
                            </span>
                            <span class="bg-offer-cloud">{ui(ctx, &r.cloud)}</span>
                            <span class=mine_class(r.mine_low)>{ui(ctx, &r.mine)}</span>
                        </div>
                    }
                    .into_any()
                })
                .collect_view();
            view! {
                <div class="bg-hero-picks bg-offer" data-kind=offer_kind(o.kind)>
                    <div class="sep" data-tip=hint.clone() title=hint>
                        {ui(ctx, &o.title)}
                    </div>
                    {rows}
                </div>
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// bgOfferDom：块挂 `data-kind`（trinket / darkGift），本机样本不足的一栏挂 `.low`。
    #[test]
    fn offer_kind_and_mine_class() {
        assert_eq!(offer_kind(BgOfferKind::Trinket), "trinket");
        assert_eq!(offer_kind(BgOfferKind::DarkGift), "darkGift");
        assert_eq!(mine_class(true), "bg-offer-mine low");
        assert_eq!(mine_class(false), "bg-offer-mine");
    }
}
