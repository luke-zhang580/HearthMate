//! 牌库推测分节：标题中的「推测」标签与依据提示，
//! 原型推测行（未导入对手卡组时）与导入卡组行（还有剩余的在前、抽光的沉底）。
//!
//! 宿主口径都在 VM 上：段的显隐 `OppPanelVM.sections.guess`、是否推测 `OppPanelVM.guessInferred`、分节标题的键值提示
//! `OppPanelVM.guessTip`、「推算不可靠」告警 `OppPanelVM.alerts`（在面板告警行里拼）、推测行的百分比
//! `OppGuessCardVM.probPct`、导入卡组行的概率列开关 `OppVM.oddsColumn`、抽牌概率 `CardVM.drawOdds` 与灰显
//! `CardVM.depleted`。留在这里的是行内固定格式（`×n`、概率悬停的「下一抽」「n 抽内」两个固定标签）与排版（两段排）。

use hm_contract::deck_panel::DrawOddsVM;
use hm_contract::opp_panel::OppKvRowVM;
use hm_contract::types::{CardVM, OppGuessCardVM};
use leptos::prelude::*;

use super::super::ctx::use_overlay;
use super::{
    card_id_opt, keyed_rows, order, overlay_card_row, row_keys, row_style, times, ui, RowExtra,
};
use crate::components::card_row::CardRowData;
use crate::i18n::Tr;
use crate::pages::tip_kv_attrs;

/// 牌库推测段（段的显隐由调用方按 `sections.guess` 判）。
#[component]
pub(super) fn GuessSection() -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let inferred = crate::state::memo(move |_| {
        ctx.frame
            .opp_panel
            .with(|p| p.as_ref().is_some_and(|p| p.guess_inferred))
    });
    let sep_tip = crate::state::memo(move |_| {
        let rows = ctx.frame.opp_panel.with(|p| {
            guess_tip_rows(
                tr,
                p.as_ref()
                    .and_then(|p| p.guess_tip.as_deref())
                    .unwrap_or_default(),
            )
        });
        tip_kv_attrs(&rows)
    });
    let sep_kv = move || sep_tip.with(|t| t.as_ref().map(|(kv, _)| kv.clone()));
    let sep_title = move || sep_tip.with(|t| t.as_ref().map(|(_, title)| title.clone()));
    let tag = move || {
        inferred.get().then(|| {
            view! {
                " "
                <span class="sample-tag guess-inferred">{tr.t("overlay.guessInferred")}</span>
            }
        })
    };

    // 推测行：未导入对手卡组且有推测（原型有逐张推测时带概率，只有核心牌时不带）；行键 = cardId
    let guess_keys = crate::state::memo(move |_| {
        ctx.frame.opp.with(|o| {
            let guess = o
                .as_ref()
                .filter(|o| !o.deck_imported)
                .and_then(|o| o.guess.as_deref())
                .unwrap_or_default();
            row_keys(guess.iter().map(|g| g.card_id.as_str()))
        })
    });
    let pick_guess = move |i: usize| {
        let inferred = inferred.get();
        ctx.frame
            .opp
            .with(|o| o.as_ref()?.guess.as_ref()?.get(i).cloned())
            .map(|g| (g, inferred))
    };
    // 导入卡组行：下标按「还有剩余 → 抽光」两段排；跨过 0 才是结构变化
    let deck_idx = crate::state::memo(move |_| {
        ctx.frame.opp.with(|o| {
            o.as_ref()
                .filter(|o| o.deck_imported)
                .map(|o| deck_order(&o.deck))
                .unwrap_or_default()
        })
    });
    // 行键 = 显示次序上的 cardId：一张牌抽光沉底是一次挪动，不牵动其间各行
    let deck_keys = crate::state::memo(move |_| {
        deck_idx.with(|idx| {
            ctx.frame.opp.with(|o| {
                let deck = o.as_ref().map_or(&[][..], |o| o.deck.as_slice());
                row_keys(
                    idx.iter()
                        .map(|&j| deck.get(j).map_or("", |c| c.card_id.as_str())),
                )
            })
        })
    });
    // 概率列是否显示以宿主 `OppVM.oddsColumn` 为准。
    let pick_deck = move |i: usize| {
        let j = deck_idx.with(|idx| idx.get(i).copied())?;
        ctx.frame.opp.with(|o| {
            let o = o.as_ref()?;
            Some(DeckRowIn {
                card: o.deck.get(j)?.clone(),
                reliable: o.deck_model_reliable,
                odds_on: o.odds_column == Some(true),
            })
        })
    };

    view! {
        <super::super::ctx::FoldHead
            key="oppGuess".into()
            class="sep zone-head"
            attr:data-tip-kv=sep_kv
            attr:title=sep_title
        >
            {tr.t("overlay.oppDeckGuess")}
            {tag}
        </super::super::ctx::FoldHead>
        {keyed_rows(tr, guess_keys, pick_guess, guess_row_view)}
        {keyed_rows(tr, deck_keys, pick_deck, deck_row_view)}
    }
}

