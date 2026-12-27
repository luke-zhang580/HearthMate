//! 公共卡牌行。
//!
//! 槽位按 UI-DESIGN-SPEC §3.3 固定为
//! `[.shade][.gem][.name > span][.marks][.cnt][.pct]`（`.marks` 只在有标记时出现，`.pct` 只在调用方要这一列
//! 时出现）；样式表原样复用，卡图铺法全在 CSS（`tokens.css` 的 `.shade { --art-w }` 与贴右等比、主窗
//! `main.css` 的 `.deck-row` 按行宽 cover），这里只写 `background-image`（CSSOM，CSP 安全）。
//!
//! 悬浮层的四种卡牌行（[`OverlayCardRow`]、竞技场候选 / 重抽行、HUD 行、对手手牌行）共用 [`row_shell`] 这一份骨架，
//! 各自只填 [`RowAttrs`] / [`RowSlots`]；主窗只有 [`CardRow`] 一种行，骨架直接写在组件里。
//!
//! 语义五通道（UI-DESIGN-SPEC §3.3）里本组件出四个：① 关联 `.linked` + `i-link` 标记；② 品质 `.q-N`（行与宝石）+
//! marks 槽同色图标；④ 不可用 `.depleted / .excluded / .guessSeen`；⑤ 焦点 `.arena-offer-best` + `.cnt.best`。
//! ③ 费用变化不由本组件出（原先只有已撤的我方手牌行用），对手手牌的费用修正另画、用同一组色令牌。marks 槽优先级：
//! 品质 > 关联 > 来源，超过两枚时只画 1 枚 + 「+n」。
//!

use std::borrow::Cow;

use leptos::prelude::*;
use leptos::tachys::html::node_ref::NodeRefContainer;

use super::{card_art_tile_css, premium_tier};

/// marks 槽里的一枚 14px 图标。
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct RowMark {
    /// `icons.svg` 里的 symbol id，不带 `#`（如 `i-sparkle` / `i-gift` / `i-link`）
    pub id: String,
    /// 品质档 1 / 2 / 3：只有品质图标用 `--hm-q-*` 三色，其余单色
    pub quality: Option<u8>,
    /// 悬停说明（`data-tip` + `title`）
    pub label: Option<String>,
}

/// 一行卡牌的数据。
#[derive(Clone, Debug, PartialEq, Default)]
pub struct CardRowData {
    /// 宝石里的费用，负数表示未知。
    pub cost: i64,
    /// 费用升降色阶：负数 = 减费（`.cost-down`），正数 = 加费（`.cost-up`），0 = 原费。
    pub cost_delta: i8,
    /// 卡名（进 `.name > span`）
    pub name: String,
    /// `.cnt` 文案（张数 / 评分 / 回合…）
    pub right: String,
    /// 备牌入口等来源筹码，与张数分开，避免入口覆盖实际剩余张数。
    pub source_chip: Option<String>,
    /// `.pct` 列：`None` 整列不造（34px 还给卡名），`Some("")` 造空槽保持列宽
    pub pct: Option<String>,
    /// `.pct` 附加 class（竞技场胜率着色等），空串不加
    pub pct_class: String,
    /// `.pct` 悬停提示
    pub pct_title: Option<String>,
    /// 有值（非空）才写 `data-card-id` 与卡图背景
    pub card_id: Option<String>,
    /// 稀有度（白名单 FREE / COMMON / RARE / EPIC / LEGENDARY → `.gem.r-*`）
    pub rarity: Option<String>,
    /// 通道 ④：抽光
    pub depleted: bool,
    /// 品质 1 金色 / 2 钻石 / 3 异画（白名单外按普通卡）
    pub premium: u8,
    /// 通道 ①：关联 / 已知 → 左缘 accent 线 + `i-link` 标记
    pub linked: bool,
    /// 通道 ④：奥秘已排除
    pub excluded: bool,
    /// 通道 ④：对手牌库推算「已见」
    pub guess_seen: bool,
    /// 通道 ⑤：焦点行 → `.arena-offer-best` + `.cnt.best`
    pub best: bool,
    /// 来源标记（品质 / 关联由本组件按优先级自动前置）
    pub marks: Vec<RowMark>,
    /// 行级键值 tip 的标题（`data-tip-title`；只在 `tip_kv` 非空时写）
    pub tip_title: Option<String>,
    /// 行级键值 tip（`data-tip-kv` JSON + 原生 `title` 降级文案）
    pub tip_kv: Vec<(String, String)>,
    /// 行级单句提示的原生 `title` 半边：没有键值表时作行根 `title`（行根的 `title` 归本组件
    /// 管，调用方透传的会被抹掉）；`data-tip` 半边仍由调用方透传。只有悬浮层的三种行用（卡组联动行、对手推测行、
    /// 对手衍生行），主窗页面恒缺省
    pub tip: Option<String>,
}

