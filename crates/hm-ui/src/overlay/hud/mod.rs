//! 悬浮层 HUD 区块（WASM 批 4 O-02，包 w4-opp-b）：卡组 / 对手两面板共用的奥秘助手、墓地与池徽章、场上持续物、
//! 入场序、发现、英雄血量胶囊，外加贴屏奥秘候选浮窗 `#secret-cands`。TS 来源：`overlayHud.ts` 166–635、
//! `overlayConstructed/secretRows.ts`（147）、`overlayBoard.ts`（146）。
//!
//! 只读宿主 VM：候选排序（`SecretVM.candidates` 已是「仍可能在前、已排除沉底」）、奥秘标题 / 「可能 x/y」/ 演示数据 /
//! 浮窗门（`OppPanelVM.secrets`）、各区块显隐（`OppPanelVM.sections`、`OverlayPanelsVM.secretCands`）、墓地合计与池徽章 /
//! 阵亡行池标记（`GraveVM.mineTotal` / `GravePoolsVM.badges` / `GraveCardVM.poolMarks`）、入场序关键词与身材
//! （`BoardMinionVM.marks` / `.atkHp`）、武器耐久文案与任务达成（`EffectVM.atkDurability` / `.done`）都由宿主
//! （`hm_core::opp_panel`）算好；这里只取词、拼行内文案、排 DOM。血量胶囊没有宿主 VM（台账 §6：读 `GameVM` 与投影里
//! `counters` 的两项，法力缺省时回退），胶囊的拆分与阈值照 TS `patchHeroHp`。
//!
//! # 更新粒度（§5.5）
//! 每个区块一份 `Memo<Option<模型>>`：模型是区块里要画的全部文案与行数据（取词在 Memo 里做，随字典换新），内容没变
//! 不通知。区块视图本身是静态的（行里不挂响应式闭包），模型变了按 [`swap_block`] 两级重建：
//! - 结构（行身份序列、折叠态）没变：原位重建，tachys 对静态文本 / 属性按值比较，只写变了的那几处（一张候选被排除 =
//!   1 条 class 记录；一个随从掉血 = 1 条文本记录）；
//! - 结构变了：换到另一支，新块在文档外建好再换下旧块（tachys 0.2.18 `src/view/either.rs:38–49`），整块 2 条 childList，
//!   与 TS 整块 `replaceChildren` 同量级。
//!
//! 不用「每行一个响应式闭包」：tachys 的响应式闭包在父级重建时是「建新的 + 卸旧的」（`src/reactive_graph/mod.rs:77–83`），
//! 行数一变每行都整段换新节点，变更数反而高于 TS。
//!
//! # 行
//! HUD 的行不走 `components::card_row::CardRow`：HUD 要的几样它给不了——行中段的 `.secret-trigs` 槽、行级
//! `setTip`（`data-tip` + `title`，`CardRow` 的原生 title 由它自己的 Effect 按键值表收管，会把行级 title 摘掉）、只给
//! `.cnt` 加 `best` 而行上不挂 `.arena-offer-best`（任务达成）、`addMarks` 事后补的 `span.marks`。HUD 行也用不到
//! `CardRow` 的大半通道（稀有度 / 品质 / 关联 / 概率列 / 抽光 / 费用变化在 HUD 里一处都不出现），所以这里只写
//! [`hud_row`] 这一份子集（DOM 与 TS `buildCardRow` 逐节点相同），六个区块与浮窗共用。卡图地址口径仍用
//! `components::card_art_tile_css`（全 crate 一份）。

mod discover;
mod effects;
mod grave;
mod hp;
mod play_order;
mod secret_cands;
mod secrets;

use leptos::either::Either;
use leptos::prelude::*;

use crate::components::card_art_tile_css;
use crate::overlay::ctx::{FoldHead, PanelName};
use crate::overlay::layout::request_refit;
use crate::pages::{active_focus_key, refocus_later};

pub(crate) use discover::DiscoverSection;
pub(crate) use effects::EffectsSection;
pub(crate) use grave::{install_grave_reset, GraveSection};
pub(crate) use hp::HeroHpPills;
pub(crate) use play_order::PlayOrderSection;
pub(crate) use secret_cands::SecretCandsFloat;
pub(crate) use secrets::SecretsSection;

/// 区块属于哪一侧（墓地 / 持续物 / 入场序 / 血量胶囊）：我方在卡组面板、对手在对手面板。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Mine,
    Opp,
}