/// 分节标题的键值提示读取宿主 `OppPanelVM.guessTip`，保持给定行序；键和值各自取词，
/// 交给 `tip_kv_attrs`（空表不挂）。
pub(super) fn guess_tip_rows(tr: Tr, rows: &[OppKvRowVM]) -> Vec<(String, String)> {
    rows.iter()
        .map(|r| (ui(tr, &r.key), ui(tr, &r.value)))
        .collect()
}

/// 导入卡组行将仍有剩余的置前、抽光的置后，两段内部均保持宿主顺序。
pub(super) fn deck_order(deck: &[CardVM]) -> Vec<usize> {
    let alive = deck
        .iter()
        .enumerate()
        .filter(|(_, c)| c.remaining > 0)
        .map(|(i, _)| i);
    let gone = deck
        .iter()
        .enumerate()
        .filter(|(_, c)| c.remaining == 0)
        .map(|(i, _)| i);
    alive.chain(gone).collect()
}

/// 推测行的渲染模型：`CardRow` 数据、附加类与行级单句提示。
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct GuessRow {
    pub data: CardRowData,
    /// 行级提示：非核心牌注明来自本机历史。
    pub tip: Option<String>,
}

/// 推测行有概率时在右端显示概率；只有核心牌、无逐张概率时显示已见或未见。
pub(super) fn guess_row(tr: Tr, g: &OppGuessCardVM, inferred: bool) -> GuessRow {
    let fabled = g.fabled == Some(true);
    let pct = g.prob_pct.clone().unwrap_or_default();
    let right = if g.seen {
        tr.get("overlay.guessSeen")
    } else if fabled {
        tr.get("overlay.guessFabled")
    } else if inferred {
        String::new()
    } else {
        tr.get("overlay.guessUnseen")
    };
    let pct_title =
        (!pct.is_empty()).then(|| tr.fmt("overlay.guessProbTip", &[("pct", pct.as_str())]));
    let data = CardRowData {
        cost: g.cost,
        name: g.name.clone(),
        right,
        card_id: card_id_opt(&g.card_id),
        rarity: g.rarity.clone(),
        depleted: g.seen,
        pct: (inferred && !fabled).then_some(pct),
        pct_title,
        ..CardRowData::default()
    };
    let mut lines = Vec::new();
    if fabled {
        lines.push(tr.get("overlay.guessFabledTip"));
    }
    if inferred && !fabled && g.core != Some(true) {
        lines.push(tr.get("overlay.guessLearned"));
    }
    let tip = (!lines.is_empty()).then(|| lines.join("\n"));
    GuessRow {
        // 原生 `title` 使用行级单句提示；`data-tip` 经 RowExtra 透传。
        data: CardRowData {
            tip: tip.clone(),
            ..data
        },
        tip,
    }
}

fn guess_row_view(tr: Tr, input: &(OppGuessCardVM, bool)) -> impl IntoView {
    let GuessRow { data, tip } = guess_row(tr, &input.0, input.1);
    let style = row_style("");
    let extra = RowExtra {
        flag: ("data-opp-guess", Some("1")),
        order: order::GUESS,
        tip,
        ..RowExtra::default()
    };
    overlay_card_row(data, style, extra)
}

/// 导入卡组行的输入：行 VM + 模型可信 + 概率列开着。
#[derive(Clone, Debug, PartialEq)]
pub(super) struct DeckRowIn {
    pub card: CardVM,
    pub reliable: bool,
    pub odds_on: bool,
}

/// 概率格的悬停：`下一抽 6.7%`，再各累计档 `2 抽内 13.1%` 一行（`DrawOddsVM` 文档的渲染规则）。
pub(super) fn odds_tip(tr: Tr, odds: &DrawOddsVM) -> String {
    let mut lines = vec![format!("{} {}", tr.get("overlay.drawNext"), odds.pct)];
    for w in &odds.within {
        let n = w.draws.to_string();
        lines.push(format!(
            "{} {}",
            tr.fmt("overlay.drawWithin", &[("n", n.as_str())]),
            w.pct
        ));
    }
    lines.join("\n")
}

