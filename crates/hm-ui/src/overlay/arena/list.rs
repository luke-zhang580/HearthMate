//! 独立竞技场窗的列表面板 `#arena-draft-panel`：候选列表与重抽参考分节。
//!
//! 只读 `ArenaDraftVM.list`（三支：等待卡 / 候选行 / 只有重抽参考）；候选行与 `hs.arenaOffer.cards`、重抽行与
//! `hs.arenaRedraft.cards` 同序一一对应（契约约定），名字 / 费用 / 稀有度 / `wrTone` / 推荐 / 样本少 / 礼包子卡 /
//! 替换张数读那张卡，其余（右侧、胜率格、提示、整组分、副标题）读 VM。
//!
//! 行复用 `card_row::row_shell` 骨架，另填这里专用的类、标记与尾部节点，不直接使用
//! `components::card_row::CardRow` 组件：标记槽使用 `<span class="marks">`，推荐只加行类、不加 `.cnt.best`，
//! 行尾另接两枚 span。行骨架与 `CardRow` 共用
//! （`card_row::row_shell` / `single_mark`），[`row_view`] 只填这几项（主窗竞技场页的两行行另写，`pages/arena.rs`
//! `two_line_row_view`）。
//! 面板根节点的 style（独立窗铺满、字号）归 `layout::bind_panel`，这里不写。

use hm_contract::arena_draft::{
    ArenaDraftCondition, ArenaDraftConditionalOption, ArenaDraftListKind, ArenaDraftListVM,
    ArenaDraftRedraftRowVM, ArenaDraftRedraftVM, ArenaDraftRowVM, ArenaDraftedCardVM,
};
use leptos::prelude::*;

use super::{text, text_opt};
use crate::components::card_row::{row_shell, single_mark, RowAttrs, RowRef, RowSlots};
use crate::i18n::Tr;
use crate::overlay::ctx::{panel_root_class, use_overlay, PanelName};
use crate::overlay::frame::OvlHs as HsVM;
use crate::overlay::frame::{OvlOfferCard as ArenaOfferCard, OvlRedraftCard as ArenaRedraftCardVM};
use crate::overlay::layout::bind_panel;

/* ───────────────────────── 模型（纯函数，原生单测） ───────────────────────── */

/// 列表里的一行卡牌（候选行与重抽行同形，差异都在字段里）。
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ListRow {
    /// 行根 class：`row` + `arena-offer-best` / `arena-offer-package` / `arena-redraft-replace`
    pub class: String,
    /// `data-card-id` 与卡图背景；空 id 不写
    pub card_id: Option<String>,
    /// 重抽参考行（`data-redraft-card="1"`）
    pub redraft: bool,
    /// 行级 `data-tip` / `title`（重抽行）
    pub tip: Option<String>,
    /// `.gem` 的 class（稀有度白名单）
    pub gem: String,
    /// 宝石里的费用，按整数十进制输出。
    pub cost: String,
    /// 卡名；空名回退卡牌 id。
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
    Waiting {
        title: String,
        state: String,
    },
    /// 候选行：统计全缺时顶上一行说明，重抽中尾部接重抽参考
    Offer {
        stats_miss: Option<String>,
        rows: Vec<ListRow>,
        redraft: Option<RedraftSection>,
    },
    /// 没有三选一、只有重抽参考
    Redraft(RedraftSection),
    Ready,
}

/// 整块面板的内容（标题 / 副标题 / 正文）。
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ListModel {
    pub title: String,
    pub sub: String,
    pub body: ListBody,
}

/// 稀有度白名单：未知值不拼 class。
const RARITIES: [&str; 5] = ["FREE", "COMMON", "RARE", "EPIC", "LEGENDARY"];

/// `.gem` 的 class 由稀有度白名单决定；这里不传品质与费用变化。
fn gem_class(rarity: Option<&str>) -> String {
    match rarity.filter(|r| RARITIES.contains(r)) {
        Some(r) => format!("gem r-{}", r.to_ascii_lowercase()),
        None => "gem".to_owned(),
    }
}

/// 卡名非空时用名字，否则用卡牌 id。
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

