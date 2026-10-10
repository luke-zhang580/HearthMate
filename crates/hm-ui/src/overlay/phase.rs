//! 窗壳与阶段（O-00）：TS `overlay.ts` 的 `applyFrameChrome`（345–422）、`applyPhase`（888–912 的标记部分）、
//! `applyDefaultBlockSets` / `autoExpand`（736–824）、`markJustShown`（826–842）与 `main()` 开头的 `body.solo-panel`。
//!
//! 阶段与显隐的**结论**都在宿主 `OverlayVM`（`hm_core::overlay_vm`）：这里只把结论写到根节点上，外加三份宿主不留的
//! 帧间记账——「本局每个折叠键只自动展开一次」（[`FoldBook`]）、淡入（[`just_shown_step`]）、锁上那一帧收起浮层、
//! 「面板在独立窗」翻转那一帧收起卡牌大图（[`detached_flipped`]）。
//!
//! 根属性只有壳写（WASM-BRIEF-w4 §4.2）：
//!
//! | 节点 / 属性 | 值 | TS |
//! | --- | --- | --- |
//! | `html[lang]` | `state.lang` | `applyFrameChrome` |
//! | `html[data-locked]` | 全屏层 `true` / `false`；独立面板窗摘掉 | 同上 |
//! | `html[data-calib]` | 解锁 + 预览 → `preview`，其余 `off`（独立面板窗恒 `off`） | 同上 |
//! | `html[data-halo]` | 面板实际不透明度（皮肤钳过的 `--panel-alpha`）< .7 → `on`（独立面板窗恒 `off`） | 同上（UI-07） |
//! | `html[data-peek]` | 锁定态按住 Alt 时 `true`，松开摘掉 | `handleOverlayPeek` |
//! | `--overlay-scale` / `--overlay-user-scale` | 面板实际缩放 / 用户倍率（独立面板窗恒 1） | 同上（UI-06） |
//! | `--overlay-font-scale` | 字号倍率（非有限按 1） | 同上（IR-F-15） |
//! | `body[data-phase]` | 全屏层 `overlay.phase`、独立卡组窗 `overlay.solo.deckPhase`、其余独立窗不挂 | `applyPhase` |
//! | `body.solo-panel` | 独立面板窗 | `main()` |
//!
//! 首帧到达前一律不写（TS 这几样都在 `renderOverlayFrame` 里，`state` 为空时不跑）。面板根字号（`style.fontSize`）在
//! 面板根节点的 `style` 上，归 w4-frame 的 `bind_panel`；`html[data-dragging]` 归 w4-frame（拖动 / 拉伸进出）。

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use hm_contract::overlay::{
    overlay_fold_family, OverlayFoldKey, OverlayPhase, OverlayVM, OVERLAY_FOLD_AUTO_EXEMPT,
    OVERLAY_FOLD_KEYS,
};
use hm_contract::skin::SkinFrameVM;
use leptos::prelude::*;

use super::ctx::{OverlayCtx, PanelName};
use crate::pages::js_num;
use crate::skin;

/// 淡入类的停留时长（TS `markJustShown` 的 `setTimeout(…, 400)`）。
const JUST_SHOWN_MS: u64 = 400;
/// UI-07：面板实际不透明度低于它时文字加光晕（TS `overlayTextHaloOn`）。
const HALO_ALPHA_BELOW: f64 = 0.7;

/* ───────────────────────── 纯函数（原生单测） ───────────────────────── */

/// `body[data-phase]` 的值：全屏层看 `overlay.phase`（只在预览开着时挂），独立卡组窗看 `overlay.solo.deckPhase`（独立窗恒按
/// 可预览算），对手 / 战棋 / 竞技场独立窗不挂（它们没有 `.waiting-card`）。
pub(crate) fn phase_attr(solo: Option<PanelName>, vm: &OverlayVM) -> Option<&'static str> {
    let phase = match solo {
        None => vm.phase,
        Some(PanelName::Deck) => vm.solo.deck_phase,
        Some(_) => None,
    };
    phase.map(|p| match p {
        OverlayPhase::Waiting => "waiting",
        OverlayPhase::NoDeck => "nodeck",
    })
}

