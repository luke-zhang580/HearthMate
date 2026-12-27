//! 统一双栏关联牌浮层（`#hm-pool-tooltip`）的命令式 DOM 渲染、主卡复用、分页预加载与拟真炉石卡框兜底。

use std::cell::Cell;
use std::rc::Rc;

use hm_contract::types::{
    AssembleComponentVM, AssembleOptionRateVM, AssemblePoolSort, AssemblePoolVM, CardLiteVM,
};
use leptos::prelude::*;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::{Document, Element};

use super::anchor::{AnchorPlacement, AnchorSide};
use super::{find_pool_card_lite, Group, MainCard, PlayedContent, StatsDisplay, TooltipState};
use crate::components::card_art_pool_face;

/// 首屏批量渲染上限（3 列 × 8 行 = 24 张，后续随 `.hm-pool-side` 滚动提前 240px 续载）。
const POOL_PAGE_SIZE: usize = 24;
/// 超大池首展硬上限（超过 48 张先截断并展示“已显示 48 / Y · 显示全部”按钮，点击后全量展开）。
const LARGE_POOL_CAP: usize = 48;

use crate::overlay::dom::{dom_el as new_el, dom_text as new_text_el};

fn remove_all(root: &Element, sel: &str) {
    if let Ok(list) = root.query_selector_all(sel) {
        for i in 0..list.length() {
            if let Some(el) = list.item(i).and_then(|n| n.dyn_into::<Element>().ok()) {
                el.remove();
            }
        }
    }
}

/// 捕获阶段统一处理容器内 `<img>` 的加载完成与失败事件：
/// - 品质图缺图时单跳剥除品质后缀回落普通 `render` 键（后端统一完成 512->256->enUS->CDN->512x->tile 多级回退）；
/// - 512x 方幅原画（`nw == nh`）与横条瓦片（`nw > nh`）嵌入 `.hm-cf-art` 肖像窗并保留拟真炉石卡框；
/// - 竖版整卡渲染图就绪时移除骨架卡框。
#[inline(never)]
pub(super) fn handle_face_media_event(ev: web_sys::Event) {
    let Some(img) = ev
        .target()
        .and_then(|t| t.dyn_into::<web_sys::HtmlImageElement>().ok())
    else {
        return;
    };
    let Some(parent) = img.parent_element() else {
        return;
    };
    if ev.type_() == "error" {
        let src = img.get_attribute("src").unwrap_or_default();
        for suffix in ["_golden.png", "_diamond.png", "_signature.png"] {
            if let Some(base) = src.strip_suffix(suffix) {
                let _ = img.set_attribute("src", &format!("{base}.png"));
                return;
            }
        }
        if let Some(face) = parent.closest(".hm-pool-face").ok().flatten() {
            let _ = face.class_list().add_1("hm-pool-face-fallback");
            let _ = face.class_list().remove_1("hm-pool-face-tile");
        }
        img.remove();
        return;
    }
    if parent.class_list().contains("hm-cf-art") {
        return;
    }
    let nw = img.natural_width();
    let nh = img.natural_height();
    if nw > 0 && nw == nh {
        if let Some(art_slot) = parent.query_selector(".hm-cf-art").ok().flatten() {
            let _ = parent.class_list().add_1("hm-pool-face-portrait");
            let _ = art_slot.append_child(&img);
            return;
        }
    }
    if nw > nh {
        if let Some(art_slot) = parent.query_selector(".hm-cf-art").ok().flatten() {
            let _ = parent
                .class_list()
                .add_2("hm-pool-face-fallback", "hm-pool-face-tile");
            let _ = art_slot.append_child(&img);
            return;
        }
    }
    if let Some(ph) = parent.query_selector(".hm-pool-face-ph").ok().flatten() {
        ph.remove();
    }
}

pub(super) struct PoolPageObserver {
    observer: web_sys::IntersectionObserver,
    _callback: Closure<dyn FnMut(js_sys::Array)>,
}

impl Drop for PoolPageObserver {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

fn apply_anchor(el: &Element, anchor: Option<&AnchorPlacement>) {
    let Some(html_el) = el.dyn_ref::<web_sys::HtmlElement>() else {
        return;
    };
    let empty = AnchorPlacement::default();
    let placement = anchor.unwrap_or(&empty);
    let side = anchor.map_or(AnchorSide::Right, |a| a.side).as_str();
    let _ = el.set_attribute("data-side", side);
    let bottom_val = if anchor.is_none() {
        ""
    } else if placement.bottom.is_empty() {
        "auto"
    } else {
        placement.bottom.as_str()
    };
    if placement.top == "auto" {
        let _ = el.set_attribute("data-valign", "bottom");
    } else {
        let _ = el.remove_attribute("data-valign");
    }
    for (name, value) in [
        ("left", placement.left.as_str()),
        ("right", placement.right.as_str()),
        ("top", placement.top.as_str()),
        ("bottom", bottom_val),
        ("--hm-pool-width", placement.width.as_str()),
        ("--hm-pool-height", placement.height.as_str()),
    ] {
        crate::overlay::layout::write_style(html_el, name, value);
    }
}

fn card_type_label(dict: &crate::i18n::I18n, lite: &CardLiteVM) -> String {
    let Some(ct) = lite.card_type.as_deref() else {
        return String::new();
    };
    let key = if ct.eq_ignore_ascii_case("MINION") {
        "analysis.minion"
    } else if ct.eq_ignore_ascii_case("SPELL") {
        "analysis.spell"
    } else if ct.eq_ignore_ascii_case("WEAPON") {
        "analysis.weapon"
    } else if ct.eq_ignore_ascii_case("LOCATION") {
        "analysis.location"
    } else if ct.eq_ignore_ascii_case("HERO") {
        "analysis.hero"
    } else {
        return String::new();
    };
    dict.text(key)
}

fn rarity_slug(lite: Option<&CardLiteVM>) -> &'static str {
    let Some(c) = lite else {
        return "rare";
    };
    match c.rarity.as_deref() {
        Some("LEGENDARY") => "legendary",
        Some("EPIC") => "epic",
        Some("RARE") => "rare",
        Some("COMMON" | "FREE") => "common",
        _ => "common",
    }
}

