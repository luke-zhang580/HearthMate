//! O-04 留牌贴牌舞台 `#mulligan-stage`（TS `overlayConstructed/mulligan.ts`）。
//!
//! 门与内容全是宿主的：`OverlayVM.panels.mulliganStage`（调度期且去掉幸运币后有 3–4 张）+ `OverlayVM.mulligan`
//! （逐格徽章文案 / 色阶 / 可信 / 低样本 / 数值 / 样本量，`hm_core::overlay_stage`）。这里只把 VM 映射成 TS
//! `renderMulliganOnCards` 写出的 DOM（类名 / 文本），外加舞台几何（与竞技场三选一舞台同一套 1.4H × H，
//! `overlay::geometry::arena_draft_stage_*`）与格内字号倍率 `--mulligan-font-scale`（IR2-F-18）。
//!
//! 更新：格列表是按下标的带键 `<For>`（格数 ±1 只增删那一格，不整列重建）+ 格级 Memo（按下标取本格 VM 渲染出的文本 /
//! 类名），格内容没变就不碰 DOM（TS 的 `contentFp` 指纹早退在细粒度信号下就是 Memo 的相等比较）。

use hm_contract::overlay_stage::{MulliganStageCardVM, MulliganStageVM};
use hm_contract::types::MulliganAdvice;
use leptos::prelude::*;

use super::{install_stage_style, stage_pos, sticky, StageStyle, STAGE_MARGIN};
use crate::i18n::Tr;
use crate::overlay::ctx::{use_overlay, OverlayCtx};
use crate::overlay::drag::{bind_stage_drag, StageKey};
use crate::overlay::geometry::{
    arena_draft_stage_pos, arena_draft_stage_rect, overlay_stage_scale,
};
use crate::overlay::layout::{use_viewport, Viewport};
use crate::ui_text;

/// 留牌舞台的内容（门开着才有）：独立面板窗里恒 `None`（TS `ui.soloPanel` 早退收起）。
fn stage_vm(ctx: OverlayCtx) -> Memo<Option<MulliganStageVM>> {
    let solo = ctx.solo.is_some();
    Memo::new(move |_| {
        if solo {
            return None;
        }
        ctx.frame.overlay.with(|o| {
            o.as_ref()
                .filter(|o| o.panels.mulligan_stage)
                .and_then(|o| o.mulligan.clone())
        })
    })
}

/// 舞台几何 + 格内字号倍率（TS `layoutMulliganStage` + `--mulligan-font-scale`）。位置先过待回显（[`stage_pos`]：
/// 松手到回显之前用提交值，宿主拒写超时后回到设置值）。首帧前没有设置时 `None`。
fn stage_style(ctx: OverlayCtx, vp: Viewport, el: &web_sys::Element) -> Option<StageStyle> {
    let (saved, font_scale) = ctx.frame.settings.with(|s| {
        s.as_ref().map(|s| {
            // 格内字号 = 字号倍率 × 悬浮层大小（IR2-F-18）；舞台几何仍按 vh 对位游戏换牌卡
            (
                s.overlay_pos_mulligan.clone(),
                overlay_stage_scale(s.overlay_font_scale, s.overlay_scale),
            )
        })
    })?;
    let rect = arena_draft_stage_rect(vp.w, vp.h);
    let saved = stage_pos(el, saved);
    let pos = arena_draft_stage_pos(Some(&saved), &rect, vp.w, vp.h, STAGE_MARGIN);
    Some(StageStyle::new(
        "--mulligan-font-scale",
        font_scale,
        true,
        &rect,
        pos,
    ))
}

