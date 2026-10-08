//! 墓地区块（TS `overlayHud.ts` `graveSection` 512–633）：面板末尾的可折叠墓地，区头「墓地 ×N」、机制池徽章（可复活 /
//! 亡语 / 鱼人，两侧同一套）、阵亡随从（一只只列一次，池归属是行内标记）→「被弃」→「被磨」。
//!
//! 只读宿主：合计（`GraveVM.mineTotal` / `.oppTotal`）、要出的池徽章及顺序（`GravePoolsVM.badges`）、阵亡行的池标记
//! （`GraveCardVM.poolMarks`）都由 `hm_core::opp_panel::decorate_grave` 给，行序是宿主 VM 的序（kind → cost → 卡名）。
//!
//! 折叠态不在壳的折叠表里，是本包的 [`super::grave_collapsed`]（工具条「区块」弹层也读写它），新一局（`OverlayVM.matchKey`
//! 变了）回到展开（TS `applyDefaultBlockSets` 的 `setGraveCollapsed(…, false)`）。复位由 [`install_grave_reset`] 在常驻的
//! 卡组面板根组件里挂一次，与墓地区块此刻挂没挂上无关（w4-parity-audit-b #103：区块跨局未挂——战棋局、局中关对手
//! 面板、专家档关墓地——重新挂上时不该把上一局的收起态带进新局）。

use hm_contract::opp_panel::GravePoolKey;
use hm_contract::types::{GraveCardVM, GraveKind, GravePoolBadgeVM, GravePoolsVM, GraveVM};
use leptos::prelude::*;

use super::{
    chev, grave_collapsed, grave_collapsed_untracked, hud_row, non_empty, row_class,
    set_grave_collapsed, swap_block, HudRowData, RowMarks, Side,
};
use crate::i18n::Tr;
use crate::overlay::ctx::use_overlay;

/// 区头里的一枚机制池徽章：文案 + 牌名说明。
type PoolBadge = (String, Option<String>);

/// 墓地区块里的一行：卡牌行，或「被弃 / 被磨」分隔。
#[derive(Clone, Debug, PartialEq)]
enum GraveLine {
    Row(HudRowData),
    Sub(String),
}

fn pool_of(pools: &GravePoolsVM, key: GravePoolKey) -> &GravePoolBadgeVM {
    match key {
        GravePoolKey::Resurrect => &pools.resurrect,
        GravePoolKey::Deathrattle => &pools.deathrattle,
        GravePoolKey::Murloc => &pools.murloc,
    }
}

const fn pool_label_key(key: GravePoolKey) -> &'static str {
    match key {
        GravePoolKey::Resurrect => "grave.pool.resurrect",
        GravePoolKey::Deathrattle => "grave.pool.deathrattle",
        GravePoolKey::Murloc => "grave.pool.murloc",
    }
}

/// 区头徽章（TS：`grave.pool.<key>`{n} = 池数量，牌名以 ` · ` 连成说明）：宿主 `badges` 给的池、按它的顺序。
fn pool_badges(tr: Tr, pools: Option<&GravePoolsVM>) -> Vec<PoolBadge> {
    let Some(pools) = pools else {
        return Vec::new();
    };
    pools
        .badges
        .iter()
        .flatten()
        .map(|key| {
            let pool = pool_of(pools, *key);
            let n = pool.count.to_string();
            (
                tr.fmt(pool_label_key(*key), &[("n", n.as_str())]),
                non_empty(pool.names.join(" · ")),
            )
        })
        .collect()
}

