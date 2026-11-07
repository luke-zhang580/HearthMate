//! 卡组面板的卡牌行：主列表、备牌区（每组一把折叠钥匙）、「获得 / 洗入」与未知牌（TS `deck.ts` 的 `buildDeckBody` 主列表
//! 循环、`buildDeckSideboards`、`buildDeckGained`、`deckMainCountLabel`、`deckRowPct` 的渲染半边；`shared/cardRow.ts` 的
//! `buildUnknownRow`）。
//!
//! 行一律 `OverlayCardRow` + `overlay_row_style()`；行数据 `CardRowData` 由本文件的纯函数从宿主 VM 映射（原生单测）。宿主口径
//! （概率、胜率、联动、灰显 / 隐藏）全读 `CardVM` 上的 WASM 批 4 字段；这里只做 TS 本来就在 DOM 侧写的固定格式：
//! `×n`（污染时不写）、概率悬停两枚固定标签（`overlay.drawNext` / `overlay.drawWithin`）、胜率行的拼接次序、
//! `.linked` 行的「卡组联动」悬停。
//!
//! 与 TS 的行级标记一致：主列表 `data-deck-main="1"`、衍生行 `data-deck-gained="1"`（组件属性透传到行根），内联
//! `order` 照 `DECK_ORDER`。

use hm_contract::deck_panel::{CardMetaVM, MetaNoteKind, MetaNotesVM};
use hm_contract::overlay::spare_fold_key;
use hm_contract::types::{CardVM, CreatedCardVM, SideboardGroupVM};
use leptos::prelude::*;

use super::super::ctx::{
    overlay_card_row, overlay_card_row_at, overlay_row_style, premium_u8, row_style, times,
    FoldHead, RowExtra,
};
use super::{follow, follow_slice, DeckEnv, GainedShape};
use crate::components::card_row::{card_id_opt, CardRowData, RowMark};
use crate::i18n::Tr;
use crate::overlay::frame::OvlDeck as DeckVM;
use crate::ui_text;

/* ───────────────────────── 纯函数（与 TS 同口径） ───────────────────────── */

/// 主列表张数（TS `deckMainCountLabel`）：卡组模型已污染（B2-16）时剩余只是上界，不是确定数，不写。
pub(super) fn count_label(remaining: i64, tainted: bool) -> String {
    if tainted {
        String::new()
    } else {
        times(remaining)
    }
}

/// 胜率行（`CardMetaVM` 文档的渲染规则）：正文，来源注记换行接在后面，样本数以 ` · ` 接在最后。
fn meta_line(tr: Tr, lang: &str, notes: Option<&MetaNotesVM>, meta: &CardMetaVM) -> String {
    let mut line = ui_text::render(tr, &meta.line, lang);
    let note = meta.note.and_then(|kind| {
        let notes = notes?;
        match kind {
            MetaNoteKind::Sample => notes.sample.as_ref(),
            MetaNoteKind::Cloud => notes.cloud.as_ref(),
            MetaNoteKind::CloudUnsliced => notes.cloud_unsliced.as_ref(),
        }
    });
    if let Some(note) = note {
        line.push('\n');
        line.push_str(&ui_text::render(tr, note, lang));
    }
    if let Some(n) = meta.sample_n {
        let n = n.to_string();
        line.push_str(" · ");
        line.push_str(&tr.fmt("meta.sampleN", &[("n", n.as_str())]));
    }
    line
}

/// `.pct` 格（TS `deckRowPct`）：`(文本, 悬停)`。文本是下一抽概率（抽光 / 牌库空的行给空串、不写 0.0%）；悬停是下一抽、
/// 2 / 3 抽内累计各一行，胜率行（`meta`，[`main_row`] 已算好）接在最后，全空时空串（不挂，同 `CardRow` 的 `non_empty`）。
///
/// TS 每次整建 / 原位 patch 都当场算 `pctTitle` 写进 DOM（不是悬停时才算），这里同样随本行的概率 Memo 算好；抽一张牌整列
/// `draw_odds` 都变，只重算这一格（s3-rows：不再重拼胜率行、不再重建整行 `CardRow`）。
pub(super) fn pct_cell(tr: Tr, c: &CardVM, meta: Option<&str>) -> (String, String) {
    let mut text = String::new();
    let mut lines = Vec::new();
    if let Some(odds) = &c.draw_odds {
        text.clone_from(&odds.pct);
        lines.push(format!("{} {}", tr.get("overlay.drawNext"), odds.pct));
        for w in &odds.within {
            let n = w.draws.to_string();
            lines.push(format!(
                "{} {}",
                tr.fmt("overlay.drawWithin", &[("n", n.as_str())]),
                w.pct
            ));
        }
    }
    lines.extend(meta.map(str::to_owned));
    (text, lines.join("\n"))
}

/// 本行除概率以外都相等（`draw_odds` 不比）：逐字段解构，契约加字段时编不过，逼着决定新字段算不算行体。
fn same_but_odds(a: &CardVM, b: &CardVM) -> bool {
    let CardVM {
        card_id,
        dbf_id,
        name,
        cost,
        rarity,
        initial,
        remaining,
        premium,
        draw_odds: _,
        meta,
        linked,
        hidden,
        depleted,
        condition_met,
    } = a;
    *card_id == b.card_id
        && *dbf_id == b.dbf_id
        && *name == b.name
        && *cost == b.cost
        && *rarity == b.rarity
        && *initial == b.initial
        && *remaining == b.remaining
        && *premium == b.premium
        && *meta == b.meta
        && *linked == b.linked
        && *hidden == b.hidden
        && *depleted == b.depleted
        && *condition_met == b.condition_met
}

