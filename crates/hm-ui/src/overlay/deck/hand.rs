//! 我方手牌分区（TS `deck.ts` 的 `buildDeckHandSection` / `deckHandRight` / `deckHandTipRows`，契约 `DeckVM.hand`）。
//!
//! 给「悬停 / 钉住一张牌 → 记牌器里受影响的行发光」提供可悬停、可定位的一行（`data-my-hand="1"`，协同高亮与内存读卡
//! 悬停在这里找行）。普通 / 专家两档都出；折叠钥匙 `myHand`（默认展开、场景切换不替用户重新展开——那是壳的记账）。
//! 来源档 / 费用档 / 入手回合读宿主 `OwnHandCardVM.sourceKind` / `.costDelta` / `.turnLabel`；这里只把档位映射成图标与
//! 文案键（TS `OWN_HAND_SOURCE_ICON` / `OWN_HAND_SOURCE_I18N`）。

use hm_contract::deck_panel::{HandCostDelta, OwnHandSourceKind};
use hm_contract::overlay::OverlayFoldKey;
use hm_contract::types::OwnHandCardVM;
use leptos::prelude::*;

use super::super::ctx::{overlay_card_row, overlay_row_style, FoldHead, RowExtra};
use super::super::opp::{row_keys, RowKey};
use super::rows::{card_id, cost_i32};
use super::{follow, follow_slice, DeckEnv};
use crate::components::card_row::{CardRowData, CostDelta, RowMark};
use crate::i18n::Tr;
use crate::pages::tip_kv_attrs;
use crate::ui_text;

/// 来源档 → marks 槽图标（TS `OWN_HAND_SOURCE_ICON`；正常抽到不占标记位）。
const fn source_icon(kind: OwnHandSourceKind) -> Option<&'static str> {
    match kind {
        OwnHandSourceKind::Drawn => None,
        OwnHandSourceKind::Gained => Some("i-link"),
        OwnHandSourceKind::Created => Some("i-sparkle"),
        OwnHandSourceKind::Stolen => Some("i-steal"),
    }
}

/// 来源档 → 文案键（TS `OWN_HAND_SOURCE_I18N`；「抽到」借对手手牌那条）。
const fn source_key(kind: OwnHandSourceKind) -> &'static str {
    match kind {
        OwnHandSourceKind::Drawn => "overlay.oppHandDrawn",
        OwnHandSourceKind::Gained => "legend.mark.gained",
        OwnHandSourceKind::Created => "legend.mark.created",
        OwnHandSourceKind::Stolen => "legend.mark.stolen",
    }
}

/// 费用档 → 宝石角标通道（`.cost-down` / `.cost-up`）。
const fn cost_delta(delta: HandCostDelta) -> CostDelta {
    match delta {
        HandCostDelta::Down => CostDelta::Down,
        HandCostDelta::Up => CostDelta::Up,
    }
}

/// 有费用变化且宿主给了卡库费用：`(现费, 原费)`。
fn cost_change(c: &OwnHandCardVM) -> Option<(i64, i64)> {
    c.cost_delta?;
    c.base_cost.map(|base| (c.cost, base))
}

/// 手牌行右端（TS `deckHandRight`）：有费用变化写「现费←原费」，否则写入手回合，都没有留空。
fn hand_right(tr: Tr, lang: &str, c: &OwnHandCardVM) -> String {
    if let Some((now, base)) = cost_change(c) {
        return format!("{now}←{base}");
    }
    c.turn_label
        .as_ref()
        .map(|t| ui_text::render(tr, t, lang))
        .unwrap_or_default()
}

/// 手牌行的键值表（TS `deckHandTipRows`）：来源必给；创建者、费用变化、入手回合、久持各一行（有才给）。
fn hand_tip_rows(tr: Tr, lang: &str, c: &OwnHandCardVM) -> Vec<(String, String)> {
    let source = c.source_kind.unwrap_or_default();
    let mut rows = vec![(tr.get("overlay.oppHandSource"), tr.get(source_key(source)))];
    if let Some(name) = c.creator_name.as_deref().filter(|n| !n.is_empty()) {
        rows.push((
            tr.get("legend.mark.created"),
            tr.fmt("overlay.createdBy", &[("name", name)]),
        ));
    }
    if let Some((now, base)) = cost_change(c) {
        rows.push((tr.get("builder.cost"), format!("{now} ← {base}")));
    }
    if let Some(turn) = &c.turn_label {
        rows.push((
            tr.get("overlay.oppHandEntered"),
            ui_text::render(tr, turn, lang),
        ));
    }
    if let Some(n) = c.turns_in_hand.filter(|n| *n != 0) {
        rows.push((tr.fmt_plural("overlay.oppHandAged", n, &[]), String::new()));
    }
    rows
}