/// `html[data-calib]`（UX-1 布局校准层）：全屏层解锁且预览开着时常显避让区。
pub(crate) fn calib_attr(solo: bool, locked: bool, preview: bool) -> &'static str {
    if !solo && !locked && preview {
        "preview"
    } else {
        "off"
    }
}

/// `html[data-halo]`（TS `overlayTextHaloOn`）：`alpha` 是本窗口实际注入的 `--panel-alpha`（没注入为 `None`）。
pub(crate) fn halo_on(alpha: Option<f64>, solo: bool) -> bool {
    !solo && alpha.is_some_and(|a| a.is_finite() && a < HALO_ALPHA_BELOW)
}

/// `html[data-halo]` 的值：`frame` 是本窗口生效的皮肤分片（皮肤关着 / 宿主没给分片时为 `None`），判光晕用它在当前
/// 明暗下那一套钳过的 `panel_alpha`（与注入的 `--panel-alpha` 同源），不用设置里的原值。
pub(crate) fn halo_value(frame: Option<&SkinFrameVM>, light: bool, solo: bool) -> &'static str {
    let alpha = frame.and_then(|f| skin::overlay_vm(f, light).panel_alpha);
    if halo_on(alpha, solo) {
        "on"
    } else {
        "off"
    }
}

/// `--overlay-font-scale`：非有限值按 1（TS `Number.isFinite(s.overlayFontScale) ? … : 1`）。
pub(crate) fn font_scale_var(v: f64) -> f64 {
    if v.is_finite() {
        v
    } else {
        1.0
    }
}

/// `--overlay-font-scale` 写进窗壳的值：用户字号倍率的 JS 数字写法（坏值按 1）。
pub(crate) fn font_scale_css(s: &super::frame::OvlSettings) -> String {
    js_num(font_scale_var(s.overlay_font_scale))
}

/// 锁定态这一帧是不是「刚锁上」（TS `locked && lastChromeLocked === false`；首帧不算翻转）。
pub(crate) fn locked_just_now(prev: Option<bool>, now: Option<bool>) -> bool {
    prev == Some(false) && now == Some(true)
}

/// 「面板在独立窗」口径翻转了没有（TS `panelsDetached` 与 `lastPanelsDetached`，初值 `false`）：翻转那一帧收起可能锚在
/// 面板行上的卡牌大图。`now` 为 `None`（首帧前）时不算。
pub(crate) fn detached_flipped(prev: Option<bool>, now: Option<bool>) -> bool {
    now.is_some_and(|now| now != prev.unwrap_or(false))
}

/// 淡入记账的一步（TS `markJustShown`：首帧按「隐藏」起算）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JustShown {
    /// 由隐到显：挂 `.just-shown`，400 ms 后摘
    Start,
    /// 隐藏：摘掉（隐藏时不留淡入）
    Clear,
    /// 一直显示：不动
    Keep,
}

pub(crate) fn just_shown_step(prev_shown: Option<bool>, shown: bool) -> JustShown {
    if !shown {
        JustShown::Clear
    } else if prev_shown == Some(true) {
        JustShown::Keep
    } else {
        JustShown::Start
    }
}

/// 一帧要对折叠表做的事（[`FoldBook::step`] 的产出）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FoldPlan {
    /// 新一局：折叠表回默认（TS `setAllFolds(true)` + 备牌族 / 手牌展开）
    pub reset: bool,
    /// 本帧要自动展开的键（本局第一次出现在宿主 `autoExpand` 里的）
    pub expand: Vec<OverlayFoldKey>,
}

impl FoldPlan {
    pub(crate) fn is_noop(&self) -> bool {
        !self.reset && self.expand.is_empty()
    }

    /// 写进折叠表。
    pub(crate) fn apply(&self, folds: &mut HashMap<String, bool>) {
        if self.reset {
            reset_folds(folds);
        }
        for key in &self.expand {
            folds.insert(key.as_str().to_owned(), false);
        }
    }
}

