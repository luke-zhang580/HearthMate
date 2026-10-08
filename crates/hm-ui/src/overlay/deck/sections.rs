//! 卡组面板正文里的 HUD 区块挂点（TS `deck.ts` 的 `buildDeckStageSections` 与 `sections.ts` 的常驻宿主）。
//!
//! 区块内容是 w4-opp-b 的组件（`DiscoverSection` / `SecretsSection` / `EffectsSection` / `PlayOrderSection` /
//! `GraveSection`）；本文件只管 TS 由卡组面板决定的三件事：插入位置（append 顺序）、内联 `order`（`DECK_ORDER`）、
//! 「该不该在卡组面板出」的门（奥秘助手退到卡组面板读宿主 `overlay.panels.secretsInDeck`、入场序看 `showPlayOrder`，
//! 同 TS 在调用点判的那两处）。区块自己的显隐 / 无数据判断在区块组件里。
//!
//! 墓地与持续物是**常驻宿主**（`.empty-slot.sec-host[data-sec-host="grave:mine"]`，空的时候 CSS 折 0 高）：TS 为了让
//! 「墓地多一张牌」不连累整面板重建而单独做的指纹宿主；这里区块本来就是独立组件，宿主节点照 DOM 留着。
//! [`SectionHost`] 也给对手面板用（`grave:opp` / `effects:opp`，order 由调用方给）。
//!
//! 面板不跟帧时区块卸下（TS 这时根本不调区块构建器），宿主节点留着。

use leptos::prelude::*;

use super::super::hud::{
    DiscoverSection, EffectsSection, GraveSection, PlayOrderSection, SecretsSection, Side,
};
use super::DeckEnv;

/// 常驻宿主的种类（TS `sections.ts` 的 `Kind`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SecKind {
    Grave,
    Effects,
}

/// `data-sec-host` 的值（TS `${kind}:${side}`）。
const fn host_key(kind: SecKind, side: Side) -> &'static str {
    match (kind, side) {
        (SecKind::Grave, Side::Mine) => "grave:mine",
        (SecKind::Grave, Side::Opp) => "grave:opp",
        (SecKind::Effects, Side::Mine) => "effects:mine",
        (SecKind::Effects, Side::Opp) => "effects:opp",
    }
}

/// 墓地 / 持续物的常驻宿主（TS `appendSectionHost` + `renderSectionHost`）：宿主节点常在、按面板区块序写 `order`，
/// 内容是 w4-opp-b 的区块组件，`live` 为假（面板不跟帧）时卸下。
#[component]
pub(crate) fn SectionHost(
    /// 墓地或持续物
    kind: SecKind,
    /// 哪一方
    side: Side,
    /// 本窗口是该面板的独立窗（透传给区块）
    solo: bool,
    /// 内联 `order`（卡组面板：持续物 `5`、墓地 `8`；对手面板照 `OPP_ORDER`）
    order: &'static str,
    /// 面板此刻跟帧
    #[prop(into)]
    live: Signal<bool>,
) -> impl IntoView {
    let content = move || {
        live.get().then(|| match kind {
            SecKind::Grave => view! { <GraveSection side=side solo=solo/> }.into_any(),
            SecKind::Effects => view! { <EffectsSection side=side solo=solo/> }.into_any(),
        })
    };
    view! {
        <div class="empty-slot sec-host" data-sec-host=host_key(kind, side) style:order=order>
            {content}
        </div>
    }
}

/// 主列表之前的阶段区块（TS `buildDeckStageSections`，DOM 序：发现 → 奥秘助手退路 → 持续物宿主 → 入场序）。
#[component]
pub(super) fn StageSections(env: DeckEnv) -> impl IntoView {
    let DeckEnv { ctx, live, solo } = env;
    // 对手面板关着（专家档、开了奥秘助手）时奥秘助手退到卡组面板顶部：宿主结论 `overlay.panels.secretsInDeck`
    let secrets_on = Memo::new(move |_| {
        live.get()
            && ctx
                .frame
                .overlay
                .with(|o| o.as_ref().is_some_and(|o| o.panels.secrets_in_deck))
    });
    let play_order_on = Memo::new(move |_| {
        live.get()
            && ctx
                .frame
                .settings
                .with(|s| s.as_ref().is_some_and(|s| s.show_play_order))
    });
    let discover = move || {
        live.get()
            .then(|| view! { <DiscoverSection solo=solo style:order="-1"/> })
    };
    let secrets = move || {
        secrets_on
            .get()
            .then(|| view! { <SecretsSection solo=solo style:order="-1"/> })
    };
    let play_order = move || {
        play_order_on
            .get()
            .then(|| view! { <PlayOrderSection side=Side::Mine solo=solo style:order="6"/> })
    };
    view! {
        {discover}
        {secrets}
        <SectionHost kind=SecKind::Effects side=Side::Mine solo=solo order="5" live=live/>
        {play_order}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// overlayDeckDom ⑦：墓地常驻宿主按 `data-sec-host="grave:mine"` 找得到。
    #[test]
    fn host_keys_follow_sections_ts() {
        assert_eq!(host_key(SecKind::Grave, Side::Mine), "grave:mine");
        assert_eq!(host_key(SecKind::Grave, Side::Opp), "grave:opp");
        assert_eq!(host_key(SecKind::Effects, Side::Mine), "effects:mine");
        assert_eq!(host_key(SecKind::Effects, Side::Opp), "effects:opp");
    }
}
