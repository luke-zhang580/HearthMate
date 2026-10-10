//! 对手面板头部（TS `opp.ts` `renderOppPanel` 的头部段 + `ui.ts` `renderSubChips`；骨架 `overlay.html` 2275–2340）。
//!
//! - 标题行：职业点（`data-klass` + 职业名提示）、标题「对手」、锁 / 解锁角标（点击由 w4-tools 的全局委托处理）、
//!   血量胶囊宿主 `#opp-hp`（内容是 w4-opp-b 的 `HeroHpPills`）；
//! - 副标题行：`#opp-sub` 的 chip（宿主 `OppPanelVM.chips`，按 DOM 顺序）与完整提示（`OppPanelVM.subTip`）、工具条
//!   （w4-tools 的 `PanelTools`）。
//!
//! chip 放不下时按 `prio` 从小到大删（疑似套路 1 → 历史交手 2 → 昵称 3 → 职业 4，D2-04）。这是只能前端做的排版：
//! 要量真实宽度。TS 的做法原样照搬——先全部挂上，宽度量得到（面板在屏上）才逐枚摘掉，直到 `scrollWidth ≤ clientWidth`；
//! 删减次序与判停是纯函数 [`trim_chips`]（原生单测），量与摘在 [`paint_chips`]。chip 节点由这里直接建（同 TS
//! `replaceChildren` + `createElement`），`#opp-sub` 在视图里不挂子节点，tachys 不会碰它们。

use std::cell::RefCell;

use hm_contract::opp_panel::{OppSubChipKind, OppSubChipVM};
use leptos::prelude::*;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use super::super::ctx::{use_overlay, PanelName};
use super::super::hud::{HeroHpPills, Side};
use super::super::layout::{on_frame, request_refit, track_settled, use_viewport};
use super::super::tools::PanelTools;
use super::ui;
use crate::i18n::Tr;

const SVG_NS: &str = "http://www.w3.org/2000/svg";

thread_local! {
    /// `#opp-sub` 的实际宽度（取整 px，[`observe_sub_width`] 的 ResizeObserver 写入）。落位引擎改面板宽的路径不止
    /// 「对手面板尺寸」设置一条（推帧、拖拽、缩放、客户区），且量宽必须在新宽落位之后：只跟设置时先量后落位，
    /// 拉宽后摘掉的 chip 补不回来（A10-W-09 实测 280 → 420 仍 2 枚；TS 每次整建都重删所以没这个问题，#66）。
    static SUB_WIDTH: ArcRwSignal<i32> = ArcRwSignal::new(0);
    static SUB_RO: RefCell<Option<web_sys::ResizeObserver>> = const { RefCell::new(None) };
}