/// 导入卡组行在模型可信时显示 `×n`，不可信时张数格留空，避免将不确定的逐卡剩余显示为事实。
/// 概率列只在模型可信时有（不可信时分母本身是估的，标百分比等于拿不确定性冒充精度）。
pub(super) fn deck_row(tr: Tr, input: &DeckRowIn) -> CardRowData {
    let c = &input.card;
    let right = if input.reliable {
        times(c.remaining)
    } else {
        String::new()
    };
    let (pct, pct_title) = if input.odds_on {
        match &c.draw_odds {
            Some(odds) => (Some(odds.pct.clone()), Some(odds_tip(tr, odds))),
            None => (Some(String::new()), None),
        }
    } else {
        (None, None)
    };
    CardRowData {
        cost: c.cost,
        name: c.name.clone(),
        right,
        card_id: card_id_opt(&c.card_id),
        rarity: c.rarity.clone(),
        depleted: c.depleted == Some(true),
        pct,
        pct_title,
        ..CardRowData::default()
    }
}

fn deck_row_view(tr: Tr, input: &DeckRowIn) -> impl IntoView {
    let extra = RowExtra {
        flag: (crate::overlay::synergy::attrs::OPP_DECK, Some("1")),
        order: order::GUESS,
        ..RowExtra::default()
    };
    overlay_card_row(deck_row(tr, input), row_style(""), extra).attr(
        crate::overlay::synergy::attrs::CARD_ZONE,
        (input.reliable && input.card.remaining > 0).then_some("deck"),
    )
}

#[cfg(test)]
mod tests {
    use hm_contract::deck_panel::DrawWithinVM;

    use super::super::test_util::tr_with;
    use super::*;

    fn zh() -> Tr {
        tr_with(&[
            ("overlay.oppDeckGuess", "牌库（推算）"),
            ("overlay.guessInferred", "推测"),
            ("overlay.guessBasis", "依据：本机 {n} 局"),
            ("overlay.guessBasisCore", "依据：核心牌先验"),
            ("overlay.guessSeen", "已见"),
            ("overlay.guessUnseen", "未见"),
            ("overlay.guessProbTip", "推测 {pct}：对局占比"),
            ("overlay.guessLearned", "本机历史学到"),
            ("overlay.guessFabled", "组合"),
            (
                "overlay.guessFabledTip",
                "同组未见牌，来自已公开的起始牌库成员",
            ),
            ("overlay.drawNext", "下一抽"),
            ("overlay.drawWithin", "{n} 抽内"),
        ])
    }

    fn g(id: &str, seen: bool) -> OppGuessCardVM {
        OppGuessCardVM {
            card_id: id.to_owned(),
            name: format!("卡{id}"),
            cost: 2,
            seen,
            ..OppGuessCardVM::default()
        }
    }

    fn card(id: &str, remaining: i64) -> CardVM {
        CardVM {
            card_id: id.to_owned(),
            name: format!("卡{id}"),
            cost: 3,
            remaining,
            initial: 2,
            ..CardVM::default()
        }
    }

    /// 有逐张推测时，未见牌显示百分比与推测提示，非核心牌注明来源，
    /// 已见的压暗、不给概率。
    #[test]
    fn inferred_guess_rows() {
        let tr = zh();
        let a = OppGuessCardVM {
            prob: Some(0.925),
            prob_pct: Some("92.5%".to_owned()),
            core: Some(true),
            ..g("A", false)
        };
        let row = guess_row(tr, &a, true);
        assert_eq!(row.data.pct.as_deref(), Some("92.5%"));
        assert_eq!(row.data.pct_title.as_deref(), Some("推测 92.5%：对局占比"));
        assert_eq!(row.data.right, "");
        assert_eq!(row.tip, None);

        let b = OppGuessCardVM {
            prob: Some(0.5),
            prob_pct: Some("50.0%".to_owned()),
            ..g("B", false)
        };
        let row = guess_row(tr, &b, true);
        assert_eq!(row.data.pct.as_deref(), Some("50.0%"));
        assert_eq!(row.tip.as_deref(), Some("本机历史学到"));
        assert_eq!(row.data.tip, row.tip, "原生 title 与 data-tip 使用相同提示");

        let c = OppGuessCardVM {
            core: Some(true),
            ..g("C", true)
        };
        let row = guess_row(tr, &c, true);
        assert_eq!(
            row.data.pct.as_deref(),
            Some(""),
            "已见的不给概率，列留空槽"
        );
        assert_eq!(row.data.pct_title, None);
        assert!(row.data.depleted);
        assert_eq!(row.data.right, "已见");

        let fabled = OppGuessCardVM {
            fabled: Some(true),
            ..g("F", false)
        };
        for inferred in [false, true] {
            let row = guess_row(tr, &fabled, inferred);
            assert_eq!(row.data.right, "组合");
            assert_eq!(row.data.pct, None, "组合依据不冒充当前在牌库的概率");
            assert_eq!(
                row.tip.as_deref(),
                Some("同组未见牌，来自已公开的起始牌库成员")
            );
        }
    }