/// 行体 Memo 的一步（s3-rows）：只有概率变了时留原值、不通知（留下的那份 `draw_odds` 是旧的，行体不读它）；其余照
/// `memo_step` 口径——在借用上比较，变了才克隆。
fn body_step(prev: Option<Option<CardVM>>, c: Option<&CardVM>) -> (Option<CardVM>, bool) {
    match (prev, c) {
        (Some(Some(p)), Some(c)) if same_but_odds(&p, c) => (Some(p), false),
        (Some(None), None) => (None, false),
        (_, c) => (c.cloned(), true),
    }
}

/// 主列表各行共用的面板级输入：宿主 `DeckVM` 上行数据要读的三处（污染标记、概率列开关、胜率来源注记表）。主列表建一份，
/// 行 Memo 只在它或本行的 `CardVM` 变了时重算（r15-ovl-perf-rows：改前每行订阅整份 `deck`）。
#[derive(Clone, Debug, PartialEq, Default)]
pub(super) struct RowFlags {
    /// `DeckVM.modelTainted`（B2-16）：剩余只是上界，张数格不写
    pub tainted: bool,
    /// `DeckVM.oddsColumn`：造不造 `.pct` 列
    pub odds: bool,
    /// `DeckVM.metaNotes`：胜率行的来源注记
    pub notes: Option<MetaNotesVM>,
}

impl RowFlags {
    pub(super) fn of(deck: &DeckVM) -> Self {
        Self {
            tainted: deck.model_tainted == Some(true),
            odds: deck.odds_column == Some(true),
            notes: deck.meta_notes.clone(),
        }
    }
}

/// 主列表一行的渲染数据：行数据 + `.linked` 时根节点的悬停（TS `setTip(rowEl, t('overlay.linked'))`）+ 手牌条件已满足的
/// 原因（宿主 `CardVM.conditionMet`，第十二轮 L3b；与联动提示合成多行）+ 概率格悬停末行的胜率行。概率列开着时 `data.pct` 恒为空槽 `Some("")`、`pct_title` 恒缺省：这一格的文本与悬停由 [`MainRow`] 经节点引用原位写
/// （[`pct_cell`]），`CardRow` 只建空槽、原位重建时也只见到这两个常量（不会拿旧值盖掉写进去的概率）。
#[derive(Clone, Debug, PartialEq, Default)]
pub(super) struct MainRowModel {
    pub data: CardRowData,
    pub linked_tip: Option<String>,
    pub condition_tip: Option<String>,
    pub meta: Option<String>,
}

/// 主列表一行（TS `buildDeckBody` 的循环体 + `deckRowPct` 的胜率行）。概率列有无看宿主 `DeckVM.oddsColumn`：开着时每行都造
/// `.pct` 空槽，关着时整列不造（胜率行也不算——它只进概率格的悬停）。
pub(super) fn main_row(tr: Tr, lang: &str, flags: &RowFlags, c: &CardVM) -> MainRowModel {
    let tainted = flags.tainted;
    let linked_tip = (c.linked == Some(true)).then(|| tr.get("overlay.linked"));
    let condition_tip = c
        .condition_met
        .as_ref()
        .map(|t| ui_text::render(tr, t, lang));
    let meta = c
        .meta
        .as_ref()
        .filter(|_| flags.odds)
        .map(|m| meta_line(tr, lang, flags.notes.as_ref(), m));
    MainRowModel {
        data: CardRowData {
            cost: c.cost,
            name: c.name.clone(),
            right: count_label(c.remaining, tainted),
            pct: flags.odds.then(String::new),
            card_id: card_id_opt(&c.card_id),
            rarity: c.rarity.clone(),
            depleted: c.depleted == Some(true),
            premium: premium_u8(c.premium),
            marks: condition_mark(tr, lang, c).into_iter().collect(),
            // 行级提示的原生 `title` 半边（#30；`data-tip` 半边经 RowExtra 透传）：联动 + 条件已满足，各一行
            tip: row_tip(&linked_tip, &condition_tip),
            ..CardRowData::default()
        },
        linked_tip,
        condition_tip,
        meta,
    }
}

