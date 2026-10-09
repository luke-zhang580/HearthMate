//! 悬浮层窗口上下文（WASM-BRIEF-w4 §4.2）：壳在根上 `provide_context` 一份 [`OverlayCtx`]，面板包用
//! [`use_overlay`] 取。**壳 → 面板只有这一个通道**：宿主数据（[`OverlayFrame`] 的子树记忆）+ 渲染层自己的状态
//! （[`OverlayUi`]：折叠表、热键收起、Alt 窥视、工具弹层、指针操作态、淡入）。
//!
//! - [`OverlayFrame`]：整帧信号按子树拆成 `Memo`——本帧子树与上一份相等就原样留下（不克隆、不通知，
//!   [`Memo::new_owning`]），只有真变了的子树才通知它的读者。面板一律读这里，不直接 `ctx.state.with(..)`
//!   （例外：`meta_stats` 整表不进 Memo，w4-zoom 用 `ctx.state.with_untracked` 现查）。
//! - [`OverlayUi`]：TS 里散在 `overlay.ts` 模块级变量的渲染层状态（`overlayFold` / `hotkeyHiddenPanels` / 窥视 /
//!   `toolsPop` …）。新一局复位的记账在 `phase.rs`（折叠）/ `hotkey.rs`（热键收起），面板不自己复位这几样。卡组库缓存与
//!   教练提示计数归 w4-tools（`tools::deck_lib_has_decks` / `tools::coach_visible`），不在这里。
//! - 面板根节点的 class 只经 [`panel_root_class`] 算（显隐 = 宿主 `OverlayVM` 的结论 + 热键收起 + 淡入），面板包
//!   不自己判显隐、不在根节点写 `class:` / `style`（`style` 归 w4-frame 的 `bind_panel`）。
//! - 折叠区块头一律用 [`FoldHead`]（TS `chevronize` + `bindOverlayFold` + `makeKeyboardClickable`，一份实现，箭头也由它画）。

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use hm_contract::arena_draft::ArenaDraftVM;
use hm_contract::badges::CounterBadgeVM;
use hm_contract::bg_panel::BgPanelVM;
use hm_contract::deck_panel::DeckPanelVM;
use hm_contract::opp_panel::OppPanelVM;
use hm_contract::overlay::{overlay_fold_family, OverlayVM, OVERLAY_FOLD_KEYS};
use hm_contract::types::{BgPoolVM, DiscoverVM, EffectsVM, GraveVM, SecretVM, UiMode};
use leptos::prelude::*;

use super::frame::{
    CountersLite, OverlayState, OvlBg, OvlBoard, OvlDeck, OvlGame, OvlHs, OvlOpp, OvlSettings,
};
use crate::components::card_row::{CardRow, CardRowData, CardRowStyle};
use crate::i18n::Tr;
use crate::state::FrameSignal;

/* ───────────────────────── 面板名 ───────────────────────── */

/// 四块面板（= 独立窗 `?panel=` 的白名单 `route::SOLO_PANEL_NAMES`，TS `SOLO_PANEL_NAMES` 同序）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PanelName {
    Deck,
    Opp,
    Bg,
    Arena,
}

impl PanelName {
    /// TS `SOLO_PANEL_NAMES` 的顺序（`hotkey_hidden` / `just_shown` 的下标即 `self as usize`）。
    pub(crate) const ALL: [PanelName; 4] = [
        PanelName::Deck,
        PanelName::Opp,
        PanelName::Bg,
        PanelName::Arena,
    ];

    /// `"deck"` / `"opp"` / `"bg"` / `"arena"`（`?panel=` 值、热键载荷的 `panel`、工具条 `data-*`）。
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            PanelName::Deck => "deck",
            PanelName::Opp => "opp",
            PanelName::Bg => "bg",
            PanelName::Arena => "arena",
        }
    }

    /// 白名单反查（TS `isSoloPanelName`）：大小写敏感，其余一律 `None`。
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.as_str() == raw)
    }

    /// `[_; 4]` 表里的下标。
    pub(crate) const fn index(self) -> usize {
        self as usize
    }
}

/// 当前打开的工具弹层种类（同一时刻至多一个，w4-tools 写 [`OverlayUi::tool_pop`]；锁定不是弹层，图例走 `#card-pop`
/// 文字模式、开合记在 `legend.rs`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToolKind {
    Deck,
    Adjust,
    Blocks,
}

