//! 留牌贴牌舞台 `#mulligan-stage`。
//!
//! 门与内容全是宿主的：`OverlayVM.panels.mulliganStage`（调度期且去掉幸运币后有 3–4 张）+ `OverlayVM.mulligan`
//! （逐格徽章文案 / 色阶 / 数值 / 样本量，`hm_core::overlay_stage`）。这里只把 VM 映射成
//! DOM（类名 / 文本），外加舞台几何（与竞技场三选一舞台同一套 1.4H × H，
//! `overlay::geometry::arena_draft_stage_*`）与格内字号倍率 `--mulligan-font-scale`。
//!
//! 更新：格列表是按下标的带键 `<For>`（格数 ±1 只增删那一格，不整列重建）+ 格级 Memo（按下标取本格 VM 渲染出的文本 /
//! 类名），格内容没变就不碰 DOM。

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

/// 留牌舞台的内容（门开着才有）：独立面板窗里恒 `None`。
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

/// 舞台几何 + 格内字号倍率。位置先过待回显（[`stage_pos`]：
/// 松手到回显之前用提交值，宿主拒写超时后回到设置值）。首帧前没有设置时 `None`。
fn stage_style(ctx: OverlayCtx, vp: Viewport, el: &web_sys::Element) -> Option<StageStyle> {
    let (saved, font_scale) = ctx.frame.settings.with(|s| {
        s.as_ref().map(|s| {
            // 格内字号 = 字号倍率 × 悬浮层大小；舞台几何仍按 vh 对位游戏换牌卡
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

/// `#mulligan-stage`：舞台 + 左上角拖柄 + `#mulligan-options` 评分格。
#[component]
pub(crate) fn MulliganStage() -> AnyView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let vm = stage_vm(ctx);
    let shown = Memo::new(move |_| vm.with(Option::is_some));
    // 整排没有留牌率：收起四格占位，改出原因胶囊（复用竞技场舞台的 `.arena-draft-miss`）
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
    // `data-count` 只在建格子时写，收起后原样留着
    let count_attr = Memo::new(move |prev: Option<&Option<String>>| {
        sticky(shown.get(), prev, || Some(count.get().to_string()))
    });
    let vp = use_viewport();
    let stage_ref = NodeRef::<leptos::html::Div>::new();
    let handle_ref = NodeRef::<leptos::html::Div>::new();
    install_stage_style(stage_ref, shown, move |el| stage_style(ctx, vp.get(), el));
    // 独立面板窗用标题栏拖窗口本身，舞台不绑拖拽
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
                title=tr.t("a11y.dragMulliganScores")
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
                {move || {
                    (0..count.get())
                        .map(move |i| mull_cell(vm, i).into_any())
                        .collect::<Vec<AnyView>>()
                }}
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
    /// `mulligan-card-widget`（+ `mull-offer-best`）
    class: &'static str,
    /// 协同高亮锚点（`#mulligan-options` 登记在 `OVERLAY_HOVER_CONTAINERS`）
    card_id: String,
    hand_position: Option<i64>,
    /// `data-tip` / `title`
    tip: Option<String>,
    /// 留牌率与留牌胜率都没有：整格不显示，只留格位（没有数值就不出占位）
    empty: bool,
    /// `mulligan-card-badge mull-adv-*`
    badge_class: String,
    advice_shape: Option<&'static str>,
    badge_text: String,
    /// 头行：`Some` = 出头行（有一格有样本量就每格都出）；文本为空 = 本格没有样本量
    head: Option<String>,
    keep_label: String,
    keep_class: &'static str,
    /// 没有留牌率时不出这一行
    keep_text: Option<String>,
    wr_label: String,
    /// 没有留牌胜率时不出这一行
    wr_text: Option<String>,
    impact_label: String,
    wr_impact: Option<String>,
    personal_label: String,
    personal_keep: Option<String>,
}

/// 徽章色类：宿主没给色阶时 `mull-adv-none`。
const fn adv_class(tone: Option<MulliganAdvice>) -> &'static str {
    match tone {
        Some(MulliganAdvice::Keep) => "mull-adv-keep",
        Some(MulliganAdvice::Swap) => "mull-adv-swap",
        Some(MulliganAdvice::Mid) => "mull-adv-mid",
        None => "mull-adv-none",
    }
}

/// 留牌率格的值类：有数值就照常显示（不按样本量置灰），按色阶上正负色。
const fn keep_value_class(tone: Option<MulliganAdvice>) -> &'static str {
    match tone {
        Some(MulliganAdvice::Keep) => "value impact-pos",
        Some(MulliganAdvice::Swap) => "value impact-neg",
        Some(MulliganAdvice::Mid) | None => "value",
    }
}

/// 格根类：建议留 → `mull-offer-best`。
const fn widget_class(tone: Option<MulliganAdvice>) -> &'static str {
    match tone {
        Some(MulliganAdvice::Keep) => "mulligan-card-widget mull-offer-best",
        _ => "mulligan-card-widget",
    }
}

/// 格的悬停提示：宿主整段给好
/// （`MulliganStageCardVM.tip`：卡名，有留牌率时再接「留牌率 / 留牌胜率 + 来源 / 切片注记 · 样本 N」），这里只取词。
fn cell_tip(tr: Tr, lang: &str, c: &MulliganStageCardVM) -> Option<String> {
    c.tip
        .as_ref()
        .map(|t| ui_text::render(tr, t, lang))
        .filter(|s| !s.is_empty())
}

fn cell_data(tr: Tr, lang: &str, c: &MulliganStageCardVM, with_head: bool) -> CellData {
    let tone = c.tone;
    CellData {
        class: widget_class(tone),
        card_id: c.card_id.clone(),
        hand_position: c.pos,
        tip: cell_tip(tr, lang, c),
        empty: c.keep_pct.is_none() && c.keep_wr.is_none() && c.personal_keep.is_none(),
        badge_class: format!("mulligan-card-badge {}", adv_class(tone)),
        advice_shape: match tone {
            Some(MulliganAdvice::Keep) => Some("shape good"),
            Some(MulliganAdvice::Swap) => Some("shape bad"),
            Some(MulliganAdvice::Mid) => Some("shape neutral"),
            None => None,
        },
        badge_text: ui_text::render(tr, &c.advice, lang),
        head: with_head.then(|| {
            c.sample
                .as_ref()
                .map(|s| ui_text::render(tr, s, lang))
                .unwrap_or_default()
        }),
        keep_label: tr.get("overlay.mullKeepLabel"),
        keep_class: keep_value_class(tone),
        keep_text: c.keep_pct.map(|_| ui_text::render(tr, &c.keep_text, lang)),
        wr_label: c.wr_label.as_ref().map_or_else(
            || tr.get("overlay.mullWrLabel"),
            |label| ui_text::render(tr, label, lang),
        ),
        wr_text: c.keep_wr.map(|_| ui_text::render(tr, &c.wr_text, lang)),
        impact_label: c.wr_impact_label.as_ref().map_or_else(
            || tr.get("overlay.mullArenaImpactLabel"),
            |label| ui_text::render(tr, label, lang),
        ),
        wr_impact: c
            .wr_impact
            .as_ref()
            .map(|text| ui_text::render(tr, text, lang)),
        personal_label: tr.get("overlay.mullPersonalLabel"),
        personal_keep: c
            .personal_keep
            .as_ref()
            .map(|text| ui_text::render(tr, text, lang)),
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

/// 一格的 DOM。
fn cell_view(c: &CellData) -> AnyView {
    if c.empty {
        return view! {
            <section class=c.class aria-hidden="true"></section>
        }
        .into_any();
    }
    let tip = c.tip.clone();
    let show_badge = !c.badge_text.is_empty();
    let advice_shape = c
        .advice_shape
        .map(|class| view! { <span class=class aria-hidden="true"></span> });
    let head = c
        .head
        .clone()
        .map(|text| view! { <div class="mulligan-card-head">{text}</div> });
    let keep = c.keep_text.clone().map(|text| {
        view! {
            <div class="mulligan-stat">
                <span class="label">{c.keep_label.clone()}</span>
                <span class=c.keep_class>{text}</span>
            </div>
        }
    });
    let wr = c.wr_text.clone().map(|text| {
        view! {
            <div class="mulligan-stat">
                <span class="label">{c.wr_label.clone()}</span>
                <span class="value">{text}</span>
            </div>
        }
    });
    let impact = c.wr_impact.clone().map(|text| {
        view! {
            <div class="mulligan-stat">
                <span class="label">{c.impact_label.clone()}</span>
                <span class="value">{text}</span>
            </div>
        }
    });
    let personal = c.personal_keep.clone().map(|text| {
        view! {
            <div class="mulligan-stat mulligan-personal">
                <span class="label">{c.personal_label.clone()}</span>
                <span class="value">{text}</span>
            </div>
        }
    });
    view! {
        <section class=c.class data-card-side="me" data-card-zone="hand"
            data-hand-position=c.hand_position.map(|pos| pos.to_string()) data-card-id=c.card_id.clone() data-tip=tip.clone() title=tip>
            // 没有建议文案时徽章留同高占位（空文本会塌成只剩内边距，故垫一个不换行空格），避免各格统计框错位。
            <div
                class=c.badge_class.clone()
                class:mull-badge-placeholder=!show_badge
                aria-hidden=(!show_badge).then_some("true")
            >
                {if show_badge { c.badge_text.clone() } else { "\u{a0}".to_owned() }}{advice_shape}
            </div>
            <div class="mulligan-card-stats">{head}{keep}{wr}{impact}{personal}</div>
        </section>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_contract::types::UiText;

    fn tr_zh() -> Tr {
        crate::test_support::tr_locale("zh-CN")
    }

    fn sample(n: &str) -> Option<UiText> {
        Some(UiText::with_vars("meta.sampleN", [("n", UiText::raw(n))]))
    }

    /// 三格：数值齐全、样本少（有数值照常显示，不挂 ○、不置灰）、两项都没有。
    fn three_cells() -> [MulliganStageCardVM; 3] {
        let full = MulliganStageCardVM {
            card_id: "CS2_029".to_owned(),
            name: "火球术".to_owned(),
            pos: Some(1),
            keep_pct: Some(70.0),
            keep_wr: Some(55.0),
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
            keep_pct: Some(50.0),
            tone: Some(MulliganAdvice::Mid),
            advice: UiText::key("overlay.mullAdvMid"),
            keep_text: UiText::raw("50%"),
            sample: sample("12"),
            ..MulliganStageCardVM::default()
        };
        let none = MulliganStageCardVM {
            card_id: "LOOT_062".to_owned(),
            name: "狗头人地卜师".to_owned(),
            pos: Some(3),
            ..MulliganStageCardVM::default()
        };
        [full, low, none]
    }

    /// 有数值照常显示、缺的那项不写、两项都没有整格不显示；样本量写进头行（有一格有就每格都出）。
    #[test]
    fn cells_show_known_values_only() {
        let tr = tr_zh();
        let [full, low, none] = three_cells();
        let t = cell_data(tr, "zh-CN", &full, true);
        assert_eq!(t.class, "mulligan-card-widget mull-offer-best");
        assert_eq!(t.badge_class, "mulligan-card-badge mull-adv-keep");
        assert_eq!(t.advice_shape, Some("shape good"));
        assert_eq!(t.badge_text, "建议留");
        assert_eq!(t.head.as_deref(), Some("样本 5.2k"));
        assert_eq!(
            (t.keep_class, t.keep_text.as_deref()),
            ("value impact-pos", Some("70%"))
        );
        assert_eq!(t.wr_text.as_deref(), Some("55%"));
        assert_eq!(
            (t.keep_label.as_str(), t.wr_label.as_str()),
            ("留牌率", "留牌胜率")
        );
        assert!(!t.empty);

        let l = cell_data(tr, "zh-CN", &low, true);
        assert_eq!(l.class, "mulligan-card-widget", "样本少不置灰");
        assert_eq!(l.badge_class, "mulligan-card-badge mull-adv-mid");
        assert_eq!(
            l.advice_shape,
            Some("shape neutral"),
            "均可用中性 ●，不用 ○"
        );
        assert_eq!(l.badge_text, "均可");
        assert_eq!(l.head.as_deref(), Some("样本 12"));
        assert_eq!(
            (l.keep_class, l.keep_text.as_deref()),
            ("value", Some("50%"))
        );
        assert_eq!(l.wr_text, None, "没有留牌胜率不写这一行");

        let n = cell_data(tr, "zh-CN", &none, true);
        assert!(n.empty, "两项都没有：整格不显示");
        assert_eq!((n.keep_text, n.wr_text), (None, None));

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
            keep_value_class(Some(MulliganAdvice::Keep)),
            "value impact-pos"
        );
        assert_eq!(
            keep_value_class(Some(MulliganAdvice::Swap)),
            "value impact-neg"
        );
        assert_eq!(keep_value_class(Some(MulliganAdvice::Mid)), "value");
        assert_eq!(keep_value_class(None), "value");
        assert_eq!(
            widget_class(Some(MulliganAdvice::Swap)),
            "mulligan-card-widget",
            "建议换的格不挂推荐"
        );
    }

    /// 格悬停读宿主整段 `MulliganStageCardVM.tip`（卡名 ·
    /// 留牌一句），`data-tip` 与 `title` 同写它；宿主没给（卡名、cardId 与留牌数据全空）或取词后为空时不挂。
    #[test]
    fn cell_tip_reads_the_host_sentence() {
        let tr = tr_zh();
        let [full, ..] = three_cells();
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
            ..full.clone()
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
        assert_eq!(cell_tip(tr, "zh-CN", &full), None);
        let blank = MulliganStageCardVM {
            tip: Some(UiText::raw("")),
            ..MulliganStageCardVM::default()
        };
        assert_eq!(cell_tip(tr, "zh-CN", &blank), None);
    }

    /// 调度舞台的贴牌评分块带 data-card-id，才能成为协同高亮的悬停落点；这里测数据一半：
    /// 每格的 `card_id` 取自宿主那张牌。悬停
    /// 容器表登记 `#mulligan-options` → `.mulligan-card-stats` 由
    /// `geometry::tests::d1_02_hover_containers_hit_blocks_are_in_the_whitelist` 锁。
    /// DOM 一半（格根 section 带 data-card-id、评分块在格根里）由 hm-browser cascade-smoke `A10-W-01` 在真 DOM 里断言。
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
