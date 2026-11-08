//! O-03 悬浮层计数徽章与「+N」（WASM 批 4，w4-badges；TS `overlayHud.ts` 1343–1538 的渲染段）。
//!
//! 宿主 `AppState.counterBadges`（[`CounterBadgeVM`]）已定稿每枚徽章的显隐 / 文案 / 小节 / 危险色 / 零值降级，
//! 本模块只按它建 DOM：`COUNTER_SPECS`（TS 822–1342）不平移，`counterSemantics` 由 `danger` 取代。
//!
//! DOM 与 TS 一致：`#deck-counters` / `#opp-counters`（`.panel-counters`）里依次是
//! `span.counter-badge.tone-* [.bad] [.zero]`（`data-counter`、`title` / `data-tip`；
//! 子节点 `.counter-label`、`.counter-val`、危险时再接 `span.shape.bad`），最后是常驻的 `button.counter-more`。
//!
//! 更新粒度：徽章按 id 做键控列表，集合不变只有数值变时原位改 `.counter-val` / 提示（不重建、不打断悬停）。
//! 展开态是组件自己的信号（不进宿主 VM），`overlay.matchKey` 变化时复位（TS `syncCountersExpandedForMatch`）。
//!
//! 说明统一由 `overlay/tip.rs` 的 `#hm-tip` 委托显示；不再同时打开 `#card-pop` 文字浮窗，避免同一说明重复。

use hm_contract::badges::{CounterBadgeTone, CounterBadgeVM};
use hm_contract::ipc::CounterSide;
use hm_contract::types::{SpecialCounterId, UiText};
use leptos::prelude::*;

use super::ctx::{memo_step, use_overlay};
use crate::i18n::Tr;
use crate::ui_text;

/// 小节 → 悬浮层 DOM 的 `tone-*` 类名。「对局」在悬浮层里叫 `game`（契约注释），其余与小节同名。
pub(crate) const fn tone_class(tone: CounterBadgeTone) -> &'static str {
    match tone {
        CounterBadgeTone::Turn => "turn",
        CounterBadgeTone::Match => "game",
        CounterBadgeTone::Resource => "resource",
        CounterBadgeTone::Tribe => "tribe",
        CounterBadgeTone::Card => "card",
    }
}

/// 徽章根 class：`counter-badge tone-*`，再按 TS `applyCounterTone` 的 toggle 顺序接 `bad` / `zero`。
fn badge_class(tone: CounterBadgeTone, danger: bool, zero: bool) -> String {
    let mut out = format!("counter-badge tone-{}", tone_class(tone));
    if danger {
        out.push_str(" bad");
    }
    if zero {
        out.push_str(" zero");
    }
    out
}

/// 本帧「+N」按钮的决策（TS `counterShownCount` + `syncCounterMore`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MorePlan {
    total: usize,
    shown: usize,
    hidden: usize,
    /// 已展开且宿主默认档有收起的枚（`visible == false`，即超过 6 枚）：按钮留着、文案换「收起」（IR2-F-13）。
    /// 「每侧前 6 枚」只在宿主 `counters/badges.rs` 定一份，这里不重复常量（r15-ovl-host-gaps #27）
    collapsible: bool,
}

impl MorePlan {
    fn button_hidden(self) -> bool {
        self.hidden == 0 && !self.collapsible
    }
}

/// 收起态应露出的徽章数（v2.2 零值静默折叠）：若可见枚里至少有一枚非零（`zero != Some(true)`），
/// 则把 `zero == Some(true)` 的枚（如「元素 0」「海盗 0」）折进 `+N`，面板底栏只留有意义的计数；
/// 若全部可见枚都是零，则保留原 `visible` 集合，避免底栏空掉。
fn collapsed_visible_count(items: &[CounterBadgeVM]) -> usize {
    let has_nonzero = items.iter().any(|b| b.visible && b.zero != Some(true));
    if has_nonzero {
        items
            .iter()
            .filter(|b| b.visible && b.zero != Some(true))
            .count()
            .min(items.len())
    } else {
        items.iter().filter(|b| b.visible).count().min(items.len())
    }
}

