//! 全屏三选一舞台 `#arena-draft-stage`：候选评分、重抽建议与原因提示。
//!
//! 内容只读 `ArenaDraftVM.stage`；显隐读 `OverlayVM.panels.arenaStage`（选秀进行中且不在对局）再叠热键收起
//! （全屏层的竞技场热键控制舞台显隐）。几何与格内字号由前端计算：
//! 舞台宽高 = 1.4H × H、落位按 `overlayPosArena`（`arena_draft_stage_rect` / `arena_draft_stage_pos`），字号倍率 =
//! 字号 × 悬浮层大小（`overlay_stage_scale`），全部经 CSSOM 写在舞台根节点上（CSP 不许 `style="…"`）。
//! 拖柄的拖动与设置写回归 `drag::bind_stage_drag`；落位先检查 `pointer_held`
//! （拖动中整帧不碰）、再过待回显（松手到回显之间用提交值；宿主拒写 / 夹取时 1.5 s 后回到设置值），写之前与行内样式
//! 当前值比（拖动直接改过 left / top，不能按「上次写入值」去重）。

use hm_contract::arena_draft::{
    ArenaDraftStageKind, ArenaDraftStageVM, ArenaDraftStatVM, ArenaDraftWidgetVM, ArenaStatTone,
};
use hm_contract::types::OverlayPixelPos;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::Element;

use super::{text, text_opt};
use crate::i18n::Tr;
use crate::overlay::ctx::{use_overlay, PanelName};
use crate::overlay::dom::dom_svg_use;
use crate::overlay::drag::{bind_stage_drag, pending_pixel_untracked, pointer_held, StageKey};
use crate::overlay::geometry::{
    arena_draft_stage_pos, arena_draft_stage_rect, overlay_stage_scale,
};
use crate::overlay::layout::{px, use_viewport};
use crate::overlay::stage::{append_miss_chip, dom_el, dom_text, dom_tip};
use crate::pages::js_num;

/// 拖过的舞台夹进视口时至少保留 60 像素可抓取区域。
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
    /// 形状通道：正 ▲ `shape good`、负 ▼ `shape bad`，其余不补。
    pub shape: Option<&'static str>,
}

/// 格头行（`.arena-draft-card-head`）：样本量由宿主给出，缺失时仍保留对齐用的空节点。
#[derive(Clone, Debug, PartialEq)]
pub(super) struct CardHead {
    /// 「样本 2.4k」；本张没有样本量时为空串（节点照留，三格行高一致）
    pub sample: String,
}

/// 一张父卡（`.arena-draft-card-widget`）。
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Widget {
    /// 候选卡牌 ID（供面板与舞台双向协同高亮识别；舞台本身维持 `pointer-events: none` 穿透）
    pub card_id: String,
    /// 卡名（供 `#hm-pool-tooltip` 异步加载期间立即展示标题，不退回空头或 "Related"）
    pub name: String,
    /// `arena-draft-card-widget` + `arena-offer-best`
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
    /// 样本偏少告警标签
    pub low_data: Option<String>,
    /// 实时套牌协同张数标签
    pub synergy: Option<String>,
    /// 选英雄阶段的职业策略短评
    pub hero_tip: Option<String>,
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
        ArenaStatTone::TierS => "tier-s",
        ArenaStatTone::TierA => "tier-a",
        ArenaStatTone::TierB => "tier-b",
        ArenaStatTone::TierC => "tier-c",
        ArenaStatTone::TierD => "tier-d",
        ArenaStatTone::TierE => "tier-e",
    }
}

/// 按宿主色档补形状：`impact-pos` 用 `good`，`impact-neg` 用 `bad`，其余不补。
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

