//! 全屏三选一舞台 `#arena-draft-stage`（TS `arena.ts` 的 `renderArenaDraftUnderCards` / `renderArenaRedraftStage` /
//! `renderArenaDraftMiss` / `layoutArenaDraftStage` / `hideArenaDraftUi`；骨架同 `overlay.html` 2373 行起）。
//!
//! 内容只读 `ArenaDraftVM.stage`；显隐读 `OverlayVM.panels.arenaStage`（选秀进行中且不在对局）再叠热键收起
//! （TS `applyHotkeyPanelHides` 里「全屏层的『显隐：竞技场面板』收的是舞台」，IR-F-09）。几何与格内字号是前端排版：
//! 舞台宽高 = 1.4H × H、落位按 `overlayPosArena`（`arena_draft_stage_rect` / `arena_draft_stage_pos`），字号倍率 =
//! 字号 × 悬浮层大小（`overlay_stage_scale`，IR2-F-18），全部经 CSSOM 写在舞台根节点上（CSP 不许 `style="…"`）。
//! 拖柄的拖动 / 写回设置归 w4-frame 的 `bind_stage_drag`；落位时照 TS `layoutArenaDraftStage` 先问 `pointer_held`
//! （拖动中整帧不碰）、再过待回显（松手到回显之间用提交值；宿主拒写 / 夹取时 1.5 s 后回到设置值），写之前与行内样式
//! 当前值比（拖动直接改过 left / top，不能按「上次写入值」去重，审计 C-57）。

use hm_contract::arena_draft::{
    ArenaDraftStageKind, ArenaDraftStageVM, ArenaDraftStatVM, ArenaDraftWidgetVM, ArenaStatTone,
};
use hm_contract::types::OverlayPixelPos;
use leptos::prelude::*;

use super::{text, text_opt};
use crate::i18n::Tr;
use crate::overlay::ctx::{use_overlay, PanelName};
use crate::overlay::drag::{bind_stage_drag, pending_pixel_untracked, pointer_held, StageKey};
use crate::overlay::geometry::{
    arena_draft_stage_pos, arena_draft_stage_rect, overlay_stage_scale,
};
use crate::overlay::layout::use_viewport;
use crate::pages::js_num;

/// 拖过的舞台夹进视口时至少留这么多像素可抓（TS `arenaDraftStagePos` 的缺省 `margin = 60`）。
const STAGE_GRAB_MARGIN: f64 = 60.0;

/* ───────────────────────── 模型（纯函数，原生单测） ───────────────────────── */

/// 一格评分（`.arena-draft-stat`）。
#[derive(Clone, Debug, PartialEq)]
pub(super) struct StatCell {
    /// `.label`
    pub label: String,
    /// `.value` 的文字（宿主已格式化）
    pub value: String,
    /// `.value` 的 class：`value` + 宿主色阶类
    pub class: String,
    /// 形状通道（§3.8）：正 ▲ `shape good`、负 ▼ `shape bad`，其余不补
    pub shape: Option<&'static str>,
}

/// 格头行（`.arena-draft-card-head`，§6.12 / D1-13）。
#[derive(Clone, Debug, PartialEq)]
pub(super) struct CardHead {
    /// 左「样本 2.4k」；本张没有样本量时为空串（节点照留，三格行高一致）
    pub sample: String,
    /// 右「○ 入组样本少」的文字；不是低样本时缺省
    pub low: Option<String>,
}

/// 一张父卡（`.arena-draft-card-widget`）。
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Widget {
    /// `arena-draft-card-widget` + `arena-offer-best` / `arena-offer-low-data`
    pub class: String,
    /// 整块的 `data-tip` / `title`；空串不挂
    pub tip: Option<String>,
    /// 「推荐」胶囊（`.arena-draft-card-badge`）
    pub badge: Option<String>,
    /// 格头行；三张都不出时缺省
    pub head: Option<CardHead>,
    /// 四格（顺序即 DOM 顺序）
    pub stats: Vec<StatCell>,
    /// 整组分格（`.arena-draft-stat.arena-draft-package`）：(标签, 数值)
    pub package: Option<(String, String)>,
}

