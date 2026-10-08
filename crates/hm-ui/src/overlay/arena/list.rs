//! 独立竞技场窗的列表面板 `#arena-draft-panel`（TS `arena.ts` 的 `renderArenaDraftListPanel` /
//! `appendArenaRedraftSection`；骨架同 `overlay.html` 2358 行起）。
//!
//! 只读 `ArenaDraftVM.list`（三支：等待卡 / 候选行 / 只有重抽参考）；候选行与 `hs.arenaOffer.cards`、重抽行与
//! `hs.arenaRedraft.cards` 同序一一对应（契约约定），名字 / 费用 / 稀有度 / `wrTone` / 推荐 / 样本少 / 礼包子卡 /
//! 替换张数读那张卡，其余（右侧、胜率格、提示、整组分、副标题）读 VM。
//!
//! 行 DOM 照 TS `buildCardRow(OVERLAY_ROW_STYLE, …)` + 事后补的类 / 标记 / 节点逐个写出，没有用
//! `components::card_row::CardRow`：TS 这里的标记槽是 `addMarks` 事后补的 `<span class="marks">`（不是
//! `buildMarks` 的 `<div>`）、推荐是只加行类不加 `.cnt.best`、`.pct` 里要追加形状、行尾还要接两枚 span，
//! `CardRow` 的数据面都表达不了（主窗竞技场页的两行行也是同样理由自写，`pages/arena.rs` `two_line_row_view`）。
//! 面板根节点的 style（独立窗铺满、字号）归 w4-frame 的 `bind_panel`，这里不写。

use hm_contract::arena_draft::{
    ArenaDraftListKind, ArenaDraftListVM, ArenaDraftRedraftRowVM, ArenaDraftRedraftVM,
    ArenaDraftRowVM,
};
use hm_contract::types::{ArenaOfferCard, ArenaRedraftCardVM, WrTone};
use leptos::prelude::*;

use super::{text, text_opt};
use crate::components::card_art_tile_css;
use crate::i18n::Tr;
use crate::overlay::ctx::{panel_root_class, use_overlay, PanelName};
use crate::overlay::frame::OvlHs as HsVM;
use crate::overlay::layout::bind_panel;

/* ───────────────────────── 模型（纯函数，原生单测） ───────────────────────── */

/// 列表里的一行卡牌（候选行与重抽行同形，差异都在字段里）。
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ListRow {
    /// 行根 class：`row` + `arena-offer-best` / `arena-offer-low-data` / `arena-offer-package` / `arena-redraft-replace`
    pub class: String,
    /// `data-card-id` 与卡图背景；空 id 不写
    pub card_id: Option<String>,
    /// 重抽参考行（`data-redraft-card="1"`）
    pub redraft: bool,
    /// 行级 `data-tip` / `title`（重抽行）
    pub tip: Option<String>,
    /// `.gem` 的 class（稀有度白名单）
    pub gem: String,
    /// 宝石里的费用（TS `String(cost)`）
    pub cost: String,
    /// 卡名（TS `name || cardId`）
    pub name: String,
    /// 事后补的标记（`addMarks`）：`#i-ok-f` 推荐 / `#i-warn-f` 可考虑替换
    pub mark: Option<&'static str>,
    /// `.cnt`
    pub right: String,
    /// `.pct` 的文字（两类行都有这一格）
    pub pct: String,
    /// `.pct` 的 class：`pct` + 胜率色阶类（宿主 `wrTone`）
    pub pct_class: String,
    /// `.pct` 的 `data-tip` / `title`
    pub pct_tip: Option<String>,
    /// 样本少：`.pct` 里追加 `<span class="shape sample">`
    pub low: bool,
    /// 礼包子卡的行尾标记（`.arena-offer-package-mark`）
    pub package_mark: Option<String>,
    /// 传说组父卡的行尾整组分（`.arena-offer-package-score`）：(文字, 提示)
    pub package_score: Option<(String, String)>,
}

/// 重抽参考分节（`.sep` + `.arena-redraft-sub` + 整副行）。
#[derive(Clone, Debug, PartialEq)]
pub(super) struct RedraftSection {
    pub title: String,
    pub tip: Option<String>,
    pub sub: String,
    pub rows: Vec<ListRow>,
}

