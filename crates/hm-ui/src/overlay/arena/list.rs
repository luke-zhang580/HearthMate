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

use std::cell::RefCell;
use std::rc::Rc;

use hm_contract::arena_draft::{
    ArenaDraftCondition, ArenaDraftConditionalOption, ArenaDraftListKind, ArenaDraftListVM,
    ArenaDraftRedraftRowVM, ArenaDraftRedraftVM, ArenaDraftRowVM, ArenaDraftedCardVM,
};
use hm_contract::types::DeckRunes;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::Element;

use super::{text, text_opt};
use crate::i18n::Tr;
use crate::overlay::ctx::{panel_root_class, use_overlay, PanelName};
use crate::overlay::frame::OvlHs as HsVM;
use crate::overlay::frame::{OvlOfferCard as ArenaOfferCard, OvlRedraftCard as ArenaRedraftCardVM};
use crate::overlay::layout::bind_panel;
use crate::overlay::stage::{dom_card_row, dom_el, dom_svg_use, dom_text, dom_tip};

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
        package_mark: package_card.then(|| tr.get("arena.offerPackage")),
        package_score: text_opt(tr, lang, row.package.as_ref())
            .map(|score| (score, tr.get("arena.packageTip"))),
    }
}

/// 重抽参考卡牌转换为列表行：保留稀有度宝石着色、评分色阶及不可重抽标记。
fn redraft_row(
    tr: Tr,
    lang: &str,
    row: &ArenaDraftRedraftRowVM,
    card: Option<&ArenaRedraftCardVM>,
) -> ListRow {
    let replace = card.and_then(|c| c.replace_count).unwrap_or(0) > 0;
    let locked = card.and_then(|c| c.unredraftable) == Some(true);
    let mut class = String::from("row");
    if replace {
        class.push_str(" arena-redraft-replace");
    }
    if locked {
        class.push_str(" arena-redraft-locked");
    }
    let mut pct_class = String::from("pct");
    if let Some(tone) = card.and_then(|c| c.wr_tone) {
        pct_class.push(' ');
        pct_class.push_str(tone.as_str());
    }
    let right = text_opt(tr, lang, row.right.as_ref()).unwrap_or_else(|| {
        if locked {
            tr.get("arena.redraftLocked")
        } else {
            String::new()
        }
    });
    ListRow {
        class,
        card_id: Some(row.card_id.clone()).filter(|id| !id.is_empty()),
        redraft: true,
        tip: text_opt(tr, lang, row.tip.as_ref()),
        gem: gem_class(card.and_then(|c| c.rarity.as_deref())),
        cost: card.map_or(0, |c| c.cost).to_string(),
        name: card.map_or_else(
            || row.card_id.clone(),
            |c| display_name(&c.name, &c.card_id),
        ),
        mark: if replace {
            Some("#i-warn-f")
        } else if locked {
            Some("#i-lock")
        } else {
            None
        },
        right,
        pct: text(tr, lang, &row.pct),
        pct_class,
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

fn link_notes(link: &DraftLink, tr: Tr) -> Vec<String> {
    let mut notes = Vec::new();
    if !link.discard_ids.is_empty() {
        notes.push(tr.get("arena.discardLink"));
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
            notes.push(tr.get(key));
        }
    }
    notes
}

type LinkSlot = (Option<String>, bool, Option<DraftLink>);

#[inline(never)]
fn build_list_row_dom(doc: &web_sys::Document, r: &ListRow) -> Option<Element> {
    let row_el = dom_card_row(
        doc,
        &r.class,
        r.card_id.as_deref(),
        &r.gem,
        &r.cost,
        &r.name,
        r.tip.as_deref(),
    )?;
    if r.redraft {
        let _ = row_el.set_attribute("data-redraft-card", "1");
    }
    if let Some(href) = r.mark {
        if let Some(marks) = dom_el(doc, "span", "marks") {
            if let Some(svg) = dom_svg_use(doc, "ic", href) {
                let _ = marks.append_child(&svg);
            }
            let _ = row_el.append_child(&marks);
        }
    }
    if let Some(cnt) = dom_text(doc, "div", "cnt", &r.right) {
        let _ = row_el.append_child(&cnt);
    }
    if let Some(pct_el) = dom_text(doc, "div", &r.pct_class, &r.pct) {
        dom_tip(&pct_el, r.pct_tip.as_deref());
        let _ = row_el.append_child(&pct_el);
    }
    if let Some(pm) = &r.package_mark {
        if let Some(el) = dom_text(doc, "span", "arena-offer-package-mark", pm) {
            let _ = row_el.append_child(&el);
        }
    }
    if let Some((score, score_tip)) = &r.package_score {
        if let Some(el) = dom_text(doc, "span", "arena-offer-package-score", score) {
            dom_tip(&el, Some(score_tip));
            let _ = row_el.append_child(&el);
        }
    }
    Some(row_el)
}

#[inline(never)]
fn wrap_linked_dom(
    doc: &web_sys::Document,
    inner: Element,
    id: Option<String>,
    link: DraftLink,
    links: &mut Vec<LinkSlot>,
) -> Option<Element> {
    let is_drafted = !link.drafted;
    let link_opt =
        (!link.ids.is_empty() || !link.discard_ids.is_empty() || !link.conditional.is_empty())
            .then_some(link);
    let idx = links.len();
    let wrap = dom_el(doc, "div", "arena-draft-link")?;
    let _ = wrap.set_attribute("data-link-idx", &idx.to_string());
    if link_opt.is_some() {
        let _ = wrap.set_attribute("tabindex", "0");
    }
    let _ = wrap.append_child(&inner);
    links.push((id, is_drafted, link_opt));
    Some(wrap)
}

#[inline(never)]
fn append_linked_list_row(
    doc: &web_sys::Document,
    parent: &Element,
    mut row: ListRow,
    link: DraftLink,
    tr: Tr,
    links: &mut Vec<LinkSlot>,
) {
    let id = row.card_id.clone();
    let notes = link_notes(&link, tr);
    if !notes.is_empty() {
        let mut all = notes;
        if let Some(tip) = row.tip.take() {
            all.insert(0, tip);
        }
        row.tip = Some(all.join(" · "));
    }
    let Some(inner) = build_list_row_dom(doc, &row) else {
        return;
    };
    if let Some(wrap) = wrap_linked_dom(doc, inner, id, link, links) {
        let _ = parent.append_child(&wrap);
    }
}

#[inline(never)]
fn sync_link_classes(host: &Element, links: &[LinkSlot], active: Option<&DraftLink>) {
    let Ok(nodes) = host.query_selector_all(".arena-draft-link[data-link-idx]") else {
        return;
    };
    for i in 0..nodes.length() {
        let Some(el) = nodes.get(i).and_then(|n| n.dyn_into::<Element>().ok()) else {
            continue;
        };
        let Some(idx) = el
            .get_attribute("data-link-idx")
            .and_then(|s| s.parse::<usize>().ok())
        else {
            continue;
        };
        let Some((id, is_drafted, _)) = links.get(idx) else {
            continue;
        };
        let mut cls = String::from("arena-draft-link");
        if let Some((act, id)) = active.filter(|l| l.drafted == *is_drafted).zip(id.as_ref()) {
            let condition = act.conditional.iter().find(|o| &o.card_id == id);
            let slot_conflict =
                condition.is_some_and(|o| o.condition == ArenaDraftCondition::WeaponSlot);
            let supports = act.ids.contains(id);
            if supports {
                cls.push_str(" arena-draft-linked");
            }
            if act.discard_ids.contains(id) {
                cls.push_str(" arena-draft-discard");
            }
            if slot_conflict {
                cls.push_str(" arena-draft-weapon-slot");
            }
            if condition.is_some() && !slot_conflict && !supports {
                cls.push_str(" arena-draft-conditional");
            }
        }
        el.set_class_name(&cls);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReadySort {
    Card,
    PickRate,
    Impact,
}

#[inline(never)]
fn make_sort_btn(
    doc: &web_sys::Document,
    col: ReadySort,
    act: &str,
    label: &str,
    order: ReadySort,
    desc: bool,
) -> Option<Element> {
    let arrow = if col != order {
        "↕"
    } else if desc {
        "↓"
    } else {
        "↑"
    };
    let btn = dom_text(doc, "button", "", label)?;
    let _ = btn.set_attribute("type", "button");
    let _ = btn.set_attribute("data-ready-sort", act);
    let _ = btn.set_attribute("aria-pressed", if col == order { "true" } else { "false" });
    if let Some(sp) = dom_text(doc, "span", "", arrow) {
        let _ = sp.set_attribute("aria-hidden", "true");
        let _ = btn.append_child(&sp);
    }
    Some(btn)
}

#[inline(never)]
fn append_arena_summary(
    doc: &web_sys::Document,
    parent: &Element,
    tr: Tr,
    drafted: &[ArenaDraftedCardVM],
    runes: Option<&DeckRunes>,
) {
    let mut buckets = [0_i64; 8];
    let mut total = 0_i64;
    let mut cost_sum = 0_i64;
    let mut impact_sum = 0.0_f64;
    let mut impact_cnt = 0_i64;
    let (mut minions, mut spells, mut weapons, mut locations) = (0_i64, 0_i64, 0_i64, 0_i64);
    for c in drafted {
        let cnt = c.count.max(0);
        total += cnt;
        cost_sum += c.cost.max(0) * cnt;
        if let Some(imp) = c.deck_impact.filter(|v| v.is_finite()) {
            impact_sum += imp * (cnt as f64);
            impact_cnt += cnt;
        }
        let idx = usize::try_from(c.cost.max(0)).unwrap_or(7).min(7);
        buckets[idx] += cnt;
        match c.card_type.as_deref() {
            Some("MINION") => minions += cnt,
            Some("SPELL") => spells += cnt,
            Some("WEAPON") => weapons += cnt,
            Some("LOCATION") => locations += cnt,
            _ => {}
        }
    }
    let peak = buckets.into_iter().max().unwrap_or(0).max(1);
    let Some(box_el) = dom_el(doc, "div", "arena-deck-summary") else {
        return;
    };
    if let Some(hd) = dom_el(doc, "div", "sep arena-drafted-heading") {
        if let Some(l) = dom_text(doc, "span", "", &tr.get("arena.manaCurve")) {
            let _ = hd.append_child(&l);
        }
        let right_txt = if total > 0 {
            let avg = crate::pages::to_fixed(cost_sum as f64 / total as f64, 1);
            format!(
                "{} · {total}/30",
                tr.fmt("arena.avgCost", &[("n", avg.as_str())])
            )
        } else {
            format!("{total}/30")
        };
        if let Some(r) = dom_text(doc, "span", "", &right_txt) {
            let _ = hd.append_child(&r);
        }
        let _ = box_el.append_child(&hd);
    }
    if minions + spells + weapons + locations > 0 {
        if let Some(types_el) = dom_el(doc, "div", "arena-type-summary") {
            let mut items = vec![
                tr.fmt("arena.typeMinion", &[("n", &minions.to_string())]),
                tr.fmt("arena.typeSpell", &[("n", &spells.to_string())]),
            ];
            if weapons > 0 {
                items.push(tr.fmt("arena.typeWeapon", &[("n", &weapons.to_string())]));
            }
            if locations > 0 {
                items.push(tr.fmt("arena.typeLocation", &[("n", &locations.to_string())]));
            }
            for item in items {
                if let Some(chip) = dom_text(doc, "span", "arena-type-chip", &item) {
                    let _ = types_el.append_child(&chip);
                }
            }
            if impact_cnt > 0 {
                let avg_imp = impact_sum / (impact_cnt as f64);
                let num = crate::pages::to_fixed(avg_imp, 1);
                let signed = if num.starts_with('-') || num == "0.0" {
                    num
                } else {
                    format!("+{num}")
                };
                let cls = if avg_imp >= 0.5 {
                    "arena-type-chip arena-deck-impact-pill pos"
                } else if avg_imp <= -0.5 {
                    "arena-type-chip arena-deck-impact-pill neg"
                } else {
                    "arena-type-chip arena-deck-impact-pill"
                };
                let lbl = tr.fmt("arena.avgDeckImpact", &[("val", signed.as_str())]);
                if let Some(chip) = dom_text(doc, "span", cls, &lbl) {
                    let _ = types_el.append_child(&chip);
                }
            }
            let _ = box_el.append_child(&types_el);
        }
    }
    if let Some(r) = runes {
        let mut items = Vec::new();
        if r.blood > 0 {
            items.push((
                "arena-rune-chip blood",
                tr.fmt("arena.runeBlood", &[("count", &r.blood.to_string())]),
            ));
        }
        if r.frost > 0 {
            items.push((
                "arena-rune-chip frost",
                tr.fmt("arena.runeFrost", &[("count", &r.frost.to_string())]),
            ));
        }
        if r.unholy > 0 {
            items.push((
                "arena-rune-chip unholy",
                tr.fmt("arena.runeUnholy", &[("count", &r.unholy.to_string())]),
            ));
        }
        if !items.is_empty() {
            if let Some(runes_el) = dom_el(doc, "div", "arena-runes") {
                for (cls, txt) in items {
                    if let Some(ch) = dom_text(doc, "span", cls, &txt) {
                        let _ = runes_el.append_child(&ch);
                    }
                }
                let _ = box_el.append_child(&runes_el);
            }
        }
    }
    if let Some(curve) = dom_el(doc, "div", "arena-curve") {
        for (cnt, lbl) in buckets
            .into_iter()
            .zip(["0", "1", "2", "3", "4", "5", "6", "7+"])
        {
            let step = if cnt <= 0 {
                0
            } else {
                ((cnt * 8 + peak - 1) / peak).clamp(1, 8)
            };
            if let Some(col) = dom_el(doc, "div", "arena-curve-col") {
                let cnt_txt = if cnt > 0 {
                    cnt.to_string()
                } else {
                    String::new()
                };
                if let Some(c_el) = dom_text(doc, "span", "arena-curve-cnt", &cnt_txt) {
                    let _ = col.append_child(&c_el);
                }
                if let Some(track) = dom_el(doc, "div", "arena-curve-track") {
                    if let Some(bar) = dom_el(doc, "div", "arena-curve-bar") {
                        let _ = bar.set_attribute("data-fill", &step.to_string());
                        let _ = track.append_child(&bar);
                    }
                    let _ = col.append_child(&track);
                }
                if let Some(l_el) = dom_text(doc, "span", "arena-curve-lbl", lbl) {
                    let _ = col.append_child(&l_el);
                }
                let _ = curve.append_child(&col);
            }
        }
        let _ = box_el.append_child(&curve);
    }
    let _ = parent.append_child(&box_el);
}

struct DraftedSecOpts<'a> {
    runes: Option<&'a DeckRunes>,
    heading_override: Option<String>,
    with_hover: bool,
    sort: (ReadySort, bool),
}

#[inline(never)]
fn append_drafted_section(
    doc: &web_sys::Document,
    parent: &Element,
    tr: Tr,
    mut drafted: Vec<ArenaDraftedCardVM>,
    opts: DraftedSecOpts<'_>,
    links: &mut Vec<LinkSlot>,
) {
    let (order, descending) = opts.sort;
    append_arena_summary(doc, parent, tr, &drafted, opts.runes);
    let total: i64 = drafted.iter().map(|card| card.count).sum();
    let heading = opts.heading_override.unwrap_or_else(|| {
        if total >= 30 {
            tr.fmt("arena.readyDeckCount", &[("n", &total.to_string())])
        } else {
            tr.get("arena.readyDeckIncomplete")
        }
    });
    if let Some(hd) = dom_el(doc, "div", "sep arena-ready-heading") {
        if let Some(b) = make_sort_btn(doc, ReadySort::Card, "card", &heading, order, descending) {
            let _ = hd.append_child(&b);
        }
        if let Some(st) = dom_el(doc, "div", "arena-ready-stats") {
            if let Some(b) = make_sort_btn(
                doc,
                ReadySort::PickRate,
                "pick",
                &tr.get("arena.offerPickRateLabel"),
                order,
                descending,
            ) {
                let _ = st.append_child(&b);
            }
            if let Some(b) = make_sort_btn(
                doc,
                ReadySort::Impact,
                "impact",
                &tr.get("arena.readyDeckImpact"),
                order,
                descending,
            ) {
                let _ = st.append_child(&b);
            }
            let _ = hd.append_child(&st);
        }
        let _ = parent.append_child(&hd);
    }
    if order == ReadySort::Card {
        if descending {
            drafted.reverse();
        }
    } else {
        let value = |row: &ArenaDraftedCardVM| match order {
            ReadySort::PickRate => row.pick_rate,
            _ => row.deck_impact,
        };
        crate::pages::sort_by(&mut drafted, |a, b| match (value(a), value(b)) {
            (Some(a), Some(b)) if descending => b.total_cmp(&a),
            (Some(a), Some(b)) => a.total_cmp(&b),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        });
    }
    for card in drafted {
        let link = opts.with_hover.then(|| DraftLink::from_drafted(&card));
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
        let link_tip = link
            .as_ref()
            .map(|l| link_notes(l, tr))
            .filter(|n| !n.is_empty())
            .map(|n| n.join(" · "));
        let gem = gem_class(card.rarity.as_deref());
        let cost = card.cost.to_string();
        let Some(row_el) = dom_card_row(
            doc,
            "row arena-ready-card",
            Some(&card.card_id),
            &gem,
            &cost,
            &card.name,
            link_tip.as_deref(),
        ) else {
            continue;
        };
        if card.count > 1 {
            if let Some(cnt) = dom_text(doc, "div", "cnt", &format!("×{}", card.count)) {
                let _ = row_el.append_child(&cnt);
            }
        }
        if let Some(tail) = dom_el(doc, "div", "arena-ready-stats") {
            if let Some(p_el) = dom_text(doc, "span", "", &pick) {
                dom_tip(&p_el, pick_tip.as_deref());
                let _ = tail.append_child(&p_el);
            }
            let imp_cls = match card.deck_impact {
                Some(v) if v >= 1.0 => "wr-high",
                Some(v) if v <= -1.0 => "wr-low",
                _ => "",
            };
            if let Some(i_el) = dom_text(doc, "span", imp_cls, &impact) {
                dom_tip(&i_el, impact_tip.as_deref());
                let _ = tail.append_child(&i_el);
            }
            let _ = row_el.append_child(&tail);
        }
        match link {
            Some(lk) => {
                if let Some(wrap) = wrap_linked_dom(doc, row_el, Some(card.card_id), lk, links) {
                    let _ = parent.append_child(&wrap);
                }
            }
            None => {
                let _ = parent.append_child(&row_el);
            }
        }
    }
}

#[inline(never)]
fn append_redraft_section(
    doc: &web_sys::Document,
    parent: &Element,
    s: RedraftSection,
    drafted: &[ArenaDraftedCardVM],
    tr: Tr,
    links: &mut Vec<LinkSlot>,
) {
    if let Some(sep) = dom_text(doc, "div", "sep", &s.title) {
        dom_tip(&sep, s.tip.as_deref());
        let _ = parent.append_child(&sep);
    }
    if let Some(sub) = dom_text(doc, "div", "arena-redraft-sub", &s.sub) {
        let _ = parent.append_child(&sub);
    }
    for row in s.rows {
        let link = drafted
            .iter()
            .find(|card| Some(&card.card_id) == row.card_id.as_ref())
            .map_or_else(DraftLink::default, DraftLink::from_drafted);
        append_linked_list_row(doc, parent, row, link, tr, links);
    }
}

struct ListSyncSpec {
    body: ListBody,
    drafted: Vec<ArenaDraftedCardVM>,
    runes: Option<DeckRunes>,
    heading: String,
    ready_sort: (ReadySort, bool),
    stage_shown: bool,
    show_current_options: bool,
}

#[inline(never)]
fn sync_list_body(host: &Element, spec: ListSyncSpec, tr: Tr, links_out: &mut Vec<LinkSlot>) {
    let ListSyncSpec {
        body,
        drafted,
        runes,
        heading,
        ready_sort,
        stage_shown,
        show_current_options,
    } = spec;
    host.set_text_content(None);
    links_out.clear();
    let Some(doc) = host.owner_document() else {
        return;
    };
    match body {
        ListBody::Ready => {
            append_drafted_section(
                &doc,
                host,
                tr,
                drafted,
                DraftedSecOpts {
                    runes: runes.as_ref(),
                    heading_override: None,
                    with_hover: false,
                    sort: ready_sort,
                },
                links_out,
            );
            return;
        }
        ListBody::Empty => {}
        ListBody::Waiting { title, state } => {
            if let Some(card) = dom_el(&doc, "div", "waiting-card") {
                if let Some(hd) = dom_el(&doc, "div", "head") {
                    if let Some(svg) = dom_svg_use(&doc, "ic", "#i-hourglass") {
                        let _ = hd.append_child(&svg);
                    }
                    if let Some(t) = dom_text(&doc, "span", "t", &title) {
                        let _ = hd.append_child(&t);
                    }
                    let _ = card.append_child(&hd);
                }
                if let Some(st) = dom_text(&doc, "div", "state", &state) {
                    let _ = card.append_child(&st);
                }
                let _ = host.append_child(&card);
            }
        }
        ListBody::Offer {
            stats_miss,
            rows,
            redraft,
        } => {
            if let Some(t) = stats_miss {
                if let Some(note) = dom_text(&doc, "div", "placeholder arena-draft-miss-note", &t) {
                    let _ = note.set_attribute("data-state", "info");
                    let _ = host.append_child(&note);
                }
            }
            if (!stage_shown || show_current_options) && !rows.is_empty() {
                if stage_shown {
                    if let Some(hd) = dom_text(
                        &doc,
                        "div",
                        "sep arena-current-options-hd",
                        &tr.get("arena.currentOptions"),
                    ) {
                        let _ = host.append_child(&hd);
                    }
                }
                for row in rows {
                    let link = row.card_id.as_ref().map_or_else(DraftLink::default, |id| {
                        DraftLink::from_option(id, &drafted)
                    });
                    append_linked_list_row(&doc, host, row, link, tr, links_out);
                }
            }
            if let Some(section) = redraft {
                append_redraft_section(&doc, host, section, &drafted, tr, links_out);
            }
        }
        ListBody::Redraft(section) => {
            append_redraft_section(&doc, host, section, &drafted, tr, links_out);
        }
    }
    // 重抽阶段同样保留法力曲线、牌型摘要、死骑符文与完整已选套牌列表
    if !drafted.is_empty() {
        append_drafted_section(
            &doc,
            host,
            tr,
            drafted,
            DraftedSecOpts {
                runes: runes.as_ref(),
                heading_override: Some(heading),
                with_hover: true,
                sort: ready_sort,
            },
            links_out,
        );
    }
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
    let offer_cards = crate::state::memo(move |_| frame.hs.with(|hs| offer_cards_of(hs.as_ref())));
    let redraft_cards =
        crate::state::memo(move |_| frame.hs.with(|hs| redraft_cards_of(hs.as_ref())));
    let drafted = crate::state::memo(move |_| {
        if !ctx.panel_live(PanelName::Arena) {
            return Vec::new();
        }
        frame
            .arena_draft
            .with(|vm| vm.as_ref().map_or_else(Vec::new, |vm| vm.drafted.clone()))
    });
    let runes = crate::state::memo(move |_| {
        if !ctx.panel_live(PanelName::Arena) {
            return None;
        }
        frame
            .arena_draft
            .with(|vm| vm.as_ref().and_then(|vm| vm.runes.clone()))
    });
    let game_option = crate::state::memo(move |_| {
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
    let stage_shown = crate::state::memo(move |_| {
        ctx.solo.is_none()
            && frame
                .overlay
                .with(|o| o.as_ref().is_some_and(|o| o.panels.arena_stage))
    });
    let game = crate::state::memo(move |_| {
        let stage_id = ctx.ui.arena_stage_hover.get();
        let active_id = stage_id.or_else(|| game_option.get());
        active_id.map(|id| drafted.with(|cards| DraftLink::from_option(&id, cards)))
    });
    let hover_pointer = RwSignal::new(None::<DraftLink>);
    let hover_focus = RwSignal::new(None::<DraftLink>);
    let ready_sort = RwSignal::new((ReadySort::Card, false));
    let body_ref = NodeRef::<leptos::html::Div>::new();
    let links_store: Rc<RefCell<Vec<LinkSlot>>> = Rc::new(RefCell::new(Vec::new()));
    // 宿主判定面板可见时更新内容，隐藏时保留上一份。
    let model = crate::state::memo(move |prev: Option<&Option<ListModel>>| {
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
    crate::state::fx(move |_| {
        model.with(|_| ());
        drafted.with(|_| ());
        hover_pointer.set(None);
        hover_focus.set(None);
        ctx.ui.arena_stage_hover.set(None);
    });
    {
        let links_store = Rc::clone(&links_store);
        crate::state::fx(move |_| {
            let _dict = tr.tracked();
            let b = model.with(|m| m.as_ref().map(|m| m.body.clone()).unwrap_or_default());
            let dr = drafted.get();
            let rn = runes.get();
            let rs = ready_sort.get();
            let st = stage_shown.get();
            let show_opts = frame
                .settings
                .with(|s| s.as_ref().is_none_or(|x| x.arena_show_current_options));
            if let Some(el) = body_ref.get() {
                let host: Element = el.into();
                let mut links = links_store.borrow_mut();
                sync_list_body(
                    &host,
                    ListSyncSpec {
                        body: b,
                        drafted: dr,
                        runes: rn,
                        heading: tr.get("arena.draftedCards"),
                        ready_sort: rs,
                        stage_shown: st,
                        show_current_options: show_opts,
                    },
                    tr,
                    &mut links,
                );
                hover_pointer.with_untracked(|p| {
                    hover_focus.with_untracked(|f| {
                        let g = game.get_untracked();
                        let act = p.as_ref().or(g.as_ref()).or(f.as_ref());
                        sync_link_classes(&host, &links, act);
                    });
                });
            }
        });
    }
    // 双向协同联动：同步更新面板行与中央 `#arena-draft-stage` 中存在协同关系的候选框。
    {
        let links_store = Rc::clone(&links_store);
        crate::state::fx(move |_| {
            hover_pointer.with(|pointer| {
                hover_focus.with(|focus| {
                    let g = game.get();
                    if let Some(el) = body_ref.get() {
                        let host: Element = el.into();
                        let links = links_store.borrow();
                        let act = pointer.as_ref().or(g.as_ref()).or(focus.as_ref());
                        sync_link_classes(&host, &links, act);
                    }
                    let Some(doc) = crate::bridge::document() else {
                        return;
                    };
                    let Ok(widgets) = doc.query_selector_all(
                        "#arena-draft-stage .arena-draft-card-widget[data-card-id]",
                    ) else {
                        return;
                    };
                    let active = pointer.as_ref().or(focus.as_ref()).filter(|l| !l.drafted);
                    for i in 0..widgets.length() {
                        let Some(el) = widgets.get(i).and_then(|n| n.dyn_into::<Element>().ok())
                        else {
                            continue;
                        };
                        let id = el.get_attribute("data-card-id").unwrap_or_default();
                        let matched = active.is_some_and(|l| {
                            l.ids.contains(&id)
                                || l.discard_ids.contains(&id)
                                || l.conditional.iter().any(|c| c.card_id == id)
                        });
                        if matched {
                            let _ = el.class_list().add_1("synergy");
                        } else {
                            let _ = el.class_list().remove_1("synergy");
                        }
                    }
                });
            });
        });
    }
    let on_body_click = move |ev: web_sys::MouseEvent| {
        let Some(act) = ev
            .target()
            .and_then(|t| t.dyn_into::<Element>().ok())
            .and_then(|el| el.closest("button[data-ready-sort]").ok().flatten())
            .and_then(|el| el.get_attribute("data-ready-sort"))
        else {
            return;
        };
        let col = match act.as_str() {
            "card" => ReadySort::Card,
            "pick" => ReadySort::PickRate,
            "impact" => ReadySort::Impact,
            _ => return,
        };
        ready_sort.update(|(active, desc)| {
            *desc = if *active == col {
                !*desc
            } else {
                col != ReadySort::Card
            };
            *active = col;
        });
    };
    let on_over = {
        let links_store = Rc::clone(&links_store);
        move |ev: web_sys::PointerEvent| {
            let link = ev
                .target()
                .and_then(|t| t.dyn_into::<Element>().ok())
                .and_then(|el| {
                    el.closest(".arena-draft-link[data-link-idx]")
                        .ok()
                        .flatten()
                })
                .and_then(|el| el.get_attribute("data-link-idx"))
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(|idx| links_store.borrow().get(idx).and_then(|s| s.2.clone()));
            hover_pointer.set(link);
        }
    };
    let on_out = move |ev: web_sys::PointerEvent| {
        let Some(wrap) = ev
            .target()
            .and_then(|t| t.dyn_into::<Element>().ok())
            .and_then(|el| {
                el.closest(".arena-draft-link[data-link-idx]")
                    .ok()
                    .flatten()
            })
        else {
            return;
        };
        let inside = ev
            .related_target()
            .and_then(|rt| rt.dyn_into::<web_sys::Node>().ok())
            .is_some_and(|rt| wrap.contains(Some(&rt)));
        if !inside {
            hover_pointer.set(None);
        }
    };
    let on_focus_in = {
        let links_store = Rc::clone(&links_store);
        move |ev: web_sys::FocusEvent| {
            let link = ev
                .target()
                .and_then(|t| t.dyn_into::<Element>().ok())
                .and_then(|el| {
                    el.closest(".arena-draft-link[data-link-idx]")
                        .ok()
                        .flatten()
                })
                .and_then(|el| el.get_attribute("data-link-idx"))
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(|idx| links_store.borrow().get(idx).and_then(|s| s.2.clone()));
            hover_focus.set(link);
        }
    };
    let on_focus_out = move |ev: web_sys::FocusEvent| {
        let Some(wrap) = ev
            .target()
            .and_then(|t| t.dyn_into::<Element>().ok())
            .and_then(|el| {
                el.closest(".arena-draft-link[data-link-idx]")
                    .ok()
                    .flatten()
            })
        else {
            return;
        };
        let inside = ev
            .related_target()
            .and_then(|rt| rt.dyn_into::<web_sys::Node>().ok())
            .is_some_and(|rt| wrap.contains(Some(&rt)));
        if !inside {
            hover_focus.set(None);
        }
    };
    // 全屏选牌第 1 抓时：开启「常驻当前候选项」且有候选项时保持右侧面板常显；关闭时若无已选套牌、无重抽且无提示则隐藏空壳。
    let empty_during_stage = crate::state::memo(move |_| {
        let show_opts = frame
            .settings
            .with(|s| s.as_ref().is_none_or(|x| x.arena_show_current_options));
        stage_shown.get()
            && drafted.with(Vec::is_empty)
            && model.with(|m| match m.as_ref().map(|m| &m.body) {
                None | Some(ListBody::Empty) => true,
                Some(ListBody::Offer {
                    stats_miss,
                    rows,
                    redraft,
                }) => stats_miss.is_none() && redraft.is_none() && (!show_opts || rows.is_empty()),
                _ => false,
            })
    });
    let root_class = move || {
        if empty_during_stage.get() {
            "panel hidden".to_owned()
        } else {
            panel_root_class(PanelName::Arena, "")()
        }
    };

    view! {
        <div
            id="arena-draft-panel"
            class=root_class
            data-card-side="me"
            node_ref=panel_ref
        >
            <div class="panel-header" class:arena-ready-header=ready>
                <div class="panel-title-row">
                    <span class="panel-title" id="arena-draft-title">{title}</span>
                </div>
                <div class="panel-sub-row" class:hidden=move || ready()>
                    <span class="panel-sub" id="arena-draft-sub">{sub}</span>
                </div>
            </div>
            <div
                class="panel-body"
                id="arena-draft-body"
                on:scroll=move |_| crate::overlay::hit::opponent_body_scrolled()
                on:click=on_body_click
                on:pointerover=on_over
                on:pointerout=on_out
                on:focusin=on_focus_in
                on:focusout=on_focus_out
                node_ref=body_ref
            ></div>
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