fn make_card_frame_ph(
    doc: &Document,
    tr: crate::i18n::Tr,
    cost: Option<i64>,
    name: &str,
    lite: Option<&CardLiteVM>,
) -> Option<Element> {
    let ph = new_el(doc, "div", "hm-pool-face-ph")?;
    let r_slug = rarity_slug(lite);
    let _ = ph.set_attribute("data-rarity", r_slug);
    if let Some(c) = cost {
        if let Some(gem) = new_text_el(doc, "span", "hm-cf-gem", &c.to_string()) {
            let _ = gem.set_attribute("data-rarity", r_slug);
            let _ = ph.append_child(&gem);
        }
    }
    if let Some(art) = new_el(doc, "span", "hm-cf-art") {
        let _ = art.set_attribute("aria-hidden", "true");
        let _ = ph.append_child(&art);
    }
    if let Some(banner) = new_text_el(doc, "span", "hm-cf-banner", name) {
        let _ = ph.append_child(&banner);
    }
    let dict = tr.now();
    let type_line = lite.map(|c| card_type_label(&dict, c)).unwrap_or_default();
    let mut rules_parts = Vec::new();
    if let Some(c) = lite {
        if let Some(mechs) = c.mechanics.as_deref() {
            for m in mechs {
                let key = format!("marker.{}", m.to_ascii_uppercase());
                if dict.has(&key) {
                    rules_parts.push(dict.text(&key));
                }
            }
        }
        if let Some([atk, hp]) = c.generation_stat_bonus {
            rules_parts.push(format!("{atk:+}/{hp:+}"));
        }
        if let Some(disc) = c.generation_discount.filter(|&d| d > 0) {
            rules_parts.push(format!("(-{disc})"));
        }
    }
    let has_rules = !rules_parts.is_empty();
    let box_text = if has_rules {
        rules_parts.join(" · ")
    } else {
        type_line.clone()
    };
    if has_rules && !type_line.is_empty() {
        if let Some(tp) = new_text_el(doc, "span", "hm-cf-type", &type_line) {
            let _ = ph.append_child(&tp);
        }
    }
    if !box_text.is_empty() {
        if let Some(box_el) = new_text_el(doc, "span", "hm-cf-box", &box_text) {
            let _ = ph.append_child(&box_el);
        }
    }
    if let Some(c) = lite {
        let ct = c.card_type.as_deref().unwrap_or_default();
        let show_atk = c.attack.is_some()
            && !ct.eq_ignore_ascii_case("SPELL")
            && !ct.eq_ignore_ascii_case("LOCATION");
        let show_hp = c.health.is_some() && !ct.eq_ignore_ascii_case("SPELL");
        if show_atk || show_hp {
            if let Some(stats) = new_el(doc, "span", "hm-cf-stats") {
                if let Some(atk) = c.attack.filter(|_| show_atk) {
                    if let Some(el) =
                        new_text_el(doc, "span", "hm-cf-stat hm-cf-atk", &atk.to_string())
                    {
                        let _ = stats.append_child(&el);
                    }
                }
                if let Some(hp) = c.health.filter(|_| show_hp) {
                    if let Some(el) =
                        new_text_el(doc, "span", "hm-cf-stat hm-cf-hp", &hp.to_string())
                    {
                        let _ = stats.append_child(&el);
                    }
                }
                let _ = ph.append_child(&stats);
            }
        }
    }
    Some(ph)
}

#[inline(never)]
#[expect(
    clippy::too_many_arguments,
    reason = "构建单张卡面节点需同时携带文档句柄、翻译句柄、费用/名称/品质/组装文与完整元数据"
)]
fn make_face_el(
    doc: &Document,
    tr: crate::i18n::Tr,
    card_id: &str,
    cost: Option<i64>,
    name: &str,
    premium: Option<i64>,
    lite: Option<&CardLiteVM>,
    assemble: Option<&AssembleComponentVM>,
    lang: &str,
    eager: bool,
    hi_res: bool,
) -> Option<Element> {
    let wrap = new_el(doc, "div", "hm-pool-face")?;
    if let Some(p) = premium.filter(|&p| (1..=3).contains(&p)) {
        let _ = wrap.set_attribute("data-premium", &p.to_string());
    }
    if let Some(ph) = make_card_frame_ph(doc, tr, cost, name, lite) {
        let _ = wrap.append_child(&ph);
    }
    if let Some(src) = card_art_pool_face(card_id, lang, eager || hi_res, premium) {
        let img = new_el(doc, "img", "")?;
        let _ = img.set_attribute("src", &src);
        let alt = match cost {
            Some(c) => format!("{c} {name}"),
            None => name.to_owned(),
        };
        let _ = img.set_attribute("alt", &alt);
        if !eager {
            let _ = img.set_attribute("loading", "lazy");
        }
        let _ = img.set_attribute("decoding", "async");
        let _ = wrap.append_child(&img);
    } else {
        let _ = wrap.class_list().add_1("hm-pool-face-fallback");
    }
    if let Some(asm) = assemble {
        let zh = lang.starts_with("zh");
        let parts: [&str; 2] = [0, 1].map(|i| {
            let primary = if zh { &asm.zh[i] } else { &asm.en[i] };
            let fallback = if zh { &asm.en[i] } else { &asm.zh[i] };
            if !primary.is_empty() {
                primary.as_str()
            } else {
                fallback.as_str()
            }
        });
        if parts.iter().any(|p| !p.is_empty()) {
            if let Some(ov) = new_el(doc, "div", "hm-pool-face-asm") {
                for p in parts.iter().filter(|p| !p.is_empty()) {
                    if let Some(line) = new_text_el(doc, "span", "hm-pool-face-asm-line", p) {
                        let _ = ov.append_child(&line);
                    }
                }
                let _ = wrap.append_child(&ov);
            }
        }
    }
    Some(wrap)
}

/// 纯整型万分比格式化（0–10000 -> `0.1%`–`100%`），禁止链入 Rust 浮点格式化。
fn format_bp(bp: u16) -> String {
    let tenths = (u32::from(bp) + 5) / 10;
    if tenths >= 1000 {
        "100%".to_owned()
    } else if tenths % 10 == 0 {
        format!("{}%", tenths / 10)
    } else {
        format!("{}.{}%", tenths / 10, tenths % 10)
    }
}

#[inline(never)]
fn append_card_dom(
    doc: &Document,
    grid: &Element,
    tr: crate::i18n::Tr,
    card: Option<&CardLiteVM>,
    lang: &str,
    stats_display: Option<StatsDisplay>,
    hi_res: bool,
) {
    let Some(card) = card else {
        if let Some(back) = new_el(doc, "div", "hm-pool-face hm-pool-back") {
            let _ = back.set_attribute("aria-hidden", "true");
            let _ = grid.append_child(&back);
        }
        return;
    };
    let display_cost = card
        .retained_cost
        .or(card.generation_cost)
        .or((card.cost >= 0).then_some(card.cost));
    let clean_name = card
        .name
        .rsplit_once(" ×")
        .filter(|(_, n)| n.parse::<u32>().is_ok())
        .map_or(card.name.as_str(), |(base, _)| base);
    let Some(art) = make_face_el(
        doc,
        tr,
        &card.card_id,
        display_cost,
        clean_name,
        None,
        Some(card),
        None,
        lang,
        false,
        hi_res,
    ) else {
        return;
    };
    if !card.card_id.is_empty() {
        let _ = art.set_attribute("data-pool-card", &card.card_id);
        if let Some(cost) = display_cost {
            let _ = art.set_attribute("data-pool-cost", &cost.to_string());
        }
        let _ = art.set_attribute("data-pool-name", clean_name);
        let _ = art.set_attribute("tabindex", "0");
        let _ = art.set_attribute("role", "button");
    }
    let dict = tr.now();
    let cost_annotation = card
        .retained_cost
        .map(|cost| dict.format("pop.retainedHandCost", &[("n", &cost.to_string())]))
        .or_else(|| {
            card.generation_cost
                .map(|cost| dict.format("pop.generatedHandCost", &[("n", &cost.to_string())]))
        })
        .or_else(|| {
            card.generation_discount
                .map(|amount| dict.format("pop.generatedDiscount", &[("n", &amount.to_string())]))
        });
    let stat_bonus = (|| {
        let ([attack, health], full_label, bonus_label) = if let Some(bonus) = card.finale_bonus {
            (
                bonus,
                "pop.finaleGeneratedStats",
                "pop.finaleGeneratedBonus",
            )
        } else {
            (
                card.generation_stat_bonus?,
                "pop.generatedStats",
                "pop.generatedBonus",
            )
        };
        let bonus = format!("{attack:+}/{health:+}");
        Some(match card.attack.zip(card.health) {
            Some((a, h)) => {
                let stats = format!("{}/{}", a.saturating_add(attack), h.saturating_add(health));
                dict.format(full_label, &[("bonus", &bonus), ("stats", &stats)])
            }
            None => dict.format(bonus_label, &[("bonus", &bonus)]),
        })
    })();
    let stats = stats_display.and_then(|_| match (card.attack, card.health) {
        (Some(attack), Some(health)) => Some(format!("{attack}/{health}")),
        (Some(attack), None) => {
            Some(dict.format("pop.summonAttackOnly", &[("n", &attack.to_string())]))
        }
        (None, Some(health)) => {
            Some(dict.format("pop.summonHealthOnly", &[("n", &health.to_string())]))
        }
        (None, None) => None,
    });
    let copy_count = card
        .copies
        .filter(|&n| n > 1)
        .map(|n| format!("×{n}"))
        .or_else(|| {
            card.name
                .rsplit_once(" ×")
                .and_then(|(_, n)| n.parse::<u32>().ok())
                .filter(|&n| n > 1)
                .map(|n| format!("×{n}"))
        });
    let odds_label = card.odds_bp.map(format_bp);
    if cost_annotation.is_some()
        || stat_bonus.is_some()
        || stats.is_some()
        || copy_count.is_some()
        || odds_label.is_some()
    {
        if let Some(wrap) = new_el(doc, "div", "hm-pool-summon") {
            if let Some(display) =
                stats_display.filter(|_| card.attack.is_some() || card.health.is_some())
            {
                let tip_key = match display {
                    StatsDisplay::OnSummon => "pop.summonStatsAtCreation",
                    StatsDisplay::OnTransform => "pop.transformStatsAtChange",
                };
                let _ = wrap.set_attribute("data-tip", &dict.text(tip_key));
            }
            let _ = wrap.append_child(&art);
            for label in cost_annotation
                .iter()
                .chain(&stat_bonus)
                .chain(&stats)
                .chain(&copy_count)
            {
                if let Some(span) = new_text_el(doc, "span", "hm-pool-summon-stats", label) {
                    let _ = wrap.append_child(&span);
                }
            }
            if let Some(odds) = odds_label.as_deref() {
                if let Some(span) =
                    new_text_el(doc, "span", "hm-pool-summon-stats hm-pool-odds", odds)
                {
                    let _ = wrap.append_child(&span);
                }
            }
            let _ = grid.append_child(&wrap);
        }
    } else {
        let _ = grid.append_child(&art);
    }
}