/// 阵亡行的池标记（TS：亡语 `i-skull`、鱼人 `i-tribe`，说明不含数量）；可复活池 = 全部阵亡随从，不逐行标。
fn row_marks(tr: Tr, c: &GraveCardVM) -> RowMarks {
    let marks: Vec<(&'static str, String)> = c
        .pool_marks
        .iter()
        .flatten()
        .filter_map(|key| match key {
            GravePoolKey::Deathrattle => Some(("i-skull", tr.get("grave.mark.deathrattle"))),
            GravePoolKey::Murloc => Some(("i-tribe", tr.get("grave.mark.murloc"))),
            GravePoolKey::Resurrect => None,
        })
        .collect();
    if marks.is_empty() {
        RowMarks::None
    } else {
        RowMarks::Built(marks)
    }
}

fn grave_row(c: &GraveCardVM, marks: RowMarks) -> HudRowData {
    HudRowData {
        cost: c.cost,
        name: c.name.clone(),
        // TS `timesCountLabel`（阵亡）与被弃 / 被磨行同一个「×N」
        right: format!("×{}", c.count),
        card_id: c.card_id.clone(),
        class: row_class(false, &[]),
        marks,
        ..HudRowData::default()
    }
}

/// 展开态的全部行：阵亡（带池标记）→「被弃」分隔 + 行 →「被磨」分隔 + 行；某类没有就连分隔一起不出。
fn grave_lines(tr: Tr, cards: &[GraveCardVM]) -> Vec<GraveLine> {
    let mut out: Vec<GraveLine> = cards
        .iter()
        .filter(|c| c.kind == GraveKind::Died)
        .map(|c| GraveLine::Row(grave_row(c, row_marks(tr, c))))
        .collect();
    for (kind, label) in [
        (GraveKind::Discarded, "grave.discarded"),
        (GraveKind::Milled, "grave.milled"),
    ] {
        let mut rows = cards
            .iter()
            .filter(|c| c.kind == kind)
            .map(|c| GraveLine::Row(grave_row(c, RowMarks::None)))
            .peekable();
        if rows.peek().is_some() {
            out.push(GraveLine::Sub(tr.get(label)));
            out.extend(rows);
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
struct GraveModel {
    head: String,
    collapsed: bool,
    badges: Vec<PoolBadge>,
    lines: Vec<GraveLine>,
}

/// 本侧墓地的模型（门已判过）：本侧没有牌时 `None`。
fn grave_model(tr: Tr, vm: &GraveVM, side: Side, collapsed: bool) -> Option<GraveModel> {
    let cards = side.of(&vm.mine, &vm.opp);
    if cards.is_empty() {
        return None;
    }
    let total = side
        .of(&vm.mine_total, &vm.opp_total)
        .unwrap_or(0)
        .to_string();
    let pools = side.of(&vm.pools, &vm.opp_pools).as_ref();
    Some(GraveModel {
        head: tr.fmt("overlay.graveyard", &[("n", total.as_str())]),
        collapsed,
        badges: pool_badges(tr, pools),
        lines: if collapsed {
            Vec::new()
        } else {
            grave_lines(tr, cards)
        },
    })
}

fn shape(m: &GraveModel) -> String {
    let mut key = String::from(if m.collapsed { "c" } else { "o" });
    key.push_str(&format!("|b{}", m.badges.len()));
    for line in &m.lines {
        key.push('|');
        match line {
            GraveLine::Row(r) => key.push_str(&r.card_id),
            GraveLine::Sub(_) => key.push('~'),
        }
    }
    key
}

/// 区头点击 / 回车：翻转本侧折叠态（TS `head.addEventListener('click', …)` 先 `stopPropagation`）。
fn toggle(side: Side) {
    set_grave_collapsed(side, !grave_collapsed_untracked(side));
}

fn grave_view(m: GraveModel, side: Side) -> AnyView {
    let GraveModel {
        head,
        collapsed,
        badges,
        lines,
    } = m;
    let expanded = if collapsed { "false" } else { "true" };
    let focus_key = match side {
        Side::Mine => "fold:grave:mine",
        Side::Opp => "fold:grave:opp",
    };
    // 机制池徽章：仅数量 > 0 的池（宿主已筛），一枚都没有时整行不出
    let badges = (!badges.is_empty()).then(|| {
        let items = badges
            .into_iter()
            .map(|(text, tip)| {
                view! { <span class="grave-pool-badge" data-tip=tip.clone() title=tip>{text}</span> }
                    .into_any()
            })
            .collect_view();
        view! { <div class="grave-pool-badges">{items}</div> }
    });
    let lines = lines
        .into_iter()
        .map(|line| match line {
            GraveLine::Row(r) => hud_row(r).into_any(),
            GraveLine::Sub(text) => view! { <div class="sep grave-sub">{text}</div> }.into_any(),
        })
        .collect_view();
    view! {
        <div class="grave-block">
            <div
                class="sep grave-head"
                style:cursor="pointer"
                tabindex="0"
                role="button"
                aria-expanded=expanded
                data-focus-key=focus_key
                on:click=move |ev| {
                    ev.stop_propagation();
                    toggle(side);
                }
                on:keydown=move |ev| {
                    let key = ev.key();
                    if key == "Enter" || key == " " {
                        ev.prevent_default();
                        toggle(side);
                    }
                }
            >
                {chev(collapsed)}
                {head}
            </div>
            {badges}
            {lines}
        </div>
    }
    .into_any()
}

/// 换局才复位：上次见到的本局键与本帧不同；首跑（`prev` 为 `None`）只记下本局键。
fn grave_reset_due(prev: Option<&str>, now: &str) -> bool {
    prev.is_some_and(|p| p != now)
}

/// 新一局两侧墓地回到展开（TS `overlay.ts` `applyDefaultBlockSets` 777–797：全局每帧比 `matchKey`，与面板渲染与否无关）。
/// 由常驻的卡组面板根组件调用一次（每个窗口恰好一份，独立窗里同样常驻）。
pub(crate) fn install_grave_reset() {
    let ctx = use_overlay();
    Effect::new(move |prev: Option<String>| {
        let key = ctx.frame.match_key.get();
        if grave_reset_due(prev.as_deref(), &key) {
            set_grave_collapsed(Side::Mine, false);
            set_grave_collapsed(Side::Opp, false);
        }
        key
    });
}

/// 本侧墓地区块（`.grave-block`；卡组 / 对手面板末尾的常驻宿主 `.sec-host` 里放它）。门：`OppPanelVM.sections.grave`
/// （普通模式恒出、专家模式看 showGrave；两侧同一口径）且本侧有牌；门关着不留节点。`solo` 不参与分支。
#[component]
pub(crate) fn GraveSection(side: Side, solo: bool) -> impl IntoView {
    let _ = solo;
    let ctx = use_overlay();
    let tr = ctx.tr;
    // 新一局回到展开：不在这里（区块可能跨局未挂），见 [`install_grave_reset`]
    let model = Memo::new(move |_| -> Option<GraveModel> {
        let on = ctx
            .frame
            .opp_panel
            .with(|p| p.as_ref().is_some_and(|p| p.sections.grave));
        if !on {
            return None;
        }
        let collapsed = grave_collapsed(side);
        ctx.frame
            .grave
            .with(|g| g.as_ref().and_then(|g| grave_model(tr, g, side, collapsed)))
    });
    swap_block(model, shape, move |m| grave_view(m, side), side.refit())
}

#[cfg(test)]
mod tests {
    use super::super::test_util::zh;
    use super::*;
    use hm_contract::types::GravePoolCardVM;

    fn grave_card(id: &str, name: &str, count: i64, kind: GraveKind) -> GraveCardVM {
        GraveCardVM {
            card_id: id.to_owned(),
            name: name.to_owned(),
            cost: 3,
            count,
            kind,
            pool_marks: None,
        }
    }

    fn pool(count: i64, names: &[&str]) -> GravePoolBadgeVM {
        GravePoolBadgeVM {
            count,
            names: names.iter().map(|n| (*n).to_owned()).collect(),
            cards: Some(Vec::<GravePoolCardVM>::new()),
        }
    }

    /// overlayGraveDom 的夹具经宿主 `decorate_grave` 装饰后的形状：A 亡语死两次、B 鱼人死一次、C 被弃一张。
    fn fixture() -> GraveVM {
        let mut a = grave_card("A", "火炮手", 2, GraveKind::Died);
        a.pool_marks = Some(vec![GravePoolKey::Deathrattle]);
        let mut b = grave_card("B", "晦鳞巢母", 1, GraveKind::Died);
        b.pool_marks = Some(vec![GravePoolKey::Murloc]);
        let c = grave_card("C", "奥术飞弹", 1, GraveKind::Discarded);
        let d = grave_card("D", "铸龙师", 1, GraveKind::Died);
        let e = grave_card("E", "depths 鱼人", 2, GraveKind::Died);
        GraveVM {
            mine: vec![a, b, c],
            opp: vec![d, e],
            pools: Some(GravePoolsVM {
                resurrect: pool(3, &["火炮手", "晦鳞巢母"]),
                deathrattle: pool(2, &["火炮手"]),
                murloc: pool(1, &["晦鳞巢母"]),
                badges: Some(vec![
                    GravePoolKey::Resurrect,
                    GravePoolKey::Deathrattle,
                    GravePoolKey::Murloc,
                ]),
            }),
            opp_pools: None,
            mine_total: Some(4),
            opp_total: Some(3),
        }
    }

    fn row_ids(m: &GraveModel) -> Vec<&str> {
        m.lines
            .iter()
            .filter_map(|l| match l {
                GraveLine::Row(r) => Some(r.card_id.as_str()),
                GraveLine::Sub(_) => None,
            })
            .collect()
    }

    /// overlayGraveDom「墓地展开态：阵亡随从只列一次，池归属改走徽章 + 行内标记」逐条平移（① ～ ⑨）。
    #[test]
    fn died_listed_once_pool_marks_and_badges() {
        let tr = zh();
        let vm = fixture();
        let m = grave_model(tr, &vm, Side::Mine, false).expect("我方有墓地");
        // ① 恰好三行，顺序即 VM 顺序
        assert_eq!(row_ids(&m), ["A", "B", "C"]);
        // ② 行内标记：A 亡语、B 鱼人、被弃的 C 不挂；标记说明不含数量；右端 ×N
        let rows: Vec<&HudRowData> = m
            .lines
            .iter()
            .filter_map(|l| match l {
                GraveLine::Row(r) => Some(r),
                GraveLine::Sub(_) => None,
            })
            .collect();
        assert_eq!(rows[0].right, "×2");
        assert_eq!(
            rows[0].marks,
            RowMarks::Built(vec![("i-skull", tr.get("grave.mark.deathrattle"))])
        );
        assert_eq!(
            rows[1].marks,
            RowMarks::Built(vec![("i-tribe", tr.get("grave.mark.murloc"))])
        );
        assert_eq!(rows[2].marks, RowMarks::None);
        // ③ 区头合计读宿主（died + discarded + milled 的 count 之和 = 4）
        assert_eq!(m.head, tr.fmt("overlay.graveyard", &[("n", "4")]));
        // ④ 三枚徽章，文案 = grave.pool.* + 池数量，说明是牌名
        let fill = |key: &str, n: &str| tr.fmt(key, &[("n", n)]);
        assert_eq!(
            m.badges,
            vec![
                (
                    fill("grave.pool.resurrect", "3"),
                    Some("火炮手 · 晦鳞巢母".to_owned())
                ),
                (
                    fill("grave.pool.deathrattle", "2"),
                    Some("火炮手".to_owned())
                ),
                (fill("grave.pool.murloc", "1"), Some("晦鳞巢母".to_owned())),
            ]
        );
        // ⑤ 只剩「被弃」一条分隔（被磨一条都没有，不出分隔）
        let subs: Vec<&str> = m
            .lines
            .iter()
            .filter_map(|l| match l {
                GraveLine::Sub(s) => Some(s.as_str()),
                GraveLine::Row(_) => None,
            })
            .collect();
        assert_eq!(subs, [tr.get("grave.discarded")]);

        // ⑥ 折叠态：一行都不铺，徽章仍在
        let folded = grave_model(tr, &vm, Side::Mine, true).expect("我方有墓地");
        assert!(folded.lines.is_empty());
        assert_eq!(folded.badges.len(), 3);
        assert_ne!(shape(&folded), shape(&m), "折叠翻转是结构变化");

        // ⑦ 对手侧无 oppPools：既无徽章，也不挂我方池的标记
        let opp = grave_model(tr, &vm, Side::Opp, false).expect("对手有墓地");
        assert_eq!(row_ids(&opp), ["D", "E"]);
        assert!(opp.badges.is_empty());
        assert!(opp
            .lines
            .iter()
            .all(|l| matches!(l, GraveLine::Row(r) if r.marks == RowMarks::None)));
        assert_eq!(opp.head, tr.fmt("overlay.graveyard", &[("n", "3")]));

        // ⑧ 给了 oppPools 后对手侧走同一套徽章 + 行内标记（宿主装饰后的形状）
        let mut with_pools = fixture();
        with_pools.opp[0].pool_marks = Some(vec![GravePoolKey::Deathrattle]);
        with_pools.opp[1].pool_marks = Some(vec![GravePoolKey::Murloc]);
        with_pools.opp_pools = Some(GravePoolsVM {
            resurrect: pool(3, &["铸龙师", "depths 鱼人"]),
            deathrattle: pool(1, &["铸龙师"]),
            murloc: pool(2, &["depths 鱼人"]),
            badges: Some(vec![
                GravePoolKey::Resurrect,
                GravePoolKey::Deathrattle,
                GravePoolKey::Murloc,
            ]),
        });
        let opp = grave_model(tr, &with_pools, Side::Opp, false).expect("对手有墓地");
        let texts: Vec<&str> = opp.badges.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(
            texts,
            [
                fill("grave.pool.resurrect", "3"),
                fill("grave.pool.deathrattle", "1"),
                fill("grave.pool.murloc", "2"),
            ]
        );
        assert!(
            opp.lines.iter().all(|l| matches!(l, GraveLine::Row(_))),
            "对手没有被弃 / 被磨"
        );
        // ⑨ 我方仍读 pools，不被 oppPools 串了
        let mine = grave_model(tr, &with_pools, Side::Mine, false).expect("我方有墓地");
        assert_eq!(mine.badges[1].0, fill("grave.pool.deathrattle", "2"));
    }

    #[test]
    fn empty_side_renders_nothing_and_milled_gets_its_own_sub() {
        let tr = zh();
        let vm = GraveVM {
            mine: vec![
                grave_card("M1", "被磨的牌", 1, GraveKind::Milled),
                grave_card("X1", "被弃的牌", 2, GraveKind::Discarded),
            ],
            ..GraveVM::default()
        };
        assert!(grave_model(tr, &vm, Side::Opp, false).is_none());
        let m = grave_model(tr, &vm, Side::Mine, false).expect("我方有墓地");
        // 没有阵亡：先「被弃」后「被磨」，各自带分隔
        assert_eq!(
            m.lines,
            vec![
                GraveLine::Sub(tr.get("grave.discarded")),
                GraveLine::Row(grave_row(&vm.mine[1], RowMarks::None)),
                GraveLine::Sub(tr.get("grave.milled")),
                GraveLine::Row(grave_row(&vm.mine[0], RowMarks::None)),
            ]
        );
        assert!(m.badges.is_empty(), "没有池数据不出徽章");
    }

    /// w4-parity-audit-b #103：换局复位只看「上次见到的键」与本帧比——首跑只记键；同一局不复位；换局复位。
    #[test]
    fn grave_reset_only_on_a_new_match() {
        assert!(!grave_reset_due(None, "m1"), "首跑只记键");
        assert!(!grave_reset_due(Some("m1"), "m1"));
        assert!(grave_reset_due(Some("m1"), "m2"));
        assert!(
            grave_reset_due(Some("m1"), ""),
            "回到局外也是换局（TS 比 matchKey）"
        );
    }

    /// 源码锁（#103）：复位挂在常驻的卡组面板根组件里，`GraveSection` 体内不再自带按 matchKey 复位的 Effect。
    #[test]
    fn grave_reset_is_installed_by_the_resident_deck_panel() {
        let deck = include_str!("../deck/mod.rs");
        let panel = deck.split("fn DeckPanel(").nth(1).unwrap_or_default();
        assert!(panel.contains("install_grave_reset();"));
        let src = include_str!("grave.rs");
        let section = src
            .split("fn GraveSection(")
            .nth(1)
            .and_then(|b| b.split("\n}\n").next())
            .unwrap_or_default();
        assert!(!section.contains("match_key"));
    }
}