impl Side {
    const fn ix(self) -> usize {
        match self {
            Side::Mine => 0,
            Side::Opp => 1,
        }
    }

    /// 所在面板的正文 zoom 适配（区块结构变了排一次）。
    const fn refit(self) -> &'static [PanelName] {
        match self {
            Side::Mine => &[PanelName::Deck],
            Side::Opp => &[PanelName::Opp],
        }
    }

    /// 宿主 VM 里「我方 / 对手」两份中取本侧那份。
    fn of<'a, T>(self, mine: &'a T, opp: &'a T) -> &'a T {
        match self {
            Side::Mine => mine,
            Side::Opp => opp,
        }
    }
}

/* ───────────────────────── 墓地折叠态（对外：w4-tools 的「区块」弹层读写） ───────────────────────── */

thread_local! {
    /// 两侧墓地的折叠态（TS `overlayHud.ts` 的 `graveMineCollapsed` / `graveOppCollapsed`）：不在 `OverlayUi.folds`
    /// 里——壳的「新一局全折 / 专家档全展开」不管墓地，墓地只在新一局时回到展开（[`GraveSection`] 按 `matchKey`
    /// 复位）。用 `ArcRwSignal` 放模块级：不挂任何 Owner，墓地区块与工具条弹层谁先建、谁先卸都拿得到同一份。
    static GRAVE_FOLDS: [ArcRwSignal<bool>; 2] = [ArcRwSignal::new(false), ArcRwSignal::new(false)];
}

/// 本侧墓地是否收起（订阅式：在响应式上下文里读会跟踪）。TS `getGraveMineCollapsed` / `getGraveOppCollapsed`。
pub(crate) fn grave_collapsed(side: Side) -> bool {
    GRAVE_FOLDS.with(|g| g[side.ix()].get())
}

/// 写本侧墓地折叠态（TS `setGraveCollapsed`；工具条「区块」弹层与墓地区头共用）。值没变不通知。
pub(crate) fn set_grave_collapsed(side: Side, collapsed: bool) {
    GRAVE_FOLDS.with(|g| {
        let signal = &g[side.ix()];
        if signal.get_untracked() != collapsed {
            signal.set(collapsed);
        }
    });
}

/// 不订阅地读（事件回调里翻转用）。
fn grave_collapsed_untracked(side: Side) -> bool {
    GRAVE_FOLDS.with(|g| g[side.ix()].get_untracked())
}

/* ───────────────────────── HUD 行（TS `buildCardRow` 在 HUD 里用到的子集） ───────────────────────── */