/// 分组标题右侧张数徽章：抽牌池同卡名多张合并（`copies > 1`）按牌库剩余总张数计，其余按条数计。
fn group_badge_count(group: &Group) -> usize {
    group
        .cards
        .iter()
        .map(|c| {
            c.copies
                .and_then(|n| usize::try_from(n).ok())
                .filter(|&n| n > 0)
                .unwrap_or(1)
        })
        .sum::<usize>()
        .saturating_add(group.unknown)
}

fn sort_assemble_options(
    options: &[AssembleOptionRateVM],
    sort: AssemblePoolSort,
) -> Vec<&AssembleOptionRateVM> {
    let mut list: Vec<&AssembleOptionRateVM> = options.iter().collect();
    list.sort_by(|a, b| match sort {
        AssemblePoolSort::Appearance => b
            .appearance_bp
            .cmp(&a.appearance_bp)
            .then_with(|| b.pick_rate_bp.cmp(&a.pick_rate_bp))
            .then_with(|| b.count.cmp(&a.count))
            .then_with(|| a.name.cmp(&b.name)),
        AssemblePoolSort::PickRate => b
            .pick_rate_bp
            .cmp(&a.pick_rate_bp)
            .then_with(|| b.appearance_bp.cmp(&a.appearance_bp))
            .then_with(|| b.count.cmp(&a.count))
            .then_with(|| a.name.cmp(&b.name)),
    });
    list
}

fn append_assemble_rate_col(
    doc: &Document,
    cols_el: &Element,
    dict: &crate::i18n::I18n,
    lang: &str,
    title: &str,
    options: &[AssembleOptionRateVM],
    sort: AssemblePoolSort,
) {
    let Some(col) = new_el(doc, "div", "hm-assemble-col") else {
        return;
    };
    if let Some(hd) = new_text_el(doc, "div", "hm-assemble-col-hd", title) {
        let _ = col.append_child(&hd);
    }
    let zh = lang.starts_with("zh");
    let app_lbl = dict.text("pop.assembleAppearShort");
    let pick_lbl = dict.text("pop.assemblePickShort");
    for opt in sort_assemble_options(options, sort) {
        let Some(row) = new_el(doc, "div", "hm-assemble-opt") else {
            continue;
        };
        if !opt.card_id.is_empty() {
            let _ = row.set_attribute("data-pool-card", &opt.card_id);
            let _ = row.set_attribute("data-pool-name", &opt.name);
            let _ = row.set_attribute("tabindex", "0");
            let _ = row.set_attribute("role", "button");
        }
        let body = if zh && !opt.zh.is_empty() {
            opt.zh.as_str()
        } else if !opt.en.is_empty() {
            opt.en.as_str()
        } else {
            opt.name.as_str()
        };
        if let Some(txt) = new_text_el(doc, "span", "hm-assemble-opt-text", body) {
            let _ = row.append_child(&txt);
        }
        if opt.appearance_bp.is_some() || opt.pick_rate_bp.is_some() {
            if let Some(rates) = new_el(doc, "span", "hm-asm-rates") {
                let pick_primary = sort == AssemblePoolSort::PickRate && opt.pick_rate_bp.is_some();
                if let Some(bp) = opt.appearance_bp {
                    let cls = if pick_primary {
                        "hm-asm-rate"
                    } else {
                        "hm-asm-rate is-primary"
                    };
                    if let Some(a) =
                        new_text_el(doc, "span", cls, &format!("{app_lbl} {}", format_bp(bp)))
                    {
                        let _ = rates.append_child(&a);
                    }
                }
                if let Some(bp) = opt.pick_rate_bp {
                    let cls = if pick_primary || opt.appearance_bp.is_none() {
                        "hm-asm-rate is-primary"
                    } else {
                        "hm-asm-rate"
                    };
                    if let Some(p) =
                        new_text_el(doc, "span", cls, &format!("{pick_lbl} {}", format_bp(bp)))
                    {
                        let _ = rates.append_child(&p);
                    }
                }
                let _ = row.append_child(&rates);
            }
        }
        let _ = col.append_child(&row);
    }
    let _ = cols_el.append_child(&col);
}

