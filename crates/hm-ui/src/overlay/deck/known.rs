//! 牌库顶与牌库底的已知牌分节。卡组侧调用 `known_row` 时令 `prefer_source=true`，右端显示
//! 来源，位置由分节标题说明；对手侧复用同一行模型，但令 `prefer_source=false`，优先显示已知位置。
//!
//! 来源和位置文案读取宿主 `DeckKnownCardVM.sourceText` / `.positionText`。分节不可折叠，
//! 空数组时整段不出。

use hm_contract::types::DeckKnownCardVM;
use leptos::prelude::*;

use crate::state::AnyMemo as Memo;

use super::super::ctx::{overlay_card_row, overlay_row_style, FoldHead, RowExtra};
use super::{follow, DeckEnv};
use crate::components::card_row::{card_id_opt, CardRowData};
use crate::i18n::Tr;
use crate::ui_text;

pub(super) fn known_order_tag(tr: Tr, group: KnownGroup, idx: usize, total: usize) -> String {
    match group {
        KnownGroup::Top => format!("#{}", idx + 1),
        KnownGroup::Bottom => {
            let n = total.saturating_sub(idx).max(1);
            tr.fmt("overlay.deckBottomOrder", &[("n", &n.to_string())])
        }
    }
}

/// 已知牌行的键值提示总有来源，位置已知时再补位置；右端内容按 `prefer_source` 决定：
/// `prefer_source`（卡组面板，位置已由分节标题说明）恒写来源；否则（对手面板）位置可知时写位置（这一行最硬的信息），
/// 没有位置才写来源。
pub(in crate::overlay) fn known_row(
    tr: Tr,
    lang: &str,
    c: &DeckKnownCardVM,
    prefer_source: bool,
) -> CardRowData {
    let source = c
        .source_text
        .as_ref()
        .map(|t| ui_text::render(tr, t, lang))
        .unwrap_or_default();
    let position = c
        .position_text
        .as_ref()
        .map(|t| ui_text::render(tr, t, lang));
    let mut tip_kv = vec![(tr.get("overlay.deckKnownSource"), source.clone())];
    if let Some(p) = &position {
        tip_kv.push((tr.get("overlay.deckKnownPosition"), p.clone()));
    }
    let right = match position {
        Some(p) if !prefer_source => p,
        _ => source,
    };
    CardRowData {
        cost: c.cost,
        rarity: c.rarity.clone(),
        name: c
            .name_text
            .as_ref()
            .map_or_else(|| c.name.clone(), |t| ui_text::render(tr, t, lang)),
        source_chip: None,
        right,
        card_id: card_id_opt(&c.card_id),
        tip_kv,
        ..CardRowData::default()
    }
}

#[derive(Clone, Copy)]
pub(in crate::overlay) enum KnownGroup {
    Top,
    Bottom,
}

impl KnownGroup {
    fn labels(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Top => ("top", "overlay.deckTopKnown", "deckTop"),
            Self::Bottom => ("bottom", "overlay.deckBottomKnown", "deckBottom"),
        }
    }
}