/// 跨局重置（TS `applyDefaultBlockSets` 的 matchKey 分支）：全部收起，备牌一族（含 `spare:<id>` 动态键）与我方手牌展开。
pub(crate) fn reset_folds(folds: &mut HashMap<String, bool>) {
    for key in OVERLAY_FOLD_KEYS {
        folds.entry(key.as_str().to_owned()).or_insert(false);
    }
    let spare = OverlayFoldKey::Spare.as_str();
    let hand = OverlayFoldKey::MyHand.as_str();
    for (key, collapsed) in folds.iter_mut() {
        *collapsed = !(overlay_fold_family(key) == spare || key == hand);
    }
}

/// 「本局每个折叠键只自动展开一次」的记账（TS `autoExpanded` + `lastMatchKey`）：宿主每帧给的是**本帧想要展开**的
/// 全集（`OverlayVM.autoExpand`，`hm_core::overlay_vm` 模块头「无帧间状态」），已展开过的不再给。
#[derive(Debug, Default)]
pub(crate) struct FoldBook {
    match_key: Option<String>,
    expanded: HashSet<OverlayFoldKey>,
}

impl FoldBook {
    /// 一帧的 `matchKey` + `autoExpand` → 要做的事。`matchKey` 变了：清空已展开集并按 `OVERLAY_FOLD_AUTO_EXEMPT` 预登记
    /// （备牌 / 手牌从此只由用户说了算）。
    pub(crate) fn step(&mut self, match_key: &str, auto_expand: &[OverlayFoldKey]) -> FoldPlan {
        let reset = self.match_key.as_deref() != Some(match_key);
        if reset {
            self.match_key = Some(match_key.to_owned());
            self.expanded.clear();
            self.expanded.extend(OVERLAY_FOLD_AUTO_EXEMPT);
        }
        let expand = auto_expand
            .iter()
            .copied()
            .filter(|k| self.expanded.insert(*k))
            .collect();
        FoldPlan { reset, expand }
    }
}

/// `html[lang]` 这一帧要不要改写（纯函数）：`current` = `<html>` 上此刻的值，`next` = 帧里的语言。首帧前 / 宿主没给
/// （空串）不碰；与现值相同不写（boot.rs 已按 URL 参数写过缺省 zh-CN，中文用户首帧不多一次写）。
fn lang_change(current: Option<&str>, next: &str) -> bool {
    !next.is_empty() && current != Some(next)
}

/* ───────────────────────── DOM ───────────────────────── */

/// 根节点上一项属性 / 变量该怎么写。
#[derive(Clone, Debug, PartialEq, Eq)]
enum RootWrite {
    /// 首帧前：不碰
    Keep,
    Set(String),
    Remove,
}

fn document() -> Option<web_sys::Document> {
    web_sys::window().and_then(|w| w.document())
}

fn root_el() -> Option<web_sys::HtmlElement> {
    use wasm_bindgen::JsCast;
    document()?
        .document_element()?
        .dyn_into::<web_sys::HtmlElement>()
        .ok()
}

/// `<html>` 上的一项属性随 `value` 写（Memo 去重：值没变不写，DOM 变更数不随帧涨）。
fn root_attr(name: &'static str, value: Memo<RootWrite>) {
    Effect::new(move |_| {
        let write = value.get();
        let Some(root) = root_el() else {
            return;
        };
        let res = match &write {
            RootWrite::Keep => return,
            RootWrite::Set(v) => root.set_attribute(name, v),
            RootWrite::Remove => root.remove_attribute(name),
        };
        if let Err(err) = res {
            leptos::logging::warn!("[hm-ui] 写 html[{name}] 失败：{err:?}");
        }
    });
}

/// `<html>` 上的一个 CSS 变量（CSSOM `style.setProperty`，CSP 安全）。
fn root_var(name: &'static str, value: Memo<RootWrite>) {
    Effect::new(move |_| {
        if let RootWrite::Set(v) = value.get() {
            crate::boot::set_root_style(name, &v);
        }
    });
}

/// 设置在手时按 `f` 写，首帧前不碰。
fn when_settings(
    ctx: OverlayCtx,
    f: impl Fn(&super::frame::OvlSettings) -> RootWrite + Send + Sync + 'static,
) -> Memo<RootWrite> {
    Memo::new(move |_| {
        ctx.frame
            .settings
            .with(|s| s.as_ref().map_or(RootWrite::Keep, &f))
    })
}

