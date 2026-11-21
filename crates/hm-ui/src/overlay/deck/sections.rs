//! 卡组面板正文内的 HUD 区块挂点与常驻宿主。
//!
//! 区块内容来自 `overlay::hud`（`DiscoverSection` / `SecretsSection` / `EffectsSection` / `PlayOrderSection` /
//! `GraveSection`）；本文件负责插入顺序、内联 `order`（经组件属性
//! 写到区块根上），以及是否在卡组面板显示的门（奥秘助手退到卡组面板读取宿主
//! `overlay.panels.secretsInDeck`——区块组件不知道自己在哪块面板里）。区块自己的门（`showDiscover` /
//! `OppPanelVM.sections.*`）与无数据判断在区块组件里，门关时不留节点。
//!
//! 外壳边界：`.sec-host` 由面板绘制，HUD 组件只绘制内部内容。墓地与持续物有此
//! 宿主容器；发现、奥秘、入场序直接进入 `#deck-body`，不额外包壳。
//!
//! 墓地与持续物使用常驻宿主（如 `.empty-slot.sec-host[data-sec-host="grave:mine"]`，空时由 CSS 折为 0 高），
//! 内容由独立组件更新，宿主节点保留。
//! [`SectionHost`] 也给对手面板用（`grave:opp` / `effects:opp`，order 由调用方给）。
//!
//! 面板不跟帧时卸下区块内容，保留宿主节点。

use leptos::prelude::*;

use super::super::hud::{
    DiscoverSection, EffectsSection, GraveSection, PlayOrderSection, SecretsSection, Side,
    SpecialZone, SpecialZoneSection,
};
use super::DeckEnv;

/// 常驻宿主的种类。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SecKind {
    Grave,
    Effects,
    Void,
    Godfrey,
}

/// `data-sec-host` 按种类与侧别组成 `kind:side`。
const fn host_key(kind: SecKind, side: Side) -> &'static str {
    match (kind, side) {
        (SecKind::Grave, Side::Mine) => "grave:mine",
        (SecKind::Grave, Side::Opp) => "grave:opp",
        (SecKind::Effects, Side::Mine) => "effects:mine",
        (SecKind::Effects, Side::Opp) => "effects:opp",
        (SecKind::Void, Side::Mine) => "void:mine",
        (SecKind::Void, Side::Opp) => "void:opp",
        (SecKind::Godfrey, Side::Mine) => "godfrey:mine",
        (SecKind::Godfrey, Side::Opp) => "godfrey:opp",
    }
}

/// 墓地 / 持续物的常驻宿主：宿主节点常在、按面板区块序写 `order`，
/// 内容来自 `overlay::hud` 的区块组件，`live` 为假（面板不跟帧）时卸下。
#[component]
pub(crate) fn SectionHost(
    /// 墓地或持续物
    kind: SecKind,
    /// 哪一方
    side: Side,
    /// 内联 `order`（卡组面板：持续物 `5`、墓地 `8`；对手面板照 `OPP_ORDER`）
    order: &'static str,
    /// 面板此刻跟帧
    #[prop(into)]
    live: Signal<bool>,
) -> impl IntoView {
    let content = move || {
        live.get().then(|| match kind {
            SecKind::Grave => view! { <GraveSection side=side/> }.into_any(),
            SecKind::Effects => view! { <EffectsSection side=side/> }.into_any(),
            SecKind::Void => {
                view! { <SpecialZoneSection side=side kind=SpecialZone::Void/> }.into_any()
            }
            SecKind::Godfrey => {
                view! { <SpecialZoneSection side=side kind=SpecialZone::Godfrey/> }.into_any()
            }
        })
    };
    view! {
        <div class="empty-slot sec-host" data-sec-host=host_key(kind, side) style:order=order>
            {content}
        </div>
    }
}

/// 阶段区块的 DOM 顺序：发现 → 奥秘助手退路 → 持续物宿主 → 入场序。
#[component]
pub(super) fn StageSections(env: DeckEnv) -> impl IntoView {
    let DeckEnv { ctx, live } = env;
    // 对手面板关着（专家档、开了奥秘助手）时奥秘助手退到卡组面板顶部：宿主结论 `overlay.panels.secretsInDeck`
    let secrets_on = Memo::new(move |_| {
        live.get()
            && ctx
                .frame
                .overlay
                .with(|o| o.as_ref().is_some_and(|o| o.panels.secrets_in_deck))
    });
    let discover = move || {
        live.get()
            .then(|| view! { <DiscoverSection style:order="-1"/> })
    };
    let secrets = move || {
        secrets_on
            .get()
            .then(|| view! { <SecretsSection style:order="-1"/> })
    };
    let play_order = move || {
        live.get()
            .then(|| view! { <PlayOrderSection side=Side::Mine style:order="6"/> })
    };
    view! {
        {discover}
        {secrets}
        <SectionHost kind=SecKind::Effects side=Side::Mine order="5" live=live/>
        <SectionHost kind=SecKind::Void side=Side::Mine order="5" live=live/>
        <SectionHost kind=SecKind::Godfrey side=Side::Mine order="5" live=live/>
        {play_order}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 墓地与持续物宿主使用准确的种类、侧别标识。
    #[test]
    fn host_keys_follow_sections_ts() {
        assert_eq!(host_key(SecKind::Grave, Side::Mine), "grave:mine");
        assert_eq!(host_key(SecKind::Grave, Side::Opp), "grave:opp");
        assert_eq!(host_key(SecKind::Effects, Side::Mine), "effects:mine");
        assert_eq!(host_key(SecKind::Effects, Side::Opp), "effects:opp");
    }
}
