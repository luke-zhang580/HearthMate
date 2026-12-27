//! 英雄列表与交手阵容（命令式 DOM 渲染，按 [`RowKey`] 原位复用节点以保悬停与 150 ms `.linger`）。

use std::cell::RefCell;
use std::rc::Rc;

use hm_contract::bg_panel::{BgHeroBoardVM, BgHeroCloudVM, BgHeroRowVM, BgHeroTierVM, BgPlaceTone};
use hm_contract::types::{BgBoardCardVM, UiText};
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{Document, Element, HtmlElement};

use super::{apply_tip, dom_board_row, kv_tip, opt, ui, BoardCard, Tip, LINGER};
use crate::components::card_art_tile_css;
use crate::i18n::Tr;
use crate::overlay::ctx::{use_overlay, OverlayCtx};
use crate::overlay::dom::{dom_el, dom_svg_use, dom_text, dom_tip, sync_attr, sync_text};
use crate::overlay::frame::OvlBgHero as BgHeroVM;

/// 英雄行的键：英雄 cardId + 同 cardId 第几次出现 + 是否带交手阵容。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct RowKey {
    card_id: String,
    nth: usize,
    grouped: bool,
}

fn row_keys(heroes: &[BgHeroRowVM]) -> Vec<RowKey> {
    heroes
        .iter()
        .enumerate()
        .map(|(i, h)| RowKey {
            card_id: h.hero_card_id.clone(),
            nth: heroes[..i]
                .iter()
                .filter(|prev| prev.hero_card_id == h.hero_card_id)
                .count(),
            grouped: h.board.is_some(),
        })
        .collect()
}

#[cfg(test)]
fn keys_match(prev: &[RowKey], heroes: &[BgHeroRowVM]) -> bool {
    prev.len() == heroes.len()
        && prev
            .iter()
            .zip(heroes)
            .all(|(k, h)| k.card_id == h.hero_card_id && k.grouped == h.board.is_some())
}

#[cfg(test)]
fn key_index(keys: &[RowKey], card_id: &str, nth: usize) -> Option<usize> {
    keys.iter()
        .position(|k| k.card_id == card_id && k.nth == nth)
}

#[cfg(test)]
const fn group_class(linger: bool) -> &'static str {
    if linger {
        "bg-hero-group linger"
    } else {
        "bg-hero-group"
    }
}

/// 英雄行的身份部分（行 class、背景、名字、圆点 / 箭头）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct HeroIdent {
    card_id: String,
    name: String,
    mine: bool,
    teammate: bool,
    next: bool,
}

impl HeroIdent {
    fn of(h: &BgHeroVM) -> Self {
        Self {
            card_id: h.hero_card_id.clone(),
            name: h.name.clone(),
            mine: h.is_mine == Some(true),
            teammate: h.is_teammate == Some(true),
            next: h.is_next_opponent == Some(true),
        }
    }

    #[cfg(test)]
    fn same(&self, h: &BgHeroVM) -> bool {
        self.card_id == h.hero_card_id
            && self.name == h.name
            && self.mine == (h.is_mine == Some(true))
            && self.teammate == (h.is_teammate == Some(true))
            && self.next == (h.is_next_opponent == Some(true))
    }
}

#[cfg(test)]
fn ident_step(
    prev: Option<Option<HeroIdent>>,
    s: Option<&super::HeroSrc>,
) -> (Option<HeroIdent>, bool) {
    match (prev, s) {
        (Some(Some(p)), Some((h, _))) if p.same(h) => (Some(p), false),
        (Some(None), None) => (None, false),
        (_, s) => (s.map(|(h, _)| HeroIdent::of(h)), true),
    }
}

fn hero_row_class(i: &HeroIdent) -> String {
    let mut cls = String::from("bg-hero-row");
    for (on, name) in [
        (i.next, " next-opp"),
        (i.mine, " me"),
        (i.teammate, " teammate"),
    ] {
        if on {
            cls.push_str(name);
        }
    }
    cls
}

const fn place_class(tone: BgPlaceTone) -> &'static str {
    match tone {
        BgPlaceTone::Top1 => "bg-place top1",
        BgPlaceTone::Top4 => "bg-place top4",
        BgPlaceTone::Bottom => "bg-place bottom",
    }
}

const fn hp_class(low: bool) -> &'static str {
    if low {
        "hp low"
    } else {
        "hp"
    }
}

/* ───────────────────────── 交手阵容模型 ───────────────────────── */

