//! 战棋面板 `#bg-panel`：全屏悬浮层与独立战棋窗（`?panel=bg`）共用一份 DOM。
//!
//! 展示判定与文案由宿主给出：
//! `AppState.bgPanel`（[`BgPanelVM`]，`hm_core::bg::panel` 产出），本模块只读它与原样数据（`bg` 英雄 / 阵容 / 异常 / 饰品、
//! `bgPool` 随从池档位与「余 n」）画 DOM，按下标或 cardId 对齐，不在前端重算宿主口径。渲染层自己的只有：
//! - 视图状态（[`BgView`]）：随从池折叠、等级手风琴、种族筛选与上次战斗折叠，面板生命期内保留、跨局不复位；
//! - 悬停延时（英雄行交手阵容 150 ms 的 `.linger`）；
//! - 头部胶囊放不下时按保留优先级摘除（[`super::sub_chips`]，只能前端量宽）；
//! - 今日战棋键值表「键」的模板裁剪（契约注明留在渲染层）。
//!
//! 子模块：`env`（环境区 + 生命曲线）、`offer`（选人候选 + 饰品 / 黑暗赠礼候选）、`heroes`（等待卡 + 英雄列表 + 交手阵容）、
//! `combat`（「上次战斗」）、`session`（今日战棋一行）、`pool`（随从池）、`pins`（置顶命令 `bg-pin` 与置顶操作条）、
//! `tiles`（随从池行卡图懒加载）。
//!
//! 更新粒度：每块内容各有自己的 `Memo`（内容不变不通知），结构（行集合）与行内数值分开——
//! 血线只改两条 `points` 与图例文本、英雄血量只改各行 `.hp`（头部胶囊以整枚为键，金币变了换掉那一枚），
//! 这些数值更新无需替换整个 `#bg-main`，也不因整体节点替换而丢失滚动位置。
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
use hm_contract::types::{BgBoardCardVM, UiText};
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use super::ctx::{panel_root_class, use_overlay, OverlayCtx, PanelName};
use super::deck::AlertLine;
use super::layout::bind_panel;
use super::sub_chips::{SubChip, SubChipRow};
use super::tools::{PanelToolPops, PanelTools};
use crate::components::card_row::CardRowData;
use crate::i18n::Tr;
use crate::overlay::frame::{OvlBg as BgVM, OvlBgHero as BgHeroVM};

/// 指针移出英雄行后，交手阵容保留 150 ms 的 `.linger` 宽限。
const LINGER: Duration = Duration::from_millis(150);

const SVG_NS: &str = "http://www.w3.org/2000/svg";

#[inline(never)]
fn append_shop_mark(doc: &web_sys::Document, marks_el: &web_sys::Element, cls: &str, href: &str) {
    if let (Ok(svg), Ok(use_el)) = (
        doc.create_element_ns(Some(SVG_NS), "svg"),
        doc.create_element_ns(Some(SVG_NS), "use"),
    ) {
        let _ = svg.set_attribute("class", cls);
        let _ = use_el.set_attribute("href", href);
        let _ = svg.append_child(&use_el);
        let _ = marks_el.append_child(&svg);
    }
}

#[inline(never)]
fn render_shop_stage(
    host: &mut Option<web_sys::Element>,
    marks: Option<&[hm_contract::bg_panel::BgShopMarkVM]>,
) {
    let Some(marks) = marks else {
        if let Some(el) = host.take() {
            el.remove();
        }
        return;
    };
    let Some(doc) = crate::bridge::document() else {
        return;
    };
    let stage = match host.as_ref() {
        Some(el) => el.clone(),
        None => {
            let Some(body) = doc.body() else { return };
            let Ok(el) = doc.create_element("div") else {
                return;
            };
            el.set_id("bg-shop-stage");
            let _ = el.set_attribute("aria-hidden", "true");
            let _ = body.append_child(&el);
            *host = Some(el.clone());
            el
        }
    };
    stage.set_text_content(None);
    for slot in marks {
        let Ok(slot_el) = doc.create_element("div") else {
            continue;
        };
        slot_el.set_class_name("bg-shop-slot");
        let _ = slot_el.set_attribute("data-entity", &slot.entity_id.to_string());
        let suggested = slot.suggested == Some(true);
        if slot.pinned || slot.triple || suggested {
            if let Ok(marks_el) = doc.create_element("div") {
                marks_el.set_class_name("bg-shop-marks");
                if slot.pinned {
                    append_shop_mark(&doc, &marks_el, "bg-shop-mark bg-shop-mark-pin", "#i-pin");
                }
                if slot.triple {
                    append_shop_mark(
                        &doc,
                        &marks_el,
                        "bg-shop-mark bg-shop-mark-triple",
                        "#i-star-f",
                    );
                }
                if suggested {
                    append_shop_mark(
                        &doc,
                        &marks_el,
                        "bg-shop-mark bg-shop-mark-suggested",
                        "#i-sparkle",
                    );
                }
                let _ = slot_el.append_child(&marks_el);
            }
        }
        let _ = stage.append_child(&slot_el);
    }
}

