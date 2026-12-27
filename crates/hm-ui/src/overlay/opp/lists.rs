//! 对手面板的四类列表：牌库已知、传说组提示、已使用与衍生 / 召唤。
//!
//! 已知牌的来源 / 位置文案是宿主给的（`DeckKnownCardVM.sourceText` / `.positionText`），对手侧右端「位置可知时写位置、
//! 否则写来源」。传说组只在竞技场局由宿主给（`OppVM.arenaPackageHints`）。

use hm_contract::types::{
    ArenaLegendaryBucketCardVM, ArenaLegendaryBucketVM, ArenaPackageHintVM, CardLiteVM,
    DeckKnownCardVM, OppArenaLegendaryBucketsMode, OppCardVM, OppSummonedVM,
};
use leptos::prelude::*;

use crate::state::AnyMemo as Memo;

use super::super::ctx::use_overlay;
use super::super::deck::known::known_row;
use super::{
    card_id_opt, keyed_rows, order, overlay_card_row, pool_flag, premium_u8, row_keys, row_style,
    times, RowExtra, RowKey,
};
use crate::components::card_row::{CardRowData, RowMark};
use crate::i18n::Tr;
use crate::pages::tip_kv_attrs;

/* ───────────────────────── 牌库已知 ───────────────────────── */

/// 对手牌库里身份已知的牌（揭示 / 斗蛐蛐 / 复制 / 我方洗入 / 挖掘）：是事实不是推测，两档都出；空表整段不出。
/// 已知牌分节不提供折叠操作，空表时整段省略。
#[component]
pub(super) fn KnownSection() -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let keys = crate::state::memo(move |_| {
        ctx.frame.opp.with(|o| {
            let known = o.as_ref().map_or(&[][..], |o| o.deck_known.as_slice());
            row_keys(known.iter().map(|c| c.card_id.as_str()))
        })
    });
    let len = crate::state::memo(move |_| keys.with(Vec::len));
    let has = crate::state::memo(move |_| len.get() > 0);
    let count = move || times(i64::try_from(len.get()).unwrap_or(i64::MAX));
    let pick = move |i: usize| {
        ctx.frame
            .opp
            .with(|o| o.as_ref()?.deck_known.get(i).cloned())
    };
    move || {
        has.get().then(|| {
            view! {
                <super::super::ctx::FoldHead
                    key="oppKnown".into()
                    class="sep zone-head deck-known-head"
                    attr:data-deck-known="opp"
                >
                    <span class="sep-label">{tr.t("overlay.oppDeckKnown")}</span>
                    <span class="sep-count">{count}</span>
                </super::super::ctx::FoldHead>
                {keyed_rows(tr, keys, pick, known_row_view)}
            }
        })
    }
}

/// 已知牌一行（卡组面板同一份 [`known_row`]）：右端位置优先，没有位置才写来源；对手面板的文案不含本地化数值，语言参数
/// 不用。
fn known_row_view(tr: Tr, c: &DeckKnownCardVM) -> impl IntoView {
    let extra = RowExtra {
        flag: (crate::overlay::synergy::attrs::DECK_KNOWN, Some("opp")),
        entity_id: c.entity_id,
        order: order::DECK_KNOWN,
        ..RowExtra::default()
    };
    overlay_card_row(known_row(tr, "", c, false), row_style(""), extra)
}