fn shown_badge_ids(
    items: &[CounterBadgeVM],
    expanded: bool,
    locked: bool,
) -> Vec<SpecialCounterId> {
    if expanded || locked {
        return items.iter().map(|b| b.id).collect();
    }
    let has_nonzero = items.iter().any(|b| b.visible && b.zero != Some(true));
    if has_nonzero {
        items
            .iter()
            .filter(|b| b.visible && b.zero != Some(true))
            .map(|b| b.id)
            .collect()
    } else {
        let n = items.iter().filter(|b| b.visible).count().min(items.len());
        items.iter().take(n).map(|b| b.id).collect()
    }
}

fn more_plan(items: &[CounterBadgeVM], expanded: bool, locked: bool) -> MorePlan {
    let total = items.len();
    let collapsed_shown = collapsed_visible_count(items);
    let shown = if expanded || locked {
        total
    } else {
        collapsed_shown
    };
    let hidden = total - shown;
    let collapsible = hidden == 0 && expanded && !locked && collapsed_shown < total;
    MorePlan {
        total,
        shown,
        hidden,
        collapsible,
    }
}

/// 按钮文案；按钮隐藏时为 `None`（不写字，也不写提示 / aria）。
fn more_label(plan: MorePlan, collapse_text: &str) -> Option<String> {
    if plan.button_hidden() {
        None
    } else if plan.collapsible {
        Some(collapse_text.to_owned())
    } else {
        Some(format!("+{}", plan.hidden))
    }
}

/// 本侧徽章表的一步（`Memo::new_owning` 的函数体，r15-ovl-perf-rows）：在借用上与上一份逐枚比较，相等就原样留下
/// （不克隆、不通知），不等才克隆本侧那几枚。改前 `counterBadges` 每变一次（哪一侧变都算）两侧都整份克隆再比较。
fn side_step(
    prev: Option<Vec<CounterBadgeVM>>,
    all: &[CounterBadgeVM],
    side: CounterSide,
) -> (Vec<CounterBadgeVM>, bool) {
    let mine = || all.iter().filter(move |b| b.side == side);
    match prev {
        Some(prev) if prev.iter().eq(mine()) => (prev, false),
        _ => (mine().cloned().collect(), true),
    }
}

/// 一侧的徽章容器（含常驻的 `.counter-more`）。`side` 决定读哪一侧、以及 `deck-` / `opp-` 前缀。
#[component]
pub(crate) fn CounterBadges(side: CounterSide) -> impl IntoView {
    let ctx = use_overlay();
    let (host_id, more_id) = match side {
        CounterSide::Mine => ("deck-counters", "deck-counter-more"),
        CounterSide::Opp => ("opp-counters", "opp-counter-more"),
    };
    let items: Memo<Vec<CounterBadgeVM>> =
        Memo::new_owning(move |prev| ctx.frame.badges.with(|all| side_step(prev, all, side)));
    let expanded = RwSignal::new(false);
    // 换局把「展开」复位
    Effect::new(move |prev: Option<String>| {
        let key = ctx.frame.match_key.get();
        if prev.as_ref().is_some_and(|p| *p != key) {
            expanded.set(false);
        }
        key
    });
    let locked = ctx.frame.locked;
    let plan = Memo::new(move |_| items.with(|v| more_plan(v, expanded.get(), locked.get())));
    let shown_ids: Memo<Vec<SpecialCounterId>> =
        Memo::new(move |_| items.with(|v| shown_badge_ids(v, expanded.get(), locked.get())));
    let collapse_text = move || ctx.tr.get("overlay.countersCollapse");
    let label = move || more_label(plan.get(), &collapse_text());

    view! {
        <div
            class="panel-counters"
            id=host_id
            data-shown=move || plan.get().shown.to_string()
            data-count=move || plan.get().total.to_string()
            data-lang=move || ctx.frame.lang.get()
        >
            <For
                each=move || shown_ids.get()
                key=|id| *id
                children=move |id| view! { <Badge id=id items=items /> }.into_any()
            />
            <button
                type="button"
                class=move || {
                    let p = plan.get();
                    format!(
                        "counter-more{}{}",
                        if p.button_hidden() { " hidden" } else { "" },
                        if p.collapsible { " expanded" } else { "" },
                    )
                }
                id=more_id
                data-tip=label
                title=label
                aria-expanded=move || label().map(|_| plan.get().collapsible.to_string())
                on:click=move |ev: leptos::ev::MouseEvent| {
                    ev.stop_propagation();
                    expanded.update(|e| *e = !*e);
                }
            >
                {move || label().unwrap_or_default()}
            </button>
        </div>
    }
}

