//! 对手面板的四段列表：牌库已知（TS `deckKnown.ts` 的 `buildDeckKnownSection`，对手侧）、传说组提示
//! （`buildArenaPackageSection`）、已使用（`opp.played`）、衍生 / 召唤（`opp.summoned`）。
//!
//! 已知牌的来源 / 位置文案是宿主给的（`DeckKnownCardVM.sourceText` / `.positionText`），对手侧右端「位置可知时写位置、
//! 否则写来源」。传说组只在竞技场局由宿主给（`OppVM.arenaPackageHints`）。

use hm_contract::types::{
    ArenaPackageHintVM, CardLiteVM, DeckKnownCardVM, OppCardVM, OppSummonedVM,
};
use leptos::prelude::*;

use super::super::ctx::use_overlay;
use super::{
    card_id_opt, cost_i32, keyed_rows, order, overlay_card_row, possible_attrs, premium_u8,
    row_keys, row_style, times, ui, RowExtra, RowKey,
};
use crate::components::card_row::{CardRowData, RowMark};
use crate::i18n::Tr;
use crate::pages::tip_kv_attrs;

/* ───────────────────────── 牌库已知 ───────────────────────── */

/// 对手牌库里身份已知的牌（揭示 / 斗蛐蛐 / 复制 / 我方洗入 / 挖掘）：是事实不是推测，两档都出；空表整段不出。
/// 刻意不可折叠（TS `deckKnown.ts`：通常一到三行，且是本局确定性最高的信息）。
#[component]
pub(super) fn KnownSection() -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let keys = Memo::new(move |_| {
        ctx.frame.opp.with(|o| {
            let known = o.as_ref().map_or(&[][..], |o| o.deck_known.as_slice());
            row_keys(known.iter().map(|c| c.card_id.as_str()))
        })
    });
    let len = Memo::new(move |_| keys.with(Vec::len));
    let has = Memo::new(move |_| len.get() > 0);
    let count = move || times(i64::try_from(len.get()).unwrap_or(i64::MAX));
    let pick = move |i: usize| {
        ctx.frame
            .opp
            .with(|o| o.as_ref()?.deck_known.get(i).cloned())
    };
    move || {
        has.get().then(|| {
            view! {
                <div class="sep deck-known-head" data-deck-known="opp" style:order={order::DECK_KNOWN}>
                    <span class="sep-label">{tr.t("overlay.oppDeckKnown")}</span>
                    <span class="sep-count">{count}</span>
                </div>
                {keyed_rows(tr, keys, pick, known_row_view)}
            }
        })
    }
}

/// 已知牌一行：右端位置优先（那是这一行最硬的信息），没有位置才写来源；键值提示来源必给、位置可知时补一行。
pub(super) fn known_row(tr: Tr, c: &DeckKnownCardVM) -> CardRowData {
    let source = c
        .source_text
        .as_ref()
        .map(|t| ui(tr, t))
        .unwrap_or_default();
    let position = c.position_text.as_ref().map(|t| ui(tr, t));
    let mut tip_kv = vec![(tr.get("overlay.deckKnownSource"), source.clone())];
    if let Some(p) = &position {
        tip_kv.push((tr.get("overlay.deckKnownPosition"), p.clone()));
    }
    CardRowData {
        cost: cost_i32(c.cost),
        name: c.name.clone(),
        right: position.unwrap_or(source),
        card_id: card_id_opt(&c.card_id),
        tip_kv,
        ..CardRowData::default()
    }
}

fn known_row_view(tr: Tr, c: &DeckKnownCardVM) -> impl IntoView {
    let extra = RowExtra {
        flag: ("data-deck-known", Some("opp")),
        order: order::DECK_KNOWN,
        ..RowExtra::default()
    };
    overlay_card_row(known_row(tr, c), row_style(""), extra)
}

/* ───────────────────────── 传说组提示 ───────────────────────── */