/// 窗壳与阶段的全部接线（壳根上调用一次）。`skin_frame` 是本窗口的皮肤分片（与 `skin::install_with` 同一个 Memo）。
pub(crate) fn install(ctx: OverlayCtx, skin_frame: Memo<Option<SkinFrameVM>>) {
    let solo = ctx.solo.is_some();
    if solo {
        // 标题栏靠 body.solo-panel 的 -webkit-app-region:drag 拖动整窗，同一条 CSS 清掉无边框窗口的圆角 / 边框 / 投影
        if let Some(body) = document().and_then(|d| d.body()) {
            let _added = body.class_list().add_1("solo-panel");
        }
    }

    // html[lang] 跟帧里的 `state.lang`（TS `applyFrameChrome` / `overlay.ts:346`；首帧前是 boot.rs 按 URL 参数写的缺省）。
    // UI10 按 `html[lang^='zh']` 换 `--hm-font`：英文用户首帧到达即改成 en-US，对局中切语言即时跟（NEW-r15a-mainui-01）
    let lang = ctx.frame.lang;
    Effect::new(move |_| {
        lang.with(|l| {
            let Some(root) = root_el() else {
                return;
            };
            if !lang_change(root.get_attribute("lang").as_deref(), l) {
                return;
            }
            if let Err(err) = root.set_attribute("lang", l) {
                leptos::logging::warn!("[hm-ui] 写 html[lang] 失败：{err:?}");
                return;
            }
            // 字体栈换了、文本没变：量文本宽度的读者（胶囊量宽缓存 / 错排、头部胶囊、计数徽章、正文 zoom）换代重量
            // （NEW-r15a-ovl-perf-1-01）。写完再换代：重量都排在 rAF / 之后的 Effect 里，读到的是新 lang
            super::layout::restyle();
        });
    });
    // html[data-locked]：独立面板窗常显工具条（摘掉属性）
    root_attr(
        "data-locked",
        when_settings(ctx, move |s| {
            if solo {
                RootWrite::Remove
            } else {
                RootWrite::Set(s.click_through_locked.to_string())
            }
        }),
    );
    root_attr(
        "data-calib",
        when_settings(ctx, move |s| {
            RootWrite::Set(calib_attr(solo, s.click_through_locked, s.overlay_preview).to_owned())
        }),
    );
    // data-halo：本窗口实际注入的 `--panel-alpha`（宿主钳过的那套；皮肤关着 / 宿主没给分片时没注入）
    root_attr(
        "data-halo",
        Memo::new(move |_| {
            if ctx.frame.settings.with(Option::is_none) {
                return RootWrite::Keep;
            }
            let light = skin::prefers_light();
            let halo = skin_frame
                .with(|f| halo_value(f.as_ref().filter(|_| skin::enabled()), light, solo));
            RootWrite::Set(halo.to_owned())
        }),
    );
    let peek = ctx.ui.peek;
    root_attr(
        "data-peek",
        Memo::new(move |_| {
            if peek.get() {
                RootWrite::Set("true".to_owned())
            } else {
                RootWrite::Remove
            }
        }),
    );
    // UI-06：面板实际缩放 = 自动基准（客户区高 / 1080，夹 0.8–2）× 用户倍率；独立面板窗由 OS 缩放，恒 1
    let viewport = super::layout::use_viewport();
    root_var(
        "--overlay-scale",
        Memo::new(move |_| {
            if ctx.frame.settings.with(Option::is_none) {
                return RootWrite::Keep;
            }
            let scale = if solo {
                1.0
            } else {
                viewport.with(|v| v.scale)
            };
            RootWrite::Set(js_num(scale))
        }),
    );
    root_var(
        "--overlay-user-scale",
        when_settings(ctx, move |s| {
            RootWrite::Set(js_num(if solo { 1.0 } else { s.overlay_scale }))
        }),
    );
    root_var(
        "--overlay-font-scale",
        when_settings(ctx, |s| RootWrite::Set(font_scale_css(s))),
    );

    // body[data-phase]
    let phase = Memo::new(move |_| {
        ctx.frame
            .overlay
            .with(|o| o.as_ref().and_then(|vm| phase_attr(ctx.solo, vm)))
    });
    Effect::new(move |_| {
        let value = phase.get();
        let Some(body) = document().and_then(|d| d.body()) else {
            return;
        };
        let res = match value {
            Some(v) => body.set_attribute("data-phase", v),
            None => body.remove_attribute("data-phase"),
        };
        if let Err(err) = res {
            leptos::logging::warn!("[hm-ui] 写 body[data-phase] 失败：{err:?}");
        }
    });

    install_folds(ctx);
    install_just_shown(ctx);

    // IR-F-03：面板在独立窗（extraWindows）这一口径翻转时收起卡牌大图（它可能锚在刚被收起的面板行上）
    let detached = Memo::new(move |_| {
        ctx.frame
            .settings
            .with(|s| s.as_ref().map(|s| !solo && s.extra_windows))
    });
    Effect::new(move |prev: Option<Option<bool>>| {
        let now = detached.get();
        // TS `if (cardPopCtl.activeCardId()) hideCardPop()`
        if detached_flipped(prev.flatten(), now) && crate::components::card_zoom::card_zoom_active()
        {
            crate::components::card_zoom::hide_card_zoom();
        }
        now
    });

    // 锁上的那一帧收起浮层（IR-F-06）：托盘 / 主窗 / 工具条三条锁定路径都经设置回推到这里
    let locked = Memo::new(move |_| {
        ctx.frame
            .settings
            .with(|s| s.as_ref().map(|s| s.click_through_locked))
    });
    Effect::new(move |prev: Option<Option<bool>>| {
        let now = locked.get();
        if !solo && locked_just_now(prev.flatten(), now) {
            super::tools::collapse_floating_pops();
        }
        now
    });
}