/// 两窗 / 各页的差异（行根变体与追加的规范类等）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardRowStyle {
    /// 行根变体：主窗 `deck-row` 只补全宽卡图等差异；悬浮层 `row` 使用共享基础。
    pub row_class: Cow<'static, str>,
    /// 行根末尾追加的 class：主窗 `hm-cardrow` 提供共享基础与主窗尺寸，双行再加 `two-line`。
    pub extra_class: Cow<'static, str>,
    /// 主窗有卡牌详情的行可由键盘聚焦；悬浮层不增加 Tab 停靠点。
    pub keyboard_focus: bool,
    /// 品质卡卡名 tooltip 的 i18n 键（主窗 `deck.nameWithQuality`，悬浮层 `overlay.premiumName`）
    pub premium_title_key: &'static str,
    /// 上述键里卡名的占位名（两窗都是 `name`）
    pub premium_name_var: &'static str,
    /// 上述键里品质名的占位名（主窗 `q`，悬浮层 `quality`）
    pub premium_quality_var: &'static str,
}

impl Default for CardRowStyle {
    /// 主窗卡组页 / 竞技场的行：`deck-row` + `hm-cardrow`，品质卡名 `deck.nameWithQuality`。
    fn default() -> Self {
        Self {
            row_class: Cow::Borrowed("deck-row"),
            extra_class: Cow::Borrowed("hm-cardrow"),
            keyboard_focus: true,
            premium_title_key: "deck.nameWithQuality",
            premium_name_var: "name",
            premium_quality_var: "q",
        }
    }
}

/* ───────────────────────── 纯函数 ───────────────────────── */

/// 稀有度白名单：未知值不拼 class（fail-close）。
const RARITIES: [&str; 5] = ["FREE", "COMMON", "RARE", "EPIC", "LEGENDARY"];

/// 品质 → marks 槽图标。
fn quality_icon(premium: u8) -> &'static str {
    match premium {
        1 => "i-star-f",
        2 => "i-diamond-f",
        _ => "i-brush-f",
    }
}

/// 空串按缺省处理。
pub(crate) fn non_empty(value: Option<&str>) -> Option<&str> {
    value.filter(|v| !v.is_empty())
}

/// 行数据的卡牌 id：空串按没有处理，不写 `data-card-id`。
pub(crate) fn card_id_opt(id: &str) -> Option<String> {
    (!id.is_empty()).then(|| id.to_owned())
}

/// 行根 class：`style_class` + 通道 ④①⑤ 状态类 + `q-N` + 调用方追加类，按此先后拼接。
fn row_class(style_class: &str, extra: &str, d: &CardRowData) -> String {
    let mut cls = String::from(style_class);
    let flags = [
        (d.depleted, "depleted"),
        (d.excluded, "excluded"),
        (d.guess_seen, "guessSeen"),
        (d.linked, "linked"),
        (d.best, "arena-offer-best"),
    ];
    for (on, name) in flags {
        if on {
            cls.push(' ');
            cls.push_str(name);
        }
    }
    let premium = premium_tier(i64::from(d.premium));
    if premium > 0 {
        cls.push_str(&format!(" q-{premium}"));
    }
    if !extra.is_empty() {
        cls.push(' ');
        cls.push_str(extra);
    }
    cls
}

/// `.gem` 的 class：`gem` + 稀有度类 `r-*` + `q-N` + 费用变化类。
pub(crate) fn gem_class(rarity: Option<&str>, premium: u8, cost_delta: i8) -> String {
    let mut cls = String::from("gem");
    if let Some(r) = rarity.filter(|r| RARITIES.contains(r)) {
        cls.push_str(" r-");
        cls.push_str(&r.to_ascii_lowercase());
    }
    if premium > 0 {
        cls.push_str(&format!(" q-{premium}"));
    }
    if cost_delta < 0 {
        cls.push_str(" cost-down");
    } else if cost_delta > 0 {
        cls.push_str(" cost-up");
    }
    cls
}

/// `.cnt` 的 class（焦点行加 ` best`）。
fn cnt_class(best: bool) -> String {
    if best {
        "cnt best".to_owned()
    } else {
        "cnt".to_owned()
    }
}

/// `.pct` 的 class（`pct` + 调用方 class）。
fn pct_class(extra: &str) -> String {
    if extra.is_empty() {
        "pct".to_owned()
    } else {
        format!("pct {extra}")
    }
}