/// 观察 `#opp-sub` 的宽度：宽度真变了才写 [`SUB_WIDTH`]（重删只改子节点，不改宿主宽，不会自激）。
/// 观察器全页一个；头部重挂时先断开旧节点再观察新节点。没有 ResizeObserver 时退回只跟设置 / 视口。
fn observe_sub_width(host: &web_sys::Element) {
    SUB_RO.with_borrow_mut(|ro| {
        if ro.is_none() {
            let cb = Closure::<dyn FnMut(JsValue)>::new(|_: JsValue| {
                let w = document()
                    .get_element_by_id("opp-sub")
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

/// 头部两行（整块 `.panel-header`）。`live` = 面板在屏上且有数据；`klass` = `opp.klass ?? ''`（无数据时 `None`）。
#[component]
pub(super) fn OppHeader(live: Memo<bool>, klass: Memo<Option<String>>) -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;

    let title = move || {
        if live.get() {
            tr.get("overlay.opponent")
        } else {
            String::new()
        }
    };
    // 职业点的提示：职业名（与职业 chip 同一份宿主文案，TS `setTip(dot, tEnum('class', klass))`）；没有职业时摘掉
    let dot_tip = Memo::new(move |_| {
        if !live.get() {
            return None;
        }
        ctx.frame
            .opp_panel
            .with(|p| {
                p.as_ref()?
                    .chips
                    .iter()
                    .find(|c| c.kind == OppSubChipKind::Klass)
                    .map(|c| ui(tr, &c.text))
            })
            .filter(|t| !t.is_empty())
    });
    let dot_klass = move || klass.get();
    let dot_tip_attr = move || dot_tip.get();
    // 副标题完整提示（职业 · 昵称 · 疑似套路 · 历史战绩，存疑说明、云端环境胜率与切片各占一行）
    let sub_tip = Memo::new(move |_| {
        if !live.get() {
            return None;
        }
        ctx.frame
            .opp_panel
            .with(|p| p.as_ref()?.sub_tip.as_ref().map(|t| ui(tr, t)))
            .filter(|t| !t.is_empty())
    });
    let sub_tip_attr = move || sub_tip.get();

    let chips = Memo::new(move |_| {
        if !live.get() {
            return Vec::new();
        }
        ctx.frame.opp_panel.with(|p| {
            p.as_ref()
                .map(|p| chip_models(tr, &p.chips))
                .unwrap_or_default()
        })
    });
    // 面板从不可见变可见时重量一次（TS：隐藏时量不到宽度就全挂，交给 CSS 裁切）
    let visible = Memo::new(move |_| live.get() && !ctx.ui.panel_hidden_by_hotkey(PanelName::Opp));
    // 面板宽 / 缩放 / 客户区变了也重删（w4-parity-audit-b #66；TS 每次整建都重删，拉伸 / 改大小后很快被修正）：
    // 与卡组面板副标题同法，跟客户区（含有效缩放、字号倍率）与「对手面板尺寸」设置
    let viewport = use_viewport();
    let size = Memo::new(move |_| {
        ctx.frame
            .settings
            .with(|s| s.as_ref().map(|s| s.overlay_size_opp.clone()))
    });
    let sub = NodeRef::<leptos::html::Span>::new();
    let sub_width = SUB_WIDTH.with(Clone::clone);
    Effect::new(move |_| {
        if let Some(host) = sub.get() {
            observe_sub_width(&host);
        }
    });
    Effect::new(move |_| {
        let list = chips.get();
        crate::state::track_value(&visible);
        crate::state::track_value(&viewport);
        crate::state::track_value(&size);
        // 宿主实际宽度变了（新宽已落位）再重删一次：拉宽后补回先前摘掉的 chip（源信号，直接 track）
        sub_width.track();
        // 样式环境换代后重量一次（样式表落定前量的是 UA 缺省样式，r15 ②；换语言 / 强制配色开关同理，`layout::restyle`）
        track_settled();
        if let Some(host) = sub.get() {
            // 面板的宽度 / 缩放由落位引擎在本帧写好之后再量：先排落位轮次（`on_frame` 按登记先后执行），再排量宽
            request_refit(PanelName::Opp);
            on_frame(move || paint_chips(&host, &list));
        }
    });

    let lock_tip = tr.t("overlay.lockBadge.tip");
    let lock_aria = tr.t("overlay.lockBadge.aria");
    let unlock_tip = tr.t("overlay.unlockedTip");
    view! {
        <div class="panel-header">
            <div class="panel-title-row">
                <span
                    class="klass-dot opp"
                    aria-hidden="true"
                    data-klass=dot_klass
                    data-tip=dot_tip_attr
                    title=dot_tip_attr
                ></span>
                <span class="panel-title" id="opp-title">
                    {title}
                </span>
                <button
                    type="button"
                    class="lock-badge"
                    data-bound="1"
                    data-i18n-tip="overlay.lockBadge.tip"
                    data-i18n-aria="overlay.lockBadge.aria"
                    data-tip=lock_tip
                    aria-label=lock_aria
                >
                    <svg class="ic xs" aria-hidden="true">
                        <use href="#i-lock"></use>
                    </svg>
                </button>
                <span class="unlock-badge" data-i18n-tip="overlay.unlockedTip" aria-hidden="true" data-tip=unlock_tip>
                    <svg class="ic xs" aria-hidden="true">
                        <use href="#i-unlock"></use>
                    </svg>
                </span>
                <span class="hud-pills panel-hp" id="opp-hp">
                    <HeroHpPills side=Side::Opp />
                </span>
            </div>
            <div class="panel-sub-row">
                <span
                    class="panel-sub"
                    id="opp-sub"
                    data-tip=sub_tip_attr
                    title=sub_tip_attr
                    node_ref=sub
                ></span>
                <PanelTools panel=PanelName::Opp />
            </div>
        </div>
    }
}

/// 一枚副标题 chip 的渲染数据（TS `SubChip`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ChipModel {
    pub text: String,
    /// 放不下时的删除次序：小的先删
    pub prio: i64,
    /// `.sub-chip.sample`（疑似套路是推断：样本 / 不确定的形状通道）
    pub sample: bool,
    /// 前置 12px 图标（历史交手 `i-sword`）：图标 + `<span>` 文字
    pub icon: Option<&'static str>,
}

/// 宿主 chip → 渲染数据：种类定样式，文字取词插值；空文字的不出（TS `if (!c.text) continue`）。
pub(super) fn chip_models(tr: Tr, chips: &[OppSubChipVM]) -> Vec<ChipModel> {
    chips
        .iter()
        .map(|c| ChipModel {
            text: ui(tr, &c.text),
            prio: c.prio,
            sample: c.kind == OppSubChipKind::Archetype,
            icon: (c.kind == OppSubChipKind::History).then_some("i-sword"),
        })
        .filter(|c| !c.text.is_empty())
        .collect()
}

/// 放不下时的删除次序：按 `prio` 升序，同 `prio` 保持 DOM 先后（TS `Array#sort` 是稳定排序）。
///
/// 插入排序（插到同 `prio` 的最后一枚之后 = 稳定）：只有几枚 chip，不必为一个比较闭包链进标准库稳定排序的整套单态化
/// （r15 s3，体积：`sort_by_key` 的 quicksort + drift 两段约 2.8 KB）。
pub(super) fn drop_order(prios: &[i64]) -> Vec<usize> {
    let mut order: Vec<usize> = Vec::with_capacity(prios.len());
    for (i, p) in prios.iter().enumerate() {
        let at = order.partition_point(|&j| prios.get(j) <= Some(p));
        order.insert(at, i);
    }
    order
}

/// TS `renderSubChips` 的删减循环：按 [`drop_order`] 逐枚摘，每摘之前先问 `fits(留下的)`，放得下就停。
/// 返回每枚是否留下。`fits` 在 DOM 里是「摘掉标为 false 的那些后 `scrollWidth ≤ clientWidth`」。
pub(super) fn trim_chips(prios: &[i64], mut fits: impl FnMut(&[bool]) -> bool) -> Vec<bool> {
    let mut kept = vec![true; prios.len()];
    for i in drop_order(prios) {
        if fits(&kept) {
            break;
        }
        if let Some(k) = kept.get_mut(i) {
            *k = false;
        }
    }
    kept
}

/// 把 chip 画进 `#opp-sub` 并做溢出删减（TS `renderSubChips`）。宽度量不到（面板隐藏）时全部留下，交给 CSS 裁切。
fn paint_chips(host: &web_sys::Element, chips: &[ChipModel]) {
    host.set_text_content(None);
    let doc = document();
    let built: Vec<(web_sys::Element, i64)> = chips
        .iter()
        .filter_map(|c| Some((chip_element(&doc, c)?, c.prio)))
        .collect();
    for (el, _) in &built {
        let _ = host.append_child(el);
    }
    if host.client_width() == 0 {
        return;
    }
    let prios: Vec<i64> = built.iter().map(|(_, p)| *p).collect();
    let mut removed = vec![false; built.len()];
    trim_chips(&prios, |kept| {
        for (i, keep) in kept.iter().enumerate() {
            if !keep && !removed[i] {
                if let Some((el, _)) = built.get(i) {
                    el.remove();
                }
                removed[i] = true;
            }
        }
        host.scroll_width() <= host.client_width()
    });
}

/// 一枚 chip 的节点：`<span class="sub-chip[ sample]" data-prio>`，有图标时内含 `<svg class="ic xs">` + `<span>` 文字。
fn chip_element(doc: &web_sys::Document, c: &ChipModel) -> Option<web_sys::Element> {
    let el = doc.create_element("span").ok()?;
    el.set_class_name(if c.sample {
        "sub-chip sample"
    } else {
        "sub-chip"
    });
    match c.icon {
        Some(icon) => {
            let svg = doc.create_element_ns(Some(SVG_NS), "svg").ok()?;
            let _ = svg.set_attribute("class", "ic xs");
            let _ = svg.set_attribute("aria-hidden", "true");
            let link = doc.create_element_ns(Some(SVG_NS), "use").ok()?;
            let _ = link.set_attribute("href", &format!("#{icon}"));
            let _ = svg.append_child(&link);
            let label = doc.create_element("span").ok()?;
            label.set_text_content(Some(&c.text));
            let _ = el.append_child(&svg);
            let _ = el.append_child(&label);
        }
        None => el.set_text_content(Some(&c.text)),
    }
    let _ = el.set_attribute("data-prio", &c.prio.to_string());
    Some(el)
}

#[cfg(test)]
mod tests {
    use hm_contract::types::UiText;

    use super::super::test_util::tr_with;
    use super::*;

    fn chip(kind: OppSubChipKind, text: UiText, prio: i64) -> OppSubChipVM {
        OppSubChipVM { kind, text, prio }
    }

    /// TS `renderSubChips`：疑似套路是 `.sample`、历史交手带 `i-sword`、职业 / 昵称是素 chip；空文字的不出。
    #[test]
    fn chip_models_follow_kind() {
        let tr = tr_with(&[
            ("class.MAGE", "法师"),
            ("overlay.rematchShort", "{w}胜{l}负"),
        ]);
        let chips = [
            chip(
                OppSubChipKind::Klass,
                UiText::key("class.MAGE").or_missing(UiText::raw("MAGE")),
                4,
            ),
            chip(OppSubChipKind::Name, UiText::raw("对面的人"), 3),
            chip(
                OppSubChipKind::Archetype,
                UiText::raw("疑似：奥秘法（7）"),
                1,
            ),
            chip(
                OppSubChipKind::History,
                UiText::with_vars(
                    "overlay.rematchShort",
                    [("w", UiText::raw("3")), ("l", UiText::raw("2"))],
                ),
                2,
            ),
            chip(OppSubChipKind::Name, UiText::raw(""), 3),
        ];
        let models = chip_models(tr, &chips);
        let texts: Vec<&str> = models.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, ["法师", "对面的人", "疑似：奥秘法（7）", "3胜2负"]);
        let sample: Vec<bool> = models.iter().map(|m| m.sample).collect();
        assert_eq!(sample, [false, false, true, false]);
        let icons: Vec<Option<&str>> = models.iter().map(|m| m.icon).collect();
        assert_eq!(icons, [None, None, None, Some("i-sword")]);
        let prios: Vec<i64> = models.iter().map(|m| m.prio).collect();
        assert_eq!(prios, [4, 3, 1, 2]);
        // 缺译回退原文（宿主 `or_missing`）
        let bare = chip_models(tr_with(&[]), &chips[..1]);
        assert_eq!(bare[0].text, "MAGE");
    }

    /// overlayOppHeaderDom「D2-04」：按字数估宽（CJK 13px、其余 7px、每枚 +10），`#opp-sub` 宽 120——
    /// 先删疑似套路、再删历史交手，职业 / 昵称留到最后。
    #[test]
    fn trim_drops_inferred_chips_first() {
        let texts = ["法师", "对面的人", "疑似：奥秘法（7）", "3胜2负"];
        let prios = [4, 3, 1, 2];
        let width = |t: &str| -> i64 {
            t.chars()
                .map(|ch| {
                    if ('\u{4e00}'..='\u{9fff}').contains(&ch) {
                        13
                    } else {
                        7
                    }
                })
                .sum::<i64>()
                + 10
        };
        let mut asked = 0;
        let kept = trim_chips(&prios, |kept| {
            asked += 1;
            let used: i64 = texts
                .iter()
                .zip(kept)
                .filter(|(_, k)| **k)
                .map(|(t, _)| width(t))
                .sum();
            used <= 120
        });
        assert_eq!(kept, [true, true, false, false]);
        // 全挂 → 摘疑似套路 → 摘历史交手 → 放得下，问了三次
        assert_eq!(asked, 3);
        // 本来就放得下：一枚不摘
        assert_eq!(trim_chips(&prios, |_| true), [true; 4]);
        // 永远放不下：按次序全部摘掉，问的次数 = 枚数（最后一枚摘掉后不再问）
        let mut n = 0;
        let none = trim_chips(&prios, |_| {
            n += 1;
            false
        });
        assert_eq!(none, [false; 4]);
        assert_eq!(n, 4);
    }

    /// 删除次序按 prio 升序；同 prio 保持 DOM 先后（稳定排序）。
    #[test]
    fn drop_order_is_stable_by_prio() {
        assert_eq!(drop_order(&[4, 3, 1, 2]), [2, 3, 1, 0]);
        assert_eq!(drop_order(&[2, 1, 2, 1]), [1, 3, 0, 2]);
        assert!(drop_order(&[]).is_empty());
        assert!(trim_chips(&[], |_| false).is_empty());
    }
}