/// `#arena-draft-body` 里画什么。
#[derive(Clone, Debug, PartialEq, Default)]
pub(super) enum ListBody {
    /// 还没画过：正文留空
    #[default]
    Empty,
    /// 等待卡（`.waiting-card`）：标题 + 五档原因
    Waiting { title: String, state: String },
    /// 候选行：统计全缺时顶上一行说明，重抽中尾部接重抽参考
    Offer {
        stats_miss: Option<String>,
        rows: Vec<ListRow>,
        redraft: Option<RedraftSection>,
    },
    /// 没有三选一、只有重抽参考
    Redraft(RedraftSection),
}

/// 整块面板的内容（标题 / 副标题 / 正文）。
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ListModel {
    pub title: String,
    pub sub: String,
    pub body: ListBody,
}

/// 胜率色阶类名：宿主 `WrTone` 的线上字面量就是 CSS 类名，这里只是 const 表，单测与 serde 名对拍。
const fn wr_tone_class(tone: WrTone) -> &'static str {
    match tone {
        WrTone::High => "wr-high",
        WrTone::Mid => "wr-mid",
        WrTone::Low => "wr-low",
    }
}

/// 稀有度白名单（TS `cardRow.ts` 的 `RARITY_CLASS`）：未知值不拼 class。
const RARITIES: [&str; 5] = ["FREE", "COMMON", "RARE", "EPIC", "LEGENDARY"];

/// `.gem` 的 class（TS `'gem' + rarityClass(rarity)`；这里的行不传品质与费用变化）。
fn gem_class(rarity: Option<&str>) -> String {
    match rarity.filter(|r| RARITIES.contains(r)) {
        Some(r) => format!("gem r-{}", r.to_ascii_lowercase()),
        None => "gem".to_owned(),
    }
}

/// TS `name || cardId`。
fn display_name(name: &str, card_id: &str) -> String {
    if name.is_empty() {
        card_id.to_owned()
    } else {
        name.to_owned()
    }
}

/// 按下标取对应的那张卡；下标处 id 对不上（契约漂移）时按 id 找，找不到为 `None`。
fn aligned<'a, T>(cards: &'a [T], i: usize, id: &str, card_id: fn(&T) -> &str) -> Option<&'a T> {
    cards
        .get(i)
        .filter(|c| card_id(c) == id)
        .or_else(|| cards.iter().find(|c| card_id(c) == id))
}

fn offer_card_id(c: &ArenaOfferCard) -> &str {
    &c.card_id
}

fn redraft_card_id(c: &ArenaRedraftCardVM) -> &str {
    &c.card_id
}

/// 候选行（TS `renderArenaDraftListPanel` 的循环体）。
fn offer_row(tr: Tr, lang: &str, row: &ArenaDraftRowVM, card: Option<&ArenaOfferCard>) -> ListRow {
    let recommended = card.and_then(|c| c.recommended) == Some(true);
    let low = card.and_then(|c| c.low_data) == Some(true);
    let package_card = card.and_then(|c| c.is_package_card) == Some(true);
    let mut class = String::from("row");
    if recommended {
        class.push_str(" arena-offer-best");
    }
    if low {
        class.push_str(" arena-offer-low-data");
    }
    if package_card {
        class.push_str(" arena-offer-package");
    }
    // TS 只在有胜率时给 .pct 加色阶类；宿主的 wrTone 与 wr 同缺同在
    let mut pct_class = String::from("pct");
    if let Some(tone) = card.and_then(|c| c.wr.and(c.wr_tone)) {
        pct_class.push(' ');
        pct_class.push_str(wr_tone_class(tone));
    }
    ListRow {
        class,
        card_id: Some(row.card_id.clone()).filter(|id| !id.is_empty()),
        redraft: false,
        tip: None,
        gem: gem_class(card.and_then(|c| c.rarity.as_deref())),
        cost: card.map_or(0, |c| c.cost).to_string(),
        name: card.map_or_else(
            || row.card_id.clone(),
            |c| display_name(&c.name, &c.card_id),
        ),
        mark: recommended.then_some("#i-ok-f"),
        right: text_opt(tr, lang, row.right.as_ref()).unwrap_or_default(),
        pct: text_opt(tr, lang, row.pct.as_ref()).unwrap_or_default(),
        pct_class,
        pct_tip: text_opt(tr, lang, row.tip.as_ref()),
        low,
        package_mark: package_card.then(|| tr.get("arena.offerPackage")),
        package_score: text_opt(tr, lang, row.package.as_ref())
            .map(|score| (score, tr.get("arena.packageTip"))),
    }
}