/// 传说组提示（WP-4D）：对手打出了本机「传说 → 组卡」表里某组的牌时列出同组还没见到的牌；与牌库推测同档、排在它之后。
/// 段很少出现、行数很少：整段按值重建（tachys 原位比对，没变的节点不写）。
#[component]
pub(super) fn PackageSection() -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let hints = Memo::new(move |_| {
        ctx.frame.opp.with(|o| {
            o.as_ref()
                .and_then(|o| o.arena_package_hints.clone())
                .unwrap_or_default()
        })
    });
    move || {
        let list = hints.get();
        (!list.is_empty()).then(|| {
            let title = tr.get("overlay.arenaPackageTitle");
            let (kv, kv_title) = package_tip(tr).unzip();
            let blocks = list
                .iter()
                .map(|h| package_block(tr, h).into_any())
                .collect_view();
            view! {
                <div class="sep" data-tip-kv=kv title=kv_title style:order={order::GUESS}>
                    <span class="sep-label">{title}</span>
                </div>
                {blocks}
            }
        })
    }
}

/// 传说组分节与各行共用的键值提示（标题 + 「按本机选秀记录推测」）。
fn package_tip(tr: Tr) -> Option<(String, String)> {
    tip_kv_attrs(&[(
        tr.get("overlay.arenaPackageTitle"),
        tr.get("overlay.arenaPackageTip"),
    )])
}

/// 触发提示的那张牌的名字：对手打出的第一张同组牌 → 组面卡名 → 组面卡 id（TS `played[0]?.name || face.name || face.cardId`）。
pub(super) fn package_trigger(h: &ArenaPackageHintVM) -> &str {
    h.played
        .first()
        .map(|c| c.name.as_str())
        .filter(|n| !n.is_empty())
        .or_else(|| Some(h.face.name.as_str()).filter(|n| !n.is_empty()))
        .unwrap_or(h.face.card_id.as_str())
}

/// 同组还没见到的一张：右端只写「未见」（对手未必带齐整组，不说「在手 / 在牌库」）。
pub(super) fn package_row(tr: Tr, c: &CardLiteVM) -> CardRowData {
    CardRowData {
        cost: cost_i32(c.cost),
        name: if c.name.is_empty() {
            c.card_id.clone()
        } else {
            c.name.clone()
        },
        right: tr.get("overlay.arenaPackageRest"),
        card_id: card_id_opt(&c.card_id),
        rarity: c.rarity.clone(),
        tip_kv: vec![(
            tr.get("overlay.arenaPackageTitle"),
            tr.get("overlay.arenaPackageTip"),
        )],
        ..CardRowData::default()
    }
}

/// 一条提示：「对手打出了 X，同组可能还有：」+ 同组其余的牌。
fn package_block(tr: Tr, h: &ArenaPackageHintVM) -> impl IntoView {
    let note = tr.fmt(
        "overlay.arenaPackagePlayed",
        &[("name", package_trigger(h))],
    );
    let rows = h
        .rest
        .iter()
        .map(|c| {
            let extra = RowExtra {
                flag: ("data-opp-package", Some("1")),
                order: order::GUESS,
                ..RowExtra::default()
            };
            overlay_card_row(package_row(tr, c), row_style(""), extra).into_any()
        })
        .collect_view();
    view! {
        <div class="opp-package-note" style:order={order::GUESS}>
            {note}
        </div>
        {rows}
    }
}

/* ───────────────────────── 已使用 ───────────────────────── */