/// marks 槽的全部标记，按优先级：品质 > 关联 > 来源。
fn merged_marks(
    premium: u8,
    quality_label: Option<String>,
    linked_label: Option<String>,
    extra: &[RowMark],
) -> Vec<RowMark> {
    let mut out = Vec::with_capacity(extra.len() + 2);
    if premium > 0 {
        out.push(RowMark {
            id: quality_icon(premium).to_owned(),
            quality: Some(premium),
            label: quality_label,
        });
    }
    if let Some(label) = linked_label {
        out.push(RowMark {
            id: "i-link".to_owned(),
            quality: None,
            label: Some(label),
        });
    }
    out.extend_from_slice(extra);
    out
}

/// marks 槽实际画几枚：≤2 原样，超过 2 只画 1 枚、其余合成「+n」。
pub(crate) fn marks_shown_count(total: usize) -> usize {
    if total <= 2 {
        total
    } else {
        1
    }
}

/// 「+n」徽标：文案与说明（收进去的标记 label 以 ` · ` 连接，全空时不挂说明）。
pub(crate) fn more_badge(marks: &[RowMark], shown: usize) -> Option<(String, Option<String>)> {
    let hidden = marks.get(shown..).unwrap_or_default();
    if hidden.is_empty() {
        return None;
    }
    let tip = hidden
        .iter()
        .filter_map(|m| non_empty(m.label.as_deref()))
        .collect::<Vec<_>>()
        .join(" · ");
    Some((
        format!("+{}", hidden.len()),
        (!tip.is_empty()).then_some(tip),
    ))
}

/// marks 槽图标的 class（品质图标 `ic q q-N`，其余 `ic`）。
fn mark_icon_class(quality: Option<u8>) -> String {
    match quality {
        Some(q) if q > 0 => format!("ic q q-{q}"),
        _ => "ic".to_owned(),
    }
}

/// 行级键值 tip：kv 为空时三个属性都不写。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RowTip {
    /// `data-tip-kv`：`[["键","值"],…]`
    kv_json: Option<String>,
    /// `data-tip-title`
    title: Option<String>,
    /// 原生 `title` 降级：`键 值` 逐行
    native: Option<String>,
}

/// 行根原生 `title`：键值表的降级说明优先，没有键值表时用行级单句提示（空串不算）。
fn native_title(kv_native: Option<String>, tip: Option<&str>) -> Option<String> {
    kv_native.or_else(|| non_empty(tip).map(str::to_owned))
}

fn row_tip(kv: &[(String, String)], title: Option<&str>) -> RowTip {
    let Some((json, native)) = crate::pages::tip_kv_attrs(kv) else {
        return RowTip::default();
    };
    RowTip {
        kv_json: Some(json),
        title: non_empty(title).map(str::to_owned),
        native: Some(native),
    }
}

/* ───────────────────────── 视图 ───────────────────────── */

/// marks 槽：`<div class="marks">` + ≤2 枚 `<svg class="ic…">` + 可选 `<span class="more">` + 悬浮层传说金星。
pub(crate) fn marks_slot(all: Vec<RowMark>, legendary_star: bool) -> impl IntoView {
    let shown = marks_shown_count(all.len());
    let more = more_badge(&all, shown).map(|(text, tip)| {
        view! { <span class="more" data-tip=tip.clone() title=tip>{text}</span> }
    });
    let icons = all
        .into_iter()
        .take(shown)
        .map(|m| {
            let label = m.label.filter(|l| !l.is_empty());
            view! {
                <svg class=mark_icon_class(m.quality) aria-hidden="true" data-tip=label.clone() title=label>
                    <use href=format!("#{}", m.id)></use>
                </svg>
            }
        })
        .map(IntoAny::into_any).collect_view();
    let star = legendary_star.then(|| {
        view! {
            <svg class="ic q q-1" aria-hidden="true">
                <use href="#i-star-f"></use>
            </svg>
        }
    });
    view! { <div class="marks">{icons}{more}{star}</div> }
}

/// 事后补的单枚标记：`<span class="marks">` 里一枚不带说明的图标；`href` 带 `#`。
pub(crate) fn single_mark(href: String) -> impl IntoView {
    view! {
        <span class="marks">
            <svg class="ic" aria-hidden="true">
                <use href=href></use>
            </svg>
        </span>
    }
}

