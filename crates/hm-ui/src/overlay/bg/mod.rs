//! O-05 战棋面板（WASM 批 5，包 w5-bg）：`#bg-panel` 整块，全屏悬浮层与独立战棋窗（`?panel=bg`）共用一份 DOM。
//!
//! 平移 TS `overlayBg.ts` + `overlayBg/{main,pool,combat,session,pins,state}.ts`（约 1 450 行）。判定与拼句全在宿主：
//! `AppState.bgPanel`（[`BgPanelVM`]，`hm_core::bg::panel` 产出），本模块只读它与原样数据（`bg` 英雄 / 阵容 / 异常 / 饰品、
//! `bgPool` 随从池档位与「余 n」）画 DOM，按下标或 cardId 对齐，不在前端重算宿主口径。渲染层自己的只有：
//! - 视图状态（[`BgView`]：随从池折叠 / 等级手风琴 / 种族筛选 / 「上次战斗」折叠，同 TS 的模块级变量，面板生命期内保留、跨局不复位）；
//! - 悬停延时（英雄行交手阵容 150 ms 的 `.linger`）；
//! - 头部胶囊放不下时按保留优先级摘除（TS `renderSubChips`，只能前端量宽）；
//! - 今日战棋键值表「键」的模板裁剪（契约注明留在渲染层）。
//!
//! 子模块：`env`（环境区 + 生命曲线）、`offer`（选人候选 + 饰品 / 黑暗赠礼候选）、`heroes`（等待卡 + 英雄列表 + 交手阵容）、
//! `combat`（「上次战斗」）、`session`（今日战棋一行）、`pool`（随从池）、`pins`（置顶命令 `bg-pin` 与置顶操作条）、
//! `tiles`（随从池行卡图懒加载）。
//!
//! 更新粒度（WASM-BRIEF-w4 §5.5）：每块内容各有自己的 `Memo`（内容不变不通知），结构（行集合）与行内数值分开——
//! 金币每次变只改 `#bg-sub` 金币胶囊的一个文本节点、血线只改两条 `points` 与图例文本、英雄血量只改各行 `.hp`，
//! 不再像 TS 那样按指纹整建 `#bg-main`（因此也不再需要 TS 的 `restoreScrollTop`：节点不整块换新，滚动位置不被钳回 0）。
//! 面板根节点的 `style` 归落位引擎（`bind_panel`），本模块不写。

mod combat;
mod env;
mod heroes;
mod offer;
mod pins;
mod pool;
mod session;
mod tiles;

use std::time::Duration;

use hm_contract::bg_panel::{BgHeroRowVM, BgKvTipVM, BgPanelVM, BgSubChipKind};
use hm_contract::overlay::OverlayVM;
use hm_contract::types::{BgBoardCardVM, UiText};
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use super::ctx::{panel_root_class, use_overlay, OverlayCtx, PanelName};
use super::deck::AlertLine;
use super::layout::{bind_panel, settled_epoch, track_settled};
use super::tools::{PanelToolPops, PanelTools};
use crate::components::card_row::CardRowData;
use crate::i18n::Tr;
use crate::overlay::frame::{OvlBg as BgVM, OvlBgHero as BgHeroVM};

/// 英雄行移出后交手阵容的宽限（TS `overlayBg/main.ts` 的 150 ms `.linger`）。
const LINGER: Duration = Duration::from_millis(150);

/// 渲染层自己的视图状态（TS 各模块的模块级变量）：建在面板组件体里，面板显隐 / 换局都不复位（同 TS）。
#[derive(Clone, Copy)]
struct BgView {
    /// 随从池区块收起（TS `bgPoolCollapsed`，缺省收起）
    pool_collapsed: RwSignal<bool>,
    /// 随从池已展开的酒馆等级（TS `bgPoolOpenTiers`，缺省全收起）
    open_tiers: RwSignal<Vec<i64>>,
    /// 随从池种族筛选的原始选择（TS `bgPoolRaceFilter`：`None` / `ALL` = 全部；生效值经 `bg_pool_effective_race`）
    race: RwSignal<Option<String>>,
    /// 「上次战斗」收起（TS `bgCombatCollapsed`，缺省收起）
    combat_collapsed: RwSignal<bool>,
}

/// 战棋面板（TS `renderBgPanel`）：整块 `#bg-panel`，静态骨架同 `overlay.html` 2407–2492 行。
///
/// `solo` = 本窗口是独立战棋窗。内容只在面板该出时渲染（TS 不在显示时根本不调 `renderBgPanel`）：全屏层看
/// `overlay.panels.bg`、独立战棋窗看 `overlay.solo.bg`、别的独立面板窗里恒不出；根节点 class（含显隐与热键收起）一律
/// 交给 [`panel_root_class`]。
#[component]
pub(crate) fn BgPanel(solo: bool) -> AnyView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let root = NodeRef::<leptos::html::Div>::new();
    bind_panel(PanelName::Bg, root, false);
    let other_solo = ctx.solo.is_some() && !solo;
    let show = Memo::new(move |_| {
        ctx.frame
            .overlay
            .with(|ov| panel_shown(solo, other_solo, ov.as_ref()))
            && ctx.frame.bg_panel.with(Option::is_some)
    });
    let st = BgView {
        pool_collapsed: RwSignal::new(true),
        open_tiers: RwSignal::new(Vec::new()),
        race: RwSignal::new(None),
        combat_collapsed: RwSignal::new(true),
    };
    // 告警行（TS `renderBgAlert`，IR-F-07）：三条已由宿主排好，形状同卡组面板告警行。用 Memo（审计 R-8）：
    // 每帧金币 / 血量变了告警没变时等值不通知，`AlertLine` 不再每帧克隆一份再比
    let alerts = Memo::new(move |_| {
        if !show.get() {
            return Vec::new();
        }
        ctx.frame.bg_panel.with(|p| {
            p.as_ref()
                .and_then(|p| p.alerts.clone())
                .unwrap_or_default()
        })
    });
    view! {
        <div id="bg-panel" class=panel_root_class(PanelName::Bg, "") node_ref=root>
            <div class="panel-header">
                <div class="panel-title-row">
                    <span class="panel-title" id="bg-title">
                        {move || show.get().then(|| tr.get("overlay.bgTitle"))}
                    </span>
                    {lock_badges(tr)}
                </div>
                <div class="panel-sub-row">
                    <SubChips show=show/>
                    <PanelTools panel=PanelName::Bg/>
                </div>
            </div>
            <PanelToolPops panel=PanelName::Bg/>
            <AlertLine id="bg-alert" alerts=alerts/>
            <div class="panel-body" id="bg-body">
                <session::SessionLine show=show/>
                <div id="bg-main">{move || show.get().then(|| main_view(st))}</div>
                <div id="bg-pool-host">
                    {move || show.get().then(|| view! { <pool::PoolHost st=st/> })}
                </div>
            </div>
            <div class="resize-grip" aria-hidden="true">
                <svg class="ic xs" aria-hidden="true">
                    <use href="#i-resize"></use>
                </svg>
            </div>
        </div>
    }
    .into_any()
}

