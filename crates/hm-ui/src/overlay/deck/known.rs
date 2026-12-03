//! 牌库顶与牌库底的已知牌分节。卡组侧调用 `known_row` 时令 `prefer_source=true`，右端显示
//! 来源，位置由分节标题说明；对手侧复用同一行模型，但令 `prefer_source=false`，优先显示已知位置。
//!
//! 来源和位置文案读取宿主 `DeckKnownCardVM.sourceText` / `.positionText`。分节不可折叠，
//! 空数组时整段不出。

use hm_contract::types::DeckKnownCardVM;
use leptos::prelude::*;

use super::super::ctx::{overlay_card_row, overlay_row_style, RowExtra};
use super::{follow, DeckEnv};
use crate::components::card_row::{card_id_opt, CardRowData};
use crate::i18n::Tr;
use crate::ui_text;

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
    Other,
}

impl KnownGroup {
    fn labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Top => ("top", "overlay.deckTopKnown"),
            Self::Bottom => ("bottom", "overlay.deckBottomKnown"),
            Self::Other => ("other", "overlay.deckOtherKnown"),
        }
    }
}

/// 一段已知牌（DECK_ORDER.known = 1，紧跟主列表）：`.sep.deck-known-head` 标题（「牌库顶 ×n」）+ 逐行。
/// `top` = 牌库顶（`data-deck-known="top"`），否则牌库底（`"bottom"`）。
///
/// 段只在出没时建 / 卸；张数变化更新标题里的 `×n` 与按下标索引的行。换语言时标题及行内来源 / 位置文案各自更新，
/// 无需替换整个分节。
#[component]
pub(super) fn KnownSection(env: DeckEnv, group: KnownGroup, count: Memo<usize>) -> impl IntoView {
    let DeckEnv { ctx, live, .. } = env;
    let tr = ctx.tr;
    let (flag, title_key) = group.labels();
    let present = Memo::new(move |_| count.get() > 0);
    let rows = follow(live, move || {
        ctx.frame.lang.with(|lang| {
            ctx.frame.deck.with(|d| {
                let slice: &[DeckKnownCardVM] = match d.as_ref() {
                    Some(d) => match group {
                        KnownGroup::Top => &d.top_known,
                        KnownGroup::Bottom => &d.bottom_known,
                        KnownGroup::Other => d.other_known.as_deref().unwrap_or(&[]),
                    },
                    None => &[],
                };
                slice
                    .iter()
                    .map(|c| (known_row(tr, lang, c, true), c.entity_id))
                    .collect::<Vec<_>>()
            })
        })
    });
    move || {
        present.get().then(|| {
            view! {
                <div class="sep deck-known-head" data-deck-known=flag style:order="1">
                    <span class="sep-label">{tr.t(title_key)}</span>
                    <span class="sep-count">{move || format!("×{}", count.get())}</span>
                </div>
                {move || {
                    let _dict = tr.tracked();
                    rows.get()
                        .into_iter()
                        .map(|(data, entity_id)| {
                            overlay_card_row(
                                data,
                                overlay_row_style(),
                                RowExtra {
                                    flag: (crate::overlay::synergy::attrs::DECK_KNOWN, Some(flag)),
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
}