/// 折叠表的跨局重置与「本局只自动展开一次」（TS `applyDefaultBlockSets`）。墓地两档的折叠态在 w4-opp-b 内部按
/// `match_key` 复位。
fn install_folds(ctx: OverlayCtx) {
    let input = Memo::new(move |_| {
        ctx.frame.overlay.with(|o| {
            o.as_ref()
                .map(|o| (o.match_key.clone(), o.auto_expand.clone()))
        })
    });
    let book = Rc::new(RefCell::new(FoldBook::default()));
    Effect::new(move |_| {
        let plan = input.with(|i| {
            i.as_ref()
                .map(|(key, expand)| book.borrow_mut().step(key, expand))
        });
        if let Some(plan) = plan.filter(|p| !p.is_noop()) {
            ctx.ui.folds.update(|m| plan.apply(m));
        }
    });
}

/// 面板由隐到显时挂 `.just-shown` 400 ms（TS `markJustShown`，§2.5 面板进入动画只播一次）。同一块面板同一时刻只有一个
/// 计时器。
fn install_just_shown(ctx: OverlayCtx) {
    for p in PanelName::ALL {
        let shown = Memo::new(move |_| ctx.panel_shown(p));
        let timer: Rc<Cell<Option<crate::timers::Timer>>> = Rc::new(Cell::new(None));
        let set = move |on: bool| {
            if ctx.ui.just_shown.with_untracked(|j| j[p.index()] != on) {
                ctx.ui.just_shown.update(|j| j[p.index()] = on);
            }
        };
        Effect::new(move |prev: Option<bool>| {
            let now = shown.get();
            match just_shown_step(prev, now) {
                JustShown::Keep => {}
                JustShown::Clear => {
                    if let Some(old) = timer.take() {
                        old.clear();
                    }
                    set(false);
                }
                JustShown::Start => {
                    if let Some(old) = timer.take() {
                        old.clear();
                    }
                    set(true);
                    let slot = Rc::clone(&timer);
                    match crate::timers::timeout(
                        move || {
                            slot.set(None);
                            set(false);
                        },
                        Duration::from_millis(JUST_SHOWN_MS),
                    ) {
                        Ok(handle) => timer.set(Some(handle)),
                        Err(err) => {
                            leptos::logging::warn!("[hm-ui] 淡入计时失败：{err:?}");
                            set(false);
                        }
                    }
                }
            }
            now
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_contract::overlay::OverlaySoloVM;

    #[test]
    fn phase_attr_by_window() {
        let vm = OverlayVM {
            phase: Some(OverlayPhase::Waiting),
            solo: OverlaySoloVM {
                deck_phase: Some(OverlayPhase::NoDeck),
                ..OverlaySoloVM::default()
            },
            ..OverlayVM::default()
        };
        assert_eq!(phase_attr(None, &vm), Some("waiting"));
        assert_eq!(phase_attr(Some(PanelName::Deck), &vm), Some("nodeck"));
        for p in [PanelName::Opp, PanelName::Bg, PanelName::Arena] {
            assert_eq!(phase_attr(Some(p), &vm), None, "{p:?} 窗不挂");
        }
        assert_eq!(phase_attr(None, &OverlayVM::default()), None);
    }

    #[test]
    fn calib_halo_and_font_scale() {
        assert_eq!(calib_attr(false, false, true), "preview");
        assert_eq!(calib_attr(false, true, true), "off", "锁定");
        assert_eq!(calib_attr(true, false, true), "off", "独立面板窗");
        assert_eq!(calib_attr(false, false, false), "off");
        assert!(halo_on(Some(0.56), false));
        assert!(!halo_on(Some(0.7), false), "恰好 .7 不加");
        assert!(!halo_on(Some(0.4), true), "独立面板窗不加");
        assert!(!halo_on(None, false), "没注入");
        assert!(!halo_on(Some(f64::NAN), false));
        assert_eq!(font_scale_var(1.15), 1.15);
        assert_eq!(font_scale_var(f64::NAN), 1.0);
        assert_eq!(font_scale_var(f64::INFINITY), 1.0);
    }

    /// 推一帧、按 [`lang_change`] 决定写不写，写了就更新模拟的 `html[lang]`；回「这一帧写了」。
    fn push_lang(
        state: crate::state::FrameSignal<crate::overlay::frame::OverlayState>,
        lang: Memo<String>,
        html: &mut Option<String>,
        frame_lang: Option<&str>,
    ) -> bool {
        state.set(frame_lang.map(|l| {
            std::sync::Arc::new(crate::overlay::frame::OverlayState {
                lang: l.to_owned(),
                ..Default::default()
            })
        }));
        let next = lang.get();
        let wrote = lang_change(html.as_deref(), &next);
        if wrote {
            *html = Some(next);
        }
        wrote
    }

    /// NEW-r15a-mainui-01：WASM 悬浮层的 `html[lang]` 跟帧里的 `state.lang`（经 `OverlayFrame.lang` 段记忆），不是恒为
    /// boot 写的 zh-CN——英文用户首帧即改成 en-US（UI10 的 `html[lang^='zh']` 字体栈不再命中），对局中切语言即时跟。
    #[test]
    fn html_lang_follows_the_frame_lang() {
        let owner = Owner::new();
        owner.with(|| {
            let state: crate::state::FrameSignal<crate::overlay::frame::OverlayState> =
                RwSignal::new(None);
            let lang = crate::overlay::ctx::OverlayFrame::new(state).lang;
            // boot.rs 按 URL 参数写的缺省（悬浮层窗口 URL 不带 lang）
            let mut html = Some("zh-CN".to_owned());
            assert!(!push_lang(state, lang, &mut html, None), "首帧前不碰");
            assert!(
                push_lang(state, lang, &mut html, Some("en-US")),
                "英文用户首帧"
            );
            assert_eq!(html.as_deref(), Some("en-US"));
            assert!(
                !push_lang(state, lang, &mut html, Some("en-US")),
                "同值不重写"
            );
            assert!(
                push_lang(state, lang, &mut html, Some("zh-CN")),
                "对局中切回中文"
            );
            assert!(
                !push_lang(state, lang, &mut html, Some("")),
                "宿主没给语言不碰"
            );
            assert_eq!(html.as_deref(), Some("zh-CN"));
        });
        assert!(
            !lang_change(Some("zh-CN"), "zh-CN"),
            "中文用户首帧不多写一次"
        );
        assert!(lang_change(None, "en-US"), "html 上没有 lang");
    }

    #[test]
    fn lock_flip_ignores_first_frame() {
        assert!(!locked_just_now(None, Some(true)), "首帧不算翻转");
        assert!(locked_just_now(Some(false), Some(true)));
        assert!(!locked_just_now(Some(true), Some(true)));
        assert!(!locked_just_now(Some(true), Some(false)), "解锁不收");
    }

    #[test]
    fn detached_flip_starts_from_false() {
        assert!(!detached_flipped(None, None), "首帧前");
        assert!(!detached_flipped(None, Some(false)), "初值 false");
        assert!(
            detached_flipped(None, Some(true)),
            "首帧就在独立窗也算翻转（同 TS）"
        );
        assert!(!detached_flipped(Some(true), Some(true)));
        assert!(detached_flipped(Some(true), Some(false)));
    }

    #[test]
    fn just_shown_plays_only_on_hidden_to_shown() {
        assert_eq!(just_shown_step(None, false), JustShown::Clear);
        assert_eq!(
            just_shown_step(None, true),
            JustShown::Start,
            "首帧按隐藏起算"
        );
        assert_eq!(just_shown_step(Some(false), true), JustShown::Start);
        assert_eq!(just_shown_step(Some(true), true), JustShown::Keep);
        assert_eq!(just_shown_step(Some(true), false), JustShown::Clear);
    }

    fn folds() -> HashMap<String, bool> {
        OVERLAY_FOLD_KEYS
            .iter()
            .map(|k| (k.as_str().to_owned(), false))
            .collect()
    }

    /// TS `applyDefaultBlockSets` 跨局重置：全部收起，备牌一族（含动态键）与手牌展开。
    #[test]
    fn new_match_resets_folds_to_defaults() {
        let mut m = folds();
        m.insert("spare:ETC_080".into(), true);
        reset_folds(&mut m);
        for key in ["secrets", "fxMine", "fxOpp", "poMine", "poOpp"] {
            assert_eq!(m.get(key), Some(&true), "{key}");
        }
        assert_eq!(m.get("spare"), Some(&false));
        assert_eq!(m.get("spare:ETC_080"), Some(&false), "动态键跟着基键");
        assert_eq!(m.get("myHand"), Some(&false));
    }

    /// 每键本局只自动展开一次：之后手动折叠说了算；两族豁免；新一局重来。
    #[test]
    fn auto_expand_once_per_match() {
        let mut book = FoldBook::default();
        let mut m = folds();
        let plan = book.step("1|1", &[OverlayFoldKey::Secrets, OverlayFoldKey::Spare]);
        assert!(plan.reset);
        assert_eq!(plan.expand, [OverlayFoldKey::Secrets], "备牌豁免");
        plan.apply(&mut m);
        assert_eq!(m.get("secrets"), Some(&false));
        assert_eq!(m.get("fxMine"), Some(&true));
        // 用户手动收起；下一帧宿主照旧给 secrets
        m.insert("secrets".into(), true);
        let plan = book.step("1|1", &[OverlayFoldKey::Secrets, OverlayFoldKey::FxMine]);
        assert!(!plan.reset);
        assert_eq!(plan.expand, [OverlayFoldKey::FxMine]);
        plan.apply(&mut m);
        assert_eq!(m.get("secrets"), Some(&true), "手动折叠不被覆盖");
        assert_eq!(m.get("fxMine"), Some(&false));
        assert!(book.step("1|1", &[OverlayFoldKey::Secrets]).is_noop());
        // 新一局（含局外 → 局内这一翻转：matchKey 带 inGame 位）
        let plan = book.step("1|0", &[OverlayFoldKey::Secrets, OverlayFoldKey::MyHand]);
        assert!(plan.reset);
        assert_eq!(plan.expand, [OverlayFoldKey::Secrets], "手牌豁免");
    }

    /* ── r15-test-ledger：删悬浮层 TS 前补齐（docs/rust/ts-test-ledger.md G11 / G12） ── */

    /// overlayPanelsIrDom「UI-07：面板实际不透明度低于 .7 时窗壳打 data-halo，浅色预设按钳制后的值判」（G11）：
    /// 钳制本身由 hm-contract `tests/skin.rs` 的 `panel_alpha_clamp_and_literal_css_floor` /
    /// `skin_frame_vm_matches_the_injector` 锁；这里把「钳制 → 判光晕」两段接起来，并用 `halo_value`（`data-halo`
    /// 的取值函数）锁住它读的是本窗口皮肤 VM 在当前明暗下钳过的 `panel_alpha`，而不是设置里的原值。
    #[test]
    fn halo_follows_the_clamped_light_alpha() {
        use hm_contract::skin::{clamp_panel_alpha, SkinTone};
        let ivory = clamp_panel_alpha(0.4, "ivory", SkinTone::Light);
        assert!((0.55..0.7).contains(&ivory), "象牙浅色钳制后 {ivory}");
        assert!(halo_on(Some(ivory), false), "设置 .4、实际 .55：照样要光晕");
        assert!(halo_on(Some(0.55), false));
        assert!(!halo_on(Some(0.7), false), ".7 起不需要光晕");
        assert!(!halo_on(Some(0.94), false));

        // 设置原值 .4 不进 VM；系统深色用 overlay（.94），系统浅色用 autoLight.overlay（钳过的 ivory）
        let with_alpha = |a: f64| hm_contract::skin::SkinVM {
            panel_alpha: Some(a),
            ..Default::default()
        };
        let frame = SkinFrameVM {
            main: Default::default(),
            overlay: with_alpha(0.94),
            auto_light: Some(hm_contract::skin::SkinHostsVM {
                main: Default::default(),
                overlay: with_alpha(ivory),
            }),
        };
        assert_eq!(
            halo_value(Some(&frame), true, false),
            "on",
            "浅色读钳过的 {ivory}"
        );
        assert_eq!(halo_value(Some(&frame), false, false), "off", "深色读 .94");
        assert_eq!(
            halo_value(Some(&frame), true, true),
            "off",
            "独立面板窗恒 off"
        );
        assert_eq!(halo_value(None, true, false), "off", "皮肤关着 / 没分片");
        let fixed = SkinFrameVM {
            auto_light: None,
            ..frame.clone()
        };
        assert_eq!(
            halo_value(Some(&fixed), true, false),
            "off",
            "基底不是 auto：浅色也用 overlay"
        );
        let unset = SkinFrameVM {
            overlay: Default::default(),
            ..fixed
        };
        assert_eq!(
            halo_value(Some(&unset), false, false),
            "off",
            "VM 没给 panel_alpha"
        );
    }

    /// overlayR5Dom「IR-F-15：窗壳每帧注入 --overlay-font-scale」（G12）：注入值是「字号」的 JS 数字写法（1.15 / 0.9 /
    /// 缺省 1，坏值按 1）；面板行内字号与它同源（13 × 1.15 → 15 px，`geometry::overlay_font_px`）。
    #[test]
    fn font_scale_var_writes_js_numbers() {
        assert_eq!(js_num(font_scale_var(1.15)), "1.15");
        assert_eq!(js_num(font_scale_var(0.9)), "0.9");
        assert_eq!(js_num(font_scale_var(1.0)), "1");
        assert_eq!(js_num(font_scale_var(f64::NAN)), "1");
        let px = super::super::geometry::overlay_font_px(1.15, 13.0);
        assert!((px - 15.0).abs() < 1e-9, "{px}");

        // 窗壳实际写的值（`--overlay-font-scale` 的取值函数）：读的是字号倍率，不是悬浮层大小倍率
        let css = |font: f64| {
            font_scale_css(&super::super::frame::OvlSettings {
                overlay_scale: 1.3,
                overlay_font_scale: font,
                ..Default::default()
            })
        };
        assert_eq!(css(1.15), "1.15");
        assert_eq!(css(0.9), "0.9");
        assert_eq!(css(f64::NAN), "1");
    }
}