#[derive(Clone, Debug, Default, PartialEq)]
struct BoardView {
    latest: Vec<BoardCard>,
    recent: Vec<(UiText, String)>,
    recent_cards: Vec<Vec<(String, String)>>,
    encounters: UiText,
}

fn names_line(cards: &[BgBoardCardVM]) -> String {
    cards
        .iter()
        .map(|c| c.name.as_str())
        .collect::<Vec<_>>()
        .join(" · ")
}

#[cfg(test)]
fn names_eq(line: &str, cards: Option<&[BgBoardCardVM]>) -> bool {
    let cards = cards.unwrap_or_default();
    let mut rest = line;
    for (i, c) in cards.iter().enumerate() {
        if i > 0 {
            let Some(r) = rest.strip_prefix(" · ") else {
                return false;
            };
            rest = r;
        }
        let Some(r) = rest.strip_prefix(c.name.as_str()) else {
            return false;
        };
        rest = r;
    }
    rest.is_empty()
}

fn snap_cards(h: &BgHeroVM, i: i64) -> Option<&[BgBoardCardVM]> {
    let boards = h.boards.as_deref().unwrap_or_default();
    usize::try_from(i)
        .ok()
        .and_then(|i| boards.get(i))
        .map(|s| s.cards.as_slice())
}

fn latest_cards<'a>(h: &'a BgHeroVM, b: &BgHeroBoardVM) -> &'a [BgBoardCardVM] {
    match b.latest {
        None => h.last_board.as_deref().unwrap_or_default(),
        Some(i) => snap_cards(h, i).unwrap_or_default(),
    }
}

fn board_view(h: &BgHeroVM, b: &BgHeroBoardVM) -> BoardView {
    BoardView {
        latest: latest_cards(h, b)
            .iter()
            .map(BoardCard::with_stats)
            .collect(),
        recent: b
            .recent
            .iter()
            .map(|r| {
                let names = snap_cards(h, r.index).map_or_else(String::new, names_line);
                (r.label.clone(), names)
            })
            .collect(),
        recent_cards: b
            .recent
            .iter()
            .map(|r| {
                snap_cards(h, r.index)
                    .unwrap_or_default()
                    .iter()
                    .map(|c| (c.card_id.clone(), c.name.clone()))
                    .collect()
            })
            .collect(),
        encounters: b.encounters.clone(),
    }
}

#[cfg(test)]
impl BoardView {
    fn same(&self, h: &BgHeroVM, b: &BgHeroBoardVM) -> bool {
        let latest = latest_cards(h, b);
        self.encounters == b.encounters
            && self.latest.len() == latest.len()
            && self.latest.iter().zip(latest).all(|(p, c)| {
                p.cost == c.cost
                    && p.name == c.name
                    && p.card_id == c.card_id
                    && p.right == super::atk_hp(c.atk, c.health)
            })
            && self.recent.len() == b.recent.len()
            && self
                .recent
                .iter()
                .zip(&b.recent)
                .all(|((label, names), r)| {
                    *label == r.label && names_eq(names, snap_cards(h, r.index))
                })
    }
}

#[cfg(test)]
fn board_step(
    prev: Option<Option<BoardView>>,
    next: Option<(&BgHeroVM, &BgHeroBoardVM)>,
) -> (Option<BoardView>, bool) {
    match (prev, next) {
        (Some(Some(p)), Some((h, b))) if p.same(h, b) => (Some(p), false),
        (Some(None), None) => (None, false),
        (_, next) => (next.map(|(h, b)| board_view(h, b)), true),
    }
}

/* ───────────────────────── 命令式 DOM 渲染与原位复用 ───────────────────────── */

#[inline(never)]
fn set_bg_art(el: &Element, art: Option<&str>) {
    let Ok(he) = el.clone().dyn_into::<HtmlElement>() else {
        return;
    };
    let style = he.style();
    match art {
        Some(css) => {
            if style.get_property_value("background-image").ok().as_deref() != Some(css) {
                let _ = style.set_property("background-image", css);
            }
        }
        None => {
            let _ = style.remove_property("background-image");
        }
    }
}

#[inline(never)]
fn build_waiting_card(doc: &Document, tr: Tr) -> Option<Element> {
    let card = dom_el(doc, "div", "waiting-card")?;
    if let Some(head) = dom_el(doc, "div", "head") {
        if let Some(svg) = dom_svg_use(doc, "ic", "#i-status") {
            let _ = head.append_child(&svg);
        }
        if let Some(sp) = dom_text(doc, "span", "", &tr.get("overlay.bgTitle")) {
            let _ = head.append_child(&sp);
        }
        let _ = card.append_child(&head);
    }
    if let Some(st) = dom_text(
        doc,
        "div",
        "state",
        &crate::pages::t_or(tr, "bg.waiting", "…".to_owned()),
    ) {
        let _ = card.append_child(&st);
    }
    Some(card)
}