/* ───────────────────────── 宿主数据：子树记忆 ───────────────────────── */

/// 每帧的子树记忆：内容不变不通知。首帧前一律 `None` / 缺省。
#[derive(Clone, Copy)]
pub(crate) struct OverlayFrame {
    pub seq: Memo<i64>,
    pub lang: Memo<String>,
    pub settings: Memo<Option<OvlSettings>>,
    pub hs: Memo<Option<OvlHs>>,
    pub deck: Memo<Option<OvlDeck>>,
    pub opp: Memo<Option<OvlOpp>>,
    pub game: Memo<Option<OvlGame>>,
    pub secrets: Memo<Option<SecretVM>>,
    pub grave: Memo<Option<GraveVM>>,
    pub board: Memo<Option<OvlBoard>>,
    pub counters: Memo<Option<CountersLite>>,
    pub effects: Memo<Option<EffectsVM>>,
    pub discover: Memo<Option<DiscoverVM>>,
    pub bg: Memo<Option<OvlBg>>,
    pub bg_pool: Memo<Option<BgPoolVM>>,
    pub overlay: Memo<Option<OverlayVM>>,
    /// `counterBadges`（缺省 → 空表）
    pub badges: Memo<Vec<CounterBadgeVM>>,
    pub arena_draft: Memo<Option<ArenaDraftVM>>,
    pub opp_panel: Memo<Option<OppPanelVM>>,
    pub deck_panel: Memo<Option<DeckPanelVM>>,
    pub bg_panel: Memo<Option<BgPanelVM>>,
    // 常用派生（壳算一次，面板直接读）
    /// `settings.clickThroughLocked`（首帧前 `false`）
    pub locked: Memo<bool>,
    /// `settings.uiMode == Expert`（首帧前 `false`）
    pub expert: Memo<bool>,
    /// `overlay.matchKey`（新一局复位用；首帧前空串）
    pub match_key: Memo<String>,
}

/// 子树记忆的一步（`Memo::new_owning` 的函数体）：上一份与本帧子树相等就原样留下（不克隆、不通知读者），不等才克隆一份
/// 并通知。这是 TS 五个内容指纹模块（`overlayFp`）在细粒度信号下的全部替身：同内容的帧不让任何面板重算、不写 DOM。
pub(crate) fn memo_step<T: Clone + PartialEq>(
    prev: Option<Option<T>>,
    next: Option<&T>,
) -> (Option<T>, bool) {
    match prev {
        Some(prev) if prev.as_ref() == next => (prev, false),
        _ => (next.cloned(), true),
    }
}

/// 子树记忆（[`memo_step`]）。`pick` 用函数指针——每种子树类型只单态化一份（体积规约 W-11）。
pub(crate) fn subtree<T>(
    state: FrameSignal<OverlayState>,
    pick: fn(&OverlayState) -> Option<&T>,
) -> Memo<Option<T>>
where
    T: Clone + PartialEq + Send + Sync + 'static,
{
    Memo::new_owning(move |prev: Option<Option<T>>| {
        state.with(|s| memo_step(prev, s.as_deref().and_then(pick)))
    })
}