/// `#mulligan-stage`：舞台 + 左上角拖柄 + `#mulligan-options` 评分格。DOM 同 `overlay.html` 2390–2405 行与 TS
/// `renderMulliganOnCards`。
#[component]
pub(crate) fn MulliganStage() -> AnyView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let vm = stage_vm(ctx);
    let shown = Memo::new(move |_| vm.with(Option::is_some));
    // 整排没有留牌率（真机缺陷 #9）：收起四格占位，改出原因胶囊（复用竞技场舞台的 `.arena-draft-miss`）
    let miss = Memo::new(move |_| {
        ctx.frame.lang.with(|lang| {
            vm.with(|v| {
                v.as_ref()
                    .and_then(|v| v.miss.as_ref())
                    .map(|t| ui_text::render(tr, t, lang))
            })
        })
    });
    let count = Memo::new(move |_| {
        vm.with(|v| {
            v.as_ref()
                .filter(|v| v.miss.is_none())
                .map_or(0, |v| v.cards.len())
        })
    });
    // `data-count` 只在建格子时写（TS `options.dataset.count`），收起后原样留着
    let count_attr = Memo::new(move |prev: Option<&Option<String>>| {
        sticky(shown.get(), prev, || Some(count.get().to_string()))
    });
    let vp = use_viewport();
    let stage_ref = NodeRef::<leptos::html::Div>::new();
    let handle_ref = NodeRef::<leptos::html::Div>::new();
    install_stage_style(stage_ref, shown, move |el| stage_style(ctx, vp.get(), el));
    // 独立面板窗用标题栏拖窗口本身，舞台不绑拖拽（TS `bindDrag` 早退）
    if ctx.solo.is_none() {
        bind_stage_drag(StageKey::Mulligan, stage_ref, handle_ref);
    }

    view! {
        <div
            id="mulligan-stage"
            class="mulligan-stage"
            class:hidden=move || !shown.get()
            aria-hidden=move || if shown.get() { "false" } else { "true" }
            node_ref=stage_ref
        >
            <div
                class="mulligan-handle"
                id="mulligan-handle"
                role="button"
                data-i18n-aria="a11y.dragMulliganScores"
                aria-label=tr.t("a11y.dragMulliganScores")
                node_ref=handle_ref
            >
                <svg class="ic xs" aria-hidden="true">
                    <use href="#i-drag"></use>
                </svg>
                <span class="handle-label" data-i18n="overlay.handleLabel.mulligan" aria-hidden="true">
                    {tr.t("overlay.handleLabel.mulligan")}
                </span>
            </div>
            <div id="mulligan-options" class="mulligan-options" data-count=move || count_attr.get()>
                <For
                    each={move || 0..count.get()}
                    key={|i: &usize| *i}
                    children={move |i: usize| mull_cell(vm, i).into_any()}
                />
                {move || miss.get().map(super::miss_chip)}
            </div>
        </div>
    }
    .into_any()
}

/* ───────────────────────── 评分格 ───────────────────────── */

/// 一格渲染出的全部文本 / 类名（格级 Memo 的值：相等就不碰 DOM）。
#[derive(Clone, Debug, PartialEq)]
struct CellData {
    /// `mulligan-card-widget` + `mull-offer-best` / `mull-offer-low-data`
    class: String,
    /// 协同高亮锚点（`#mulligan-options` 登记在 `OVERLAY_HOVER_CONTAINERS`）
    card_id: String,
    /// `data-tip` / `title`（TS `setTip`）
    tip: Option<String>,
    /// `mulligan-card-badge mull-adv-*`（+ `mull-adv-sample`）
    badge_class: String,
    show_badge: bool,
    /// 徽章前挂 ○（低样本的 sample 形状通道，§4.2）
    sample_shape: bool,
    advice_shape: Option<&'static str>,
    badge_text: String,
    /// 头行：`Some` = 出头行（有一格有样本量就每格都出）；文本为空 = 本格没有样本量
    head: Option<String>,
    keep_label: String,
    keep_class: &'static str,
    keep_text: String,
    wr_label: String,
    wr_class: &'static str,
    wr_text: String,
}

/// 可信时的留牌色阶（不可信 / 无数据时 `None`）：徽章色、推荐标记与留牌率格的正负色都按它。
fn advice_tone(c: &MulliganStageCardVM) -> Option<MulliganAdvice> {
    c.tone.filter(|_| c.trusted)
}