/// 候选卡牌转换为列表行。
fn offer_row(tr: Tr, lang: &str, row: &ArenaDraftRowVM, card: Option<&ArenaOfferCard>) -> ListRow {
    let recommended = card.and_then(|c| c.recommended) == Some(true);
    let package_card = card.and_then(|c| c.is_package_card) == Some(true);
    let mut class = String::from("row");
    if recommended {
        class.push_str(" arena-offer-best");
    }
    if package_card {
        class.push_str(" arena-offer-package");
    }
    // 有胜率时才给 `.pct` 挂色阶类；缺胜率时保留空槽。
    let mut pct_class = String::from("pct");
    if let Some(tone) = card.and_then(|c| c.wr.and(c.wr_tone)) {
        pct_class.push(' ');
        pct_class.push_str(tone.as_str());
    }
    ListRow {
        class,
        card_id: Some(row.card_id.clone()).filter(|id| !id.is_empty()),
        redraft: false,
        tip: row
            .tip
            .as_ref()
            .filter(|_| row.card_id.starts_with("HERO_") || row.pct.is_none())
            .and_then(|tip| text_opt(tr, lang, Some(tip))),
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
        package_mark: package_card.then(|| tr.get("arena.offerPackage")),
        package_score: text_opt(tr, lang, row.package.as_ref())
            .map(|score| (score, tr.get("arena.packageTip"))),
    }
}

/// 重抽参考卡牌转换为列表行。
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

/// 本帧 `hs` 里三选一候选卡表的投影（列表只订阅它，`hs` 其余字段变化不重算整张 [`ListModel`]）。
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

/// `ArenaDraftListVM` 与本帧 `hs` 的候选、重抽卡表共同决定面板内容。
pub(super) fn list_model(
    tr: Tr,
    lang: &str,
    vm: &ArenaDraftListVM,
    offer: &[ArenaOfferCard],
    redraft: &[ArenaRedraftCardVM],
) -> ListModel {
    let section = |r: &ArenaDraftRedraftVM| redraft_section(tr, lang, r, redraft);
    let body = match vm.kind {
        ArenaDraftListKind::Ready => ListBody::Ready,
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
        title: tr.get(if vm.kind == ArenaDraftListKind::Ready {
            "arena.readyDeck"
        } else {
            "overlay.arenaDraft"
        }),
        sub: text_opt(tr, lang, vm.sub.as_ref()).unwrap_or_default(),
        body,
    }
}

/* ───────────────────────── 视图 ───────────────────────── */

/// 卡牌行的槽位顺序为 `[.shade][.gem][.name > span][.marks][.cnt][.pct]`，随后接两枚尾部 span。
#[inline(never)]
fn row_view(r: ListRow) -> AnyView {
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
        package_mark,
        package_score,
    } = r;
    // Hero rows already carry the full guide. Let the name inherit that anchor,
    // while keeping truncated name tooltips active on regular Arena cards.
    let is_hero = card_id
        .as_deref()
        .is_some_and(|id| id.starts_with("HERO_") && !id.ends_with("bp"));
    let name_tip = (redraft || tip.is_none() || !is_hero)
        .then(|| name.clone())
        .filter(|n| !n.is_empty());
    let pct_title = pct_tip.clone();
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
    let tail = view! {
        <div class=pct_class data-tip=pct_tip title=pct_title>
            {pct}
        </div>
        {package_mark}
        {package_score}
    };
    row_shell(
        RowAttrs {
            class: row_class,
            card_id,
            tip: tip.clone(),
            title: tip,
            redraft,
            ..RowAttrs::default()
        },
        RowSlots {
            gem_class: gem,
            gem: Some(cost),
            after_gem: None,
            name,
            name_tip,
            marks: mark.map(|href| single_mark(href.to_owned()).into_any()),
            before_cnt: None,
            cnt: Some(("cnt".to_owned(), right)),
            tail: Some(tail.into_any()),
        },
        RowRef::default(),
    )
    .into_any()
}

#[derive(Clone, Default, PartialEq)]
struct DraftLink {
    drafted: bool,
    ids: Vec<String>,
    discard_ids: Vec<String>,
    conditional: Vec<ArenaDraftConditionalOption>,
}

impl DraftLink {
    fn from_option(id: &str, drafted: &[ArenaDraftedCardVM]) -> Self {
        let mut link = Self {
            drafted: true,
            ..Self::default()
        };
        for card in drafted {
            if card.linked_options.iter().any(|option| option == id) {
                link.ids.push(card.card_id.clone());
            }
            if card.discard_options.iter().any(|option| option == id) {
                link.discard_ids.push(card.card_id.clone());
            }
            link.conditional.extend(
                card.conditional_options
                    .iter()
                    .filter(|option| option.card_id == id)
                    .map(|option| ArenaDraftConditionalOption {
                        card_id: card.card_id.clone(),
                        condition: option.condition,
                    }),
            );
        }
        link
    }