/// `#arena-draft-options` 里画什么。
#[derive(Clone, Debug, PartialEq, Default)]
pub(super) enum StageBody {
    /// 还没画过（首帧前 / 从没选过秀）：内容区留空
    #[default]
    Empty,
    /// 三张父卡的评分格 + 注记 + 重抽建议行
    Offer {
        widgets: Vec<Widget>,
        note: Option<String>,
        redraft: Option<String>,
    },
    /// 重抽改牌阶段：只有一行「可考虑替换」
    Redraft(String),
    /// 一枚原因胶囊
    Miss(String),
}

/// 舞台格色阶的类名：线上字面量就是 CSS 类名（`hm_contract::arena_draft::ArenaStatTone`），这里只是 const 表，单测与
/// serde 名对拍。
pub(super) const fn stat_tone_class(tone: ArenaStatTone) -> &'static str {
    match tone {
        ArenaStatTone::ImpactPos => "impact-pos",
        ArenaStatTone::ImpactNeg => "impact-neg",
        ArenaStatTone::ImpactMid => "impact-mid",
        ArenaStatTone::Empty => "is-empty",
    }
}

/// 形状通道（TS `appendArenaStat`：`impact-pos` 补 `shape('good')`、`impact-neg` 补 `shape('bad')`）。
const fn stat_tone_shape(tone: Option<ArenaStatTone>) -> Option<&'static str> {
    match tone {
        Some(ArenaStatTone::ImpactPos) => Some("shape good"),
        Some(ArenaStatTone::ImpactNeg) => Some("shape bad"),
        _ => None,
    }
}

fn stat_cell(tr: Tr, lang: &str, s: &ArenaDraftStatVM) -> StatCell {
    let class = match s.tone {
        Some(tone) => format!("value {}", stat_tone_class(tone)),
        None => "value".to_owned(),
    };
    StatCell {
        label: text(tr, lang, &s.label),
        value: s.value.clone(),
        class,
        shape: stat_tone_shape(s.tone),
    }
}

fn widget(tr: Tr, lang: &str, w: &ArenaDraftWidgetVM, with_head: bool) -> Widget {
    let mut class = String::from("arena-draft-card-widget");
    if w.recommended {
        class.push_str(" arena-offer-best");
    }
    if w.low_data {
        class.push_str(" arena-offer-low-data");
    }
    Widget {
        class,
        tip: text_opt(tr, lang, Some(&w.tip)),
        badge: w.recommended.then(|| tr.get("arena.offerRecommended")),
        head: with_head.then(|| CardHead {
            sample: w
                .sample
                .as_ref()
                .map(|s| text(tr, lang, s))
                .unwrap_or_default(),
            low: w.low_data.then(|| tr.get("arena.lowDeckSample")),
        }),
        stats: w.stats.iter().map(|s| stat_cell(tr, lang, s)).collect(),
        package: w
            .package
            .clone()
            .map(|value| (tr.get("arena.packageCellLabel"), value)),
    }
}

/// `ArenaDraftStageVM` → 舞台内容（TS 全屏分支三选一）。宿主保证 redraft 支必有建议行、miss 支必有原因；
/// 真缺了 redraft 行就留空（不在前端改判成原因胶囊——那是宿主口径）。
pub(super) fn stage_body(tr: Tr, lang: &str, vm: &ArenaDraftStageVM) -> StageBody {
    match vm.kind {
        ArenaDraftStageKind::Offer => StageBody::Offer {
            widgets: vm
                .cards
                .iter()
                .map(|w| widget(tr, lang, w, vm.with_head))
                .collect(),
            note: text_opt(tr, lang, vm.note.as_ref()),
            redraft: text_opt(tr, lang, vm.redraft.as_ref()),
        },
        ArenaDraftStageKind::Redraft => {
            text_opt(tr, lang, vm.redraft.as_ref()).map_or(StageBody::Empty, StageBody::Redraft)
        }
        ArenaDraftStageKind::Miss => StageBody::Miss(
            vm.miss
                .as_ref()
                .map(|m| text(tr, lang, m))
                .unwrap_or_default(),
        ),
    }
}

/// 写进舞台根节点的几何（TS `layoutArenaDraftStage` 的几何键 `${w}x${h}@${x},${y}`）。
#[derive(Clone, Copy, Debug, PartialEq)]
struct StageGeom {
    w: f64,
    h: f64,
    x: f64,
    y: f64,
}

/// `${n}px`（数字按 JS `String(n)` 写，同 TS 模板串）。
fn px(n: f64) -> String {
    format!("{}px", js_num(n))
}