fn label_of(b: &CounterBadgeVM) -> Option<&UiText> {
    Some(&b.label)
}

fn text_of(b: &CounterBadgeVM) -> Option<&UiText> {
    Some(&b.text)
}

fn tip_of(b: &CounterBadgeVM) -> Option<&UiText> {
    Some(&b.tip)
}

/// 徽章的一段文案（r15-ovl-perf-rows）：本枚徽章或语言变了时渲染（缺省空串）。改前三段各写一份闭包、每段 `lang.get()`
/// 克隆一次语言串；改后 `lang.with` 不克隆，`pick` 用函数指针、三段共用一份单态化（体积不增）。不再按本段 `UiText`
/// 二级收窄：那要多一种 `Memo<Option<UiText>>` 值类型的单态化，省下的只是数值变时标签的一次渲染。
fn badge_text(
    tr: Tr,
    lang: Memo<String>,
    item: Memo<Option<CounterBadgeVM>>,
    pick: fn(&CounterBadgeVM) -> Option<&UiText>,
) -> Memo<String> {
    Memo::new(move |_| {
        lang.with(|lang| {
            item.with(|i| {
                i.as_ref()
                    .and_then(pick)
                    .map(|t| ui_text::render(tr, t, lang))
                    .unwrap_or_default()
            })
        })
    })
}

/// 单枚徽章：按 id 在本侧表里取自己的那一项（在借用上比较，别的徽章变了不克隆、不通知），字段各自派生 Memo，只有变化的
/// 节点才写 DOM。
#[component]
fn Badge(id: SpecialCounterId, items: Memo<Vec<CounterBadgeVM>>) -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let lang = ctx.frame.lang;
    let item = Memo::new_owning(move |prev: Option<Option<CounterBadgeVM>>| {
        items.with(|v| memo_step(prev, v.iter().find(|b| b.id == id)))
    });
    let label = badge_text(tr, lang, item, label_of);
    let value = badge_text(tr, lang, item, text_of);
    let tip = badge_text(tr, lang, item, tip_of);
    let class = Memo::new(move |_| {
        item.with(|i| {
            i.as_ref().map_or_else(String::new, |b| {
                badge_class(b.tone, b.danger == Some(true), b.zero == Some(true))
            })
        })
    });
    let danger =
        Memo::new(move |_| item.with(|i| i.as_ref().is_some_and(|b| b.danger == Some(true))));
    let tip_attr = move || Some(tip.get()).filter(|t| !t.is_empty());

    view! {
        <span
            class=move || class.get()
            data-counter=id.as_str()
            data-tip=tip_attr
            title=tip_attr
        >
            <span class="counter-label">{move || label.get()}</span>
            <span class="counter-val">{move || value.get()}</span>
            {move || danger.get().then(|| view! { <span class="shape bad" aria-hidden="true"></span> })}
        </span>
    }
}

#[cfg(test)]
mod tests {
    use hm_contract::types::UiText;

    use super::*;

    fn badge(id: SpecialCounterId, visible: bool) -> CounterBadgeVM {
        CounterBadgeVM {
            id,
            side: CounterSide::Mine,
            tone: CounterBadgeTone::Resource,
            label: UiText::key(format!("counter.{}", id.as_str())),
            text: UiText::default(),
            tip: UiText::default(),
            visible,
            danger: None,
            zero: None,
        }
    }

    /// 宿主默认档每侧露出的枚数（宿主 `counters/badges.rs` 的「前 6 枚」；产品代码不再有这个常量，只读 `visible`）。
    const COUNTER_MAX_SHOWN: usize = 6;