thread_local! {
    static SHOP_STAGE: std::cell::RefCell<Option<web_sys::Element>> =
        const { std::cell::RefCell::new(None) };
}

/// Marker-only layer over the live game board. It shares the panel's visibility and pins.
#[component]
pub(crate) fn BgShopStage() -> AnyView {
    let ctx = use_overlay();
    if ctx.solo.is_some() {
        return ().into_any();
    }
    Effect::new(
        move |prev: Option<Option<Vec<hm_contract::bg_panel::BgShopMarkVM>>>| {
            let next = if ctx.panel_shown(PanelName::Bg) {
                ctx.frame
                    .bg_panel
                    .with(|panel| panel.as_ref().and_then(|p| p.shop_marks.clone()))
            } else {
                None
            };
            if prev.as_ref() != Some(&next) {
                SHOP_STAGE.with_borrow_mut(|host| render_shop_stage(host, next.as_deref()));
            }
            next
        },
    );
    on_cleanup(|| {
        let _ = SHOP_STAGE.try_with(|host| {
            if let Some(el) = host.borrow_mut().take() {
                el.remove();
            }
        });
    });
    ().into_any()
}

/// 渲染层视图状态建在面板组件体里，面板显隐与换局都不复位。
#[derive(Clone, Copy)]
struct BgView {
    /// 随从池区块折叠态，缺省收起。
    pool_collapsed: RwSignal<bool>,
    /// 随从池已展开的酒馆等级，缺省全收起。
    open_tiers: RwSignal<Vec<i64>>,
    /// 种族筛选的原始选择：`None` / `ALL` 表示全部，生效值经 `bg_pool_effective_race` 判断。
    race: RwSignal<Option<String>>,
    pool_mechanic: RwSignal<Option<&'static str>>,
    pool_query: RwSignal<String>,
    /// 上次战斗区块的折叠态，缺省收起。
    combat_collapsed: RwSignal<bool>,
}

/// 战棋面板根节点 `#bg-panel`。
///
/// 仅在面板启用时渲染内容：全屏层看 `overlay.panels.bg`，独立战棋窗看
/// `overlay.solo.bg`、别的独立面板窗里恒不出（`OverlayCtx::panel_live`）；根节点 class（含显隐与热键收起）一律交给
/// [`panel_root_class`]。
#[component]
pub(crate) fn BgPanel() -> AnyView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let root = NodeRef::<leptos::html::Div>::new();
    bind_panel(PanelName::Bg, root, false);
    let show = Memo::new(move |_| {
        ctx.panel_live(PanelName::Bg) && ctx.frame.bg_panel.with(Option::is_some)
    });
    let sub = sub_chip_memo(ctx, show);
    let st = BgView {
        pool_collapsed: RwSignal::new(true),
        open_tiers: RwSignal::new(Vec::new()),
        race: RwSignal::new(None),
        pool_mechanic: RwSignal::new(None),
        pool_query: RwSignal::new(String::new()),
        combat_collapsed: RwSignal::new(true),
    };
    // 告警行：三条已由宿主排好，形状同卡组面板告警行。用 Memo：
    // 重新求值会克隆宿主告警列表；Memo 比较结果，相等时不通知下游告警行。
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
                    <SubChipRow id="bg-sub" panel=PanelName::Bg chips=sub live=show />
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

/// 主区顺序：环境区 → 生命曲线 → 选人候选 → 饰品 / 黑暗赠礼 → 等待卡 / 英雄列表 → 上次战斗。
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

/// 标题行的锁定与解锁角标；点击由工具条全局委托处理，提示属性随字典更新。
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

/* ───────────────────────── 头部胶囊 ───────────────────────── */

/// 胶囊 class：`sub-chip` 加种类类名。
const fn sub_chip_class(kind: BgSubChipKind) -> &'static str {
    match kind {
        BgSubChipKind::Turn => "sub-chip bg-sub-turn",
        BgSubChipKind::Tier => "sub-chip bg-sub-tier",
        BgSubChipKind::Gold => "sub-chip bg-sub-gold",
        BgSubChipKind::Deity => "sub-chip bg-sub-deity",
    }
}

/// `#bg-sub` 的胶囊：回合 · 酒馆 · 金币（宿主给好文案与优先级），金币胶囊挂说明（金币 · 下回合 · 血宝石）。
fn sub_chip_memo(ctx: OverlayCtx, show: Memo<bool>) -> Memo<Vec<SubChip>> {
    Memo::new(move |_| {
        if !show.get() {
            return Vec::new();
        }
        ctx.frame.bg_panel.with(|p| {
            let Some(p) = p.as_ref() else {
                return Vec::new();
            };
            let gold_tip = p
                .gold_tip
                .as_ref()
                .map(|t| ui(ctx, t))
                .filter(|t| !t.is_empty());
            p.sub
                .iter()
                .map(|c| SubChip {
                    class: sub_chip_class(c.kind),
                    prio: c.prio,
                    text: ui(ctx, &c.text),
                    icon: None,
                    tip: if c.kind == BgSubChipKind::Gold {
                        gold_tip.clone()
                    } else {
                        None
                    },
                })
                .filter(|c| !c.text.is_empty())
                .collect()
        })
    })
}

