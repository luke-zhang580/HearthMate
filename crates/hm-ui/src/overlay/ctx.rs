//! 悬浮层窗口上下文：壳在根上 `provide_context` 一份 [`OverlayCtx`]，面板包用
//! [`use_overlay`] 取。**壳 → 面板只有这一个通道**：宿主数据（[`OverlayFrame`] 的子树记忆）+ 渲染层自己的状态
//! （[`OverlayUi`]：折叠表、热键收起、Alt 窥视、工具弹层、指针操作态、淡入）。
//!
//! - [`OverlayFrame`]：整帧信号按子树拆成 `Memo`——本帧子树与上一份相等就原样留下（不克隆、不通知，
//!   [`Memo::new_owning`]），只有真变了的子树才通知它的读者。面板一律读这里，不直接 `ctx.state.with(..)`
//!   段记忆不订阅整帧信号：[`FrameSplit`] 是整帧信号的立即订阅者，换帧时在帧应用路径上把每段
//!   「上一帧 / 本帧」比一次，变了才涨该段的版本；段记忆只订阅自己的段版本，没变的段连同它下游的 Memo / Effect 都不被唤醒。
//! - [`OverlayUi`] 保存渲染层自己的折叠表、热键收起、窥视与工具弹层状态。
//!   新一局复位由 `phase.rs`（折叠）与 `hotkey.rs`（热键收起）处理，面板不自行复位。卡组库缓存与
//!   教练提示计数归 `tools`（`tools::deck_lib_has_decks` / `tools::coach_visible`），不在这里。
//! - 面板根节点的 class 只经 [`panel_root_class`] 算（显隐 = 宿主 `OverlayVM` 的结论 + 热键收起 + 淡入），面板包
//!   不自己判显隐、不在根节点写 `class:` / `style`（`style` 归 `layout::bind_panel`）。
//! - 折叠区块头统一使用 [`FoldHead`]，由它处理点击、键盘操作与箭头。

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use hm_contract::arena_draft::ArenaDraftVM;
use hm_contract::badges::CounterBadgeVM;
use hm_contract::bg_panel::BgPanelVM;
use hm_contract::deck_panel::DeckPanelVM;
use hm_contract::opp_panel::OppPanelVM;
use hm_contract::overlay::{overlay_fold_family, OverlayVM, OVERLAY_FOLD_KEYS};
use hm_contract::types::{BgPoolVM, DiscoverVM, EffectsVM, GraveVM, SecretVM, UiMode};
use leptos::prelude::*;

use crate::state::AnyMemo as Memo;

use super::frame::{
    CountersLite, OverlayState, OvlBg, OvlBoard, OvlDeck, OvlGame, OvlHs, OvlOpp, OvlSettings,
};
use crate::components::card_row::{CardRowData, CardRowStyle, OverlayCardRow};
use crate::i18n::Tr;
use crate::state::FrameSignal;

/* ───────────────────────── 面板名 ───────────────────────── */

/// 四块面板，与独立窗 `?panel=` 白名单 `route::SOLO_PANEL_NAMES` 同序。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PanelName {
    Deck,
    Opp,
    Bg,
    Arena,
}

impl PanelName {
    /// `hotkey_hidden` / `just_shown` 数组按此顺序索引，下标为 `self as usize`。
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

    /// 白名单反查：大小写敏感，其余一律 `None`。
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.as_str() == raw)
    }

    /// `[_; 4]` 表里的下标。
    pub(crate) const fn index(self) -> usize {
        self as usize
    }
}

/// 当前打开的工具弹层种类（同一时刻至多一个，`tools` 写 [`OverlayUi::tool_pop`]；锁定不是弹层，图例走 `#legend-pop`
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
    /// `overlay` 里决定面板显隐的五个开关（首帧前 `None`）：[`OverlayCtx::panel_shown`] 读它，`overlay` 其余字段变了不重跑
    pub panel_flags: Memo<Option<PanelFlags>>,
}

/// 子树记忆的一步（`Memo::new_owning` 的函数体）：上一份与本帧子树相等就原样留下（不克隆、不通知读者），不等才克隆一份
/// 并通知下游；相同子树复用上一份值，避免因该子树重复而唤醒读者。
pub(crate) fn memo_step<T: Clone + PartialEq>(
    prev: Option<Option<T>>,
    next: Option<&T>,
) -> (Option<T>, bool) {
    match prev {
        Some(prev) if prev.as_ref() == next => (prev, false),
        _ => (next.cloned(), true),
    }
}

/// 单独一段的子树记忆：自带一个只管这一段的分段器（[`FrameSplit`]），给壳在根上另派生的子树用（`mod.rs` 的皮肤分片）。
/// 每帧在分段器中比较该子树，
/// 段没变不标脏、下游不唤醒。`pick` 用函数指针——每种子树类型只单态化一份。
pub(crate) fn subtree<T>(
    state: FrameSignal<OverlayState>,
    pick: fn(&OverlayState) -> Option<&T>,
) -> Memo<Option<T>>
where
    T: Clone + PartialEq + Send + Sync + 'static,
{
    let mut split = FrameSplit::default();
    let memo = split.subtree(state, pick);
    split.install(state);
    memo
}

/* ───────────────────────── 分段器 ───────────────────────── */

/// 段记忆从未求值（没人读）：分段器不替它比。
const UNSEEN: u32 = u32::MAX;