impl OverlayFrame {
    /// 从整帧信号派生全部 Memo（壳在根上调用一次）。Memo 惰性：没人读的子树不计算。
    pub(crate) fn new(state: FrameSignal<OverlayState>) -> Self {
        let settings = subtree(state, |s| Some(&s.settings));
        let overlay = subtree(state, |s| s.overlay.as_ref());
        Self {
            seq: Memo::new(move |_| state.with(|s| s.as_ref().map_or(0, |s| s.seq))),
            lang: Memo::new_owning(move |prev: Option<String>| {
                state.with(|s| {
                    let next = s.as_ref().map_or("", |s| s.lang.as_str());
                    match prev {
                        Some(prev) if prev == next => (prev, false),
                        _ => (next.to_owned(), true),
                    }
                })
            }),
            settings,
            hs: subtree(state, |s| Some(&s.hs)),
            deck: subtree(state, |s| s.deck.as_ref()),
            opp: subtree(state, |s| Some(&s.opp)),
            game: subtree(state, |s| Some(&s.game)),
            secrets: subtree(state, |s| s.secrets.as_ref()),
            grave: subtree(state, |s| s.grave.as_ref()),
            board: subtree(state, |s| s.board.as_ref()),
            counters: subtree(state, |s| s.counters.as_ref()),
            effects: subtree(state, |s| s.effects.as_ref()),
            discover: subtree(state, |s| s.discover.as_ref()),
            bg: subtree(state, |s| s.bg.as_ref()),
            bg_pool: subtree(state, |s| s.bg_pool.as_ref()),
            overlay,
            badges: Memo::new_owning(move |prev: Option<Vec<CounterBadgeVM>>| {
                state.with(|s| {
                    let next = s
                        .as_ref()
                        .and_then(|s| s.counter_badges.as_deref())
                        .unwrap_or_default();
                    match prev {
                        Some(prev) if prev.as_slice() == next => (prev, false),
                        _ => (next.to_vec(), true),
                    }
                })
            }),
            arena_draft: subtree(state, |s| s.arena_draft.as_ref()),
            opp_panel: subtree(state, |s| s.opp_panel.as_ref()),
            deck_panel: subtree(state, |s| s.deck_panel.as_ref()),
            bg_panel: subtree(state, |s| s.bg_panel.as_ref()),
            locked: Memo::new(move |_| {
                settings.with(|s| s.as_ref().is_some_and(|s| s.click_through_locked))
            }),
            expert: Memo::new(move |_| {
                settings.with(|s| s.as_ref().is_some_and(|s| s.ui_mode == UiMode::Expert))
            }),
            match_key: Memo::new(move |_| {
                overlay.with(|o| o.as_ref().map(|o| o.match_key.clone()).unwrap_or_default())
            }),
        }
    }
}

/* ───────────────────────── 渲染层状态 ───────────────────────── */

/// 渲染层自己的状态（不进宿主 VM）。
#[derive(Clone, Copy)]
pub(crate) struct OverlayUi {
    /// 折叠表：键 = `OverlayFoldKey::as_str()` 或 `spare_fold_key(id)`，值 = 已收起（TS `overlayFold`）。读写用下面的方法
    pub folds: RwSignal<HashMap<String, bool>>,
    /// 热键收起（本局有效；新一局复位在 `hotkey.rs`），下标 = [`PanelName::index`]
    pub hotkey_hidden: RwSignal<[bool; 4]>,
    /// 锁定态按住 Alt 的窥视（宿主 `overlay-peek`；壳据此写 `html[data-peek]`）
    pub peek: RwSignal<bool>,
    /// 当前打开的工具弹层（同一时刻至多一个；图例不算，见 [`ToolKind`]）
    pub tool_pop: RwSignal<Option<(PanelName, ToolKind)>>,
    /// 拖拽 / 拉伸进行中（w4-frame 写；面板与命中上报读）
    pub pointer_op: RwSignal<Option<PanelName>>,
    /// 由隐到显的淡入（TS `markJustShown` 的 `.just-shown`，400 ms；壳在 `phase.rs` 记账），下标 = [`PanelName::index`]
    pub just_shown: RwSignal<[bool; 4]>,
}

/// 折叠表里某键是否收起（TS `overlayFold[key] ?? overlayFold[基键]`）：键没登记过时落回所属族的基键
/// （`spare:<id>` → `spare`，TS `buildDeckSideboards` 的 `spareDefault`），其余缺省展开。
pub(crate) fn fold_collapsed(folds: &HashMap<String, bool>, key: &str) -> bool {
    if let Some(v) = folds.get(key) {
        return *v;
    }
    let family = overlay_fold_family(key);
    family != key && folds.get(family).copied().unwrap_or(false)
}

impl OverlayUi {
    /// 初值：固定折叠键全部展开（TS `overlayFold` 字面量），其余全空。须在响应式 Owner 下调用。
    pub(crate) fn new() -> Self {
        let folds = OVERLAY_FOLD_KEYS
            .iter()
            .map(|k| (k.as_str().to_owned(), false))
            .collect();
        Self {
            folds: RwSignal::new(folds),
            hotkey_hidden: RwSignal::new([false; 4]),
            peek: RwSignal::new(false),
            tool_pop: RwSignal::new(None),
            pointer_op: RwSignal::new(None),
            just_shown: RwSignal::new([false; 4]),
        }
    }

    /// 某键是否收起（**订阅**折叠表）。
    pub(crate) fn collapsed(self, key: &str) -> bool {
        self.folds.with(|m| fold_collapsed(m, key))
    }