/* ───────────────────────── 共用小件 ───────────────────────── */

/// 渲染一段宿主文案（[`crate::ui_text::render`]；在响应式闭包里调用即订阅字典）。语言只给本地化数值用，不订阅。
fn ui(ctx: OverlayCtx, text: &UiText) -> String {
    ctx.frame
        .lang
        .with_untracked(|lang| crate::ui_text::render(ctx.tr, text, lang))
}

/// 将空串转为 None，供调用方省略提示属性。
fn opt(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

/// 一个节点上的 tooltip 属性集合，供普通提示或键值提示使用。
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
    /// 普通提示同时提供 data-tip 与 title，空串时不提供属性。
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

    /// 键值提示提供 data-tip-kv JSON、非空标题 data-tip-title 与逐行「键 值」的原生 title；空表不提供属性。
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

    /// 合并两份提示：后者为 Some 的属性覆盖前者，后者缺省的属性保留前值。
    fn then(self, later: Self) -> Self {
        Self {
            tip: later.tip.or(self.tip),
            kv: later.kv.or(self.kv),
            kv_title: later.kv_title.or(self.kv_title),
            title: later.title.or(self.title),
        }
    }
}

/// 宿主键值提示 [`BgKvTipVM`] 有行时生成键值表；无行时用标题作为普通提示。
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

/// 折叠箭头：用 SVG 图标，不用 ▸ / ▾ 字符。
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

/// 键盘 Enter / Space 触发 `el.click()`，复用同一个点击处理。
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

/// 可点的折叠头（随从池头 / 等级头 / 「上次战斗」头共用）：`.sep …` + 折叠箭头 + 标签；内联 `cursor:pointer`、
/// `tabindex=0` 与 `role=button`。点击翻转本地视图状态并停止冒泡。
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
    /// 交手阵容行：显示费用、卡名与卡图，右端为空。
    fn plain(c: &BgBoardCardVM) -> Self {
        Self {
            cost: c.cost,
            name: c.name.clone(),
            card_id: c.card_id.clone(),
            right: String::new(),
        }
    }

    /// 「上次战斗」列里的行：右侧是身材。
    fn with_stats(c: &BgBoardCardVM) -> Self {
        Self {
            right: atk_hp(c.atk, c.health),
            ..Self::plain(c)
        }
    }

    /// 悬浮层卡牌行数据（`OverlayCardRow` + `overlay_row_style()`）。
    fn row_data(self) -> CardRowData {
        CardRowData {
            cost: self.cost,
            name: self.name,
            right: self.right,
            card_id: Some(self.card_id),
            ..CardRowData::default()
        }
    }
}

/// 身材「攻/血」：两项都有才写，否则空串。原样拼数字，不是宿主口径。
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

/// 英雄行与交手阵容分别消费本行的一部分：[`hero_src`] 只比较并克隆选中的部分，另一部分留缺省。
/// 两部分共同覆盖原始行与派生行的全部字段。
#[derive(Clone, Copy, Debug, PartialEq)]
enum HeroPart {
    /// 英雄行（身份 / 名次 / 等级 / 血量 / 场均 / 饰品）：不含阵容
    Row,
    /// 交手阵容（`bg.heroes[i].boards` / `lastBoard` + `bgPanel.heroes[i].board`）
    Board,
}

/// 上一份的这一半与本帧相同（借用上比较，不克隆）。本帧两份行穷尽解构（不带 `..`）：两份行加了字段这里编不过，逼着
/// 决定新字段归哪一半、并写进比较（[`take_part`] 同）。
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

/// [`hero_src`] 的一步：这一半在借用上与上一份比较，相等就原样留下（不克隆、不通知），不等才克隆。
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
/// 或越界时返回 None。块组件共享这一份来源记忆，各字段再由 [`hero_memo`] 读取；选中部分未变时复用原值。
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

    /// 普通提示空串时省略，键值提示空表时省略，有标题才写 data-tip-title；键值提示可覆盖普通提示的 title。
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
        // 攻击和生命两项都已知时才显示身材。
        assert_eq!(atk_hp(Some(3), Some(4)), "3/4");
        assert_eq!(atk_hp(Some(3), None), "");
        assert_eq!(atk_hp(None, Some(4)), "");
        assert_eq!(sub_chip_class(BgSubChipKind::Gold), "sub-chip bg-sub-gold");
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

    /// 一行英雄的两份行在借用上比较——相等不克隆、不通知；任一份变了、行出现 / 消失才通知。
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

    /// 两半合起来正好是两份行的全部字段——英雄行一半不含阵容、阵容一半只含阵容；各自只在自己那一半变了时通知。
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

    /// 逐字段变异——两份行每次只改一个字段，`same_part` 的结论都等于「`take_part` 前后两份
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