/// 一段已知牌（DECK_ORDER.known = 1，紧跟主列表）：可折叠分节（`deckTop` / `deckBottom`，跨局复位展开）+ 逐行
/// （右端显示 `#1`/`#2`/`底1` 顺位，完整来源留在键值提示中）。
#[component]
pub(super) fn KnownSection(env: DeckEnv, group: KnownGroup, count: Memo<usize>) -> impl IntoView {
    let DeckEnv { ctx, live, .. } = env;
    let tr = ctx.tr;
    let (flag, title_key, fold_key) = group.labels();
    let present = crate::state::memo(move |_| count.get() > 0);
    let rows = follow(live, move || {
        let live_costs = ctx
            .frame
            .deck_panel
            .with(|p| p.as_ref().map(|p| p.live_costs.clone()).unwrap_or_default());
        ctx.frame.lang.with(|lang| {
            ctx.frame.deck.with(|d| {
                let slice: &[DeckKnownCardVM] = match d.as_ref() {
                    Some(d) => match group {
                        KnownGroup::Top => &d.top_known,
                        KnownGroup::Bottom => &d.bottom_known,
                    },
                    None => &[],
                };
                let total = slice.len();
                slice
                    .iter()
                    .enumerate()
                    .map(|(idx, c)| {
                        let mut data = known_row(tr, lang, c, true);
                        data.right = known_order_tag(tr, group, idx, total);
                        if let Some(lc) = live_costs.iter().find(|l| l.card_id == c.card_id) {
                            if lc.cost != lc.base_cost {
                                data.cost = lc.cost;
                                data.cost_delta = if lc.cost < lc.base_cost { -1 } else { 1 };
                            }
                        }
                        (data, c.entity_id)
                    })
                    .collect::<Vec<_>>()
            })
        })
    });
    move || {
        present.get().then(|| {
            view! {
                <div class="known-block" data-deck-known=flag style:order="1">
                    <FoldHead key=fold_key.into() class="sep zone-head deck-known-head">
                        <span class="sep-label">{tr.t(title_key)}</span>
                        <span class="sep-count">{move || format!("×{}", count.get())}</span>
                    </FoldHead>
                    {move || {
                        let _dict = tr.tracked();
                        if ctx.ui.collapsed(fold_key) {
                            return Vec::new();
                        }
                        rows.get()
                            .into_iter()
                            .map(|(data, entity_id)| {
                                overlay_card_row(
                                    data,
                                    overlay_row_style(),
                                    RowExtra {
                                        flag: (
                                            crate::overlay::synergy::attrs::DECK_KNOWN,
                                            Some(flag),
                                        ),
                                        entity_id,
                                        order: "1",
                                        tip: None,
                                        ..RowExtra::default()
                                    },
                                )
                                .into_any()
                            })
                            .collect::<Vec<AnyView>>()
                    }}
                </div>
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use hm_contract::types::{DeckKnownSource, UiText};

    use super::*;
    use crate::test_support::tr_with;

    /// 牌库顶已知牌的右端显示来源，键值提示包含来源与已知位置。
    #[test]
    fn known_rows_show_source_and_kv_position() {
        let tr = tr_with(&[
            ("overlay.deckKnown.dredge", "挖掘"),
            ("overlay.deckPosTop", "牌库顶"),
            ("overlay.deckKnownSource", "来源"),
            ("overlay.deckKnownPosition", "位置"),
        ]);
        let c = DeckKnownCardVM {
            card_id: "T1".to_owned(),
            name: "寒冰箭".to_owned(),
            cost: 2,
            rarity: Some("COMMON".into()),
            source: DeckKnownSource::Dredge,
            source_text: Some(UiText::key("overlay.deckKnown.dredge")),
            position_text: Some(UiText::key("overlay.deckPosTop")),
            ..DeckKnownCardVM::default()
        };
        let row = known_row(tr, "zh-CN", &c, true);
        assert_eq!(row.right, "挖掘");
        assert_eq!(row.rarity.as_deref(), Some("COMMON"));
        assert_eq!(row.card_id.as_deref(), Some("T1"));
        assert_eq!(
            row.tip_kv,
            vec![
                ("来源".to_owned(), "挖掘".to_owned()),
                ("位置".to_owned(), "牌库顶".to_owned())
            ]
        );
        assert_eq!(row.pct, None, "已知牌段不造概率列");
        // 位置不可知：键值表只有来源一行
        let no_pos = DeckKnownCardVM {
            position_text: None,
            ..c
        };
        assert_eq!(known_row(tr, "zh-CN", &no_pos, true).tip_kv.len(), 1);
    }

    /// 对手面板带位置的 PlacedByEffect 只在右侧显示位置，不叠加来源芯片挤占卡名；完整来源留在键值提示中。
    #[test]
    fn opp_placed_by_effect_avoids_double_right_badge() {
        let tr = tr_with(&[
            ("overlay.deckKnown.placedByEffect", "卡牌效果置顶"),
            ("overlay.deckPosTop", "牌库顶"),
            ("overlay.deckKnownSource", "来源"),
            ("overlay.deckKnownPosition", "位置"),
        ]);
        let c = DeckKnownCardVM {
            card_id: "T1".to_owned(),
            name: "未知恶魔（原始费用不小于5）".to_owned(),
            cost: 5,
            source: DeckKnownSource::PlacedByEffect,
            source_text: Some(UiText::key("overlay.deckKnown.placedByEffect")),
            position_text: Some(UiText::key("overlay.deckPosTop")),
            ..DeckKnownCardVM::default()
        };
        let row = known_row(tr, "zh-CN", &c, false);
        assert_eq!(row.source_chip, None);
        assert_eq!(row.right, "牌库顶");
        assert_eq!(
            row.tip_kv,
            vec![
                ("来源".to_owned(), "卡牌效果置顶".to_owned()),
                ("位置".to_owned(), "牌库顶".to_owned()),
            ]
        );
    }

    #[test]
    fn known_order_tags_and_cross_match_fold_reset() {
        let tr = tr_with(&[("overlay.deckBottomOrder", "底{n}")]);
        assert_eq!(known_order_tag(tr, KnownGroup::Top, 0, 2), "#1");
        assert_eq!(known_order_tag(tr, KnownGroup::Top, 1, 2), "#2");
        assert_eq!(known_order_tag(tr, KnownGroup::Bottom, 0, 2), "底2");
        assert_eq!(known_order_tag(tr, KnownGroup::Bottom, 1, 2), "底1");

        let mut folds = std::collections::HashMap::from([
            ("deckTop".to_owned(), true),
            ("deckBottom".to_owned(), true),
        ]);
        crate::overlay::phase::reset_folds(&mut folds);
        assert_eq!(folds.get("deckTop"), Some(&false));
        assert_eq!(folds.get("deckBottom"), Some(&false));
    }
}