/// 重抽参考行（TS `appendArenaRedraftSection` 的循环体）。
fn redraft_row(
    tr: Tr,
    lang: &str,
    row: &ArenaDraftRedraftRowVM,
    card: Option<&ArenaRedraftCardVM>,
) -> ListRow {
    let replace = card.and_then(|c| c.replace_count).unwrap_or(0) > 0;
    let class = if replace {
        "row arena-redraft-replace".to_owned()
    } else {
        "row".to_owned()
    };
    ListRow {
        class,
        card_id: Some(row.card_id.clone()).filter(|id| !id.is_empty()),
        redraft: true,
        tip: text_opt(tr, lang, row.tip.as_ref()),
        gem: gem_class(None),
        cost: card.map_or(0, |c| c.cost).to_string(),
        name: card.map_or_else(
            || row.card_id.clone(),
            |c| display_name(&c.name, &c.card_id),
        ),
        mark: replace.then_some("#i-warn-f"),
        right: text_opt(tr, lang, row.right.as_ref()).unwrap_or_default(),
        pct: text(tr, lang, &row.pct),
        pct_class: "pct".to_owned(),
        pct_tip: None,
        low: card.and_then(|c| c.low_data) == Some(true),
        package_mark: None,
        package_score: None,
    }
}

fn redraft_section(
    tr: Tr,
    lang: &str,
    vm: &ArenaDraftRedraftVM,
    cards: &[ArenaRedraftCardVM],
) -> RedraftSection {
    RedraftSection {
        title: tr.get("arena.redraftTitle"),
        tip: Some(tr.get("arena.redraftTip")).filter(|t| !t.is_empty()),
        sub: text(tr, lang, &vm.sub),
        rows: vm
            .rows
            .iter()
            .enumerate()
            .map(|(i, r)| redraft_row(tr, lang, r, aligned(cards, i, &r.card_id, redraft_card_id)))
            .collect(),
    }
}

/// 本帧 `hs` 里三选一候选卡表的投影（R-6：列表只订阅它，`hs` 其余字段变化不重算整张 [`ListModel`]）。
fn offer_cards_of(hs: Option<&HsVM>) -> Vec<ArenaOfferCard> {
    hs.and_then(|h| h.arena_offer.as_ref())
        .map(|o| o.cards.clone())
        .unwrap_or_default()
}

/// 本帧 `hs` 里重抽参考卡表的投影（同 [`offer_cards_of`]）。
fn redraft_cards_of(hs: Option<&HsVM>) -> Vec<ArenaRedraftCardVM> {
    hs.and_then(|h| h.arena_redraft.as_ref())
        .map(|r| r.cards.clone())
        .unwrap_or_default()
}

/// `ArenaDraftListVM` + 本帧 `hs` 的两份卡表 → 面板内容（TS `renderArenaDraftListPanel` 的三支）。
pub(super) fn list_model(
    tr: Tr,
    lang: &str,
    vm: &ArenaDraftListVM,
    offer: &[ArenaOfferCard],
    redraft: &[ArenaRedraftCardVM],
) -> ListModel {
    let section = |r: &ArenaDraftRedraftVM| redraft_section(tr, lang, r, redraft);
    let body = match vm.kind {
        ArenaDraftListKind::Waiting => ListBody::Waiting {
            title: tr.get("overlay.arenaDraft"),
            state: text_opt(tr, lang, vm.waiting.as_ref()).unwrap_or_default(),
        },
        ArenaDraftListKind::Redraft => vm
            .redraft
            .as_ref()
            .map_or(ListBody::Empty, |r| ListBody::Redraft(section(r))),
        ArenaDraftListKind::Offer => ListBody::Offer {
            stats_miss: text_opt(tr, lang, vm.stats_miss.as_ref()),
            rows: vm
                .rows
                .iter()
                .enumerate()
                .map(|(i, r)| offer_row(tr, lang, r, aligned(offer, i, &r.card_id, offer_card_id)))
                .collect(),
            redraft: vm.redraft.as_ref().map(section),
        },
    };
    ListModel {
        title: tr.get("overlay.arenaDraft"),
        sub: text_opt(tr, lang, vm.sub.as_ref()).unwrap_or_default(),
        body,
    }
}

/* ───────────────────────── 视图 ───────────────────────── */