thread_local! {
    /// 帧内容纪元：任一分段器比出某段「上一帧 ≠ 本帧」、或有无帧翻转时 +1；只换 `seq` 的同内容帧不涨。
    static CONTENT_EPOCH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// 帧内容纪元的当前值（不订阅）：跟帧 Effect（落位 / 协同重涂 / 教练提示）的早退键。宿主数据只经段记忆
/// 进 DOM，纪元没涨 = 本帧没有面板因宿主数据重建 / 显隐。
pub(crate) fn content_epoch() -> u32 {
    CONTENT_EPOCH.get()
}

/// 测试用整帧：只带 `seq` 与 `counters` 段（ovl-early 各跟帧 Effect 早退用例共用）。
#[cfg(test)]
pub(super) fn epoch_test_frame(seq: i64, mana: i64) -> Option<Arc<OverlayState>> {
    Some(Arc::new(OverlayState {
        seq,
        counters: Some(CountersLite {
            my_max_resources: mana,
            opp_max_resources: 0,
        }),
        ..OverlayState::default()
    }))
}

/// 「上一帧 / 本帧这一段相等吗」（缺帧按 `None` 比，与 [`memo_step`] 同口径）。
type SameFn = Box<dyn Fn(Option<&OverlayState>, Option<&OverlayState>) -> bool + Send + Sync>;

/// 分段器名下的一段。
struct Seg {
    /// 段版本：分段器每见到一次「上一帧 ≠ 本帧」加一（首帧前 0）。段记忆只订阅它
    ver: RwSignal<u32>,
    /// 段记忆上次求值时对齐到的版本（[`UNSEEN`] = 从未求值）
    seen: Arc<AtomicU32>,
    same: SameFn,
}

/// 段记忆手里的那一头：订阅段版本、记下本次对齐到的版本。
struct SegKey {
    ver: RwSignal<u32>,
    seen: Arc<AtomicU32>,
}

impl SegKey {
    /// 段记忆求值的第一步：订阅段版本（整帧信号一律 `with_untracked`），返回（本次版本, 上次求值时的版本）。
    fn sync(&self) -> (u32, u32) {
        let now = self.ver.get();
        (now, self.seen.swap(now, Ordering::Relaxed))
    }
}

/// 段记忆的一步：段版本自上次求值后只涨了一次（`once`）= 分段器刚比出「上一份所在的帧 ≠ 本帧」，上一份必与本帧不等，
/// 直接克隆并通知、不再比第二遍；涨了不止一次（中间没人读，可能又变回去了）或首次求值，照 [`memo_step`] 比。
pub(crate) fn split_step<T: Clone + PartialEq>(
    prev: Option<Option<T>>,
    next: Option<&T>,
    once: bool,
) -> (Option<T>, bool) {
    match prev {
        Some(_) if once => (next.cloned(), true),
        prev => memo_step(prev, next),
    }
}

/// 分段器：整帧信号的**立即**订阅者（[`ImmediateEffect`]，在写信号的那一次 `set` 里同步跑，即帧应用
/// 路径上，不挪进解码 / `prepare`）。换帧时把每个有人读过的段「上一帧 / 本帧」比一次，不等才涨该段版本。
///
/// 各段版本只在对应内容变化时递增；未变的段不标脏，下游不因这一帧而重算。
/// 已确认只变过一次的段，
/// 在段记忆中直接采用最新值，不做第二次比较（[`split_step`]）。
///
/// 不少更新：段内任一字段变了，`same` 就不等（它就是段记忆原来用的同一个 `PartialEq`），版本必涨，段记忆必被标脏并在下次
/// 读时按最新整帧重算——原来的读者照旧收到通知。段记忆求值时读到的段内容恒等于「对齐版本」那一刻的内容：分段器在 `set`
/// 里同步跑完才有人（异步的 Effect）读段记忆；之后每次相邻帧不等都会涨版本，版本没涨即与上一份相等（相等可传递）。
#[derive(Default)]
struct FrameSplit {
    segs: Vec<Seg>,
}

impl FrameSplit {
    fn seg(
        &mut self,
        same: impl Fn(Option<&OverlayState>, Option<&OverlayState>) -> bool + Send + Sync + 'static,
    ) -> SegKey {
        let ver = RwSignal::new(0);
        let seen = Arc::new(AtomicU32::new(UNSEEN));
        self.segs.push(Seg {
            ver,
            seen: Arc::clone(&seen),
            same: Box::new(same),
        });
        SegKey { ver, seen }
    }

    /// 段记忆（[`split_step`]）。`pick` 用函数指针——每种子树类型只单态化一份。
    fn subtree<T>(
        &mut self,
        state: FrameSignal<OverlayState>,
        pick: fn(&OverlayState) -> Option<&T>,
    ) -> Memo<Option<T>>
    where
        T: Clone + PartialEq + Send + Sync + 'static,
    {
        let key = self.seg(move |a, b| a.and_then(pick) == b.and_then(pick));
        crate::state::memo_owning(move |prev: Option<Option<T>>| {
            let (now, last) = key.sync();
            state.with_untracked(|s| {
                split_step(
                    prev,
                    s.as_deref().and_then(pick),
                    now == last.wrapping_add(1),
                )
            })
        })
    }

    /// 装上分段器（段全部登记完之后调一次）。创建时立即跑一遍，记下当时的整帧（首帧前 `None`）。
    fn install(self, state: FrameSignal<OverlayState>) {
        let segs = self.segs;
        let mut last: Option<Arc<OverlayState>> = None;
        ImmediateEffect::new_mut_scoped(move || {
            let cur = state.get();
            // 同一份整帧重写一遍（同一个 `Arc`）：段段相等，不比
            if matches!((&last, &cur), (Some(a), Some(b)) if Arc::ptr_eq(a, b)) {
                return;
            }
            let mut changed = last.is_some() != cur.is_some();
            for seg in &segs {
                // 没人读过的段不比：它首次求值照 `memo_step` 从整帧现取，之后的相邻帧才开始比
                if seg.seen.load(Ordering::Relaxed) != UNSEEN
                    && !(seg.same)(last.as_deref(), cur.as_deref())
                {
                    seg.ver.update(|v| *v = v.wrapping_add(1));
                    changed = true;
                }
            }
            if changed {
                CONTENT_EPOCH.set(CONTENT_EPOCH.get().wrapping_add(1));
            }
            last = cur;
        });
    }
}

fn lang_of(s: Option<&OverlayState>) -> &str {
    s.map_or("", |s| s.lang.as_str())
}

fn badges_of(s: Option<&OverlayState>) -> &[CounterBadgeVM] {
    s.and_then(|s| s.counter_badges.as_deref())
        .unwrap_or_default()
}

impl OverlayFrame {
    /// 从整帧信号派生全部 Memo（壳在根上调用一次）。Memo 惰性：没人读的子树不计算。除每帧都变的 `seq` 外，段记忆只订阅
    /// [`FrameSplit`] 的段版本、整帧一律 `with_untracked` 读。
    pub(crate) fn new(state: FrameSignal<OverlayState>) -> Self {
        let mut split = FrameSplit::default();
        let settings = split.subtree(state, |s| Some(&s.settings));
        let overlay = split.subtree(state, |s| s.overlay.as_ref());
        let lang = split.seg(|a, b| lang_of(a) == lang_of(b));
        let badges = split.seg(|a, b| badges_of(a) == badges_of(b));
        let frame = Self {
            seq: crate::state::memo(move |_| state.with(|s| s.as_ref().map_or(0, |s| s.seq))),
            lang: crate::state::memo_owning(move |prev: Option<String>| {
                lang.sync();
                state.with_untracked(|s| {
                    let next = lang_of(s.as_deref());
                    match prev {
                        Some(prev) if prev == next => (prev, false),
                        _ => (next.to_owned(), true),
                    }
                })
            }),
            settings,
            hs: split.subtree(state, |s| Some(&s.hs)),
            deck: split.subtree(state, |s| s.deck.as_ref()),
            opp: split.subtree(state, |s| Some(&s.opp)),
            game: split.subtree(state, |s| Some(&s.game)),
            secrets: split.subtree(state, |s| s.secrets.as_ref()),
            grave: split.subtree(state, |s| s.grave.as_ref()),
            board: split.subtree(state, |s| s.board.as_ref()),
            counters: split.subtree(state, |s| s.counters.as_ref()),
            effects: split.subtree(state, |s| s.effects.as_ref()),
            discover: split.subtree(state, |s| s.discover.as_ref()),
            bg: split.subtree(state, |s| s.bg.as_ref()),
            bg_pool: split.subtree(state, |s| s.bg_pool.as_ref()),
            overlay,
            badges: crate::state::memo_owning(move |prev: Option<Vec<CounterBadgeVM>>| {
                badges.sync();
                state.with_untracked(|s| {
                    let next = badges_of(s.as_deref());
                    match prev {
                        Some(prev) if prev.as_slice() == next => (prev, false),
                        _ => (next.to_vec(), true),
                    }
                })
            }),
            arena_draft: split.subtree(state, |s| s.arena_draft.as_ref()),
            opp_panel: split.subtree(state, |s| s.opp_panel.as_ref()),
            deck_panel: split.subtree(state, |s| s.deck_panel.as_ref()),
            bg_panel: split.subtree(state, |s| s.bg_panel.as_ref()),
            locked: crate::state::memo(move |_| {
                settings.with(|s| s.as_ref().is_some_and(|s| s.click_through_locked))
            }),
            expert: crate::state::memo(move |_| {
                settings.with(|s| s.as_ref().is_some_and(|s| s.ui_mode == UiMode::Expert))
            }),
            match_key: crate::state::memo(move |_| {
                overlay.with(|o| o.as_ref().map(|o| o.match_key.clone()).unwrap_or_default())
            }),
            panel_flags: crate::state::memo(move |_| {
                overlay.with(|o| o.as_ref().map(PanelFlags::of))
            }),
        };
        split.install(state);
        frame
    }
}

/* ───────────────────────── 渲染层状态 ───────────────────────── */

/// 渲染层自己的状态（不进宿主 VM）。
#[derive(Clone, Copy)]
pub(crate) struct OverlayUi {
    /// 折叠表：键 = `OverlayFoldKey::as_str()` 或 `spare_fold_key(id)`，值 = 已收起。读写用下面的方法
    pub folds: RwSignal<HashMap<String, bool>>,
    /// 热键收起（本局有效；新一局复位在 `hotkey.rs`），下标 = [`PanelName::index`]
    pub hotkey_hidden: RwSignal<[bool; 4]>,
    /// 面板顶栏一键收起正文（本局有效；新一局复位在 `hotkey.rs`），下标 = [`PanelName::index`]
    pub minimized: RwSignal<[bool; 4]>,
    /// 锁定态按住 Alt 的窥视（宿主 `overlay-peek`；壳据此写 `html[data-peek]`）
    pub peek: RwSignal<bool>,
    /// 当前打开的工具弹层（同一时刻至多一个；图例不算，见 [`ToolKind`]）
    pub tool_pop: RwSignal<Option<(PanelName, ToolKind)>>,
    /// 拖拽 / 拉伸进行中（`drag` 经 `layout::set_pointer_op` 写；面板与命中上报读）
    pub pointer_op: RwSignal<Option<PanelName>>,
    /// 由隐到显时的 `.just-shown` 淡入状态，400 ms，由 `phase.rs` 记账，下标为 [`PanelName::index`]。
    pub just_shown: RwSignal<[bool; 4]>,
    /// 竞技场三选一舞台当前指针悬停的候选卡 ID（用于点亮左侧已选套牌列表中的协同牌）。
    pub arena_stage_hover: RwSignal<Option<String>>,
    /// 战场登场序悬停联动实体 ID（双向点亮 `#board-play-order` 圆标与 `.play-order-block` 行）。
    pub bpo_hover_entity: RwSignal<Option<i64>>,
}

/// 查询折叠态：优先使用本键，未登记时回退所属族的基键
/// （`spare:<id>` 回退 `spare`），无对应记录则展开。
pub(crate) fn fold_collapsed(folds: &HashMap<String, bool>, key: &str) -> bool {
    if let Some(v) = folds.get(key) {
        return *v;
    }
    let family = overlay_fold_family(key);
    family != key && folds.get(family).copied().unwrap_or(false)
}

impl OverlayUi {
    /// 初值：固定折叠键均展开，其余状态为空。须在响应式 Owner 下调用。
    pub(crate) fn new() -> Self {
        let folds = OVERLAY_FOLD_KEYS
            .iter()
            .map(|k| (k.as_str().to_owned(), false))
            .collect();
        Self {
            folds: RwSignal::new(folds),
            hotkey_hidden: RwSignal::new([false; 4]),
            minimized: RwSignal::new([false; 4]),
            peek: RwSignal::new(false),
            tool_pop: RwSignal::new(None),
            pointer_op: RwSignal::new(None),
            just_shown: RwSignal::new([false; 4]),
            arena_stage_hover: RwSignal::new(None),
            bpo_hover_entity: RwSignal::new(None),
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

    /// 这块面板是否被热键收起（**订阅**）。卡组面板被收起时整局告警改走对手面板（`opp::OppPanel` 读）；
    /// 全屏竞技场舞台也看 `PanelName::Arena` 这一格（`arena::stage` 读）。
    pub(crate) fn panel_hidden_by_hotkey(self, p: PanelName) -> bool {
        self.hotkey_hidden.with(|h| h[p.index()])
    }

    /// 热键「显隐：某面板」（壳的 `hotkey.rs` 调）。
    pub(crate) fn toggle_hotkey_hidden(self, p: PanelName) {
        self.hotkey_hidden.update(|h| h[p.index()] = !h[p.index()]);
    }

    /// 某面板是否处于顶栏收起态（**订阅**）。
    pub(crate) fn is_minimized(self, p: PanelName) -> bool {
        self.minimized.with(|m| m[p.index()])
    }

    /// 翻转某面板的顶栏收起态。
    pub(crate) fn toggle_minimized(self, p: PanelName) {
        self.minimized.update(|m| m[p.index()] = !m[p.index()]);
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
    /// 这块面板此刻该不该跟帧画内容（**订阅**）：宿主 `OverlayVM` 的结论（[`panel_visible_by`]），不叠热键收起（收起只藏
    /// 根节点）。首帧前恒为假。
    pub(crate) fn panel_live(self, p: PanelName) -> bool {
        let solo = self.solo;
        self.frame.panel_flags.with(|f| panel_live_by(solo, p, *f))
    }

    /// 这块面板当前的显示状态（**订阅**）：[`OverlayCtx::panel_live`] 再叠热键收起；首帧前隐藏。
    /// 热键只在宿主允许面板显示时进一步将其隐藏。
    pub(crate) fn panel_shown(self, p: PanelName) -> bool {
        self.panel_live(p) && !self.ui.panel_hidden_by_hotkey(p)
    }
}

/// [`OverlayCtx::panel_live`] 的纯函数部分：没收到悬浮层 VM（首帧前）时哪块面板都不画。
fn panel_live_by(solo: Option<PanelName>, p: PanelName, flags: Option<PanelFlags>) -> bool {
    flags.is_some_and(|f| panel_visible_by(solo, p, f))
}

thread_local! {
    /// 悬浮层根上下文兜底：动态子视图脱离 `Owner` 链时仍可取回存活的 [`OverlayCtx`]。
    static ROOT_OVERLAY: std::cell::Cell<Option<OverlayCtx>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn register_root_overlay(ctx: OverlayCtx) {
    ROOT_OVERLAY.with(|slot| slot.set(Some(ctx)));
}

/// 取悬浮层上下文（优先读 Leptos 上下文，缺失时回退到根组件登记的存活实例）。
pub(crate) fn use_overlay() -> OverlayCtx {
    use_context::<OverlayCtx>()
        .filter(|ctx| ctx.state.try_with_untracked(|_| ()).is_some())
        .or_else(|| {
            ROOT_OVERLAY.with(|slot| {
                let ctx = slot.get()?;
                if ctx.state.try_with_untracked(|_| ()).is_some() {
                    Some(ctx)
                } else {
                    slot.set(None);
                    None
                }
            })
        })
        .unwrap_or_else(expect_context::<OverlayCtx>)
}

/// `OverlayVM` 里 [`panel_visible_by`] 读的全部五项：四块面板的显隐只随这五项变，面板根 class / 阶段记账
/// 读这份窄记忆（[`OverlayFrame::panel_flags`]），`overlay` 别的字段（留牌建议、阶段标记、对局键……）变了不重跑。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PanelFlags {
    deck: bool,
    opp: bool,
    bg: bool,
    arena_deck: bool,
    solo_bg: bool,
    solo_arena: bool,
}

impl PanelFlags {
    fn of(vm: &OverlayVM) -> Self {
        Self {
            deck: vm.panels.deck,
            opp: vm.panels.opp,
            bg: vm.panels.bg,
            arena_deck: vm.panels.arena_deck,
            solo_bg: vm.solo.bg,
            solo_arena: vm.solo.arena,
        }
    }
}

/// 宿主结论 → 某块面板显不显示（不含热键收起）：
/// - 全屏层：卡组 / 对手 / 战棋看 `panels.<p>`；竞技场待战看 `panels.arenaDeck`。
/// - 独立窗只可能显示所属面板；卡组、对手独立窗的本面板恒显，
///   战棋 / 竞技场窗看 `solo.bg` / `solo.arena`；其余面板留在 DOM 里带 `hidden`。
fn panel_visible_by(solo: Option<PanelName>, p: PanelName, f: PanelFlags) -> bool {
    match solo {
        None => match p {
            PanelName::Deck => f.deck,
            PanelName::Opp => f.opp,
            PanelName::Bg => f.bg,
            PanelName::Arena => f.arena_deck,
        },
        Some(own) if own != p => false,
        Some(_) => match p {
            PanelName::Deck | PanelName::Opp => true,
            PanelName::Bg => f.solo_bg,
            PanelName::Arena => f.solo_arena,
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
/// 返回闭包需 `Send + Sync`，以满足 tachys 响应式属性的 `ReactiveFunction: Send` 要求。
pub(crate) fn panel_root_class(
    p: PanelName,
    extra: &'static str,
) -> impl Fn() -> String + Copy + Send + Sync + 'static {
    let ctx = use_overlay();
    move || {
        let shown = ctx.panel_shown(p);
        let just = ctx.ui.just_shown.with(|j| j[p.index()]);
        let mut cls = root_class(extra, shown, just);
        if shown && ctx.solo.is_none() && ctx.ui.is_minimized(p) {
            cls.push_str(" panel-min");
        }
        cls
    }
}

/// 三块记牌面板标题行共用的锁定 / 解锁状态角标。
#[inline(never)]
pub(crate) fn lock_badges(tr: Tr) -> AnyView {
    view! {
        <button
            type="button"
            class="lock-badge"
            data-bound="1"
            data-i18n-tip="overlay.lockBadge.tip"
            data-i18n-aria="overlay.lockBadge.aria"
            data-tip=tr.t("overlay.lockBadge.tip")
            aria-label=tr.t("overlay.lockBadge.aria")
        >
            <svg class="ic xs" aria-hidden="true">
                <use href="#i-lock"></use>
            </svg>
        </button>
        <span
            class="unlock-badge"
            data-i18n-tip="overlay.unlockedTip"
            data-tip=tr.t("overlay.unlockedTip")
            aria-hidden="true"
        >
            <svg class="ic xs" aria-hidden="true">
                <use href="#i-unlock"></use>
            </svg>
        </span>
    }
    .into_any()
}

/// 面板标题行末端的一键收起 / 展开按钮（独立面板窗不渲染；点击由 `tools.rs` 全局委托统一分派）。
#[component]
#[inline(never)]
pub(crate) fn PanelMinBtn(panel: PanelName) -> AnyView {
    let ctx = use_overlay();
    if ctx.solo.is_some() {
        return ().into_any();
    }
    let tr = ctx.tr;
    let label = move || {
        tr.get(if ctx.ui.is_minimized(panel) {
            "overlay.panelExpand"
        } else {
            "overlay.panelMinimize"
        })
    };
    view! {
        <button
            type="button"
            class="panel-min-btn"
            data-panel-min=panel.as_str()
            aria-expanded=move || if ctx.ui.is_minimized(panel) { "false" } else { "true" }
            aria-label=label
            data-tip=label
        >
            <svg class="ic xs" aria-hidden="true">
                <use href=move || if ctx.ui.is_minimized(panel) { "#i-plus" } else { "#i-minus" }></use>
            </svg>
        </button>
    }
    .into_any()
}

/// 底栏牌库与手牌汇总胶囊 + 可选的一键复制卡组码按钮（我方 / 对手双面板共用单份 DOM 工厂，削减 WASM 体积）。
#[inline(never)]
pub(crate) fn footer_deck_recap(text: String, copy: Option<(&'static str, String)>) -> AnyView {
    let copy_btn = copy.map(|(side, tip)| {
        view! {
            <button
                type="button"
                class="foot-copy-btn"
                data-copy-deck=side
                aria-label=tip.clone()
                data-tip=tip.clone()
                title=tip
            >
                <svg class="ic xs" aria-hidden="true">
                    <use href="#i-copy"></use>
                </svg>
            </button>
        }
    });
    view! {
        <span class="foot-deck-wrap">
            <span class="foot-pill deck">
                <svg class="ic" aria-hidden="true">
                    <use href="#i-deck"></use>
                </svg>
                <span>{text}</span>
            </span>
            {copy_btn}
        </span>
    }
    .into_any()
}

/// 悬浮层卡牌行样式：`row` 基础类，品质卡名使用 `overlay.premiumName` 的 `{name}` /
/// `{quality}`；不加主窗的 `hm-cardrow` 规范类。
pub(crate) fn overlay_row_style() -> CardRowStyle {
    CardRowStyle {
        row_class: Cow::Borrowed("row"),
        extra_class: Cow::Borrowed(""),
        keyboard_focus: true,
        premium_title_key: "overlay.premiumName",
        premium_name_var: "name",
        premium_quality_var: "quality",
    }
}

/// 悬浮层卡牌行样式，`extra_class` 设为 `extra`：基础样式的 `extra_class` 为空，所以效果是行根类名末尾多挂一个 `extra`（如卡组联动行的 `linked`）。
pub(crate) fn row_style(extra: &'static str) -> CardRowStyle {
    CardRowStyle {
        extra_class: Cow::Borrowed(extra),
        ..overlay_row_style()
    }
}

/// 张数标签：`×n`。
pub(crate) fn times(n: i64) -> String {
    format!("×{n}")
}

/// 品质档（1 金色 / 2 钻石 / 3 异画）：越界一律按普通卡，白名单由 `CardRow` 再收一道。
pub(crate) fn premium_u8(premium: Option<i64>) -> u8 {
    premium.and_then(|p| u8::try_from(p).ok()).unwrap_or(0)
}

/// 悬浮层 `OverlayCardRow` 的附加属性：实体编号 `data-entity-id`（用于联动描边匹配行）、定位标记 `(属性名, 值)`（`data-deck-main` / `data-deck-known` / `data-deck-gained` /
/// `data-opp-played` / `data-opp-deck` / `data-opp-package`；没有时值 `None` 即不出属性）、flex `order`（空串 = 不写）、
/// 行级单句提示 `data-tip`、生成牌的候选池锚点 `data-possible-pool`（只有对手面板给；候选本身不进 DOM，联动描边按行
/// 身份回查当前帧）。
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RowExtra {
    pub entity_id: Option<i64>,
    pub hand_position: Option<i64>,
    pub flag: (&'static str, Option<&'static str>),
    pub order: &'static str,
    pub tip: Option<String>,
    pub possible_pool: Option<&'static str>,
}

/// 悬浮层的一行 `OverlayCardRow`（行样式 + [`RowExtra`] 透传到行根）。透传属性是它视图类型的一部分：卡组 / 对手
/// 两块面板的十一种行一律透传**同一组**属性（键在运行时给），建 / 改代码只单态化一份。
pub(crate) fn overlay_card_row(data: CardRowData, style: CardRowStyle, extra: RowExtra) -> AnyView {
    overlay_card_row_at(data, style, extra, None)
}

/// 同 [`overlay_card_row`]，另给 `.pct` 槽的节点引用（卡组主列表：概率格由行组件经它原位写，见 `deck::rows::MainRow`）。
/// 两者是同一个 `OverlayCardRow` 视图类型（不多单态化）。
#[inline(never)]
pub(crate) fn overlay_card_row_at(
    data: CardRowData,
    style: CardRowStyle,
    extra: RowExtra,
    pct_ref: Option<NodeRef<leptos::html::Div>>,
) -> AnyView {
    use leptos::tachys::html::attribute::custom::custom_attribute;
    use leptos::tachys::html::style::style as inline_style;
    let RowExtra {
        entity_id,
        hand_position,
        flag: (flag_key, flag_value),
        order,
        tip,
        possible_pool,
    } = extra;
    let opens_pool = style.keyboard_focus && data.card_id.as_deref().is_some_and(|s| !s.is_empty());
    let attrs = (
        custom_attribute(
            super::synergy::attrs::ENTITY_ID,
            entity_id.map(|n| n.to_string()),
        ),
        custom_attribute(
            super::synergy::attrs::HAND_POSITION,
            hand_position.map(|n| n.to_string()),
        ),
        custom_attribute(flag_key, flag_value),
        custom_attribute(super::synergy::attrs::POSSIBLE_POOL, possible_pool),
        custom_attribute("data-tip", tip),
        custom_attribute("role", opens_pool.then_some("button")),
        custom_attribute("aria-controls", opens_pool.then_some("hm-pool-tooltip")),
        custom_attribute("aria-expanded", opens_pool.then_some("false")),
        inline_style(("order", order)),
    );
    // `style={…}` / `pct_ref={…}` 必须带花括号：`style=style {..attrs}` 会被 rstml 读成结构体字面量 `style { ..attrs }`
    view! { <OverlayCardRow data=data style={style} pct_ref={pct_ref} {..attrs} /> }.into_any()
}

/// 折叠区块头：单一根元素 `<div class=… role="button"
/// tabindex="0" aria-expanded data-focus-key="fold:<key>" style="cursor: pointer">`，首个子节点是箭头
/// `<svg class="ic chev" aria-hidden="true">`：收起用 `#i-chevron-right`，展开用 `#i-chevron-down`，之后插入
/// `children`，调用方不要重复添加 `.chev`。点击、Enter、Space 翻转 `key`，点击停止冒泡。
/// 节点不随折叠重建，可保留焦点。单根元素接受 `attr:` 透传：备牌组的
/// `data-spare-key`、奥秘区头的 `data-tip` 都这样挂——`<FoldHead key=k class="sep sideboard-head" attr:data-spare-key=k2>`。
#[inline(never)]
fn build_fold_head(ui: OverlayUi, key: String, class: &'static str, body: AnyView) -> AnyView {
    let focus_key = format!("fold:{key}");
    let key: Arc<str> = Arc::from(key);
    let collapsed = {
        let key = Arc::clone(&key);
        crate::state::memo(move |_| ui.collapsed(&key))
    };
    let click_key = Arc::clone(&key);
    let on_click = move |ev: web_sys::MouseEvent| {
        ev.stop_propagation();
        ui.toggle(&click_key);
    };
    let on_keydown = move |ev: web_sys::KeyboardEvent| {
        if ev.repeat() {
            return;
        }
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
            {body}
        </div>
    }
    .into_any()
}

#[component]
pub(crate) fn FoldHead(key: String, class: &'static str, children: Children) -> AnyView {
    build_fold_head(use_overlay().ui, key, class, children())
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

    fn panel_visible(solo: Option<PanelName>, p: PanelName, vm: &OverlayVM) -> bool {
        panel_visible_by(solo, p, PanelFlags::of(vm))
    }

    /// 面板显隐的窄记忆只随五个开关变——`overlay` 其余字段变了开关相等（读者不重跑）；任一开关变了就不等
    /// （读者照旧收到通知）。`panel_shown` 读窄记忆、不再读整份 `overlay`。
    #[test]
    fn panel_flags_change_only_with_the_five_switches() {
        let base = vm(OverlayPanelsVM::default(), OverlaySoloVM::default());
        let other = OverlayVM {
            match_key: "另一局".to_owned(),
            ..base.clone()
        };
        assert_ne!(base, other);
        assert_eq!(PanelFlags::of(&base), PanelFlags::of(&other));
        let flips: [fn(&mut OverlayVM); 5] = [
            |v| v.panels.deck = !v.panels.deck,
            |v| v.panels.opp = !v.panels.opp,
            |v| v.panels.bg = !v.panels.bg,
            |v| v.solo.bg = !v.solo.bg,
            |v| v.solo.arena = !v.solo.arena,
        ];
        for flip in flips {
            let mut changed = base.clone();
            flip(&mut changed);
            assert_ne!(PanelFlags::of(&base), PanelFlags::of(&changed));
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

    /// 面板内容的闸门与根节点显隐同一个判定（不叠热键）：没收到悬浮层 VM 时哪块都不画，独立对手窗也一样（根节点此时
    /// 是 `hidden`）；战棋面板在全屏层看 `panels.bg`、独立战棋窗看 `solo.bg`、别的独立窗里不出。
    #[test]
    fn panel_live_needs_the_overlay_vm_and_follows_the_window() {
        for solo in [None].into_iter().chain(PanelName::ALL.map(Some)) {
            for p in PanelName::ALL {
                assert!(!panel_live_by(solo, p, None), "{solo:?} {p:?}");
            }
        }
        let bg_on = Some(PanelFlags::of(&vm(
            OverlayPanelsVM {
                bg: true,
                ..OverlayPanelsVM::default()
            },
            OverlaySoloVM::default(),
        )));
        assert!(panel_live_by(None, PanelName::Bg, bg_on));
        assert!(
            !panel_live_by(Some(PanelName::Deck), PanelName::Bg, bg_on),
            "卡组 / 对手独立窗里不出"
        );
        assert!(
            !panel_live_by(Some(PanelName::Bg), PanelName::Bg, bg_on),
            "独立战棋窗看 solo.bg"
        );
        assert!(panel_live_by(Some(PanelName::Opp), PanelName::Opp, bg_on));
        let solo_on = Some(PanelFlags::of(&vm(
            OverlayPanelsVM::default(),
            OverlaySoloVM {
                bg: true,
                arena: true,
                ..OverlaySoloVM::default()
            },
        )));
        assert!(panel_live_by(Some(PanelName::Bg), PanelName::Bg, solo_on));
        assert!(!panel_live_by(None, PanelName::Bg, solo_on));
        assert!(panel_live_by(
            Some(PanelName::Arena),
            PanelName::Arena,
            solo_on
        ));
        assert!(!panel_live_by(None, PanelName::Arena, solo_on));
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

    /// 动态备牌键未登记时回退 `spare`；固定键缺省展开，已登记的键使用自身值。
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

    /// 相等子树复用上一份值且不通知；变化、出现或消失时才通知。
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

    /// 版本只涨一次时直接克隆、不再比（分段器已比出不等）；涨了不止一次或首次求值照 `memo_step` 比。
    #[test]
    fn split_step_clones_once_without_comparing() {
        CLONES.set(0);
        let (next, changed) = split_step(Some(Some(Sub(1))), Some(&Sub(2)), true);
        assert!(changed);
        assert_eq!(next, Some(Sub(2)));
        assert_eq!(CLONES.get(), 1);
        let (same, changed) = split_step(Some(next), Some(&Sub(2)), false);
        assert!(
            !changed,
            "涨了不止一次（可能又变回去）：照 memo_step 比，相等不通知"
        );
        assert_eq!(same, Some(Sub(2)));
        assert_eq!(CLONES.get(), 1, "相等不克隆");
        let (_, changed) = split_step(None, None::<&Sub>, true);
        assert!(changed, "首次求值总算一次变化（Memo 的初值）");
    }

    static PICKS: AtomicU32 = AtomicU32::new(0);
    static IDLE_PICKS: AtomicU32 = AtomicU32::new(0);
    static PROBE_RUNS: AtomicU32 = AtomicU32::new(0);

    /// 计数的段选择器（只有 `split_memo_follows_only_its_own_segment` 用）。
    fn counted_counters(s: &OverlayState) -> Option<&CountersLite> {
        PICKS.fetch_add(1, Ordering::Relaxed);
        s.counters.as_ref()
    }

    fn counted_effects(s: &OverlayState) -> Option<&EffectsVM> {
        IDLE_PICKS.fetch_add(1, Ordering::Relaxed);
        s.effects.as_ref()
    }

    fn frame_with(seq: i64, mana: Option<i64>) -> Option<Arc<OverlayState>> {
        Some(Arc::new(OverlayState {
            seq,
            counters: mana.map(|m| CountersLite {
                my_max_resources: m,
                opp_max_resources: 0,
            }),
            ..OverlayState::default()
        }))
    }

    /// 段记忆只跟自己的段版本——段没变不重算、不通知下游；变一次只取一次、克隆、通知；中间没人读、变了又
    /// 变回去照 `memo_step` 比、不通知；没人读过的段分段器不比；同一个 `Arc` 重写不比。
    #[test]
    fn split_memo_follows_only_its_own_segment() {
        let owner = Owner::new();
        owner.with(|| {
            let state: FrameSignal<OverlayState> = RwSignal::new(None);
            let mut split = FrameSplit::default();
            let mana = split.subtree(state, counted_counters);
            let _idle = split.subtree(state, counted_effects);
            split.install(state);
            let probe = crate::state::memo(move |_| {
                PROBE_RUNS.fetch_add(1, Ordering::Relaxed);
                mana.with(|c| c.as_ref().map(|c| c.my_max_resources))
            });
            let picks = || PICKS.load(Ordering::Relaxed);
            let runs = || PROBE_RUNS.load(Ordering::Relaxed);

            assert_eq!(probe.get(), None);
            assert_eq!(
                (picks(), runs()),
                (0, 1),
                "首帧前：段记忆求值一次（无帧不取）"
            );

            state.set(frame_with(1, None));
            assert_eq!(picks(), 1, "分段器比一次（上一帧缺，只取本帧一侧）");
            assert_eq!(probe.get(), None);
            assert_eq!(
                (picks(), runs()),
                (1, 1),
                "段仍为 None：段记忆不重算、不通知"
            );

            state.set(frame_with(2, Some(5)));
            assert_eq!(picks(), 3);
            assert_eq!(probe.get(), Some(5));
            assert_eq!(
                (picks(), runs()),
                (4, 2),
                "变一次：段记忆只取一次、克隆、通知"
            );

            state.set(frame_with(3, Some(5)));
            assert_eq!(probe.get(), Some(5));
            assert_eq!((picks(), runs()), (6, 2), "同内容新帧：只有分段器比");

            state.set(frame_with(4, Some(6)));
            state.set(frame_with(5, Some(5)));
            assert_eq!(picks(), 10);
            assert_eq!(probe.get(), Some(5));
            assert_eq!(
                (picks(), runs()),
                (11, 2),
                "没人读时变了又变回去：照 memo_step 比，相等不通知"
            );

            state.set(state.get_untracked());
            assert_eq!(picks(), 11, "同一个 Arc 重写不比");
            assert_eq!(
                IDLE_PICKS.load(Ordering::Relaxed),
                0,
                "没人读过的段分段器不比"
            );
        });
    }

    /// 验证 `.track()` 订阅：生产侧只订阅 `frame.seq`，不读取其值（落位轮次 / 协同重涂 / 主播遮罩 / 工具栏 /
    /// 如协同描边）。经 `track_value` 订阅的 Effect 每来一帧都重跑；只 `track()` 的一帧也跟不上。
    #[test]
    fn frame_seq_subscribers_follow_every_frame() {
        static FOLLOW: AtomicU32 = AtomicU32::new(0);
        static TRACK_ONLY: AtomicU32 = AtomicU32::new(0);
        let owner = Owner::new();
        owner.with(|| {
            let state: FrameSignal<OverlayState> = RwSignal::new(None);
            let frame = OverlayFrame::new(state);
            // 用 Memo 拉取计次；在 ImmediateEffect 中首次读 Memo 会同步重入，因此不用该方式驱动此探针。
            let follow = crate::state::memo(move |_| {
                crate::state::track_value(&frame.seq);
                FOLLOW.fetch_add(1, Ordering::Relaxed);
            });
            let other = OverlayFrame::new(state);
            let track_only = crate::state::memo(move |_| {
                other.seq.track();
                TRACK_ONLY.fetch_add(1, Ordering::Relaxed);
            });
            let pull = || {
                follow.get();
                track_only.get();
            };
            pull();
            for seq in 1..=3 {
                state.set(frame_with(seq, Some(5)));
                pull();
            }
            assert_eq!(FOLLOW.load(Ordering::Relaxed), 4, "首跑 + 3 帧");
            assert_eq!(
                TRACK_ONLY.load(Ordering::Relaxed),
                1,
                "只 track()：一帧也跟不上"
            );
        });
    }

    /// `OverlayFrame` 的段记忆不订阅整帧信号——只换 `seq`、其余段内容不变时，读 `counters` / `lang` /
    /// `badges` 的下游不重算（`seq` 自己照常跟帧）；哪一段变了，下游跟着更新一次。分段器在段全部登记完之后才装上，由
    /// `FrameSplit::install(self)` 消费 `self` 保证（之后再登记编不过）；段记忆的取 / 比 / 通知口径由
    /// `split_memo_follows_only_its_own_segment` 锁。
    #[test]
    fn frame_memos_do_not_subscribe_to_the_whole_frame() {
        static RUNS: AtomicU32 = AtomicU32::new(0);
        let owner = Owner::new();
        owner.with(|| {
            let state: FrameSignal<OverlayState> = RwSignal::new(None);
            let frame = OverlayFrame::new(state);
            let (counters, lang, badges) = (frame.counters, frame.lang, frame.badges);
            let probe = crate::state::memo(move |_| {
                RUNS.fetch_add(1, Ordering::Relaxed);
                (
                    counters.with(|c| c.as_ref().map(|c| c.my_max_resources)),
                    lang.get(),
                    badges.with(Vec::len),
                )
            });
            let runs = || RUNS.load(Ordering::Relaxed);

            state.set(frame_with(1, Some(5)));
            assert_eq!(probe.get(), (Some(5), String::new(), 0));
            let base = runs();

            state.set(frame_with(2, Some(5)));
            assert_eq!(frame.seq.get(), 2, "seq 跟整帧");
            assert_eq!(probe.get(), (Some(5), String::new(), 0));
            assert_eq!(runs(), base, "只换 seq：段记忆不通知下游");

            state.set(frame_with(3, Some(6)));
            assert_eq!(probe.get(), (Some(6), String::new(), 0));
            assert_eq!(runs(), base + 1, "counters 段变了：通知一次");

            state.set(Some(Arc::new(OverlayState {
                lang: "en".to_owned(),
                ..(*frame_with(4, Some(6)).expect("有帧")).clone()
            })));
            assert_eq!(probe.get(), (Some(6), "en".to_owned(), 0));
            assert_eq!(runs(), base + 2, "lang 段变了：通知一次");
        });
    }

    #[test]
    fn overlay_row_style_is_the_ts_overlay_style() {
        let s = overlay_row_style();
        assert_eq!(s.row_class, "row");
        assert_eq!(s.extra_class, "");
        assert!(s.keyboard_focus);
        assert_eq!(s.premium_title_key, "overlay.premiumName");
        assert_eq!(
            (s.premium_name_var, s.premium_quality_var),
            ("name", "quality")
        );
        let linked = row_style("linked");
        assert_eq!(linked.extra_class, "linked");
        assert_eq!(
            CardRowStyle {
                extra_class: Cow::Borrowed(""),
                ..linked
            },
            s,
            "除追加类外同悬浮层行样式"
        );
    }

    #[test]
    fn row_formatters() {
        assert_eq!(times(3), "×3");
        assert_eq!(premium_u8(Some(2)), 2);
        assert_eq!(premium_u8(Some(-1)), 0);
        assert_eq!(premium_u8(Some(300)), 0);
        assert_eq!(premium_u8(None), 0);
    }
}