    /// 写一个键的折叠态（值没变不通知）。
    pub(crate) fn set_collapsed(self, key: &str, collapsed: bool) {
        if self
            .folds
            .with_untracked(|m| m.get(key) != Some(&collapsed))
        {
            self.folds.update(|m| {
                m.insert(key.to_owned(), collapsed);
            });
        }
    }

    /// 翻转一个键（区块头点击 / 回车，工具面板「区块」里的单键开关）。
    pub(crate) fn toggle(self, key: &str) {
        let next = !self.folds.with_untracked(|m| fold_collapsed(m, key));
        self.set_collapsed(key, next);
    }

    /// 这块面板是否被热键收起（**订阅**）。卡组面板被收起时整局告警改走对手面板（IR-F-07-r1，w4-opp-a 读）；
    /// 全屏竞技场舞台也看 `PanelName::Arena` 这一格（TS `applyHotkeyPanelHides`，w5-arena 读）。
    pub(crate) fn panel_hidden_by_hotkey(self, p: PanelName) -> bool {
        self.hotkey_hidden.with(|h| h[p.index()])
    }

    /// 热键「显隐：某面板」（壳的 `hotkey.rs` 调）。
    pub(crate) fn toggle_hotkey_hidden(self, p: PanelName) {
        self.hotkey_hidden.update(|h| h[p.index()] = !h[p.index()]);
    }
}

/* ───────────────────────── 上下文 ───────────────────────── */

/// 悬浮层窗口上下文（根组件 `provide_context`）。
#[derive(Clone, Copy)]
pub(crate) struct OverlayCtx {
    /// 整帧（`RwSignal<Option<Arc<OverlayState>>>`）：面板读 [`OverlayCtx::frame`]，只有不进 Memo 的大表现查它
    pub state: FrameSignal<OverlayState>,
    pub tr: Tr,
    /// 本窗口是独立面板窗时是哪一块（`?panel=`）；全屏悬浮层为 `None`。窗口生命期内不变
    pub solo: Option<PanelName>,
    pub frame: OverlayFrame,
    pub ui: OverlayUi,
}

impl OverlayCtx {
    /// 这块面板此刻该不该显示（**订阅**）：宿主 `OverlayVM` 的结论（[`panel_visible`]）再叠热键收起。首帧前恒隐藏
    /// （TS 的 HTML 初始 `.hidden`）。
    pub(crate) fn panel_shown(self, p: PanelName) -> bool {
        let solo = self.solo;
        let base = self
            .frame
            .overlay
            .with(|o| o.as_ref().is_some_and(|vm| panel_visible(solo, p, vm)));
        base && !self.ui.panel_hidden_by_hotkey(p)
    }
}

/// 取悬浮层上下文（须在悬浮层根之下调用）。
pub(crate) fn use_overlay() -> OverlayCtx {
    expect_context::<OverlayCtx>()
}

/// 宿主结论 → 某块面板显不显示（不含热键收起）：
/// - 全屏层：卡组 / 对手 / 战棋看 `panels.<p>`；竞技场列表面板只在独立竞技场窗出现（全屏层选秀走卡下舞台
///   `#arena-draft-stage`，TS `renderArenaDraftPanel` 的 `underCards`），恒隐藏；
/// - 独立面板窗：只有本窗口那一块可能显示——卡组 / 对手两扇窗本面板恒显（TS `layoutPanels` 的 solo 分支），
///   战棋 / 竞技场窗看 `solo.bg` / `solo.arena`；其余面板留在 DOM 里带 `hidden`。
pub(crate) fn panel_visible(solo: Option<PanelName>, p: PanelName, vm: &OverlayVM) -> bool {
    match solo {
        None => match p {
            PanelName::Deck => vm.panels.deck,
            PanelName::Opp => vm.panels.opp,
            PanelName::Bg => vm.panels.bg,
            PanelName::Arena => false,
        },
        Some(own) if own != p => false,
        Some(_) => match p {
            PanelName::Deck | PanelName::Opp => true,
            PanelName::Bg => vm.solo.bg,
            PanelName::Arena => vm.solo.arena,
        },
    }
}

/// 面板根 class 的拼法：`panel` + 面板固定类 + `hidden`（不显示）/ `just-shown`（刚由隐到显，400 ms）。
pub(crate) fn root_class(extra: &str, shown: bool, just_shown: bool) -> String {
    let mut class = String::from("panel");
    if !extra.is_empty() {
        class.push(' ');
        class.push_str(extra);
    }
    if !shown {
        class.push_str(" hidden");
    } else if just_shown {
        class.push_str(" just-shown");
    }
    class
}

