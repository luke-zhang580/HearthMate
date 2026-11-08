//! 场上随从入场序区块（TS `overlayHud.ts` `playOrderSection` 276–306；亡语触发顺序近似）。
//!
//! 只读宿主：关键词（`BoardMinionVM.keywords`，宿主拼好的文案；只知道一部分时宿主不给，这里就不出）与身材「攻/血」
//! （`BoardMinionVM.atkHp`，宿主只写已知的那项、两项都缺不给）由 `hm_core::opp_panel::decorate_board_minion` 给；
//! 这里只拼「身材 #序号」。

use hm_contract::overlay::OverlayFoldKey;
use leptos::prelude::*;

use super::{fold_block, non_empty, row_class, rows_shape, swap_block, HudRowData, Side};
use crate::i18n::Tr;
use crate::overlay::ctx::use_overlay;
use crate::overlay::frame::OvlBoardMinion as BoardMinionVM;

fn fold_key(side: Side) -> &'static str {
    match side {
        Side::Mine => OverlayFoldKey::PoMine.as_str(),
        Side::Opp => OverlayFoldKey::PoOpp.as_str(),
    }
}

fn title_key(side: Side) -> &'static str {
    match side {
        Side::Mine => "overlay.playOrderMine",
        Side::Opp => "overlay.playOrderOpp",
    }
}

/// 一行入场序（TS `playOrderSection` 的行）：右端「身材 #序号」+ 泰坦技能数 + 关键词，超过 4 项截成 4 项加「+n」；
/// 有关键词、泰坦或拼装文案时整串（拼装文案接在最后）以 ` · ` 连成行说明。
pub(super) fn play_order_row(tr: Tr, m: &BoardMinionVM) -> HudRowData {
    let index = format!("#{}", m.play_index);
    // TS `playOrderRight(playIndex, atkHp)`
    let first = match m.atk_hp.as_deref().filter(|s| !s.is_empty()) {
        Some(atk_hp) => format!("{atk_hp} {index}"),
        None => index,
    };
    let titan = m
        .titan_used
        .map(|n| {
            let n = n.to_string();
            // 古神 4 项、泰坦 3 项（F1-01）
            let max = m.titan_max.unwrap_or(3).to_string();
            tr.fmt(
                "overlay.titanAbilities",
                &[("n", n.as_str()), ("max", max.as_str())],
            )
        })
        .and_then(non_empty);
    let marks = m
        .keywords
        .as_deref()
        .map(|labels| tr.keyword_labels(labels))
        .unwrap_or_default();
    let has_extra = !marks.is_empty() || titan.is_some() || m.assemble.is_some();
    let mut bits = vec![first];
    if let Some(titan) = titan {
        bits.push(titan);
    }
    bits.extend(marks);
    bits.retain(|s| !s.is_empty());
    let right = crate::ui_text::compact_labels(&bits, 4, " ");
    if let Some(text) = &m.assemble {
        bits.push(tr.assemble_text(text));
    }
    HudRowData {
        entity_id: Some(m.entity_id),
        cost: m.cost,
        name: m.name.clone(),
        right,
        card_id: m.card_id.clone(),
        class: row_class(false, &[]),
        tip: has_extra.then(|| bits.join(" · ")),
        ..HudRowData::default()
    }
}

#[derive(Clone, Debug, PartialEq)]
struct PlayOrderModel {
    title: String,
    collapsed: bool,
    rows: Vec<HudRowData>,
}