/// 已使用（A 级主列表，`.sep.primary`）：空表时一行占位「已使用的牌 —」。
#[component]
pub(super) fn PlayedSection() -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    // 行键 = cardId（宿主按费用 / 卡名排序，新打出的牌插在中间：只插那一行，其余行节点不动）
    let keys: Memo<Vec<RowKey>> = Memo::new(move |_| {
        ctx.frame.opp.with(|o| {
            let played = o.as_ref().map_or(&[][..], |o| o.played.as_slice());
            row_keys(played.iter().map(|c| c.card_id.as_str()))
        })
    });
    let has = Memo::new(move |_| keys.with(|k| !k.is_empty()));
    let pick = move |i: usize| ctx.frame.opp.with(|o| o.as_ref()?.played.get(i).cloned());
    let placeholder = move || format!("{} —", tr.get("overlay.played"));
    move || {
        if has.get() {
            view! {
                <div class="sep primary" style:order={order::PLAYED}>
                    {tr.t("overlay.played")}
                </div>
                {keyed_rows(tr, keys, pick, played_row_view)}
            }
            .into_any()
        } else {
            view! {
                <div class="placeholder" style:order={order::PLAYED}>
                    {placeholder}
                </div>
            }
            .into_any()
        }
    }
}

/// 已使用一行：`×n`（计数变了只改这一格）；带品质。
pub(super) fn played_row(c: &OppCardVM) -> CardRowData {
    CardRowData {
        cost: cost_i32(c.cost),
        name: c.name.clone(),
        right: times(c.count),
        card_id: card_id_opt(&c.card_id),
        premium: premium_u8(c.premium),
        ..CardRowData::default()
    }
}

fn played_row_view(_tr: Tr, c: &OppCardVM) -> impl IntoView {
    let extra = RowExtra {
        flag: ("data-opp-played", Some("1")),
        order: order::PLAYED,
        ..RowExtra::default()
    };
    overlay_card_row(played_row(c), row_style(""), extra)
}

/* ───────────────────────── 衍生 / 召唤 ───────────────────────── */

/// 衍生 / 召唤进场的牌（非从手牌打出：token、复活、从牌库拉出）；空表整段不出。
#[component]
pub(super) fn SummonedSection() -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let keys: Memo<Vec<RowKey>> = Memo::new(move |_| {
        ctx.frame.opp.with(|o| {
            let summoned = o.as_ref().map_or(&[][..], |o| o.summoned.as_slice());
            row_keys(summoned.iter().map(|c| c.card_id.as_str()))
        })
    });
    let has = Memo::new(move |_| keys.with(|k| !k.is_empty()));
    let pick = move |i: usize| ctx.frame.opp.with(|o| o.as_ref()?.summoned.get(i).cloned());
    move || {
        has.get().then(|| {
            view! {
                <div class="sep" style:order={order::SUMMONED}>
                    {tr.t("overlay.oppSummoned")}
                </div>
                {keyed_rows(tr, keys, pick, summoned_row_view)}
            }
        })
    }
}

/// 衍生行的渲染数据（`CardRow` 的数据 + 礼物类 + 行级单句提示）。
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct SummonedRow {
    pub data: CardRowData,
    /// 噩梦礼品：`.row.gift` + marks 槽礼物图标（不再靠边框区分）
    pub gift: bool,
    /// 行级提示：创建者 · 机制标记
    pub tip: Option<String>,
}

/// 衍生行：右端「礼品 机制… ×n」以空格分隔（连写会把「嘲讽亡语」糊成一个词）。
pub(super) fn summoned_row(tr: Tr, c: &OppSummonedVM) -> SummonedRow {
    let gift = c.gift == Some(true);
    let marks = tr.mechanic_labels(c.markers.as_deref().unwrap_or_default());
    // 紧凑行只摘要前两项；所有机制保留在提示里，不能在宿主截断。
    let summary = crate::ui_text::compact_labels(&marks, 2, " ");
    let marks = marks.join(" · ");
    let gift_text = if gift {
        tr.get("overlay.gift")
    } else {
        String::new()
    };
    let right = [gift_text, summary, times(c.count)]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let creator = c
        .creator_name
        .as_deref()
        .filter(|n| !n.is_empty())
        .map(|n| tr.fmt("overlay.createdBy", &[("name", n)]))
        .unwrap_or_default();
    let tip = [creator, marks]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let tip = (!tip.is_empty()).then_some(tip);
    SummonedRow {
        data: CardRowData {
            cost: cost_i32(c.cost),
            name: c.name.clone(),
            right,
            card_id: card_id_opt(&c.card_id),
            marks: if gift {
                vec![RowMark {
                    id: "i-gift".to_owned(),
                    quality: None,
                    label: None,
                }]
            } else {
                Vec::new()
            },
            // 行级单句提示的原生 `title` 半边（#30；`data-tip` 半边经 RowExtra 透传）
            tip: tip.clone(),
            ..CardRowData::default()
        },
        gift,
        tip,
    }
}