/// 手牌一行（TS `buildDeckHandSection` 的 `mkRow`）：宝石 = 当前费用（变过费的走角标），marks = 来源 + 锻造。
pub(super) fn hand_row(tr: Tr, lang: &str, c: &OwnHandCardVM) -> CardRowData {
    let source = c.source_kind.unwrap_or_default();
    let mut marks = Vec::with_capacity(2);
    if let Some(icon) = source_icon(source) {
        marks.push(RowMark {
            id: icon.to_owned(),
            quality: None,
            label: Some(tr.get(source_key(source))),
        });
    }
    if c.forged == Some(true) {
        marks.push(RowMark {
            id: "i-forge".to_owned(),
            quality: None,
            label: Some(tr.get("legend.mark.forged")),
        });
    }
    CardRowData {
        cost: cost_i32(c.cost),
        name: c.name.clone(),
        right: hand_right(tr, lang, c),
        card_id: card_id(&c.card_id),
        cost_delta: c.cost_delta.map(cost_delta),
        marks,
        tip_kv: hand_tip_rows(tr, lang, c),
        ..CardRowData::default()
    }
}

/// 行键表的一步（`Memo::new_owning` 的函数体，r15-s4-chips）：卡 id 序列没变就原样留下（不分配、不通知）；变了按
/// [`row_keys`] 重算（卡 id + 同 id 第几张，重复的牌也唯一）。`nth` 只由卡 id 序列决定，序列相同则逐个相同，不必再数。
fn hand_keys_step(prev: Option<Vec<RowKey>>, hand: &[OwnHandCardVM]) -> (Vec<RowKey>, bool) {
    match prev {
        Some(prev)
            if prev.len() == hand.len() && prev.iter().zip(hand).all(|(k, c)| k.0 == c.card_id) =>
        {
            (prev, false)
        }
        _ => (row_keys(hand.iter().map(|c| c.card_id.as_str())), true),
    }
}

/// 手牌分区（DECK_ORDER.hand = -1）：折叠头 `.sep.deck-hand-head`（「手牌 N 张」+ 键值表说明）+ 逐行；没有手牌整段不出。
#[component]
pub(super) fn HandSection(env: DeckEnv, count: Memo<usize>) -> impl IntoView {
    let DeckEnv { ctx, live, .. } = env;
    let tr = ctx.tr;
    let present = Memo::new(move |_| count.get() > 0);
    let collapsed = Memo::new(move |_| ctx.ui.collapsed(OverlayFoldKey::MyHand.as_str()));
    // 行键表（同 [`follow`]：面板不可见时冻结、不订阅卡组，与 `count` 同一份快照）
    let keys = Memo::new_owning(move |prev: Option<Vec<RowKey>>| {
        if !live.get() {
            return (prev.unwrap_or_default(), false);
        }
        ctx.frame.deck.with(|d| {
            let hand = d
                .as_ref()
                .and_then(|d| d.hand.as_deref())
                .unwrap_or_default();
            hand_keys_step(prev, hand)
        })
    });
    move || {
        present.get().then(|| {
            let label = move || {
                let n = count.get().to_string();
                tr.fmt("deck.hand", &[("n", n.as_str())])
            };
            let tip = Memo::new(move |_| {
                tip_kv_attrs(&[(tr.get("overlay.hand"), tr.get("overlay.myHandTip"))])
                    .unwrap_or_default()
            });
            // 按牌身份（卡 id + 同 id 第几张）的带键 `<For>`（r15-s4-chips；w4-parity-audit-b §8 R1）：抽一张只加那一行、
            // 打出一张只卸那一行，其后各行跟着身份挪位、DOM 原样留着（改前按下标：打出第 k 张，k 之后每行都换成别的牌、
            // 整行重拼重建）
            let rows = view! {
                <For
                    each={move || if collapsed.get() { Vec::new() } else { keys.get() }}
                    key={|k: &RowKey| k.clone()}
                    children={move |k: RowKey| view! { <HandRow env=env keys=keys card_key=k/> }.into_any()}
                />
            };
            view! {
                <FoldHead
                    key=OverlayFoldKey::MyHand.as_str().to_owned()
                    class="sep deck-hand-head"
                    attr:data-tip-kv=move || tip.with(|t| t.0.clone())
                    attr:title=move || tip.with(|t| t.1.clone())
                    style:order="-1"
                >
                    <span class="sep-label">{label}</span>
                </FoldHead>
                {rows}
            }
        })
    }
}