/// 舞台几何（TS `layoutArenaDraftStage`）：宽高 1.4H × H，落位按 `pos`（已过待回显；`None` = 首帧前，用缺省居中）。
fn stage_geom(vw: f64, vh: f64, pos: Option<&OverlayPixelPos>) -> StageGeom {
    let rect = arena_draft_stage_rect(vw, vh);
    let at = arena_draft_stage_pos(pos, &rect, vw, vh, STAGE_GRAB_MARGIN);
    StageGeom {
        w: rect.width,
        h: rect.height,
        x: at.x,
        y: at.y,
    }
}

/// 要改写的行内样式（属性, 值）：与节点上**当前**值相同的不写（C-57 / WASM-BRIEF-w4 §10「舞台包 left / top 不得做
/// 本地去重」——拖动直接改过 left / top，宿主拒写时设置值没变，按「上次写入值」去重就弹不回去）。
fn style_writes(g: StageGeom, current: impl Fn(&str) -> String) -> Vec<(&'static str, String)> {
    [("width", g.w), ("height", g.h), ("left", g.x), ("top", g.y)]
        .into_iter()
        .map(|(prop, v)| (prop, px(v)))
        .filter(|(prop, v)| current(prop) != *v)
        .collect()
}

/// 一轮落位要改写的行内样式（TS `layoutArenaDraftStage`，C-57）：先问 `held`（拖动 / 拉伸中整轮不碰，也不动待回显；
/// 生产 = [`pointer_held`]，顺带订阅拖拽纪元），再按 `pending(设置值)` 落位（松手到回显之间用提交值；生产 =
/// [`pending_pixel_untracked`]，首帧前没有设置值时不问），最后与 `current` 当前值比、相同不写（[`style_writes`]）。
fn stage_layout(
    (vw, vh, saved): (f64, f64, Option<OverlayPixelPos>),
    held: impl FnOnce() -> bool,
    pending: impl FnOnce(OverlayPixelPos) -> OverlayPixelPos,
    current: impl Fn(&str) -> String,
) -> Vec<(&'static str, String)> {
    if held() {
        return Vec::new();
    }
    let pos = saved.map(pending);
    style_writes(stage_geom(vw, vh, pos.as_ref()), current)
}

/* ───────────────────────── 视图 ───────────────────────── */

fn stat_view(c: StatCell) -> impl IntoView {
    let StatCell {
        label,
        value,
        class: value_class,
        shape,
    } = c;
    let shape = shape.map(|cls| view! { <span class=cls aria-hidden="true"></span> });
    view! {
        <div class="arena-draft-stat">
            <span class="label">{label}</span>
            <span class=value_class>{value}{shape}</span>
        </div>
    }
}

/// `span.sample` 的子节点：没有样本量时不写文本节点（审计 C-49：TS 无子节点；模型里仍是空串，三格行高一致）。
fn sample_text(sample: String) -> Option<String> {
    (!sample.is_empty()).then_some(sample)
}

fn widget_view(w: Widget) -> impl IntoView {
    let Widget {
        class: widget_class,
        tip,
        badge,
        head,
        stats,
        package,
    } = w;
    let title = tip.clone();
    let badge = badge.map(|b| view! { <div class="arena-draft-card-badge">{b}</div> });
    let head = head.map(|h| {
        let low = h.low.map(|t| {
            view! {
                <span class="low">
                    <span class="shape sample pre" aria-hidden="true"></span>
                    {t}
                </span>
            }
        });
        view! {
            <div class="arena-draft-card-head">
                // 没有样本量时不留空文本节点（审计 C-49：TS `span.sample` 无子节点）
                <span class="sample">{sample_text(h.sample)}</span>
                {low}
            </div>
        }
    });
    let stats = stats
        .into_iter()
        .map(|c| stat_view(c).into_any())
        .collect_view();
    let package = package.map(|(label, value)| {
        view! {
            <div class="arena-draft-stat arena-draft-package">
                <span class="label">{label}</span>
                <span class="value">{value}</span>
            </div>
        }
    });
    view! {
        <section class=widget_class data-tip=tip title=title>
            {badge}
            <div class="arena-draft-card-stats">{head}{stats}{package}</div>
        </section>
    }
}

/// 重抽建议行（`.arena-draft-redraft`，TS `arenaRedraftLine`）。
fn redraft_line(text: String) -> impl IntoView {
    view! { <div class="arena-draft-redraft" role="status">{text}</div> }
}