/// 卡牌行根上的属性：悬浮层四种行（[`OverlayCardRow`]、竞技场候选 / 重抽行、HUD 行、对手手牌行）各填自己那几项，`None` / `false` 不写。
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RowAttrs {
    pub class: String,
    /// 有值才写 `data-card-id` 与卡图背景
    pub card_id: Option<String>,
    pub klass: Option<String>,
    pub tabindex: Option<&'static str>,
    pub role: Option<&'static str>,
    pub tip_kv: Option<String>,
    pub tip_title: Option<String>,
    pub tip: Option<String>,
    /// 直接写的原生 `title`；[`OverlayCardRow`] 不用它（经 tip 委托写）
    pub title: Option<String>,
    pub entity_id: Option<String>,
    pub redraft: bool,
    pub quest_done: bool,
    pub opp_hand: bool,
    pub hand_position: Option<i64>,
    pub card_zone: Option<&'static str>,
    pub opening_coin: bool,
    pub possible_pool: Option<&'static str>,
    /// `style:order`
    pub order: Option<&'static str>,
}

/// 卡牌行各槽的内容：`[.shade][.gem][after_gem][.name > span][marks][before_cnt][.cnt][tail]`，`None` 的槽不造。
pub(crate) struct RowSlots {
    pub gem_class: String,
    /// 宝石文字；`None` 连文本节点都不造（HUD 的空白宝石），`Some("")` 造空文本节点
    pub gem: Option<String>,
    pub after_gem: Option<AnyView>,
    pub name: String,
    /// 卡名的 `data-tip` / `title`（截断时才出，`data-tip-overflow`）
    pub name_tip: Option<String>,
    pub marks: Option<AnyView>,
    pub before_cnt: Option<AnyView>,
    /// `.cnt`：(class, 文字)
    pub cnt: Option<(String, String)>,
    pub tail: Option<AnyView>,
}

/// 可缺省的行根引用：只有 [`OverlayCardRow`] 要拿行根（经 tip 委托写原生 `title`），其余三种行不为每行建一个 `NodeRef`。
#[derive(Clone, Copy, Default)]
pub(crate) struct RowRef(pub Option<NodeRef<leptos::html::Div>>);

impl NodeRefContainer<leptos::html::Div> for RowRef {
    fn load(self, el: &leptos::tachys::renderer::types::Element) {
        if let Some(r) = self.0 {
            r.load(el);
        }
    }
}

/// 卡牌行骨架：四种行共用这一份 DOM 结构，差异只在 [`RowAttrs`] 与 [`RowSlots`]。
#[inline(never)]
pub(crate) fn row_shell(a: RowAttrs, s: RowSlots, row_ref: RowRef) -> AnyView {
    let background = a.card_id.as_deref().map(card_art_tile_css);
    let cnt = s
        .cnt
        .map(|(class, text)| view! { <div class=class>{text}</div> });
    view! {
        <div
            class=a.class
            data-card-id=a.card_id
            data-klass=a.klass
            tabindex=a.tabindex
            role=a.role
            data-tip-kv=a.tip_kv
            data-tip-title=a.tip_title
            data-tip=a.tip
            title=a.title
            data-entity-id=a.entity_id
            data-redraft-card=a.redraft.then_some("1")
            data-quest-done=a.quest_done.then_some("1")
            data-opp-hand=a.opp_hand.then_some("1")
            data-hand-position=a.hand_position.map(|pos| pos.to_string())
            data-card-zone=a.card_zone
            data-opening-coin=a.opening_coin.then_some("1")
            data-possible-pool=a.possible_pool
            style:order=a.order
            style:background-image=background
            node_ref=row_ref
        >
            <div class="shade"></div>
            <div class=s.gem_class>{s.gem}</div>
            {s.after_gem}
            <div class="name" data-tip=s.name_tip.clone() title=s.name_tip data-tip-overflow="">
                {(!s.name.is_empty()).then(|| view! { <span>{s.name}</span> })}
            </div>
            {s.marks}
            {s.before_cnt}
            {cnt}
            {s.tail}
        </div>
    }
    .into_any()
}

/// 原位重建时要不要经 tip 委托重写行根的原生 `title`（与 DOM 现值相同就不写，省一条 attributes 变更）。
///
/// hover 中的锚点不走这个短路：它的 `title` 已被委托摘下暂存，DOM 现值恒为 `None`；拿它判等，提示变空
/// （`None`）时就会跳过写入，暂存的旧值留着、移开时被装回。必须照常交给委托把暂存改成新值
/// （悬停中数据变空，移开后不再有 title）。
fn title_write_needed(hovered: bool, current: Option<&str>, want: Option<&str>) -> bool {
    hovered || current != want
}

/// [`CardRow`] 与 [`OverlayCardRow`] 共用的行数据换算：类名、悬停、标记、计数类都在这里算，两者只差 DOM 怎么出。
struct RowParts {
    class: String,
    card_id: Option<String>,
    tabindex: Option<&'static str>,
    tip_kv: Option<String>,
    tip_title: Option<String>,
    native: Option<String>,
    gem_class: String,
    cost: String,
    name: String,
    name_tip: Option<String>,
    marks: Vec<RowMark>,
    legendary_star: bool,
    source_chip: Option<String>,
    cnt_class: String,
    right: String,
    /// `.pct`：(class, 悬停, 文字)
    pct: Option<(String, Option<String>, String)>,
}