/// 徽章色类（TS `advCls`）：无数据与不可信都是 `mull-adv-none`。
const fn adv_class(tone: Option<MulliganAdvice>) -> &'static str {
    match tone {
        Some(MulliganAdvice::Keep) => "mull-adv-keep",
        Some(MulliganAdvice::Swap) => "mull-adv-swap",
        Some(MulliganAdvice::Mid) => "mull-adv-mid",
        None => "mull-adv-none",
    }
}

/// 留牌率格的值类（TS `advice.keepPct ? keepValueClass(advCls) : 'is-empty'`）。
const fn keep_value_class(has_keep: bool, tone: Option<MulliganAdvice>) -> &'static str {
    if !has_keep {
        return "value is-empty";
    }
    match tone {
        Some(MulliganAdvice::Keep) => "value impact-pos",
        Some(MulliganAdvice::Swap) => "value impact-neg",
        Some(MulliganAdvice::Mid) => "value",
        None => "value is-empty",
    }
}

/// 格根类：可信且建议留 → `mull-offer-best`；不可信（含无数据）→ `mull-offer-low-data`（TS `recommended` / `lowData`）。
fn widget_class(c: &MulliganStageCardVM) -> String {
    let mut class = String::from("mulligan-card-widget");
    if advice_tone(c) == Some(MulliganAdvice::Keep) {
        class.push_str(" mull-offer-best");
    }
    if !c.trusted {
        class.push_str(" mull-offer-low-data");
    }
    class
}

/// 格的悬停提示（TS `[c.name || c.cardId, advice.keepTitle].filter(Boolean).join(' · ')`）：宿主整段给好
/// （`MulliganStageCardVM.tip`：卡名，有留牌率时再接「留牌率 / 留牌胜率 + 来源 / 切片注记 · 样本 N」），这里只取词。
fn cell_tip(tr: Tr, lang: &str, c: &MulliganStageCardVM) -> Option<String> {
    c.tip
        .as_ref()
        .map(|t| ui_text::render(tr, t, lang))
        .filter(|s| !s.is_empty())
}

fn cell_data(tr: Tr, lang: &str, c: &MulliganStageCardVM, with_head: bool) -> CellData {
    let tone = advice_tone(c);
    let adv = adv_class(tone);
    let badge_class = if c.low_sample {
        format!("mulligan-card-badge {adv} mull-adv-sample")
    } else {
        format!("mulligan-card-badge {adv}")
    };
    CellData {
        class: widget_class(c),
        card_id: c.card_id.clone(),
        tip: cell_tip(tr, lang, c),
        badge_class,
        show_badge: c.advice.key.as_deref() != Some("overlay.mullAggregate"),
        sample_shape: c.low_sample || tone == Some(MulliganAdvice::Mid),
        advice_shape: match tone {
            Some(MulliganAdvice::Keep) => Some("shape good"),
            Some(MulliganAdvice::Swap) => Some("shape bad"),
            _ => None,
        },
        badge_text: ui_text::render(tr, &c.advice, lang),
        head: with_head.then(|| {
            c.sample
                .as_ref()
                .map(|s| ui_text::render(tr, s, lang))
                .unwrap_or_default()
        }),
        keep_label: tr.get("overlay.mullKeepLabel"),
        keep_class: keep_value_class(c.keep_pct.is_some(), tone),
        keep_text: ui_text::render(tr, &c.keep_text, lang),
        wr_label: tr.get("overlay.mullWrLabel"),
        wr_class: if c.keep_wr.is_some() {
            "value"
        } else {
            "value is-empty"
        },
        wr_text: ui_text::render(tr, &c.wr_text, lang),
    }
}

