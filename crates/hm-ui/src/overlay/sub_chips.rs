//! 三块面板（卡组 / 对手 / 战棋）头部副标题行的胶囊：放不下时按保留优先级从低到高摘掉，
//! 同档按页面顺序。
//!
//! 排版先画出全部胶囊，下一帧测量各枚布局盒、
//! flex 间距与整行内容宽（[`RowMetrics`]），按同一顺序推算要摘哪几枚（[`chips_to_drop`]），再按结果重画——不在 DOM
//! 上试删，矩形上报的 MutationObserver 不会多看到一轮增删。量宽一律用布局像素（`offsetLeft` / `offsetWidth`，与
//! `scrollWidth` / `clientWidth` 同一单位）：全屏层面板根有 `transform: scale(..)`，`getBoundingClientRect` 是缩放后的
//! 屏上像素，混算会在缩放 ≠ 1 时少摘 / 多摘。
//!
//! 何时全画重量、何时只重算：
//! - 胶囊变了，或量取条件变了（样式环境换代、客户区含有效缩放与字号倍率、面板尺寸设置）：回到全画，下一帧量。这些
//!   触发都不在渲染步里，量完的结果赶在下一次绘制之前落地；客户区 / 尺寸 / 样式换代先排落位轮次再量，量到新宽。
//! - 只是宿主实际宽度变了（ResizeObserver：拖拽调宽、落位引擎改面板宽）：度量不变，按新宽就地重算。观察器在渲染步里
//!   回调，这里改的 DOM 赶在本帧绘制之前重新布局，不会先画出一帧未删减的整行；拉宽时补回先前摘掉的胶囊。

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use leptos::prelude::*;

use crate::state::AnyMemo as Memo;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use super::ctx::{use_overlay, PanelName};
use super::layout::{
    on_frame, request_refit, settled_epoch, track_settled, use_viewport, Viewport,
};

/// 一枚胶囊。整枚当 `<For>` 的键：哪一项变了都换新节点，删减 / 复原时其余胶囊的节点不动。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct SubChip {
    /// 整个 class（`sub-chip` 加种类类名）
    pub class: &'static str,
    /// 保留优先级：放不下时小的先摘
    pub prio: i64,
    pub text: String,
    /// 前置 12px 图标：图标 + `<span>` 文字
    pub icon: Option<&'static str>,
    /// 这一枚自己的提示（`data-tip` + `title`）
    pub tip: Option<String>,
}

/// 删减结果：针对哪一组胶囊量的、逐枚是否摘掉（胶囊一变就作废，回到全画）。
#[derive(Clone, Debug, PartialEq, Default)]
struct ChipCut {
    chips: Vec<SubChip>,
    drop: Vec<bool>,
}

/// 量取条件里胶囊以外的几样：变了胶囊的盒宽或面板宽就可能变，要回全画重量。
#[derive(Clone, Copy, Debug, PartialEq)]
struct MeasureEnv {
    epoch: u32,
    viewport: Viewport,
    size: Option<(f64, f64)>,
}

/// 全画时量到的整行度量（布局像素）与量取时的胶囊、条件。都没变时宿主宽再变也只按这份度量重算。
#[derive(Clone, Debug, PartialEq)]
struct RowMetrics {
    chips: Vec<SubChip>,
    env: MeasureEnv,
    widths: Vec<f64>,
    gap: f64,
    scroll_w: f64,
}

/// 度量还对得上这组胶囊与条件、宿主有宽度时，按宿主宽 `client_w` 重算出的删减结果；对不上（要回全画重量）时为空。
fn recut(
    metrics: Option<&RowMetrics>,
    chips: &[SubChip],
    env: MeasureEnv,
    client_w: i32,
) -> Option<Vec<bool>> {
    let m = metrics.filter(|m| m.chips == chips && m.env == env)?;
    let prios: Vec<i64> = chips.iter().map(|c| c.prio).collect();
    Some(chips_to_drop(
        &prios,
        &m.widths,
        m.gap,
        m.scroll_w,
        f64::from(client_w),
    ))
}

