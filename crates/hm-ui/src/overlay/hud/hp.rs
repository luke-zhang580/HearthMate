//! 面板头右侧英雄胶囊组 #deck-hp / #opp-hp：当前生命、上限、护甲、
//! 攻 / 法伤 / 法力，对手一侧再加牌库 / 手牌 / 奥秘数；两侧末尾是英雄身上的关键词（圣盾、扰魔、冻结等，宿主拼好的文案）。
//!
//! 读取 GameVM 英雄字段；本回合水晶数缺省时回退投影中
//! `counters` 的 `myMaxResources` / `oppMaxResources`；对手的手牌 / 牌库读 `OppVM`，奥秘数读 `SecretVM.count`（宿主没给
//! SecretVM 表示没有权威奥秘数据，不把未知写成 0）。胶囊拆分、低血阈值与法力格式由此处负责。
//! 局外整组清空并摘掉说明属性。

use leptos::prelude::*;

use super::Side;
use crate::i18n::Tr;
use crate::overlay::ctx::use_overlay;
use crate::overlay::layout::request_refit;
use crate::pages::tip_kv_attrs;

/// 生命低于此值时显示 err 态并补 ▼ 形状。
const HP_LOW_THRESHOLD: i64 = 15;

/// 一侧胶囊组输入；None 表示该项不显示。
#[derive(Clone, Debug, PartialEq, Default)]
struct HpInput {
    hp: Option<i64>,
    max_hp: Option<i64>,
    armor: Option<i64>,
    atk: Option<i64>,
    spell_power: Option<i64>,
    /// 法术伤害倍数（2^k）；k 不知道时宿主不给
    spell_power_double: Option<i64>,
    mana: Option<i64>,
    mana_max: Option<i64>,
    deck_count: Option<i64>,
    hand_size: Option<i64>,
    secret_count: Option<i64>,
    keywords: Option<Vec<hm_contract::types::UiText>>,
}

/// 一枚胶囊。
#[derive(Clone, Debug, PartialEq, Eq, Default)]
struct Pill {
    /// `hud-pill <cls>`
    cls: &'static str,
    /// `icons.svg` 里的 symbol id
    icon: &'static str,
    text: String,
    /// 护甲（`--hm-text-2` 次级，跟在生命后）
    armor: Option<String>,
    /// 低血：`data-hp-low="1"` + `.shape.bad`
    low: bool,
    /// 胶囊的键值表说明
    tip: Vec<(String, String)>,
}

/// 法力文本：两项都缺或上限非正时不出；缺一项只写另一项；齐全时写当前/上限。
fn mana_line(current: Option<i64>, max: Option<i64>) -> Option<String> {
    let max = max.filter(|m| *m > 0);
    match (current, max) {
        (None, None) => None,
        (None, Some(max)) => Some(max.to_string()),
        (Some(current), None) => Some(current.to_string()),
        (Some(current), Some(max)) => Some(format!("{current}/{max}")),
    }
}