/// 面板根节点 class（面板包在根上写 `class=panel_root_class(PanelName::Deck, "")`）：`panel` + 显隐（`hidden`）+
/// 淡入（`just-shown`）+ `extra`（面板自己的固定类，可空）。显隐见 [`OverlayCtx::panel_shown`]。面板包只调它，不自己判
/// 显隐，也不在同一节点上再写 `class:x`（字符串 class 变化时整串覆写，会抹掉 `class:x` 加上的类）。须在组件体里调用。
/// 返回类型比 §4.2 多 `Send + Sync`：tachys 的响应式属性要求闭包 `Send`（`ReactiveFunction: Send`），不写出来调用方用不了。
pub(crate) fn panel_root_class(
    p: PanelName,
    extra: &'static str,
) -> impl Fn() -> String + Copy + Send + Sync + 'static {
    let ctx = use_overlay();
    move || {
        let shown = ctx.panel_shown(p);
        let just = ctx.ui.just_shown.with(|j| j[p.index()]);
        root_class(extra, shown, just)
    }
}

/// 悬浮层卡牌行样式（TS `OVERLAY_ROW_STYLE`：`rowClass: 'row'`，品质卡名 `overlay.premiumName` 的 `{name}` /
/// `{quality}`；不加主窗的 `hm-cardrow` 规范类）。
pub(crate) fn overlay_row_style() -> CardRowStyle {
    CardRowStyle {
        row_class: Cow::Borrowed("row"),
        extra_class: Cow::Borrowed(""),
        premium_title_key: "overlay.premiumName",
        premium_name_var: "name",
        premium_quality_var: "quality",
    }
}