/// 一行卡牌（TS `buildCardRow` 的槽位 `[.shade][.gem][.name > span][.marks][.cnt][.pct]` + 行尾两枚 span）。
fn row_view(r: ListRow) -> impl IntoView {
    let ListRow {
        class: row_class,
        card_id,
        redraft,
        tip,
        gem,
        cost,
        name,
        mark,
        right,
        pct,
        pct_class,
        pct_tip,
        low,
        package_mark,
        package_score,
    } = r;
    let background = card_id.as_deref().map(card_art_tile_css);
    let redraft_attr = redraft.then_some("1");
    let row_title = tip.clone();
    let name_tip = Some(name.clone()).filter(|n| !n.is_empty());
    let name_title = name_tip.clone();
    let pct_title = pct_tip.clone();
    let marks = mark.map(|href| {
        view! {
            <span class="marks">
                <svg class="ic" aria-hidden="true">
                    <use href=href></use>
                </svg>
            </span>
        }
    });
    let sample = low.then(|| view! { <span class="shape sample" aria-hidden="true"></span> });
    let package_mark =
        package_mark.map(|t| view! { <span class="arena-offer-package-mark">{t}</span> });
    let package_score = package_score.map(|(score, score_tip)| {
        let score_title = score_tip.clone();
        view! {
            <span class="arena-offer-package-score" data-tip=score_tip title=score_title>
                {score}
            </span>
        }
    });
    view! {
        <div
            class=row_class
            data-card-id=card_id
            data-redraft-card=redraft_attr
            data-tip=tip
            title=row_title
            style:background-image=background
        >
            <div class="shade"></div>
            <div class=gem>{cost}</div>
            <div class="name" data-tip=name_tip title=name_title data-tip-overflow="">
                <span>{name}</span>
            </div>
            {marks}
            <div class="cnt">{right}</div>
            <div class=pct_class data-tip=pct_tip title=pct_title>
                {pct}
                {sample}
            </div>
            {package_mark}
            {package_score}
        </div>
    }
}

/// 重抽参考分节（TS `appendArenaRedraftSection`）。
fn section_view(s: RedraftSection) -> impl IntoView {
    let RedraftSection {
        title,
        tip,
        sub,
        rows,
    } = s;
    let tip_title = tip.clone();
    let rows = rows
        .into_iter()
        .map(|r| row_view(r).into_any())
        .collect_view();
    (
        view! { <div class="sep" data-tip=tip title=tip_title>{title}</div> },
        view! { <div class="arena-redraft-sub">{sub}</div> },
        rows,
    )
}

/// `#arena-draft-body` 的内容（四支在这里汇合，各支 `.into_any()`）。
fn list_body_view(body: ListBody) -> AnyView {
    match body {
        ListBody::Empty => ().into_any(),
        ListBody::Waiting { title, state } => view! {
            <div class="waiting-card">
                <div class="head">
                    <svg class="ic" aria-hidden="true">
                        <use href="#i-hourglass"></use>
                    </svg>
                    <span class="t">{title}</span>
                </div>
                <div class="state">{state}</div>
            </div>
        }
        .into_any(),
        ListBody::Offer {
            stats_miss,
            rows,
            redraft,
        } => {
            let note = stats_miss.map(|t| {
                view! { <div class="placeholder arena-draft-miss-note" data-state="info">{t}</div> }
            });
            let rows = rows
                .into_iter()
                .map(|r| row_view(r).into_any())
                .collect_view();
            (note, rows, redraft.map(section_view)).into_any()
        }
        ListBody::Redraft(section) => section_view(section).into_any(),
    }
}

