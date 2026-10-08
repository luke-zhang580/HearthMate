//! 卡组面板的卡牌行：主列表、备牌区（每组一把折叠钥匙）、「获得 / 洗入」与未知牌（TS `deck.ts` 的 `buildDeckBody` 主列表
//! 循环、`buildDeckSideboards`、`buildDeckGained`、`deckMainCountLabel`、`deckRowPct` 的渲染半边；`shared/cardRow.ts` 的
//! `buildUnknownRow`）。
//!
//! 行一律 `CardRow` + `overlay_row_style()`；行数据 `CardRowData` 由本文件的纯函数从宿主 VM 映射（原生单测）。宿主口径
//! （概率、胜率、联动、灰显 / 隐藏）全读 `CardVM` 上的 WASM 批 4 字段；这里只做 TS 本来就在 DOM 侧写的固定格式：
//! `×n` / 污染时的 `≤n`、概率悬停两枚固定标签（`overlay.drawNext` / `overlay.drawWithin`）、胜率行的拼接次序、
//! `.linked` 行的「卡组联动」悬停。
//!
//! 与 TS 的行级标记一致：主列表 `data-deck-main="1"`、衍生行 `data-deck-gained="1"`（组件属性透传到行根），内联
//! `order` 照 `DECK_ORDER`。

use std::borrow::Cow;

use hm_contract::deck_panel::{CardMetaVM, MetaNoteKind, MetaNotesVM};
use hm_contract::overlay::spare_fold_key;
use hm_contract::types::{CardVM, CreatedCardVM, SideboardGroupVM};
use leptos::prelude::*;

use super::super::ctx::{overlay_card_row, overlay_row_style, FoldHead, RowExtra};
use super::{follow, follow_slice, DeckEnv, GainedShape};
use crate::components::card_row::CardRowData;
use crate::i18n::Tr;
use crate::overlay::frame::OvlDeck as DeckVM;
use crate::ui_text;

/* ───────────────────────── 纯函数（与 TS 同口径） ───────────────────────── */

/// TS `timesCountLabel`。
pub(super) fn times(n: i64) -> String {
    format!("×{n}")
}

/// 主列表张数（TS `deckMainCountLabel`）：卡组模型已污染（B2-16）时剩余只是上界——写「≤n」，抽光的写空串。
pub(super) fn count_label(remaining: i64, tainted: bool) -> String {
    if !tainted {
        times(remaining)
    } else if remaining > 0 {
        format!("≤{remaining}")
    } else {
        String::new()
    }
}

/// 品质档（CardRow 自己再按白名单 1 / 2 / 3 过滤一次；越界一律按普通卡）。
pub(super) fn premium_u8(premium: Option<i64>) -> u8 {
    premium.and_then(|p| u8::try_from(p).ok()).unwrap_or(0)
}

/// 空串的卡牌 id 不写 `data-card-id`（TS `if (opts.cardId)`）。
pub(super) fn card_id(id: &str) -> Option<String> {
    (!id.is_empty()).then(|| id.to_owned())
}

