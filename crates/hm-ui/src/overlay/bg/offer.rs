//! 选择时刻的候选表（TS `overlayBg/main.ts` 的 `renderBgHeroPicks` / `renderBgOffer`）：选人阶段的候选英雄与
//! 饰品 / 黑暗赠礼候选。每行文案（云端场均 / 前四 / 冠军 / 样本、Firestone 与本机两栏）全是宿主拼好的 `UiText`
//! （`BgPanelVM.heroPicks` / `.offer`），没有数值时宿主给空串、这里整格不出；块只在选择窗口打开时出现，内容很少变，变了
//! 整块重建。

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

/// 一格文字：空串时整格不出。
fn cell(class: &'static str, text: String) -> Option<impl IntoView> {
    (!text.is_empty()).then(|| view! { <span class=class>{text}</span> })
}

/// `.bg-hero-picks`：选人阶段候选英雄，每行「英雄名 · 场均 · 前四 · 冠军 · 样本」（没有云端数据时只有英雄名）。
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
                    let stat = ui(ctx, &r.stat);
                    let stat = (!stat.is_empty()).then(|| view! { <span>{stat}</span> });
                    view! {
                        <div class="bg-env-races" data-card-id=r.hero_card_id>
                            <span class="bg-env-label">{r.name}</span>
                            {stat}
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
                            {cell("bg-offer-cloud", ui(ctx, &r.cloud))}
                            {cell("bg-offer-mine", ui(ctx, &r.mine))}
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

    /// bgOfferDom：块挂 `data-kind`（trinket / darkGift）。
    #[test]
    fn offer_kind_names() {
        assert_eq!(offer_kind(BgOfferKind::Trinket), "trinket");
        assert_eq!(offer_kind(BgOfferKind::DarkGift), "darkGift");
    }
}