// 两个包各只有一个使用者（主窗 `CardRow`、悬浮层 `OverlayCardRow`）：强制内联进去，省一次调用与十几项结构体的传参
// （不内联时两个包合计多约 0.3 KB gz）。
#[inline(always)]
fn row_parts(data: CardRowData, style: CardRowStyle) -> RowParts {
    let tr = super::use_tr();
    let CardRowStyle {
        row_class: style_class,
        extra_class,
        keyboard_focus,
        premium_title_key,
        premium_name_var,
        premium_quality_var,
    } = style;
    let d = data;
    let p = premium_tier(i64::from(d.premium));

    let root_class = row_class(&style_class, &extra_class, &d);
    let card_id = non_empty(d.card_id.as_deref()).map(str::to_owned);
    let tabindex = (keyboard_focus && card_id.is_some()).then_some("0");
    let RowTip {
        kv_json,
        title: tip_title,
        native,
    } = row_tip(&d.tip_kv, d.tip_title.as_deref());
    let native = native_title(native, d.tip.as_deref());
    let gem = gem_class(d.rarity.as_deref(), p, d.cost_delta);
    // 组件体不在追踪上下文里（`untrack_with_diagnostics`）：字典按快照读（`now()`，不订阅），与改前取到的值相同，只是
    // 不再走追踪读——debug 构建里每次行重建都会打一条「outside a reactive tracking context」。
    let i18n = tr.now();
    // setTip(name, 卡名)；品质卡改挂「卡名（品质）」（两窗键不同，经 style 注入）
    let quality = (p > 0).then(|| i18n.format(&format!("quality.{p}"), &[]));
    let name_tip = match &quality {
        Some(q) => Some(i18n.format(
            premium_title_key,
            &[
                (premium_name_var, d.name.as_str()),
                (premium_quality_var, q.as_str()),
            ],
        )),
        None => non_empty(Some(d.name.as_str())).map(str::to_owned),
    };
    let linked_label = d.linked.then(|| i18n.text("legend.mark.linked"));
    // 品质由宝石内环与卡名说明表达；悬浮层非抽光传说牌在右侧徽章槽独立追加金星标（`[★]`），不受 `marks` 溢出折叠吞没且不依赖 `keyboard_focus`。
    let marks = merged_marks(0, None, linked_label, &d.marks);
    let legendary_star =
        style_class == "row" && !d.depleted && d.rarity.as_deref() == Some("LEGENDARY");
    let right = if style_class == "row" && !d.depleted && d.right == "×1" {
        String::new()
    } else {
        d.right
    };
    let mut cnt = cnt_class(d.best);
    if right == "×1" {
        cnt.push_str(" cnt-single");
    } else if right
        .strip_prefix('×')
        .and_then(|n| n.parse::<u32>().ok())
        .is_some_and(|n| n > 1)
    {
        cnt.push_str(" cnt-multi");
    }
    let pct = d.pct.map(|text| {
        let tip = non_empty(d.pct_title.as_deref()).map(str::to_owned);
        (pct_class(&d.pct_class), tip, text)
    });
    RowParts {
        class: root_class,
        card_id,
        tabindex,
        tip_kv: kv_json,
        tip_title,
        native,
        gem_class: gem,
        cost: if d.cost < 0 {
            "?".to_owned()
        } else {
            d.cost.to_string()
        },
        name: d.name,
        name_tip,
        marks,
        legendary_star,
        source_chip: d.source_chip,
        cnt_class: cnt,
        right,
        pct,
    }
}

/// 行根的原生 title（键值表的降级说明）经 tip 委托写：hover 中被摘掉 title 的锚点只改暂存值——行数据在悬停期间
/// 变了也不会让系统气泡与自绘 tip 同时出现，移开时也不会用旧值覆盖新值。原位重建时值没变就不写
/// （setAttribute 写同值也记一条 attributes 变更）；hover 锚点不走这个短路，见 [`title_write_needed`]。
/// 返回要挂在行根上的引用。
// 强制内联的理由同 [`row_parts`]：两个包各只有一个使用者。
#[inline(always)]
fn native_title_ref(native: Option<String>) -> NodeRef<leptos::html::Div> {
    let row_ref = NodeRef::<leptos::html::Div>::new();
    crate::state::fx(move |_| {
        if let Some(el) = row_ref.get() {
            let hovered = crate::tip::is_tip_anchor(&el);
            if title_write_needed(
                hovered,
                el.get_attribute("title").as_deref(),
                native.as_deref(),
            ) {
                crate::tip::set_native_title(&el, native.as_deref());
            }
        }
    });
    row_ref
}