fn summoned_row_view(tr: Tr, c: &OppSummonedVM) -> impl IntoView {
    let SummonedRow { data, gift, tip } = summoned_row(tr, c);
    let style = row_style(if gift { "gift" } else { "" });
    let extra = RowExtra {
        order: order::SUMMONED,
        tip,
        possible: possible_attrs(c.possible_cards.as_ref()),
        ..RowExtra::default()
    };
    overlay_card_row(data, style, extra)
}

#[cfg(test)]
mod tests {
    use hm_contract::types::{
        DeckKnownSource, DeckPosition, DeckPositionNamed, TrackedMechanic, UiText,
    };

    use super::super::test_util::tr_with;
    use super::*;

    fn zh() -> Tr {
        tr_with(&[
            ("overlay.deckKnownSource", "来源"),
            ("overlay.deckKnownPosition", "位置"),
            ("overlay.deckKnown.dredge", "挖掘"),
            ("overlay.deckKnown.joust", "斗蛐蛐"),
            ("overlay.deckPosTop", "牌库顶"),
            ("overlay.deckPosNth", "第 {n} 张"),
            ("overlay.arenaPackageTitle", "传说组 · 本机学习"),
            ("overlay.arenaPackageTip", "按本机选秀记录推测"),
            ("overlay.arenaPackageRest", "未见"),
            ("overlay.gift", "礼品"),
            ("overlay.createdBy", "由 {name} 生成"),
            ("marker.TAUNT", "嘲讽"),
            ("marker.DEATHRATTLE", "亡语"),
        ])
    }

    fn known(id: &str, source: &str, position: Option<UiText>) -> DeckKnownCardVM {
        DeckKnownCardVM {
            card_id: id.to_owned(),
            name: format!("卡{id}"),
            cost: 2,
            source: DeckKnownSource::Dredge,
            position: position
                .as_ref()
                .map(|_| DeckPosition::Named(DeckPositionNamed::Top)),
            source_text: Some(UiText::key(source)),
            position_text: position,
            ..DeckKnownCardVM::default()
        }
    }

    /// overlayOppDom (1)：位置可知时右端写位置，否则写来源；键值提示来源必给、位置可知时补一行。
    #[test]
    fn known_rows_prefer_position() {
        let tr = zh();
        let top = known(
            "D1",
            "overlay.deckKnown.dredge",
            Some(UiText::key("overlay.deckPosTop")),
        );
        let row = known_row(tr, &top);
        assert_eq!(row.right, "牌库顶");
        assert_eq!(row.card_id.as_deref(), Some("D1"));
        assert_eq!(
            row.tip_kv,
            [
                ("来源".to_owned(), "挖掘".to_owned()),
                ("位置".to_owned(), "牌库顶".to_owned()),
            ]
        );
        let joust = known("D2", "overlay.deckKnown.joust", None);
        let row = known_row(tr, &joust);
        assert_eq!(row.right, "斗蛐蛐");
        assert_eq!(row.tip_kv, [("来源".to_owned(), "斗蛐蛐".to_owned())]);
        let nth = known(
            "D3",
            "overlay.deckKnown.dredge",
            Some(UiText::with_vars(
                "overlay.deckPosNth",
                [("n", UiText::raw("7"))],
            )),
        );
        assert_eq!(known_row(tr, &nth).right, "第 7 张");
    }