/// 竞技场 / 地下竞技场对手「推测传说卡牌包」：按设置默认折叠/展开/关闭，点击标题切换展开；
/// 已在牌库外现身的牌标 `depleted` 压暗，每行均挂 `data-card-id` 直接支持 `#hm-pool-tooltip` 悬停/固定详情。
#[component]
pub(super) fn LegendaryBucketsSection() -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let mode = crate::state::memo(move |_| {
        ctx.frame.settings.with(|s| {
            s.as_ref()
                .map_or(OppArenaLegendaryBucketsMode::default(), |s| {
                    s.opp_show_arena_legendary_buckets
                })
        })
    });
    // 切换「默认折叠 / 默认展开」时清空单包手动覆盖，立即按新默认状态刷新（对齐 Firestone applyLegendaryBucketDefault）。
    let prev_mode = std::rc::Rc::new(std::cell::Cell::new(mode.get_untracked()));
    {
        let prev_mode = std::rc::Rc::clone(&prev_mode);
        let folds = ctx.ui.folds;
        crate::state::fx(move |_| {
            let next = mode.get();
            let prev = prev_mode.replace(next);
            if prev != next
                && matches!(
                    next,
                    OppArenaLegendaryBucketsMode::Collapsed
                        | OppArenaLegendaryBucketsMode::Expanded
                )
            {
                folds.update(|m| m.retain(|k, _| !k.starts_with("oppBucket:")));
            }
        });
    }
    let buckets = crate::state::memo(move |_| {
        if mode.get() == OppArenaLegendaryBucketsMode::Off {
            return Vec::new();
        }
        ctx.frame.opp.with(|o| {
            o.as_ref()
                .and_then(|o| o.arena_legendary_buckets.clone())
                .unwrap_or_default()
        })
    });
    move || {
        let _dict = tr.tracked();
        let list = buckets.get();
        if list.is_empty() {
            return None;
        }
        let blocks = list
            .into_iter()
            .map(|b| legendary_bucket_block(ctx.ui, tr, mode, b))
            .collect_view();
        Some(blocks)
    }
}

fn legendary_bucket_row(tr: Tr, c: &ArenaLegendaryBucketCardVM) -> CardRowData {
    CardRowData {
        cost: c.cost,
        name: if c.name.is_empty() {
            c.card_id.clone()
        } else {
            c.name.clone()
        },
        right: if c.known_not_in_deck {
            tr.get("overlay.oppArenaBucketSeen")
        } else {
            String::new()
        },
        card_id: card_id_opt(&c.card_id),
        rarity: c.rarity.clone(),
        depleted: c.known_not_in_deck,
        tip_kv: vec![(
            tr.get("overlay.arenaPackageTitle"),
            tr.get("overlay.oppArenaBucketTip"),
        )],
        ..CardRowData::default()
    }
}

fn legendary_bucket_block(
    ui: super::super::ctx::OverlayUi,
    tr: Tr,
    mode: Memo<OppArenaLegendaryBucketsMode>,
    bucket: ArenaLegendaryBucketVM,
) -> AnyView {
    let fold_key: std::sync::Arc<str> = std::sync::Arc::from(format!("oppBucket:{}", bucket.id));
    let focus_key = format!("fold:{fold_key}");
    let collapsed = {
        let fold_key = std::sync::Arc::clone(&fold_key);
        crate::state::memo(move |_| {
            let default_collapsed = mode.get() == OppArenaLegendaryBucketsMode::Collapsed;
            ui.folds.with(|m| {
                m.get(fold_key.as_ref())
                    .copied()
                    .unwrap_or(default_collapsed)
            })
        })
    };
    let toggle = {
        let fold_key = std::sync::Arc::clone(&fold_key);
        move || {
            let cur = collapsed.get_untracked();
            ui.set_collapsed(&fold_key, !cur);
        }
    };
    let on_click = {
        let toggle = toggle.clone();
        move |ev: web_sys::MouseEvent| {
            ev.stop_propagation();
            toggle();
        }
    };
    let on_keydown = move |ev: web_sys::KeyboardEvent| {
        if ev.repeat() {
            return;
        }
        let k = ev.key();
        if k == "Enter" || k == " " {
            ev.prevent_default();
            toggle();
        }
    };
    let name = if bucket.legendary_name.is_empty() {
        bucket.legendary_card_id.as_str()
    } else {
        bucket.legendary_name.as_str()
    };
    let title = tr.fmt("overlay.oppArenaBucket", &[("name", name)]);
    let total = bucket.cards.len();
    let remaining = bucket.cards.iter().filter(|c| !c.known_not_in_deck).count();
    let badge = format!("{remaining}/{total}");
    let (kv, kv_title) =
        tip_kv_attrs(&[(title.clone(), tr.get("overlay.oppArenaBucketTip"))]).unzip();
    let rows = bucket
        .cards
        .iter()
        .map(|c| {
            let extra = RowExtra {
                flag: ("data-opp-bucket", Some("1")),
                ..RowExtra::default()
            };
            overlay_card_row(legendary_bucket_row(tr, c), row_style(""), extra)
        })
        .collect_view();
    view! {
        <div
            class="opp-bucket-group"
            style:order={order::GUESS}
            data-collapsed=move || collapsed.get().then_some("1")
        >
            <div
                class="sep zone-head"
                style:cursor="pointer"
                tabindex="0"
                role="button"
                aria-expanded=move || if collapsed.get() { "false" } else { "true" }
                data-focus-key=focus_key
                data-tip-kv=kv
                title=kv_title
                on:click=on_click
                on:keydown=on_keydown
            >
                <svg class="ic chev" aria-hidden="true">
                    <use href=move || {
                        if collapsed.get() { "#i-chevron-right" } else { "#i-chevron-down" }
                    }></use>
                </svg>
                <span class="sep-label">{title}</span>
                <span class="sep-count">{badge}</span>
            </div>
            {rows}
        </div>
    }
    .into_any()
}

