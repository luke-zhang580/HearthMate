//! 卡组面板头部的 `.panel-title-row` 与 `.panel-sub-row` 两行。
//!
//! 标题 / 职业点 / 职业色带 / DK 符文 / 副标题胶囊只在面板跟帧时更新（[`super::follow`]）；胶囊放不下时按保留优先级
//! 从低到高摘掉（「赛制与先后手 > 战绩 > 职业」），量宽与删减在 [`super::super::sub_chips`]。

use hm_contract::deck_panel::DeckVsClassVM;
use hm_contract::types::{CoinPlay, DeckRunes};
use leptos::prelude::*;

use crate::state::AnyMemo as Memo;

use super::super::ctx::{use_overlay, PanelName};
use super::super::hud::{HeroHpPills, Side};
use super::super::sub_chips::{SubChip, SubChipRow};
use super::super::tools::PanelTools;
use super::{follow, DeckEnv};
use crate::components::card_row::non_empty;
use crate::i18n::Tr;
use crate::overlay::frame::{OvlDeck as DeckVM, OvlGame as GameVM};
use crate::pages::{display_deck_name, t_or};

/// 头部的一次渲染结果（标题行 + 符文；chip 另有 Memo，变了要重新量宽）。
#[derive(Clone, Debug, PartialEq, Default)]
pub(super) struct HeaderModel {
    /// `#deck-title`
    pub title: String,
    /// 面板根与职业点的 `data-klass`；没有职业时写空串。
    pub klass: String,
    /// 职业点的 `data-tip` + `title`（无职业时摘掉）
    pub klass_tip: Option<String>,
    /// `#deck-runes`：整组悬停说明 + 逐系色块（非 DK 卡组缺省，节点留空折叠）
    pub runes: Option<RunesModel>,
}