    fn from_drafted(card: &ArenaDraftedCardVM) -> Self {
        Self {
            drafted: false,
            ids: card.linked_options.clone(),
            discard_ids: card.discard_options.clone(),
            conditional: card.conditional_options.clone(),
        }
    }
}

#[derive(Clone, Copy)]
struct DraftHover {
    pointer: RwSignal<Option<DraftLink>>,
    focus: RwSignal<Option<DraftLink>>,
    game: Memo<Option<DraftLink>>,
    tr: Tr,
}

#[inline(never)]
fn linked_row(mut row: ListRow, link: DraftLink, hover: DraftHover) -> AnyView {
    let id = row.card_id.clone();
    let drafted = !link.drafted;
    let mut notes = Vec::new();
    if !link.discard_ids.is_empty() {
        notes.push(hover.tr.get("arena.discardLink"));
    }
    for (condition, key) in [
        (ArenaDraftCondition::WeaponSlot, "arena.weaponSlotLink"),
        (ArenaDraftCondition::HeroAttackBonus, "arena.heroAttackLink"),
        (
            ArenaDraftCondition::DiscoverThenCast,
            "arena.discoverThenCastLink",
        ),
        (ArenaDraftCondition::ObtainCoin, "arena.obtainCoinLink"),
        (ArenaDraftCondition::HoldCoin, "arena.holdCoinLink"),
        (ArenaDraftCondition::UpgradeCoin, "arena.upgradeCoinLink"),
        (
            ArenaDraftCondition::GenerateOutcast,
            "arena.generateOutcastLink",
        ),
        (ArenaDraftCondition::DrawOutcast, "arena.drawOutcastLink"),
        (ArenaDraftCondition::ControlMech, "arena.controlMechLink"),
        (
            ArenaDraftCondition::ControlMurloc,
            "arena.controlMurlocLink",
        ),
        (
            ArenaDraftCondition::ProvideTreant,
            "arena.provideTreantLink",
        ),
        (ArenaDraftCondition::RandomPirate, "arena.randomPirateLink"),
        (
            ArenaDraftCondition::ObtainEnemyTargetSpell,
            "arena.macawSpellLink",
        ),
        (
            ArenaDraftCondition::TargetEnemyWithQuickdraw,
            "arena.macawWithQuickdrawLink",
        ),
        (
            ArenaDraftCondition::TargetEnemyWithoutQuickdraw,
            "arena.macawWithoutQuickdrawLink",
        ),
    ] {
        if link
            .conditional
            .iter()
            .any(|option| option.condition == condition)
        {
            notes.push(hover.tr.get(key));
        }
    }
    if !notes.is_empty() {
        if let Some(tip) = row.tip.take() {
            notes.insert(0, tip);
        }
        row.tip = Some(notes.join(" · "));
    }
    let link =
        (!link.ids.is_empty() || !link.discard_ids.is_empty() || !link.conditional.is_empty())
            .then_some(link);
    let focus = link.clone();
    let tab = link.is_some().then_some("0");
    let class = move || {
        hover.pointer.with(|pointer| {
            hover.focus.with(|focus| {
                let game = hover.game.read();
                let mut cls = String::from("arena-draft-link");
                if let Some((active, id)) = pointer
                    .as_ref()
                    .or(game.as_ref())
                    .or(focus.as_ref())
                    .filter(|l| l.drafted == drafted)
                    .zip(id.as_ref())
                {
                    let condition = active.conditional.iter().find(|o| &o.card_id == id);
                    let slot_conflict =
                        condition.is_some_and(|o| o.condition == ArenaDraftCondition::WeaponSlot);
                    let supports = active.ids.contains(id);
                    if supports {
                        cls.push_str(" arena-draft-linked");
                    }
                    if active.discard_ids.contains(id) {
                        cls.push_str(" arena-draft-discard");
                    }
                    if slot_conflict {
                        cls.push_str(" arena-draft-weapon-slot");
                    }
                    if condition.is_some() && !slot_conflict && !supports {
                        cls.push_str(" arena-draft-conditional");
                    }
                }
                cls
            })
        })
    };
    view! {
        <div
            class=class
            tabindex=tab
            on:pointerenter=move |_| hover.pointer.set(link.clone())
            on:pointerleave=move |_| hover.pointer.set(None)
            on:focus=move |_| hover.focus.set(focus.clone())
            on:blur=move |_| hover.focus.set(None)
        >
            {row_view(row)}
        </div>
    }
    .into_any()
}