#[inline(never)]
fn append_assemble_panel_dom(
    doc: &Document,
    section: &Element,
    tr: crate::i18n::Tr,
    lang: &str,
    asm: &AssemblePoolVM,
    sort: AssemblePoolSort,
) {
    let dict = tr.now();
    let Some(wrap) = new_el(doc, "div", "hm-assemble-wrap") else {
        return;
    };
    let first = asm.first_options.as_deref().unwrap_or(&[]);
    let bodies = asm.body_options.as_deref().unwrap_or(&[]);
    let second = asm.second_options.as_deref().unwrap_or(&[]);
    let has_pick_rates = first
        .iter()
        .chain(second.iter())
        .any(|o| o.pick_rate_bp.is_some());
    let effective_sort = if has_pick_rates {
        sort
    } else {
        AssemblePoolSort::Appearance
    };
    if has_pick_rates {
        if let Some(bar) = new_el(doc, "div", "hm-assemble-bar") {
            if let Some(lbl) = new_text_el(
                doc,
                "span",
                "hm-assemble-sort-lbl",
                &dict.text("pop.assembleSortLabel"),
            ) {
                let _ = bar.append_child(&lbl);
            }
            for (val, key, active) in [
                (
                    "appearance",
                    "pop.assembleSortAppearance",
                    effective_sort == AssemblePoolSort::Appearance,
                ),
                (
                    "pickRate",
                    "pop.assembleSortPickRate",
                    effective_sort == AssemblePoolSort::PickRate,
                ),
            ] {
                let cls = if active {
                    "hm-assemble-sort is-active"
                } else {
                    "hm-assemble-sort"
                };
                if let Some(btn) = new_text_el(doc, "button", cls, &dict.text(key)) {
                    let _ = btn.set_attribute("type", "button");
                    let _ = btn.set_attribute("data-assemble-sort", val);
                    let _ =
                        btn.set_attribute("aria-pressed", if active { "true" } else { "false" });
                    let _ = bar.append_child(&btn);
                }
            }
            let _ = wrap.append_child(&bar);
        }
    }
    if let Some(cols) = new_el(doc, "div", "hm-assemble-cols") {
        append_assemble_rate_col(
            doc,
            &cols,
            &dict,
            lang,
            &dict.text("pop.assembleFirstCol"),
            first,
            effective_sort,
        );
        if let Some(mid) = new_el(doc, "div", "hm-assemble-col hm-assemble-col-body") {
            if let Some(hd) = new_text_el(
                doc,
                "div",
                "hm-assemble-col-hd",
                &dict.text("pop.assembleBodyCol"),
            ) {
                let _ = mid.append_child(&hd);
            }
            if let Some(grid) = new_el(doc, "div", "hm-pool-grid hm-assemble-body-grid") {
                let _ = grid.set_attribute("data-cols", "2");
                let hi_res = bodies.len() <= 8;
                for card in bodies {
                    append_card_dom(doc, &grid, tr, Some(card), lang, None, hi_res);
                }
                let _ = mid.append_child(&grid);
            }
            let _ = cols.append_child(&mid);
        }
        append_assemble_rate_col(
            doc,
            &cols,
            &dict,
            lang,
            &dict.text("pop.assembleSecondCol"),
            second,
            effective_sort,
        );
        let _ = wrap.append_child(&cols);
    }
    if let Some(extra) = asm.extra_cards.as_deref().filter(|v| !v.is_empty()) {
        if let Some(strip) = new_el(doc, "div", "hm-assemble-extra") {
            if let Some(hd) = new_text_el(
                doc,
                "div",
                "hm-assemble-col-hd",
                &dict.text("pop.assembleExtraTitle"),
            ) {
                let _ = strip.append_child(&hd);
            }
            if let Some(grid) = new_el(doc, "div", "hm-pool-grid hm-assemble-extra-grid") {
                let cols = extra.len().clamp(1, 3);
                let _ = grid.set_attribute("data-cols", &cols.to_string());
                for card in extra {
                    append_card_dom(doc, &grid, tr, Some(card), lang, None, true);
                }
                let _ = strip.append_child(&grid);
            }
            let _ = wrap.append_child(&strip);
        }
    }
    let _ = section.append_child(&wrap);
}

#[inline(never)]
#[expect(
    clippy::too_many_arguments,
    reason = "DOM 分组挂载同时接收文档节点、滚动根、观察器槽位、翻译上下文、排序与展开状态"
)]
fn append_group_dom(
    doc: &Document,
    parent: &Element,
    scroll_root: &Element,
    observers: &mut Vec<PoolPageObserver>,
    tr: crate::i18n::Tr,
    lang: &str,
    group: &Group,
    group_idx: usize,
    expanded: bool,
    assemble_sort: AssemblePoolSort,
    cols: usize,
    min_initial: usize,
) {
    let Some(section) = new_el(
        doc,
        "section",
        if group.highlight {
            "hm-pool-sec hm-pool-synergy"
        } else {
            "hm-pool-sec"
        },
    ) else {
        return;
    };
    if let Some(checked) = group.checked {
        let _ = section.set_attribute("data-checked", if checked { "1" } else { "0" });
    }
    let item_count = group.cards.len().saturating_add(group.unknown);
    let badge_count = group_badge_count(group);
    if let (Some(header), Some(heading_el)) = (
        new_el(doc, "header", "hm-pool-header"),
        new_text_el(doc, "span", "hm-pool-heading", &group.label),
    ) {
        if group.checked == Some(true) {
            if let Some(chk) = new_text_el(doc, "span", "hm-pool-check", "✓") {
                let _ = chk.set_attribute("aria-hidden", "true");
                let _ = header.append_child(&chk);
            }
        }
        let _ = header.append_child(&heading_el);
        if let Some(bp) = group.discover_hit_bp.or(group.uniform_odds_bp) {
            let dict = tr.now();
            let pct = format_bp(bp);
            let odds_text = if group.discover_hit_bp.is_some() {
                dict.format("pop.poolDiscoverHit", &[("pct", &pct)])
            } else {
                dict.format("pop.poolUniformOdds", &[("pct", &pct)])
            };
            if let Some(pill) = new_text_el(doc, "span", "hm-pool-odds-pill", &odds_text) {
                if let (Some(_), Some(single_bp)) = (group.discover_hit_bp, group.uniform_odds_bp) {
                    let tip = dict.format("pop.poolUniformOdds", &[("pct", &format_bp(single_bp))]);
                    let _ = pill.set_attribute("data-tip", &tip);
                }
                let _ = header.append_child(&pill);
            }
        }
        if badge_count > 0 {
            if let Some(badge) = new_text_el(doc, "span", "hm-pool-count", &badge_count.to_string())
            {
                let _ = header.append_child(&badge);
            }
        }
        let _ = section.append_child(&header);
    }
    if let Some(asm) = group.assemble_pool.as_ref() {
        append_assemble_panel_dom(doc, &section, tr, lang, asm, assemble_sort);
        let _ = parent.append_child(&section);
        return;
    }
    if item_count > 0 {
        let truncated = !expanded && item_count > LARGE_POOL_CAP;
        let visible_cap = if truncated {
            LARGE_POOL_CAP
        } else {
            item_count
        };
        if let Some(grid) = new_el(doc, "div", "hm-pool-grid") {
            let _ = grid.set_attribute("data-cols", &cols.to_string());
            let _ = grid.set_attribute("data-pool-group-idx", &group_idx.to_string());
            let target_initial = if expanded && min_initial >= LARGE_POOL_CAP {
                min_initial.saturating_add(POOL_PAGE_SIZE)
            } else {
                min_initial.max(POOL_PAGE_SIZE)
            };
            let initial = visible_cap.min(target_initial);
            let hi_res = item_count <= 12;
            for i in 0..initial {
                append_card_dom(
                    doc,
                    &grid,
                    tr,
                    group.cards.get(i),
                    lang,
                    group.stats_display,
                    hi_res,
                );
            }
            let _ = section.append_child(&grid);
            if visible_cap > initial {
                attach_page_sentinel(
                    doc,
                    &section,
                    &grid,
                    scroll_root,
                    observers,
                    tr,
                    lang,
                    group,
                    initial,
                    visible_cap,
                );
            }
            if truncated {
                let dict = tr.now();
                if let Some(bar) = new_el(doc, "div", "hm-pool-trunc-bar") {
                    let msg = dict.format(
                        "pop.poolTruncShown",
                        &[
                            ("shown", &LARGE_POOL_CAP.to_string()),
                            ("total", &item_count.to_string()),
                        ],
                    );
                    if let Some(span) = new_text_el(doc, "span", "hm-pool-trunc-msg", &msg) {
                        let _ = bar.append_child(&span);
                    }
                    if let Some(btn) = new_text_el(
                        doc,
                        "button",
                        "hm-pool-expand-btn",
                        &dict.text("pop.poolShowAll"),
                    ) {
                        let _ = btn.set_attribute("type", "button");
                        let _ = btn.set_attribute("data-pool-expand-group", &group_idx.to_string());
                        let _ = bar.append_child(&btn);
                    }
                    let _ = section.append_child(&bar);
                }
            }
        }
    }
    let _ = parent.append_child(&section);
}