/// marks 槽。HUD 里两种来源的 DOM 不同（TS 两条路径）：
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(super) enum RowMarks {
    #[default]
    None,
    /// `buildCardRow` 的 `opts.marks`：`<div class="marks">`，图标带说明（`setTip(svg, label)`）；墓地阵亡行的池标记
    Built(Vec<(&'static str, String)>),
    /// `addMarks(row, [id])` 事后补的：没有 marks 槽时新建 `<span class="marks">`，图标不带说明（任务达成、已确认奥秘的 `i-ok-f`）
    Added(&'static str),
}

/// 奥秘候选行的触发 chip（TS `secretTrigChips`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum TrigChip {
    /// 仅手动：`.secret-trig.manual` + `i-undo`
    Manual,
    /// 一个触发动作的名字：`.secret-trig`
    Trigger(String),
    /// 条件型：`.secret-trig.cond`，文案为「条件」小签
    Cond(String),
}

/// HUD 一行的数据：TS `mkRow(opts)` 在 HUD 里用到的几项（`cost` / `name` / `right` / `cardId` / `excluded` / `marks`），
/// 加上各区块事后补的（行根追加类、行级说明、任务达成、触发 chip、可键盘触达）。
#[derive(Clone, Debug, PartialEq, Default)]
pub(super) struct HudRowData {
    pub(super) entity_id: Option<i64>,
    pub(super) cost: i64,
    pub(super) name: String,
    /// `.cnt` 文案
    pub(super) right: String,
    /// 非空才写 `data-card-id` 与卡图背景（卡牌大图的锚点）
    pub(super) card_id: String,
    /// 行根 class 全串（[`row_class`]）
    pub(super) class: String,
    /// 行级 `setTip(row, …)`：`data-tip` + `title`
    pub(super) tip: Option<String>,
    /// 任务达成：`data-quest-done="1"`
    pub(super) quest_done: bool,
    /// `.cnt.best`（只加在计数上，行不挂 `.arena-offer-best`）
    pub(super) cnt_best: bool,
    /// `makeKeyboardClickable`：`tabindex="0"` + `role="button"`（奥秘候选行；点击 / 回车由区块容器委托）
    pub(super) button: bool,
    pub(super) marks: RowMarks,
    /// 非空才造 `.secret-trigs`（插在 `.cnt` 之前）
    pub(super) trigs: Vec<TrigChip>,
}

/// 行根 class（TS：`row` + `buildCardRow` 的 `excluded` + 调用方事后 `classList.add` 的类，先后同 TS）。
pub(super) fn row_class(excluded: bool, extra: &[&str]) -> String {
    let mut cls = String::from("row");
    if excluded {
        cls.push_str(" excluded");
    }
    for c in extra {
        cls.push(' ');
        cls.push_str(c);
    }
    cls
}

/// 空串按缺省（TS `setTip(el, '')` 摘掉属性）。
pub(super) fn non_empty(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

/// 区块结构键：折叠态 + 行身份序列（[`swap_block`] 据此选原位重建还是整块换新）。
pub(super) fn rows_shape<'a>(collapsed: bool, ids: impl Iterator<Item = &'a str>) -> String {
    let mut key = String::from(if collapsed { "c" } else { "o" });
    for id in ids {
        key.push('|');
        key.push_str(id);
    }
    key
}

/// `marks` 槽视图（TS `buildMarks` / `addMarks`）。
fn marks_slot(marks: RowMarks) -> Option<AnyView> {
    match marks {
        RowMarks::None => None,
        RowMarks::Added(id) => Some(
            view! {
                <span class="marks">
                    <svg class="ic" aria-hidden="true">
                        <use href=format!("#{id}")></use>
                    </svg>
                </span>
            }
            .into_any(),
        ),
        RowMarks::Built(list) => {
            // ≤2 枚原样，超过 2 枚只画 1 枚、其余合成「+n」（TS `marksShownCount`；墓地池标记至多亡语 + 鱼人两枚）
            let shown = if list.len() <= 2 { list.len() } else { 1 };
            let hidden = list.get(shown..).unwrap_or_default();
            let more = (!hidden.is_empty()).then(|| {
                let tip = hidden
                    .iter()
                    .map(|(_, label)| label.as_str())
                    .filter(|label| !label.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                let tip = non_empty(tip);
                let text = format!("+{}", hidden.len());
                view! { <span class="more" data-tip=tip.clone() title=tip>{text}</span> }
            });
            let icons = list
                .into_iter()
                .take(shown)
                .map(|(id, label)| {
                    let label = non_empty(label);
                    view! {
                        <svg class="ic" aria-hidden="true" data-tip=label.clone() title=label>
                            <use href=format!("#{id}")></use>
                        </svg>
                    }
                    .into_any()
                })
                .collect_view();
            Some(view! { <div class="marks">{icons}{more}</div> }.into_any())
        }
    }
}

/// `.secret-trigs` 槽（TS `secretTrigChips`：一枚都没有时整槽不造）。
fn trigs_slot(trigs: Vec<TrigChip>) -> Option<impl IntoView> {
    (!trigs.is_empty()).then(|| {
        let chips = trigs
            .into_iter()
            .map(|chip| match chip {
                TrigChip::Manual => view! {
                    <span class="secret-trig manual">
                        <svg class="ic" aria-hidden="true">
                            <use href="#i-undo"></use>
                        </svg>
                    </span>
                }
                .into_any(),
                TrigChip::Trigger(name) => {
                    view! { <span class="secret-trig">{name}</span> }.into_any()
                }
                TrigChip::Cond(label) => {
                    view! { <span class="secret-trig cond">{label}</span> }.into_any()
                }
            })
            .collect_view();
        view! { <span class="secret-trigs">{chips}</span> }
    })
}

/// 一行（TS `buildCardRow` + HUD 各区块事后补的属性）：`[.shade][.gem][.name > span][.marks][.secret-trigs][.cnt]`。
/// 行数据按值给、行内不挂响应式闭包：区块原位重建时 tachys 按值比较，只改变了的那几处。
pub(super) fn hud_row(d: HudRowData) -> impl IntoView {
    let HudRowData {
        entity_id,
        cost,
        name,
        right,
        card_id,
        class,
        tip,
        quest_done,
        cnt_best,
        button,
        marks,
        trigs,
    } = d;
    let gem = row_gem(&name, &card_id, cost);
    let card_id = non_empty(card_id);
    let background = card_id.as_deref().map(card_art_tile_css);
    // setTip(name, opts.name)：卡名 tip 只在被省略号截断时才出（data-tip-overflow）
    let name_tip = non_empty(name.clone());
    let cnt = if cnt_best { "cnt best" } else { "cnt" };
    let marks = marks_slot(marks);
    let trigs = trigs_slot(trigs);
    view! {
        <div
            class=class
            data-card-id=card_id
            data-entity-id=entity_id.map(|n| n.to_string())
            style:background-image=background
            data-tip=tip.clone()
            title=tip
            data-quest-done=quest_done.then_some("1")
            tabindex=button.then_some("0")
            role=button.then_some("button")
        >
            <div class="shade"></div>
            {gem}
            <div class="name" data-tip=name_tip.clone() title=name_tip data-tip-overflow="">
                <span>{name}</span>
            </div>
            {marks}
            {trigs}
            <div class=cnt>{right}</div>
        </div>
    }
}

/// 行首费用宝石。宿主查不到卡名时名称退回 cardId：费用也不可信，宝石留位不画。
fn row_gem(name: &str, card_id: &str, cost: i64) -> impl IntoView {
    let (class, cost) = gem_parts(name, card_id, cost);
    view! { <div class=class>{cost}</div> }
}

/// [`row_gem`] 的类名与文字。
fn gem_parts(name: &str, card_id: &str, cost: i64) -> (&'static str, Option<String>) {
    if !card_id.is_empty() && name == card_id {
        ("gem blank", None)
    } else {
        ("gem", Some(cost.to_string()))
    }
}

/// 折叠标题前的 `<svg class="ic chev">`（TS `chevronize`）。只给墓地区头用：墓地折叠态不在 `OverlayUi` 折叠表里，
/// 区头是本包自己画的；走 `FoldHead` 的三个区块（奥秘 / 持续物 / 入场序）箭头由 `FoldHead` 画。
pub(super) fn chev(collapsed: bool) -> impl IntoView {
    let href = if collapsed {
        "#i-chevron-right"
    } else {
        "#i-chevron-down"
    };
    view! {
        <svg class="ic chev" aria-hidden="true">
            <use href=href></use>
        </svg>
    }
}

/// 可折叠区块里最简单的一类（持续物 / 入场序）：`<div class=block>` > 折叠头（标题文字）+ 行。折叠头的 chevron、
/// `aria-expanded`、点击 / 回车翻转都在 w4-shell 的 `FoldHead` 里（它按 `OverlayUi` 折叠表自己画箭头），这里不再画。
pub(super) fn fold_block(
    block: &'static str,
    head: &'static str,
    key: &'static str,
    title: String,
    rows: Vec<HudRowData>,
) -> AnyView {
    let rows = rows
        .into_iter()
        .map(|r| hud_row(r).into_any())
        .collect_view();
    view! {
        <div class=block>
            <FoldHead key=key.to_owned() class=head>
                {title}
            </FoldHead>
            {rows}
        </div>
    }
    .into_any()
}

/// 区块的两级重建（见模块头「更新粒度」）：`shape` 是结构键，没变原位重建、变了换支整块换新。
///
/// 换支前焦点若在旧块里（键盘操作的折叠头），下一帧按 `data-focus-key` 找回新节点（TS `rerenderKeepingFocus` /
/// `refocusKey`）；结构变了（含区块出现 / 消失）给 `refit` 里的面板排一次正文 zoom 适配（`request_refit`，排队、不在这里量）。
///
/// 外层泛型只装一步「取模型 → 比结构键 → 画」（装箱成 [`SwapStep`]），交给非泛型的 [`swap_view`] 包成视图闭包（r15
/// s3-size）：六个调用点（奥秘 / 候选浮窗 / 墓地 / 持续物 / 入场序 / 发现）从此共用同一个视图闭包类型，tachys 的
/// 建 / 改 / 挂属性 / `into_any` 只单态化一份（改前每个 `<M, S, R>` 各一份，twiggy @30915638 约 10 K raw）。逻辑、
/// 订阅（`model.get()` 仍在视图 Effect 的追踪域里调）与求值次序不变：先更新结构键与左右支，再画。
pub(super) fn swap_block<M, S, R>(
    model: Memo<Option<M>>,
    shape: S,
    render: R,
    refit: &'static [PanelName],
) -> impl IntoView
where
    M: Clone + PartialEq + Send + Sync + 'static,
    S: Fn(&M) -> String + Send + 'static,
    R: Fn(M) -> AnyView + Send + 'static,
{
    let mut last: Option<String> = None;
    let mut left = false;
    swap_view(Box::new(move || {
        let current = model.get();
        let key = current.as_ref().map(&shape);
        if key != last {
            if last.is_some() && key.is_some() {
                left = !left;
                if let Some(focus) = active_focus_key() {
                    refocus_later(focus);
                }
            }
            last = key;
            for panel in refit {
                request_refit(*panel);
            }
        }
        current.map(|m| {
            let view = render(m);
            (left, view)
        })
    }))
}

/// [`swap_block`] 装箱后的一步：`None` = 区块不出；`Some((left, view))` = 画在哪一支（结构变了就换支）与这次的块。
type SwapStep = Box<dyn FnMut() -> Option<(bool, AnyView)> + Send>;

/// [`swap_block`] 的非泛型视图壳：全部区块共用这一个闭包类型（见 [`swap_block`]）。
fn swap_view(mut step: SwapStep) -> impl IntoView {
    move || {
        step().map(|(left, view)| {
            if left {
                Either::Left(view)
            } else {
                Either::Right(view)
            }
        })
    }
}

#[cfg(test)]
pub(super) mod test_util {
    use std::collections::HashMap;

    use crate::i18n::{I18n, Tr};

    /// 真字典（`locales/zh-CN.json`）的取词句柄：用例按 TS 用例的口径比对文案。
    pub(crate) fn zh() -> Tr {
        let dict: HashMap<String, String> =
            serde_json::from_str(include_str!("../../../../../locales/zh-CN.json")).expect("字典");
        let tr = Tr::default();
        tr.set(I18n::new("zh-CN".to_owned(), dict));
        tr
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_class_order_matches_ts_class_list_adds() {
        assert_eq!(row_class(false, &[]), "row");
        assert_eq!(
            row_class(true, &["secret-row", "manual", "manual-only"]),
            "row excluded secret-row manual manual-only"
        );
        assert_eq!(
            row_class(false, &["arena-offer-best"]),
            "row arena-offer-best"
        );
    }

    #[test]
    fn rows_shape_tracks_fold_and_identity_sequence() {
        assert_eq!(rows_shape(false, ["A", "B"].into_iter()), "o|A|B");
        assert_eq!(rows_shape(true, std::iter::empty()), "c");
        assert_ne!(
            rows_shape(false, ["A", "B"].into_iter()),
            rows_shape(false, ["B", "A"].into_iter())
        );
    }

    #[test]
    fn side_picks_its_own_half() {
        assert_eq!(*Side::Mine.of(&1, &2), 1);
        assert_eq!(*Side::Opp.of(&1, &2), 2);
        assert_eq!(Side::Mine.refit(), &[PanelName::Deck]);
        assert_eq!(Side::Opp.refit(), &[PanelName::Opp]);
    }

    /// 墓地折叠态：两侧各自一份，写同值不通知（`set_grave_collapsed` 只在变了时写）。
    #[test]
    fn grave_folds_are_per_side() {
        set_grave_collapsed(Side::Mine, true);
        assert!(grave_collapsed_untracked(Side::Mine));
        assert!(!grave_collapsed_untracked(Side::Opp));
        set_grave_collapsed(Side::Mine, false);
        assert!(!grave_collapsed(Side::Mine));
    }

    /// 名称退回 cardId 的行：宝石是 `.gem.blank`、不写费用；正常卡名照旧画费用。
    #[test]
    fn row_gem_blanks_when_name_is_card_id() {
        assert_eq!(gem_parts("EX1_287", "EX1_287", 3), ("gem blank", None));
        assert_eq!(
            gem_parts("法术反制", "EX1_287", 3),
            ("gem", Some("3".to_owned()))
        );
        assert_eq!(
            gem_parts("", "", 3),
            ("gem", Some("3".to_owned())),
            "无 cardId 不算退回"
        );
    }

    #[test]
    fn non_empty_drops_blank_tips() {
        assert_eq!(non_empty(String::new()), None);
        assert_eq!(non_empty("x".to_owned()), Some("x".to_owned()));
    }
}