#[inline(never)]
fn append_tier_capsule(
    doc: &Document,
    meta: &Element,
    ctx: OverlayCtx,
    level: i64,
    t: &BgHeroTierVM,
) {
    let Some(span) = dom_el(doc, "span", "bg-tier") else {
        return;
    };
    let tip = kv_tip(ctx, &t.tip);
    apply_tip(&span, &tip);
    if let Some(svg) = dom_svg_use(doc, "ic xs", "#i-tier-up") {
        let _ = span.append_child(&svg);
    }
    if let Some(lv) = dom_text(doc, "span", "", &level.to_string()) {
        let _ = span.append_child(&lv);
    }
    if let Some(round) = t.last_up_round {
        if let Some(up) = dom_el(doc, "span", "up bg-tier-ups") {
            if let Some(svg) = dom_svg_use(doc, "ic xs", "#i-chevron-up") {
                let _ = up.append_child(&svg);
            }
            if let Some(sp) = dom_text(doc, "span", "", &round.to_string()) {
                let _ = up.append_child(&sp);
            }
            let _ = span.append_child(&up);
        }
    }
    let _ = meta.append_child(&span);
}

#[inline(never)]
fn append_cloud_capsule(doc: &Document, meta: &Element, ctx: OverlayCtx, c: &BgHeroCloudVM) {
    let Some(sp) = dom_text(doc, "span", "bg-cloud-avg", &ui(ctx, &c.text)) else {
        return;
    };
    dom_tip(&sp, opt(ui(ctx, &c.tip)).as_deref());
    let _ = meta.append_child(&sp);
}

#[inline(never)]
fn sync_hero_row_el(
    doc: &Document,
    row_el: &Element,
    ctx: OverlayCtx,
    h: &BgHeroVM,
    r: &BgHeroRowVM,
) {
    let tr = ctx.tr;
    let ident = HeroIdent::of(h);
    let cls = hero_row_class(&ident);
    if row_el.class_name() != cls {
        row_el.set_class_name(&cls);
    }
    let cid = opt(ident.card_id.clone());
    sync_attr(row_el, "data-card-id", cid.as_deref());
    let art = cid.as_deref().map(card_art_tile_css);
    set_bg_art(row_el, art.as_deref());

    let kv = r
        .trinkets
        .as_ref()
        .map(|l| Tip::kv(&[(tr.get("bg.trinkets"), l.clone())], &ident.name))
        .unwrap_or_default();
    apply_tip(row_el, &kv);
    let name_tip = Tip::text(ident.name.clone()).then(kv);

    // 若已存在骨架（.bg-meta / .hp）且只有血量文案/低血变了，走极速原位路径；
    // 否则在保留 row_el 根节点不变的前提下重建子节点（不破坏 :hover 状态）。
    let place_cls = r.place.as_ref().map_or("", |p| place_class(p.tone));
    let cloud_txt = r
        .cloud
        .as_ref()
        .map(|c| ui(ctx, &c.text))
        .unwrap_or_default();
    let place_n = h.place.unwrap_or(-1);
    let tech_n = h.tech_level.unwrap_or(-1);
    let up_n = r.tier.as_ref().and_then(|t| t.last_up_round).unwrap_or(-1);
    let flags =
        u8::from(ident.mine) | (u8::from(ident.teammate) << 1) | (u8::from(ident.next) << 2);
    let sig = format!(
        "{}|{place_cls}|{place_n}|{tech_n}|{up_n}|{cloud_txt}|{flags}",
        ident.name
    );
    if row_el.get_attribute("data-row-sig").as_deref() == Some(sig.as_str()) {
        if let Some(hp) = row_el.query_selector(".bg-meta > .hp").ok().flatten() {
            let hp_cls = hp_class(r.hp_low);
            if hp.class_name() != hp_cls {
                hp.set_class_name(hp_cls);
            }
            sync_text(&hp, &r.hp_text);
            return;
        }
    }
    let _ = row_el.set_attribute("data-row-sig", &sig);
    row_el.set_text_content(None);

    if let Some(shade) = dom_el(doc, "div", "shade") {
        let _ = row_el.append_child(&shade);
    }
    if let Some(place) = r.place.as_ref() {
        if let Some(tile) = dom_el(doc, "div", place_class(place.tone)) {
            dom_tip(&tile, opt(ui(ctx, &place.tip)).as_deref());
            if place.tone == BgPlaceTone::Top1 {
                if let Some(svg) = dom_svg_use(doc, "ic xs", "#i-star-f") {
                    let _ = tile.append_child(&svg);
                }
            } else if let Some(sp) =
                dom_text(doc, "span", "", &h.place.unwrap_or_default().to_string())
            {
                let _ = tile.append_child(&sp);
            }
            let _ = row_el.append_child(&tile);
        }
    }
    if let Some(avatar) = dom_el(doc, "div", "avatar") {
        set_bg_art(&avatar, art.as_deref());
        let _ = row_el.append_child(&avatar);
    }
    if let Some(name_el) = dom_text(doc, "div", "name", &ident.name) {
        apply_tip(&name_el, &name_tip);
        let _ = row_el.append_child(&name_el);
    }
    if ident.mine {
        if let Some(dot) = dom_el(doc, "span", "me-dot") {
            let _ = row_el.append_child(&dot);
        }
    } else if ident.teammate {
        if let Some(dot) = dom_el(doc, "span", "me-dot teammate-dot") {
            dom_tip(&dot, opt(tr.get("bg.myTeammateBoard")).as_deref());
            let _ = row_el.append_child(&dot);
        }
    }
    if ident.next {
        if let Some(svg) = dom_svg_use(doc, "ic next-ic", "#i-arrow-right-f") {
            dom_tip(&svg, opt(tr.get("bg.nextOpp")).as_deref());
            let _ = row_el.append_child(&svg);
        }
    }
    if let Some(meta) = dom_el(doc, "div", "bg-meta") {
        if let Some(hp) = dom_text(doc, "span", hp_class(r.hp_low), &r.hp_text) {
            let _ = meta.append_child(&hp);
        }
        if let (Some(lv), Some(t)) = (h.tech_level, r.tier.as_ref()) {
            append_tier_capsule(doc, &meta, ctx, lv, t);
        }
        if let Some(c) = r.cloud.as_ref() {
            append_cloud_capsule(doc, &meta, ctx, c);
        }
        let _ = row_el.append_child(&meta);
    }
}