#[inline(never)]
#[expect(
    clippy::too_many_arguments,
    reason = "滚动哨兵挂载需同时携带容器、网格、滚动根、观察器、翻译与可见上限参数"
)]
fn attach_page_sentinel(
    doc: &Document,
    section: &Element,
    grid: &Element,
    scroll_root: &Element,
    observers: &mut Vec<PoolPageObserver>,
    tr: crate::i18n::Tr,
    lang: &str,
    group: &Group,
    initial: usize,
    visible_cap: usize,
) {
    let count = visible_cap.min(group.cards.len().saturating_add(group.unknown));
    let Some(sentinel) = new_el(doc, "div", "hm-pool-page-sentinel") else {
        return;
    };
    let _ = sentinel.set_attribute("aria-hidden", "true");
    let _ = section.append_child(&sentinel);

    let shown = Rc::new(Cell::new(initial));
    let cards = Rc::new(group.cards.clone());
    let grid_cb = grid.clone();
    let sentinel_cb = sentinel.clone();
    let lang_cb = lang.to_owned();
    let stats_display = group.stats_display;
    let callback = Closure::<dyn FnMut(js_sys::Array)>::new(move |entries: js_sys::Array| {
        let hit = entries.iter().any(|entry| {
            entry
                .unchecked_into::<web_sys::IntersectionObserverEntry>()
                .is_intersecting()
        });
        if !hit {
            return;
        }
        let start = shown.get();
        if start >= count {
            return;
        }
        let end = start.saturating_add(POOL_PAGE_SIZE).min(count);
        shown.set(end);
        if let Some(doc) = crate::bridge::document() {
            for i in start..end {
                append_card_dom(
                    &doc,
                    &grid_cb,
                    tr,
                    cards.get(i),
                    &lang_cb,
                    stats_display,
                    false,
                );
            }
        }
        if end >= count {
            let _ = sentinel_cb.set_attribute("hidden", "");
        }
    });
    let init = web_sys::IntersectionObserverInit::new();
    init.set_root(Some(scroll_root));
    init.set_root_margin("240px 0px");
    if let Ok(observer) =
        web_sys::IntersectionObserver::new_with_options(callback.as_ref().unchecked_ref(), &init)
    {
        observer.observe(&sentinel);
        observers.push(PoolPageObserver {
            observer,
            _callback: callback,
        });
    } else {
        let _ = sentinel.set_attribute("hidden", "");
    }
}

fn read_card_attrs(el: &Element, prefix: &str) -> Option<MainCard> {
    let card_id = el
        .get_attribute(&format!("data-{prefix}-card"))
        .filter(|id| !id.is_empty())?;
    let cost = el
        .get_attribute(&format!("data-{prefix}-cost"))
        .and_then(|s| s.parse().ok());
    let name = el
        .get_attribute(&format!("data-{prefix}-name"))
        .unwrap_or_default();
    let premium = el
        .get_attribute(&format!("data-{prefix}-premium"))
        .and_then(|s| s.parse().ok());
    let lite = find_pool_card_lite(&card_id);
    Some(MainCard {
        card_id,
        name,
        cost,
        premium,
        lite,
        assemble: None,
    })
}

pub(super) fn sync_pool_zoom(
    root: &Element,
    tr: crate::i18n::Tr,
    hovered: Option<&Element>,
    base_main: Option<&MainCard>,
    lang: &str,
) {
    if root.has_attribute("hidden") {
        return;
    }
    let target_face = hovered.and_then(|node| {
        node.closest(
            ".hm-pool-grid .hm-pool-face[data-pool-card], .hm-assemble-opt[data-pool-card]",
        )
        .ok()
        .flatten()
    });
    if let Ok(prev_list) =
        root.query_selector_all(".hm-pool-face.is-zoomed, .hm-assemble-opt.is-zoomed")
    {
        for i in 0..prev_list.length() {
            if let Some(el) = prev_list.item(i).and_then(|n| n.dyn_into::<Element>().ok()) {
                if target_face.as_ref() != Some(&el) {
                    let _ = el.class_list().remove_1("is-zoomed");
                }
            }
        }
    }
    let Some(main_el) = root.query_selector(".hm-pool-main").ok().flatten() else {
        return;
    };
    let next = if let Some(face) = target_face {
        let _ = face.class_list().add_1("is-zoomed");
        read_card_attrs(&face, "pool")
    } else {
        base_main
            .cloned()
            .or_else(|| read_card_attrs(&main_el, "base"))
    };
    let Some(card) = next else {
        let _ = main_el.set_attribute("hidden", "");
        let _ = main_el.remove_attribute("data-shown-key");
        let _ = main_el.remove_attribute("data-shown-rich");
        return;
    };
    let _ = main_el.remove_attribute("hidden");
    let shown_key = card.shown_key(lang);
    if main_el.get_attribute("data-shown-key").as_deref() == Some(shown_key.as_str()) {
        return;
    }
    let Some(doc) = crate::bridge::document() else {
        return;
    };
    // 保留可能挂在 `.hm-pool-main` 上的独立关闭按钮（无右栏钉住态）
    remove_all(&main_el, ".hm-pool-face");
    if let Some(face) = make_face_el(
        &doc,
        tr,
        &card.card_id,
        card.cost,
        &card.name,
        card.premium,
        card.lite.as_ref(),
        card.assemble.as_ref(),
        lang,
        true,
        true,
    ) {
        let _ = main_el.set_attribute("data-shown-key", &shown_key);
        let _ = main_el.toggle_attribute_with_force("data-shown-rich", card.lite.is_some());
        let _ = main_el.insert_before(&face, main_el.first_child().as_ref());
    }
}

fn scroll_hint_text(
    s: &TooltipState,
    total_cards: usize,
    pinned: bool,
    is_ui_hover: bool,
) -> Option<String> {
    if pinned || is_ui_hover || s.hold_active || total_cards <= 6 {
        return None;
    }
    let locked = s.ctx.frame.locked.get_untracked();
    let peek = s.ctx.ui.peek.get_untracked();
    if !locked || peek {
        return None;
    }
    let binding = s
        .ctx
        .frame
        .settings
        .with_untracked(|settings| settings.as_ref().map(|v| v.pool_scroll_binding.clone()))
        .unwrap_or_else(hm_contract::hotkey::default_pool_hold);
    if binding.is_empty() {
        return None;
    }
    let dict = s.ctx.tr.now();
    let key = match binding.as_str() {
        "MouseMiddle" => dict.text("pop.poolMouseMiddle"),
        "Mouse4" => dict.text("pop.poolMouse4"),
        "Mouse5" => dict.text("pop.poolMouse5"),
        _ => binding,
    };
    Some(dict.format("pop.poolScrollHint", &[("key", &key)]))
}

pub(super) fn update_pool_style(s: &TooltipState) {
    let Some(el) = s.hover_el.as_ref() else {
        return;
    };
    let anchor = if s.played.is_some() {
        s.played_anchor.as_ref()
    } else if s.has_opp_content() {
        s.opp_anchor.as_ref()
    } else {
        s.native_anchor.as_ref()
    };
    apply_anchor(el, anchor);
}