/// `#arena-draft-options` 的内容（四支在这里汇合，各支 `.into_any()`）。
fn options_view(body: StageBody) -> AnyView {
    match body {
        StageBody::Empty => ().into_any(),
        StageBody::Offer {
            widgets,
            note,
            redraft,
        } => {
            let widgets = widgets
                .into_iter()
                .map(|w| widget_view(w).into_any())
                .collect_view();
            let note = note.map(|t| view! { <div class="arena-draft-note">{t}</div> });
            (widgets, note, redraft.map(redraft_line)).into_any()
        }
        StageBody::Redraft(t) => redraft_line(t).into_any(),
        StageBody::Miss(t) => view! {
            <div class="arena-draft-miss" role="status">
                <svg class="ic" aria-hidden="true">
                    <use href="#i-info-f"></use>
                </svg>
                <span>{t}</span>
            </div>
        }
        .into_any(),
    }
}

/// 舞台根节点（`ArenaStage` 组件体）。
pub(super) fn stage_root() -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let frame = ctx.frame;
    let ui = ctx.ui;
    let solo = ctx.solo;

    // 本窗口该画舞台：全屏层（独立窗一律不画）+ 宿主判定选秀进行中且不在对局。热键收起不算——TS 被热键藏着时
    // 内容照常记账，放回来即是最新内容（IR-F-09「再按一次舞台回来」）
    let active = Memo::new(move |_| {
        solo.is_none()
            && frame
                .overlay
                .with(|o| o.as_ref().is_some_and(|o| o.panels.arena_stage))
    });
    let shown = Memo::new(move |_| active.get() && !ui.panel_hidden_by_hotkey(PanelName::Arena));

    // 内容：只在舞台该画时跟宿主 VM 走；不该画时保留上一次（TS 隐藏舞台不清内容）
    let body = Memo::new(move |prev: Option<&StageBody>| {
        if active.get() {
            let fresh = frame.arena_draft.with(|d| {
                d.as_ref()
                    .map(|d| frame.lang.with(|lang| stage_body(tr, lang, &d.stage)))
            });
            if let Some(body) = fresh {
                return body;
            }
        }
        prev.cloned().unwrap_or_default()
    });

    // 落位输入：视口 / overlayPosArena 变了才重排（TS 每帧算、几何键相同则早退）
    let viewport = use_viewport();
    let input = Memo::new(move |_| {
        if !active.get() {
            return None;
        }
        let vp = viewport.get();
        let saved = frame
            .settings
            .with(|s| s.as_ref().map(|s| s.overlay_pos_arena.clone()));
        Some((vp.w, vp.h, saved))
    });
    // 格内字号倍率 = 字号 × 悬浮层大小（IR2-F-18）
    let font_scale = Memo::new(move |_| {
        if !active.get() {
            return None;
        }
        frame.settings.with(|s| {
            s.as_ref()
                .map(|s| overlay_stage_scale(s.overlay_font_scale, s.overlay_scale))
        })
    });

    let stage_ref = NodeRef::<leptos::html::Div>::new();
    let handle_ref = NodeRef::<leptos::html::Div>::new();
    bind_stage_drag(StageKey::Arena, stage_ref, handle_ref);

    // 落位（TS `layoutArenaDraftStage`）：舞台不在屏上时不碰 style（TS 只在渲染舞台时落位）。拖动中的舞台归指针管
    // （`pointer_held` 早退，同时订阅拖拽纪元：松手提交、待回显超时都会再排一次）；松手到回显之间用提交值，宿主拒写 /
    // 夹取时超时后回到设置值（TS `resolvePendingPos`，1.5 s）；与行内样式当前值比，相同不写
    Effect::new(move |_| {
        let Some(input) = input.get() else {
            return;
        };
        let Some(el) = stage_ref.get() else {
            return;
        };
        let style = web_sys::HtmlElement::style(&el);
        let writes = stage_layout(
            input,
            || pointer_held(&el),
            |s| pending_pixel_untracked(&el, s),
            |prop| style.get_property_value(prop).unwrap_or_default(),
        );
        for (prop, value) in writes {
            if let Err(err) = style.set_property(prop, &value) {
                leptos::logging::warn!("[hm-ui] 竞技场舞台落位 {prop} 失败：{err:?}");
            }
        }
    });
    Effect::new(move |prev: Option<Option<f64>>| {
        let last = prev.flatten();
        let Some(scale) = font_scale.get() else {
            return last;
        };
        let Some(el) = stage_ref.get() else {
            return last;
        };
        if last == Some(scale) {
            return last;
        }
        if let Err(err) = web_sys::HtmlElement::style(&el)
            .set_property("--arena-draft-font-scale", &js_num(scale))
        {
            leptos::logging::warn!("[hm-ui] 竞技场舞台字号倍率写入失败：{err:?}");
        }
        Some(scale)
    });

    let hidden = move || !shown.get();
    let aria_hidden = move || if shown.get() { "false" } else { "true" };
    view! {
        <div
            id="arena-draft-stage"
            class="arena-draft-stage"
            class:hidden=hidden
            aria-hidden=aria_hidden
            node_ref=stage_ref
        >
            <div
                class="arena-draft-handle"
                id="arena-draft-handle"
                role="button"
                data-i18n-aria="a11y.dragArenaScores"
                aria-label=tr.t("a11y.dragArenaScores")
                node_ref=handle_ref
            >
                <svg class="ic xs" aria-hidden="true">
                    <use href="#i-drag"></use>
                </svg>
                <span class="handle-label" data-i18n="overlay.handleLabel.arena" aria-hidden="true">
                    {tr.t("overlay.handleLabel.arena")}
                </span>
            </div>
            <div id="arena-draft-options" class="arena-draft-options">
                {move || options_view(body.get())}
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use hm_contract::types::UiText;

    use super::*;
    use crate::overlay::arena::tr_with;

    const ZH: &[(&str, &str)] = &[
        ("arena.offerRecommended", "推荐"),
        ("arena.lowDeckSample", "入组样本少"),
        ("arena.packageCellLabel", "整组"),
        ("arena.offerDrawnImpactLabel", "抽到影响"),
        ("arena.offerDeckImpactLabel", "对套牌影响"),
        ("arena.offerPickRateLabel", "选取率"),
        ("arena.offerPickRateHighLabel", "6+胜选取率"),
        ("meta.sampleN", "样本 {n}"),
        ("arena.redraftHint", "可考虑替换：{names}"),
        ("arena.missNoCandidates", "读不到候选"),
        ("arena.missRefHint", "可在主窗看高胜率选牌参考"),
        ("arena.offerNeedCloud", "开启云统计后显示评分"),
    ];

    fn stat(label: &str, value: &str, tone: Option<ArenaStatTone>) -> ArenaDraftStatVM {
        ArenaDraftStatVM {
            label: UiText::key(label),
            value: value.to_owned(),
            tone,
        }
    }

    fn four_stats(drawn: &str, drawn_tone: ArenaStatTone) -> Vec<ArenaDraftStatVM> {
        vec![
            stat("arena.offerDrawnImpactLabel", drawn, Some(drawn_tone)),
            stat(
                "arena.offerDeckImpactLabel",
                "—",
                Some(ArenaStatTone::Empty),
            ),
            stat("arena.offerPickRateLabel", "40.0%", None),
            stat(
                "arena.offerPickRateHighLabel",
                "—",
                Some(ArenaStatTone::Empty),
            ),
        ]
    }

    fn card(id: &str, recommended: bool, low: bool, package: Option<&str>) -> ArenaDraftWidgetVM {
        ArenaDraftWidgetVM {
            card_id: id.to_owned(),
            recommended,
            low_data: low,
            tip: UiText::raw(format!("{id} · 入组胜率")),
            sample: Some(UiText::with_vars(
                "meta.sampleN",
                [("n", UiText::raw("2.4k"))],
            )),
            stats: four_stats("1.20", ArenaStatTone::ImpactPos),
            package: package.map(str::to_owned),
        }
    }

    /// 线上字面量就是 CSS 类名：const 表与 serde 名逐个对拍（防契约改名漂移）。
    #[test]
    fn stat_tone_class_matches_wire_literal() {
        for tone in [
            ArenaStatTone::ImpactPos,
            ArenaStatTone::ImpactNeg,
            ArenaStatTone::ImpactMid,
            ArenaStatTone::Empty,
        ] {
            let wire = serde_json::to_value(tone).expect("序列化");
            assert_eq!(wire.as_str(), Some(stat_tone_class(tone)));
        }
    }

    /// TS `appendArenaStat`：value 类 = `value` + 色阶；正 ▲ 负 ▼，零与空不补形状；没有色阶只有 `value`。
    #[test]
    fn stat_cells_carry_tone_class_and_shape() {
        let tr = tr_with(ZH);
        let pos = stat_cell(
            tr,
            "zh-CN",
            &stat(
                "arena.offerDrawnImpactLabel",
                "1.20",
                Some(ArenaStatTone::ImpactPos),
            ),
        );
        assert_eq!(pos.label, "抽到影响");
        assert_eq!(pos.value, "1.20");
        assert_eq!(pos.class, "value impact-pos");
        assert_eq!(pos.shape, Some("shape good"));
        let neg = stat_cell(
            tr,
            "zh-CN",
            &stat("x", "-0.40", Some(ArenaStatTone::ImpactNeg)),
        );
        assert_eq!(
            (neg.class.as_str(), neg.shape),
            ("value impact-neg", Some("shape bad"))
        );
        let mid = stat_cell(
            tr,
            "zh-CN",
            &stat("x", "0.00", Some(ArenaStatTone::ImpactMid)),
        );
        assert_eq!((mid.class.as_str(), mid.shape), ("value impact-mid", None));
        let empty = stat_cell(tr, "zh-CN", &stat("x", "—", Some(ArenaStatTone::Empty)));
        assert_eq!(
            (empty.class.as_str(), empty.shape),
            ("value is-empty", None)
        );
        let plain = stat_cell(tr, "zh-CN", &stat("x", "40.0%", None));
        assert_eq!((plain.class.as_str(), plain.shape), ("value", None));
    }

    /// overlayArenaAssistDom ① ②：三张父卡各一格整组分（标签取词、数值照宿主原样，含「· 2/3」），推荐卡挂类与胶囊；
    /// 重抽中三选一下面再接一行建议。
    #[test]
    fn offer_stage_package_cells_and_redraft_line() {
        let tr = tr_with(ZH);
        let vm = ArenaDraftStageVM {
            kind: ArenaDraftStageKind::Offer,
            cards: vec![
                card("LEG_A", false, false, Some("52.3 / 47.0")),
                card("LEG_B", true, false, Some("57.0 / 56.0")),
                card("LEG_C", false, false, Some("54.5 / 54.0 · 2/3")),
            ],
            with_head: true,
            note: Some(UiText::raw("地下竞技场 · 全职业样本")),
            redraft: Some(UiText::with_vars(
                "arena.redraftHint",
                [("names", UiText::raw("弱卡一 ×2 · 弱卡二"))],
            )),
            miss: None,
        };
        let StageBody::Offer {
            widgets,
            note,
            redraft,
        } = stage_body(tr, "zh-CN", &vm)
        else {
            panic!("offer 支应画评分格");
        };
        assert_eq!(widgets.len(), 3, "三张父卡");
        let packages: Vec<_> = widgets.iter().map(|w| w.package.clone()).collect();
        assert_eq!(
            packages,
            [
                Some(("整组".to_owned(), "52.3 / 47.0".to_owned())),
                Some(("整组".to_owned(), "57.0 / 56.0".to_owned())),
                Some(("整组".to_owned(), "54.5 / 54.0 · 2/3".to_owned())),
            ]
        );
        assert_eq!(widgets[0].class, "arena-draft-card-widget");
        assert_eq!(widgets[0].badge, None);
        assert_eq!(widgets[1].class, "arena-draft-card-widget arena-offer-best");
        assert_eq!(widgets[1].badge.as_deref(), Some("推荐"));
        assert_eq!(widgets[1].tip.as_deref(), Some("LEG_B · 入组胜率"));
        let labels: Vec<_> = widgets[0].stats.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(
            labels,
            ["抽到影响", "对套牌影响", "选取率", "6+胜选取率"],
            "四格顺序即 DOM 顺序"
        );
        assert_eq!(note.as_deref(), Some("地下竞技场 · 全职业样本"));
        let line = redraft.expect("重抽中舞台缺「可考虑替换」一行");
        assert!(
            line.contains("弱卡一 ×2") && line.contains("弱卡二"),
            "{line}"
        );
        assert!(line.contains("可考虑替换"), "措辞必须是建议：{line}");
    }

    /// overlayR7Dom IR2-F-17：低样本格的格头行右侧写「入组样本少」、整块挂低样本类；三格里有一格要头行就三格都出，
    /// 没有样本量的那张左侧留空串。不出头行时一格都不出。
    #[test]
    fn low_sample_head_rows() {
        let tr = tr_with(ZH);
        let mut low = card("LOOT_062", false, true, None);
        low.sample = Some(UiText::with_vars(
            "meta.sampleN",
            [("n", UiText::raw("5.9k"))],
        ));
        let mut bare = card("CS2_033", false, false, None);
        bare.sample = None;
        let mut vm = ArenaDraftStageVM {
            kind: ArenaDraftStageKind::Offer,
            cards: vec![card("CS2_029", false, false, None), bare, low],
            with_head: true,
            ..ArenaDraftStageVM::default()
        };
        let StageBody::Offer { widgets, .. } = stage_body(tr, "zh-CN", &vm) else {
            panic!("offer 支");
        };
        let heads: Vec<_> = widgets.iter().map(|w| w.head.clone()).collect();
        assert_eq!(
            heads,
            [
                Some(CardHead {
                    sample: "样本 2.4k".to_owned(),
                    low: None
                }),
                Some(CardHead {
                    sample: String::new(),
                    low: None
                }),
                Some(CardHead {
                    sample: "样本 5.9k".to_owned(),
                    low: Some("入组样本少".to_owned())
                }),
            ]
        );
        assert_eq!(
            widgets[2].class,
            "arena-draft-card-widget arena-offer-low-data"
        );
        assert!(
            widgets.iter().all(|w| w.package.is_none()),
            "普通三选一没有整组分格"
        );

        vm.with_head = false;
        let StageBody::Offer { widgets, .. } = stage_body(tr, "zh-CN", &vm) else {
            panic!("offer 支");
        };
        assert!(widgets.iter().all(|w| w.head.is_none()));
    }

    /// overlayArenaAssistDom ③ ④ + overlayR5Dom IR-F-17：改牌阶段只画建议行；建议没了退回原因胶囊（原因全文由宿主给，
    /// 统计全缺时不带参考榜指引）；空提示不挂属性。
    #[test]
    fn redraft_and_miss_kinds() {
        let tr = tr_with(ZH);
        let redraft = ArenaDraftStageVM {
            kind: ArenaDraftStageKind::Redraft,
            redraft: Some(UiText::with_vars(
                "arena.redraftHint",
                [("names", UiText::raw("弱卡一 ×2"))],
            )),
            ..ArenaDraftStageVM::default()
        };
        assert_eq!(
            stage_body(tr, "zh-CN", &redraft),
            StageBody::Redraft("可考虑替换：弱卡一 ×2".to_owned())
        );
        // 宿主保证 redraft 支必有建议行；真缺了不在前端改判
        let hollow = ArenaDraftStageVM {
            kind: ArenaDraftStageKind::Redraft,
            ..ArenaDraftStageVM::default()
        };
        assert_eq!(stage_body(tr, "zh-CN", &hollow), StageBody::Empty);

        let miss = ArenaDraftStageVM {
            kind: ArenaDraftStageKind::Miss,
            miss: Some(UiText {
                parts: Some(vec![
                    UiText::key("arena.missNoCandidates"),
                    UiText::key("arena.missRefHint"),
                ]),
                sep: Some(" · ".to_owned()),
                ..UiText::default()
            }),
            ..ArenaDraftStageVM::default()
        };
        assert_eq!(
            stage_body(tr, "zh-CN", &miss),
            StageBody::Miss("读不到候选 · 可在主窗看高胜率选牌参考".to_owned())
        );
        let stats_off = ArenaDraftStageVM {
            kind: ArenaDraftStageKind::Miss,
            miss: Some(UiText::key("arena.offerNeedCloud")),
            ..ArenaDraftStageVM::default()
        };
        assert_eq!(
            stage_body(tr, "zh-CN", &stats_off),
            StageBody::Miss("开启云统计后显示评分".to_owned())
        );
        // 契约缺省值就是原因胶囊支
        assert_eq!(
            stage_body(tr, "zh-CN", &ArenaDraftStageVM::default()),
            StageBody::Miss(String::new())
        );

        let mut silent = card("X", false, false, None);
        silent.tip = UiText::raw("");
        assert_eq!(
            widget(tr, "zh-CN", &silent, false).tip,
            None,
            "空提示摘属性（TS setTip(el, '')）"
        );
    }

    /// C-57：与节点上当前值比——拖动把 left / top 改到别处、宿主拒写（设置值没变）时照样写回设置值（TS 1.5 s 后弹回）；
    /// 当前值相同的属性不写。几何同 TS：1.4H × H，没拖过（{-1,-1}）水平居中。
    #[test]
    fn stage_style_writes_compare_with_current_dom() {
        let never = OverlayPixelPos {
            x: -1.0,
            y: -1.0,
            anchor: None,
        };
        let g = stage_geom(1920.0, 1080.0, Some(&never));
        assert_eq!((g.w, g.h, g.x, g.y), (1512.0, 1080.0, 204.0, 0.0));
        assert_eq!(stage_geom(1920.0, 1080.0, None), g, "首帧前同缺省居中");
        let dom = |left: &'static str| {
            move |prop: &str| match prop {
                "width" => "1512px".to_owned(),
                "height" => "1080px".to_owned(),
                "left" => left.to_owned(),
                "top" => "0px".to_owned(),
                _ => String::new(),
            }
        };
        assert!(style_writes(g, dom("204px")).is_empty(), "同值不写");
        assert_eq!(
            style_writes(g, dom("640px")),
            [("left", "204px".to_owned())],
            "拖到别处、设置没变：写回设置值"
        );
        assert_eq!(
            style_writes(g, |_: &str| String::new()).len(),
            4,
            "首次落位四项都写"
        );
        let dragged = OverlayPixelPos {
            x: 640.0,
            y: 40.0,
            anchor: None,
        };
        assert_eq!(
            style_writes(stage_geom(1920.0, 1080.0, Some(&dragged)), dom("204px")),
            [("left", "640px".to_owned()), ("top", "40px".to_owned())]
        );
    }

    /// C-57（A10 由源码锁改行为）：落位先问指针——拖动中整轮不写、也不消费待回显；松手到回显之间按提交值落位；首帧前
    /// 不问待回显、按缺省居中；与节点当前值比（不按上次写入值去重：拖到别处、设置没变时写回设置值）。
    #[test]
    fn stage_layout_waits_for_pointer_and_pending_echo() {
        let saved = OverlayPixelPos {
            x: 10.0,
            y: 20.0,
            anchor: None,
        };
        let committed = OverlayPixelPos {
            x: 640.0,
            y: 40.0,
            anchor: None,
        };
        let blank = |_: &str| String::new();
        let input = || (1920.0, 1080.0, Some(saved.clone()));

        let asked = std::cell::Cell::new(0);
        let held = stage_layout(
            input(),
            || true,
            |s| {
                asked.set(asked.get() + 1);
                s
            },
            blank,
        );
        assert!(held.is_empty(), "拖动中不写");
        assert_eq!(asked.get(), 0, "拖动中不消费待回显");

        let target = style_writes(stage_geom(1920.0, 1080.0, Some(&committed)), blank);
        let echo = stage_layout(
            input(),
            || false,
            |s| {
                assert_eq!(s, saved, "问待回显时带的是设置值");
                committed.clone()
            },
            blank,
        );
        assert_eq!(echo, target, "松手到回显之间用提交值");

        let on_screen = |prop: &str| {
            target
                .iter()
                .find(|(p, _)| *p == prop)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        };
        assert!(
            stage_layout(input(), || false, |_| committed.clone(), on_screen).is_empty(),
            "当前值已是目标：不写"
        );
        assert_eq!(
            stage_layout(input(), || false, |s| s, on_screen),
            style_writes(stage_geom(1920.0, 1080.0, Some(&saved)), on_screen),
            "回显后 / 超时：按设置值、与当前值比后写回"
        );

        assert_eq!(
            stage_layout(
                (1920.0, 1080.0, None),
                || false,
                |_| unreachable!("首帧前不问待回显"),
                blank
            ),
            style_writes(stage_geom(1920.0, 1080.0, None), blank),
            "首帧前按缺省居中"
        );
    }

    /// C-49（P4，A10 由源码锁改行为）：本张没有样本量时 `span.sample` 不写文本节点（TS 无子节点）。
    #[test]
    fn empty_sample_writes_no_text_node() {
        assert_eq!(sample_text(String::new()), None);
        assert_eq!(sample_text("12 局".to_owned()), Some("12 局".to_owned()));
    }

    /// 几何写法同 TS 模板串 `${n}px`：整数不带小数点、负数照写（舞台默认居中可为负）。
    #[test]
    fn px_follows_js_number_text() {
        assert_eq!(px(1512.0), "1512px");
        assert_eq!(px(-216.0), "-216px");
        assert_eq!(px(12.5), "12.5px");
        assert_eq!(px(0.0), "0px");
    }
}