/// 行级悬停：有几句写几句，一句一行；都没有时缺省（不挂 `title` / `data-tip`）。
fn row_tip(linked: &Option<String>, condition: &Option<String>) -> Option<String> {
    let lines: Vec<&str> = [linked, condition]
        .into_iter()
        .filter_map(|t| t.as_deref())
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// 「条件已满足」标记：宿主给了原因就挂 `i-ok`，悬停写「条件已满足 · 原因」；原因渲染为空时只写前半句。
fn condition_mark(tr: Tr, lang: &str, c: &CardVM) -> Option<RowMark> {
    let reason = ui_text::render(tr, c.condition_met.as_ref()?, lang);
    let met = tr.get("pop.conditionMet");
    let label = if reason.is_empty() {
        met
    } else {
        format!("{met} · {reason}")
    };
    Some(RowMark {
        id: "i-ok".to_owned(),
        quality: None,
        label: Some(label),
    })
}

/// 备牌行（TS `buildDeckSideboards`：`×剩余`，抽光灰显看宿主 `CardVM.depleted`）。
pub(super) fn spare_row(c: &CardVM) -> CardRowData {
    CardRowData {
        cost: c.cost,
        name: c.name.clone(),
        right: times(c.remaining),
        card_id: card_id_opt(&c.card_id),
        rarity: c.rarity.clone(),
        depleted: c.depleted == Some(true),
        ..CardRowData::default()
    }
}

/// 备牌分组标题（TS：`{主人名} · 备牌` + 组内剩余合计）。
pub(super) fn spare_head(tr: Tr, g: &SideboardGroupVM) -> (String, String) {
    let remain: i64 = g.cards.iter().map(|c| c.remaining).sum();
    (
        format!("{} · {}", g.owner_name, tr.get("deck.sideboard")),
        times(remain),
    )
}

/// 衍生 / 洗入行（TS `buildDeckGained`：`×count`）。
pub(super) fn gained_row(c: &CreatedCardVM) -> CardRowData {
    CardRowData {
        cost: c.cost,
        name: c.name.clone(),
        right: times(c.count),
        card_id: card_id_opt(&c.card_id),
        ..CardRowData::default()
    }
}

/* ───────────────────────── 视图 ───────────────────────── */

fn main_row_view(m: MainRowModel, pct_ref: NodeRef<leptos::html::Div>) -> impl IntoView {
    let MainRowModel {
        data,
        linked_tip,
        condition_tip,
        ..
    } = m;
    // 联动行追加 `.linked`（CSS 左缘 accent 线）。不走 `CardRowData.linked`——那条通道会在 marks 槽补 `i-link` 标记，
    // TS 卡组主列表的联动行只加类、不加标记（`deck.ts` 事后 `classList.add('linked')`）
    let style = row_style(if linked_tip.is_some() { "linked" } else { "" });
    let tip = row_tip(&linked_tip, &condition_tip);
    overlay_card_row_at(
        data,
        style,
        RowExtra {
            flag: ("data-deck-main", Some("1")),
            order: "0",
            tip,
            ..RowExtra::default()
        },
        Some(pct_ref),
    )
}

/// 概率格这一次要写什么（s3-rows 原位写的纯半边）：`(文本, 悬停)` 各自与节点上已有的值相同就不写（`None`，同 tachys 按值
/// 比较）；悬停 `Some("")` = 摘掉 `data-tip` 与 `title`（同 `CardRow` 的 `non_empty` 口径）。
fn pct_patch<'a>(
    last: &(String, String),
    now: &'a (String, String),
) -> (Option<&'a str>, Option<&'a str>) {
    (
        (last.0 != now.0).then_some(now.0.as_str()),
        (last.1 != now.1).then_some(now.1.as_str()),
    )
}

/// 概率格节点上已有的值：上一次写的是同一个节点就是那次写的值；节点换了（概率列关了又开）或从没写过，按 `CardRow` 新建的
/// 空槽算（两段空串）。
fn painted_on<E: PartialEq>(
    prev: Option<Option<(E, (String, String))>>,
    el: &E,
) -> (String, String) {
    prev.flatten()
        .filter(|(at, _)| at == el)
        .map(|(_, v)| v)
        .unwrap_or_default()
}

/// 概率格的原位写（s3-rows）：文本改 `.pct` 里 tachys 建的那个文本节点（不换节点），悬停改 `data-tip` + `title`。`last` 是这个
/// 节点上已有的值（[`painted_on`]），只写变了的部分（[`pct_patch`]）。
fn paint_pct(el: &web_sys::Element, last: &(String, String), now: &(String, String)) {
    let (text, tip) = pct_patch(last, now);
    if let Some(text) = text {
        if let Some(node) = el.first_child() {
            node.set_node_value(Some(text));
        }
    }
    if let Some(tip) = tip {
        for key in ["data-tip", "title"] {
            let _ = if tip.is_empty() {
                el.remove_attribute(key)
            } else {
                el.set_attribute(key, tip)
            };
        }
    }
}

/// 主列表（DECK_ORDER.main = 0）：结构 Memo 是可见行在 `deck.cards` 里的下标，以它为键的 `<For>`——隐藏档里一张牌抽光
/// 只卸那一行、回来只插那一行（w4-parity-audit-b §8 R1），其余行节点不动。
#[component]
pub(super) fn MainRows(env: DeckEnv, keys: Memo<Vec<usize>>) -> impl IntoView {
    let DeckEnv { ctx, live, .. } = env;
    // 面板级行输入整个主列表一份（不是每行一份）
    let flags = follow(live, move || {
        ctx.frame
            .deck
            .with(|d| d.as_ref().map(RowFlags::of).unwrap_or_default())
    });
    view! {
        <For
            each={move || keys.get()}
            key={|src: &usize| *src}
            children={move |src: usize| view! { <MainRow env=env flags=flags src=src/> }.into_any()}
        />
    }
}