fn append_intel_dom(doc: &Document, parent: &Element, intel: &[(String, String)]) {
    if intel.is_empty() {
        return;
    }
    let Some(sec) = new_el(doc, "section", "hm-pool-intel") else {
        return;
    };
    for (k, v) in intel {
        let note = k.is_empty();
        let row_cls = if note {
            "hm-pool-intel-row hm-pool-intel-note"
        } else {
            "hm-pool-intel-row"
        };
        let Some(row) = new_el(doc, "div", row_cls) else {
            continue;
        };
        if !note {
            if let Some(key_el) = new_text_el(doc, "span", "hm-pool-intel-k", k) {
                let _ = row.append_child(&key_el);
            }
        }
        if let Some(val_el) = new_text_el(doc, "span", "hm-pool-intel-v", v) {
            let _ = row.append_child(&val_el);
        }
        let _ = sec.append_child(&row);
    }
    let _ = parent.append_child(&sec);
}

fn ensure_shell(doc: &Document, host: &Element) -> Option<(Element, Element, Element)> {
    let shell = host
        .query_selector(":scope > .hm-pool-shell")
        .ok()
        .flatten()
        .or_else(|| {
            let s = new_el(doc, "div", "hm-pool-shell")?;
            let _ = host.append_child(&s);
            Some(s)
        })?;
    let main_el = shell
        .query_selector(":scope > .hm-pool-main")
        .ok()
        .flatten()
        .or_else(|| {
            let m = new_el(doc, "div", "hm-pool-main")?;
            let _ = shell.append_child(&m);
            Some(m)
        })?;
    let side_col = shell
        .query_selector(":scope > .hm-pool-side-col")
        .ok()
        .flatten()
        .or_else(|| {
            let c = new_el(doc, "div", "hm-pool-side-col")?;
            let _ = shell.append_child(&c);
            Some(c)
        })?;
    Some((shell, main_el, side_col))
}

struct ResolvedPoolView {
    pinned: bool,
    pin_req: Option<u64>,
    main_card: Option<MainCard>,
    status_text: Option<String>,
    groups_list: Vec<Group>,
    intel_list: Vec<(String, String)>,
    view_id: u64,
    is_native: bool,
}

fn resolve_pool_view(s: &TooltipState, dict: &crate::i18n::I18n) -> Option<ResolvedPoolView> {
    if let Some(panel) = s.played.as_ref() {
        let main = s.active_main_card();
        let (status, list, intel) = match &s.played_content {
            PlayedContent::Loading => (
                main.is_none().then(|| dict.text("pop.playedPoolLoading")),
                Vec::new(),
                Vec::new(),
            ),
            PlayedContent::Unavailable => (
                main.is_none()
                    .then(|| dict.text("pop.playedPoolUnavailable")),
                Vec::new(),
                Vec::new(),
            ),
            PlayedContent::Ready { groups, intel } if groups.is_empty() && intel.is_empty() => (
                (main.is_none() || !s.drill_stack.is_empty())
                    .then(|| dict.text("pop.playedPoolEmpty")),
                Vec::new(),
                Vec::new(),
            ),
            PlayedContent::Ready { groups, intel } => (None, groups.clone(), intel.clone()),
        };
        return Some(ResolvedPoolView {
            pinned: true,
            pin_req: Some(panel.request),
            main_card: main,
            status_text: status,
            groups_list: list,
            intel_list: intel,
            view_id: panel.request | (1_u64 << 63),
            is_native: false,
        });
    }
    if s.has_opp_content() {
        return Some(ResolvedPoolView {
            pinned: false,
            pin_req: None,
            main_card: s.opp_main.clone(),
            status_text: None,
            groups_list: s.opp.clone(),
            intel_list: s.opp_intel.clone(),
            view_id: s.opp_view_id,
            is_native: false,
        });
    }
    if s.has_native_content() {
        return Some(ResolvedPoolView {
            pinned: false,
            pin_req: None,
            main_card: None,
            status_text: None,
            groups_list: s.hover.clone(),
            intel_list: s.hover_intel.clone(),
            view_id: s.hover_view_id,
            is_native: true,
        });
    }
    None
}

fn sync_main_card_el(
    doc: &Document,
    tr: crate::i18n::Tr,
    main_el: &Element,
    main_card: Option<&MainCard>,
    lang: &str,
) {
    if let Some(card) = main_card {
        let _ = main_el.remove_attribute("hidden");
        let _ = main_el.set_attribute("data-base-card", &card.card_id);
        let _ = main_el.set_attribute("data-base-name", &card.name);
        match card.cost {
            Some(c) => {
                let _ = main_el.set_attribute("data-base-cost", &c.to_string());
            }
            None => {
                let _ = main_el.remove_attribute("data-base-cost");
            }
        }
        match card.premium.filter(|&p| p > 0) {
            Some(p) => {
                let _ = main_el.set_attribute("data-base-premium", &p.to_string());
            }
            None => {
                let _ = main_el.remove_attribute("data-base-premium");
            }
        }
        let key = card.shown_key(lang);
        let has_rich = card.lite.is_some();
        let prev_rich = main_el.has_attribute("data-shown-rich");
        if main_el.get_attribute("data-shown-key").as_deref() != Some(key.as_str())
            || (has_rich
                && !prev_rich
                && main_el
                    .query_selector(".hm-pool-face-ph")
                    .ok()
                    .flatten()
                    .is_some())
        {
            remove_all(main_el, ".hm-pool-face");
            if let Some(face) = make_face_el(
                doc,
                tr,
                &card.card_id,
                card.cost,
                &card.name,
                card.premium,
                card.lite.as_ref(),
                card.assemble.as_ref(),
                lang,
                true,
                true,
            ) {
                let _ = main_el.set_attribute("data-shown-key", &key);
                let _ = main_el.toggle_attribute_with_force("data-shown-rich", has_rich);
                let _ = main_el.insert_before(&face, main_el.first_child().as_ref());
            }
        }
    } else {
        let _ = main_el.set_attribute("hidden", "");
        let _ = main_el.remove_attribute("data-base-card");
        let _ = main_el.remove_attribute("data-base-name");
        let _ = main_el.remove_attribute("data-base-cost");
        let _ = main_el.remove_attribute("data-base-premium");
        let _ = main_el.remove_attribute("data-shown-key");
        let _ = main_el.remove_attribute("data-shown-rich");
        main_el.set_text_content(None);
    }
}