/* ───────────────────────── 传说组提示 ───────────────────────── */

/// 传说组提示：对手打出了本机「传说 → 组卡」表里某组的牌时列出同组还没见到的牌；与牌库推测同档、排在它之后。
/// 云端 `arena_legendary_buckets` 激活或设置关闭时隐藏，避免重复展示。
#[component]
pub(super) fn PackageSection() -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let hints = crate::state::memo(move |_| {
        if ctx.frame.settings.with(|s| {
            s.as_ref().is_some_and(|s| {
                s.opp_show_arena_legendary_buckets == OppArenaLegendaryBucketsMode::Off
            })
        }) {
            return Vec::new();
        }
        ctx.frame.opp.with(|o| {
            let Some(o) = o.as_ref() else {
                return Vec::new();
            };
            if o.arena_legendary_buckets
                .as_ref()
                .is_some_and(|b| !b.is_empty())
            {
                return Vec::new();
            }
            o.arena_package_hints.clone().unwrap_or_default()
        })
    });
    move || {
        let _dict = tr.tracked();
        let list = hints.get();
        (!list.is_empty()).then(|| {
            let title = tr.get("overlay.arenaPackageTitle");
            let (kv, kv_title) = package_tip(tr).unzip();
            let blocks = list
                .iter()
                .map(|h| package_block(tr, h).into_any())
                .collect_view();
            view! {
                <super::super::ctx::FoldHead
                    key="oppPackage".into()
                    class="sep zone-head"
                    attr:data-tip-kv=kv
                    attr:title=kv_title
                >
                    <span class="sep-label">{title}</span>
                </super::super::ctx::FoldHead>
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

/// 提示卡名依次取第一张已打同组牌的非空名字、组面非空名字、组面卡 id。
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
        cost: c.cost,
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

/// 一条提示：「对手打出了 X，同组其他牌：」+ 同组其余的牌。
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

fn opp_tag_key(tag: Option<hm_contract::deck_panel::MyOtherTag>) -> &'static str {
    use hm_contract::deck_panel::MyOtherTag;
    match tag {
        None | Some(MyOtherTag::Played) => "",
        Some(MyOtherTag::Countered) => "c",
        Some(MyOtherTag::Burned) => "b",
        Some(MyOtherTag::Discarded) => "d",
        Some(MyOtherTag::Transformed) => "t",
        Some(MyOtherTag::Stolen) => "s",
    }
}

/// 已使用（A 级主列表，`.sep.primary`）：对手还没打出牌时整段不出。
#[component]
pub(super) fn PlayedSection() -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    // 行键 = cardId + 去向标签 + 变形目标（避免同卡正常打出与被反制/弃牌/变形键冲突）
    let keys: Memo<Vec<RowKey>> = crate::state::memo(move |_| {
        ctx.frame.opp.with(|o| {
            let played = o.as_ref().map_or(&[][..], |o| o.played.as_slice());
            let raw: Vec<String> = played
                .iter()
                .map(|c| {
                    let tk = opp_tag_key(c.tag);
                    let into = c.into_card_id.as_deref().unwrap_or("");
                    if tk.is_empty() && into.is_empty() {
                        c.card_id.clone()
                    } else {
                        format!("{}:{tk}:{into}", c.card_id)
                    }
                })
                .collect();
            row_keys(raw.iter().map(String::as_str))
        })
    });
    let has = crate::state::memo(move |_| keys.with(|k| !k.is_empty()));
    let pick = move |i: usize| ctx.frame.opp.with(|o| o.as_ref()?.played.get(i).cloned());
    move || {
        has.get().then(|| {
            view! {
                <super::super::ctx::FoldHead key="oppPlayed".into() class="sep primary zone-head">
                    {tr.t("overlay.played")}
                </super::super::ctx::FoldHead>
                <div id="opp-played-rows" style:order={order::PLAYED}>
                    {keyed_rows(tr, keys, pick, played_row_view)}
                </div>
            }
        })
    }
}

/// 已使用一行：`×n`（计数变了只改这一格）；带品质与行内状态标签（反制 / 爆牌 / 弃牌 / 变形 / 被偷）。
pub(super) fn played_row(tr: Tr, c: &OppCardVM) -> CardRowData {
    crate::overlay::deck::sections::other_tag_row(
        tr,
        &c.card_id,
        &c.name,
        c.cost,
        c.rarity.as_deref(),
        c.count,
        premium_u8(c.premium),
        c.tag.unwrap_or(hm_contract::deck_panel::MyOtherTag::Played),
        c.into_name.as_deref(),
        c.into_card_id.as_deref(),
        true,
    )
}

fn played_row_view(tr: Tr, c: &OppCardVM) -> impl IntoView {
    let data = played_row(tr, c);
    let clickable = data.card_id.is_some();
    let extra = RowExtra {
        flag: ("data-opp-played", clickable.then_some("1")),
        order: order::PLAYED,
        tip: clickable.then(|| tr.get("pop.playedPoolOpen")),
        ..RowExtra::default()
    };
    let mut style = row_style("");
    style.keyboard_focus = clickable;
    overlay_card_row(data, style, extra)
}

/* ───────────────────────── 衍生 / 召唤 ───────────────────────── */

/// 衍生 / 召唤进场的牌及公开变形结果；空表整段不出。
#[component]
pub(super) fn SummonedSection() -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let keys: Memo<Vec<RowKey>> = crate::state::memo(move |_| {
        ctx.frame.opp.with(|o| {
            let summoned = o.as_ref().map_or(&[][..], |o| o.summoned.as_slice());
            row_keys(summoned.iter().map(|c| c.card_id.as_str()))
        })
    });
    let has = crate::state::memo(move |_| keys.with(|k| !k.is_empty()));
    let pick = move |i: usize| ctx.frame.opp.with(|o| o.as_ref()?.summoned.get(i).cloned());
    move || {
        has.get().then(|| {
            view! {
                <super::super::ctx::FoldHead key="oppSummoned".into() class="sep zone-head">
                    {tr.t("overlay.oppSummoned")}
                </super::super::ctx::FoldHead>
                <div id="opp-summoned-rows" style:order={order::SUMMONED}>
                    {keyed_rows(tr, keys, pick, summoned_row_view)}
                </div>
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
    let summon_count = if c.count > 1 {
        times(c.count)
    } else {
        String::new()
    };
    let transform_count = c
        .transformed_count
        .map(|count| tr.fmt("overlay.transformedCount", &[("count", &count.to_string())]))
        .unwrap_or_default();
    let right = [gift_text, summary, summon_count, transform_count]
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
    let creator_mark = (!gift && !creator.is_empty()).then(|| RowMark {
        id: "i-sparkle".to_owned(),
        quality: None,
        label: Some(creator.clone()),
    });
    let tip = [creator, marks]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let tip = (!tip.is_empty()).then_some(tip);
    SummonedRow {
        data: CardRowData {
            cost: c.cost,
            name: c.name.clone(),
            right,
            card_id: card_id_opt(&c.card_id),
            rarity: c.rarity.clone(),
            marks: if gift {
                vec![RowMark {
                    id: "i-gift".to_owned(),
                    quality: None,
                    label: None,
                }]
            } else {
                creator_mark.into_iter().collect()
            },
            // 原生 `title` 使用行级单句提示；`data-tip` 经 RowExtra 透传。
            tip: tip.clone(),
            ..CardRowData::default()
        },
        gift,
        tip,
    }
}

fn summoned_row_view(tr: Tr, c: &OppSummonedVM) -> impl IntoView {
    let SummonedRow { data, gift, tip } = summoned_row(tr, c);
    let clickable = !c.card_id.is_empty();
    let mut style = row_style(if gift { "gift" } else { "" });
    style.keyboard_focus = clickable;
    let extra = RowExtra {
        flag: ("data-opp-summoned", clickable.then_some("1")),
        order: order::SUMMONED,
        tip,
        possible_pool: pool_flag(c.possible_cards.as_ref()),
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

    /// 右端优先显示已知位置，否则显示来源；键值提示总含来源，位置已知时再追加。
    #[test]
    fn known_rows_prefer_position() {
        let tr = zh();
        let top = known(
            "D1",
            "overlay.deckKnown.dredge",
            Some(UiText::key("overlay.deckPosTop")),
        );
        let row = known_row(tr, "", &top, false);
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
        let row = known_row(tr, "", &joust, false);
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
        assert_eq!(known_row(tr, "", &nth, false).right, "第 7 张");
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

    /// 已使用行显示 `×n` 与品质。
    #[test]
    fn played_row_counts_and_premium() {
        let tr = zh();
        let row = played_row(
            tr,
            &OppCardVM {
                card_id: "P".to_owned(),
                name: "奥术飞弹".to_owned(),
                cost: 1,
                count: 2,
                premium: Some(1),
                rarity: None,
                ..OppCardVM::default()
            },
        );
        assert_eq!(row.right, "×2");
        assert_eq!(row.premium, 1);
        assert_eq!(row.card_id.as_deref(), Some("P"));
    }

    /// 衍生行的机制标记用空格连接并放在计数前，礼物补类与图标，提示由创建者和标记组成。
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
        assert_eq!(row.data.right, "嘲讽 亡语");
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
        assert_eq!(row.data.tip, row.tip, "原生 title 与 data-tip 使用相同提示");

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

    #[test]
    fn played_row_renders_inline_status_tags_and_transform_tip() {
        let tr = crate::test_support::tr_with(&[
            ("overlay.otherCountered", "反制"),
            ("overlay.otherBurned", "爆牌"),
            ("overlay.otherDiscarded", "弃牌"),
            ("overlay.otherTransformed", "变形"),
            ("overlay.otherStolen", "被偷"),
        ]);
        let tf = played_row(
            tr,
            &OppCardVM {
                card_id: "CS2_029".to_owned(),
                name: "火球术".to_owned(),
                cost: 4,
                count: 1,
                tag: Some(hm_contract::deck_panel::MyOtherTag::Transformed),
                into_name: Some("绵羊".to_owned()),
                into_card_id: Some("CS2_tk1".to_owned()),
                ..OppCardVM::default()
            },
        );
        assert_eq!(tf.name, "火球术 \u{2192} 绵羊");
        assert_eq!(tf.source_chip.as_deref(), Some("变形"));
        assert_eq!(tf.card_id.as_deref(), Some("CS2_tk1"));
        assert_eq!(
            tf.tip_kv,
            vec![("变形".to_owned(), "火球术 \u{2192} 绵羊".to_owned())]
        );

        let burned = played_row(
            tr,
            &OppCardVM {
                card_id: "CS2_032".to_owned(),
                name: "烈焰风暴".to_owned(),
                cost: 7,
                count: 2,
                tag: Some(hm_contract::deck_panel::MyOtherTag::Burned),
                ..OppCardVM::default()
            },
        );
        assert_eq!(burned.source_chip.as_deref(), Some("爆牌"));
        assert_eq!(burned.right, "×2");
    }

    #[test]
    fn legendary_bucket_row_dims_known_not_in_deck_and_sets_seen_badge() {
        let tr = crate::test_support::tr_with(&[
            ("overlay.arenaPackageTitle", "竞技场传说礼包"),
            ("overlay.oppArenaBucketTip", "按传说选秀统计推测"),
            ("overlay.oppArenaBucketSeen", "已见"),
        ]);
        let active = legendary_bucket_row(
            tr,
            &ArenaLegendaryBucketCardVM {
                card_id: "BUCKET_CARD_1".to_owned(),
                name: "伴生卡".to_owned(),
                cost: 3,
                rarity: Some("RARE".to_owned()),
                known_not_in_deck: false,
            },
        );
        assert_eq!(active.card_id.as_deref(), Some("BUCKET_CARD_1"));
        assert!(!active.depleted);
        assert!(active.right.is_empty());

        let seen = legendary_bucket_row(
            tr,
            &ArenaLegendaryBucketCardVM {
                card_id: "BUCKET_LEG_1".to_owned(),
                name: String::new(),
                cost: 6,
                rarity: Some("LEGENDARY".to_owned()),
                known_not_in_deck: true,
            },
        );
        assert_eq!(seen.name, "BUCKET_LEG_1");
        assert!(seen.depleted);
        assert_eq!(seen.right, "已见");
    }
}