/// 主列表一行：窄 Memo（本行的 `CardVM`，在借用上比较，别的行 / 别的区块变了不通知）→ 行体 Memo（除概率外相等就不通知）→
/// 行级 Memo（只在行体、面板级输入或语言变了时重拼，内容不变不通知）→ 原位重建（tachys 按值比较，只改变了的文本 / 属性）。
///
/// 概率格单列（s3-rows）：抽一张牌整列 `draw_odds` 都变，改前每行都重拼行数据（含胜率行的 `ui_text::render`）并整行重建
/// `CardRow`；改后行体相等、行级 Memo 不重算，只有本行的概率 Memo（`pct_cell`）变，由 Effect 经节点引用改那一格的文本与
/// 悬停。Effect 随行组件建一次（不随 `CardRow` 重建换新），记着写进哪个节点、写了什么：节点换了（概率列关了又开）按空槽重写，
/// 没换只写变了的部分。行重建时 `CardRow` 只见到空槽常量，不会写这一格。
#[component]
fn MainRow(env: DeckEnv, flags: Memo<RowFlags>, src: usize) -> impl IntoView {
    let DeckEnv { ctx, live, .. } = env;
    let tr = ctx.tr;
    let card = follow_slice(env, move |d| d.cards.get(src));
    let body = Memo::new_owning(move |prev| card.with(|c| body_step(prev, c.as_ref())));
    // v2.2 备牌随牛头人 / 奇利亚斯原位悬浮或点击展开：若本行卡牌 id 拥有备牌组，直接挂在本行下方
    let spare_gi = follow(live, move || {
        ctx.frame.deck.with(|d| {
            let d = d.as_ref()?;
            let cid = d.cards.get(src)?.card_id.as_str();
            if cid.is_empty() {
                return None;
            }
            d.sideboards.iter().position(|g| g.owner_card_id == cid)
        })
    });
    let row = follow(live, move || {
        ctx.frame.lang.with(|lang| {
            body.with(|c| flags.with(|f| c.as_ref().map(|c| main_row(tr, lang, f, c))))
        })
    });
    let pct = follow(live, move || {
        row.with(|r| {
            card.with(|c| match (r, c) {
                (Some(r), Some(c)) if r.data.pct.is_some() => pct_cell(tr, c, r.meta.as_deref()),
                _ => Default::default(),
            })
        })
    });
    let pct_ref = NodeRef::<leptos::html::Div>::new();
    Effect::new(
        move |prev: Option<Option<(web_sys::Element, (String, String))>>| {
            let el: web_sys::Element = pct_ref.get()?.into();
            let now = pct.get();
            let last = painted_on(prev, &el);
            paint_pct(&el, &last, &now);
            Some((el, now))
        },
    );
    let pinned = RwSignal::new(false);
    let expanded = RwSignal::new(false);
    move || {
        // 订阅字典：CardRow 体内的品质名 / 卡名 tooltip 随换语言原位换新（组件体不跟踪信号）
        let _dict = tr.tracked();
        row.get().map(|mut m| match spare_gi.get() {
            None => main_row_view(m, pct_ref).into_any(),
            Some(gi) => {
                let head = follow(live, move || {
                    ctx.frame.deck.with(|d| {
                        d.as_ref()
                            .and_then(|d| d.sideboards.get(gi))
                            .map(|g| spare_head(tr, g))
                            .unwrap_or_default()
                    })
                });
                let rows_n = follow(live, move || {
                    ctx.frame.deck.with(|d| {
                        d.as_ref()
                            .and_then(|d| d.sideboards.get(gi))
                            .map_or(0, |g| g.cards.len())
                    })
                });
                // 备牌入口直接可见，在快速扫视 / 穿透锁定时也能识别。
                m.data.source_chip = Some(format!("✦ {} {} ▾", tr.get("deck.sideboard"), rows_n.get()));
                m.data.pct = None;
                let owner_id = m.data.card_id.clone().unwrap_or_default();
                let spare_attr = spare_fold_key(&owner_id);
                let host_row = main_row_view(m, pct_ref);
                let spare_rows = view! {
                    <For
                        each={move || 0..rows_n.get()}
                        key={|ri: &usize| *ri}
                        children={move |ri: usize| view! { <SpareRow env=env gi=gi ri=ri/> }.into_any()}
                    />
                };
                view! {
                    <div
                        class=move || if expanded.get() { "sideboard-host open" } else { "sideboard-host" }
                        on:mouseenter=move |_| expanded.set(true)
                        on:mouseleave=move |_| expanded.set(pinned.get_untracked())
                        style:order="0"
                    >
                        <div
                            class="sideboard-trigger"
                            role="button"
                            tabindex="0"
                            aria-label=move || head.with(|h| format!("{} {}", h.0, h.1))
                            aria-expanded=move || expanded.get().to_string()
                            on:keydown=move |ev: leptos::ev::KeyboardEvent| {
                                match ev.key().as_str() {
                                    "Enter" | " " => {
                                        ev.prevent_default();
                                        ev.stop_propagation();
                                        pinned.update(|v| *v = !*v);
                                        expanded.set(pinned.get_untracked());
                                    }
                                    "Escape" => {
                                        ev.prevent_default();
                                        ev.stop_propagation();
                                        pinned.set(false);
                                        expanded.set(false);
                                    },
                                    _ => {}
                                }
                            }
                            on:click=move |ev: leptos::ev::MouseEvent| {
                                ev.stop_propagation();
                                pinned.update(|v| *v = !*v);
                                expanded.set(pinned.get_untracked());
                            }
                        >
                            {host_row}
                        </div>
                        <div class="sideboard-drawer">
                            <div class="sep sideboard-head" data-spare-key=spare_attr>
                                <span class="sep-label">{move || head.with(|h| h.0.clone())}</span>
                                <span class="sep-count">{move || head.with(|h| h.1.clone())}</span>
                            </div>
                            {spare_rows}
                        </div>
                    </div>
                }
                .into_any()
            }
        })
    }
}