/// `#bg-main` 的各块，顺序同 TS `renderBgMain`：环境区 → 生命曲线 → 选人候选 → 饰品 / 黑暗赠礼 → 等待卡 / 英雄列表 → 上次战斗。
fn main_view(st: BgView) -> impl IntoView {
    view! {
        <env::EnvRow/>
        <env::HpCurveRow/>
        <offer::HeroPicks/>
        <offer::OfferBlock/>
        <heroes::HeroList/>
        <combat::CombatBlock st=st/>
    }
}

/// 面板该不该出（内容渲染的闸门；根节点显隐另由 [`panel_root_class`] 管）。
fn panel_shown(solo: bool, other_solo: bool, ov: Option<&OverlayVM>) -> bool {
    ov.is_some_and(|ov| {
        if solo {
            ov.solo.bg
        } else {
            !other_solo && ov.panels.bg
        }
    })
}

/// 标题行的两枚锁角标（`overlay.html` 静态节点；点击由工具条的全局委托接管）。`data-i18n-*` 照写，最终属性值随字典更新。
fn lock_badges(tr: Tr) -> impl IntoView {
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
            aria-hidden="true"
            data-tip=tr.t("overlay.unlockedTip")
        >
            <svg class="ic xs" aria-hidden="true">
                <use href="#i-unlock"></use>
            </svg>
        </span>
    }
}

/* ───────────────────────── 头部胶囊（TS `renderBgSub`） ───────────────────────── */

/// 一枚已取词的头部胶囊。
#[derive(Clone, Debug, PartialEq, Eq)]
struct SubChip {
    kind: BgSubChipKind,
    prio: i64,
    text: String,
}

/// 胶囊的 class（TS `sub-chip ${cls}`）。
const fn sub_chip_class(kind: BgSubChipKind) -> &'static str {
    match kind {
        BgSubChipKind::Turn => "sub-chip bg-sub-turn",
        BgSubChipKind::Tier => "sub-chip bg-sub-tier",
        BgSubChipKind::Gold => "sub-chip bg-sub-gold",
        BgSubChipKind::Deity => "sub-chip bg-sub-deity",
    }
}

/// 放不下时的摘除（TS `renderSubChips`）：按保留优先级从小到大（同优先级保持页面顺序，JS 稳定排序）摘掉前 `dropped` 枚，
/// 余下的按页面顺序返回（种类 + 优先级）。
fn sub_visible(chips: &[SubChip], dropped: usize) -> Vec<(BgSubChipKind, i64)> {
    let mut order: Vec<_> = chips.iter().enumerate().map(|(i, c)| (c.prio, i)).collect();
    crate::pages::sort_pairs_by_key(&mut order);
    let gone: Vec<usize> = order.into_iter().take(dropped).map(|(_, i)| i).collect();
    chips
        .iter()
        .enumerate()
        .filter(|(i, _)| !gone.contains(i))
        .map(|(_, c)| (c.kind, c.prio))
        .collect()
}

/// `#bg-sub`：回合 · 酒馆 · 金币三枚胶囊（宿主给好文案与优先级），金币胶囊挂说明（金币 · 下回合 · 血宝石）。
///
/// 结构（哪几枚）与文本分开：金币一变只改金币胶囊的文本节点。溢出摘除照 TS 一次摘够——量宽要等 DOM 更新完，放在
/// `request_animation_frame` 里量，同一帧里逐枚量完再记摘除数（[`fit_sub_chips`]，审计 C-06）；摘除数按胶囊文案记账，
/// 文案一变从 0 重来（同 TS 每次重写后重量）。
#[component]
fn SubChips(show: Memo<bool>) -> impl IntoView {
    let ctx = use_overlay();
    let chips = Memo::new(move |_| {
        if !show.get() {
            return Vec::new();
        }
        ctx.frame.bg_panel.with(|p| {
            p.as_ref()
                .map(|p| {
                    p.sub
                        .iter()
                        .map(|c| SubChip {
                            kind: c.kind,
                            prio: c.prio,
                            text: ui(ctx, &c.text),
                        })
                        .filter(|c| !c.text.is_empty())
                        .collect()
                })
                .unwrap_or_default()
        })
    });
    let gold_tip = Memo::new(move |_| {
        if !show.get() {
            return None;
        }
        ctx.frame
            .bg_panel
            .with(|p| {
                p.as_ref()
                    .and_then(|p| p.gold_tip.as_ref())
                    .map(|t| ui(ctx, t))
            })
            .filter(|t| !t.is_empty())
    });
    let dropped = RwSignal::new((Vec::<SubChip>::new(), 0_usize));
    let visible = Memo::new(move |_| chips.with(|c| dropped.with(|d| sub_shown(c, d))));
    let host = NodeRef::<leptos::html::Span>::new();
    // 文案变了（哪怕留下的仍是那几枚）也要重量：金币从一位数变两位数就可能放不下（TS 每次重写后都量）。样式环境换代
    // （样式表落定、换语言换字体栈、强制配色开关，`layout::restyle`）同样重量，且旧摘除数作废（NEW-r15a-ovl-perf-1-02）
    Effect::new(move |seen: Option<u32>| {
        chips.track();
        visible.track();
        track_settled();
        let now = settled_epoch();
        if stale_drops(seen, now, dropped.with_untracked(|d| d.1)) {
            dropped.set((Vec::new(), 0));
        }
        request_animation_frame(move || fit_sub_chips(host, chips, dropped));
        now
    });
    let chip_text = move |kind: BgSubChipKind| {
        chips.with(|c| {
            c.iter()
                .find(|x| x.kind == kind)
                .map(|x| x.text.clone())
                .unwrap_or_default()
        })
    };
    view! {
        <span class="panel-sub" id="bg-sub" node_ref=host>
            {move || {
                visible
                    .get()
                    .into_iter()
                    .map(|(kind, prio)| {
                        let tip = move || {
                            if kind == BgSubChipKind::Gold { gold_tip.get() } else { None }
                        };
                        view! {
                            <span
                                class=sub_chip_class(kind)
                                data-prio=prio.to_string()
                                data-tip=tip
                                title=tip
                            >
                                {move || chip_text(kind)}
                            </span>
                        }
                            .into_any()
                    })
                    .collect_view()
            }}
        </span>
    }
}