/// 第 `ix` 格：格级 Memo 按下标取本格 VM，渲染结果没变就不重建。
fn mull_cell(vm: Memo<Option<MulliganStageVM>>, ix: usize) -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let cell = Memo::new(move |_| {
        ctx.frame.lang.with(|lang| {
            vm.with(|v| {
                v.as_ref()
                    .and_then(|v| v.cards.get(ix).map(|c| cell_data(tr, lang, c, v.with_head)))
            })
        })
    });
    move || cell.with(|c| c.as_ref().map(cell_view))
}

/// 一格的 DOM（TS `renderMulliganOnCards` 循环体 + `appendMullStat`）。
fn cell_view(c: &CellData) -> impl IntoView {
    let tip = c.tip.clone();
    let shape = c
        .sample_shape
        .then(|| view! { <span class="shape sample pre" aria-hidden="true"></span> });
    let advice_shape = c
        .advice_shape
        .map(|class| view! { <span class=class aria-hidden="true"></span> });
    let head = c
        .head
        .clone()
        .map(|text| view! { <div class="mulligan-card-head">{text}</div> });
    view! {
        <section class=c.class.clone() data-card-id=c.card_id.clone() data-tip=tip.clone() title=tip>
            // 聚合数据不显示徽章文案，但保留同高占位，避免与无统计 / 低样本卡片的统计框错位。
            <div
                class=c.badge_class.clone()
                class:mull-badge-placeholder=!c.show_badge
                aria-hidden=(!c.show_badge).then_some("true")
            >
                {shape}{c.badge_text.clone()}{advice_shape}
            </div>
            <div class="mulligan-card-stats">
                {head}
                <div class="mulligan-stat">
                    <span class="label">{c.keep_label.clone()}</span>
                    <span class=c.keep_class>{c.keep_text.clone()}</span>
                </div>
                <div class="mulligan-stat">
                    <span class="label">{c.wr_label.clone()}</span>
                    <span class=c.wr_class>{c.wr_text.clone()}</span>
                </div>
            </div>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::I18n;
    use hm_contract::types::UiText;
    use std::collections::HashMap;

    fn tr_zh() -> Tr {
        let tr = Tr::default();
        let dict: HashMap<String, String> = [
            ("overlay.mullKeepLabel", "留牌率"),
            ("overlay.mullWrLabel", "留牌胜率"),
            ("overlay.mullAdvKeep", "建议留"),
            ("overlay.mullLowSample", "样本不足"),
            ("overlay.mullNoData", "无统计"),
            ("meta.sampleN", "样本 {n}"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        tr.set(I18n::new("zh-CN".to_owned(), dict));
        tr
    }

    fn sample(n: &str) -> Option<UiText> {
        Some(UiText::with_vars("meta.sampleN", [("n", UiText::raw(n))]))
    }

    /// `overlayStageLowSampleDom` 调度段的三格（宿主按同一份 metaStats 给出的形状，`hm_core::overlay_stage`
    /// `untrusted_cells_name_the_reason` / `cells_without_keep_data_and_the_sample_head` 锁 VM 本身）。
    fn three_cells() -> [MulliganStageCardVM; 3] {
        let trusted = MulliganStageCardVM {
            card_id: "CS2_029".to_owned(),
            name: "火球术".to_owned(),
            pos: Some(1),
            keep_pct: Some(70.0),
            keep_wr: Some(55.0),
            trusted: true,
            tone: Some(MulliganAdvice::Keep),
            advice: UiText::key("overlay.mullAdvKeep"),
            keep_text: UiText::raw("70%"),
            wr_text: UiText::raw("55%"),
            sample: sample("5.2k"),
            ..MulliganStageCardVM::default()
        };
        let low = MulliganStageCardVM {
            card_id: "CS2_033".to_owned(),
            name: "水元素".to_owned(),
            pos: Some(2),
            keep_pct: Some(60.0),
            keep_wr: Some(51.0),
            low_sample: true,
            advice: UiText::key("overlay.mullLowSample"),
            keep_text: UiText::raw("60%"),
            wr_text: UiText::raw("51%"),
            sample: sample("12"),
            ..MulliganStageCardVM::default()
        };
        let none = MulliganStageCardVM {
            card_id: "LOOT_062".to_owned(),
            name: "狗头人地卜师".to_owned(),
            pos: Some(3),
            advice: UiText::key("overlay.mullNoData"),
            keep_text: UiText::raw("—"),
            wr_text: UiText::raw("—"),
            ..MulliganStageCardVM::default()
        };
        [trusted, low, none]
    }

    /// TS `overlayStageLowSampleDom`「舞台低样本」调度段：样本不足挂 ○、样本量写进头行（5.2k / 12），
    /// 可信格不挂 ○，无数据不是「样本少」（徽章写无统计、不挂 ○），三格都有头行（无样本量的头行留空）。
    #[test]
    fn low_sample_and_no_data_cells_match_ts_dom() {
        let tr = tr_zh();
        let [trusted, low, none] = three_cells();
        let t = cell_data(tr, "zh-CN", &trusted, true);
        assert_eq!(t.class, "mulligan-card-widget mull-offer-best");
        assert_eq!(t.badge_class, "mulligan-card-badge mull-adv-keep");
        assert!(!t.sample_shape, "可信格不挂 ○");
        assert_eq!(t.badge_text, "建议留");
        assert_eq!(t.head.as_deref(), Some("样本 5.2k"));
        assert_eq!(
            (t.keep_class, t.keep_text.as_str()),
            ("value impact-pos", "70%")
        );
        assert_eq!((t.wr_class, t.wr_text.as_str()), ("value", "55%"));
        assert_eq!(
            (t.keep_label.as_str(), t.wr_label.as_str()),
            ("留牌率", "留牌胜率")
        );

        let l = cell_data(tr, "zh-CN", &low, true);
        assert_eq!(l.class, "mulligan-card-widget mull-offer-low-data");
        assert_eq!(
            l.badge_class,
            "mulligan-card-badge mull-adv-none mull-adv-sample"
        );
        assert!(l.sample_shape, "样本不足的徽章缺 ○");
        assert_eq!(l.badge_text, "样本不足");
        assert_eq!(l.head.as_deref(), Some("样本 12"));
        // 低样本数值照常显示，只是不上正负色（TS keepValueClass('mull-adv-none') = is-empty）
        assert_eq!(
            (l.keep_class, l.keep_text.as_str()),
            ("value is-empty", "60%")
        );
        assert_eq!(l.wr_class, "value");

        let n = cell_data(tr, "zh-CN", &none, true);
        assert_eq!(n.class, "mulligan-card-widget mull-offer-low-data");
        assert_eq!(n.badge_class, "mulligan-card-badge mull-adv-none");
        assert!(!n.sample_shape, "无数据不挂 ○");
        assert_eq!(n.badge_text, "无统计");
        assert_eq!(n.head.as_deref(), Some(""), "有一格有样本量就每格都出头行");
        assert_eq!(
            (n.keep_class, n.keep_text.as_str()),
            ("value is-empty", "—")
        );
        assert_eq!((n.wr_class, n.wr_text.as_str()), ("value is-empty", "—"));

        // 没有任何一格有样本量：不出头行
        assert_eq!(cell_data(tr, "zh-CN", &none, false).head, None);
    }

    #[test]
    fn tone_classes_follow_ts_tables() {
        assert_eq!(adv_class(Some(MulliganAdvice::Keep)), "mull-adv-keep");
        assert_eq!(adv_class(Some(MulliganAdvice::Swap)), "mull-adv-swap");
        assert_eq!(adv_class(Some(MulliganAdvice::Mid)), "mull-adv-mid");
        assert_eq!(adv_class(None), "mull-adv-none");
        assert_eq!(
            keep_value_class(false, Some(MulliganAdvice::Keep)),
            "value is-empty"
        );
        assert_eq!(
            keep_value_class(true, Some(MulliganAdvice::Keep)),
            "value impact-pos"
        );
        assert_eq!(
            keep_value_class(true, Some(MulliganAdvice::Swap)),
            "value impact-neg"
        );
        assert_eq!(keep_value_class(true, Some(MulliganAdvice::Mid)), "value");
        assert_eq!(keep_value_class(true, None), "value is-empty");
        // 宿主只在可信时给 tone；万一不可信也带了 tone，按不可信画（不推荐、不上色）
        let odd = MulliganStageCardVM {
            tone: Some(MulliganAdvice::Keep),
            keep_pct: Some(70.0),
            ..MulliganStageCardVM::default()
        };
        assert_eq!(advice_tone(&odd), None);
        assert_eq!(
            widget_class(&odd),
            "mulligan-card-widget mull-offer-low-data"
        );
        let swap = MulliganStageCardVM {
            tone: Some(MulliganAdvice::Swap),
            trusted: true,
            ..MulliganStageCardVM::default()
        };
        assert_eq!(
            widget_class(&swap),
            "mulligan-card-widget",
            "建议换的格不挂推荐也不挂低数据"
        );
    }

    /// w4-parity-audit-b #125（P2-2）：格悬停读宿主整段 `MulliganStageCardVM.tip`（TS `mulligan.ts` 182：卡名 ·
    /// 留牌一句），`data-tip` 与 `title` 同写它；宿主没给（卡名、cardId 与留牌数据全空）或取词后为空时不挂。
    #[test]
    fn cell_tip_reads_the_host_sentence() {
        let tr = tr_zh();
        let [trusted, ..] = three_cells();
        let titled = MulliganStageCardVM {
            tip: Some(UiText::join(
                vec![
                    UiText::raw("火球术"),
                    UiText::join(
                        vec![
                            UiText::raw("留牌 70% · 留牌胜率 55%"),
                            UiText::raw(" · "),
                            UiText::with_vars("meta.sampleN", [("n", UiText::raw("5200"))]),
                        ],
                        "",
                    ),
                ],
                " · ",
            )),
            ..trusted.clone()
        };
        let want = "火球术 · 留牌 70% · 留牌胜率 55% · 样本 5200";
        assert_eq!(cell_tip(tr, "zh-CN", &titled).as_deref(), Some(want));
        assert_eq!(
            cell_data(tr, "zh-CN", &titled, true).tip.as_deref(),
            Some(want)
        );
        // 宿主只给卡名（无留牌数据）：原样
        let name_only = MulliganStageCardVM {
            tip: Some(UiText::raw("NEW_001")),
            ..MulliganStageCardVM::default()
        };
        assert_eq!(
            cell_tip(tr, "zh-CN", &name_only).as_deref(),
            Some("NEW_001")
        );
        // 宿主没给：不挂（不再在前端拼卡名）
        assert_eq!(cell_tip(tr, "zh-CN", &trusted), None);
        let blank = MulliganStageCardVM {
            tip: Some(UiText::raw("")),
            ..MulliganStageCardVM::default()
        };
        assert_eq!(cell_tip(tr, "zh-CN", &blank), None);
    }

    /// overlayHandHighlightDom「调度舞台：贴牌评分块带 data-card-id，才能成为协同高亮的悬停落点」（r15-test-ledger
    /// G23）的数据一半：每格的 `card_id` 取自宿主那张牌。悬停
    /// 容器表登记 `#mulligan-options` → `.mulligan-card-stats` 由
    /// `geometry::tests::d1_02_hover_containers_hit_blocks_are_in_the_whitelist` 锁。
    /// G23 的 DOM 一半（格根 section 带 data-card-id、评分块在格根里）由 hm-browser cascade-smoke `A10-W-01` 在真 DOM 里断言。
    #[test]
    fn cell_card_id_is_the_host_card() {
        let tr = tr_zh();
        let ids: Vec<String> = three_cells()
            .iter()
            .map(|c| cell_data(tr, "zh-CN", c, true).card_id)
            .collect();
        assert_eq!(ids, ["CS2_029", "CS2_033", "LOOT_062"]);
    }
}