/// 备牌区（DECK_ORDER.spare = 2）：每组一个 `.sideboard-block`，按（组下标, 主人卡 id）为键的 `<For>`，组集合变了
/// 只增删变了的那几组。
#[component]
pub(super) fn Sideboards(env: DeckEnv, keys: Memo<Vec<String>>) -> impl IntoView {
    view! {
        <For
            each={move || keys.get().into_iter().enumerate().collect::<Vec<_>>()}
            key={|group: &(usize, String)| group.clone()}
            children={move |(gi, owner): (usize, String)| {
                view! { <SpareBlock env=env gi=gi owner=owner/> }.into_any()
            }}
        />
    }
}

/// 一组备牌：若主人卡（如牛头人 / 奇利亚斯）已在主列表可见行内，备牌已随主行内联展开，底部不再重复出块；
/// 仅当主人卡不在可见主列表时，作为回退在底部渲染折叠块（钥匙 `spare:<ownerCardId>`，落回基键 `spare`）。
#[component]
fn SpareBlock(env: DeckEnv, gi: usize, owner: String) -> impl IntoView {
    let DeckEnv { ctx, live, .. } = env;
    let tr = ctx.tr;
    let owner_check = owner.clone();
    let attached = follow(live, move || {
        ctx.frame.deck.with(|d| {
            d.as_ref().is_some_and(|d| {
                d.cards.iter().any(|c| {
                    c.hidden != Some(true) && !c.card_id.is_empty() && c.card_id == owner_check
                })
            })
        })
    });
    let fold_key = spare_fold_key(&owner);
    let head = follow(live, move || {
        ctx.frame.deck.with(|d| {
            d.as_ref()
                .and_then(|d| d.sideboards.get(gi))
                .map(|g| spare_head(tr, g))
                .unwrap_or_default()
        })
    });
    let rows_n = follow(live, move || {
        ctx.frame.deck.with(|d| {
            d.as_ref()
                .and_then(|d| d.sideboards.get(gi))
                .map_or(0, |g| g.cards.len())
        })
    });
    // 该组还没有自己的钥匙时落回基键 `spare`（壳的 `fold_collapsed` 按族回落，TS `overlayFold[key] ?? spareDefault`）
    let collapsed = {
        let key = fold_key.clone();
        Memo::new(move |_| ctx.ui.collapsed(&key))
    };
    let shown_n = Memo::new(move |_| if collapsed.get() { 0 } else { rows_n.get() });
    move || {
        if attached.get() {
            return None;
        }
        let fold_key = fold_key.clone();
        let spare_attr = fold_key.clone();
        let rows = view! {
            <For
                each={move || 0..shown_n.get()}
                key={|ri: &usize| *ri}
                children={move |ri: usize| view! { <SpareRow env=env gi=gi ri=ri/> }.into_any()}
            />
        };
        Some(view! {
            <div class="sideboard-block" style:order="2">
                <FoldHead key=fold_key class="sep sideboard-head" attr:data-spare-key=spare_attr>
                    <span class="sep-label">{move || head.with(|h| h.0.clone())}</span>
                    <span class="sep-count">{move || head.with(|h| h.1.clone())}</span>
                </FoldHead>
                {rows}
            </div>
        })
    }
}

#[component]
fn SpareRow(env: DeckEnv, gi: usize, ri: usize) -> impl IntoView {
    let DeckEnv { ctx, .. } = env;
    let tr = ctx.tr;
    let card = follow_slice(env, move |d| {
        d.sideboards.get(gi).and_then(|g| g.cards.get(ri))
    });
    let row = Memo::new(move |_| card.with(|c| c.as_ref().map(spare_row)));
    move || {
        let _dict = tr.tracked();
        row.get().map(|mut data| {
            data.source_chip = Some(tr.get("deck.sideboard"));
            overlay_card_row(
                data,
                overlay_row_style(),
                RowExtra {
                    flag: ("data-deck-main", None),
                    ..RowExtra::default()
                },
            )
        })
    }
}

/// 「获得 / 洗入」（DECK_ORDER.gained = 3）：普通档不出分节标题、行照留（衍生牌就在牌库里，底栏「牌库 N」算它们）；
/// 专家档有衍生或未知牌时出 `.sep` 标题。未知身份的牌两档都是一条背面朝上的「×N」裸行。
///
/// 标题 / 衍生行 / 未知行三段各自更新（§8 R1 / R3）：衍生行是按下标的带键 `<For>`（多洗入一张只插一行），标题与
/// 未知行只在出没时建 / 卸，换语言只改标题文字。
#[component]
pub(super) fn Gained(env: DeckEnv, shape: Memo<GainedShape>) -> impl IntoView {
    let tr = env.ctx.tr;
    let head_on = Memo::new(move |_| shape.with(|s| s.expert && (s.created > 0 || s.unknown)));
    let created = Memo::new(move |_| shape.with(|s| s.created));
    let unknown = Memo::new(move |_| shape.with(|s| s.unknown));
    let head = move || {
        head_on
            .get()
            .then(|| view! { <div class="sep" style:order="3">{tr.t("overlay.created")}</div> })
    };
    let unknown_row = move || unknown.get().then(|| view! { <UnknownRow env=env/> });
    view! {
        {head}
        <For
            each={move || 0..created.get()}
            key={|i: &usize| *i}
            children={move |i: usize| view! { <GainedRow env=env ix=i/> }.into_any()}
        />
        {unknown_row}
    }
}