/// 本侧入场序区块（`.play-order-block`）。门：`OppPanelVM.sections.playOrder`（showPlayOrder，两侧同一口径）且本侧
/// 场上有随从；门关着不留节点。折叠键 `poMine` / `poOpp`。区块根上的 `order` 由调用方经属性展开给（TS `setOrder(po, …)`）。
#[component]
pub(crate) fn PlayOrderSection(side: Side) -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let key = fold_key(side);
    let model = Memo::new(move |_| -> Option<PlayOrderModel> {
        let on = ctx
            .frame
            .opp_panel
            .with(|p| p.as_ref().is_some_and(|p| p.sections.play_order));
        if !on {
            return None;
        }
        let collapsed = ctx.ui.collapsed(key);
        let rows: Option<Vec<HudRowData>> = ctx.frame.board.with(|b| {
            b.as_ref()
                .map(|b| side.of(&b.mine, &b.opp))
                .filter(|list| !list.is_empty())
                .map(|list| {
                    if collapsed {
                        Vec::new()
                    } else {
                        list.iter().map(|m| play_order_row(tr, m)).collect()
                    }
                })
        });
        let rows = rows?;
        Some(PlayOrderModel {
            title: tr.get(title_key(side)),
            collapsed,
            rows,
        })
    });
    swap_block(
        model,
        |m: &PlayOrderModel| rows_shape(m.collapsed, m.rows.iter().map(|r| r.card_id.as_str())),
        move |m| {
            fold_block(
                "play-order-block",
                "sep play-order-head",
                key,
                m.title,
                m.rows,
            )
        },
        side.refit(),
    )
}

#[cfg(test)]
mod tests {
    use super::super::test_util::zh;
    use super::*;

    fn minion(id: &str, play_index: i64) -> BoardMinionVM {
        BoardMinionVM {
            card_id: id.to_owned(),
            name: id.to_owned(),
            cost: 2,
            play_index,
            ..BoardMinionVM::default()
        }
    }

    #[test]
    fn right_is_body_index_titan_marks_and_tip_only_with_extras() {
        let tr = zh();
        let plain = BoardMinionVM {
            atk_hp: Some("3/2".to_owned()),
            ..minion("A", 1)
        };
        let row = play_order_row(tr, &plain);
        assert_eq!(row.right, "3/2 #1");
        assert_eq!(row.tip, None, "没有关键词也没有泰坦：不挂行说明");

        let bare = play_order_row(tr, &minion("B", 4));
        assert_eq!(bare.right, "#4", "身材两项都缺：只写序号");

        let rich = BoardMinionVM {
            atk_hp: Some("3/5".to_owned()),
            titan_used: Some(1),
            keywords: Some(vec![
                hm_contract::types::UiText::key("marker.TAUNT"),
                hm_contract::types::UiText::key("marker.ELUSIVE"),
            ]),
            ..minion("C", 2)
        };
        let row = play_order_row(tr, &rich);
        let titan = tr.fmt("overlay.titanAbilities", &[("n", "1"), ("max", "3")]);
        let taunt = tr.get("marker.TAUNT");
        let elusive = tr.get("marker.ELUSIVE");
        assert_eq!(row.right, format!("3/5 #2 {titan} {taunt} {elusive}"));
        assert_eq!(
            row.tip.as_deref(),
            Some(format!("3/5 #2 · {titan} · {taunt} · {elusive}").as_str())
        );
    }

    /// H-96：重连后宿主只知道一部分关键词时不给 `keywords`，入场序就不出关键词（不拿别的来源补，U-7）。
    #[test]
    fn partial_keywords_after_reconnect_show_none() {
        let tr = zh();
        let partial = BoardMinionVM {
            atk_hp: Some("3/5".to_owned()),
            keywords: None,
            ..minion("C", 2)
        };
        let row = play_order_row(tr, &partial);
        assert_eq!(row.right, "3/5 #2");
        assert_eq!(row.tip, None);
    }

    /// F1-01：古神写 `titanMax = 4`，分母跟着变；缺省按泰坦 3。
    #[test]
    fn old_god_titan_max_shows_four() {
        let tr = zh();
        let god = BoardMinionVM {
            titan_used: Some(2),
            titan_max: Some(4),
            ..minion("BE_013", 1)
        };
        assert!(play_order_row(tr, &god).right.contains("技能 2/4"));
        let titan = BoardMinionVM {
            titan_used: Some(2),
            ..minion("TTN_1", 2)
        };
        assert!(play_order_row(tr, &titan).right.contains("技能 2/3"));
    }
}