/// 宝石费用（`CardRowData.cost` 是 i32；卡库费用远小于 i32 上限）。
pub(super) fn cost_i32(cost: i64) -> i32 {
    i32::try_from(cost).unwrap_or(i32::MAX)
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

/// pct 格的悬停（TS `deckRowPct` 的 lines）：下一抽、2 / 3 抽内累计各一行，胜率行接在最后；全空时不挂。
///
/// TS 每次整建 / 原位 patch 都当场算 `pctTitle` 写进 DOM（不是悬停时才算），这里同样随行 Memo 算好；只是行 Memo 的输入收窄成
/// 本行的 `CardVM` + [`RowFlags`]，别处变了不重算（r15-ovl-perf-rows）。
fn pct_tip(tr: Tr, lang: &str, flags: &RowFlags, c: &CardVM) -> Option<String> {
    let mut lines = Vec::new();
    if let Some(odds) = &c.draw_odds {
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
    if let Some(meta) = &c.meta {
        lines.push(meta_line(tr, lang, flags.notes.as_ref(), meta));
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// 主列表各行共用的面板级输入：宿主 `DeckVM` 上行数据要读的三处（污染标记、概率列开关、胜率来源注记表）。主列表建一份，
/// 行 Memo 只在它或本行的 `CardVM` 变了时重算（r15-ovl-perf-rows：改前每行订阅整份 `deck`）。
#[derive(Clone, Debug, PartialEq, Default)]
pub(super) struct RowFlags {
    /// `DeckVM.modelTainted`（B2-16）：张数写上界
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

/// 主列表一行的渲染数据：行数据 + `.linked` 时根节点的悬停（TS `setTip(rowEl, t('overlay.linked'))`）。
#[derive(Clone, Debug, PartialEq, Default)]
pub(super) struct MainRowModel {
    pub data: CardRowData,
    pub linked_tip: Option<String>,
}

/// 主列表一行（TS `buildDeckBody` 的循环体 + `deckRowPct`）。概率列有无看宿主 `DeckVM.oddsColumn`：开着时每行都造
/// `.pct`（抽光 / 牌库空的行给空串、不写 0.0%），关着时整列不造。
pub(super) fn main_row(tr: Tr, lang: &str, flags: &RowFlags, c: &CardVM) -> MainRowModel {
    let tainted = flags.tainted;
    let linked_tip = (c.linked == Some(true)).then(|| tr.get("overlay.linked"));
    let pct = flags.odds.then(|| {
        c.draw_odds
            .as_ref()
            .map(|o| o.pct.clone())
            .unwrap_or_default()
    });
    let pct_title = pct.as_ref().and_then(|_| pct_tip(tr, lang, flags, c));
    MainRowModel {
        data: CardRowData {
            cost: cost_i32(c.cost),
            name: c.name.clone(),
            right: count_label(c.remaining, tainted),
            pct,
            pct_title,
            card_id: card_id(&c.card_id),
            rarity: c.rarity.clone(),
            depleted: c.depleted == Some(true),
            premium: premium_u8(c.premium),
            // 行级单句提示的原生 `title` 半边（#30；`data-tip` 半边经 RowExtra 透传）
            tip: linked_tip.clone(),
            ..CardRowData::default()
        },
        linked_tip,
    }
}

/// 备牌行（TS `buildDeckSideboards`：`×剩余`，抽光灰显看宿主 `CardVM.depleted`）。
pub(super) fn spare_row(c: &CardVM) -> CardRowData {
    CardRowData {
        cost: cost_i32(c.cost),
        name: c.name.clone(),
        right: times(c.remaining),
        card_id: card_id(&c.card_id),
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
        cost: cost_i32(c.cost),
        name: c.name.clone(),
        right: times(c.count),
        card_id: card_id(&c.card_id),
        ..CardRowData::default()
    }
}

/// 行根追加类（`.linked`：CSS 左缘 accent 线）。不走 `CardRowData.linked`——那条通道会在 marks 槽补 `i-link` 标记，
/// TS 卡组主列表的联动行只加类、不加标记（`deck.ts` 事后 `classList.add('linked')`）。
fn with_extra(base: &str, extra: &'static str) -> Cow<'static, str> {
    if base.is_empty() {
        Cow::Borrowed(extra)
    } else {
        Cow::Owned(format!("{base} {extra}"))
    }
}

/* ───────────────────────── 视图 ───────────────────────── */

fn main_row_view(m: MainRowModel) -> impl IntoView {
    let MainRowModel { data, linked_tip } = m;
    let mut style = overlay_row_style();
    if linked_tip.is_some() {
        style.extra_class = with_extra(&style.extra_class, "linked");
    }
    overlay_card_row(
        data,
        style,
        RowExtra {
            flag: ("data-deck-main", Some("1")),
            order: "0",
            tip: linked_tip,
            ..RowExtra::default()
        },
    )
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

/// 主列表一行：窄 Memo（本行的 `CardVM`，在借用上比较，别的行 / 别的区块变了不通知）→ 行级 Memo（只在本行的卡、
/// 面板级输入或语言变了时重拼，内容不变不通知）→ 原位重建（tachys 按值比较，只改变了的文本 / 属性）。
#[component]
fn MainRow(env: DeckEnv, flags: Memo<RowFlags>, src: usize) -> impl IntoView {
    let DeckEnv { ctx, live, .. } = env;
    let tr = ctx.tr;
    let card = follow_slice(env, move |d| d.cards.get(src));
    let row = follow(live, move || {
        ctx.frame.lang.with(|lang| {
            card.with(|c| flags.with(|f| c.as_ref().map(|c| main_row(tr, lang, f, c))))
        })
    });
    move || {
        // 订阅字典：CardRow 体内的品质名 / 卡名 tooltip 随换语言原位换新（组件体不跟踪信号）
        let _dict = tr.tracked();
        row.get().map(main_row_view)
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

/// 一组备牌：标题是折叠头（钥匙 `spare:<ownerCardId>`，该组还没有自己的键时落回基键 `spare`）。
#[component]
fn SpareBlock(env: DeckEnv, gi: usize, owner: String) -> impl IntoView {
    let DeckEnv { ctx, live, .. } = env;
    let tr = ctx.tr;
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
    let rows = view! {
        <For
            each={move || 0..shown_n.get()}
            key={|ri: &usize| *ri}
            children={move |ri: usize| view! { <SpareRow env=env gi=gi ri=ri/> }.into_any()}
        />
    };
    // `data-spare-key`：用例与工具面板「备牌」开关按它找组（TS `sep.dataset.spareKey = foldKey`）
    let spare_attr = fold_key.clone();
    view! {
        <div class="sideboard-block" style:order="2">
            <FoldHead key=fold_key class="sep sideboard-head" attr:data-spare-key=spare_attr>
                <span class="sep-label">{move || head.with(|h| h.0.clone())}</span>
                <span class="sep-count">{move || head.with(|h| h.1.clone())}</span>
            </FoldHead>
            {rows}
        </div>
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
        row.get().map(|data| {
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
/// 专家档有衍生或未知牌时出 `.sep` 标题。未知身份的牌两档都是一条「未知牌 ×N」裸行。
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

/// 「未知牌 ×N」行（TS `buildUnknownRow('row', count)`：无卡牌 id、不带悬停，宝石写「?」）。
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
            <div class="gem r-unknown">"?"</div>
            <div class="name">
                <span>{ctx.tr.t("deck.unknown")}</span>
            </div>
            <div class="cnt">{move || times(count.get())}</div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use hm_contract::deck_panel::{DrawOddsVM, DrawWithinVM};
    use hm_contract::types::UiText;

    use super::*;
    use crate::i18n::I18n;

    fn tr_with(pairs: &[(&str, &str)]) -> Tr {
        let tr = Tr::default();
        let dict: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        tr.set(I18n::new("zh-CN".to_owned(), dict));
        tr
    }

    fn zh() -> Tr {
        tr_with(&[
            ("overlay.drawNext", "下一抽"),
            ("overlay.drawWithin", "{n} 抽内"),
            ("overlay.linked", "卡组联动"),
            ("meta.wr", "胜率 {wr}%"),
            ("meta.sampleN", "样本 {n}"),
            ("meta.sampleTag", "（示例数据）"),
            ("meta.wrArenaLowSample", "胜率 —（竞技场样本不足）"),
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
        assert_eq!(row.data.pct.as_deref(), Some("66.7%"));
        assert_eq!(
            row.data.pct_title.as_deref(),
            Some("下一抽 66.7%\n2 抽内 100.0%\n3 抽内 100.0%")
        );
        assert!(!row.data.depleted);
        assert_eq!(row.data.card_id.as_deref(), Some("A"));
        assert_eq!(row.linked_tip, None);

        // 抽光：宿主不给概率、标灰显 → 列里留空串（不写 0.0%），没有悬停
        let mut b = card("B", "火球术", 0);
        b.depleted = Some(true);
        let row = main_row(tr, "zh-CN", &RowFlags::of(&deck), &b);
        assert_eq!(row.data.right, "×0");
        assert_eq!(row.data.pct.as_deref(), Some(""));
        assert_eq!(row.data.pct_title, None);
        assert!(row.data.depleted);

        // ⑤ 概率列关掉：整列不造
        let off = DeckVM::default();
        assert_eq!(
            main_row(tr, "zh-CN", &RowFlags::of(&off), &a).data.pct,
            None
        );
    }

    /// overlayDeckDom ⑧（B2-16）：污染后张数写上界、抽光写空串、不压暗（宿主不标 depleted）、无概率列。
    #[test]
    fn tainted_deck_uses_upper_bound_counts() {
        assert_eq!(count_label(2, true), "≤2");
        assert_eq!(count_label(0, true), "");
        assert_eq!(count_label(0, false), "×0");
        let deck = DeckVM {
            model_tainted: Some(true),
            ..DeckVM::default()
        };
        let row = main_row(zh(), "zh-CN", &RowFlags::of(&deck), &card("C", "炎爆术", 1));
        assert_eq!(row.data.right, "≤1");
        assert_eq!(row.data.pct, None);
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
        let row = main_row(tr, "zh-CN", &RowFlags::of(&deck), &c);
        assert_eq!(
            row.data.pct_title.as_deref(),
            Some("下一抽 10.0%\n胜率 58%\n（示例数据） · 样本 40")
        );
        // 竞技场表外：只有「胜率 —（竞技场样本不足）」，注记缺省时不出第二行
        c.meta = Some(CardMetaVM {
            line: UiText::key("meta.wrArenaLowSample"),
            note: None,
            sample_n: None,
        });
        c.draw_odds = None;
        let row = main_row(tr, "zh-CN", &RowFlags::of(&deck), &c);
        assert_eq!(row.data.pct.as_deref(), Some(""));
        assert_eq!(
            row.data.pct_title.as_deref(),
            Some("胜率 —（竞技场样本不足）")
        );
        // 注记种类在本帧注记表里缺：不出注记行（TS metaSampleSuffix 取不到来源时回空串）
        c.meta = Some(CardMetaVM {
            line: UiText::raw("胜率 50%"),
            note: Some(MetaNoteKind::Cloud),
            sample_n: None,
        });
        assert_eq!(
            main_row(tr, "zh-CN", &RowFlags::of(&deck), &c)
                .data
                .pct_title
                .as_deref(),
            Some("胜率 50%")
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
        assert_eq!(with_extra("", "linked"), "linked");
        assert_eq!(with_extra("x", "linked"), "x linked");
    }

    /// 源码锁（w4-parity-audit-b §8 R1）：主列表 / 备牌组 / 备牌行 / 衍生行都是带键 `<For>`，不再整段 `collect_view`。
    #[test]
    fn deck_lists_are_keyed_for() {
        let src = include_str!("rows.rs");
        for f in [
            "fn MainRows(",
            "fn Sideboards(",
            "fn SpareBlock(",
            "fn Gained(",
        ] {
            let body = src
                .split(f)
                .nth(1)
                .and_then(|b| b.split("\n}\n").next())
                .unwrap_or_default();
            assert!(body.contains("<For"), "{f}");
            assert!(!body.contains(concat!(".collect", "_view()")), "{f}");
        }
    }

    /// r15-ovl-perf-rows 源码锁：主列表 / 备牌 / 手牌行只订阅本行那一片（`follow_slice` 在借用上比较），不再每行
    /// `deck.with(|d| 整行重算)`——卡组里别处变了（手牌 / 已知牌 / 别的行）不重拼本行的卡名、概率悬停、胜率行。
    /// 已知牌行、衍生行不收窄（平时 0～2 行 / 只克隆两段字符串，不值一种新 Memo 值类型的单态化）。
    #[test]
    fn card_rows_follow_only_their_own_slice() {
        let files = [
            (
                include_str!("rows.rs"),
                ["fn MainRow(", "fn SpareRow("].as_slice(),
            ),
            (include_str!("hand.rs"), ["fn HandRow("].as_slice()),
        ];
        for (src, fns) in files {
            for f in fns {
                let body = src
                    .split(f)
                    .nth(1)
                    .and_then(|b| b.split("\n}\n").next())
                    .unwrap_or_default();
                assert!(body.contains("follow_slice(env, move |d|"), "{f}");
                assert!(!body.contains(concat!("frame.deck", ".with")), "{f}");
                assert!(!body.contains(concat!(".deck", "\n")), "{f}");
            }
        }
        // 面板级行输入整列一份：在主列表组件里建，不在每行里建
        let rows = include_str!("rows.rs");
        let main_rows = rows
            .split("fn MainRows(")
            .nth(1)
            .and_then(|b| b.split("\n}\n").next())
            .unwrap_or_default();
        assert!(main_rows.contains("RowFlags::of"));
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

    #[test]
    fn small_helpers() {
        assert_eq!(premium_u8(Some(2)), 2);
        assert_eq!(premium_u8(Some(-1)), 0);
        assert_eq!(premium_u8(Some(300)), 0);
        assert_eq!(premium_u8(None), 0);
        assert_eq!(card_id(""), None);
        assert_eq!(cost_i32(7), 7);
    }
}
