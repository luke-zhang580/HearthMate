//! 牌库顶 / 底已知牌两段（TS `deckKnown.ts` 的 `buildDeckKnownSection`，卡组面板以 `preferSource: true` 调用：右端写
//! 已知来源，位置已由分节标题说明）。
//!
//! 文案读宿主 `DeckKnownCardVM.sourceText` / `.positionText`（WASM 批 4 O-01）。刻意**不可折叠**（同 TS：通常只有一到
//! 三行、是本局确定性最高的信息，给它折叠钥匙就要进「跨局重置 + 场景默认展开集」）。空数组整段不出。

use hm_contract::types::DeckKnownCardVM;
use leptos::prelude::*;

use super::super::ctx::{overlay_card_row, overlay_row_style, RowExtra};
use super::rows::{card_id, cost_i32};
use super::{follow, DeckEnv};
use crate::components::card_row::CardRowData;
use crate::i18n::Tr;
use crate::ui_text;

/// 已知牌一行（TS `deckKnownRight(c, true)` + `deckKnownTipRows`）：右端恒写来源；键值表来源必给、位置可知时补一行。
pub(super) fn known_row(tr: Tr, lang: &str, c: &DeckKnownCardVM) -> CardRowData {
    let source = c
        .source_text
        .as_ref()
        .map(|t| ui_text::render(tr, t, lang))
        .unwrap_or_default();
    let mut tip_kv = vec![(tr.get("overlay.deckKnownSource"), source.clone())];
    if let Some(pos) = &c.position_text {
        tip_kv.push((
            tr.get("overlay.deckKnownPosition"),
            ui_text::render(tr, pos, lang),
        ));
    }
    CardRowData {
        cost: cost_i32(c.cost),
        name: c.name.clone(),
        right: source,
        card_id: card_id(&c.card_id),
        tip_kv,
        ..CardRowData::default()
    }
}

/// 一段已知牌（DECK_ORDER.known = 1，紧跟主列表）：`.sep.deck-known-head` 标题（「牌库顶 ×n」）+ 逐行。
/// `top` = 牌库顶（`data-deck-known="top"`），否则牌库底（`"bottom"`）。
///
/// 段只在出没时建 / 卸；张数变了只改标题里的 `×n` 与增删那一行（按下标的带键 `<For>`），换语言只改标题文字——不再整段
/// 新建 + 卸旧（w4-parity-audit-b §8 R1 / R3）。
#[component]
pub(super) fn KnownSection(env: DeckEnv, top: bool, count: Memo<usize>) -> impl IntoView {
    let tr = env.ctx.tr;
    let (flag, title_key) = if top {
        ("top", "overlay.deckTopKnown")
    } else {
        ("bottom", "overlay.deckBottomKnown")
    };
    let present = Memo::new(move |_| count.get() > 0);
    move || {
        present.get().then(|| {
            view! {
                <div class="sep deck-known-head" data-deck-known=flag style:order="1">
                    <span class="sep-label">{tr.t(title_key)}</span>
                    <span class="sep-count">{move || format!("×{}", count.get())}</span>
                </div>
                <For
                    each={move || 0..count.get()}
                    key={|ix: &usize| *ix}
                    children={move |ix: usize| view! { <KnownRow env=env top=top ix=ix/> }.into_any()}
                />
            }
        })
    }
}

#[component]
fn KnownRow(env: DeckEnv, top: bool, ix: usize) -> impl IntoView {
    let DeckEnv { ctx, live, .. } = env;
    let tr = ctx.tr;
    let flag = if top { "top" } else { "bottom" };
    let row = follow(live, move || {
        ctx.frame.lang.with(|lang| {
            ctx.frame.deck.with(|d| {
                d.as_ref()
                    .and_then(|d| {
                        if top {
                            d.top_known.get(ix)
                        } else {
                            d.bottom_known.get(ix)
                        }
                    })
                    .map(|c| known_row(tr, lang, c))
            })
        })
    });
    move || {
        let _dict = tr.tracked();
        row.get().map(|data| {
            overlay_card_row(
                data,
                overlay_row_style(),
                RowExtra {
                    flag: ("data-deck-known", Some(flag)),
                    order: "1",
                    tip: None,
                    ..RowExtra::default()
                },
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use hm_contract::types::{DeckKnownSource, UiText};

    use super::*;
    use crate::i18n::I18n;

    fn tr_with(pairs: &[(&str, &str)]) -> Tr {
        let tr = Tr::default();
        let dict: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        tr.set(I18n::new("zh-CN".to_owned(), dict));
        tr
    }

    /// 源码锁（w4-parity-audit-b §8 R1 / R3）：已知牌行是带键 `<For>`；段外层闭包只看「有没有」，标题文字走取词闭包。
    #[test]
    fn known_rows_are_keyed_for() {
        let src = include_str!("known.rs");
        let body = src
            .split("fn KnownSection(")
            .nth(1)
            .and_then(|b| b.split("\n}\n").next())
            .unwrap_or_default();
        assert!(body.contains("<For"));
        assert!(body.contains("present.get().then("));
        assert!(body.contains("tr.t(title_key)"));
        assert!(!body.contains(concat!(".collect", "_view()")));
    }

    /// overlayDeckDom (2)：牌库顶两行右端写已知来源；键值表来源 + 位置。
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
            source: DeckKnownSource::Dredge,
            source_text: Some(UiText::key("overlay.deckKnown.dredge")),
            position_text: Some(UiText::key("overlay.deckPosTop")),
            ..DeckKnownCardVM::default()
        };
        let row = known_row(tr, "zh-CN", &c);
        assert_eq!(row.right, "挖掘");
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
        assert_eq!(known_row(tr, "zh-CN", &no_pos).tip_kv.len(), 1);
    }
}