fn drafted_row(card: ArenaDraftedCardVM) -> ListRow {
    ListRow {
        class: "row".to_owned(),
        card_id: Some(card.card_id),
        redraft: false,
        tip: None,
        gem: gem_class(card.rarity.as_deref()),
        cost: card.cost.to_string(),
        name: card.name,
        mark: None,
        right: card.count.to_string(),
        pct: String::new(),
        pct_class: "pct".to_owned(),
        pct_tip: None,
        package_mark: None,
        package_score: None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReadySort {
    Card,
    PickRate,
    Impact,
}

#[inline(never)]
fn ready_sort_button(
    column: ReadySort,
    label: String,
    order: ReadySort,
    descending: bool,
    sort: RwSignal<(ReadySort, bool)>,
) -> AnyView {
    let direction = if column != order {
        "↕"
    } else if descending {
        "↓"
    } else {
        "↑"
    };
    view! {
        <button type="button" aria-pressed=(column == order).to_string()
            on:click=move |_| sort.update(|(active, descending)| {
                *descending = if *active == column { !*descending } else { column != ReadySort::Card };
                *active = column;
            })>{label}<span aria-hidden="true">{direction}</span></button>
    }
    .into_any()
}

#[inline(never)]
fn ready_deck_view(
    tr: Tr,
    mut drafted: Vec<ArenaDraftedCardVM>,
    sort: RwSignal<(ReadySort, bool)>,
) -> AnyView {
    let total: i64 = drafted.iter().map(|card| card.count).sum();
    let pick_label = tr.get("arena.offerPickRateLabel");
    let impact_label = tr.get("arena.readyDeckImpact");
    let complete = total >= 30;
    let heading = if complete {
        tr.fmt("arena.readyDeckCount", &[("n", &total.to_string())])
    } else {
        tr.get("arena.readyDeckIncomplete")
    };
    let (order, descending) = sort.get();
    if order == ReadySort::Card {
        if descending {
            drafted.reverse();
        }
    } else {
        let value = |row: &ArenaDraftedCardVM| match order {
            ReadySort::PickRate => row.pick_rate,
            _ => row.deck_impact,
        };
        drafted.sort_by(|a, b| match (value(a), value(b)) {
            (Some(a), Some(b)) if descending => b.total_cmp(&a),
            (Some(a), Some(b)) => a.total_cmp(&b),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        });
    }
    let rows = drafted
        .into_iter()
        .map(|card| {
            let pick = card.pick_rate.map_or_else(
                || "—".to_owned(),
                |v| format!("{}%", crate::pages::to_fixed(v, 1)),
            );
            let impact = card.deck_impact.map_or_else(
                || "—".to_owned(),
                |v| {
                    let body = crate::pages::to_fixed(v, 2);
                    if body.starts_with('-') {
                        body
                    } else {
                        format!("+{body}")
                    }
                },
            );
            let impact_tip = text_opt(tr, "", card.deck_impact_tip.as_ref())
                .or_else(|| card.deck_impact.map(|_| tr.get("arena.readyDeckImpactTip")));
            let pick_tip = text_opt(tr, "", card.pick_rate_tip.as_ref());
            let pick_title = pick_tip.clone();
            let impact_title = impact_tip.clone();
            let tail = view! {
                <div class="arena-ready-stats">
                    <span data-tip=pick_tip title=pick_title>{pick}</span>
                    <span class:wr-high=card.deck_impact.is_some_and(|v| v >= 1.0)
                          class:wr-low=card.deck_impact.is_some_and(|v| v <= -1.0)
                          data-tip=impact_tip title=impact_title>{impact}</span>
                </div>
            };
            let count = (complete && card.count > 1)
                .then(|| ("cnt".to_owned(), format!("×{}", card.count)));
            let row = drafted_row(card);
            let name_tip = Some(row.name.clone());
            row_shell(
                RowAttrs {
                    class: "row arena-ready-card".to_owned(),
                    card_id: row.card_id,
                    ..Default::default()
                },
                RowSlots {
                    gem_class: row.gem,
                    gem: Some(row.cost),
                    after_gem: None,
                    name: row.name,
                    name_tip,
                    marks: None,
                    before_cnt: None,
                    cnt: count,
                    tail: Some(tail.into_any()),
                },
                RowRef::default(),
            )
        })
        .collect_view();
    view! {
        <div class="sep arena-ready-heading">
            {ready_sort_button(ReadySort::Card, heading, order, descending, sort)}
            <div class="arena-ready-stats">
                {ready_sort_button(ReadySort::PickRate, pick_label, order, descending, sort)}
                {ready_sort_button(ReadySort::Impact, impact_label, order, descending, sort)}
            </div>
        </div>
        {rows}
    }
    .into_any()
}

/// 重抽参考分节。
#[inline(never)]
fn section_view(s: RedraftSection, drafted: &[ArenaDraftedCardVM], hover: DraftHover) -> AnyView {
    let RedraftSection {
        title,
        tip,
        sub,
        rows,
    } = s;
    let tip_title = tip.clone();
    let rows = rows
        .into_iter()
        .map(|row| {
            let link = drafted
                .iter()
                .find(|card| Some(&card.card_id) == row.card_id.as_ref())
                .map_or_else(DraftLink::default, DraftLink::from_drafted);
            linked_row(row, link, hover)
        })
        .collect_view();
    (
        view! { <div class="sep" data-tip=tip title=tip_title>{title}</div> },
        view! { <div class="arena-redraft-sub">{sub}</div> },
        rows,
    )
        .into_any()
}

/// `#arena-draft-body` 的内容（四支在这里汇合，各支 `.into_any()`）。
fn list_body_view(
    body: ListBody,
    drafted: Vec<ArenaDraftedCardVM>,
    heading: String,
    hover: DraftHover,
    ready_sort: RwSignal<(ReadySort, bool)>,
) -> AnyView {
    let has_redraft = matches!(
        &body,
        ListBody::Redraft(_)
            | ListBody::Offer {
                redraft: Some(_),
                ..
            }
    );
    let options = match body {
        ListBody::Ready => return ready_deck_view(hover.tr, drafted, ready_sort),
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
                .map(|row| {
                    let link = row.card_id.as_ref().map_or_else(DraftLink::default, |id| {
                        DraftLink::from_option(id, &drafted)
                    });
                    linked_row(row, link, hover)
                })
                .collect_view();
            (
                note,
                rows,
                redraft.map(|section| section_view(section, &drafted, hover)),
            )
                .into_any()
        }
        ListBody::Redraft(section) => section_view(section, &drafted, hover),
    };
    let deck = (!has_redraft && !drafted.is_empty()).then(|| {
        let total: i64 = drafted.iter().map(|card| card.count).sum();
        let rows = drafted
            .into_iter()
            .map(|card| {
                let link = DraftLink::from_drafted(&card);
                linked_row(drafted_row(card), link, hover)
            })
            .collect_view();
        view! {
            <div class="sep arena-drafted-heading">{heading}<span>{total}</span></div>
            {rows}
        }
    });
    (options, deck).into_any()
}

/// 面板根节点（`ArenaDraftPanel` 组件体）。
pub(super) fn list_root() -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let frame = ctx.frame;

    let panel_ref = NodeRef::<leptos::html::Div>::new();
    bind_panel(PanelName::Arena, panel_ref, false);

    // 只投影两张卡表：`hs` 其余字段（内存读卡心跳等）变化时投影等值不通知，不重算整张 ListModel。
    // 只在 `model` 读到时才算。
    let offer_cards = Memo::new(move |_| frame.hs.with(|hs| offer_cards_of(hs.as_ref())));
    let redraft_cards = Memo::new(move |_| frame.hs.with(|hs| redraft_cards_of(hs.as_ref())));
    let drafted = Memo::new(move |_| {
        if !ctx.panel_live(PanelName::Arena) {
            return Vec::new();
        }
        frame
            .arena_draft
            .with(|vm| vm.as_ref().map_or_else(Vec::new, |vm| vm.drafted.clone()))
    });
    let game_option = Memo::new(move |_| {
        if !ctx.panel_live(PanelName::Arena) {
            return None;
        }
        frame.hs.with(|hs| {
            let hs = hs.as_ref()?;
            if hs.scene.as_deref() != Some("DRAFT") {
                return None;
            }
            let mem = hs.mem_reader.as_ref()?;
            let id = mem.hover_card_id.as_ref()?;
            let popup = mem.arena_package_popup.as_ref().filter(|p| !p.is_empty());
            let visible = popup.or(mem.arena_choices.as_ref())?;
            visible.contains(id).then(|| id.clone())
        })
    });
    let game = Memo::new(move |_| {
        game_option.with(|id| {
            id.as_ref()
                .map(|id| drafted.with(|cards| DraftLink::from_option(id, cards)))
        })
    });
    let hover = DraftHover {
        game,
        pointer: RwSignal::new(None),
        focus: RwSignal::new(None),
        tr,
    };
    let ready_sort = RwSignal::new((ReadySort::Card, false));
    // 宿主判定面板可见时更新内容，隐藏时保留上一份。
    let model = Memo::new(move |prev: Option<&Option<ListModel>>| {
        if ctx.panel_live(PanelName::Arena) {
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
    let ready = move || {
        model.with(|m| {
            m.as_ref()
                .is_some_and(|m| matches!(m.body, ListBody::Ready))
        })
    };
    Effect::new(move |_| {
        model.with(|_| ());
        drafted.with(|_| ());
        hover.pointer.set(None);
        hover.focus.set(None);
    });
    let body = move || {
        list_body_view(
            model.with(|m| m.as_ref().map(|m| m.body.clone()).unwrap_or_default()),
            drafted.get(),
            tr.get("arena.draftedCards"),
            hover,
            ready_sort,
        )
    };
    let root_class = panel_root_class(PanelName::Arena, "");

    view! {
        <div id="arena-draft-panel" class=root_class node_ref=panel_ref>
            <div class="panel-header" class:arena-ready-header=ready>
                <div class="panel-title-row">
                    <span class="panel-title" id="arena-draft-title">{title}</span>
                </div>
                <div class="panel-sub-row" class:hidden=move || ready()>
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
        ("arena.redraftTip", "按云端入组胜率排序"),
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

    #[test]
    fn gem_class_whitelists_rarity() {
        assert_eq!(gem_class(None), "gem");
        assert_eq!(gem_class(Some("LEGENDARY")), "gem r-legendary");
        assert_eq!(gem_class(Some("FREE")), "gem r-free");
        assert_eq!(gem_class(Some("MYTHIC")), "gem");
        assert_eq!(gem_class(Some("epic")), "gem");
    }

    /// 候选行按推荐与礼包子卡补类；推荐补 `i-ok-f`，不加 `.cnt.best`。
    /// `.pct` 槽常驻，文字和提示读取宿主；有胜率与色档时才加色阶类。礼包子卡与父卡分别显示礼包标记、整组分。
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
                "row",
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
        assert_eq!((a.mark, a.redraft), (None, false));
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
        // 样本少的牌照常显示胜率、不挂标记；白名单外稀有度不拼类
        assert_eq!(
            (c.pct_class.as_str(), c.gem.as_str()),
            ("pct wr-low", "gem")
        );
    }

    /// 统计全缺：列表顶上一行说明、牌照常列出；重抽中尾部接重抽参考分节——标了的行补 `arena-redraft-replace` 与 `i-warn-f`，
    /// 行级提示照宿主，没标的行不补。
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
        assert_eq!(section.tip.as_deref(), Some("按云端入组胜率排序"));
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
        assert_eq!((w2.right.as_str(), w2.tip.as_deref()), ("可考虑替换", None));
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

    /// 列表只订阅 `hs` 里两张卡表的投影——`hs` 其余字段（这里拿 `scene` 代表心跳类字段；`appVersion` 不在悬浮层投影里）变了投影等值，
    /// Memo 不通知、不重算整张 ListModel；卡表本身变了投影跟着变。缺 `hs` / 缺卡表时为空表。
    #[test]
    fn hs_projections_only_follow_the_two_card_lists() {
        use crate::overlay::frame::{OvlArenaOffer, OvlArenaRedraft};
        let hs = HsVM {
            arena_offer: Some(OvlArenaOffer {
                cards: offer_cards(),
            }),
            arena_redraft: Some(OvlArenaRedraft {
                cards: redraft_cards(),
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
    }
}