/// 屏上胶囊再摘的顺序（`shown` 的下标 = `#bg-sub` 子元素顺序）：按保留优先级从小到大，同优先级保持页面顺序。
/// 摘掉其中前 k 枚与 [`sub_visible`] 摘除数加 k 的结果一致（原生单测对拍）。
fn drop_order(shown: &[(BgSubChipKind, i64)]) -> Vec<usize> {
    let mut order: Vec<_> = shown.iter().enumerate().map(|(i, c)| (c.1, i)).collect();
    crate::pages::sort_pairs_by_key(&mut order);
    order.into_iter().map(|(_, i)| i).collect()
}

/// 屏上留下的胶囊：摘除数按胶囊文案记账（`(那一组胶囊, 摘除数)`），胶囊换了一组从 0 算（同 TS 每次重写后重量）。
fn sub_shown(chips: &[SubChip], (key, n): &(Vec<SubChip>, usize)) -> Vec<(BgSubChipKind, i64)> {
    sub_visible(chips, if key.as_slice() == chips { *n } else { 0 })
}

/// 样式纪元换了（`seen` = 上一轮看到的纪元，首轮为空）且记着摘除数时，摘除数作废、从全画重量（纯函数）：旧账是按旧
/// 样式量的（样式表落定前的 UA 缺省样式、换语言前的字体栈），而 [`fit_round`] 同一组胶囊只摘不补，按旧样式多摘的
/// 不会自己放回来。
fn stale_drops(seen: Option<u32>, now: u32, dropped: usize) -> bool {
    dropped > 0 && seen.is_some_and(|e| e != now)
}

/// 量 `#bg-sub` 并一次摘够（TS `renderSubChips`：同步循环里按保留优先级逐枚摘、每摘一枚重量 `scrollWidth > clientWidth`）。
///
/// 胶囊节点归 leptos 管，这里不删节点：同一个动画帧里把要摘的逐枚临时 `display:none` 再量，量完复原、一次记下摘除数；
/// 记账引起的重绘在微任务里落地、赶在这一帧绘制之前（审计 C-06：此前每个 rAF 只多摘一枚，要摘 ≥2 枚时多出 1–2 帧溢出态）。
/// 量不到宽度（面板隐藏）时全留给 CSS 裁切；屏上节点数与模型对不上（重绘还没落地）时不量，等下一次。
///
/// 回声不量（r15 s3）：本函数记了摘除数 → `visible` 变 → Effect 又排一轮。这一轮若胶囊仍是记账的那一组，屏上正是刚才
/// 量到「放得下」的状态（临时 `display:none` 与 leptos 摘掉节点是同一个布局，[`drop_order`] 与 [`sub_visible`] 对拍），
/// 再读宽必然放得下，跳过；只跳紧接着的那一轮，胶囊变了（键对不上）或之后别的触发照量。
fn fit_sub_chips(
    host: NodeRef<leptos::html::Span>,
    chips: Memo<Vec<SubChip>>,
    dropped: RwSignal<(Vec<SubChip>, usize)>,
) {
    thread_local! {
        /// 上一轮刚记过摘除数（下一轮是它引起的回声）
        static ECHO: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    let armed = ECHO.replace(false);
    let Some(Some(el)) = host.try_get_untracked() else {
        return;
    };
    let overflows = || {
        let width = el.client_width();
        width > 0 && el.scroll_width() > width
    };
    let children = || {
        let mut nodes = Vec::new();
        let mut next = el.first_element_child();
        while let Some(node) = next {
            next = node.next_element_sibling();
            nodes.push(node);
        }
        nodes
    };
    let mut hidden: Vec<web_sys::HtmlElement> = Vec::new();
    let hide = |node: &web_sys::Element| {
        let Some(node) = node.dyn_ref::<web_sys::HtmlElement>() else {
            return false;
        };
        if web_sys::HtmlElement::style(node)
            .set_property("display", "none")
            .is_err()
        {
            return false;
        }
        hidden.push(node.clone());
        true
    };
    let record = chips
        .try_with_untracked(|c| {
            dropped
                .try_with_untracked(|d| {
                    fit_round(armed, c, d, overflows, children, hide).map(|n| (c.to_vec(), n))
                })
                .flatten()
        })
        .flatten();
    for node in hidden {
        // 胶囊本来没有行内样式：整条摘掉，不留空 `style=""`
        let _restored = node.remove_attribute("style");
    }
    if let Some(next) = record {
        ECHO.set(true);
        dropped.set(next);
    }
}

/// [`fit_sub_chips`] 的一轮（量宽 / 取节点 / 临时隐藏注入，原生单测直接驱动）：`armed` = 上一轮刚记过账。
///
/// 回声（`armed` 且胶囊仍是记账的那一组）不读宽、回 `None`；放得下、已全摘、屏上节点数与模型对不上也回 `None`。
/// 否则同一轮里按 [`drop_order`] 逐枚 `hide`、每摘一枚重量，放得下或 `hide` 失败即停；摘了 ≥1 枚回
/// `Some(新摘除数)`，调用方据此**一次**记账（复原临时样式、置回声标记都在调用方）。
fn fit_round<N>(
    armed: bool,
    chips: &[SubChip],
    (key, n): &(Vec<SubChip>, usize),
    mut overflows: impl FnMut() -> bool,
    nodes: impl FnOnce() -> Vec<N>,
    mut hide: impl FnMut(&N) -> bool,
) -> Option<usize> {
    let same = key.as_slice() == chips;
    if armed && *n > 0 && same {
        return None;
    }
    if !overflows() {
        return None;
    }
    let base = if same { *n } else { 0 };
    if base >= chips.len() {
        return None;
    }
    let shown = sub_visible(chips, base);
    let nodes = nodes();
    if nodes.len() != shown.len() {
        return None;
    }
    let mut extra = 0;
    for i in drop_order(&shown) {
        if !overflows() {
            break;
        }
        let Some(node) = nodes.get(i) else {
            break;
        };
        if !hide(node) {
            break;
        }
        extra += 1;
    }
    (extra > 0).then_some(base + extra)
}

/* ───────────────────────── 共用小件 ───────────────────────── */

/// 渲染一段宿主文案（[`crate::ui_text::render`]；在响应式闭包里调用即订阅字典）。语言只给本地化数值用，不订阅。
fn ui(ctx: OverlayCtx, text: &UiText) -> String {
    ctx.frame
        .lang
        .with_untracked(|lang| crate::ui_text::render(ctx.tr, text, lang))
}

/// 非空串（TS `setTip(el, '')` 等于摘掉属性）。
fn opt(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

/// 一个节点上的 tooltip 属性（TS `ui/tip.ts` 的 `setTip` / `setTipKv` 写的四个属性）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Tip {
    /// `data-tip`
    tip: Option<String>,
    /// `data-tip-kv`
    kv: Option<String>,
    /// `data-tip-title`
    kv_title: Option<String>,
    /// 原生 `title`
    title: Option<String>,
}

impl Tip {
    /// `setTip(el, text)`：`data-tip` + `title`；空串不写。
    fn text(text: String) -> Self {
        match opt(text) {
            Some(t) => Self {
                tip: Some(t.clone()),
                title: Some(t),
                ..Self::default()
            },
            None => Self::default(),
        }
    }

    /// `setTipKv(el, rows, title)`：`data-tip-kv` JSON + `data-tip-title`（标题非空时）+ 降级 `title`（逐行「键 值」）；空表不写。
    fn kv(rows: &[(String, String)], title: &str) -> Self {
        match crate::pages::tip_kv_attrs(rows) {
            Some((json, native)) => Self {
                tip: None,
                kv: Some(json),
                kv_title: opt(title.to_owned()),
                title: Some(native),
            },
            None => Self::default(),
        }
    }

    /// 同一节点先 `setTip` 再 `setTipKv`：后者写了的属性覆盖前者。
    fn then(self, later: Self) -> Self {
        Self {
            tip: later.tip.or(self.tip),
            kv: later.kv.or(self.kv),
            kv_title: later.kv_title.or(self.kv_title),
            title: later.title.or(self.title),
        }
    }
}

/// 宿主键值提示 [`BgKvTipVM`]：有行 = `setTipKv(el, rows, title)`，没行 = `setTip(el, title)`。
fn kv_tip(ctx: OverlayCtx, vm: &BgKvTipVM) -> Tip {
    let title = ui(ctx, &vm.title);
    if vm.rows.is_empty() {
        return Tip::text(title);
    }
    let rows: Vec<(String, String)> = vm
        .rows
        .iter()
        .map(|r| (ui(ctx, &r.key), ui(ctx, &r.value)))
        .collect();
    Tip::kv(&rows, &title)
}

/// 折叠箭头（§0.1 #4：SVG 图标，不用 ▸ / ▾ 字符）。
const fn chev_href(collapsed: bool) -> &'static str {
    if collapsed {
        "#i-chevron-right"
    } else {
        "#i-chevron-down"
    }
}

