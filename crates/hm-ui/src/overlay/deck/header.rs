//! 卡组面板头部两行（`overlay.html` 的 `.panel-title-row` / `.panel-sub-row`；TS `deck.ts` `renderDeckPanel` 头部段与
//! `renderDeckRunes`、`ui.ts` `renderSubChips`）。
//!
//! 标题 / 职业点 / 职业色带 / DK 符文 / 副标题 chip 只在面板跟帧时更新（[`super::follow`]）；chip 放不下时按保留优先级
//! 从低到高摘掉（「先后手 > W-L > 格式 > 职业」）——这是只能前端做的排版：TS 逐个 `remove()` 再量 `scrollWidth`，这里
//! 先把全部 chip 画上，下一帧量一次各 chip 的盒宽与间距，按同一顺序推算要摘哪几枚（[`chips_to_drop`]，原生单测），
//! 再按结果重画一次——不在 DOM 上试删，矩形上报的 MutationObserver 不会多看到一轮增删。
//!
//! 量宽一律用布局像素（`offsetLeft` / `offsetWidth`，与 `scrollWidth` / `clientWidth` 同一单位）：全屏层面板根有
//! `transform: scale(..)`，`getBoundingClientRect` 是缩放后的屏上像素，混算会在 scale ≠ 1 时少删 / 多删
//! （w4-parity-audit-b #10）。量在落位引擎写好面板宽之后（同一帧里先排落位轮次、再排量宽，#11）。

use std::cell::RefCell;

use hm_contract::types::{CoinPlay, DeckRunes};
use leptos::prelude::*;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use super::super::ctx::{use_overlay, PanelName};
use super::super::hud::{HeroHpPills, Side};
use super::super::layout::{on_frame, request_refit, track_settled, use_viewport};
use super::super::tools::PanelTools;
use super::{follow, DeckEnv};
use crate::i18n::Tr;
use crate::overlay::frame::{OvlDeck as DeckVM, OvlGame as GameVM};
use crate::pages::t_or;

thread_local! {
    /// `#deck-sub` 的实际宽度（取整 px，[`observe_sub_width`] 的 ResizeObserver 写入）。同对手副标题（44217760）：只跟
    /// 「卡组面板尺寸」设置时量在新宽落位之前，拉宽后摘掉的 chip 补不回来（NEW-GW-02，A10-W-14 280 → 420）。
    static SUB_WIDTH: ArcRwSignal<i32> = ArcRwSignal::new(0);
    static SUB_RO: RefCell<Option<web_sys::ResizeObserver>> = const { RefCell::new(None) };
}

/// 观察 `#deck-sub` 的宽度：宽度真变了才写 [`SUB_WIDTH`]（`.panel-sub` 宽由所在行定、与 chip 无关，重删不会自激）。
/// 观察器全页一个；头部重挂时先断开旧节点再观察新节点。没有 ResizeObserver 时退回只跟设置 / 视口。
fn observe_sub_width(host: &web_sys::Element) {
    SUB_RO.with_borrow_mut(|ro| {
        if ro.is_none() {
            let cb = Closure::<dyn FnMut(JsValue)>::new(|_: JsValue| {
                let w = document()
                    .get_element_by_id("deck-sub")
                    .map_or(0, |e| e.client_width());
                SUB_WIDTH.with(|s| {
                    if s.get_untracked() != w {
                        s.set(w);
                    }
                });
            });
            *ro = web_sys::ResizeObserver::new(cb.as_ref().unchecked_ref()).ok();
            // 观察器与回调与页面同寿
            cb.forget();
        }
        if let Some(ro) = ro.as_ref() {
            ro.disconnect();
            ro.observe(host);
        }
    });
}

/// 头部的一次渲染结果（标题行 + 符文；chip 另有 Memo，变了要重新量宽）。
#[derive(Clone, Debug, PartialEq, Default)]
pub(super) struct HeaderModel {
    /// `#deck-title`
    pub title: String,
    /// 面板根与职业点的 `data-klass`（无职业写空串，同 TS `game.myClass ?? ''`）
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

/// 副标题的一枚 chip（TS `ui.ts` 的 `SubChip`：卡组面板 职业 1 < 格式 2 < W-L 3 < 先后手 4）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SubChip {
    pub text: String,
    pub prio: u8,
}