    /// 只有核心牌而无概率时，不显示概率列与行提示，改为已见或未见。
    #[test]
    fn core_only_guess_rows() {
        let tr = zh();
        let row = guess_row(tr, &g("A", false), false);
        assert_eq!(row.data.pct, None);
        assert_eq!(row.data.right, "未见");
        assert_eq!(row.tip, None);
        let seen = guess_row(tr, &g("C", true), false);
        assert_eq!(seen.data.right, "已见");
        assert!(seen.data.depleted);
    }

    /// 分节提示读取宿主 `OppPanelVM.guessTip`，验证给定行的键和值翻译及顺序，
    /// 缺少提示行时不挂键值表。
    #[test]
    fn sep_tip_rows() {
        use hm_contract::types::UiText;
        let tr = zh();
        let no_vars: [(&'static str, UiText); 0] = [];
        let rows = [OppKvRowVM {
            key: UiText::key("overlay.guessInferred"),
            value: UiText::plural("overlay.guessBasis", 6, no_vars),
        }];
        assert_eq!(
            guess_tip_rows(tr, &rows),
            [("推测".to_owned(), "依据：本机 6 局".to_owned())]
        );
        let core = [OppKvRowVM {
            key: UiText::key("overlay.guessInferred"),
            value: UiText::key("overlay.guessBasisCore"),
        }];
        assert_eq!(
            guess_tip_rows(tr, &core),
            [("推测".to_owned(), "依据：核心牌先验".to_owned())]
        );
        assert!(guess_tip_rows(tr, &[]).is_empty());
        assert!(tip_kv_attrs(&guess_tip_rows(tr, &[])).is_none());
    }

    /// 导入卡组按剩余大于 0 与等于 0 分成两段，段内保序；负数剩余不进入任一段。
    #[test]
    fn imported_deck_order() {
        let deck = [
            card("A", 0),
            card("B", 2),
            card("C", 0),
            card("D", 1),
            card("E", -1),
        ];
        assert_eq!(deck_order(&deck), [1, 3, 0, 2]);
        assert!(deck_order(&[]).is_empty());
    }

    /// 导入卡组行：可信 `×n` + 概率列（抽光行留空槽）+ 悬停逐档；不可信时张数留空、无概率列。
    #[test]
    fn imported_deck_rows() {
        let tr = zh();
        let alive = CardVM {
            draw_odds: Some(DrawOddsVM {
                pct: "6.7%".to_owned(),
                within: vec![
                    DrawWithinVM {
                        draws: 2,
                        pct: "13.1%".to_owned(),
                    },
                    DrawWithinVM {
                        draws: 3,
                        pct: "19.3%".to_owned(),
                    },
                ],
            }),
            ..card("A", 2)
        };
        let row = deck_row(
            tr,
            &DeckRowIn {
                card: alive.clone(),
                reliable: true,
                odds_on: true,
            },
        );
        assert_eq!(row.right, "×2");
        assert_eq!(row.pct.as_deref(), Some("6.7%"));
        assert_eq!(
            row.pct_title.as_deref(),
            Some("下一抽 6.7%\n2 抽内 13.1%\n3 抽内 19.3%")
        );

        let gone = CardVM {
            depleted: Some(true),
            ..card("B", 0)
        };
        let row = deck_row(
            tr,
            &DeckRowIn {
                card: gone,
                reliable: true,
                odds_on: true,
            },
        );
        assert_eq!(row.right, "×0");
        assert_eq!((row.pct.as_deref(), row.pct_title), (Some(""), None));
        assert!(row.depleted);

        let unsure = deck_row(
            tr,
            &DeckRowIn {
                card: alive,
                reliable: false,
                odds_on: false,
            },
        );
        assert_eq!(unsure.right, "", "模型不可信时张数留空");
        assert_eq!(unsure.pct, None, "模型不可信时不出概率列");
        let unsure_gone = deck_row(
            tr,
            &DeckRowIn {
                card: card("C", 0),
                reliable: false,
                odds_on: false,
            },
        );
        assert_eq!(unsure_gone.right, "");
        assert!(!unsure_gone.depleted);
    }
}