/// 胶囊 DOM 次序也是让位次序，牌库排在手牌前面。
fn build_pills(tr: Tr, i: &HpInput) -> Vec<Pill> {
    let mut out = Vec::new();
    if let Some(hp) = i.hp {
        let armor = i.armor.unwrap_or(0);
        let mut tip = vec![(tr.get("overlay.hudHp"), hp.to_string())];
        let text = if let Some(max_hp) = i.max_hp.filter(|n| *n > 0) {
            tip.push((tr.get("overlay.hudMaxHp"), max_hp.to_string()));
            format!("{hp}/{max_hp}")
        } else {
            hp.to_string()
        };
        if armor > 0 {
            tip.push((tr.get("overlay.hudArmor"), armor.to_string()));
        }
        out.push(Pill {
            cls: "hp",
            icon: "i-heart-f",
            text,
            armor: (armor > 0).then(|| format!("+{armor}")),
            low: hp < HP_LOW_THRESHOLD,
            tip,
        });
    }
    if let Some(atk) = i.atk.filter(|a| *a > 0) {
        out.push(Pill {
            cls: "atk",
            icon: "i-sword",
            text: atk.to_string(),
            tip: vec![(tr.get("overlay.heroAtk"), atk.to_string())],
            ..Pill::default()
        });
    }
    // 合计照旧「+N」，翻倍时旁边加「×倍数」（翻倍乘的是整个法术伤害，不能合成一个数）
    let spell = [
        i.spell_power.filter(|s| *s > 0).map(|sp| format!("+{sp}")),
        i.spell_power_double
            .filter(|d| *d > 1)
            .map(|d| format!("×{d}")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    if !spell.is_empty() {
        let text = spell.join(" ");
        out.push(Pill {
            cls: "spell",
            icon: "i-spell",
            tip: vec![(tr.get("overlay.spellPower"), text.clone())],
            text,
            ..Pill::default()
        });
    }
    if let Some(text) = mana_line(i.mana, i.mana_max) {
        out.push(Pill {
            cls: "mana",
            icon: "i-mana",
            tip: vec![(tr.get("overlay.hudMana"), text.clone())],
            text,
            ..Pill::default()
        });
    }
    let counted = [
        (i.deck_count, "deck", "i-deck", "overlay.deckCount"),
        (i.hand_size, "hand", "i-hand", "overlay.handCount"),
        (i.secret_count, "secret", "i-secret", "overlay.secrets"),
    ];
    for (n, cls, icon, key) in counted {
        if let Some(n) = n {
            let label = tr.get(key);
            out.push(Pill {
                cls,
                icon,
                text: format!("{label} {n}"),
                tip: vec![(label, n.to_string())],
                ..Pill::default()
            });
        }
    }
    if let Some(labels) = i.keywords.as_deref().filter(|v| !v.is_empty()) {
        let labels = tr.keyword_labels(labels);
        let text = crate::ui_text::compact_labels(&labels, 2, " · ");
        out.push(Pill {
            cls: "keywords",
            icon: "i-shield",
            text,
            tip: vec![(tr.get("overlay.keywords"), labels.join(" · "))],
            ..Pill::default()
        });
    }
    out
}

/// 胶囊宿主属性：data-sig 签名、data-tip-kv 与降级 title 合并全部胶囊说明。
#[derive(Clone, Debug, PartialEq, Eq, Default)]
struct HostAttrs {
    sig: Option<String>,
    kv: Option<String>,
    title: Option<String>,
}

/// 局外摘掉三项属性；局内签名以 | 连接 cls:text[armor][!]，没有胶囊时为空串。
fn host_attrs(pills: Option<&[Pill]>) -> HostAttrs {
    let Some(pills) = pills else {
        return HostAttrs::default();
    };
    let sig = pills
        .iter()
        .map(|p| {
            format!(
                "{}:{}{}{}",
                p.cls,
                p.text,
                p.armor.as_deref().unwrap_or(""),
                if p.low { "!" } else { "" }
            )
        })
        .collect::<Vec<_>>()
        .join("|");
    let all: Vec<(String, String)> = pills.iter().flat_map(|p| p.tip.iter().cloned()).collect();
    let (kv, title) = match tip_kv_attrs(&all) {
        Some((kv, title)) => (Some(kv), Some(title)),
        None => (None, None),
    };
    HostAttrs {
        sig: Some(sig),
        kv,
        title,
    }
}

use super::super::dom::{dom_svg_use, sync_attr};

#[inline(never)]
fn sync_host_pills(host: &web_sys::Element, pills: Option<&[Pill]>) {
    let a = host_attrs(pills);
    sync_attr(host, "data-sig", a.sig.as_deref());
    sync_attr(host, "data-tip-kv", a.kv.as_deref());
    crate::tip::set_native_title(host, a.title.as_deref());
    let Some(doc) = crate::bridge::document() else {
        return;
    };
    let list = pills.unwrap_or_default();
    let children = host.children();
    while children.length() > list.len() as u32 {
        if let Some(last) = host.last_element_child() {
            last.remove();
        } else {
            break;
        }
    }
    while children.length() < list.len() as u32 {
        let Ok(span) = doc.create_element("span") else {
            break;
        };
        if let Some(svg) = dom_svg_use(&doc, "ic", "") {
            let _ = span.append_child(&svg);
        }
        if let Ok(txt) = doc.create_element("span") {
            txt.set_class_name("pill-txt");
            let _ = span.append_child(&txt);
        }
        if host.append_child(&span).is_err() {
            break;
        }
    }
    let children = host.children();
    for (idx, p) in list.iter().enumerate() {
        let Some(el) = children.item(idx as u32) else {
            continue;
        };
        let cls = format!("hud-pill {}", p.cls);
        if el.class_name() != cls {
            el.set_class_name(&cls);
        }
        let (kv, title) = match tip_kv_attrs(&p.tip) {
            Some((kv, title)) => (Some(kv), Some(title)),
            None => (None, None),
        };
        sync_attr(&el, "data-tip-kv", kv.as_deref());
        crate::tip::set_native_title(&el, title.as_deref());
        sync_attr(&el, "data-hp-low", p.low.then_some("1"));
        if let Some(use_el) = el.query_selector("svg > use").ok().flatten() {
            let href = format!("#{}", p.icon);
            sync_attr(&use_el, "href", Some(&href));
        }
        if let Some(txt) = el.query_selector(".pill-txt").ok().flatten() {
            if txt.text_content().as_deref() != Some(p.text.as_str()) {
                txt.set_text_content(Some(&p.text));
            }
        }
        let cur_armor = el.query_selector(".armor").ok().flatten();
        match (p.armor.as_deref(), cur_armor) {
            (Some(arm), Some(node)) => {
                if node.text_content().as_deref() != Some(arm) {
                    node.set_text_content(Some(arm));
                }
            }
            (Some(arm), None) => {
                if let Ok(node) = doc.create_element("span") {
                    node.set_class_name("armor");
                    node.set_text_content(Some(arm));
                    let bad = el.query_selector(".shape.bad").ok().flatten();
                    let _ = el.insert_before(&node, bad.as_deref());
                }
            }
            (None, Some(node)) => node.remove(),
            (None, None) => {}
        }
        let cur_bad = el.query_selector(".shape.bad").ok().flatten();
        match (p.low, cur_bad) {
            (true, None) => {
                if let Ok(node) = doc.create_element("span") {
                    node.set_class_name("shape bad");
                    let _ = node.set_attribute("aria-hidden", "true");
                    let _ = el.append_child(&node);
                }
            }
            (false, Some(node)) => node.remove(),
            _ => {}
        }
    }
}

/// 英雄胶囊组的**内容**（逐枚 `.hud-pill`）：放进面板包画的宿主 `<span class="hud-pills panel-hp" id="deck-hp|opp-hp">`
/// 里（deck/header.rs / opp/header.rs）。宿主 data-sig / data-tip-kv / title 由本组件按 id
/// 原地同步；胶囊按值比较，只更新变化的内容；数量变化时排一次所在面板的正文 zoom 适配。
#[component]
pub(crate) fn HeroHpPills(side: Side) -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let host_key = host_id(side);
    let panel = side.refit();
    crate::state::fx(move |prev: Option<(Option<Vec<Pill>>, bool)>| {
        ctx.frame.lang.track();
        let input: Option<HpInput> = ctx
            .frame
            .game
            .with(|g| {
                g.as_ref().filter(|g| g.in_game).map(|g| match side {
                    Side::Mine => HpInput {
                        hp: g.my_hero_hp,
                        keywords: g.my_hero_keywords.clone(),
                        max_hp: g.my_hero_max_hp,
                        armor: g.my_hero_armor,
                        atk: g.my_hero_atk,
                        spell_power: g.my_spell_power,
                        spell_power_double: g.my_spell_power_double,
                        mana: g.my_mana,
                        mana_max: g.my_mana_max,
                        ..HpInput::default()
                    },
                    Side::Opp => HpInput {
                        hp: g.opp_hero_hp,
                        keywords: g.opp_hero_keywords.clone(),
                        max_hp: g.opp_hero_max_hp,
                        armor: g.opp_hero_armor,
                        atk: g.opp_hero_atk,
                        spell_power: g.opp_spell_power,
                        spell_power_double: g.opp_spell_power_double,
                        mana: g.opp_mana,
                        mana_max: g.opp_mana_max,
                        ..HpInput::default()
                    },
                })
            })
            .map(|mut inp| {
                if inp.mana_max.is_none() {
                    inp.mana_max = ctx.frame.counters.with(|c| {
                        c.as_ref().map(|c| match side {
                            Side::Mine => c.my_max_resources,
                            Side::Opp => c.opp_max_resources,
                        })
                    });
                }
                if side == Side::Opp {
                    let (hand, deck) = ctx
                        .frame
                        .opp
                        .with(|o| o.as_ref().map(|o| (o.hand_size, o.deck_count)))
                        .unzip();
                    inp.hand_size = hand;
                    inp.deck_count = deck;
                    inp.secret_count = ctx.frame.secrets.with(|s| s.as_ref().map(|s| s.count));
                }
                inp
            });
        // 先经 `build_pills(tr, ..)` 生成最新胶囊并持续订阅 `tr`，确保 i18n 字典晚到时不会命中文案早退
        let pills = input.as_ref().map(|i| build_pills(tr, i));
        let host = crate::bridge::document().and_then(|d| d.get_element_by_id(host_key));
        let attached = host.is_some();
        if let Some((prev_pills, prev_att)) = &prev {
            if prev_att == &attached && prev_pills == &pills {
                return (pills, attached);
            }
        }
        let len = pills.as_ref().map_or(0, Vec::len);
        let prev_len = prev.as_ref().map(|(p, _)| p.as_ref().map_or(0, Vec::len));
        if let Some(ref el) = host {
            sync_host_pills(el, pills.as_deref());
        } else if pills.is_some() {
            let pills_deferred = pills.clone();
            crate::overlay::layout::on_frame(move || {
                if let Some(el) =
                    crate::bridge::document().and_then(|d| d.get_element_by_id(host_key))
                {
                    sync_host_pills(&el, pills_deferred.as_deref());
                }
            });
        }
        if prev_len != Some(len) {
            for p in panel {
                request_refit(*p);
            }
        }
        (pills, attached)
    });
}

/// 胶囊组宿主的 id（面板头行里那枚 `.hud-pills.panel-hp`）。
const fn host_id(side: Side) -> &'static str {
    match side {
        Side::Mine => "deck-hp",
        Side::Opp => "opp-hp",
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_util::zh;
    use super::*;

    #[test]
    fn mana_line_matches_ts_mana_crystal_line() {
        assert_eq!(mana_line(None, None), None);
        assert_eq!(mana_line(None, Some(0)), None);
        assert_eq!(mana_line(None, Some(5)), Some("5".to_owned()));
        assert_eq!(mana_line(Some(3), None), Some("3".to_owned()));
        assert_eq!(mana_line(Some(3), Some(-1)), Some("3".to_owned()));
        assert_eq!(mana_line(Some(2), Some(7)), Some("2/7".to_owned()));
    }

    #[test]
    fn pills_order_low_hp_armor_and_opp_counts() {
        let tr = zh();
        let mine = HpInput {
            hp: Some(14),
            armor: Some(3),
            atk: Some(0),
            spell_power: Some(1),
            mana: Some(2),
            mana_max: Some(7),
            ..HpInput::default()
        };
        let p = build_pills(tr, &mine);
        let classes: Vec<&str> = p.iter().map(|p| p.cls).collect();
        assert_eq!(classes, ["hp", "spell", "mana"], "攻 0 不出");
        assert!(p[0].low, "生命 < 15 转低血");
        assert_eq!(p[0].armor.as_deref(), Some("+3"));
        assert_eq!(
            p[0].tip,
            vec![
                (tr.get("overlay.hudHp"), "14".to_owned()),
                (tr.get("overlay.hudArmor"), "3".to_owned()),
            ]
        );
        assert_eq!(p[1].text, "+1");
        assert_eq!(p[2].text, "2/7");

        let opp = HpInput {
            hp: Some(30),
            armor: Some(0),
            deck_count: Some(20),
            hand_size: Some(4),
            secret_count: Some(1),
            ..HpInput::default()
        };
        let p = build_pills(tr, &opp);
        let classes: Vec<&str> = p.iter().map(|p| p.cls).collect();
        assert_eq!(
            classes,
            ["hp", "deck", "hand", "secret"],
            "牌库排在手牌前面"
        );
        assert!(!p[0].low);
        assert_eq!(p[0].armor, None, "护甲 0 不写");
        assert_eq!(p[1].text, format!("{} 20", tr.get("overlay.deckCount")));
        // 没有权威奥秘数据（SecretVM 缺省）时不出奥秘胶囊
        let none = HpInput {
            secret_count: None,
            ..opp
        };
        assert!(build_pills(tr, &none).iter().all(|p| p.cls != "secret"));
        let marked = HpInput {
            keywords: Some(vec![
                hm_contract::types::UiText::key("marker.DIVINE_SHIELD"),
                hm_contract::types::UiText::key("marker.ELUSIVE"),
                hm_contract::types::UiText::key("overlay.boardFrozen"),
            ]),
            ..none
        };
        let pills = build_pills(tr, &marked);
        let keywords = pills.last().unwrap();
        assert_eq!(keywords.cls, "keywords");
        assert_eq!(keywords.icon, "i-shield", "i-sparkle 在图例里是「生成」");
        assert!(keywords.text.ends_with("+1"));
        assert!(keywords.tip[0].1.contains(&tr.get("overlay.boardFrozen")));
    }

    /// 法伤胶囊：合计「+N」，翻倍时旁边加「×倍数」；只有倍数时只写倍数；倍数 ≤ 1 当没有。
    #[test]
    fn spell_pill_shows_total_and_multiplier_side_by_side() {
        let tr = zh();
        let spell = |sp: Option<i64>, double: Option<i64>| {
            let input = HpInput {
                spell_power: sp,
                spell_power_double: double,
                ..HpInput::default()
            };
            build_pills(tr, &input)
                .into_iter()
                .find(|p| p.cls == "spell")
                .map(|p| p.text)
        };
        assert_eq!(spell(Some(1), Some(2)).as_deref(), Some("+1 ×2"));
        assert_eq!(spell(None, Some(4)).as_deref(), Some("×4"));
        assert_eq!(spell(Some(2), None).as_deref(), Some("+2"));
        assert_eq!(spell(Some(2), Some(1)).as_deref(), Some("+2"));
        assert_eq!(spell(None, None), None);
    }

    #[test]
    fn host_attrs_sig_and_merged_tip() {
        let tr = zh();
        assert_eq!(host_attrs(None), HostAttrs::default(), "局外三项都摘");
        let no_pills: &[Pill] = &[];
        let empty = host_attrs(Some(no_pills));
        assert_eq!(empty.sig.as_deref(), Some(""), "局内没有胶囊：签名是空串");
        assert_eq!(empty.kv, None);
        let p = build_pills(
            tr,
            &HpInput {
                hp: Some(10),
                armor: Some(2),
                mana: Some(1),
                mana_max: Some(1),
                ..HpInput::default()
            },
        );
        let a = host_attrs(Some(&p));
        assert_eq!(a.sig.as_deref(), Some("hp:10+2!|mana:1/1"));
        let hp = tr.get("overlay.hudHp");
        let armor = tr.get("overlay.hudArmor");
        let mana = tr.get("overlay.hudMana");
        assert_eq!(
            a.title.as_deref(),
            Some(format!("{hp} 10\n{armor} 2\n{mana} 1/1").as_str())
        );
        assert!(a.kv.as_deref().is_some_and(|kv| kv.starts_with("[[")));
    }

    #[test]
    fn life_pill_shows_actual_maximum_and_keeps_armor_separate() {
        let tr = zh();
        let i = HpInput {
            hp: Some(25),
            max_hp: Some(32),
            armor: Some(5),
            ..HpInput::default()
        };
        let p = build_pills(tr, &i);
        assert_eq!(p[0].text, "25/32");
        assert_eq!(p[0].armor.as_deref(), Some("+5"));
        assert!(p[0]
            .tip
            .contains(&(tr.get("overlay.hudMaxHp"), "32".into())));
        for max_hp in [None, Some(0)] {
            let p = build_pills(
                tr,
                &HpInput {
                    max_hp,
                    ..i.clone()
                },
            );
            assert_eq!(p[0].text, "25", "未知上限不能硬写 30");
        }
        let p = build_pills(
            tr,
            &HpInput {
                hp: Some(0),
                max_hp: Some(33),
                ..i
            },
        );
        assert_eq!(p[0].text, "0/33");
        assert!(p[0].low);
    }
}