/// chip 删减结果：针对哪一组 chip 量的、逐枚是否摘掉（chip 内容一变就作废，回到全画）。
#[derive(Clone, Debug, PartialEq, Default)]
struct ChipCut {
    chips: Vec<SubChip>,
    drop: Vec<bool>,
}

/// 本轮实际画的 chip：删减结果还对得上这组 chip，就摘掉标了 `drop` 的那几枚、其余原样按序；chip 内容变了（删减作废）
/// 就全画。
fn shown_chips(all: Vec<SubChip>, cut: &ChipCut) -> Vec<SubChip> {
    let mask = (cut.chips == all).then_some(cut.drop.as_slice());
    all.into_iter()
        .enumerate()
        .filter(|(i, _)| !mask.is_some_and(|d| d.get(*i).copied().unwrap_or(false)))
        .map(|(_, chip)| chip)
        .collect()
}

/// 副标题 `<For>` 的键（审计 b §8 R4）：（档位, 文案）。删减 / 复原时其余 chip 键不变、节点不动；文案变了的那枚换新键。
fn chip_key(c: &SubChip) -> (u8, String) {
    (c.prio, c.text.clone())
}

/// #11：先排落位轮次（`refit`）、再登记量宽（`measure`）。`on_frame` 按登记先后执行（layout.rs
/// `frame_jobs_share_one_animation_frame`），落位排在量宽之前，量到的是本帧写好的面板宽，不是旧宽。
fn refit_then(refit: impl FnOnce(), measure: impl FnOnce()) {
    refit();
    measure();
}

/// 卡组名展示（TS `displayDeckName(deck?.name, game.gameType, t('overlay.myDeck'))`）：有字用原名（去首尾空白）；
/// 竞技场局（宿主 `GameVM.isArena`）无名时用模式名 `gt.<gameType>`（缺译回原文）；否则「我的卡组」。
/// 主窗 `pages::deck` 有同口径的一份私有函数，悬浮层包不链主窗页面，故在此另写（报告已列）。
fn display_deck_name(tr: Tr, name: &str, game_type: Option<&str>, is_arena: bool) -> String {
    let trimmed = name.trim();
    if !trimmed.is_empty() {
        return trimmed.to_owned();
    }
    let arena = is_arena
        .then(|| tr.enum_or_empty("gt", game_type))
        .filter(|label| !label.is_empty());
    arena.unwrap_or_else(|| tr.get("overlay.myDeck"))
}

/// JS `String(n)`（W-7：不链 Rust 浮点格式化）：整数直接按整数写；非整数交给 JS `Number#toString`（全 crate 同一份
/// [`crate::pages::js_num`]）。`DeckRecord.rate` 是宿主 `round(w / decided * 100)`，恒为整数。
fn js_number(n: f64) -> String {
    crate::pages::js_num(n)
}

fn non_empty(s: Option<&str>) -> Option<&str> {
    s.filter(|v| !v.is_empty())
}

/// 头部两行的内容（TS `renderDeckPanel` 整建分支的头部段 + `renderDeckRunes`）。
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

/// `renderDeckRunes`：三系色块（血 / 霜 / 邪，各带数量）；全为 0 时不画（宿主本就不给）。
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

/// v2.2 副标题顺序：职业（标题没有时）、格式、先后手、本机战绩；保留优先级不变。
fn sub_chips(tr: Tr, deck: Option<&DeckVM>, game: Option<&GameVM>) -> Vec<SubChip> {
    let mut chips = Vec::with_capacity(4);
    if let Some(c) = game.and_then(|g| non_empty(g.my_class.as_deref())) {
        let label = tr.enum_or_empty("class", Some(c));
        if !deck.is_some_and(|d| !label.is_empty() && d.name.contains(&label)) {
            chips.push(SubChip {
                text: label,
                prio: 1,
            });
        }
    }
    if let Some(f) = game.and_then(|g| non_empty(g.format_type.as_deref())) {
        chips.push(SubChip {
            text: tr.enum_or_empty("ft", Some(f)),
            prio: 2,
        });
    }
    match game.and_then(|g| g.coin_play) {
        Some(CoinPlay::Play) => chips.push(SubChip {
            text: tr.get("overlay.goesFirst"),
            prio: 4,
        }),
        Some(CoinPlay::Coin) => chips.push(SubChip {
            text: tr.get("overlay.goesSecond"),
            prio: 4,
        }),
        None => {}
    }
    if let Some(r) = deck.and_then(|d| d.record.as_ref()) {
        let (w, l, rate) = (r.w.to_string(), r.l.to_string(), js_number(r.rate));
        chips.push(SubChip {
            text: tr.fmt(
                "decklib.record",
                &[
                    ("w", w.as_str()),
                    ("l", l.as_str()),
                    ("rate", rate.as_str()),
                ],
            ),
            prio: 3,
        });
    }
    chips.retain(|c| !c.text.is_empty());
    chips
}