/// 一行卡牌，主窗用。
///
/// 行数据按值给、行内不挂响应式闭包：行数据变了由调用方的列表闭包原位重建——tachys 对静态文本 /
/// 属性按值比较，只改变了的那几处。此前行内五个文本 / 槽位闭包在
/// 每次原位重建时都整段换新节点（tachys 0.2.18 `reactive_graph/mod.rs:77–83` 的 `rebuild` 是 build 新的 + 卸旧的），
/// 一行 10 条 childList。组件体在 leptos 里不跟踪信号（`untrack_with_diagnostics`），品质名 / 关联标记文案随字典
/// 换新要靠调用方的列表闭包订阅字典（卡组页 `cards`、竞技场 `list` 都订阅了）。
///
/// DOM 与 [`OverlayCardRow`] 相同。主窗包里只有这一种卡牌行，骨架直接写在这里：换成 [`row_shell`] 要为用不到的
/// 属性与擦除类型的槽位多付约 1.8 KB gz。
#[component]
pub fn CardRow(
    /// 行数据
    data: CardRowData,
    /// 行根 class 与品质卡名 tooltip 口径；缺省为主窗卡组页 / 竞技场的 `deck-row hm-cardrow`
    #[prop(optional)]
    style: CardRowStyle,
    /// `.pct` 槽的节点引用：概率格的文本与悬停由调用方经它原位写，行数据只给空槽（`pct: Some("")`、`pct_title`
    /// 缺省）——整列概率变时不必重建整行，行重建时这里也只见到空槽常量、不会盖掉写进去的值。缺省时槽内容照旧按行数据
    /// 原位重建。
    #[prop(optional_no_strip)]
    pct_ref: Option<NodeRef<leptos::html::Div>>,
) -> impl IntoView {
    let p = row_parts(data, style);
    let row_ref = native_title_ref(p.native);
    let background = p.card_id.as_deref().map(card_art_tile_css);
    let marks_view =
        (!p.marks.is_empty() || p.legendary_star).then(|| marks_slot(p.marks, p.legendary_star));
    let source_view = p
        .source_chip
        .map(|text| view! { <span class="source-chip">{text}</span> });
    let pct_view = p.pct.map(|(cls, tip, text)| {
        let at = pct_ref.unwrap_or_default();
        view! { <div class=cls data-tip=tip.clone() title=tip node_ref=at>{text}</div> }
    });
    view! {
        <div
            class=p.class
            data-card-id=p.card_id
            tabindex=p.tabindex
            data-tip-kv=p.tip_kv
            data-tip-title=p.tip_title
            style:background-image=background
            node_ref=row_ref
        >
            <div class="shade"></div>
            <div class=p.gem_class>{p.cost}</div>
            <div class="name" data-tip=p.name_tip.clone() title=p.name_tip data-tip-overflow="">
                <span>{p.name}</span>
            </div>
            {marks_view}
            {source_view}
            <div class=p.cnt_class>{p.right}</div>
            {pct_view}
        </div>
    }
}