fn widget(
    tr: Tr,
    lang: &str,
    w: &ArenaDraftWidgetVM,
    with_head: bool,
    offer_name: Option<&str>,
) -> Widget {
    let mut class = String::from("arena-draft-card-widget");
    if w.recommended {
        class.push_str(" arena-offer-best");
    }
    let tip = text_opt(tr, lang, Some(&w.tip));
    let name = offer_name
        .filter(|s| !s.is_empty())
        .or_else(|| {
            tip.as_deref()
                .and_then(|t| t.lines().next())
                .and_then(|t| t.split(" · ").next())
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_default()
        .to_owned();
    Widget {
        card_id: w.card_id.clone(),
        name,
        class,
        tip,
        badge: w.recommended.then(|| tr.get("arena.offerRecommended")),
        head: with_head.then(|| CardHead {
            sample: w
                .sample
                .as_ref()
                .map(|s| text(tr, lang, s))
                .unwrap_or_default(),
        }),
        stats: w.stats.iter().map(|s| stat_cell(tr, lang, s)).collect(),
        package: w
            .package
            .clone()
            .map(|value| (tr.get("arena.packageCellLabel"), value)),
        low_data: (w.low_data == Some(true)).then(|| tr.get("arena.lowDataBadge")),
        synergy: w
            .synergy_count
            .filter(|&n| n > 0)
            .map(|n| tr.fmt("arena.synergyCount", &[("n", &n.to_string())])),
        hero_tip: text_opt(tr, lang, w.hero_tip.as_ref()),
    }
}

/// `ArenaDraftStageVM` 转换为舞台内容。分支由宿主指定，Redraft 消费建议、Miss 消费原因；
/// 真缺了 redraft 行就留空（不在前端改判成原因胶囊——那是宿主口径）。
#[cfg(test)]
pub(super) fn stage_body(tr: Tr, lang: &str, vm: &ArenaDraftStageVM) -> StageBody {
    stage_body_with_offer(tr, lang, vm, &[])
}

fn stage_body_with_offer(
    tr: Tr,
    lang: &str,
    vm: &ArenaDraftStageVM,
    offer_cards: &[crate::overlay::OvlOfferCard],
) -> StageBody {
    match vm.kind {
        ArenaDraftStageKind::Offer => StageBody::Offer {
            widgets: vm
                .cards
                .iter()
                .map(|w| {
                    let offer_name = offer_cards
                        .iter()
                        .find(|c| c.card_id == w.card_id)
                        .map(|c| c.name.as_str());
                    widget(tr, lang, w, vm.with_head, offer_name)
                })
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

/// 舞台根节点的几何：宽、高与左上角坐标。
#[derive(Clone, Copy, Debug, PartialEq)]
struct StageGeom {
    w: f64,
    h: f64,
    x: f64,
    y: f64,
}

/// 舞台几何：宽高 1.4H × H，落位按 `pos`（已过待回显；`None` = 首帧前，用缺省居中）。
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

/// 要改写的行内样式（属性、值）：与节点当前值相同则不写；拖拽可能已直接改过 left / top，
/// 若宿主拒写而设置值未变，只比较上次计算值会漏掉应有的写回。
fn style_writes(g: StageGeom, current: impl Fn(&str) -> String) -> Vec<(&'static str, String)> {
    [("width", g.w), ("height", g.h), ("left", g.x), ("top", g.y)]
        .into_iter()
        .map(|(prop, v)| (prop, px(v)))
        .filter(|(prop, v)| current(prop) != *v)
        .collect()
}

/// 一轮落位要改写的行内样式：先问 `held`（拖动 / 拉伸中整轮不碰，也不动待回显；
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

/// `span.sample` 的子节点：无样本量时不写文本节点；模型仍用空串表示，头行节点保留。
fn sample_text(sample: String) -> Option<String> {
    (!sample.is_empty()).then_some(sample)
}

#[inline(never)]
fn sync_stage_options(host: &Element, body: &StageBody) {
    host.set_text_content(None);
    let Some(doc) = host.owner_document() else {
        return;
    };
    match body {
        StageBody::Empty => {}
        StageBody::Offer {
            widgets,
            note,
            redraft,
        } => {
            for w in widgets {
                let Some(sec) = dom_el(&doc, "section", &w.class) else {
                    continue;
                };
                let _ = sec.set_attribute("data-card-side", "me");
                if !w.card_id.is_empty() {
                    let _ = sec.set_attribute("data-card-id", &w.card_id);
                }
                if !w.name.is_empty() {
                    let _ = sec.set_attribute("data-card-name", &w.name);
                }
                dom_tip(&sec, w.tip.as_deref());
                if let Some(b) = &w.badge {
                    if let Some(badge_el) = dom_text(&doc, "div", "arena-draft-card-badge", b) {
                        if let Some(sh) = dom_el(&doc, "span", "shape good") {
                            let _ = sh.set_attribute("aria-hidden", "true");
                            let _ = badge_el.append_child(&sh);
                        }
                        let _ = sec.append_child(&badge_el);
                    }
                }
                if let Some(stats_el) = dom_el(&doc, "div", "arena-draft-card-stats") {
                    if let Some(h) = &w.head {
                        if let Some(head_el) = dom_el(&doc, "div", "arena-draft-card-head") {
                            let sample_el = match sample_text(h.sample.clone()) {
                                Some(txt) => dom_text(&doc, "span", "sample", &txt),
                                None => dom_el(&doc, "span", "sample"),
                            };
                            if let Some(sp) = sample_el {
                                let _ = head_el.append_child(&sp);
                            }
                            if w.low_data.is_some() || w.synergy.is_some() {
                                if let Some(tags) = dom_el(&doc, "span", "arena-draft-head-tags") {
                                    if let Some(syn) = &w.synergy {
                                        if let Some(pill) =
                                            dom_el(&doc, "span", "arena-draft-synergy-pill")
                                        {
                                            if let Some(ic) =
                                                dom_svg_use(&doc, "ic xs", "#i-sparkle")
                                            {
                                                let _ = pill.append_child(&ic);
                                            }
                                            if let Some(t) = dom_text(&doc, "span", "", syn) {
                                                let _ = pill.append_child(&t);
                                            }
                                            let _ = tags.append_child(&pill);
                                        }
                                    }
                                    if let Some(warn) = &w.low_data {
                                        if let Some(pill) =
                                            dom_el(&doc, "span", "arena-draft-low-data")
                                        {
                                            if let Some(ic) =
                                                dom_svg_use(&doc, "ic xs", "#i-warn-f")
                                            {
                                                let _ = pill.append_child(&ic);
                                            }
                                            if let Some(t) = dom_text(&doc, "span", "", warn) {
                                                let _ = pill.append_child(&t);
                                            }
                                            let _ = tags.append_child(&pill);
                                        }
                                    }
                                    let _ = head_el.append_child(&tags);
                                }
                            }
                            let _ = stats_el.append_child(&head_el);
                        }
                    }
                    for c in &w.stats {
                        if let Some(row) = dom_el(&doc, "div", "arena-draft-stat") {
                            if let Some(lbl) = dom_text(&doc, "span", "label", &c.label) {
                                let _ = row.append_child(&lbl);
                            }
                            if let Some(val) = dom_text(&doc, "span", &c.class, &c.value) {
                                if let Some(sh_cls) = c.shape {
                                    if let Some(sh) = dom_el(&doc, "span", sh_cls) {
                                        let _ = sh.set_attribute("aria-hidden", "true");
                                        let _ = val.append_child(&sh);
                                    }
                                }
                                let _ = row.append_child(&val);
                            }
                            let _ = stats_el.append_child(&row);
                        }
                    }
                    if let Some((label, value)) = &w.package {
                        if let Some(row) =
                            dom_el(&doc, "div", "arena-draft-stat arena-draft-package")
                        {
                            if let Some(lbl) = dom_text(&doc, "span", "label", label) {
                                let _ = row.append_child(&lbl);
                            }
                            if let Some(val) = dom_text(&doc, "span", "value", value) {
                                let _ = row.append_child(&val);
                            }
                            let _ = stats_el.append_child(&row);
                        }
                    }
                    if let Some(tip_txt) = &w.hero_tip {
                        if let Some(ht) = dom_text(&doc, "div", "arena-draft-hero-tip", tip_txt) {
                            let _ = stats_el.append_child(&ht);
                        }
                    }
                    let _ = sec.append_child(&stats_el);
                }
                let _ = host.append_child(&sec);
            }
            if let Some(t) = note {
                if let Some(n) = dom_text(&doc, "div", "arena-draft-note", t) {
                    let _ = host.append_child(&n);
                }
            }
            if let Some(t) = redraft {
                if let Some(r) = dom_text(&doc, "div", "arena-draft-redraft", t) {
                    let _ = r.set_attribute("role", "status");
                    let _ = host.append_child(&r);
                }
            }
        }
        StageBody::Redraft(t) => {
            if let Some(r) = dom_text(&doc, "div", "arena-draft-redraft", t) {
                let _ = r.set_attribute("role", "status");
                let _ = host.append_child(&r);
            }
        }
        StageBody::Miss(t) => append_miss_chip(&doc, host, t),
    }
}

/// 舞台根节点（`ArenaStage` 组件体）。
pub(super) fn stage_root() -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let frame = ctx.frame;
    let ui = ctx.ui;
    let solo = ctx.solo;

    // 全屏层且宿主允许选秀舞台时保持内容更新；独立窗不启用舞台，热键隐藏不改变 active。
    // 内容仍按 active 跟帧；热键再次显示时无需等下一帧才更新。
    let active = crate::state::memo(move |_| {
        solo.is_none()
            && frame
                .overlay
                .with(|o| o.as_ref().is_some_and(|o| o.panels.arena_stage))
    });
    let shown =
        crate::state::memo(move |_| active.get() && !ui.panel_hidden_by_hotkey(PanelName::Arena));

    // 舞台启用时跟宿主 VM 更新；停用时保留上一份内容。
    let body = crate::state::memo(move |prev: Option<&StageBody>| {
        if active.get() {
            let fresh = frame.arena_draft.with(|d| {
                d.as_ref().map(|d| {
                    frame.hs.with(|hs| {
                        let offer = hs
                            .as_ref()
                            .and_then(|h| h.arena_offer.as_ref())
                            .map_or(&[][..], |o| o.cards.as_slice());
                        frame
                            .lang
                            .with(|lang| stage_body_with_offer(tr, lang, &d.stage, offer))
                    })
                })
            });
            if let Some(body) = fresh {
                return body;
            }
        }
        prev.cloned().unwrap_or_default()
    });

    // 落位输入跟踪启用状态、视口与 `overlayPosArena`，未变的输入不通知下游。
    let viewport = use_viewport();
    let input = crate::state::memo(move |_| {
        if !active.get() {
            return None;
        }
        let vp = viewport.get();
        let saved = frame
            .settings
            .with(|s| s.as_ref().map(|s| s.overlay_pos_arena.clone()));
        Some((vp.w, vp.h, saved))
    });
    // 格内字号倍率 = 字号 × 悬浮层大小
    let font_scale = crate::state::memo(move |_| {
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
    let opts_ref = NodeRef::<leptos::html::Div>::new();
    bind_stage_drag(StageKey::Arena, stage_ref, handle_ref);
    crate::state::fx(move |_| {
        let b = body.get();
        if let Some(el) = opts_ref.get() {
            let host: Element = el.into();
            sync_stage_options(&host, &b);
        }
    });
    let on_over = move |ev: web_sys::PointerEvent| {
        let Some(id) = ev
            .target()
            .and_then(|t| t.dyn_into::<Element>().ok())
            .and_then(|el| el.closest(".arena-draft-card-stats").ok().flatten())
            .and_then(|stats| stats.parent_element())
            .and_then(|sec| sec.get_attribute("data-card-id"))
            .filter(|id| !id.is_empty())
        else {
            return;
        };
        ui.arena_stage_hover.set(Some(id));
    };
    let on_out = move |ev: web_sys::PointerEvent| {
        let Some(stats) = ev
            .target()
            .and_then(|t| t.dyn_into::<Element>().ok())
            .and_then(|el| el.closest(".arena-draft-card-stats").ok().flatten())
        else {
            return;
        };
        let inside = ev
            .related_target()
            .and_then(|rt| rt.dyn_into::<web_sys::Node>().ok())
            .is_some_and(|rt| stats.contains(Some(&rt)));
        if inside {
            return;
        }
        let leave_id = stats
            .parent_element()
            .and_then(|sec| sec.get_attribute("data-card-id"))
            .unwrap_or_default();
        ui.arena_stage_hover.update(|cur| {
            if cur.as_deref() == Some(leave_id.as_str()) {
                *cur = None;
            }
        });
    };

    // 停用时不改舞台 style；拖动期间位置由指针操作处理。
    // （`pointer_held` 早退，同时订阅拖拽纪元：松手提交、待回显超时都会再排一次）；松手到回显之间用提交值，宿主拒写 /
    // 夹取时超时后回到设置值（1.5 s）；写入前比较节点当前样式，相同则不写。
    crate::state::fx(move |_| {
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
    crate::state::fx(move |prev: Option<Option<f64>>| {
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

    let package_popup = crate::state::memo(move |_| {
        active.get()
            && frame.arena_draft.with(|d| {
                d.as_ref()
                    .is_some_and(|d| d.stage.package_popup == Some(true))
            })
    });
    let hidden = move || !shown.get();
    let aria_hidden = move || if shown.get() { "false" } else { "true" };
    view! {
        <div
            id="arena-draft-stage"
            class="arena-draft-stage"
            class:hidden=hidden
            class:is-package-popup=move || package_popup.get()
            aria-hidden=aria_hidden
            node_ref=stage_ref
        >
            <div
                class="arena-draft-handle"
                id="arena-draft-handle"
                role="button"
                tabindex="0"
                data-i18n-aria="a11y.dragArenaScores"
                aria-label=tr.t("a11y.dragArenaScores")
                title=tr.t("a11y.dragArenaScores")
                node_ref=handle_ref
            >
                <svg class="ic xs" aria-hidden="true">
                    <use href="#i-drag"></use>
                </svg>
                <span class="handle-label" data-i18n="overlay.handleLabel.arena" aria-hidden="true">
                    {tr.t("overlay.handleLabel.arena")}
                </span>
            </div>
            <div
                id="arena-draft-options"
                class="arena-draft-options"
                on:pointerover=on_over
                on:pointerout=on_out
                node_ref=opts_ref
            ></div>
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
        ("arena.packageCellLabel", "整组"),
        ("arena.offerDrawnImpactLabel", "抽到影响"),
        ("arena.offerDeckImpactLabel", "对套牌影响"),
        ("arena.offerPickRateLabel", "选取率"),
        ("arena.pickRateAtWins", "{n}+胜选取率"),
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
                "-0.40",
                Some(ArenaStatTone::ImpactNeg),
            ),
            stat("arena.offerPickRateLabel", "40.0%", None),
            ArenaDraftStatVM {
                label: UiText::with_vars("arena.pickRateAtWins", [("n", UiText::raw("6"))]),
                value: "12.5%".to_owned(),
                tone: None,
            },
        ]
    }

    fn card(id: &str, recommended: bool, package: Option<&str>) -> ArenaDraftWidgetVM {
        ArenaDraftWidgetVM {
            card_id: id.to_owned(),
            recommended,
            tip: UiText::raw(format!("{id} · 入组胜率")),
            sample: Some(UiText::with_vars(
                "meta.sampleN",
                [("n", UiText::raw("2.4k"))],
            )),
            stats: four_stats("1.20", ArenaStatTone::ImpactPos),
            package: package.map(str::to_owned),
            low_data: None,
            synergy_count: None,
            hero_tip: None,
        }
    }

    /// 线上字面量就是 CSS 类名：const 表与 serde 名逐个对拍（防契约改名漂移）。
    #[test]
    fn stat_tone_class_matches_wire_literal() {
        for tone in [
            ArenaStatTone::ImpactPos,
            ArenaStatTone::ImpactNeg,
            ArenaStatTone::ImpactMid,
            ArenaStatTone::TierS,
            ArenaStatTone::TierA,
            ArenaStatTone::TierB,
            ArenaStatTone::TierC,
            ArenaStatTone::TierD,
            ArenaStatTone::TierE,
        ] {
            let wire = serde_json::to_value(tone).expect("序列化");
            assert_eq!(wire.as_str(), Some(stat_tone_class(tone)));
        }
    }

    /// 数值类由 `value` 与色档组成；正 ▲ 负 ▼，零不补形状，缺色档时只留 `value`。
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
        let plain = stat_cell(tr, "zh-CN", &stat("x", "40.0%", None));
        assert_eq!((plain.class.as_str(), plain.shape), ("value", None));
    }

    /// 三张父卡各有一格整组分（标签取词、数值保留宿主文本，含「· 2/3」），推荐卡挂类与胶囊；
    /// 重抽中三选一下面再接一行建议。
    #[test]
    fn offer_stage_package_cells_and_redraft_line() {
        let tr = tr_with(ZH);
        let vm = ArenaDraftStageVM {
            kind: ArenaDraftStageKind::Offer,
            cards: vec![
                card("LEG_A", false, Some("52.3 / 47.0")),
                card("LEG_B", true, Some("57.0 / 56.0")),
                card("LEG_C", false, Some("54.5 / 54.0 · 2/3")),
            ],
            with_head: true,
            note: Some(UiText::raw("地下竞技场 · 全职业样本")),
            redraft: Some(UiText::with_vars(
                "arena.redraftHint",
                [("names", UiText::raw("弱卡一 ×2 · 弱卡二"))],
            )),
            miss: None,
            package_popup: None,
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

    /// 宿主 `with_head` 为真时三格都出头行，没有样本量的那张留空串；低样本的格照常只写样本量、
    /// 不挂标记或修饰类。不出头行时一格都不出。
    #[test]
    fn low_sample_head_rows() {
        let tr = tr_with(ZH);
        let mut low = card("LOOT_062", false, None);
        low.sample = Some(UiText::with_vars(
            "meta.sampleN",
            [("n", UiText::raw("5.9k"))],
        ));
        let mut bare = card("CS2_033", false, None);
        bare.sample = None;
        let mut vm = ArenaDraftStageVM {
            kind: ArenaDraftStageKind::Offer,
            cards: vec![card("CS2_029", false, None), bare, low],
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
                }),
                Some(CardHead {
                    sample: String::new(),
                }),
                Some(CardHead {
                    sample: "样本 5.9k".to_owned(),
                }),
            ]
        );
        assert_eq!(
            widgets[2].class, "arena-draft-card-widget",
            "低样本不挂修饰类"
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

    /// 宿主 Redraft 分支画建议行，Miss 分支画原因胶囊；前端不按建议是否缺失重判分支（原因全文由宿主给，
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

        let mut silent = card("X", false, None);
        silent.tip = UiText::raw("");
        assert_eq!(
            widget(tr, "zh-CN", &silent, false, None).tip,
            None,
            "空提示摘除对应属性"
        );
    }

    /// 拖动提交写的形状：像素 + 舞台类相对居中缺省的锚点（1920×1080 下舞台宽 1512）。
    fn dropped_at(x: f64, y: f64) -> OverlayPixelPos {
        use crate::overlay::geometry::{overlay_anchor_from_pixel, AnchorMode, Xy};
        let anchor =
            overlay_anchor_from_pixel(Xy { x, y }, 1512.0, 1920.0, 1080.0, AnchorMode::Center);
        OverlayPixelPos {
            x,
            y,
            anchor: Some(anchor),
        }
    }

    /// 拖动已改 left / top 而设置仍旧时，按当前节点值计算需要写回的属性；
    /// 当前值相同则不写。舞台尺寸为 1.4H × H，未拖过（{-1,-1}）时水平居中。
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
        let dragged = dropped_at(640.0, 40.0);
        assert_eq!(
            style_writes(stage_geom(1920.0, 1080.0, Some(&dragged)), dom("204px")),
            [("left", "640px".to_owned()), ("top", "40px".to_owned())]
        );
    }

    /// C-57（A10 由源码锁改行为）：落位先问指针——拖动中整轮不写、也不消费待回显；松手到回显之间按提交值落位；首帧前
    /// 不问待回显、按缺省居中；与节点当前值比（不按上次写入值去重：拖到别处、设置没变时写回设置值）。
    #[test]
    fn stage_layout_waits_for_pointer_and_pending_echo() {
        let saved = dropped_at(10.0, 20.0);
        let committed = dropped_at(640.0, 40.0);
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

    /// 无样本量时 `span.sample` 不生成文本节点。
    #[test]
    fn empty_sample_writes_no_text_node() {
        assert_eq!(sample_text(String::new()), None);
        assert_eq!(sample_text("12 局".to_owned()), Some("12 局".to_owned()));
    }

    /// CSS 像素值沿用 JavaScript 数字文本格式：整数无小数点，负值保留（默认居中位置可为负）。
    #[test]
    fn px_follows_js_number_text() {
        assert_eq!(px(1512.0), "1512px");
        assert_eq!(px(-216.0), "-216px");
        assert_eq!(px(12.5), "12.5px");
        assert_eq!(px(0.0), "0px");
    }

    #[test]
    fn arena_stage_widgets_carry_card_name_from_offer_or_tip_fallback() {
        let tr = tr_with(&[]);
        let mut c1 = card("CS2_029", true, Some("54.2%"));
        c1.tip = UiText::raw("Fireball Tip");
        let mut c2 = card("CS2_032", false, Some("51.0%"));
        c2.tip = UiText::raw("Flamestrike\nMore details");
        let mut c3 = card("EX1_559", false, None);
        c3.tip = UiText::raw("");
        let vm = ArenaDraftStageVM {
            kind: ArenaDraftStageKind::Offer,
            cards: vec![c1, c2, c3],
            ..ArenaDraftStageVM::default()
        };
        let offer = vec![crate::overlay::OvlOfferCard {
            card_id: "CS2_029".to_owned(),
            name: "火球术".to_owned(),
            cost: 4,
            rarity: None,
            wr: None,
            wr_tone: None,
            recommended: None,
            is_package_card: None,
        }];
        let StageBody::Offer { widgets, .. } = stage_body_with_offer(tr, "zh-CN", &vm, &offer)
        else {
            panic!("expected offer");
        };
        assert_eq!(widgets[0].name, "火球术");
        assert_eq!(widgets[1].name, "Flamestrike");
        assert_eq!(widgets[2].name, "");
    }
}