/// 悬浮层 `CardRow` 行根上 TS 事后补的属性：定位标记 `(属性名, 值)`（`data-deck-main` / `data-my-hand` /
/// `data-deck-known` / `data-deck-gained` / `data-opp-played` / `data-opp-deck` / `data-opp-package`；没有时值 `None`
/// 即不出属性）、flex `order`（空串 = 不写）、行级单句提示 `data-tip`、生成牌的候选池三项（`data-possible-pool` /
/// `-ids` / `-json`，只有对手面板给）。
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RowExtra {
    pub flag: (&'static str, Option<&'static str>),
    pub order: &'static str,
    pub tip: Option<String>,
    pub possible: (Option<&'static str>, Option<String>, Option<String>),
}

/// 悬浮层的一行 `CardRow`（行样式 + [`RowExtra`] 透传到行根）。透传属性是 `CardRow` 视图类型的一部分：卡组 / 对手
/// 两块面板的十一种行一律透传**同一组**属性（键在运行时给），`CardRow` 的建 / 改代码只单态化一份（W-1 / W-12）。
pub(crate) fn overlay_card_row(
    data: CardRowData,
    style: CardRowStyle,
    extra: RowExtra,
) -> impl IntoView {
    overlay_card_row_at(data, style, extra, None)
}

/// 同 [`overlay_card_row`]，另给 `.pct` 槽的节点引用（卡组主列表：概率格由行组件经它原位写，见 `deck::rows::MainRow`）。
/// 两者是同一个 `CardRow` 视图类型（不多单态化）。
pub(crate) fn overlay_card_row_at(
    data: CardRowData,
    style: CardRowStyle,
    extra: RowExtra,
    pct_ref: Option<NodeRef<leptos::html::Div>>,
) -> impl IntoView {
    use leptos::tachys::html::attribute::custom::custom_attribute;
    use leptos::tachys::html::style::style as inline_style;
    let RowExtra {
        flag: (flag_key, flag_value),
        order,
        tip,
        possible: (pool, ids, json),
    } = extra;
    let attrs = (
        custom_attribute(flag_key, flag_value),
        custom_attribute("data-possible-pool", pool),
        custom_attribute("data-possible-ids", ids),
        custom_attribute("data-possible-json", json),
        custom_attribute("data-tip", tip),
        inline_style(("order", order)),
    );
    // `style={…}` / `pct_ref={…}` 必须带花括号：`style=style {..attrs}` 会被 rstml 读成结构体字面量 `style { ..attrs }`
    view! { <CardRow data=data style={style} pct_ref={pct_ref} {..attrs} /> }
}

/// 折叠区块头（TS `chevronize` + `bindOverlayFold` + `makeKeyboardClickable`）：单一根元素 `<div class=… role="button"
/// tabindex="0" aria-expanded data-focus-key="fold:<key>" style="cursor: pointer">`，**最前面是自己画的箭头**（TS `chevronize`
/// 的 `<svg class="ic chev" aria-hidden="true">`：收起 `#i-chevron-right`、展开 `#i-chevron-down`，与 TS 同位置同 class），其后是
/// `children`——调用方不要再放 `.chev`（编排者 10-08 裁定）。点击 / Enter / Space 翻转 `key`（点击不冒泡，同 TS
/// `stopPropagation`）。节点不随折叠重建，焦点自然留在原处（TS `rerenderKeepingFocus` 不再需要）。根元素接 `attr:` 透传（组件根是单一元素，不是 Fragment）：备牌组的
/// `data-spare-key`、奥秘区头的 `data-tip` 都这样挂——`<FoldHead key=k class="sep sideboard-head" attr:data-spare-key=k2>`。
#[component]
pub(crate) fn FoldHead(key: String, class: &'static str, children: Children) -> impl IntoView {
    let ui = use_overlay().ui;
    let focus_key = format!("fold:{key}");
    let key: Arc<str> = Arc::from(key);
    let collapsed = {
        let key = Arc::clone(&key);
        Memo::new(move |_| ui.collapsed(&key))
    };
    let click_key = Arc::clone(&key);
    let on_click = move |ev: web_sys::MouseEvent| {
        ev.stop_propagation();
        ui.toggle(&click_key);
    };
    let on_keydown = move |ev: web_sys::KeyboardEvent| {
        let k = ev.key();
        if k == "Enter" || k == " " {
            ev.prevent_default();
            ui.toggle(&key);
        }
    };
    view! {
        <div
            class=class
            style:cursor="pointer"
            tabindex="0"
            role="button"
            aria-expanded={move || if collapsed.get() { "false" } else { "true" }}
            data-focus-key=focus_key
            on:click=on_click
            on:keydown=on_keydown
        >
            <svg class="ic chev" aria-hidden="true">
                <use href={move || {
                    if collapsed.get() { "#i-chevron-right" } else { "#i-chevron-down" }
                }}></use>
            </svg>
            {children()}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_contract::overlay::{OverlayPanelsVM, OverlaySoloVM};

    #[test]
    fn panel_names_round_trip_and_index_follows_ts_order() {
        for (i, p) in PanelName::ALL.into_iter().enumerate() {
            assert_eq!(PanelName::parse(p.as_str()), Some(p));
            assert_eq!(p.index(), i);
        }
        assert_eq!(PanelName::parse("Deck"), None, "大小写敏感");
        assert_eq!(PanelName::parse(""), None);
        assert_eq!(PanelName::parse("main"), None);
    }

    fn vm(panels: OverlayPanelsVM, solo: OverlaySoloVM) -> OverlayVM {
        OverlayVM {
            panels,
            solo,
            ..OverlayVM::default()
        }
    }

    /// 全屏层：三块列表面板照宿主结论；竞技场列表面板恒隐藏（全屏层选秀走卡下舞台）。
    #[test]
    fn fullscreen_visibility_follows_host_panels() {
        let all_on = vm(
            OverlayPanelsVM {
                deck: true,
                opp: true,
                bg: true,
                arena_stage: true,
                ..OverlayPanelsVM::default()
            },
            OverlaySoloVM {
                arena: true,
                bg: true,
                ..OverlaySoloVM::default()
            },
        );
        assert!(panel_visible(None, PanelName::Deck, &all_on));
        assert!(panel_visible(None, PanelName::Opp, &all_on));
        assert!(panel_visible(None, PanelName::Bg, &all_on));
        assert!(!panel_visible(None, PanelName::Arena, &all_on));
        let off = OverlayVM::default();
        for p in PanelName::ALL {
            assert!(!panel_visible(None, p, &off), "{p:?}");
        }
    }

    /// 独立面板窗：只有本窗口那一块；卡组 / 对手恒显，战棋 / 竞技场看 `solo` 段。
    #[test]
    fn solo_window_shows_only_its_own_panel() {
        let v = vm(
            OverlayPanelsVM {
                deck: true,
                opp: true,
                bg: true,
                ..OverlayPanelsVM::default()
            },
            OverlaySoloVM::default(),
        );
        assert!(panel_visible(Some(PanelName::Deck), PanelName::Deck, &v));
        assert!(!panel_visible(Some(PanelName::Deck), PanelName::Opp, &v));
        assert!(panel_visible(
            Some(PanelName::Opp),
            PanelName::Opp,
            &OverlayVM::default()
        ));
        assert!(!panel_visible(Some(PanelName::Bg), PanelName::Bg, &v));
        assert!(!panel_visible(Some(PanelName::Arena), PanelName::Arena, &v));
        let s = vm(
            OverlayPanelsVM::default(),
            OverlaySoloVM {
                bg: true,
                arena: true,
                ..OverlaySoloVM::default()
            },
        );
        assert!(panel_visible(Some(PanelName::Bg), PanelName::Bg, &s));
        assert!(panel_visible(Some(PanelName::Arena), PanelName::Arena, &s));
        assert!(!panel_visible(Some(PanelName::Arena), PanelName::Bg, &s));
    }

    #[test]
    fn root_class_matches_ts_class_sets() {
        assert_eq!(root_class("", false, false), "panel hidden", "HTML 初值");
        assert_eq!(
            root_class("", false, true),
            "panel hidden",
            "隐藏时不留淡入"
        );
        assert_eq!(root_class("", true, true), "panel just-shown");
        assert_eq!(root_class("", true, false), "panel");
        assert_eq!(root_class("x y", true, false), "panel x y");
    }

    /// TS `overlayFold[key] ?? 基键`：动态备牌键没登记时跟着 `spare`；固定键缺省展开；登记过的以自己为准。
    #[test]
    fn fold_lookup_falls_back_to_family_base() {
        let mut m: HashMap<String, bool> = HashMap::new();
        assert!(!fold_collapsed(&m, "secrets"));
        assert!(!fold_collapsed(&m, "spare:ETC_080"));
        m.insert("spare".into(), true);
        assert!(fold_collapsed(&m, "spare:ETC_080"), "未登记的组跟基键");
        m.insert("spare:ETC_080".into(), false);
        assert!(!fold_collapsed(&m, "spare:ETC_080"), "登记过以自己为准");
        assert!(!fold_collapsed(&m, "spareX"), "前缀不带冒号不归 spare 族");
    }

    thread_local! {
        static CLONES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }

    /// 克隆一次记一次的子树替身。
    #[derive(Debug, PartialEq)]
    struct Sub(u32);

    impl Clone for Sub {
        fn clone(&self) -> Self {
            CLONES.set(CLONES.get() + 1);
            Sub(self.0)
        }
    }

    /// TS `overlayFp` 里「同内容帧不触发重建」类断言的落点：子树相等时留下上一份、不克隆、不通知；变了 / 出现 / 消失才通知。
    #[test]
    fn subtree_memo_skips_equal_frames_without_cloning() {
        CLONES.set(0);
        let (first, changed) = memo_step(None, Some(&Sub(1)));
        assert!(changed, "首帧通知");
        assert_eq!(CLONES.get(), 1);
        let (same, changed) = memo_step(Some(first), Some(&Sub(1)));
        assert!(!changed, "同内容不通知");
        assert_eq!(CLONES.get(), 1, "同内容不克隆");
        let (next, changed) = memo_step(Some(same), Some(&Sub(2)));
        assert!(changed);
        assert_eq!(next, Some(Sub(2)));
        let (gone, changed) = memo_step(Some(next), None::<&Sub>);
        assert!(changed, "子树消失要通知");
        assert_eq!(gone, None);
        let (_, changed) = memo_step(Some(gone), None::<&Sub>);
        assert!(!changed, "一直没有不通知");
        let (_, changed) = memo_step(None, None::<&Sub>);
        assert!(changed, "首次求值总算一次变化（Memo 的初值）");
    }

    #[test]
    fn overlay_row_style_is_the_ts_overlay_style() {
        let s = overlay_row_style();
        assert_eq!(s.row_class, "row");
        assert_eq!(s.extra_class, "");
        assert_eq!(s.premium_title_key, "overlay.premiumName");
        assert_eq!(
            (s.premium_name_var, s.premium_quality_var),
            ("name", "quality")
        );
    }
}