#[inline(never)]
fn sync_hero_board_el(
    doc: &Document,
    board_el: &Element,
    ctx: OverlayCtx,
    h: &BgHeroVM,
    b: &BgHeroBoardVM,
) {
    let view = board_view(h, b);
    board_el.set_text_content(None);
    if let Some(sep) = dom_text(doc, "div", "sep", &ctx.tr.get("bg.lastBoard")) {
        let _ = board_el.append_child(&sep);
    }
    for card in &view.latest {
        if let Some(row) = dom_board_row(doc, card) {
            let _ = board_el.append_child(&row);
        }
    }
    for ((label, names), cards) in view.recent.iter().zip(&view.recent_cards) {
        if let Some(turn) = dom_text(doc, "div", "sep bg-board-turn", &ui(ctx, label)) {
            let _ = board_el.append_child(&turn);
        }
        if !names.is_empty() {
            if let Some(line) = dom_el(doc, "div", "bg-board-names") {
                for (i, (cid, cname)) in cards.iter().enumerate() {
                    if i > 0 {
                        let _ = line.append_child(&doc.create_text_node(" · "));
                    }
                    if let Some(sp) = dom_text(doc, "span", "bg-recent-card", cname) {
                        if !cid.is_empty() {
                            let _ = sp.set_attribute("data-card-id", cid);
                        }
                        let _ = line.append_child(&sp);
                    }
                }
                let _ = board_el.append_child(&line);
            }
        }
    }
    if let Some(enc) = dom_text(doc, "div", "bg-encounters", &ui(ctx, &view.encounters)) {
        let _ = board_el.append_child(&enc);
    }
}

struct LingerState {
    group: Option<Element>,
    timer: Option<crate::timers::Timer>,
}

impl LingerState {
    fn clear(&mut self) {
        if let Some(t) = self.timer.take() {
            t.clear();
        }
        if let Some(g) = self.group.take() {
            let _ = g.class_list().remove_1("linger");
        }
    }
}

thread_local! {
    static HERO_LINGER: RefCell<LingerState> = const {
        RefCell::new(LingerState {
            group: None,
            timer: None,
        })
    };
}