/// TS `renderSubChips` 的溢出删减，按实测盒宽推算：`prios` / `widths` 按 DOM 顺序，`gap` 为 flex 间距，
/// `scroll_w` / `client_w` 是全画时宿主的 `scrollWidth` / `clientWidth`。按保留优先级从低到高（同档按 DOM 序）逐枚摘，
/// 每摘一枚内容宽少「盒宽 + 一个间距」（摘到只剩最后一枚时没有间距可少），直到放得下。`client_w` 为 0（面板隐藏、
/// 量不到宽度）时全留，交给 CSS 裁切（同 TS `if (!host.clientWidth) return`）。
pub(super) fn chips_to_drop(
    prios: &[u8],
    widths: &[f64],
    gap: f64,
    scroll_w: f64,
    client_w: f64,
) -> Vec<bool> {
    let n = prios.len().min(widths.len());
    let mut drop = vec![false; n];
    if client_w <= 0.0 {
        return drop;
    }
    // 插入排序（插到同档最后一枚之后 = 稳定）：至多四枚 chip，不链标准库稳定排序的整套单态化（r15 s3，体积约 −2.8 KB）
    let mut order: Vec<usize> = Vec::with_capacity(n);
    for i in 0..n {
        let at = order.partition_point(|&j| prios[j] <= prios[i]);
        order.insert(at, i);
    }
    let mut content = scroll_w;
    let mut left = n;
    for i in order {
        if content <= client_w {
            break;
        }
        drop[i] = true;
        left -= 1;
        content -= widths[i] + if left > 0 { gap } else { 0.0 };
    }
    drop
}

/// chip 的布局盒（`(offsetLeft, offsetWidth)`，按 DOM 序）→ 逐枚宽与 flex 间距（前两枚：后一枚左缘 − 前一枚右缘）。
/// 全是布局像素，与宿主的 `scrollWidth` / `clientWidth` 同一单位，面板根的 `transform: scale` 不进来。
pub(super) fn chip_metrics(boxes: &[(i32, i32)]) -> (Vec<f64>, f64) {
    let gap = match boxes {
        [a, b, ..] => f64::from(b.0 - (a.0 + a.1)).max(0.0),
        _ => 0.0,
    };
    (boxes.iter().map(|&(_, w)| f64::from(w)).collect(), gap)
}

/// 量 `#deck-sub` 里全画的 chip：布局盒（`offsetLeft` / `offsetWidth`）与宿主滚动宽 / 可视宽（`scrollWidth` /
/// `clientWidth`），强制一次布局，与 TS 同步测量同价。节点数与 chip 数对不上（还没画完）时不删。
fn measure_cut(host: &web_sys::Element, chips: &[SubChip]) -> Option<Vec<bool>> {
    let client_w = host.client_width();
    if client_w <= 0 {
        return None;
    }
    let mut boxes = Vec::with_capacity(chips.len());
    let mut el = host.first_element_child();
    while let Some(chip) = el {
        let html = chip.dyn_ref::<web_sys::HtmlElement>()?;
        boxes.push((html.offset_left(), html.offset_width()));
        el = chip.next_element_sibling();
    }
    if boxes.len() != chips.len() {
        return None;
    }
    let (widths, gap) = chip_metrics(&boxes);
    let prios: Vec<u8> = chips.iter().map(|c| c.prio).collect();
    Some(chips_to_drop(
        &prios,
        &widths,
        gap,
        f64::from(host.scroll_width()),
        f64::from(client_w),
    ))
}

/// 头部 Memo（面板跟帧时更新；从未跟帧时 `None` = 节点保持 `overlay.html` 的空壳，不写 `data-klass`）。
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