/// 悬浮层的 [`CardRow`]：同一份行数据换算与参数，DOM 经 [`row_shell`] 出——悬浮层的四种卡牌行（本组件、竞技场候选
/// 行、HUD 行、对手手牌行）共用这一份骨架。`pct_ref` 用于卡组主列表的概率格（s3-rows），口径同 [`CardRow`]。
#[component]
pub fn OverlayCardRow(
    /// 行数据
    data: CardRowData,
    /// 行根 class 与品质卡名 tooltip 口径（悬浮层样式，必给：缺省的是主窗口径）
    style: CardRowStyle,
    /// `.pct` 槽的节点引用（同 [`CardRow`]）
    #[prop(optional_no_strip)]
    pct_ref: Option<NodeRef<leptos::html::Div>>,
) -> impl IntoView {
    let p = row_parts(data, style);
    let row_ref = native_title_ref(p.native);
    let marks = (!p.marks.is_empty() || p.legendary_star)
        .then(|| marks_slot(p.marks, p.legendary_star).into_any());
    let source = p
        .source_chip
        .map(|text| view! { <span class="source-chip">{text}</span> }.into_any());
    let pct = p.pct.map(|(cls, tip, text)| {
        let at = pct_ref.unwrap_or_default();
        view! { <div class=cls data-tip=tip.clone() title=tip node_ref=at>{text}</div> }.into_any()
    });
    row_shell(
        RowAttrs {
            class: p.class,
            card_id: p.card_id,
            tabindex: p.tabindex,
            tip_kv: p.tip_kv,
            tip_title: p.tip_title,
            ..RowAttrs::default()
        },
        RowSlots {
            gem_class: p.gem_class,
            gem: Some(p.cost),
            after_gem: None,
            name: p.name,
            name_tip: p.name_tip,
            marks,
            before_cnt: source,
            cnt: (!p.right.is_empty()).then_some((p.cnt_class, p.right)),
            tail: pct,
        },
        RowRef(Some(row_ref)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(id: &str, label: &str) -> RowMark {
        RowMark {
            id: id.to_owned(),
            quality: None,
            label: Some(label.to_owned()),
        }
    }

    #[test]
    fn row_class_follows_ts_order() {
        let plain = CardRowData::default();
        assert_eq!(
            row_class("deck-row", "hm-cardrow", &plain),
            "deck-row hm-cardrow"
        );
        let all = CardRowData {
            depleted: true,
            excluded: true,
            guess_seen: true,
            linked: true,
            best: true,
            premium: 2,
            ..CardRowData::default()
        };
        assert_eq!(
            row_class("row", "", &all),
            "row depleted excluded guessSeen linked arena-offer-best q-2"
        );
        // 白名单外的品质不加 q-*
        let bad = CardRowData {
            premium: 7,
            ..CardRowData::default()
        };
        assert_eq!(
            row_class("deck-row", "hm-cardrow two-line", &bad),
            "deck-row hm-cardrow two-line"
        );
    }

    #[test]
    fn gem_class_whitelists_rarity_and_adds_quality() {
        assert_eq!(gem_class(None, 0, 0), "gem");
        // 拼小写 r-legendary（传说宝石星标的 CSS 只认小写）
        assert_eq!(gem_class(Some("LEGENDARY"), 0, 0), "gem r-legendary");
        assert_eq!(gem_class(Some("MYTHIC"), 0, 0), "gem");
        assert_eq!(gem_class(Some("legendary"), 0, 0), "gem");
        assert_eq!(gem_class(Some("EPIC"), 1, -1), "gem r-epic q-1 cost-down");
        assert_eq!(gem_class(Some("RARE"), 0, 1), "gem r-rare cost-up");
    }

    #[test]
    fn cnt_and_pct_classes() {
        assert_eq!(cnt_class(false), "cnt");
        assert_eq!(cnt_class(true), "cnt best");
        assert_eq!(pct_class(""), "pct");
        assert_eq!(pct_class("pos shape good"), "pct pos shape good");
    }

    #[test]
    fn empty_card_ids_are_absent() {
        assert_eq!(card_id_opt(""), None);
        assert_eq!(card_id_opt("CS2_029").as_deref(), Some("CS2_029"));
        assert_eq!(non_empty(Some("")), None);
        assert_eq!(non_empty(Some("x")), Some("x"));
        assert_eq!(non_empty(None), None);
    }

    #[test]
    fn marks_priority_quality_then_linked_then_sources() {
        let extra = vec![mark("i-sparkle", "生成")];
        let all = merged_marks(1, Some("金色".into()), Some("关联".into()), &extra);
        let ids: Vec<&str> = all.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["i-star-f", "i-link", "i-sparkle"]);
        assert_eq!(all[0].quality, Some(1));
        assert_eq!(all[1].quality, None);
        // 三枚 → 只画品质那枚，其余进「+2」，说明列全
        let shown = marks_shown_count(all.len());
        assert_eq!(shown, 1);
        assert_eq!(
            more_badge(&all, shown),
            Some(("+2".to_owned(), Some("关联 · 生成".to_owned())))
        );
        // 品质图标三档
        assert_eq!(merged_marks(2, None, None, &[])[0].id, "i-diamond-f");
        assert_eq!(merged_marks(3, None, None, &[])[0].id, "i-brush-f");
        assert!(merged_marks(0, None, None, &[]).is_empty());
    }

    // 标记槽超过两枚时只放 1 枚图标 +「+n」
    #[test]
    fn marks_overflow_matches_ir_h2_06() {
        let three = vec![
            mark("i-sparkle", "生成"),
            mark("i-bolt", "已预备"),
            mark("i-buff", "增益 ×1"),
        ];
        let shown = marks_shown_count(three.len());
        assert_eq!(shown, 1);
        assert_eq!(
            more_badge(&three, shown),
            Some(("+2".to_owned(), Some("已预备 · 增益 ×1".to_owned())))
        );
        let two = vec![mark("i-sparkle", "生成"), mark("i-gift", "礼物")];
        assert_eq!(marks_shown_count(two.len()), 2);
        assert_eq!(more_badge(&two, 2), None);
        assert_eq!(marks_shown_count(0), 0);
        // 收进去的标记都没有 label：只出「+n」不挂说明
        let silent = vec![RowMark::default(), RowMark::default(), RowMark::default()];
        assert_eq!(more_badge(&silent, 1), Some(("+2".to_owned(), None)));
    }

    #[test]
    fn mark_icon_class_only_quality_is_tinted() {
        assert_eq!(mark_icon_class(None), "ic");
        assert_eq!(mark_icon_class(Some(3)), "ic q q-3");
    }

    /// 行级单句提示（`data-tip` + 原生 `title`）在没有键值表时作行根
    /// `title`；有键值表时仍是键值表的降级说明；空串不挂。
    #[test]
    fn native_title_falls_back_to_the_row_tip() {
        assert_eq!(
            native_title(None, Some("卡组联动")).as_deref(),
            Some("卡组联动")
        );
        assert_eq!(
            native_title(Some("来源 抽到".to_owned()), Some("卡组联动")).as_deref(),
            Some("来源 抽到")
        );
        assert_eq!(native_title(None, Some("")), None);
        assert_eq!(native_title(None, None), None);
    }

    #[test]
    fn row_tip_matches_set_tip_kv() {
        assert_eq!(row_tip(&[], Some("火球术")), RowTip::default());
        let kv = vec![
            ("胜率".to_owned(), "55%".to_owned()),
            ("样本".to_owned(), "1\"2".to_owned()),
        ];
        let tip = row_tip(&kv, Some("火球术"));
        assert_eq!(
            tip.kv_json.as_deref(),
            Some(r#"[["胜率","55%"],["样本","1\"2"]]"#)
        );
        assert_eq!(tip.title.as_deref(), Some("火球术"));
        assert_eq!(tip.native.as_deref(), Some("胜率 55%\n样本 1\"2"));
        assert_eq!(row_tip(&kv, Some("")).title, None);
    }

    /// 悬停中的行提示变空 → 移开后不再有 title。按 tip 委托的暂存口径模拟一行：悬停
    /// 350 ms 后委托摘下 `title` 暂存（`stash_native_title`），`set_native_title` 在 hover 锚点上只改暂存、不在上面写属性，
    /// 移开时 `hide_tip` 装回暂存值；行数据原位重建时由 [`title_write_needed`] 决定要不要交给委托。
    #[test]
    fn hovered_row_whose_tip_empties_gets_no_title_back() {
        #[derive(Default)]
        struct Row {
            attr: Option<String>,
            stash: Option<String>,
            hovered: bool,
        }
        impl Row {
            fn hover(&mut self) {
                self.hovered = true;
                if let Some(title) = self.attr.take() {
                    self.stash = Some(title);
                }
            }
            fn rebuild(&mut self, native: Option<&str>) {
                if !title_write_needed(self.hovered, self.attr.as_deref(), native) {
                    return;
                }
                if self.hovered {
                    self.stash = native.map(str::to_owned);
                    self.attr = None;
                } else {
                    self.attr = native.map(str::to_owned);
                }
            }
            fn leave(&mut self) {
                self.hovered = false;
                if let Some(title) = self.stash.take() {
                    self.attr = Some(title);
                }
            }
        }
        let old = Some("胜率 55%");
        let mut row = Row::default();
        row.rebuild(old);
        row.hover();
        row.rebuild(None);
        row.leave();
        assert_eq!(row.attr, None, "悬停中提示变空：移开后不能把旧 title 装回");

        let mut row = Row::default();
        row.rebuild(old);
        row.hover();
        row.rebuild(Some("胜率 60%"));
        assert_eq!(row.attr, None, "悬停中只改暂存，不冒系统气泡");
        row.leave();
        assert_eq!(row.attr.as_deref(), Some("胜率 60%"), "移开装回的是新值");

        assert!(
            title_write_needed(true, None, None),
            "hover 锚点的 DOM 现值恒为 None，不能拿它判等"
        );
        assert!(
            !title_write_needed(false, old, old),
            "未悬停且值没变：不写（w3-perf-churn）"
        );
        assert!(title_write_needed(false, old, None));
        assert!(title_write_needed(false, None, old));
    }

    #[test]
    fn default_style_is_main_deck_row() {
        let s = CardRowStyle::default();
        assert_eq!(s.row_class, "deck-row");
        assert_eq!(s.extra_class, "hm-cardrow");
        assert!(s.keyboard_focus);
        assert_eq!(s.premium_title_key, "deck.nameWithQuality");
        assert_eq!(s.premium_quality_var, "q");
    }
}