    fn lite(id: &str, name: &str) -> CardLiteVM {
        CardLiteVM {
            card_id: id.to_owned(),
            name: name.to_owned(),
            cost: 5,
            rarity: Some("LEGENDARY".to_owned()),
            ..CardLiteVM::default()
        }
    }

    /// 传说组：触发名按「打出的第一张 → 组面卡名 → 组面卡 id」回退；行右端「未见」、缺名时写 id、带键值提示。
    #[test]
    fn package_trigger_and_rows() {
        let tr = zh();
        let mut h = ArenaPackageHintVM {
            face: lite("FACE", "组面"),
            played: vec![lite("P1", "打出的")],
            rest: vec![lite("R1", ""), lite("R2", "其余")],
        };
        assert_eq!(package_trigger(&h), "打出的");
        h.played[0].name.clear();
        assert_eq!(package_trigger(&h), "组面");
        h.played.clear();
        h.face.name.clear();
        assert_eq!(package_trigger(&h), "FACE");
        let row = package_row(tr, &h.rest[0]);
        assert_eq!((row.name.as_str(), row.right.as_str()), ("R1", "未见"));
        assert_eq!(row.rarity.as_deref(), Some("LEGENDARY"));
        assert_eq!(
            row.tip_kv,
            [(
                "传说组 · 本机学习".to_owned(),
                "按本机选秀记录推测".to_owned()
            )]
        );
        assert_eq!(package_row(tr, &h.rest[1]).name, "其余");
    }

    /// overlayOppDom ⑦：已使用写 `×n`，带品质。
    #[test]
    fn played_row_counts_and_premium() {
        let row = played_row(&OppCardVM {
            card_id: "P".to_owned(),
            name: "奥术飞弹".to_owned(),
            cost: 1,
            count: 2,
            premium: Some(1),
        });
        assert_eq!(row.right, "×2");
        assert_eq!(row.premium, 1);
        assert_eq!(row.card_id.as_deref(), Some("P"));
    }

    /// overlayOppDom (4)：衍生行的机制标记以空格分隔、接在计数前；礼物加类与图标；提示是「创建者 · 标记」。
    #[test]
    fn summoned_rows() {
        let tr = zh();
        let plain = OppSummonedVM {
            card_id: "S1".to_owned(),
            name: "石化蜥蜴".to_owned(),
            cost: 2,
            count: 1,
            markers: Some(vec![TrackedMechanic::Taunt, TrackedMechanic::Deathrattle]),
            ..OppSummonedVM::default()
        };
        let row = summoned_row(tr, &plain);
        assert_eq!(row.data.right, "嘲讽 亡语 ×1");
        assert!(!row.gift);
        assert!(row.data.marks.is_empty());
        assert_eq!(row.tip.as_deref(), Some("嘲讽 · 亡语"));

        let gift = OppSummonedVM {
            gift: Some(true),
            markers: None,
            creator_name: Some("兽群呼唤".to_owned()),
            count: 2,
            ..plain
        };
        let row = summoned_row(tr, &gift);
        assert_eq!(row.data.right, "礼品 ×2");
        assert!(row.gift);
        assert_eq!(row.data.marks.len(), 1);
        assert_eq!(row.data.marks[0].id, "i-gift");
        assert_eq!(row.data.marks[0].label, None);
        assert_eq!(row.tip.as_deref(), Some("由 兽群呼唤 生成"));
        assert_eq!(
            row.data.tip, row.tip,
            "原生 title 同 data-tip（TS setTip，#30）"
        );

        let bare = OppSummonedVM {
            card_id: "S2".to_owned(),
            name: "小鬼".to_owned(),
            count: 3,
            ..OppSummonedVM::default()
        };
        let row = summoned_row(tr, &bare);
        assert_eq!(row.data.right, "×3");
        assert_eq!(row.tip, None);
        assert_eq!(row.data.tip, None);
    }
}