fn schedule_linger_clear() {
    let handle = crate::timers::timeout(
        move || {
            let inside_pool = crate::bridge::document()
                .and_then(|d| d.query_selector("#hm-pool-tooltip:hover").ok().flatten())
                .is_some();
            if inside_pool {
                schedule_linger_clear();
                return;
            }
            let _ = HERO_LINGER.try_with(|s| s.borrow_mut().clear());
        },
        LINGER,
    );
    let _ = HERO_LINGER.try_with(|s| s.borrow_mut().timer = handle);
}

/// `#bg-main` 的英雄段：空态展示等待卡，否则按 [`RowKey`] 原位复用并更新各英雄行与交手阵容。
#[component]
pub(super) fn HeroList() -> AnyView {
    let ctx = use_overlay();
    let host = NodeRef::<leptos::html::Div>::new();
    let cache: Rc<RefCell<Vec<(RowKey, Element)>>> = Rc::new(RefCell::new(Vec::new()));

    on_cleanup(|| {
        let _ = HERO_LINGER.try_with(|s| s.borrow_mut().clear());
    });

    let on_over = move |ev: web_sys::MouseEvent| {
        let Some(g) = ev
            .target()
            .and_then(|t| t.dyn_into::<Element>().ok())
            .and_then(|el| el.closest(".bg-hero-group").ok().flatten())
        else {
            return;
        };
        HERO_LINGER.with_borrow_mut(|st| {
            if st.group.as_ref().is_some_and(|cur| cur == &g) {
                st.clear();
            }
        });
    };

    let on_out = move |ev: web_sys::MouseEvent| {
        let Some(g) = ev
            .target()
            .and_then(|t| t.dyn_into::<Element>().ok())
            .and_then(|el| el.closest(".bg-hero-group").ok().flatten())
        else {
            return;
        };
        let still_inside = ev
            .related_target()
            .and_then(|t| t.dyn_into::<web_sys::Node>().ok())
            .is_some_and(|n| g.contains(Some(&n)));
        if still_inside {
            return;
        }
        HERO_LINGER.with_borrow_mut(|st| {
            st.clear();
            let _ = g.class_list().add_1("linger");
            st.group = Some(g);
        });
        schedule_linger_clear();
    };

    crate::state::fx(move |_| {
        let _dict = ctx.tr.tracked();
        let Some(el) = host.get() else { return };
        let host_el: &Element = el.as_ref();
        let Some(doc) = host_el.owner_document() else {
            return;
        };
        ctx.frame.bg_panel.with(|panel| {
            ctx.frame.bg.with(|bg| {
                let rows = panel.as_ref().map(|p| p.heroes.as_slice()).unwrap_or(&[]);
                let raw = bg.as_ref().map(|b| b.heroes.as_slice()).unwrap_or(&[]);
                let mut entries = cache.borrow_mut();
                if rows.is_empty() {
                    entries.clear();
                    host_el.set_text_content(None);
                    if let Some(wait) = build_waiting_card(&doc, ctx.tr) {
                        let _ = host_el.append_child(&wait);
                    }
                    return;
                }
                if entries.is_empty() {
                    host_el.set_text_content(None);
                }
                let next_keys = row_keys(rows);
                let mut old = std::mem::take(&mut *entries);
                let mut next_entries = Vec::with_capacity(next_keys.len());
                for (idx, key) in next_keys.into_iter().enumerate() {
                    let reused = old
                        .iter()
                        .position(|(k, _)| *k == key)
                        .map(|pos| old.remove(pos).1);
                    let node = match reused {
                        Some(el) => el,
                        None if key.grouped => {
                            let Some(g) = dom_el(&doc, "div", "bg-hero-group") else {
                                continue;
                            };
                            if let Some(r) = dom_el(&doc, "div", "bg-hero-row") {
                                let _ = g.append_child(&r);
                            }
                            if let Some(b) = dom_el(&doc, "div", "bg-last-board") {
                                let _ = g.append_child(&b);
                            }
                            g
                        }
                        None => {
                            let Some(r) = dom_el(&doc, "div", "bg-hero-row") else {
                                continue;
                            };
                            r
                        }
                    };
                    if let (Some(h), Some(r)) = (raw.get(idx), rows.get(idx)) {
                        if key.grouped {
                            if let Some(row_el) = node.first_element_child() {
                                sync_hero_row_el(&doc, &row_el, ctx, h, r);
                            }
                            if let (Some(board_el), Some(b)) =
                                (node.last_element_child(), r.board.as_ref())
                            {
                                sync_hero_board_el(&doc, &board_el, ctx, h, b);
                            }
                        } else {
                            sync_hero_row_el(&doc, &node, ctx, h, r);
                        }
                    }
                    // 仅当位置不符时移动节点，原位不动以保悬停态
                    let cur_at = host_el.children().item(u32::try_from(idx).unwrap_or(0));
                    if cur_at.as_ref() != Some(&node) {
                        let _ = host_el.insert_before(&node, cur_at.as_ref().map(AsRef::as_ref));
                    }
                    next_entries.push((key, node));
                }
                for (_, stale) in old {
                    stale.remove();
                }
                *entries = next_entries;
            });
        });
    });

    view! {
        <div style="display:contents" node_ref=host on:mouseover=on_over on:mouseout=on_out></div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_contract::bg_panel::BgRecentBoardVM;
    use hm_contract::types::BgBoardSnapVM;

    fn card(id: &str, name: &str) -> BgBoardCardVM {
        BgBoardCardVM {
            card_id: id.to_owned(),
            name: name.to_owned(),
            cost: 1,
            ..BgBoardCardVM::default()
        }
    }

    #[test]
    fn row_and_place_classes() {
        let me = HeroIdent {
            mine: true,
            ..HeroIdent::default()
        };
        assert_eq!(hero_row_class(&me), "bg-hero-row me");
        let mate = HeroIdent {
            teammate: true,
            next: true,
            ..HeroIdent::default()
        };
        assert_eq!(hero_row_class(&mate), "bg-hero-row next-opp teammate");
        assert_eq!(hero_row_class(&HeroIdent::default()), "bg-hero-row");
        assert_eq!(place_class(BgPlaceTone::Top1), "bg-place top1");
        assert_eq!(place_class(BgPlaceTone::Top4), "bg-place top4");
        assert_eq!(place_class(BgPlaceTone::Bottom), "bg-place bottom");
        assert_eq!(hp_class(true), "hp low");
        assert_eq!(group_class(true), "bg-hero-group linger");
        let h = BgHeroVM {
            hero_card_id: "H".to_owned(),
            name: "英雄".to_owned(),
            is_mine: Some(false),
            is_next_opponent: Some(true),
            ..BgHeroVM::default()
        };
        let i = HeroIdent::of(&h);
        assert!(!i.mine && !i.teammate && i.next);
    }

    #[test]
    fn board_view_resolves_host_indices() {
        let h = BgHeroVM {
            last_board: Some(vec![card("A", "甲")]),
            boards: Some(vec![
                BgBoardSnapVM {
                    turn: 3,
                    cards: vec![card("B", "乙"), card("C", "丙")],
                },
                BgBoardSnapVM {
                    turn: 5,
                    cards: Vec::new(),
                },
            ]),
            ..BgHeroVM::default()
        };
        let vm = BgHeroBoardVM {
            latest: None,
            recent: vec![
                BgRecentBoardVM {
                    index: 1,
                    label: UiText::raw("T3"),
                },
                BgRecentBoardVM {
                    index: 0,
                    label: UiText::raw("T2"),
                },
                BgRecentBoardVM {
                    index: 9,
                    label: UiText::raw("T?"),
                },
            ],
            encounters: UiText::raw("2"),
        };
        let v = board_view(&h, &vm);
        assert_eq!(
            v.latest
                .iter()
                .map(|c| c.card_id.as_str())
                .collect::<Vec<_>>(),
            ["A"]
        );
        assert_eq!(
            v.recent.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>(),
            ["", "乙 · 丙", ""]
        );
        let latest = BgHeroBoardVM {
            latest: Some(0),
            ..vm
        };
        assert_eq!(
            board_view(&h, &latest)
                .latest
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
            ["乙", "丙"]
        );
        assert!(board_view(&BgHeroVM::default(), &latest).latest.is_empty());
    }

    fn hero_row(id: &str, grouped: bool) -> BgHeroRowVM {
        BgHeroRowVM {
            hero_card_id: id.to_owned(),
            board: grouped.then(BgHeroBoardVM::default),
            ..BgHeroRowVM::default()
        }
    }

    fn index_in(heroes: &[BgHeroRowVM], card_id: &str, nth: usize) -> Option<usize> {
        key_index(&row_keys(heroes), card_id, nth)
    }

    #[test]
    fn key_index_matches_scanning_the_rows() {
        let scan = |heroes: &[BgHeroRowVM], card_id: &str, nth: usize| {
            heroes
                .iter()
                .enumerate()
                .filter(|(_, h)| h.hero_card_id == card_id)
                .nth(nth)
                .map(|(i, _)| i)
        };
        let lists = [
            vec![
                hero_row("P", false),
                hero_row("Q", true),
                hero_row("P", true),
            ],
            vec![hero_row("A", false)],
            vec![],
        ];
        for heroes in &lists {
            for id in ["P", "Q", "A", "Z"] {
                for nth in 0..3 {
                    assert_eq!(
                        index_in(heroes, id, nth),
                        scan(heroes, id, nth),
                        "{id} {nth}"
                    );
                }
            }
        }
    }

    #[test]
    fn ident_step_skips_equal_idents() {
        let h = BgHeroVM {
            hero_card_id: "BG_A".to_owned(),
            name: "A".to_owned(),
            is_mine: Some(true),
            ..BgHeroVM::default()
        };
        let src: super::super::HeroSrc = (h.clone(), BgHeroRowVM::default());
        let (first, changed) = ident_step(None, Some(&src));
        assert!(changed);
        assert_eq!(first, Some(HeroIdent::of(&h)));
        let mut hp = src.clone();
        hp.0.place = Some(3);
        hp.1.hp_text = "12".to_owned();
        let (same, changed) = ident_step(Some(first), Some(&hp));
        assert!(!changed);
        let mut next = hp.clone();
        next.0.is_next_opponent = Some(true);
        let (moved, changed) = ident_step(Some(same), Some(&next));
        assert!(changed);
        assert!(moved.as_ref().is_some_and(|i| i.next));
        assert!(moved.as_ref().is_some_and(|i| i.same(&next.0)));
        let (gone, changed) = ident_step(Some(moved), None);
        assert!(changed && gone.is_none());
        assert!(!ident_step(Some(None), None).1);
    }

    fn key(id: &str, nth: usize, grouped: bool) -> RowKey {
        RowKey {
            card_id: id.to_owned(),
            nth,
            grouped,
        }
    }

    #[test]
    fn hero_row_keys_unique_with_duplicate_card_ids() {
        let heroes = [
            hero_row("TB_P", false),
            hero_row("H1", false),
            hero_row("TB_P", false),
            hero_row("TB_P", true),
        ];
        let keys = row_keys(&heroes);
        assert_eq!(
            keys,
            [
                key("TB_P", 0, false),
                key("H1", 0, false),
                key("TB_P", 1, false),
                key("TB_P", 2, true),
            ]
        );
        for (i, k) in keys.iter().enumerate() {
            assert!(keys[..i].iter().all(|prev| prev != k), "键重复：{k:?}");
            assert_eq!(index_in(&heroes, &k.card_id, k.nth), Some(i));
        }
        assert_eq!(index_in(&heroes, "TB_P", 3), None);
        assert_eq!(index_in(&heroes, "H9", 0), None);
        assert!(row_keys(&[]).is_empty());
    }

    #[test]
    fn hero_row_keys_follow_reorder() {
        let before = [
            hero_row("A", false),
            hero_row("B", true),
            hero_row("C", false),
        ];
        let after = [
            hero_row("C", false),
            hero_row("A", false),
            hero_row("B", true),
        ];
        let kb = row_keys(&before);
        let ka = row_keys(&after);
        assert_eq!(ka, [kb[2].clone(), kb[0].clone(), kb[1].clone()]);
        assert_eq!(index_in(&after, "A", 0), Some(1));
        assert_eq!(index_in(&after, "B", 0), Some(2));
        assert_eq!(index_in(&after, "C", 0), Some(0));
        let dup = [
            hero_row("P", false),
            hero_row("Q", false),
            hero_row("P", false),
        ];
        assert_eq!(index_in(&dup, "P", 1), Some(2));
    }

    #[test]
    fn hero_row_key_changes_when_grouped_flips() {
        let plain = row_keys(&[hero_row("A", false), hero_row("B", false)]);
        let grouped = row_keys(&[hero_row("A", true), hero_row("B", false)]);
        assert_ne!(plain[0], grouped[0]);
        assert_eq!(grouped[0], key("A", 0, true));
        assert_eq!(plain[1], grouped[1], "没翻转的行键不变");
        assert_eq!(
            index_in(&[hero_row("A", true)], "A", 0),
            index_in(&[hero_row("A", false)], "A", 0)
        );
    }

    #[test]
    fn keys_match_agrees_with_rebuilt_keys() {
        let base = vec![
            hero_row("A", false),
            hero_row("B", true),
            hero_row("A", false),
        ];
        let keys = row_keys(&base);
        assert!(keys_match(&keys, &base));
        let cases = [
            vec![
                hero_row("B", true),
                hero_row("A", false),
                hero_row("A", false),
            ],
            vec![
                hero_row("A", false),
                hero_row("B", false),
                hero_row("A", false),
            ],
            vec![hero_row("A", false), hero_row("B", true)],
            vec![
                hero_row("A", false),
                hero_row("B", true),
                hero_row("C", false),
            ],
        ];
        for heroes in &cases {
            assert_ne!(row_keys(heroes), keys);
            assert!(!keys_match(&keys, heroes), "{heroes:?}");
        }
        let mut hp = base.clone();
        hp[1].hp_text = "12".to_owned();
        assert!(keys_match(&keys, &hp));
        assert_eq!(row_keys(&hp), keys);
    }

    #[test]
    fn names_eq_agrees_with_names_line() {
        let sets: [&[&str]; 6] = [&[], &[""], &["甲"], &["甲", "乙"], &["", ""], &["—"]];
        let lines = ["—", "", "甲", "甲 · 乙", " · ", "甲 · ", "甲乙", "乙 · 甲"];
        for names in sets {
            let cards: Vec<BgBoardCardVM> = names.iter().map(|n| card("X", n)).collect();
            let own = names_line(&cards);
            for line in lines.iter().copied().chain([own.as_str()]) {
                assert_eq!(
                    names_eq(line, Some(cards.as_slice())),
                    line == names_line(&cards),
                    "{names:?} / {line:?}"
                );
            }
        }
        assert!(names_eq("", None), "下标越界按空盘算");
        assert!(!names_eq("—", None));
        assert!(!names_eq("甲", None));
    }

    #[test]
    fn board_step_skips_equal_views() {
        let h = BgHeroVM {
            last_board: Some(vec![card("A", "甲")]),
            boards: Some(vec![BgBoardSnapVM {
                turn: 3,
                cards: vec![card("B", "乙"), card("C", "丙")],
            }]),
            ..BgHeroVM::default()
        };
        let recent = |label: &str| {
            vec![
                BgRecentBoardVM {
                    index: 0,
                    label: UiText::raw(label),
                },
                BgRecentBoardVM {
                    index: 7,
                    label: UiText::raw("T?"),
                },
            ]
        };
        let vm = BgHeroBoardVM {
            latest: None,
            recent: recent("T3"),
            encounters: UiText::raw("2"),
        };
        let (first, changed) = board_step(None, Some((&h, &vm)));
        assert!(changed, "首帧通知");
        assert_eq!(first, Some(board_view(&h, &vm)));
        let (same, changed) = board_step(Some(first), Some((&h, &vm)));
        assert!(!changed, "同阵容不通知");
        let mut renamed = h.clone();
        renamed.last_board = Some(vec![card("A", "甲2")]);
        let mut cost = h.clone();
        cost.last_board = Some(vec![BgBoardCardVM {
            cost: 2,
            ..card("A", "甲")
        }]);
        let mut stats = h.clone();
        stats.last_board = Some(vec![BgBoardCardVM {
            atk: Some(8),
            health: Some(9),
            ..card("A", "甲")
        }]);
        let mut snap = h.clone();
        snap.boards = Some(vec![BgBoardSnapVM {
            turn: 3,
            cards: vec![card("B", "乙")],
        }]);
        let latest = BgHeroBoardVM {
            latest: Some(0),
            ..vm.clone()
        };
        let label = BgHeroBoardVM {
            recent: recent("T4"),
            ..vm.clone()
        };
        let enc = BgHeroBoardVM {
            encounters: UiText::raw("3"),
            ..vm.clone()
        };
        let cases = [
            (&renamed, &vm),
            (&cost, &vm),
            (&stats, &vm),
            (&snap, &vm),
            (&h, &latest),
            (&h, &label),
            (&h, &enc),
        ];
        let prev = same.clone().expect("有阵容");
        assert!(prev.same(&h, &vm));
        for (hh, bb) in cases {
            assert!(!prev.same(hh, bb), "{bb:?}");
            assert_ne!(prev, board_view(hh, bb), "{bb:?}");
            let (next, changed) = board_step(Some(same.clone()), Some((hh, bb)));
            assert!(changed, "{bb:?}");
            assert_eq!(next, Some(board_view(hh, bb)));
        }
        let (gone, changed) = board_step(Some(same), None);
        assert!(changed && gone.is_none(), "阵容消失要通知");
        assert_eq!(board_step(Some(None), None), (None, false));
    }
}