    /// 九枚：前 6 枚 visible，其余 3 枚计入「+N」（宿主 `at_most_six_visible_unless_click_through_locked` 的同形输入）。
    fn nine() -> Vec<CounterBadgeVM> {
        use SpecialCounterId as C;
        [
            C::Fatigue,
            C::Died,
            C::Drawn,
            C::Played,
            C::Atk,
            C::Corpses,
            C::CorpsesSpent,
            C::Excavate,
            C::Dragons,
        ]
        .into_iter()
        .enumerate()
        .map(|(i, id)| badge(id, i < COUNTER_MAX_SHOWN))
        .collect()
    }

    /// r15-ovl-perf-rows：本侧表在借用上比较——别的那一侧变了不克隆、不通知；本侧变了才克隆本侧那几枚。
    #[test]
    fn side_step_skips_the_other_sides_changes() {
        let mut all = nine();
        all[7].side = CounterSide::Opp;
        all[8].side = CounterSide::Opp;
        let (mine, changed) = side_step(None, &all, CounterSide::Mine);
        assert!(changed);
        assert_eq!(mine.len(), 7);
        // 对手一侧的数值变了：我方不通知
        all[8].text = UiText::raw("3");
        let (mine, changed) = side_step(Some(mine), &all, CounterSide::Mine);
        assert!(!changed);
        // 我方一枚变了：通知、内容跟上
        all[0].text = UiText::raw("2");
        let (mine, changed) = side_step(Some(mine), &all, CounterSide::Mine);
        assert!(changed);
        assert_eq!(mine[0].text, UiText::raw("2"));
        // 我方少了一枚（同前缀）：通知
        all.remove(6);
        let (mine, changed) = side_step(Some(mine), &all, CounterSide::Mine);
        assert!(changed);
        assert_eq!(mine.len(), 6);
        let (opp, _) = side_step(None, &all, CounterSide::Opp);
        assert_eq!(opp.len(), 2);
    }

    /// r15-ovl-perf-rows：单枚徽章三段文案的取段函数——数值取 `text`、提示取 `tip`（缺省空文案）、名称取 `label`。
    /// `Badge` 里三段各经 `badge_text` 按取段函数收窄、不整枚克隆，是性能写法，不再锁源码文本。
    #[test]
    fn badge_segments_pick_text_tip_and_label() {
        assert_eq!(text_of(&nine()[0]), Some(&UiText::default()));
        assert_eq!(tip_of(&nine()[0]), Some(&UiText::default()));
        let tr = crate::test_support::tr_with(&[]);
        assert_eq!(
            ui_text::render(tr, tip_of(&nine()[0]).unwrap(), "zh-CN"),
            ""
        );
        let mut with_tip = nine().remove(0);
        with_tip.tip = UiText::raw("提示");
        assert_eq!(tip_of(&with_tip), Some(&UiText::raw("提示")));
        assert_eq!(
            label_of(&nine()[0]),
            Some(&UiText::key("counter.fatigue".to_owned()))
        );
    }

    /// 五个小节的悬浮层类名：契约 `Match` 在悬浮层 DOM 里叫 `game`，其余同名。
    #[test]
    fn tone_class_locks_the_five_names() {
        assert_eq!(tone_class(CounterBadgeTone::Turn), "turn");
        assert_eq!(tone_class(CounterBadgeTone::Match), "game");
        assert_eq!(tone_class(CounterBadgeTone::Resource), "resource");
        assert_eq!(tone_class(CounterBadgeTone::Tribe), "tribe");
        assert_eq!(tone_class(CounterBadgeTone::Card), "card");
    }

    #[test]
    fn badge_class_orders_bad_before_zero() {
        assert_eq!(
            badge_class(CounterBadgeTone::Match, false, false),
            "counter-badge tone-game"
        );
        assert_eq!(
            badge_class(CounterBadgeTone::Resource, true, false),
            "counter-badge tone-resource bad"
        );
        assert_eq!(
            badge_class(CounterBadgeTone::Turn, false, true),
            "counter-badge tone-turn zero"
        );
        assert_eq!(
            badge_class(CounterBadgeTone::Card, true, true),
            "counter-badge tone-card bad zero"
        );
    }