/// 按下态（`aria-pressed`）。
const fn pressed(on: bool) -> &'static str {
    if on {
        "true"
    } else {
        "false"
    }
}

/// TS `makeKeyboardClickable` 的键盘半边：Enter / Space 等于点击（`el.click()`，走同一个点击处理）。
fn key_activate(ev: web_sys::KeyboardEvent) {
    let key = ev.key();
    if key != "Enter" && key != " " {
        return;
    }
    ev.prevent_default();
    if let Some(el) = ev
        .current_target()
        .and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok())
    {
        el.click();
    }
}

/// 可点的折叠头（随从池头 / 等级头 / 「上次战斗」头，W-1 一份实现）：`.sep …` + 折叠箭头 + 标签；内联 `cursor:pointer`、
/// `tabindex=0`、`role=button` 同 TS（`head.style.cursor` + `makeKeyboardClickable`）。点击翻转本地视图状态并止住冒泡（同 TS）。
fn toggle_head(
    class: &'static str,
    collapsed: Signal<bool>,
    toggle: Box<dyn Fn()>,
    label: AnyView,
) -> impl IntoView {
    view! {
        <div
            class=class
            style:cursor="pointer"
            tabindex="0"
            role="button"
            on:click=move |ev: web_sys::MouseEvent| {
                ev.stop_propagation();
                toggle();
            }
            on:keydown=key_activate
        >
            <svg class="ic chev" aria-hidden="true">
                <use href=move || chev_href(collapsed.get())></use>
            </svg>
            {label}
        </div>
    }
}

/// 阵容里的一张（`.row` 卡牌行的数据：交手阵容 `right` 为空，「上次战斗」是身材）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct BoardCard {
    cost: i64,
    name: String,
    card_id: String,
    right: String,
}

impl BoardCard {
    /// 交手阵容行（TS `mkRow({cost, name, right: '', cardId})`）。
    fn plain(c: &BgBoardCardVM) -> Self {
        Self {
            cost: c.cost,
            name: c.name.clone(),
            card_id: c.card_id.clone(),
            right: String::new(),
        }
    }

    /// 「上次战斗」列里的行：右侧是身材（TS `bgCombatAtkHp`）。
    fn with_stats(c: &BgBoardCardVM) -> Self {
        Self {
            right: atk_hp(c.atk, c.health),
            ..Self::plain(c)
        }
    }

    /// 悬浮层卡牌行数据（`CardRow` + `overlay_row_style()`）。
    fn row_data(self) -> CardRowData {
        CardRowData {
            cost: i32::try_from(self.cost).unwrap_or_default(),
            name: self.name,
            right: self.right,
            card_id: Some(self.card_id),
            ..CardRowData::default()
        }
    }
}

/// 身材「攻/血」（TS `bgCombatAtkHp`）：两项都有才写，否则空串。原样拼数字，不是宿主口径。
fn atk_hp(atk: Option<i64>, health: Option<i64>) -> String {
    match (atk, health) {
        (Some(a), Some(h)) => format!("{a}/{h}"),
        _ => String::new(),
    }
}

/* ───────────────────────── 子树记忆 ───────────────────────── */