/// 面板根节点（`ArenaDraftPanel` 组件体）。
pub(super) fn list_root(solo: bool) -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let frame = ctx.frame;

    let panel_ref = NodeRef::<leptos::html::Div>::new();
    bind_panel(PanelName::Arena, panel_ref, false);

    // 只投影两张卡表（R-6）：`hs` 其余字段（内存读卡心跳等）变化时投影等值不通知，不重算整张 ListModel。
    // 只在 `model` 读到时才算（全屏层与别的独立窗里 `model` 不读它们）
    let offer_cards = Memo::new(move |_| frame.hs.with(|hs| offer_cards_of(hs.as_ref())));
    let redraft_cards = Memo::new(move |_| frame.hs.with(|hs| redraft_cards_of(hs.as_ref())));
    // 内容：只在独立竞技场窗、宿主判定选秀进行中时跟 VM 走；其余时候保留上一次（TS 隐藏面板不清内容，
    // 全屏层与别的独立窗从不画它——标题 / 正文一直是空的，同 TS）
    let model = Memo::new(move |prev: Option<&Option<ListModel>>| {
        if solo
            && frame
                .overlay
                .with(|o| o.as_ref().is_some_and(|o| o.solo.arena))
        {
            let fresh = frame.arena_draft.with(|d| {
                d.as_ref().map(|d| {
                    frame.lang.with(|lang| {
                        offer_cards.with(|offer| {
                            redraft_cards
                                .with(|redraft| list_model(tr, lang, &d.list, offer, redraft))
                        })
                    })
                })
            });
            if fresh.is_some() {
                return fresh;
            }
        }
        prev.cloned().flatten()
    });
    let title = move || model.with(|m| m.as_ref().map(|m| m.title.clone()).unwrap_or_default());
    let sub = move || model.with(|m| m.as_ref().map(|m| m.sub.clone()).unwrap_or_default());
    let body = move || {
        list_body_view(model.with(|m| m.as_ref().map(|m| m.body.clone()).unwrap_or_default()))
    };
    let root_class = panel_root_class(PanelName::Arena, "");

    view! {
        <div id="arena-draft-panel" class=root_class node_ref=panel_ref>
            <div class="panel-header">
                <div class="panel-title-row">
                    <span class="panel-title" id="arena-draft-title">{title}</span>
                </div>
                <div class="panel-sub-row">
                    <span class="panel-sub" id="arena-draft-sub">{sub}</span>
                </div>
            </div>
            <div class="panel-body" id="arena-draft-body">{body}</div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use hm_contract::types::UiText;
    use serde_json::json;

    use super::*;
    use crate::overlay::arena::tr_with;

    const ZH: &[(&str, &str)] = &[
        ("overlay.arenaDraft", "竞技场选秀"),
        ("arena.offerPackage", "礼包"),
        ("arena.packageTip", "整组评分：父卡与礼包子卡的均值 / 最低"),
        ("arena.redraftTitle", "重抽参考"),
        ("arena.redraftTip", "只按云端胜率排，仅供参考"),
        ("arena.redraftSub", "最低的 {n} 张可考虑替换"),
        ("arena.redraftReplace", "可考虑替换"),
        ("arena.redraftReplaceN", "可考虑替换 {n} 张"),
        ("arena.offerRecommended", "推荐"),
        ("arena.offerScore", "评分 {n}"),
        ("cloud.wr", "{n}%"),
        ("arena.offerWaiting", "等待选牌"),
        ("arena.statsMissNoData", "本卡池暂无统计"),
    ];

    fn offer_cards() -> Vec<ArenaOfferCard> {
        serde_json::from_value(json!([
            { "cardId": "LEG_A", "name": "传说 A", "cost": 5, "wr": 52.3, "wrTone": "wr-mid", "rarity": "LEGENDARY" },
            { "cardId": "A_1", "name": "", "cost": 1, "isPackageCard": true, "packageOf": "LEG_A" },
            { "cardId": "LEG_B", "name": "传说 B", "cost": 6, "wr": 57.0, "wrTone": "wr-high", "recommended": true, "rarity": "LEGENDARY" },
            { "cardId": "LEG_C", "name": "传说 C", "cost": 4, "wr": 41.0, "wrTone": "wr-low", "lowData": true, "rarity": "MYTHIC" }
        ]))
        .expect("候选卡样例")
    }

    fn redraft_cards() -> Vec<ArenaRedraftCardVM> {
        serde_json::from_value(json!([
            { "cardId": "W1", "name": "弱卡一", "cost": 2, "count": 2, "score": 41.0, "replaceCount": 2 },
            { "cardId": "W2", "name": "弱卡二", "cost": 3, "count": 1, "score": 42.0, "replaceCount": 1, "lowData": true },
            { "cardId": "S1", "name": "强卡", "cost": 4, "count": 1, "score": 60.0 }
        ]))
        .expect("重抽卡样例")
    }

    /// `fmtPlural(key, n)`（不带别的变量）。
    fn plural(key: &str, n: i64) -> UiText {
        UiText {
            key: Some(key.to_owned()),
            plural: Some(n),
            ..UiText::default()
        }
    }

    fn redraft_vm() -> ArenaDraftRedraftVM {
        ArenaDraftRedraftVM {
            sub: plural("arena.redraftSub", 5),
            rows: vec![
                ArenaDraftRedraftRowVM {
                    card_id: "W1".to_owned(),
                    right: Some(plural("arena.redraftReplaceN", 2)),
                    pct: UiText::raw("41.0"),
                    tip: Some(UiText::raw("41% · 可考虑替换")),
                },
                ArenaDraftRedraftRowVM {
                    card_id: "W2".to_owned(),
                    right: Some(UiText::key("arena.redraftReplace")),
                    pct: UiText::raw("42.0"),
                    tip: None,
                },
                ArenaDraftRedraftRowVM {
                    card_id: "S1".to_owned(),
                    right: None,
                    pct: UiText::raw("60.0"),
                    tip: None,
                },
            ],
        }
    }

    fn offer_rows() -> Vec<ArenaDraftRowVM> {
        vec![
            ArenaDraftRowVM {
                card_id: "LEG_A".to_owned(),
                right: Some(UiText::with_vars(
                    "arena.offerScore",
                    [("n", UiText::raw("52.3"))],
                )),
                pct: Some(UiText::with_vars("cloud.wr", [("n", UiText::raw("52"))])),
                tip: Some(UiText::raw("入组胜率 · 52%")),
                package: Some(UiText::raw("整组 均 52.3 · 低 47.0")),
            },
            ArenaDraftRowVM {
                card_id: "A_1".to_owned(),
                ..ArenaDraftRowVM::default()
            },
            ArenaDraftRowVM {
                card_id: "LEG_B".to_owned(),
                right: Some(UiText::key("arena.offerRecommended")),
                pct: Some(UiText::with_vars("cloud.wr", [("n", UiText::raw("57"))])),
                tip: Some(UiText::raw("入组胜率 · 57%")),
                package: None,
            },
            ArenaDraftRowVM {
                card_id: "LEG_C".to_owned(),
                pct: Some(UiText::with_vars("cloud.wr", [("n", UiText::raw("41"))])),
                ..ArenaDraftRowVM::default()
            },
        ]
    }

    /// 线上字面量就是 CSS 类名：const 表与 serde 名逐个对拍。
    #[test]
    fn wr_tone_class_matches_wire_literal() {
        for tone in [WrTone::High, WrTone::Mid, WrTone::Low] {
            let wire = serde_json::to_value(tone).expect("序列化");
            assert_eq!(wire.as_str(), Some(wr_tone_class(tone)));
        }
    }

    #[test]
    fn gem_class_whitelists_rarity() {
        assert_eq!(gem_class(None), "gem");
        assert_eq!(gem_class(Some("LEGENDARY")), "gem r-legendary");
        assert_eq!(gem_class(Some("FREE")), "gem r-free");
        assert_eq!(gem_class(Some("MYTHIC")), "gem");
        assert_eq!(gem_class(Some("epic")), "gem");
    }

    /// TS `renderArenaDraftListPanel` 候选支：行类按推荐 / 样本少 / 礼包子卡的先后补；推荐补 `i-ok-f` 标记（不加 `.cnt.best`）；
    /// `.pct` 恒有、有胜率才挂色阶类与提示；样本少在胜率后补 ○；礼包子卡行尾「礼包」、父卡行尾整组分（IR2-E-19 宝石按稀有度）。
    #[test]
    fn offer_rows_follow_ts_slots() {
        let tr = tr_with(ZH);
        let vm = ArenaDraftListVM {
            kind: ArenaDraftListKind::Offer,
            sub: Some(UiText::raw("地下竞技场 · 全职业样本")),
            rows: offer_rows(),
            ..ArenaDraftListVM::default()
        };
        let model = list_model(tr, "zh-CN", &vm, &offer_cards(), &[]);
        assert_eq!(model.title, "竞技场选秀");
        assert_eq!(model.sub, "地下竞技场 · 全职业样本");
        let ListBody::Offer {
            stats_miss,
            rows,
            redraft,
        } = model.body
        else {
            panic!("offer 支");
        };
        assert_eq!(stats_miss, None);
        assert_eq!(redraft, None);
        let classes: Vec<_> = rows.iter().map(|r| r.class.as_str()).collect();
        assert_eq!(
            classes,
            [
                "row",
                "row arena-offer-package",
                "row arena-offer-best",
                "row arena-offer-low-data",
            ]
        );
        let [a, child, b, c] = rows.as_slice() else {
            panic!("四行");
        };
        assert_eq!(a.card_id.as_deref(), Some("LEG_A"));
        assert_eq!(
            (a.gem.as_str(), a.cost.as_str(), a.name.as_str()),
            ("gem r-legendary", "5", "传说 A")
        );
        assert_eq!(a.right, "评分 52.3");
        assert_eq!(
            (a.pct.as_str(), a.pct_class.as_str()),
            ("52%", "pct wr-mid")
        );
        assert_eq!(a.pct_tip.as_deref(), Some("入组胜率 · 52%"));
        assert_eq!(
            a.package_score,
            Some((
                "整组 均 52.3 · 低 47.0".to_owned(),
                "整组评分：父卡与礼包子卡的均值 / 最低".to_owned()
            ))
        );
        assert_eq!((a.mark, a.low, a.redraft), (None, false, false));
        // 礼包子卡：名字空回退 id；没有胜率 → `.pct` 空槽、不挂色阶与提示
        assert_eq!(child.name, "A_1");
        assert_eq!(
            (
                child.pct.as_str(),
                child.pct_class.as_str(),
                child.pct_tip.as_deref()
            ),
            ("", "pct", None)
        );
        assert_eq!(child.package_mark.as_deref(), Some("礼包"));
        assert_eq!(child.package_score, None);
        assert_eq!(child.right, "");
        // 推荐：i-ok-f 标记 + 行类，右侧写「推荐」
        assert_eq!((b.mark, b.right.as_str()), (Some("#i-ok-f"), "推荐"));
        assert_eq!(b.pct_class, "pct wr-high");
        // 样本少：○ 跟在胜率后；白名单外稀有度不拼类
        assert!(c.low);
        assert_eq!(
            (c.pct_class.as_str(), c.gem.as_str()),
            ("pct wr-low", "gem")
        );
    }

    /// 统计全缺：列表顶上一行说明、牌照常列出；重抽中尾部接重抽参考分节——标了的行补 `arena-redraft-replace` 与 `i-warn-f`，
    /// 行级提示照宿主，样本少在分数后补 ○，没标的行不补。
    #[test]
    fn stats_miss_note_and_trailing_redraft_section() {
        let tr = tr_with(ZH);
        let vm = ArenaDraftListVM {
            kind: ArenaDraftListKind::Offer,
            stats_miss: Some(UiText::key("arena.statsMissNoData")),
            rows: offer_rows(),
            redraft: Some(redraft_vm()),
            ..ArenaDraftListVM::default()
        };
        let model = list_model(tr, "zh-CN", &vm, &offer_cards(), &redraft_cards());
        assert_eq!(model.sub, "", "副标题缺省写空");
        let ListBody::Offer {
            stats_miss,
            rows,
            redraft,
        } = model.body
        else {
            panic!("offer 支");
        };
        assert_eq!(stats_miss.as_deref(), Some("本卡池暂无统计"));
        assert_eq!(rows.len(), 4);
        let section = redraft.expect("重抽中尾部缺重抽参考");
        assert_eq!(section.title, "重抽参考");
        assert_eq!(section.tip.as_deref(), Some("只按云端胜率排，仅供参考"));
        assert_eq!(section.sub, "最低的 5 张可考虑替换");
        let [w1, w2, s1] = section.rows.as_slice() else {
            panic!("三行");
        };
        assert_eq!(
            (w1.class.as_str(), w1.mark, w1.redraft),
            ("row arena-redraft-replace", Some("#i-warn-f"), true)
        );
        assert_eq!(
            (w1.right.as_str(), w1.pct.as_str()),
            ("可考虑替换 2 张", "41.0")
        );
        assert_eq!(w1.tip.as_deref(), Some("41% · 可考虑替换"));
        assert_eq!(
            (w1.gem.as_str(), w1.cost.as_str(), w1.name.as_str()),
            ("gem", "2", "弱卡一")
        );
        assert_eq!(
            (w2.right.as_str(), w2.low, w2.tip.as_deref()),
            ("可考虑替换", true, None)
        );
        assert_eq!(
            (s1.class.as_str(), s1.mark, s1.right.as_str()),
            ("row", None, "")
        );
        assert_eq!(
            (s1.pct_class.as_str(), s1.pct_tip.as_deref()),
            ("pct", None)
        );
    }

    /// 等待卡（五档原因由宿主给）与「只有重抽参考」两支；redraft 支缺分节时正文留空（不在前端改判）。
    #[test]
    fn waiting_and_redraft_only_bodies() {
        let tr = tr_with(ZH);
        let waiting = ArenaDraftListVM {
            kind: ArenaDraftListKind::Waiting,
            waiting: Some(UiText::key("arena.offerWaiting")),
            ..ArenaDraftListVM::default()
        };
        assert_eq!(
            list_model(tr, "zh-CN", &waiting, &[], &[]).body,
            ListBody::Waiting {
                title: "竞技场选秀".to_owned(),
                state: "等待选牌".to_owned(),
            }
        );
        let only = ArenaDraftListVM {
            kind: ArenaDraftListKind::Redraft,
            redraft: Some(redraft_vm()),
            ..ArenaDraftListVM::default()
        };
        let ListBody::Redraft(section) = list_model(tr, "zh-CN", &only, &[], &redraft_cards()).body
        else {
            panic!("redraft 支");
        };
        assert_eq!(section.rows.len(), 3);
        let hollow = ArenaDraftListVM {
            kind: ArenaDraftListKind::Redraft,
            ..ArenaDraftListVM::default()
        };
        assert_eq!(
            list_model(tr, "zh-CN", &hollow, &[], &[]).body,
            ListBody::Empty
        );
    }

    /// 行与卡表按下标对齐；下标处 id 对不上时按 id 找，找不到则名字回退 id、费用写 0。
    #[test]
    fn rows_align_by_card_id_when_index_drifts() {
        let cards = offer_cards();
        assert_eq!(
            aligned(&cards, 2, "LEG_B", offer_card_id).map(|c| c.cost),
            Some(6)
        );
        assert_eq!(
            aligned(&cards, 0, "LEG_C", offer_card_id).map(|c| c.cost),
            Some(4)
        );
        assert!(aligned(&cards, 0, "NOPE", offer_card_id).is_none());
        let tr = tr_with(ZH);
        let row = ArenaDraftRowVM {
            card_id: "NOPE".to_owned(),
            ..ArenaDraftRowVM::default()
        };
        let lone = offer_row(tr, "zh-CN", &row, None);
        assert_eq!(
            (lone.name.as_str(), lone.cost.as_str(), lone.class.as_str()),
            ("NOPE", "0", "row")
        );
        let blank = ArenaDraftRowVM::default();
        assert_eq!(
            offer_row(tr, "zh-CN", &blank, None).card_id,
            None,
            "空 id 不写 data-card-id"
        );
    }

    /// R-6：列表只订阅 `hs` 里两张卡表的投影——`hs` 其余字段（这里拿 `scene` 代表心跳类字段；`appVersion` 不在悬浮层投影里）变了投影等值，
    /// Memo 不通知、不重算整张 ListModel；卡表本身变了投影跟着变。缺 `hs` / 缺卡表时为空表。
    #[test]
    fn hs_projections_only_follow_the_two_card_lists() {
        use hm_contract::types::{ArenaOfferVM, ArenaRedraftVM};
        let hs = HsVM {
            arena_offer: Some(ArenaOfferVM {
                cards: offer_cards(),
                ..ArenaOfferVM::default()
            }),
            arena_redraft: Some(ArenaRedraftVM {
                cards: redraft_cards(),
                ..ArenaRedraftVM::default()
            }),
            ..HsVM::default()
        };
        assert_eq!(offer_cards_of(Some(&hs)), offer_cards());
        assert_eq!(redraft_cards_of(Some(&hs)), redraft_cards());
        let beat = HsVM {
            scene: Some("GAMEPLAY".to_owned()),
            ..hs.clone()
        };
        assert_ne!(beat, hs);
        assert_eq!(offer_cards_of(Some(&beat)), offer_cards_of(Some(&hs)));
        assert_eq!(redraft_cards_of(Some(&beat)), redraft_cards_of(Some(&hs)));
        assert!(offer_cards_of(None).is_empty());
        assert!(redraft_cards_of(Some(&HsVM::default())).is_empty());

        // 接线锁：`model` 读两份投影，不再直接订阅整个 `hs`
        let src = include_str!("list.rs");
        let root = &src[src.find("pub(super) fn list_root(").expect("list_root")..];
        let root = &root[..root.find("\n}\n").expect("list_root 结尾")];
        let model = &root[root.find("let model = Memo::new(").expect("model")..];
        let model = &model[..model.find("\n    });\n").expect("model 结尾")];
        assert!(model.contains("offer_cards.with(") && model.contains("redraft_cards"));
        assert!(!model.contains("frame.hs"), "model 不订阅整个 hs");
    }
}