#[inline(never)]
pub(super) fn render_pool_dom(s: &mut TooltipState) {
    let Some(el) = s.hover_el.clone() else { return };
    let tr = s.ctx.tr;
    let dict = tr.now();
    let Some(ResolvedPoolView {
        pinned,
        pin_req,
        main_card,
        status_text,
        groups_list,
        intel_list,
        view_id,
        is_native,
    }) = resolve_pool_view(s, &dict)
    else {
        let _ = el.set_attribute("hidden", "");
        let _ = el.remove_attribute("data-scroll");
        let _ = el.remove_attribute("data-bridged");
        let _ = el.remove_attribute("data-played-request");
        let _ = el.remove_attribute("data-native");
        let _ = el.remove_attribute("aria-label");
        s.rendered_id = None;
        s.expanded_groups.clear();
        s.hover_observers.clear();
        return;
    };

    // 池浮窗上屏时仅当当前 `#hm-tip` 锚点属于池浮窗抑制范围时才收起盒体，保留无关子锚点（如发现条件胶囊）提示。
    if crate::tip::current_anchor().is_none_or(|a| super::suppresses_tip_with(s, &a)) {
        crate::tip::dismiss_tip_box();
    }

    let same_view = s.rendered_id == Some(view_id);
    if s.rendered_id.is_some_and(|prev| prev != view_id) {
        s.expanded_groups.clear();
    }
    let (saved_scroll, saved_counts) = if same_view {
        let side = el.query_selector(".hm-pool-side").ok().flatten();
        let scroll = side.as_ref().map_or(0, Element::scroll_top);
        let counts = el
            .query_selector_all(".hm-pool-grid[data-pool-group-idx]")
            .ok()
            .map(|grids| {
                (0..grids.length())
                    .filter_map(|i| grids.item(i)?.dyn_into::<Element>().ok())
                    .filter_map(|g| {
                        let gidx = g
                            .get_attribute("data-pool-group-idx")?
                            .parse::<usize>()
                            .ok()?;
                        let count = usize::try_from(g.child_element_count()).unwrap_or(0);
                        Some((gidx, count))
                    })
                    .collect::<std::collections::HashMap<usize, usize>>()
            })
            .unwrap_or_default();
        (scroll, counts)
    } else {
        (0, std::collections::HashMap::new())
    };

    let _ = el.remove_attribute("hidden");
    if is_native {
        let _ = el.set_attribute("data-native", "1");
    } else {
        let _ = el.remove_attribute("data-native");
    }
    if let Some(req) = pin_req {
        let _ = el.set_attribute("data-played-request", &req.to_string());
        if let Some(card) = main_card.as_ref() {
            let _ = el.set_attribute("aria-label", &card.name);
        }
    } else {
        let _ = el.remove_attribute("data-played-request");
        let _ = el.remove_attribute("aria-label");
    }

    let total_cards: usize = groups_list
        .iter()
        .map(|g| g.cards.len().saturating_add(g.unknown))
        .sum();
    let show_side = !s.drill_stack.is_empty()
        || status_text.is_some()
        || !groups_list.is_empty()
        || !intel_list.is_empty();
    let (is_ui_hover, interactive, bridged) = pool_hover_flags(
        pinned,
        show_side,
        s.has_opp_content(),
        s.mem_opp_hand_active,
        s.has_native_content(),
        s.hold_active,
    );
    if interactive {
        let _ = el.set_attribute("data-scroll", "1");
    } else {
        let _ = el.remove_attribute("data-scroll");
    }
    if bridged {
        let _ = el.set_attribute("data-bridged", "1");
    } else {
        let _ = el.remove_attribute("data-bridged");
    }

    update_pool_style(s);
    s.hover_observers.clear();
    s.rendered_id = Some(view_id);

    let Some(doc) = crate::bridge::document() else {
        return;
    };
    let restore_focus = capture_tooltip_focus(&doc);
    let Some((_shell, main_el, side_col)) = ensure_shell(&doc, &el) else {
        return;
    };
    let lang = s.ctx.frame.lang.get_untracked();

    // 主卡面板按 `(card_id, cost, premium, name)` 原位复用，异步详情返回时绝不销毁重建已解码的 `<img>`。
    sync_main_card_el(&doc, tr, &main_el, main_card.as_ref(), &lang);

    // 无关联牌普通卡钉住时：不渲染空右栏，在主卡右上挂紧凑关闭按钮
    remove_all(&main_el, ".hm-pool-main-close");
    if pinned && !show_side {
        if let Some(btn) = new_text_el(&doc, "button", "hm-pool-close hm-pool-main-close", "×") {
            let _ = btn.set_attribute("type", "button");
            let _ = btn.set_attribute("aria-label", &dict.text("pop.playedPoolClose"));
            let _ = btn.add_event_listener_with_callback(
                "click",
                s.played_close_cb.as_ref().unchecked_ref(),
            );
            let _ = main_el.append_child(&btn);
        }
    }

    side_col.set_text_content(None);
    if !show_side {
        let _ = side_col.set_attribute("hidden", "");
        restore_tooltip_focus(&el, restore_focus);
        return;
    }
    let _ = side_col.remove_attribute("hidden");

    if pinned || s.hold_active {
        if let Some(bar) = new_el(&doc, "header", "hm-pool-pin-bar") {
            let bar_title = main_card
                .as_ref()
                .map(|c| c.name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| dict.text("pop.related"));
            if !s.drill_stack.is_empty() {
                if let Some(back_btn) = new_text_el(
                    &doc,
                    "button",
                    "hm-pool-back-btn",
                    &dict.text("pop.poolBack"),
                ) {
                    let _ = back_btn.set_attribute("type", "button");
                    let _ = back_btn.set_attribute("data-pool-back", "1");
                    let _ = bar.append_child(&back_btn);
                }
                if let Some(crumbs) = new_el(&doc, "nav", "hm-pool-crumbs") {
                    for (idx, entry) in s.drill_stack.iter().enumerate() {
                        let lbl = if entry.name.is_empty() {
                            &entry.card_id
                        } else {
                            &entry.name
                        };
                        if let Some(c_btn) = new_text_el(&doc, "button", "hm-pool-crumb-btn", lbl) {
                            let _ = c_btn.set_attribute("type", "button");
                            let _ = c_btn.set_attribute("data-pool-crumb", &idx.to_string());
                            let _ = crumbs.append_child(&c_btn);
                        }
                        if let Some(sep) = new_text_el(&doc, "span", "hm-pool-crumb-sep", "›") {
                            let _ = sep.set_attribute("aria-hidden", "true");
                            let _ = crumbs.append_child(&sep);
                        }
                    }
                    if let Some(cur) = new_text_el(&doc, "strong", "hm-pool-crumb-cur", &bar_title)
                    {
                        let _ = crumbs.append_child(&cur);
                    }
                    let _ = bar.append_child(&crumbs);
                }
            } else if let Some(strong) = new_text_el(&doc, "strong", "", &bar_title) {
                let _ = bar.append_child(&strong);
            }
            if let Some(btn) = new_text_el(&doc, "button", "hm-pool-close", "×") {
                let _ = btn.set_attribute("type", "button");
                let _ = btn.set_attribute("aria-label", &dict.text("pop.playedPoolClose"));
                let cb = if pinned {
                    &s.played_close_cb
                } else {
                    &s.hover_close_cb
                };
                let _ = btn.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref());
                let _ = bar.append_child(&btn);
            }
            let _ = side_col.append_child(&bar);
        }
    } else if let Some(hint) = scroll_hint_text(s, total_cards, pinned, is_ui_hover) {
        if let Some(hint_el) = new_text_el(&doc, "div", "hm-pool-hint", &hint) {
            let _ = side_col.append_child(&hint_el);
        }
    }

    if let Some(side_el) = new_el(&doc, "div", "hm-pool-side") {
        let max_cards = groups_list
            .iter()
            .map(|g| g.cards.len().saturating_add(g.unknown))
            .max()
            .unwrap_or(0);
        let assemble_3col = groups_list.iter().any(|g| g.assemble_pool.is_some());
        let assemble_split = !assemble_3col
            && groups_list.len() == 2
            && groups_list.iter().all(|g| g.assemble_branch);
        let paired = !assemble_3col
            && !assemble_split
            && groups_list.len() == 2
            && max_cards == 1
            && groups_list
                .iter()
                .all(|g| g.cards.len().saturating_add(g.unknown) == 1);
        let _ = side_el.toggle_attribute_with_force("data-assemble-3col", assemble_3col);
        let _ = side_el.toggle_attribute_with_force("data-assemble", assemble_split);
        let _ = side_el.toggle_attribute_with_force("data-paired", paired);
        let side_cols = if assemble_3col || assemble_split {
            4
        } else if paired || max_cards == 0 {
            1
        } else if max_cards <= 6 {
            max_cards.min(3)
        } else {
            4
        };
        let _ = side_el.set_attribute("data-cols", &side_cols.to_string());
        let assemble_sort = s.assemble_sort_override.unwrap_or_else(|| {
            s.ctx
                .frame
                .settings
                .with_untracked(|v| v.as_ref().map(|x| x.assemble_pool_sort).unwrap_or_default())
        });

        append_intel_dom(&doc, &side_el, &intel_list);

        if let Some(text) = status_text {
            if let Some(status_el) = new_text_el(&doc, "div", "hm-pool-status", &text) {
                let _ = status_el.set_attribute("role", "status");
                let _ = side_el.append_child(&status_el);
            }
        }

        for (idx, group) in groups_list.iter().enumerate() {
            let prev_shown = saved_counts.get(&idx).copied().unwrap_or(0);
            let g_count = group.cards.len().saturating_add(group.unknown);
            let group_cols = if assemble_split {
                g_count.clamp(1, 2)
            } else if paired || g_count == 0 {
                1
            } else if g_count <= 6 {
                g_count.min(3).min(side_cols)
            } else {
                4.min(side_cols)
            };
            let expanded = s.expanded_groups.contains(&idx);
            append_group_dom(
                &doc,
                &side_el,
                &side_el,
                &mut s.hover_observers,
                tr,
                &lang,
                group,
                idx,
                expanded,
                assemble_sort,
                group_cols,
                prev_shown,
            );
        }
        let _ = side_col.append_child(&side_el);
        if same_view && saved_scroll > 0 {
            side_el.set_scroll_top(saved_scroll);
        }
        restore_tooltip_focus(&el, restore_focus);
    }
}