/// DK 符文（宿主 `DeckVM.runes` 只在某一系 > 0 时给，「有即画」）。
#[derive(Clone, Debug, PartialEq, Default)]
pub(super) struct RunesModel {
    pub tip: String,
    /// `(类名, 数量)`：`rune-chip rune-blood` / `rune-frost` / `rune-unholy`，只列数量 > 0 的
    pub chips: Vec<(&'static str, String)>,
}

/// 数字文本统一经 [`crate::pages::js_num`]：小整数走整数格式，非整数与超大数在 WASM 上使用 JavaScript Number 文本。
/// 原生测试使用对应实现；这里不另设浮点格式。
fn js_number(n: f64) -> String {
    crate::pages::js_num(n)
}

/// 头部两行的渲染模型，包括职业、标题、副标题胶囊与符文。
fn header_model(tr: Tr, deck: Option<&DeckVM>, game: Option<&GameVM>) -> HeaderModel {
    let my_class = game.and_then(|g| non_empty(g.my_class.as_deref()));
    let title = display_deck_name(
        tr,
        deck.map_or("", |d| d.name.as_str()),
        game.and_then(|g| g.game_type.as_deref()),
        game.is_some_and(|g| g.is_arena == Some(true)),
    );
    HeaderModel {
        title,
        klass: game.and_then(|g| g.my_class.clone()).unwrap_or_default(),
        klass_tip: my_class.map(|c| tr.enum_or_empty("class", Some(c))),
        runes: deck
            .and_then(|d| d.runes.as_ref())
            .and_then(|r| runes_model(tr, r)),
    }
}

/// 符文分成血、霜、邪三系色块，各带数量；只保留数量大于 0 的项。
fn runes_model(tr: Tr, runes: &DeckRunes) -> Option<RunesModel> {
    let items = [
        ("rune-blood", runes.blood),
        ("rune-frost", runes.frost),
        ("rune-unholy", runes.unholy),
    ];
    let chips: Vec<(&'static str, String)> = items
        .into_iter()
        .filter(|(_, n)| *n > 0)
        .map(|(cls, n)| (cls, n.to_string()))
        .collect();
    (!chips.is_empty()).then(|| RunesModel {
        tip: t_or(tr, "deck.runes", "Runes".to_owned()),
        chips,
    })
}

/// 副标题依次显示职业、赛制与先后手、对阵当前对手职业胜率、本机总战绩。
fn sub_chips(
    tr: Tr,
    deck: Option<&DeckVM>,
    game: Option<&GameVM>,
    vs_class: Option<&DeckVsClassVM>,
) -> Vec<SubChip> {
    let chip = |prio: i64, text: String| SubChip {
        class: "sub-chip",
        prio,
        text,
        icon: None,
        tip: None,
    };
    let mut chips = Vec::with_capacity(4);
    if let Some(c) = game.and_then(|g| non_empty(g.my_class.as_deref())) {
        let label = tr.enum_or_empty("class", Some(c));
        if !deck.is_some_and(|d| !label.is_empty() && d.name.contains(&label)) {
            chips.push(chip(1, label));
        }
    }
    let format = game.and_then(|g| non_empty(g.format_type.as_deref()));
    let order = match game.and_then(|g| g.coin_play) {
        Some(CoinPlay::Play) => Some(tr.get("overlay.goesFirst")),
        Some(CoinPlay::Coin) => Some(tr.get("overlay.goesSecond")),
        None => None,
    };
    match (format.map(|f| tr.enum_or_empty("ft", Some(f))), order) {
        (Some(format), Some(order)) => chips.push(chip(4, format!("{format} · {order}"))),
        (Some(label), None) | (None, Some(label)) => chips.push(chip(4, label)),
        (None, None) => {}
    }
    if let Some(vs) = vs_class.filter(|v| v.w + v.l > 0) {
        let klass = tr.enum_or_empty("class", non_empty(Some(vs.opp_class.as_str())));
        let (w, l, rate) = (vs.w.to_string(), vs.l.to_string(), js_number(vs.rate));
        let text = tr.fmt(
            "overlay.vsClassRecord",
            &[
                ("klass", klass.as_str()),
                ("rate", rate.as_str()),
                ("w", w.as_str()),
                ("l", l.as_str()),
            ],
        );
        if !text.is_empty() {
            chips.push(SubChip {
                class: if vs.rate >= 50.0 {
                    "sub-chip wr-good"
                } else {
                    "sub-chip wr-bad"
                },
                prio: 5,
                text,
                icon: None,
                tip: None,
            });
        }
    }
    if let Some(r) = deck.and_then(|d| d.record.as_ref()) {
        let (w, l, rate) = (r.w.to_string(), r.l.to_string(), js_number(r.rate));
        let text = tr.fmt(
            "decklib.record",
            &[
                ("w", w.as_str()),
                ("l", l.as_str()),
                ("rate", rate.as_str()),
            ],
        );
        chips.push(chip(3, text));
    }
    chips.retain(|c| !c.text.is_empty());
    chips
}

/// 头部 Memo 随启用的面板更新；从未跟帧时为 None，节点保持空内容且不写 data-klass。
pub(super) fn header_memo(env: DeckEnv) -> Memo<Option<HeaderModel>> {
    let DeckEnv { ctx, live, .. } = env;
    let tr = ctx.tr;
    follow(live, move || {
        ctx.frame.deck.with(|d| {
            ctx.frame
                .game
                .with(|g| Some(header_model(tr, d.as_ref(), g.as_ref())))
        })
    })
}

/// `.panel-title-row`：职业点、标题、锁 / 解锁角标（行为由 `tools` 的全局点击委托接）、我方血量胶囊。
#[component]
pub(super) fn DeckTitleRow(header: Memo<Option<HeaderModel>>) -> impl IntoView {
    let tr = use_overlay().tr;
    let klass = move || header.with(|h| h.as_ref().map(|h| h.klass.clone()));
    let klass_tip = move || header.with(|h| h.as_ref().and_then(|h| h.klass_tip.clone()));
    let title = move || header.with(|h| h.as_ref().map(|h| h.title.clone()).unwrap_or_default());
    view! {
        <div class="panel-title-row">
            <span
                class="klass-dot"
                aria-hidden="true"
                data-klass=klass
                data-tip=klass_tip
                title=klass_tip
            ></span>
            <span class="panel-title" id="deck-title">{title}</span>
            {super::super::ctx::lock_badges(tr)}
            <span class="hud-pills panel-hp" id="deck-hp">
                <HeroHpPills side=Side::Mine/>
            </span>
            <super::super::ctx::PanelMinBtn panel=PanelName::Deck/>
        </div>
    }
}

/// `.panel-sub-row`：DK 符文、副标题胶囊（溢出删减）、工具条（末尾）。
#[component]
pub(super) fn DeckSubRow(env: DeckEnv, header: Memo<Option<HeaderModel>>) -> impl IntoView {
    let DeckEnv { ctx, live, .. } = env;
    let tr = ctx.tr;
    let chips = follow(live, move || {
        ctx.frame.deck.with(|d| {
            ctx.frame.game.with(|g| {
                ctx.frame.deck_panel.with(|p| {
                    sub_chips(
                        tr,
                        d.as_ref(),
                        g.as_ref(),
                        p.as_ref().and_then(|p| p.vs_class.as_ref()),
                    )
                })
            })
        })
    });
    let runes_tip = move || {
        header.with(|h| {
            h.as_ref()
                .and_then(|h| h.runes.as_ref().map(|r| r.tip.clone()))
        })
    };
    let runes = move || {
        header.with(|h| {
            h.as_ref()
                .and_then(|h| h.runes.as_ref())
                .map(|r| r.chips.clone())
                .unwrap_or_default()
                .into_iter()
                .map(|(cls, n)| {
                    view! { <span class=format!("rune-chip {cls}")>{n}</span> }.into_any()
                })
                .collect_view()
        })
    };
    view! {
        <div class="panel-sub-row">
            <span class="deck-runes" id="deck-runes" data-tip=runes_tip title=runes_tip>{runes}</span>
            <SubChipRow id="deck-sub" panel=PanelName::Deck chips=chips live=live />
            <PanelTools panel=PanelName::Deck/>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use hm_contract::match_views::WrTone;
    use hm_contract::types::DeckRecord;

    use super::*;
    use crate::test_support::tr_with;

    /// 副标题胶囊：职业和格式使用枚举翻译，战绩使用 `decklib.record`，区分先后手，空文案不出。
    #[test]
    fn sub_chips_follow_v2_order_and_keep_retention_priorities() {
        let tr = tr_with(&[
            ("class.MAGE", "法师"),
            ("ft.FT_STANDARD", "标准"),
            ("decklib.record", "{w}-{l}（{rate}%）"),
            ("overlay.goesFirst", "先手"),
            ("overlay.goesSecond", "后手"),
        ]);
        let game = GameVM {
            my_class: Some("MAGE".to_owned()),
            format_type: Some("FT_STANDARD".to_owned()),
            coin_play: Some(CoinPlay::Coin),
            ..GameVM::default()
        };
        let deck = DeckVM {
            record: Some(DeckRecord {
                w: 5,
                l: 3,
                rate: 63.0,
                rate_tone: WrTone::High,
            }),
            ..DeckVM::default()
        };
        let chips = sub_chips(tr, Some(&deck), Some(&game), None);
        let got: Vec<(&str, i64)> = chips.iter().map(|c| (c.text.as_str(), c.prio)).collect();
        assert_eq!(got, [("法师", 1), ("标准 · 后手", 4), ("5-3（63%）", 3)]);
        // 缺译回原文（tEnumOr），没有对局信息时一枚都不出
        let raw = sub_chips(
            tr,
            None,
            Some(&GameVM {
                my_class: Some("DRUID".to_owned()),
                coin_play: Some(CoinPlay::Play),
                ..GameVM::default()
            }),
            None,
        );
        assert_eq!(raw[0].text, "DRUID");
        assert_eq!(raw[1].text, "先手");
        assert!(sub_chips(tr, None, None, None).is_empty());

        let tr_vs = tr_with(&[
            ("class.WARRIOR", "战士"),
            ("overlay.vsClassRecord", "对阵{klass} {rate}% ({w}-{l})"),
        ]);
        let vs_good = DeckVsClassVM {
            opp_class: "WARRIOR".to_owned(),
            w: 4,
            l: 2,
            rate: 67.0,
        };
        let vs_chips = sub_chips(tr_vs, None, None, Some(&vs_good));
        assert_eq!(vs_chips.len(), 1);
        assert_eq!(vs_chips[0].text, "对阵战士 67% (4-2)");
        assert_eq!(vs_chips[0].class, "sub-chip wr-good");
        assert_eq!(vs_chips[0].prio, 5);
    }

    #[test]
    fn header_title_class_and_runes() {
        let tr = crate::test_support::tr_locale("zh-CN");
        let game = GameVM {
            my_class: Some("DEATHKNIGHT".to_owned()),
            game_type: Some("GT_ARENA".to_owned()),
            is_arena: Some(true),
            ..GameVM::default()
        };
        let deck = DeckVM {
            name: "  ".to_owned(),
            runes: Some(DeckRunes {
                blood: 2,
                frost: 0,
                unholy: 1,
            }),
            ..DeckVM::default()
        };
        let h = header_model(tr, Some(&deck), Some(&game));
        assert_eq!(h.title, "竞技场", "竞技场局无名：用模式名");
        assert_eq!(h.klass, "DEATHKNIGHT");
        assert_eq!(h.klass_tip.as_deref(), Some("死亡骑士"));
        let runes = h.runes.expect("DK 卡组有符文");
        assert_eq!(runes.tip, "符文");
        assert_eq!(
            runes.chips,
            vec![
                ("rune-blood", "2".to_owned()),
                ("rune-unholy", "1".to_owned())
            ]
        );
        // 无对局、无卡组：「我的卡组」，职业点 data-klass 写空串、不挂 tip
        let empty = header_model(tr, None, None);
        assert_eq!(empty.title, "我的卡组");
        assert_eq!(empty.klass, "");
        assert_eq!(empty.klass_tip, None);
        assert_eq!(empty.runes, None);
        // 有名字：原样（去首尾空白）
        let named = DeckVM {
            name: " 冰法 ".to_owned(),
            ..DeckVM::default()
        };
        assert_eq!(header_model(tr, Some(&named), None).title, "冰法");
        // tOr：字典缺 deck.runes 时写英文回退
        let bare = tr_with(&[]);
        assert_eq!(
            runes_model(
                bare,
                &DeckRunes {
                    blood: 1,
                    frost: 0,
                    unholy: 0
                }
            )
            .map(|r| r.tip),
            Some("Runes".to_owned())
        );
    }

    #[test]
    fn js_number_integers_match_string_of_number() {
        assert_eq!(js_number(63.0), "63");
        assert_eq!(js_number(0.0), "0");
        assert_eq!(js_number(-0.0), "0");
        assert_eq!(js_number(100.0), "100");
    }
}