/// `.panel-title-row`：职业点、标题、锁 / 解锁角标（行为由 w4-tools 的全局委托接）、我方血量胶囊（w4-opp-b）。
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
            <button
                type="button"
                class="lock-badge"
                data-bound="1"
                data-i18n-tip="overlay.lockBadge.tip"
                data-i18n-aria="overlay.lockBadge.aria"
                data-tip=tr.t("overlay.lockBadge.tip")
                aria-label=tr.t("overlay.lockBadge.aria")
            >
                <svg class="ic xs" aria-hidden="true">
                    <use href="#i-lock"></use>
                </svg>
            </button>
            <span
                class="unlock-badge"
                data-i18n-tip="overlay.unlockedTip"
                data-tip=tr.t("overlay.unlockedTip")
                aria-hidden="true"
            >
                <svg class="ic xs" aria-hidden="true">
                    <use href="#i-unlock"></use>
                </svg>
            </span>
            <span class="hud-pills panel-hp" id="deck-hp">
                <HeroHpPills side=Side::Mine/>
            </span>
        </div>
    }
}

/// `.panel-sub-row`：DK 符文、副标题 chip（溢出删减）、工具条（w4-tools，末尾）。
#[component]
pub(super) fn DeckSubRow(env: DeckEnv, header: Memo<Option<HeaderModel>>) -> impl IntoView {
    let DeckEnv { ctx, live, .. } = env;
    let tr = ctx.tr;
    let chips = follow(live, move || {
        ctx.frame.deck.with(|d| {
            ctx.frame
                .game
                .with(|g| sub_chips(tr, d.as_ref(), g.as_ref()))
        })
    });
    let cut = RwSignal::new(ChipCut::default());
    let sub = NodeRef::<leptos::html::Span>::new();
    let viewport = use_viewport();
    let size = Memo::new(move |_| {
        ctx.frame
            .settings
            .with(|s| s.as_ref().map(|s| s.overlay_size_deck.clone()))
    });
    let sub_width = SUB_WIDTH.with(Clone::clone);
    Effect::new(move |_| {
        if let Some(host) = sub.get() {
            observe_sub_width(&host);
        }
    });

    // chip 变了 / 面板宽度、缩放、客户区变了 / 面板重新跟帧：先回到全画，下一帧量一次再删（TS 每次整建都重删一遍）
    Effect::new(move |_| {
        let all = chips.get();
        crate::state::track_value(&viewport);
        crate::state::track_value(&size);
        // 宿主实际宽度变了（新宽已落位）再重删一次：拉宽后补回先前摘掉的 chip（源信号，直接 track）
        sub_width.track();
        // 样式环境换代后重量一次（样式表落定前量的是 UA 缺省样式，r15 ②；换语言 / 强制配色开关同理，`layout::restyle`）
        track_settled();
        if !live.get() {
            return;
        }
        if cut.with_untracked(|c| !c.chips.is_empty()) {
            cut.set(ChipCut::default());
        }
        if all.is_empty() {
            return;
        }
        // 先排落位轮次、再排量宽（#11）：`on_frame` 按登记先后执行，落位引擎（w4-frame `run_pass`）本帧若还没排，
        // `request_refit` 现在排上、排在量宽之前；已排的本就更早——量到的是本帧写好的面板宽，不是旧宽
        refit_then(
            || request_refit(PanelName::Deck),
            move || {
                on_frame(move || {
                    // 组件在这一帧之前被卸下：NodeRef 已销毁，不量（`try_*` 不 panic）
                    let Some(host) = sub.try_get_untracked().flatten() else {
                        return;
                    };
                    let Some(mask) = measure_cut(&host, &all) else {
                        return;
                    };
                    if mask.iter().any(|d| *d) {
                        cut.set(ChipCut {
                            chips: all,
                            drop: mask,
                        });
                    }
                });
            },
        );
    });

    // 以（档位, 文案）为键的 `<For>`（审计 b §8 R4）：量完删减只卸被摘的那几枚，回到全画只插回它们，其余 chip 节点不动
    // （原写法删减 / 复原都整组重建一遍）；文案变了的那枚换新节点
    let shown = move || {
        let all = chips.get();
        cut.with(|c| shown_chips(all, c))
    };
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
            <span class="panel-sub" id="deck-sub" node_ref=sub>
                <For
                    each=shown
                    key=chip_key
                    children={|SubChip { text, prio }: SubChip| {
                        view! { <span class="sub-chip" data-prio=prio.to_string()>{text}</span> }.into_any()
                    }}
                />
            </span>
            <PanelTools panel=PanelName::Deck/>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use hm_contract::types::DeckRecord;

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

    /// overlayR5Units / ui.ts `renderSubChips`：放不下时先摘职业（1）再摘格式（2），先后手（4）留到最后。
    #[test]
    fn chips_drop_lowest_priority_first_until_they_fit() {
        // DOM 序：职业 1、格式 2、W-L 3、先后手 4；各 40px、间距 4：内容 4×40 + 3×4 = 172
        let prios = [1, 2, 3, 4];
        let widths = [40.0, 40.0, 40.0, 40.0];
        assert_eq!(
            chips_to_drop(&prios, &widths, 4.0, 172.0, 200.0),
            [false; 4],
            "放得下全留"
        );
        // 可视 130：摘职业 → 128 ≤ 130
        assert_eq!(
            chips_to_drop(&prios, &widths, 4.0, 172.0, 130.0),
            [true, false, false, false]
        );
        // 可视 80：摘职业、格式 → 84 > 80 再摘 W-L → 40
        assert_eq!(
            chips_to_drop(&prios, &widths, 4.0, 172.0, 80.0),
            [true, true, true, false]
        );
        // 可视 10：全摘（最后一枚没有间距可少）
        assert_eq!(chips_to_drop(&prios, &widths, 4.0, 172.0, 10.0), [true; 4]);
        // 量不到宽度（面板隐藏）：全留，交给 CSS
        assert_eq!(chips_to_drop(&prios, &widths, 4.0, 172.0, 0.0), [false; 4]);
        // 优先级不按 DOM 序时按优先级摘（对手面板的 chip 序与删除序不同）
        assert_eq!(
            chips_to_drop(&[4, 3, 1, 2], &widths, 4.0, 172.0, 130.0),
            [false, false, true, false]
        );
        // 同档按 DOM 先后摘（稳定）：可视 130 只摘一枚，摘的是同为 1 档里靠前的那枚
        assert_eq!(
            chips_to_drop(&[2, 1, 3, 1], &widths, 4.0, 172.0, 130.0),
            [false, true, false, false]
        );
        assert_eq!(
            chips_to_drop(&[2, 1, 3, 1], &widths, 4.0, 172.0, 80.0),
            [true, true, false, true]
        );
    }

    /// w4-parity-audit-b #10（P2-1）：面板根 `transform: scale(s)` 下，chip 量布局像素（offsetLeft / offsetWidth）后与
    /// TS 逐枚 `remove()` 比 `scrollWidth ≤ clientWidth`（同一单位）摘同样几枚；换成屏上像素（getBoundingClientRect，
    /// 已乘 s）与布局像素的 scrollWidth / clientWidth 混算，s = 1.33 少删、s = 0.75 多删。
    #[test]
    fn chip_cut_uses_layout_pixels_under_panel_scale() {
        // 布局像素：四枚各 40、间距 4、自 0 起排；可视 120（TS：172 → 摘职业 128 > 120 → 摘格式 84，摘两枚）
        let boxes = [(0, 40), (44, 40), (88, 40), (132, 40)];
        assert_eq!(chip_metrics(&boxes), (vec![40.0; 4], 4.0));
        let (widths, gap) = chip_metrics(&boxes);
        let prios = [1, 2, 3, 4];
        // 可视 120：TS 172 → 摘职业 128 > 120 → 摘格式 84，摘两枚；可视 130：摘职业 128 ≤ 130，摘一枚
        for (client, ts) in [
            (120.0, [true, true, false, false]),
            (130.0, [true, false, false, false]),
        ] {
            assert_eq!(chips_to_drop(&prios, &widths, gap, 172.0, client), ts);
        }
        // 布局盒与缩放无关：任何 s 下都同 TS。屏上盒乘了 s，混算就偏：1.33 少删（末枚被裁）、0.75 多删
        for (scale, client, wrong) in [
            (1.33, 120.0, [true, false, false, false]),
            (0.75, 130.0, [true, true, false, false]),
        ] {
            let screen: Vec<f64> = widths.iter().map(|w| w * scale).collect();
            assert_eq!(
                chips_to_drop(&prios, &screen, gap * scale, 172.0, client),
                wrong,
                "scale {scale} 屏上像素混算的旧口径"
            );
        }
        // 一枚：没有间距
        assert_eq!(chip_metrics(&[(3, 50)]), (vec![50.0], 0.0));
        assert_eq!(chip_metrics(&[]), (Vec::new(), 0.0));
        // 换行 / 重叠（后一枚左缘在前一枚右缘之前）：间距按 0
        assert_eq!(chip_metrics(&[(0, 40), (10, 40)]), (vec![40.0, 40.0], 0.0));
    }

    /// #11：量宽登记在落位之后（`on_frame` 按登记先后执行，由 layout.rs `frame_jobs_share_one_animation_frame` 锁）。
    /// 量宽读 offsetLeft / offsetWidth（i32 布局盒，不受面板 transform 缩放影响）由 `chip_metrics` 的入参类型与
    /// `chip_cut_uses_layout_pixels_under_panel_scale` 锁。
    #[test]
    fn chip_measure_runs_after_the_layout_pass() {
        let order = std::cell::RefCell::new(Vec::new());
        refit_then(
            || order.borrow_mut().push("落位"),
            || order.borrow_mut().push("量宽"),
        );
        assert_eq!(order.into_inner(), ["落位", "量宽"]);
    }

    /// 审计 b §8 R4：副标题删减 / 复原只增删被摘的那几枚——量完后其余 chip 原样按序、键不变（`<For>` 不动它们的节点）；
    /// chip 内容一变删减作废、全画；文案变了的那枚换新键。
    #[test]
    fn sub_chips_cut_keeps_the_rest_and_expires_with_content() {
        let chip = |prio: u8, text: &str| SubChip {
            text: text.to_owned(),
            prio,
        };
        let all = vec![
            chip(1, "法师"),
            chip(2, "标准"),
            chip(3, "5-3（63%）"),
            chip(4, "先手"),
        ];
        let cut = ChipCut {
            chips: all.clone(),
            drop: vec![false, true, false, true],
        };
        let shown = shown_chips(all.clone(), &cut);
        assert_eq!(shown, [all[0].clone(), all[2].clone()]);
        let keys = |v: &[SubChip]| v.iter().map(chip_key).collect::<Vec<_>>();
        assert_eq!(
            keys(&shown),
            [chip_key(&all[0]), chip_key(&all[2])],
            "留下的键与全画时相同"
        );
        // 没量过 / 删减后复原：全画
        assert_eq!(shown_chips(all.clone(), &ChipCut::default()), all);
        // chip 内容变了：旧删减作废、全画；变了的那枚换新键，其余键不变
        let mut changed = all.clone();
        changed[2].text = "6-3（67%）".to_owned();
        assert_eq!(shown_chips(changed.clone(), &cut), changed);
        assert_ne!(chip_key(&changed[2]), chip_key(&all[2]));
        assert_eq!(chip_key(&changed[0]), chip_key(&all[0]));
        // 掩码比 chip 短（不该出现）：缺的按不摘
        let short = ChipCut {
            chips: all.clone(),
            drop: vec![true],
        };
        assert_eq!(shown_chips(all.clone(), &short), &all[1..]);
    }

    /// deck.ts 的 subChips：职业 / 格式走枚举翻译，战绩走 `decklib.record`，先后手两档；空文案不出。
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
                rate_tone: None,
            }),
            ..DeckVM::default()
        };
        let chips = sub_chips(tr, Some(&deck), Some(&game));
        let got: Vec<(&str, u8)> = chips.iter().map(|c| (c.text.as_str(), c.prio)).collect();
        assert_eq!(
            got,
            [("法师", 1), ("标准", 2), ("后手", 4), ("5-3（63%）", 3)]
        );
        // 缺译回原文（tEnumOr），没有对局信息时一枚都不出
        let raw = sub_chips(
            tr,
            None,
            Some(&GameVM {
                my_class: Some("DRUID".to_owned()),
                coin_play: Some(CoinPlay::Play),
                ..GameVM::default()
            }),
        );
        assert_eq!(raw[0].text, "DRUID");
        assert_eq!(raw[1].text, "先手");
        assert!(sub_chips(tr, None, None).is_empty());
    }

    #[test]
    fn header_title_class_and_runes() {
        let tr = tr_with(&[
            ("overlay.myDeck", "我的卡组"),
            ("gt.GT_ARENA", "竞技场"),
            ("class.DEATHKNIGHT", "死亡骑士"),
            ("deck.runes", "符文"),
        ]);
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