#[component]
fn GainedRow(env: DeckEnv, ix: usize) -> impl IntoView {
    let DeckEnv { ctx, live, .. } = env;
    let tr = ctx.tr;
    // 不走 `follow_slice`：`gained_row` 只克隆两段字符串，多一种 `Memo<Option<CreatedCardVM>>` 值类型的单态化不划算
    let row = follow(live, move || {
        ctx.frame.deck.with(|d| {
            d.as_ref()
                .and_then(|d| d.created_cards.get(ix))
                .map(gained_row)
        })
    });
    move || {
        let _dict = tr.tracked();
        row.get().map(|data| {
            overlay_card_row(
                data,
                overlay_row_style(),
                RowExtra {
                    flag: ("data-deck-gained", Some("1")),
                    order: "3",
                    tip: None,
                    ..RowExtra::default()
                },
            )
        })
    }
}

/// 身份未知的牌（无卡牌 id、不带悬停）：游戏里背面朝上，这里同样只画牌背宝石与张数，不配文字。
#[component]
fn UnknownRow(env: DeckEnv) -> impl IntoView {
    let DeckEnv { ctx, live, .. } = env;
    let count = follow(live, move || {
        ctx.frame
            .deck
            .with(|d| d.as_ref().map_or(0, |d| d.unknown_count))
    });
    view! {
        <div class="row unknown" style:order="3">
            <div class="shade"></div>
            <div class="gem r-unknown back"></div>
            <div class="name"></div>
            <div class="cnt">{move || times(count.get())}</div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use hm_contract::deck_panel::{DrawOddsVM, DrawWithinVM};
    use hm_contract::types::UiText;

    use super::*;
    use crate::test_support::tr_with;

    fn zh() -> Tr {
        tr_with(&[
            ("overlay.drawNext", "下一抽"),
            ("overlay.drawWithin", "{n} 抽内"),
            ("overlay.linked", "卡组联动"),
            ("meta.wr", "胜率 {wr}%"),
            ("meta.sampleN", "样本 {n}"),
            ("meta.sampleTag", "（示例数据）"),
            ("deck.sideboard", "备牌"),
        ])
    }

    fn odds(pct: &str, within: &[(i64, &str)]) -> DrawOddsVM {
        DrawOddsVM {
            pct: pct.to_owned(),
            within: within
                .iter()
                .map(|(d, p)| DrawWithinVM {
                    draws: *d,
                    pct: (*p).to_owned(),
                })
                .collect(),
        }
    }

    fn card(id: &str, name: &str, remaining: i64) -> CardVM {
        CardVM {
            card_id: id.to_owned(),
            name: name.to_owned(),
            cost: 4,
            remaining,
            initial: 2,
            ..CardVM::default()
        }
    }

    /// 一行的概率格（行组件的口径：列开着才算，胜率行取行数据里算好的那份）。
    fn cell(tr: Tr, flags: &RowFlags, c: &CardVM) -> Option<(String, String)> {
        let row = main_row(tr, "zh-CN", flags, c);
        assert_eq!(row.data.pct_title, None, "概率格悬停不进行数据");
        assert!(
            row.data.pct.as_ref().is_none_or(String::is_empty),
            "概率格只给空槽"
        );
        row.data
            .pct
            .is_some()
            .then(|| pct_cell(tr, c, row.meta.as_deref()))
    }

    /// overlayDeckDom ①③④：灰显档抽光行 `.depleted`、`×n`、下一抽概率与 2 / 3 抽内累计在 pct 悬停里。
    #[test]
    fn main_rows_carry_count_odds_and_dimming() {
        let tr = zh();
        let deck = DeckVM {
            odds_column: Some(true),
            total_remaining: 3,
            ..DeckVM::default()
        };
        let mut a = card("A", "奥术飞弹", 2);
        a.draw_odds = Some(odds("66.7%", &[(2, "100.0%"), (3, "100.0%")]));
        let row = main_row(tr, "zh-CN", &RowFlags::of(&deck), &a);
        assert_eq!(row.data.right, "×2");
        assert_eq!(row.data.pct.as_deref(), Some(""));
        assert_eq!(
            cell(tr, &RowFlags::of(&deck), &a),
            Some((
                "66.7%".to_owned(),
                "下一抽 66.7%\n2 抽内 100.0%\n3 抽内 100.0%".to_owned()
            ))
        );
        assert!(!row.data.depleted);
        assert_eq!(row.data.card_id.as_deref(), Some("A"));
        assert_eq!(row.linked_tip, None);

        // 抽光：宿主不给概率、标灰显 → 列里留空串（不写 0.0%），没有悬停
        let mut b = card("B", "火球术", 0);
        b.depleted = Some(true);
        let row = main_row(tr, "zh-CN", &RowFlags::of(&deck), &b);
        assert_eq!(row.data.right, "×0");
        assert_eq!(cell(tr, &RowFlags::of(&deck), &b), Some(Default::default()));
        assert!(row.data.depleted);

        // ⑤ 概率列关掉：整列不造
        let off = DeckVM::default();
        assert_eq!(
            main_row(tr, "zh-CN", &RowFlags::of(&off), &a).data.pct,
            None
        );
        assert_eq!(cell(tr, &RowFlags::of(&off), &a), None);
    }

    /// overlayDeckDom ⑧（B2-16）：污染后剩余只是上界，张数格不写、不压暗（宿主不标 depleted）、无概率列。
    #[test]
    fn tainted_deck_hides_upper_bound_counts() {
        assert_eq!(count_label(2, true), "");
        assert_eq!(count_label(0, true), "");
        assert_eq!(count_label(0, false), "×0");
        let deck = DeckVM {
            model_tainted: Some(true),
            ..DeckVM::default()
        };
        let row = main_row(zh(), "zh-CN", &RowFlags::of(&deck), &card("C", "炎爆术", 1));
        assert_eq!(row.data.right, "");
        assert_eq!(row.data.pct, None);
        assert_eq!(row.meta, None);
    }

    /// overlayDeckArenaWrDom：胜率行接在概率之后；来源注记换行接、样本数 ` · ` 接在最后；竞技场样本不足行不挂注记。
    #[test]
    fn meta_line_follows_card_meta_vm_rules() {
        let tr = zh();
        let deck = DeckVM {
            odds_column: Some(true),
            meta_notes: Some(MetaNotesVM {
                sample: Some(UiText::key("meta.sampleTag")),
                ..MetaNotesVM::default()
            }),
            ..DeckVM::default()
        };
        let mut c = card("CS2_029", "火球术", 2);
        c.draw_odds = Some(odds("10.0%", &[]));
        c.meta = Some(CardMetaVM {
            line: UiText::with_vars("meta.wr", [("wr", UiText::raw("58"))]),
            note: Some(MetaNoteKind::Sample),
            sample_n: Some(40),
        });
        let flags = RowFlags::of(&deck);
        assert_eq!(
            cell(tr, &flags, &c).map(|c| c.1),
            Some("下一抽 10.0%\n胜率 58%\n（示例数据） · 样本 40".to_owned())
        );
        // 只有胜率行、注记缺省时不出第二行
        c.meta = Some(CardMetaVM {
            line: UiText::with_vars("meta.wr", [("wr", UiText::raw("61"))]),
            note: None,
            sample_n: None,
        });
        c.draw_odds = None;
        assert_eq!(
            cell(tr, &flags, &c),
            Some((String::new(), "胜率 61%".to_owned()))
        );
        // 注记种类在本帧注记表里缺：不出注记行（TS metaSampleSuffix 取不到来源时回空串）
        c.meta = Some(CardMetaVM {
            line: UiText::raw("胜率 50%"),
            note: Some(MetaNoteKind::Cloud),
            sample_n: None,
        });
        assert_eq!(
            cell(tr, &flags, &c).map(|c| c.1),
            Some("胜率 50%".to_owned())
        );
    }

    /// 联动行：根节点挂「卡组联动」悬停；不走 CardRow 的 linked 通道（不补 i-link 标记）。
    #[test]
    fn linked_rows_get_root_tip_not_mark() {
        let mut c = card("A", "奥术飞弹", 1);
        c.linked = Some(true);
        let row = main_row(zh(), "zh-CN", &RowFlags::of(&DeckVM::default()), &c);
        assert_eq!(row.linked_tip.as_deref(), Some("卡组联动"));
        assert_eq!(
            row.data.tip.as_deref(),
            Some("卡组联动"),
            "原生 title 同 data-tip（TS setTip，#30）"
        );
        assert!(!row.data.linked);
    }

    /// 行数据的输入只有本行 `CardVM` + [`RowFlags`]：卡组别的字段（手牌、已知牌、剩余合计、别的行）变了，面板级输入
    /// 相等、行数据相等（窄订阅不丢输入）；三处面板级输入任一变了，`RowFlags` 不等（行 Memo 会重算）。
    #[test]
    fn row_flags_are_the_only_deck_level_inputs() {
        let base = DeckVM {
            odds_column: Some(true),
            meta_notes: Some(MetaNotesVM {
                sample: Some(UiText::key("meta.sampleTag")),
                ..MetaNotesVM::default()
            }),
            ..DeckVM::default()
        };
        let mut other = base.clone();
        other.total_remaining = 9;
        other.cards = vec![card("X", "别的牌", 1)];
        other.unknown_count = 2;
        assert_eq!(RowFlags::of(&base), RowFlags::of(&other));
        let mut c = card("A", "奥术飞弹", 2);
        c.draw_odds = Some(odds("10.0%", &[(2, "19.0%")]));
        c.meta = Some(CardMetaVM {
            line: UiText::raw("胜率 50%"),
            note: Some(MetaNoteKind::Sample),
            sample_n: None,
        });
        let tr = zh();
        assert_eq!(
            main_row(tr, "zh-CN", &RowFlags::of(&base), &c),
            main_row(tr, "zh-CN", &RowFlags::of(&other), &c)
        );
        let flips = [
            DeckVM {
                model_tainted: Some(true),
                ..base.clone()
            },
            DeckVM {
                odds_column: None,
                ..base.clone()
            },
            DeckVM {
                meta_notes: None,
                ..base.clone()
            },
        ];
        for d in &flips {
            assert_ne!(RowFlags::of(d), RowFlags::of(&base));
            assert_ne!(
                main_row(tr, "zh-CN", &RowFlags::of(d), &c),
                main_row(tr, "zh-CN", &RowFlags::of(&base), &c)
            );
        }
    }

    /// s3-rows：只有概率变了时行体留原值、不通知（行级 Memo 不重拼、`CardRow` 不重建）；其余任一字段变了照常通知。
    #[test]
    fn body_step_ignores_only_the_odds() {
        let mut base = card("A", "奥术飞弹", 2);
        base.draw_odds = Some(odds("10.0%", &[]));
        let mut odds_only = base.clone();
        odds_only.draw_odds = Some(odds("12.5%", &[(2, "23.4%")]));
        assert_eq!(
            body_step(Some(Some(base.clone())), Some(&odds_only)),
            (Some(base.clone()), false)
        );
        let flips: [fn(&mut CardVM); 12] = [
            |c| c.card_id.push('x'),
            |c| c.dbf_id = Some(1),
            |c| c.name.push('x'),
            |c| c.cost += 1,
            |c| c.rarity = Some("EPIC".to_owned()),
            |c| c.initial += 1,
            |c| c.remaining -= 1,
            |c| c.premium = Some(1),
            |c| {
                c.meta = Some(CardMetaVM {
                    line: UiText::raw("胜率 50%"),
                    note: None,
                    sample_n: None,
                });
            },
            |c| c.linked = Some(true),
            |c| c.hidden = Some(true),
            |c| c.depleted = Some(true),
        ];
        for flip in flips {
            let mut next = odds_only.clone();
            flip(&mut next);
            assert_eq!(
                body_step(Some(Some(base.clone())), Some(&next)),
                (Some(next.clone()), true)
            );
        }
        assert_eq!(body_step(Some(None), None), (None, false));
        assert_eq!(body_step(Some(Some(base.clone())), None), (None, true));
        assert_eq!(body_step(None, Some(&base)), (Some(base), true));
    }

    /// s3-rows 概率格原位写的纯半边：新节点（`CardRow` 建的空槽）两段都写；同一节点只写变了的那段、全同不写；悬停变空
    /// 摘属性；节点换了（概率列关了又开）按空槽重写。行体 Memo「只有概率变了不通知」见 `body_step_ignores_only_the_odds`，
    /// 格内容见 `pct_cell` 各用例。
    #[test]
    fn pct_paint_writes_only_what_changed_on_the_same_node() {
        let v = |t: &str, tip: &str| (t.to_owned(), tip.to_owned());
        let empty = (String::new(), String::new());
        let first = v("10.0%", "下一抽 10.0%");
        assert_eq!(
            pct_patch(&empty, &first),
            (Some("10.0%"), Some("下一抽 10.0%"))
        );
        assert_eq!(
            pct_patch(&first, &v("12.5%", "下一抽 10.0%")),
            (Some("12.5%"), None)
        );
        assert_eq!(pct_patch(&first, &first), (None, None));
        assert_eq!(pct_patch(&first, &v("10.0%", "")), (None, Some("")));

        let prev = Some(Some((1_u8, first.clone())));
        assert_eq!(
            painted_on(prev.clone(), &1),
            first,
            "同一节点沿用上次写的值"
        );
        assert_eq!(painted_on(prev, &2), empty, "节点换了按空槽");
        assert_eq!(painted_on::<u8>(Some(None), &1), empty);
        assert_eq!(painted_on::<u8>(None, &1), empty);
    }

    /// overlayDeckDom (1)(3)：衍生行 `×count`；备牌行 `×剩余`、抽光灰显；分组标题「主人 · 备牌」+ 组内剩余合计。
    #[test]
    fn gained_and_spare_rows() {
        let g = gained_row(&CreatedCardVM {
            card_id: "G2".to_owned(),
            name: "奥术智慧".to_owned(),
            cost: 3,
            count: 2,
        });
        assert_eq!(
            (g.name.as_str(), g.right.as_str(), g.cost),
            ("奥术智慧", "×2", 3)
        );
        let mut spent = card("S1", "钢铁之翼", 0);
        spent.depleted = Some(true);
        let s = spare_row(&spent);
        assert_eq!(s.right, "×0");
        assert!(s.depleted);
        let group = SideboardGroupVM {
            owner_card_id: "ETC_080".to_owned(),
            owner_name: "乐队经理".to_owned(),
            cards: vec![card("S1", "钢铁之翼", 1), card("S2", "模块", 2)],
        };
        assert_eq!(
            spare_head(zh(), &group),
            ("乐队经理 · 备牌".to_owned(), "×3".to_owned())
        );
        assert_eq!(spare_fold_key(&group.owner_card_id), "spare:ETC_080");
    }

    /// 宿主给「条件已满足」原因的行挂一枚 `i-ok`，悬停「条件已满足 · 原因」；原因为空只写前半句；没给不挂。
    /// 原因变了要重画（`same_but_odds` 把它算进行体）。
    #[test]
    fn condition_met_rows_get_an_ok_mark() {
        let tr = tr_with(&[
            ("pop.conditionMet", "条件已满足"),
            ("cond.copies", "本局打出过同名"),
        ]);
        let deck = DeckVM::default();
        let flags = RowFlags::of(&deck);
        let mut c = card("CATA_557", "希尔瓦娜斯的胜利", 1);
        assert!(main_row(tr, "zh-CN", &flags, &c).data.marks.is_empty());

        c.condition_met = Some(UiText::key("cond.copies"));
        let marks = main_row(tr, "zh-CN", &flags, &c).data.marks;
        assert_eq!(
            marks,
            [RowMark {
                id: "i-ok".to_owned(),
                quality: None,
                label: Some("条件已满足 · 本局打出过同名".to_owned()),
            }]
        );
        c.condition_met = Some(UiText::raw(""));
        assert_eq!(
            main_row(tr, "zh-CN", &flags, &c).data.marks[0]
                .label
                .as_deref(),
            Some("条件已满足")
        );

        let before = card("CATA_557", "希尔瓦娜斯的胜利", 1);
        let mut after = before.clone();
        after.condition_met = Some(UiText::key("cond.copies"));
        assert!(!same_but_odds(&before, &after), "条件变化要重画行");
    }
}