enum FocusRestore {
    Selector(String, Option<String>),
    ExpandGroup(String),
}

fn capture_tooltip_focus(doc: &web_sys::Document) -> Option<FocusRestore> {
    let active = doc
        .active_element()
        .filter(|el| el.closest("#hm-pool-tooltip").ok().flatten().is_some())?;
    if let Some(v) = active.get_attribute("data-assemble-sort") {
        return Some(FocusRestore::Selector(
            format!("[data-assemble-sort='{v}']"),
            None,
        ));
    }
    if let Some(v) = active.get_attribute("data-pool-expand-group") {
        return Some(FocusRestore::ExpandGroup(v));
    }
    if let Some(v) = active.get_attribute("data-pool-card") {
        return Some(FocusRestore::Selector(
            format!("[data-pool-card='{v}']"),
            Some("[data-pool-back='1'], .hm-pool-close".to_owned()),
        ));
    }
    if active.has_attribute("data-pool-back") {
        return Some(FocusRestore::Selector(
            "[data-pool-back='1']".to_owned(),
            Some(".hm-pool-face[tabindex='0'], .hm-pool-close".to_owned()),
        ));
    }
    if let Some(v) = active.get_attribute("data-pool-crumb") {
        return Some(FocusRestore::Selector(
            format!("[data-pool-crumb='{v}']"),
            Some("[data-pool-back='1'], .hm-pool-close".to_owned()),
        ));
    }
    if active.class_list().contains("hm-pool-close") {
        return Some(FocusRestore::Selector(".hm-pool-close".to_owned(), None));
    }
    None
}

fn restore_tooltip_focus(root: &web_sys::Element, restore: Option<FocusRestore>) {
    let Some(restore) = restore else {
        return;
    };
    let target = match restore {
        FocusRestore::ExpandGroup(v) => root
            .query_selector(&format!("[data-pool-expand-group='{v}']"))
            .ok()
            .flatten()
            .or_else(|| {
                let faces = root
                    .query_selector_all(&format!(
                        ".hm-pool-grid[data-pool-group-idx='{v}'] .hm-pool-face[tabindex='0']"
                    ))
                    .ok()?;
                faces
                    .item(LARGE_POOL_CAP as u32)
                    .or_else(|| faces.item(0))
                    .and_then(|n| n.dyn_into::<web_sys::Element>().ok())
            }),
        FocusRestore::Selector(primary_sel, fallback_sel) => root
            .query_selector(&primary_sel)
            .ok()
            .flatten()
            .or_else(|| {
                fallback_sel
                    .as_deref()
                    .and_then(|sel| root.query_selector(sel).ok().flatten())
            }),
    };
    if let Some(html) = target.and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok()) {
        super::schedule_focus_after_borrow(html);
    }
}

/// 判断池浮窗是否应进入跨缝桥接态（写入 `data-bridged="1"` 并进入命中矩形）：
/// 仅面板 UI 悬停（`has_opp && !mem_opp_hand_active`）或**按住 Alt / 滚轮键时**的局内原生悬停
/// （含局内内存命中的对手手牌 `mem_opp_hand_active`）才开启交互与桥接；
/// 未按住按键的局内悬停绝不可拦截游戏棋盘鼠标事件，并照常显示滚轮快捷键提示。
fn pool_hover_flags(
    pinned: bool,
    show_side: bool,
    has_opp: bool,
    mem_opp_hand_active: bool,
    has_native: bool,
    hold_active: bool,
) -> (bool, bool, bool) {
    let is_ui_opp = has_opp && !mem_opp_hand_active;
    let has_in_game = has_native || (has_opp && mem_opp_hand_active);
    let is_ui_hover = pinned || is_ui_opp;
    let interactive = pinned || hold_active || (is_ui_hover && show_side);
    let bridged = !pinned && show_side && (is_ui_opp || (has_in_game && hold_active));
    (is_ui_hover, interactive, bridged)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_hover_without_hold_never_sets_bridged_hit_rect() {
        assert_eq!(
            pool_hover_flags(false, true, false, false, true, false),
            (false, false, false)
        );
        assert_eq!(
            pool_hover_flags(false, true, false, false, true, true),
            (false, true, true)
        );
        // 面板 UI 悬停（非内存对手手牌）直接可交互且桥接
        assert_eq!(
            pool_hover_flags(false, true, true, false, false, false),
            (true, true, true)
        );
        // R14-D2-01：局内悬停对手手牌（mem_opp_hand_active=true）未按住 Alt 绝不阻塞棋盘点击，按住 Alt 才交互桥接
        assert_eq!(
            pool_hover_flags(false, true, true, true, false, false),
            (false, false, false)
        );
        assert_eq!(
            pool_hover_flags(false, true, true, true, false, true),
            (false, true, true)
        );
        assert_eq!(
            pool_hover_flags(true, true, true, true, true, true),
            (true, true, false)
        );
        assert_eq!(
            pool_hover_flags(false, false, false, false, true, true),
            (false, true, false)
        );
    }

    fn card_with_copies(id: &str, copies: Option<i64>) -> CardLiteVM {
        CardLiteVM {
            card_id: id.to_owned(),
            name: id.to_owned(),
            cost: 1,
            copies,
            ..CardLiteVM::default()
        }
    }

    #[test]
    fn group_badge_count_sums_drawpool_copies_separately_from_grid_items() {
        let group = Group {
            label: "抽牌池".to_owned(),
            cards: vec![
                card_with_copies("A", Some(2)),
                card_with_copies("B", None),
                card_with_copies("C", Some(1)),
            ],
            unknown: 0,
            ..Group::default()
        };
        assert_eq!(group.cards.len().saturating_add(group.unknown), 3);
        assert_eq!(group_badge_count(&group), 4);

        let with_unknown = Group {
            label: "含未知".to_owned(),
            cards: vec![
                card_with_copies("A", Some(2)),
                card_with_copies("B", Some(0)),
                card_with_copies("C", Some(-1)),
            ],
            unknown: 2,
            ..Group::default()
        };
        assert_eq!(
            with_unknown
                .cards
                .len()
                .saturating_add(with_unknown.unknown),
            5
        );
        assert_eq!(group_badge_count(&with_unknown), 6);
    }
}