    /// IR2-F-13：默认只露 6 枚，其余是「+3」。
    #[test]
    fn collapsed_shows_six_and_plus_n() {
        let p = more_plan(&nine(), false, false);
        assert_eq!((p.total, p.shown, p.hidden), (9, 6, 3));
        assert!(!p.collapsible && !p.button_hidden());
        assert_eq!(more_label(p, "收起").as_deref(), Some("+3"));
    }

    /// 展开后全显，按钮留着、文案换「收起」；再收起回到 6 枚。
    #[test]
    fn expanded_keeps_button_as_collapse() {
        let p = more_plan(&nine(), true, false);
        assert_eq!((p.shown, p.hidden), (9, 0));
        assert!(p.collapsible && !p.button_hidden());
        assert_eq!(more_label(p, "收起").as_deref(), Some("收起"));
        assert_eq!(more_plan(&nine(), false, false).shown, 6);
    }

    /// 锁定穿透：本就全显、点不到，不出按钮（即便 expanded 为真）。
    #[test]
    fn locked_shows_all_without_button() {
        for expanded in [false, true] {
            let p = more_plan(&nine(), expanded, true);
            assert_eq!((p.shown, p.hidden), (9, 0));
            assert!(p.button_hidden());
            assert_eq!(more_label(p, "收起"), None);
        }
    }

    /// 不超过 6 枚：没有溢出，展开态也不出「收起」。
    #[test]
    fn six_or_fewer_never_shows_button() {
        let six: Vec<_> = nine().into_iter().take(6).collect();
        for expanded in [false, true] {
            let p = more_plan(&six, expanded, false);
            assert_eq!((p.shown, p.hidden), (6, 0));
            assert!(p.button_hidden());
        }
        let p = more_plan(&[], false, false);
        assert_eq!((p.total, p.shown), (0, 0));
        assert!(p.button_hidden());
    }

    /// r15-ovl-host-gaps #27：「收起」读宿主 `visible`，不按总数与本地常量比——宿主全标 visible（锁定口径）时即使
    /// 超过 6 枚也不出「收起」；宿主标了不可见的那一侧，展开后就有「收起」。
    #[test]
    fn collapse_reads_host_visible_not_a_local_count() {
        let all_visible: Vec<_> = nine()
            .into_iter()
            .map(|b| CounterBadgeVM { visible: true, ..b })
            .collect();
        let p = more_plan(&all_visible, true, false);
        assert_eq!((p.total, p.hidden), (9, 0));
        assert!(!p.collapsible && p.button_hidden());
        let few = [
            badge(SpecialCounterId::Fatigue, true),
            badge(SpecialCounterId::Died, false),
        ];
        assert_eq!(more_plan(&few, false, false).hidden, 1);
        let p = more_plan(&few, true, false);
        assert!(p.collapsible && !p.button_hidden());
        assert_eq!(more_label(p, "收起").as_deref(), Some("收起"));
    }

    /// v2.2 零值静默折叠：收起态下只要有一枚可见非零徽章，`zero == Some(true)` 的枚自动折入 `+N`；
    /// 展开态或锁定态全显。
    #[test]
    fn collapsed_folds_zero_badges_when_nonzero_present() {
        let mut four: Vec<_> = nine().into_iter().take(4).collect();
        four[2].zero = Some(true);
        four[3].zero = Some(true);
        let p = more_plan(&four, false, false);
        assert_eq!((p.total, p.shown, p.hidden), (4, 2, 2));
        assert_eq!(more_label(p, "收起").as_deref(), Some("+2"));
        assert_eq!(
            shown_badge_ids(&four, false, false),
            vec![SpecialCounterId::Fatigue, SpecialCounterId::Died]
        );
        let p_exp = more_plan(&four, true, false);
        assert_eq!((p_exp.shown, p_exp.hidden), (4, 0));
        assert!(p_exp.collapsible);
        assert_eq!(shown_badge_ids(&four, true, false).len(), 4);
    }
}
