//! 「上次战斗」区块（TS `overlayBg/combat.ts`）：可折叠的双方（Duo 四方）阵容回看。
//!
//! 列与列标题（含回合）、对手那一列取谁的盘面都是宿主结论（`BgPanelVM.lastCombat`）；盘面按列的 `side` 取：我方 =
//! `bg.myCombatBoard`、队友 = `bg.duoBoards.*.board`、对手 = 宿主挑好随 VM 带上的 `oppBoard`。折叠态是渲染层的
//! [`super::BgView::combat_collapsed`]（缺省收起）；收起时列不建，`Memo` 也不算。

use hm_contract::bg_panel::{BgCombatSide, BgLastCombatVM};
use hm_contract::types::{BgBoardSnapVM, UiText};
use leptos::prelude::*;

use super::{panel_memo, toggle_head, ui, BgView, BoardCard};
use crate::components::card_row::CardRow;
use crate::overlay::ctx::{overlay_row_style, use_overlay, OverlayCtx};
use crate::overlay::frame::OvlBg as BgVM;

/// 一列：标题 + 要画的卡（空 = 写「—」）。
#[derive(Clone, Debug, PartialEq)]
struct CombatColumn {
    title: UiText,
    cards: Vec<BoardCard>,
}

/// 列的盘面（按宿主给的 `side` 取原样数据）。
fn side_snap<'a>(
    bg: &'a BgVM,
    lc: &'a BgLastCombatVM,
    side: BgCombatSide,
) -> Option<&'a BgBoardSnapVM> {
    let duo = bg.duo_boards.as_ref();
    match side {
        BgCombatSide::Mine => bg.my_combat_board.as_ref(),
        BgCombatSide::MyTeammate => duo.and_then(|d| d.my_teammate.as_ref()).map(|d| &d.board),
        BgCombatSide::Opp => lc.opp_board.as_ref(),
        BgCombatSide::OppTeammate => duo.and_then(|d| d.opp_teammate.as_ref()).map(|d| &d.board),
    }
}

/// 宿主列 → 要画的列（卡右侧是身材）。
fn columns(bg: &BgVM, lc: &BgLastCombatVM) -> Vec<CombatColumn> {
    lc.columns
        .iter()
        .map(|c| CombatColumn {
            title: c.title.clone(),
            cards: side_snap(bg, lc, c.side)
                .map(|s| s.cards.iter().map(BoardCard::with_stats).collect())
                .unwrap_or_default(),
        })
        .collect()
}

/// `.bg-combat-block`：我方与对手都没有盘面时宿主不给，整块不出。
#[component]
pub(super) fn CombatBlock(st: BgView) -> impl IntoView {
    let ctx = use_overlay();
    let present = panel_memo(ctx, |p| p.last_combat.is_some());
    move || present.get().then(|| combat_block(ctx, st))
}

fn combat_block(ctx: OverlayCtx, st: BgView) -> impl IntoView {
    let tr = ctx.tr;
    let cols = Memo::new(move |_| {
        ctx.frame.bg.with(|bg| {
            ctx.frame.bg_panel.with(|p| {
                match (bg.as_ref(), p.as_ref().and_then(|p| p.last_combat.as_ref())) {
                    (Some(bg), Some(lc)) => columns(bg, lc),
                    _ => Vec::new(),
                }
            })
        })
    });
    let collapsed = st.combat_collapsed;
    let label = view! { <span class="sep-label">{tr.t("bg.lastCombat")}</span> }.into_any();
    view! {
        <div class="bg-combat-block">
            {toggle_head(
                "sep bg-combat-head head",
                collapsed.into(),
                Box::new(move || collapsed.update(|c| *c = !*c)),
                label,
            )}
            {move || {
                (!collapsed.get())
                    .then(|| {
                        view! {
                            <div class="bg-combat-cols">
                                {move || {
                                    cols.get()
                                        .into_iter()
                                        .map(|c| combat_column(ctx, c))
                                        .collect_view()
                                }}
                            </div>
                        }
                    })
            }}
        </div>
    }
}

/// `.bg-combat-col`：标题 + 卡牌行（右侧身材）；盘面空时一行「—」。
fn combat_column(ctx: OverlayCtx, c: CombatColumn) -> AnyView {
    let cards = if c.cards.is_empty() {
        view! { <div class="bg-board-names">"—"</div> }.into_any()
    } else {
        c.cards
            .into_iter()
            .map(|card| {
                view! { <CardRow data=card.row_data() style=overlay_row_style()/> }.into_any()
            })
            .collect_view()
            .into_any()
    };
    view! {
        <div class="bg-combat-col">
            <div class="sep bg-combat-col-title">{ui(ctx, &c.title)}</div>
            {cards}
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_contract::bg_panel::BgCombatColumnVM;
    use hm_contract::types::{BgBoardCardVM, BgDuoBoardVM, BgDuoBoardsVM};

    fn snap(turn: i64, ids: &[&str]) -> BgBoardSnapVM {
        BgBoardSnapVM {
            turn,
            cards: ids
                .iter()
                .map(|id| BgBoardCardVM {
                    card_id: (*id).to_owned(),
                    name: (*id).to_owned(),
                    cost: 1,
                    atk: Some(2),
                    health: Some(3),
                    ..BgBoardCardVM::default()
                })
                .collect(),
        }
    }

    fn col(side: BgCombatSide) -> BgCombatColumnVM {
        BgCombatColumnVM {
            side,
            title: UiText::raw(format!("{side:?}")),
        }
    }

    /// D-5 / F2-11 + Duo 四方：每列按 side 取盘面，右列是身材；没有盘面的列为空（画「—」）。
    #[test]
    fn columns_pick_boards_by_side() {
        let bg = BgVM {
            my_combat_board: Some(snap(5, &["M1"])),
            duo_boards: Some(BgDuoBoardsVM {
                my_teammate: Some(BgDuoBoardVM {
                    board: snap(5, &["T1", "T2"]),
                    ..BgDuoBoardVM::default()
                }),
                opp_teammate: None,
            }),
            ..BgVM::default()
        };
        let lc = BgLastCombatVM {
            opp_board: Some(snap(5, &["O1"])),
            columns: vec![
                col(BgCombatSide::Mine),
                col(BgCombatSide::MyTeammate),
                col(BgCombatSide::Opp),
                col(BgCombatSide::OppTeammate),
            ],
        };
        let cols = columns(&bg, &lc);
        let ids: Vec<Vec<&str>> = cols
            .iter()
            .map(|c| c.cards.iter().map(|x| x.card_id.as_str()).collect())
            .collect();
        assert_eq!(
            ids,
            vec![vec!["M1"], vec!["T1", "T2"], vec!["O1"], Vec::<&str>::new()]
        );
        assert_eq!(cols[0].cards[0].right, "2/3");
        let no_opp = BgLastCombatVM {
            opp_board: None,
            columns: vec![col(BgCombatSide::Opp)],
        };
        assert!(
            columns(&bg, &no_opp)[0].cards.is_empty(),
            "对手没有盘面：列照出、写「—」"
        );
    }
}
