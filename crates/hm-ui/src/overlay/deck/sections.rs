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

use hm_contract::deck_panel::{MyOtherCardVM, MyOtherTag};
use leptos::prelude::*;

use super::super::ctx::{overlay_card_row, overlay_row_style, times, FoldHead, RowExtra};
use super::super::hud::{
    DiscoverSection, EffectsSection, GraveSection, PlayOrderSection, SecretsSection, Side,
    SpecialZone, SpecialZoneSection,
};
use super::{follow, DeckEnv};
use crate::components::card_row::{card_id_opt, CardRowData};
use crate::i18n::Tr;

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
    let secrets_on = crate::state::memo(move |_| {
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
    let my_other = move || live.get().then(|| view! { <MyOtherSection env=env/> });
    view! {
        {discover}
        {secrets}
        <SectionHost kind=SecKind::Effects side=Side::Mine order="5" live=live/>
        <SectionHost kind=SecKind::Void side=Side::Mine order="5" live=live/>
        <SectionHost kind=SecKind::Godfrey side=Side::Mine order="5" live=live/>
        {play_order}
        {my_other}
    }
}

/// 两侧「已使用 / 其他」共用单行映射（省去重复单态化，保证反制 / 爆牌 / 弃牌 / 变形 / 被偷与变形提示一致）。
#[inline(never)]
#[expect(
    clippy::too_many_arguments,
    reason = "两侧牌行共享同一构造入口，按标量字段传入避免复制中间结构"
)]
pub(in crate::overlay) fn other_tag_row(
    tr: Tr,
    card_id: &str,
    name: &str,
    cost: i64,
    rarity: Option<&str>,
    count: i64,
    premium: u8,
    tag: MyOtherTag,
    into_name: Option<&str>,
    into_card_id: Option<&str>,
    show_single_count: bool,
) -> CardRowData {
    let mut tip_kv = Vec::new();
    let (display_name, source_chip, hover_id) = match tag {
        MyOtherTag::Played => (name.to_owned(), None, card_id),
        MyOtherTag::Countered => (
            name.to_owned(),
            Some(tr.get("overlay.otherCountered")),
            card_id,
        ),
        MyOtherTag::Burned => (
            name.to_owned(),
            Some(tr.get("overlay.otherBurned")),
            card_id,
        ),
        MyOtherTag::Discarded => (
            name.to_owned(),
            Some(tr.get("overlay.otherDiscarded")),
            card_id,
        ),
        MyOtherTag::Transformed => {
            let disp = match into_name.filter(|s| !s.is_empty()) {
                Some(into) => {
                    let s = format!("{name} \u{2192} {into}");
                    tip_kv.push((tr.get("overlay.otherTransformed"), s.clone()));
                    s
                }
                None => name.to_owned(),
            };
            let cid = into_card_id.filter(|s| !s.is_empty()).unwrap_or(card_id);
            (disp, Some(tr.get("overlay.otherTransformed")), cid)
        }
        MyOtherTag::Stolen => (
            name.to_owned(),
            Some(tr.get("overlay.otherStolen")),
            card_id,
        ),
    };
    CardRowData {
        cost,
        name: display_name,
        source_chip,
        right: if show_single_count || count > 1 {
            times(count)
        } else {
            String::new()
        },
        card_id: card_id_opt(hover_id),
        rarity: rarity.map(str::to_owned),
        premium,
        tip_kv,
        ..CardRowData::default()
    }
}

/// 我方「已使用 / 其他」区单行映射：区分已打出、反制、爆牌、弃牌、变形（含原卡到目标卡）与被偷。
pub(super) fn my_other_row(tr: Tr, c: &MyOtherCardVM) -> CardRowData {
    other_tag_row(
        tr,
        &c.card_id,
        &c.name,
        c.cost,
        c.rarity.as_deref(),
        c.count,
        0,
        c.tag,
        c.into_name.as_deref(),
        c.into_card_id.as_deref(),
        false,
    )
}

/// 我方「已使用 / 其他」可折叠分区（`order = 7`，位于入场序之后、墓地之前）。
#[component]
fn MyOtherSection(env: DeckEnv) -> impl IntoView {
    let DeckEnv { ctx, live } = env;
    let tr = ctx.tr;
    let items = follow(live, move || {
        ctx.frame
            .deck_panel
            .with(|p| p.as_ref().map(|p| p.my_other.clone()).unwrap_or_default())
    });
    let total = crate::state::memo(move |_| {
        items.with(|list| list.iter().map(|c| c.count.max(1)).sum::<i64>())
    });
    move || {
        let n = total.get();
        (n > 0).then(|| {
            view! {
                <div class="my-other-block" style:order="7">
                    <FoldHead key="myOther".into() class="sep zone-head">
                        <span class="sep-label">
                            {move || tr.fmt("overlay.myOtherCount", &[("n", &total.get().to_string())])}
                        </span>
                    </FoldHead>
                    {move || {
                        let _dict = tr.tracked();
                        if ctx.ui.collapsed("myOther") {
                            Vec::new()
                        } else {
                            items
                                .get()
                                .into_iter()
                                .map(|c| {
                                    overlay_card_row(
                                        my_other_row(tr, &c),
                                        overlay_row_style(),
                                        RowExtra::default(),
                                    )
                                    .into_any()
                                })
                                .collect::<Vec<AnyView>>()
                        }
                    }}
                </div>
            }
        })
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

    #[test]
    fn my_other_rows_format_transformed_and_tags() {
        let tr = crate::test_support::tr_with(&[
            ("overlay.otherCountered", "反制"),
            ("overlay.otherTransformed", "变形"),
        ]);
        let tf = MyOtherCardVM {
            card_id: "CS2_029".to_owned(),
            name: "火球术".to_owned(),
            cost: 4,
            rarity: Some("FREE".to_owned()),
            count: 1,
            tag: MyOtherTag::Transformed,
            into_name: Some("绵羊".to_owned()),
            into_card_id: Some("CS2_tk1".to_owned()),
        };
        let row = my_other_row(tr, &tf);
        assert_eq!(row.name, "火球术 \u{2192} 绵羊");
        assert_eq!(row.source_chip.as_deref(), Some("变形"));
        assert_eq!(row.card_id.as_deref(), Some("CS2_tk1"));
        assert_eq!(row.right, "");

        let countered = MyOtherCardVM {
            count: 2,
            tag: MyOtherTag::Countered,
            into_name: None,
            into_card_id: None,
            ..tf
        };
        let r2 = my_other_row(tr, &countered);
        assert_eq!(r2.source_chip.as_deref(), Some("反制"));
        assert_eq!(r2.right, "×2");
    }
}