/// 本轮实际画的胶囊：删减结果还对得上这组胶囊，就摘掉标了 `drop` 的那几枚、其余原样按序；对不上就全画。
fn shown_chips(all: Vec<SubChip>, cut: &ChipCut) -> Vec<SubChip> {
    let mask = (cut.chips == all).then_some(cut.drop.as_slice());
    all.into_iter()
        .enumerate()
        .filter(|(i, _)| !mask.is_some_and(|d| d.get(*i).copied().unwrap_or(false)))
        .map(|(_, chip)| chip)
        .collect()
}

/// 按实测盒宽计算溢出删减：`prios` / `widths` 按 DOM 顺序，`gap` 为 flex 间距，
/// `scroll_w` / `client_w` 是全画时宿主的 `scrollWidth` / `clientWidth`。按保留优先级从低到高（同档按 DOM 序）逐枚摘，
/// 每摘一枚内容宽少「盒宽 + 一个间距」（摘到只剩最后一枚时没有间距可少），直到放得下。`client_w` 为 0（面板隐藏、
/// 量不到宽度）时全部保留，由 CSS 裁切。
fn chips_to_drop(
    prios: &[i64],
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
    // 插入排序（插到同档最后一枚之后 = 稳定）：至多四枚，不链标准库稳定排序的整套单态化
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

/// 胶囊的布局盒（`(offsetLeft, offsetWidth)`，按 DOM 序）→ 逐枚宽与 flex 间距（前两枚：后一枚左缘 − 前一枚右缘）。
fn chip_metrics(boxes: &[(i32, i32)]) -> (Vec<f64>, f64) {
    let gap = match boxes {
        [a, b, ..] => f64::from(b.0 - (a.0 + a.1)).max(0.0),
        _ => 0.0,
    };
    (boxes.iter().map(|&(_, w)| f64::from(w)).collect(), gap)
}

/// 测量完整胶囊行的盒宽、flex 间距、滚动宽和可视宽，会触发一次布局。节点数与
/// 胶囊数对不上（还没画完）或量不到宽度时为空。
fn measure_row(host: &web_sys::Element, chips: &[SubChip]) -> Option<(Vec<f64>, f64, f64, i32)> {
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
    Some((widths, gap, f64::from(host.scroll_width()), client_w))
}

/// 先排落位轮次（`refit`）、再登记量宽（`measure`）：`on_frame` 按登记先后执行（layout.rs
/// `frame_jobs_share_one_animation_frame`），落位排在量宽之前，量到的是本帧写好的面板宽，不是旧宽。
fn refit_then(refit: impl FnOnce(), measure: impl FnOnce()) {
    refit();
    measure();
}

/// 一枚副标题宿主的实际宽度（取整 px）与它的观察器。宽度真变了才写；摘胶囊只改子节点、不改宿主宽，不会自激。
struct HostWidth {
    id: &'static str,
    width: ArcRwSignal<i32>,
    ro: Option<web_sys::ResizeObserver>,
}

thread_local! {
    static WIDTHS: RefCell<Vec<HostWidth>> = const { RefCell::new(Vec::new()) };
}

/// `id` 那枚宿主的宽度信号（没有就建一份，与页面同寿）。
fn host_width(id: &'static str) -> ArcRwSignal<i32> {
    WIDTHS.with_borrow_mut(|all| {
        if let Some(h) = all.iter().find(|h| h.id == id) {
            return h.width.clone();
        }
        let width = ArcRwSignal::new(0);
        all.push(HostWidth {
            id,
            width: width.clone(),
            ro: None,
        });
        width
    })
}

/// 合并同一帧内重复到达的 ResizeObserver 通知，把 `width.set` 推迟到下一帧 rAF，
/// 避免在浏览器布局通知投递步内同步增删胶囊节点触发 `ResizeObserver loop`。
fn claim_width_frame(pending: &Cell<bool>) -> bool {
    !pending.replace(true)
}

fn next_observed_width(cur: i32, next: i32) -> Option<i32> {
    (cur != next).then_some(next)
}

/// 观察 `id` 那枚宿主的宽度：每个 id 一个观察器，与页面同寿；头部重挂时先断开旧节点再观察新节点。没有
/// ResizeObserver 时退回只跟设置 / 客户区。
#[inline(never)]
fn observe_width(id: &'static str, host: &web_sys::Element) {
    WIDTHS.with_borrow_mut(|all| {
        let Some(HostWidth { width, ro, .. }) = all.iter_mut().find(|h| h.id == id) else {
            return;
        };
        if ro.is_none() {
            let width = width.clone();
            let pending = Rc::new(Cell::new(false));
            let cb = Closure::<dyn FnMut(JsValue)>::new(move |_: JsValue| {
                if !claim_width_frame(&pending) {
                    return;
                }
                let pending = Rc::clone(&pending);
                let width = width.clone();
                on_frame(move || {
                    pending.set(false);
                    let w = document()
                        .get_element_by_id(id)
                        .map_or(0, |e| e.client_width());
                    if let Some(next) = next_observed_width(width.get_untracked(), w) {
                        width.set(next);
                    }
                });
            });
            *ro = web_sys::ResizeObserver::new(cb.as_ref().unchecked_ref()).ok();
            cb.forget();
        }
        if let Some(ro) = ro.as_ref() {
            ro.disconnect();
            ro.observe(host);
        }
    });
}

/// 副标题胶囊行 `<span class="panel-sub" id=…>`。`live` = 面板在屏上（变了重量；不在屏上时不量）；`tip` = 整行的完整
/// 提示（`data-tip` + `title`，没有时不写）。卡组 / 对手面板另跟各自的尺寸设置。
#[component]
pub(super) fn SubChipRow(
    id: &'static str,
    panel: PanelName,
    chips: Memo<Vec<SubChip>>,
    live: Memo<bool>,
    #[prop(optional)] tip: Option<Memo<Option<String>>>,
) -> impl IntoView {
    let ctx = use_overlay();
    let cut = RwSignal::new(ChipCut::default());
    let metrics = StoredValue::new(None::<RowMetrics>);
    let host = NodeRef::<leptos::html::Span>::new();
    let viewport = use_viewport();
    let size = crate::state::memo(move |_| {
        ctx.frame.settings.with(|s| {
            s.as_ref().and_then(|s| match panel {
                PanelName::Deck => Some((s.overlay_size_deck.w, s.overlay_size_deck.h)),
                PanelName::Opp => Some((s.overlay_size_opp.w, s.overlay_size_opp.h)),
                PanelName::Bg | PanelName::Arena => None,
            })
        })
    });
    let width = host_width(id);
    crate::state::fx(move |_| {
        if let Some(el) = host.get() {
            observe_width(id, &el);
        }
    });
    crate::state::fx(move |_| {
        let all = chips.get();
        let env = MeasureEnv {
            epoch: {
                track_settled();
                settled_epoch()
            },
            viewport: viewport.get(),
            size: size.get(),
        };
        let client_w = width.get();
        if !live.get() {
            return;
        }
        if let Some(drop) = metrics.with_value(|m| recut(m.as_ref(), &all, env, client_w)) {
            // 宿主宽 0（隐藏中 / 观察器还没回报）时量不到：保持现状，显出后观察器回报新宽再算
            if client_w > 0 {
                let next = ChipCut { chips: all, drop };
                if cut.with_untracked(|c| *c != next) {
                    cut.set(next);
                }
            }
            return;
        }
        if cut.with_untracked(|c| !c.chips.is_empty()) {
            cut.set(ChipCut::default());
        }
        if all.is_empty() {
            return;
        }
        let refit = metrics.with_value(|m| m.as_ref().is_none_or(|m| m.env != env));
        let measure = move || {
            on_frame(move || {
                // 组件在这一帧之前被卸下：NodeRef 已销毁，不量
                let Some(el) = host.try_get_untracked().flatten() else {
                    return;
                };
                let Some((widths, gap, scroll_w, client_w)) = measure_row(&el, &all) else {
                    return;
                };
                let row = RowMetrics {
                    chips: all,
                    env,
                    widths,
                    gap,
                    scroll_w,
                };
                let drop = recut(Some(&row), &row.chips, env, client_w).unwrap_or_default();
                if drop.iter().any(|d| *d) {
                    cut.set(ChipCut {
                        chips: row.chips.clone(),
                        drop,
                    });
                }
                metrics.set_value(Some(row));
            });
        };
        // 客户区 / 尺寸档 / 样式换代（或头一回）会改面板宽：先排落位轮次再量；只是胶囊变了不必重排整块面板
        if refit {
            refit_then(|| request_refit(panel), measure);
        } else {
            measure();
        }
    });
    let rendered: StoredValue<Vec<(SubChip, web_sys::Element)>, LocalStorage> =
        StoredValue::new_local(Vec::new());
    crate::state::fx(move |_| {
        let Some(el) = host.get() else {
            return;
        };
        let all = chips.get();
        let want = cut.with(|c| shown_chips(all, c));
        reconcile_chips(&el, rendered, want);
    });
    let tip = move || tip.and_then(|t| t.get());
    view! {
        <span class="panel-sub" id=id data-tip=tip title=tip node_ref=host></span>
    }
}

/// 按值键控的命令式胶囊协调器：单调调窄时只摘掉被裁胶囊、绝不重插保留胶囊（守住 `OVL-SUBCHIPS`），
/// 同时免去 Leptos `<For>` 单态化体积。
#[inline(never)]
fn reconcile_chips(
    host: &web_sys::Element,
    rendered: StoredValue<Vec<(SubChip, web_sys::Element)>, LocalStorage>,
    want: Vec<SubChip>,
) {
    let Some(doc) = host.owner_document() else {
        return;
    };
    let mut prev = Vec::new();
    rendered.update_value(|v| std::mem::swap(&mut prev, v));
    let mut claimed = vec![false; prev.len()];
    let mut matched: Vec<Option<usize>> = Vec::with_capacity(want.len());
    for chip in &want {
        let idx = prev
            .iter()
            .enumerate()
            .position(|(i, (c, _))| !claimed[i] && c == chip);
        if let Some(i) = idx {
            claimed[i] = true;
        }
        matched.push(idx);
    }
    for (i, (_, el)) in prev.iter().enumerate() {
        if !claimed[i] {
            let _ = host.remove_child(el);
        }
    }
    let mut next: Vec<(SubChip, web_sys::Element)> = Vec::with_capacity(want.len());
    for (chip, idx) in want.into_iter().zip(matched) {
        let el = match idx {
            Some(i) => prev[i].1.clone(),
            None => match build_chip_el(&doc, &chip) {
                Some(el) => el,
                None => continue,
            },
        };
        next.push((chip, el));
    }
    prev.clear();
    let host_node: &web_sys::Node = host.as_ref();
    let mut next_sib: Option<web_sys::Node> = None;
    for (_, el) in next.iter().rev() {
        let same_parent = el.parent_node().as_ref() == Some(host_node);
        if !same_parent || el.next_sibling() != next_sib {
            let _ = host.insert_before(el, next_sib.as_ref());
        }
        next_sib = Some(el.clone().unchecked_into());
    }
    rendered.set_value(next);
}

#[inline(never)]
fn build_chip_el(doc: &web_sys::Document, chip: &SubChip) -> Option<web_sys::Element> {
    let span = doc.create_element("span").ok()?;
    span.set_class_name(chip.class);
    let _ = span.set_attribute("data-prio", &chip.prio.to_string());
    if let Some(tip) = &chip.tip {
        let _ = span.set_attribute("data-tip", tip);
        let _ = span.set_attribute("title", tip);
    }
    if let Some(icon) = chip.icon {
        let svg = doc
            .create_element_ns(Some("http://www.w3.org/2000/svg"), "svg")
            .ok()?;
        let _ = svg.set_attribute("class", "ic xs");
        let _ = svg.set_attribute("aria-hidden", "true");
        let use_el = doc
            .create_element_ns(Some("http://www.w3.org/2000/svg"), "use")
            .ok()?;
        let _ = use_el.set_attribute("href", &format!("#{icon}"));
        let _ = svg.append_child(&use_el);
        let _ = span.append_child(&svg);
        let text = doc.create_element("span").ok()?;
        text.set_text_content(Some(&chip.text));
        let _ = span.append_child(&text);
    } else {
        span.set_text_content(Some(&chip.text));
    }
    Some(span)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 放不下时按保留优先级从低到高摘（同档按 DOM 先后），每摘一枚少「盒宽 + 间距」，最后一枚没有间距可少；量不到宽度全留。
    #[test]
    fn chips_drop_lowest_priority_first_until_they_fit() {
        // DOM 序优先级 1 2 3 4；各 40px、间距 4：内容 4×40 + 3×4 = 172
        let prios = [1, 2, 3, 4];
        let widths = [40.0, 40.0, 40.0, 40.0];
        assert_eq!(
            chips_to_drop(&prios, &widths, 4.0, 172.0, 200.0),
            [false; 4],
            "放得下全留"
        );
        assert_eq!(
            chips_to_drop(&prios, &widths, 4.0, 172.0, 130.0),
            [true, false, false, false]
        );
        assert_eq!(
            chips_to_drop(&prios, &widths, 4.0, 172.0, 80.0),
            [true, true, true, false]
        );
        assert_eq!(chips_to_drop(&prios, &widths, 4.0, 172.0, 10.0), [true; 4]);
        assert_eq!(chips_to_drop(&prios, &widths, 4.0, 172.0, 0.0), [false; 4]);
        // 优先级不按 DOM 序（对手面板职业 4、昵称 3、原型 1、历史交手 2）时按优先级摘
        assert_eq!(
            chips_to_drop(&[4, 3, 1, 2], &widths, 4.0, 172.0, 130.0),
            [false, false, true, false]
        );
        assert_eq!(
            chips_to_drop(&[4, 3, 1, 2], &widths, 4.0, 172.0, 80.0),
            [false, true, true, true]
        );
        // 同档按 DOM 先后摘（稳定）
        assert_eq!(
            chips_to_drop(&[2, 1, 3, 1], &widths, 4.0, 172.0, 130.0),
            [false, true, false, false]
        );
        assert_eq!(
            chips_to_drop(&[2, 1, 3, 1], &widths, 4.0, 172.0, 80.0),
            [true, true, false, true]
        );
        assert!(chips_to_drop(&[], &[], 4.0, 0.0, 100.0).is_empty());
    }

    /// 面板根使用 `transform: scale(s)` 时，布局像素（offsetLeft / offsetWidth）仍用于删减计算；与逐枚移除的模拟比较，
    /// `scrollWidth ≤ clientWidth`（同一单位）摘同样几枚；换成屏上像素（已乘 s）与布局像素混算，s = 1.33 少摘、s = 0.75 多摘。
    #[test]
    fn chip_cut_uses_layout_pixels_under_panel_scale() {
        let boxes = [(0, 40), (44, 40), (88, 40), (132, 40)];
        assert_eq!(chip_metrics(&boxes), (vec![40.0; 4], 4.0));
        let (widths, gap) = chip_metrics(&boxes);
        let prios = [1, 2, 3, 4];
        for (client, ts) in [
            (120.0, [true, true, false, false]),
            (130.0, [true, false, false, false]),
        ] {
            assert_eq!(chips_to_drop(&prios, &widths, gap, 172.0, client), ts);
        }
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
        assert_eq!(chip_metrics(&[(3, 50)]), (vec![50.0], 0.0));
        assert_eq!(chip_metrics(&[]), (Vec::new(), 0.0));
        // 换行 / 重叠（后一枚左缘在前一枚右缘之前）：间距按 0
        assert_eq!(chip_metrics(&[(0, 40), (10, 40)]), (vec![40.0, 40.0], 0.0));
    }

    /// 量宽登记在落位之后（`on_frame` 按登记先后执行，由 layout.rs `frame_jobs_share_one_animation_frame` 锁）。
    #[test]
    fn measure_runs_after_the_layout_pass() {
        let order = std::cell::RefCell::new(Vec::new());
        refit_then(
            || order.borrow_mut().push("落位"),
            || order.borrow_mut().push("量宽"),
        );
        assert_eq!(order.into_inner(), ["落位", "量宽"]);
    }

    /// 只是宿主宽变了：按全画时的度量就地重算，调窄多摘、调宽补回，不回全画；胶囊或量取条件（样式纪元、客户区、
    /// 尺寸档）一变就对不上，回全画重量。
    #[test]
    fn recut_follows_host_width_until_content_or_env_changes() {
        let chip = |prio: i64, text: &str| SubChip {
            class: "sub-chip",
            prio,
            text: text.to_owned(),
            icon: None,
            tip: None,
        };
        let chips = vec![
            chip(4, "法师"),
            chip(3, "对面的人"),
            chip(1, "疑似"),
            chip(2, "3胜2负"),
        ];
        let env = MeasureEnv {
            epoch: 1,
            viewport: Viewport {
                w: 1920.0,
                h: 1080.0,
                scale: 1.0,
                font_scale: 1.0,
            },
            size: Some((280.0, -1.0)),
        };
        let row = RowMetrics {
            chips: chips.clone(),
            env,
            widths: vec![40.0; 4],
            gap: 4.0,
            scroll_w: 172.0,
        };
        let at = |w: i32| recut(Some(&row), &chips, env, w);
        assert_eq!(at(200), Some(vec![false; 4]), "放得下全留");
        assert_eq!(
            at(130),
            Some(vec![false, false, true, false]),
            "调窄：先摘疑似（1）"
        );
        assert_eq!(
            at(80),
            Some(vec![false, true, true, true]),
            "再窄：历史交手（2）、昵称（3）"
        );
        assert_eq!(at(130), Some(vec![false, false, true, false]), "调宽补回");
        assert_eq!(recut(None, &chips, env, 130), None, "没量过");
        let mut other = chips.clone();
        other[1].text = "换了昵称".to_owned();
        assert_eq!(recut(Some(&row), &other, env, 130), None, "胶囊变了");
        for changed in [
            MeasureEnv { epoch: 2, ..env },
            MeasureEnv {
                viewport: Viewport {
                    scale: 0.8,
                    ..env.viewport
                },
                ..env
            },
            MeasureEnv {
                size: Some((420.0, -1.0)),
                ..env
            },
        ] {
            assert_eq!(
                recut(Some(&row), &chips, changed, 130),
                None,
                "量取条件变了：{changed:?}"
            );
        }
    }

    /// 删减 / 复原只增删被摘的那几枚：量完后其余胶囊原样按序（键即胶囊本身，不变就不动节点）；胶囊一变删减作废、全画。
    #[test]
    fn cut_keeps_the_rest_and_expires_with_content() {
        let chip = |prio: i64, text: &str| SubChip {
            class: "sub-chip",
            prio,
            text: text.to_owned(),
            icon: None,
            tip: None,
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
        assert_eq!(
            shown_chips(all.clone(), &cut),
            [all[0].clone(), all[2].clone()]
        );
        assert_eq!(shown_chips(all.clone(), &ChipCut::default()), all);
        let mut changed = all.clone();
        changed[2].text = "6-3（67%）".to_owned();
        assert_eq!(shown_chips(changed.clone(), &cut), changed);
        let mut tipped = all.clone();
        tipped[0].tip = Some("金币 3".to_owned());
        assert_eq!(
            shown_chips(tipped.clone(), &cut),
            tipped,
            "提示变了也算换了一组"
        );
        // 掩码比胶囊短（不该出现）：缺的按不摘
        let short = ChipCut {
            chips: all.clone(),
            drop: vec![true],
        };
        assert_eq!(shown_chips(all.clone(), &short), &all[1..]);
    }

    #[test]
    fn deferred_width_frame_coalesces_notifications_and_skips_unchanged_width() {
        let pending = Cell::new(false);
        assert!(claim_width_frame(&pending), "首次通知认领 rAF");
        assert!(!claim_width_frame(&pending), "同帧重复通知合并");
        pending.set(false);
        assert!(claim_width_frame(&pending), "rAF 落地后允许下一帧再次认领");
        assert_eq!(next_observed_width(180, 180), None);
        assert_eq!(next_observed_width(180, 212), Some(212));
    }
}