/// 战棋面板 VM 的一部分（没有 VM 时取缺省）。内容不变不通知。
fn panel_memo<T>(ctx: OverlayCtx, f: impl Fn(&BgPanelVM) -> T + Send + Sync + 'static) -> Memo<T>
where
    T: Default + PartialEq + Send + Sync + 'static,
{
    Memo::new(move |_| {
        ctx.frame
            .bg_panel
            .with(|p| p.as_ref().map(&f).unwrap_or_default())
    })
}

/// 原样战棋数据 `bg` 的一部分（没有时取缺省）。
fn bg_memo<T>(ctx: OverlayCtx, f: impl Fn(&BgVM) -> T + Send + Sync + 'static) -> Memo<T>
where
    T: Default + PartialEq + Send + Sync + 'static,
{
    Memo::new(move |_| {
        ctx.frame
            .bg
            .with(|b| b.as_ref().map(&f).unwrap_or_default())
    })
}

/// 一行英雄的宿主数据：原样行 `bg.heroes[ix]` + 派生行 `bgPanel.heroes[ix]`（逐下标对齐）。
type HeroSrc = (BgHeroVM, BgHeroRowVM);

/// 英雄行与交手阵容各读本行的哪一半（r15-ovl-perf-s2）：[`hero_src`] 只比较、只克隆这一半，另一半留缺省。改前两块都
/// 每帧整份比较两份行（含阵容快照里的全部卡牌），不带阵容的行也照比。两半合起来正好是两份行的全部字段（用例锁）。
#[derive(Clone, Copy, Debug, PartialEq)]
enum HeroPart {
    /// 英雄行（身份 / 名次 / 等级 / 血量 / 场均 / 饰品）：不含阵容
    Row,
    /// 交手阵容（`bg.heroes[i].boards` / `lastBoard` + `bgPanel.heroes[i].board`）
    Board,
}

/// 上一份的这一半与本帧相同（借用上比较，不克隆）。本帧两份行穷尽解构（不带 `..`）：两份行加了字段这里编不过，逼着
/// 决定新字段归哪一半、并写进比较（NEW-r15a-ovl-perf-1-05；[`take_part`] 同）。
fn same_part(part: HeroPart, (ph, pr): &HeroSrc, h: &BgHeroVM, r: &BgHeroRowVM) -> bool {
    let BgHeroVM {
        hero_card_id,
        name,
        tech_level,
        place,
        is_mine,
        is_next_opponent,
        last_board,
        boards,
        is_teammate,
    } = h;
    let BgHeroRowVM {
        hero_card_id: row_hero_card_id,
        place: row_place,
        hp_text,
        hp_low,
        tier,
        cloud,
        trinkets,
        board,
    } = r;
    match part {
        HeroPart::Row => {
            ph.hero_card_id == *hero_card_id
                && ph.name == *name
                && ph.tech_level == *tech_level
                && ph.place == *place
                && ph.is_mine == *is_mine
                && ph.is_next_opponent == *is_next_opponent
                && ph.is_teammate == *is_teammate
                && pr.hero_card_id == *row_hero_card_id
                && pr.place == *row_place
                && pr.hp_text == *hp_text
                && pr.hp_low == *hp_low
                && pr.tier == *tier
                && pr.cloud == *cloud
                && pr.trinkets == *trinkets
        }
        HeroPart::Board => {
            ph.boards == *boards && ph.last_board == *last_board && pr.board == *board
        }
    }
}

/// 克隆这一半（另一半缺省）。两份行穷尽解构，理由同 [`same_part`]。
fn take_part(part: HeroPart, h: &BgHeroVM, r: &BgHeroRowVM) -> HeroSrc {
    let BgHeroVM {
        hero_card_id,
        name,
        tech_level,
        place,
        is_mine,
        is_next_opponent,
        last_board,
        boards,
        is_teammate,
    } = h;
    let BgHeroRowVM {
        hero_card_id: row_hero_card_id,
        place: row_place,
        hp_text,
        hp_low,
        tier,
        cloud,
        trinkets,
        board,
    } = r;
    match part {
        HeroPart::Row => (
            BgHeroVM {
                hero_card_id: hero_card_id.clone(),
                name: name.clone(),
                tech_level: *tech_level,
                place: *place,
                is_mine: *is_mine,
                is_next_opponent: *is_next_opponent,
                is_teammate: *is_teammate,
                ..BgHeroVM::default()
            },
            BgHeroRowVM {
                hero_card_id: row_hero_card_id.clone(),
                place: row_place.clone(),
                hp_text: hp_text.clone(),
                hp_low: *hp_low,
                tier: tier.clone(),
                cloud: cloud.clone(),
                trinkets: trinkets.clone(),
                ..BgHeroRowVM::default()
            },
        ),
        HeroPart::Board => (
            BgHeroVM {
                last_board: last_board.clone(),
                boards: boards.clone(),
                ..BgHeroVM::default()
            },
            BgHeroRowVM {
                board: board.clone(),
                ..BgHeroRowVM::default()
            },
        ),
    }
}

/// [`hero_src`] 的一步（r15-ovl-perf-rows）：这一半在借用上与上一份比较，相等就原样留下（不克隆、不通知），不等才克隆。
fn hero_step(
    part: HeroPart,
    prev: Option<Option<HeroSrc>>,
    next: Option<(&BgHeroVM, &BgHeroRowVM)>,
) -> (Option<HeroSrc>, bool) {
    match (prev, next) {
        (Some(Some(p)), Some((h, r))) if same_part(part, &p, h, r) => (Some(p), false),
        (Some(None), None) => (None, false),
        (_, next) => (next.map(|(h, r)| take_part(part, h, r)), true),
    }
}

/// 本帧下标 `at`（行键找到的位置，见 `heroes::row_at`）处的英雄的两份行的一半（[`HeroSrc`] / [`HeroPart`]）；行已移出
/// 或越界时 `None`。一个块组件建一份，各块 [`hero_memo`] 都读它：改前每块各自订阅整份 `bg` + `bgPanel`、每帧各克隆一次
/// 自己那块再比较（一行六块），改后每帧只在借用上比较一次本行的这一半，没变各块都不重算（r15-ovl-perf-rows / s2）。
fn hero_src(ctx: OverlayCtx, at: Memo<Option<usize>>, part: HeroPart) -> Memo<Option<HeroSrc>> {
    Memo::new_owning(move |prev| {
        let ix = at.get();
        ctx.frame.bg.with(|bg| {
            ctx.frame.bg_panel.with(|p| {
                let next = ix.and_then(|ix| {
                    Some((bg.as_ref()?.heroes.get(ix)?, p.as_ref()?.heroes.get(ix)?))
                });
                hero_step(part, prev, next)
            })
        })
    })
}

/// 本行英雄（[`hero_src`]）的一部分；行已移出或越界时 `None`。重排只改 `at`，内容没变则不通知。
fn hero_memo<T>(
    src: Memo<Option<HeroSrc>>,
    f: impl Fn(&BgHeroVM, &BgHeroRowVM) -> T + Send + Sync + 'static,
) -> Memo<Option<T>>
where
    T: PartialEq + Send + Sync + 'static,
{
    Memo::new(move |_| src.with(|s| s.as_ref().map(|(h, r)| f(h, r))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_contract::overlay::{OverlayPanelsVM, OverlaySoloVM};

    fn chip(kind: BgSubChipKind, prio: i64) -> SubChip {
        SubChip {
            kind,
            prio,
            text: format!("{kind:?}"),
        }
    }

    /// TS `renderBgPanel`：非战棋独立窗里整块隐藏；全屏层看 panels.bg，独立战棋窗看 solo.bg。
    #[test]
    fn shown_follows_window_kind() {
        let ov = OverlayVM {
            panels: OverlayPanelsVM {
                bg: true,
                ..OverlayPanelsVM::default()
            },
            ..OverlayVM::default()
        };
        assert!(panel_shown(false, false, Some(&ov)));
        assert!(
            !panel_shown(false, true, Some(&ov)),
            "卡组 / 对手独立窗里不出"
        );
        assert!(!panel_shown(true, false, Some(&ov)), "独立战棋窗看 solo.bg");
        let solo = OverlayVM {
            solo: OverlaySoloVM {
                bg: true,
                ..OverlaySoloVM::default()
            },
            ..OverlayVM::default()
        };
        assert!(panel_shown(true, false, Some(&solo)));
        assert!(!panel_shown(false, false, Some(&solo)));
        assert!(!panel_shown(false, false, None), "首帧前不出");
    }

    /// D2-30 #4：放不下时按保留优先级从回合开始摘（金币 > 酒馆 > 回合），余下保持页面顺序。
    #[test]
    fn sub_chips_drop_lowest_priority_first() {
        let chips = [
            chip(BgSubChipKind::Turn, 1),
            chip(BgSubChipKind::Tier, 2),
            chip(BgSubChipKind::Gold, 3),
        ];
        assert_eq!(
            sub_visible(&chips, 0),
            vec![
                (BgSubChipKind::Turn, 1),
                (BgSubChipKind::Tier, 2),
                (BgSubChipKind::Gold, 3)
            ]
        );
        assert_eq!(
            sub_visible(&chips, 1),
            vec![(BgSubChipKind::Tier, 2), (BgSubChipKind::Gold, 3)]
        );
        assert_eq!(sub_visible(&chips, 2), vec![(BgSubChipKind::Gold, 3)]);
        assert!(sub_visible(&chips, 3).is_empty());
        assert!(sub_visible(&chips, 9).is_empty());
        // 页面顺序与优先级不一致时：仍按优先级摘、按页面顺序留
        let odd = [chip(BgSubChipKind::Gold, 3), chip(BgSubChipKind::Turn, 1)];
        assert_eq!(sub_visible(&odd, 1), vec![(BgSubChipKind::Gold, 3)]);
        assert_eq!(sub_chip_class(BgSubChipKind::Gold), "sub-chip bg-sub-gold");
    }

    /// C-06：同一帧里一次摘够——DOM 上按 [`drop_order`] 临时藏掉前 k 枚，与记账摘除数加 k 后 [`sub_visible`] 留下的
    /// 一致（含页面顺序与优先级不一致、已摘过若干枚的起点）。
    #[test]
    fn drop_order_matches_sub_visible_after_more_drops() {
        let sets = [
            vec![
                chip(BgSubChipKind::Turn, 1),
                chip(BgSubChipKind::Tier, 2),
                chip(BgSubChipKind::Gold, 3),
            ],
            vec![
                chip(BgSubChipKind::Gold, 3),
                chip(BgSubChipKind::Turn, 1),
                chip(BgSubChipKind::Tier, 1),
            ],
        ];
        for chips in &sets {
            for base in 0..=chips.len() {
                let shown = sub_visible(chips, base);
                let order = drop_order(&shown);
                for k in 0..=shown.len() {
                    let gone = &order[..k];
                    let kept: Vec<_> = shown
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| !gone.contains(i))
                        .map(|(_, c)| *c)
                        .collect();
                    assert_eq!(kept, sub_visible(chips, base + k), "base {base} + {k}");
                }
            }
        }
        assert_eq!(
            drop_order(&[(BgSubChipKind::Gold, 3), (BgSubChipKind::Turn, 1)]),
            [1, 0]
        );
    }

    /// C-06 / r15 s3（A10 由源码锁改行为）：一轮里逐枚摘、每摘一枚重量，放得下即停、只回一次摘除数；回声那一轮不读宽；
    /// 节点数对不上 / 已全摘 / 放得下 / 隐藏失败都不多摘。
    #[test]
    fn fit_sub_chips_drops_all_in_one_frame() {
        use std::cell::{Cell, RefCell};
        let chips = vec![
            chip(BgSubChipKind::Gold, 3),
            chip(BgSubChipKind::Turn, 1),
            chip(BgSubChipKind::Tier, 2),
        ];
        let fresh = (Vec::new(), 0);
        // 量宽：隐藏到 `fits_at` 枚就放得下；记读宽次数
        let reads = Cell::new(0);
        let hidden = RefCell::new(Vec::<usize>::new());
        let round = |armed: bool, d: &(Vec<SubChip>, usize), nodes: usize, fits_at: usize| {
            reads.set(0);
            hidden.borrow_mut().clear();
            fit_round(
                armed,
                &chips,
                d,
                || {
                    reads.set(reads.get() + 1);
                    hidden.borrow().len() < fits_at
                },
                || (0..nodes).collect(),
                |i: &usize| {
                    hidden.borrow_mut().push(*i);
                    true
                },
            )
        };

        assert_eq!(round(false, &fresh, 3, 2), Some(2), "要摘两枚：同一轮摘完");
        assert_eq!(*hidden.borrow(), [1, 2], "按优先级从小到大（回合、酒馆）");
        assert_eq!(reads.get(), 4, "先量一次、每摘前重量、放得下即停");

        let echo = (chips.clone(), 2);
        assert_eq!(round(true, &echo, 1, 0), None, "回声那一轮");
        assert_eq!(reads.get(), 0, "回声那一轮不读宽");

        assert_eq!(
            round(false, &(chips.clone(), 1), 2, 1),
            Some(2),
            "非回声（文案变宽等别的触发）：接着已记的摘除数再摘"
        );
        assert_eq!(*hidden.borrow(), [1], "屏上剩（金币、酒馆），再摘酒馆");
        let changed = vec![chip(BgSubChipKind::Gold, 3)];
        assert_eq!(
            round(true, &(changed, 2), 3, 1),
            Some(1),
            "胶囊换了一组（键对不上）：不算回声，从零摘"
        );
        assert_eq!(
            round(true, &(chips.clone(), 0), 3, 1),
            Some(1),
            "上一轮没摘：不算回声"
        );

        assert_eq!(round(false, &fresh, 3, 0), None, "本来放得下");
        assert_eq!((reads.get(), hidden.borrow().len()), (1, 0));
        assert_eq!(
            round(false, &fresh, 2, 3),
            None,
            "屏上节点数与模型对不上：等下一次"
        );
        assert!(hidden.borrow().is_empty());
        assert_eq!(round(false, &(chips.clone(), 3), 0, 9), None, "已全摘");
        assert_eq!(round(false, &fresh, 3, 9), Some(3), "永远放不下：摘完为止");

        let tried = Cell::new(0);
        let failed = fit_round(
            false,
            &chips,
            &fresh,
            || true,
            || vec![(); 3],
            |_: &()| {
                tried.set(tried.get() + 1);
                false
            },
        );
        assert_eq!((failed, tried.get()), (None, 1), "隐藏失败即停、不记账");
    }

    /// NEW-r15a-ovl-perf-1-02：样式纪元换了（样式表落定 / 换语言 / 强制配色开关，`layout::restyle`）且记着摘除数时，
    /// 旧账作废、从全画重量；首轮、同代、没摘过都不动。场景：样式表落定前按 UA 缺省样式摘了两枚，落定后成品样式三枚
    /// 放得下——不清账时 `fit_round` 只摘不补，屏上一直只剩金币；清账后三枚全回来。Owner + 信号照组件的接法驱动。
    #[test]
    fn sub_chips_remeasure_from_scratch_after_restyle() {
        assert!(!stale_drops(None, 1, 2), "首轮");
        assert!(
            !stale_drops(Some(1), 1, 2),
            "同代（文案 / 摘除数变了的那几轮）"
        );
        assert!(!stale_drops(Some(0), 1, 0), "没摘过不必清");
        assert!(stale_drops(Some(0), 1, 2));
        let owner = Owner::new();
        owner.with(|| {
            let all = vec![
                chip(BgSubChipKind::Turn, 1),
                chip(BgSubChipKind::Tier, 2),
                chip(BgSubChipKind::Gold, 3),
            ];
            let chips = RwSignal::new(all.clone());
            let dropped = RwSignal::new((all.clone(), 2_usize));
            let visible = Memo::new(move |_| chips.with(|c| dropped.with(|d| sub_shown(c, d))));
            assert_eq!(
                visible.get(),
                vec![(BgSubChipKind::Gold, 3)],
                "按旧样式摘了两枚"
            );
            let fits = dropped.with_untracked(|d| {
                fit_round(false, &all, d, || false, Vec::<()>::new, |_: &()| true)
            });
            assert_eq!(fits, None, "成品样式放得下：fit_round 不补回");
            assert_eq!(visible.get().len(), 1, "不清账就一直缺两枚");
            if stale_drops(Some(0), 1, dropped.with_untracked(|d| d.1)) {
                dropped.set((Vec::new(), 0));
            }
            assert_eq!(visible.get().len(), 3, "清账后全画，下一轮按新样式量");
        });
    }

    /// `ui/tip.ts`：setTip 空串不写；setTipKv 空表不写、有标题才写 data-tip-title；先 setTip 再 setTipKv 时 title 被改写。
    #[test]
    fn tip_attrs_follow_set_tip_and_set_tip_kv() {
        assert_eq!(Tip::text(String::new()), Tip::default());
        let plain = Tip::text("英雄".to_owned());
        assert_eq!(plain.tip.as_deref(), Some("英雄"));
        assert_eq!(plain.title.as_deref(), Some("英雄"));
        assert_eq!(plain.kv, None);
        assert_eq!(Tip::kv(&[], "标题"), Tip::default());
        let rows = [("饰品".to_owned(), "甲 · 乙".to_owned())];
        let kv = Tip::kv(&rows, "英雄");
        assert_eq!(kv.kv.as_deref(), Some(r#"[["饰品","甲 · 乙"]]"#));
        assert_eq!(kv.kv_title.as_deref(), Some("英雄"));
        assert_eq!(kv.title.as_deref(), Some("饰品 甲 · 乙"));
        assert_eq!(kv.tip, None);
        assert_eq!(
            Tip::kv(&rows, "").kv_title,
            None,
            "没有标题不写 data-tip-title"
        );
        let both = plain.then(kv);
        assert_eq!(both.tip.as_deref(), Some("英雄"), "data-tip 保留");
        assert_eq!(
            both.title.as_deref(),
            Some("饰品 甲 · 乙"),
            "title 被键值表降级文案改写"
        );
        assert_eq!(both.kv_title.as_deref(), Some("英雄"));
    }

    #[test]
    fn small_mappings() {
        assert_eq!(chev_href(true), "#i-chevron-right");
        assert_eq!(chev_href(false), "#i-chevron-down");
        assert_eq!(pressed(true), "true");
        assert_eq!(pressed(false), "false");
        // TS bgCombatAtkHp：两项都有才写
        assert_eq!(atk_hp(Some(3), Some(4)), "3/4");
        assert_eq!(atk_hp(Some(3), None), "");
        assert_eq!(atk_hp(None, Some(4)), "");
    }

    /// 阵容行 → 悬浮层卡牌行：费用 / 名字 / cardId 原样，交手阵容右列为空，「上次战斗」右列是身材。
    #[test]
    fn board_cards_map_to_row_data() {
        let card = BgBoardCardVM {
            card_id: "BG_A".to_owned(),
            name: "随从甲".to_owned(),
            cost: 2,
            atk: Some(3),
            health: Some(4),
            ..BgBoardCardVM::default()
        };
        let plain = BoardCard::plain(&card).row_data();
        assert_eq!(plain.cost, 2);
        assert_eq!(plain.name, "随从甲");
        assert_eq!(plain.right, "");
        assert_eq!(plain.card_id.as_deref(), Some("BG_A"));
        assert_eq!(plain.pct, None, "不造 pct 列");
        assert_eq!(BoardCard::with_stats(&card).row_data().right, "3/4");
    }

    /// r15-ovl-perf-rows：一行英雄的两份行在借用上比较——相等不克隆、不通知；任一份变了、行出现 / 消失才通知。
    #[test]
    fn hero_step_skips_equal_rows() {
        let h = BgHeroVM {
            hero_card_id: "BG_A".to_owned(),
            ..BgHeroVM::default()
        };
        let r = BgHeroRowVM {
            hero_card_id: "BG_A".to_owned(),
            hp_text: "30".to_owned(),
            ..BgHeroRowVM::default()
        };
        let row = HeroPart::Row;
        let (first, changed) = hero_step(row, None, Some((&h, &r)));
        assert!(changed);
        let (same, changed) = hero_step(row, Some(first), Some((&h, &r)));
        assert!(!changed);
        let mut r2 = r.clone();
        r2.hp_text = "25".to_owned();
        let (next, changed) = hero_step(row, Some(same), Some((&h, &r2)));
        assert!(changed);
        assert_eq!(next.as_ref().map(|s| s.1.hp_text.as_str()), Some("25"));
        let (gone, changed) = hero_step(row, Some(next), None);
        assert!(changed);
        assert_eq!(gone, None);
        let (_, changed) = hero_step(row, Some(gone), None);
        assert!(!changed);
    }

    /// 全字段的一份英雄（两份行逐字段写全：契约加字段时这里编不过，逼着决定新字段归哪一半）。
    fn full_hero() -> HeroSrc {
        use hm_contract::bg_panel::{
            BgHeroBoardVM, BgHeroCloudVM, BgHeroTierVM, BgPlaceTone, BgPlaceVM,
        };
        use hm_contract::types::BgBoardSnapVM;
        let card = BgBoardCardVM {
            card_id: "BG_M".to_owned(),
            name: "M".to_owned(),
            ..BgBoardCardVM::default()
        };
        let h = BgHeroVM {
            hero_card_id: "BG_A".to_owned(),
            name: "A".to_owned(),
            tech_level: Some(4),
            place: Some(2),
            is_mine: Some(true),
            is_next_opponent: Some(false),
            last_board: Some(vec![card.clone()]),
            boards: Some(vec![BgBoardSnapVM {
                turn: 1,
                cards: vec![card],
            }]),
            is_teammate: Some(false),
        };
        let r = BgHeroRowVM {
            hero_card_id: "BG_A".to_owned(),
            place: Some(BgPlaceVM {
                tone: BgPlaceTone::Top4,
                ..BgPlaceVM::default()
            }),
            hp_text: "30".to_owned(),
            hp_low: true,
            tier: Some(BgHeroTierVM::default()),
            cloud: Some(BgHeroCloudVM::default()),
            trinkets: Some("T".to_owned()),
            board: Some(BgHeroBoardVM {
                latest: Some(0),
                ..BgHeroBoardVM::default()
            }),
        };
        (h, r)
    }

    /// r15-ovl-perf-s2：两半合起来正好是两份行的全部字段——英雄行一半不含阵容、阵容一半只含阵容；各自只在自己那一半变了时通知。
    #[test]
    fn hero_parts_split_the_rows_exactly() {
        let (h, r) = full_hero();
        let (rh, rr) = take_part(HeroPart::Row, &h, &r);
        let (bh, br) = take_part(HeroPart::Board, &h, &r);
        let merged_h = BgHeroVM {
            last_board: bh.last_board.clone(),
            boards: bh.boards.clone(),
            ..rh.clone()
        };
        let merged_r = BgHeroRowVM {
            board: br.board.clone(),
            ..rr.clone()
        };
        assert_eq!((merged_h, merged_r), (h.clone(), r.clone()));
        assert_eq!(
            (
                rh.last_board.as_ref(),
                rh.boards.as_ref(),
                rr.board.as_ref()
            ),
            (None, None, None)
        );
        assert_eq!(
            (bh, br),
            (
                BgHeroVM {
                    last_board: h.last_board.clone(),
                    boards: h.boards.clone(),
                    ..BgHeroVM::default()
                },
                BgHeroRowVM {
                    board: r.board.clone(),
                    ..BgHeroRowVM::default()
                }
            )
        );
        // 血量变了：英雄行通知、阵容不通知；阵容变了：反过来
        let mut hp = r.clone();
        hp.hp_text = "12".to_owned();
        let row = take_part(HeroPart::Row, &h, &r);
        let board = take_part(HeroPart::Board, &h, &r);
        assert!(!same_part(HeroPart::Row, &row, &h, &hp));
        assert!(same_part(HeroPart::Board, &board, &h, &hp));
        let mut snap = h.clone();
        snap.last_board = None;
        assert!(same_part(HeroPart::Row, &row, &snap, &r));
        assert!(!same_part(HeroPart::Board, &board, &snap, &r));
        assert!(same_part(HeroPart::Row, &row, &h, &r));
        assert!(same_part(HeroPart::Board, &board, &h, &r));
    }

    /// NEW-r15a-ovl-perf-1-05：逐字段变异——两份行每次只改一个字段，`same_part` 的结论都等于「`take_part` 前后两份
    /// 相等」，且正好一半察觉（每个字段归且只归一半）。变异表覆盖全部线上字段（按序列化后的键数核对：加字段漏写变异
    /// 用例会失败）。
    #[test]
    fn same_part_notices_every_field() {
        type Mutate = fn(&mut BgHeroVM, &mut BgHeroRowVM);
        let mutations: [(&str, Mutate); 17] = [
            ("heroCardId", |h, _| h.hero_card_id = "BG_B".to_owned()),
            ("name", |h, _| h.name = "B".to_owned()),
            ("techLevel", |h, _| h.tech_level = Some(5)),
            ("place", |h, _| h.place = Some(3)),
            ("isMine", |h, _| h.is_mine = Some(false)),
            ("isNextOpponent", |h, _| h.is_next_opponent = Some(true)),
            ("lastBoard", |h, _| h.last_board = None),
            ("boards", |h, _| h.boards = None),
            ("isTeammate", |h, _| h.is_teammate = Some(true)),
            ("row.heroCardId", |_, r| r.hero_card_id = "BG_B".to_owned()),
            ("row.place", |_, r| r.place = None),
            ("row.hpText", |_, r| r.hp_text = "12".to_owned()),
            ("row.hpLow", |_, r| r.hp_low = false),
            ("row.tier", |_, r| r.tier = None),
            ("row.cloud", |_, r| r.cloud = None),
            ("row.trinkets", |_, r| r.trinkets = None),
            ("row.board", |_, r| r.board = None),
        ];
        let (h, r) = full_hero();
        let keys = |v: serde_json::Value| -> Vec<(String, serde_json::Value)> {
            v.as_object()
                .map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                .unwrap_or_default()
        };
        let wire = |h: &BgHeroVM, r: &BgHeroRowVM| {
            let mut all = keys(serde_json::to_value(h).unwrap_or_default());
            all.extend(
                keys(serde_json::to_value(r).unwrap_or_default())
                    .into_iter()
                    .map(|(k, v)| (format!("row.{k}"), v)),
            );
            all
        };
        let base = wire(&h, &r);
        assert_eq!(
            base.len(),
            mutations.len(),
            "变异表要覆盖两份行的全部线上字段"
        );
        for (field, mutate) in mutations {
            let (mut h1, mut r1) = (h.clone(), r.clone());
            mutate(&mut h1, &mut r1);
            let after = wire(&h1, &r1);
            let changed: Vec<&str> = base
                .iter()
                .filter(|(k, v)| !after.iter().any(|(k1, v1)| k1 == k && v1 == v))
                .map(|(k, _)| k.as_str())
                .collect();
            assert_eq!(changed, [field], "变异只改 {field} 一个字段");
            let mut noticed = 0;
            for part in [HeroPart::Row, HeroPart::Board] {
                let prev = take_part(part, &h, &r);
                let same = same_part(part, &prev, &h1, &r1);
                assert_eq!(
                    same,
                    prev == take_part(part, &h1, &r1),
                    "{field} / {part:?}：same_part 与 take_part 不一致"
                );
                assert!(same_part(part, &prev, &h, &r));
                noticed += usize::from(!same);
            }
            assert_eq!(noticed, 1, "{field} 要归且只归一半");
        }
    }
}