#[component]
fn HandRow(env: DeckEnv, keys: Memo<Vec<RowKey>>, card_key: RowKey) -> impl IntoView {
    let DeckEnv { ctx, live, .. } = env;
    let tr = ctx.tr;
    // 本张此刻的下标（行键表变了才重找）：打出前面的牌后跟着身份挪位，行本身不换新
    let at = Memo::new(move |_| keys.with(|ks| ks.iter().position(|k| *k == card_key)));
    // 窄订阅：本张手牌（在借用上比较，卡组别处变了不通知）；行数据只在它或语言变了时重拼（r15-ovl-perf-rows）。
    // 下标在卡组借用里读：行键表若要重算会再借一次卡组——同一 Memo 的读借用可叠，卡组此刻已是新值、不会重算写入
    let card = follow_slice(env, move |d| {
        let ix = at.get()?;
        d.hand.as_ref()?.get(ix)
    });
    let row = follow(live, move || {
        ctx.frame
            .lang
            .with(|lang| card.with(|c| c.as_ref().map(|c| hand_row(tr, lang, c))))
    });
    move || {
        let _dict = tr.tracked();
        row.get().map(|data| {
            overlay_card_row(
                data,
                overlay_row_style(),
                RowExtra {
                    flag: ("data-my-hand", Some("1")),
                    order: "-1",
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

    use hm_contract::types::UiText;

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

    fn zh() -> Tr {
        tr_with(&[
            ("overlay.oppHandSource", "来源"),
            ("overlay.oppHandDrawn", "抽到"),
            ("legend.mark.created", "生成"),
            ("legend.mark.stolen", "偷取"),
            ("legend.mark.forged", "已锻造"),
            ("overlay.createdBy", "由 {name} 生成"),
            ("builder.cost", "费用"),
            ("overlay.oppHandEntered", "入手"),
            ("overlay.turn", "回合 {n}"),
            ("overlay.oppHandStart", "起手"),
            ("overlay.oppHandAged", "已在手 {n} 回合"),
        ])
    }

    /// 源码锁（w4-parity-audit-b §8 R1 + r15-s4-chips）：我方手牌行是按牌身份的带键 `<For>`（抽 / 打一张只增删那一行），
    /// 不再整段 `collect_view`，也不再按下标（打出前面的牌时其后各行整行换新）。
    #[test]
    fn hand_rows_are_keyed_for() {
        let src = include_str!("hand.rs");
        let body = src
            .split("fn HandSection(")
            .nth(1)
            .and_then(|b| b.split("\n}\n").next())
            .unwrap_or_default();
        assert!(body.contains("<For"));
        assert!(body.contains("key={|k: &RowKey| k.clone()}"));
        assert!(!body.contains(concat!("key={|ix: &usize|", " *ix}")));
        assert!(!body.contains(concat!(".collect", "_view()")));
        let row = src
            .split("fn HandRow(")
            .nth(1)
            .and_then(|b| b.split("\n}\n").next())
            .unwrap_or_default();
        assert!(row.contains("let ix = at.get()?;"));
        assert!(!row.contains(concat!(".clon", "ed()")));
    }

    /// r15-s4-chips：行键 = 卡 id + 同 id 第几张；打出中间一张时其余牌的键不变（DOM 跟着挪），卡 id 序列不变（费用 /
    /// 回合等变了）不分配、不通知。
    #[test]
    fn hand_keys_follow_card_identity() {
        let hand = |ids: &[&str]| -> Vec<OwnHandCardVM> {
            ids.iter()
                .map(|id| OwnHandCardVM {
                    card_id: (*id).to_owned(),
                    ..OwnHandCardVM::default()
                })
                .collect()
        };
        let (keys, changed) = hand_keys_step(None, &hand(&["A", "B", "A", "C"]));
        assert!(changed);
        assert_eq!(
            keys,
            [
                ("A".to_owned(), 0),
                ("B".to_owned(), 0),
                ("A".to_owned(), 1),
                ("C".to_owned(), 0),
            ]
        );
        // 打出中间的 B：其余三张的键原样留着，只少一行
        let (after, changed) = hand_keys_step(Some(keys.clone()), &hand(&["A", "A", "C"]));
        assert!(changed);
        assert!(after.iter().all(|k| keys.contains(k)));
        assert_eq!(after.len(), 3);
        // 卡 id 序列没变（只有费用变了）：原样留下、不通知
        let mut same = hand(&["A", "A", "C"]);
        same[2].cost = 9;
        let (kept, changed) = hand_keys_step(Some(after.clone()), &same);
        assert!(!changed);
        assert_eq!(kept, after);
        // 抽一张：末尾多一个键
        let (drawn, changed) = hand_keys_step(Some(kept), &hand(&["A", "A", "C", "D"]));
        assert!(changed);
        assert_eq!(drawn.last(), Some(&("D".to_owned(), 0)));
        assert!(hand_keys_step(None, &[]).0.is_empty());
    }

    /// overlayHandHighlightDom 的渲染半边：减费行「现费←原费」+ 角标，生成 / 锻造两枚标记，键值表逐行。
    #[test]
    fn hand_row_maps_source_cost_and_turn() {
        let c = OwnHandCardVM {
            card_id: "CS2_029".to_owned(),
            name: "火球术".to_owned(),
            cost: 2,
            base_cost: Some(4),
            creator_name: Some("奥术智慧".to_owned()),
            forged: Some(true),
            turns_in_hand: Some(2),
            source_kind: Some(OwnHandSourceKind::Created),
            cost_delta: Some(HandCostDelta::Down),
            turn_label: Some(UiText::with_vars("overlay.turn", [("n", UiText::raw("3"))])),
            ..OwnHandCardVM::default()
        };
        let row = hand_row(zh(), "zh-CN", &c);
        assert_eq!(row.right, "2←4");
        assert_eq!(row.cost, 2);
        assert_eq!(row.cost_delta, Some(CostDelta::Down));
        let marks: Vec<&str> = row.marks.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(marks, ["i-sparkle", "i-forge"]);
        assert_eq!(row.marks[0].label.as_deref(), Some("生成"));
        assert_eq!(
            row.tip_kv,
            vec![
                ("来源".to_owned(), "生成".to_owned()),
                ("生成".to_owned(), "由 奥术智慧 生成".to_owned()),
                ("费用".to_owned(), "2 ← 4".to_owned()),
                ("入手".to_owned(), "回合 3".to_owned()),
                ("已在手 2 回合".to_owned(), String::new()),
            ]
        );
        assert_eq!(row.tip_title, None, "手牌行键值表不带标题");
    }

    #[test]
    fn drawn_card_has_no_mark_and_shows_entry_turn() {
        let c = OwnHandCardVM {
            card_id: "X".to_owned(),
            name: "寒冰箭".to_owned(),
            cost: 2,
            turn_label: Some(UiText::key("overlay.oppHandStart")),
            ..OwnHandCardVM::default()
        };
        let row = hand_row(zh(), "zh-CN", &c);
        assert!(row.marks.is_empty(), "正常抽到不占标记位");
        assert_eq!(row.right, "起手");
        assert_eq!(row.cost_delta, None);
        assert_eq!(row.tip_kv[0], ("来源".to_owned(), "抽到".to_owned()));
        // 宿主给了费用档却没给卡库费用：不写「现费←原费」，回落入手回合（TS 同条件）
        let odd = OwnHandCardVM {
            cost_delta: Some(HandCostDelta::Up),
            ..c
        };
        assert_eq!(hand_right(zh(), "zh-CN", &odd), "起手");
        assert_eq!(source_icon(OwnHandSourceKind::Stolen), Some("i-steal"));
        assert_eq!(source_key(OwnHandSourceKind::Gained), "legend.mark.gained");
    }
}
