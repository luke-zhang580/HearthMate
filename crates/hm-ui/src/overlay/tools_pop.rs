//! 工具条的三个弹层内容（TS `overlay.ts` 1025–1378：`renderAdjustPop` / `renderDeckPickPop` / `renderBlocksPop`、
//! `stepsControl` / `toolRow` / `toolMoreLink` / `blockToggles`），渲染进 `tools.rs` 的 `.tools-pop`。
//!
//! 与 TS 同一套「打开时画一次」：内容按打开那一刻的设置 / 折叠态快照渲染（`untrack`），弹层开着时设置回推
//! **不**重画（TS 点了不透明度某一格之后 `.on` 也不跟着动，要再开一次才更新）；只有「区块」翻转一格、「调整」
//! 点了钉高之后重画（TS 在点击里再调一次 render*Pop）。收起只加 `hidden`、不清内容。
//!
//! DOM（`components-overlay.css` 的 `.tools-pop .trow / .steps / .more`）：
//! - 行 `div.trow > span(标签) + 控件`；可点行再加 `.clickable`、`tabindex=0`、`role=button`（TS
//!   `makeKeyboardClickable`：Enter / Space 等同点击），当前那套卡组加 `.on`；
//! - 分段档 `span.steps > span[.on]`；钉高 / 复位是 `button.btn.ghost.xs[.on] > svg.ic`（带 `data-tip` / `title`）；
//! - 末行 `div.trow.more > button.btn.ghost.xs > svg.ic(i-external) + span`。
//!
//! 就地缩放档（TS `INPANEL_SCALE = false`，§6.1 ①）默认关闭，不平移那一行。

use hm_contract::overlay::overlay_fold_family;
use hm_contract::types::SavedDeck;
use leptos::prelude::*;
use serde_json::{json, Value};
use wasm_bindgen::JsCast;

use super::ctx::{OverlayCtx, PanelName, ToolKind};
use super::host;
use super::hud::{grave_collapsed, set_grave_collapsed, Side};
use super::tools::{
    apply_deck, close_tool_pops, load_deck_lib, set_setting_one, switch_to_next_deck,
};
use crate::i18n::I18n;

/// 不透明度档位：落在设置页滑杆的栅格上（0.4–1、step 0.02，IR-G1c-07；.56 在浅色皮肤下限 .55 之上，
/// .86 与 `--panel-alpha` 的 CSS 缺省同值）。
const OPACITY_STEPS: [f64; 5] = [0.4, 0.56, 0.7, 0.86, 1.0];
const FONT_STEPS: [f64; 3] = [0.9, 1.0, 1.15];
/// 浮点比较容差：设置里的值可能是 0.7000000000000001。
const STEP_EPS: f64 = 1e-3;

/* ───────────────────────── 纯函数（原生单测） ───────────────────────── */

/// 分段档里离当前值最近的那一格（TS `stepsControl` 的 reduce：同距取先出现的）。
fn steps_active(values: &[f64], current: f64) -> f64 {
    let mut best = values.first().copied().unwrap_or(current);
    for &v in values {
        if (v - current).abs() < (best - current).abs() {
            best = v;
        }
    }
    best
}

/// 档位标签（TS `String(Math.round(v * 100))`；档位都是正数，`f64::round` 与 `Math.round` 同值）。
fn step_label(v: f64) -> String {
    ((v * 100.0).round() as i64).to_string()
}

/// 本面板的尺寸键（TS `TOOL_SIZE_KEY`：只有卡组 / 对手面板能钉高）。
const fn size_key(panel: PanelName) -> Option<&'static str> {
    match panel {
        PanelName::Deck => Some("overlaySizeDeck"),
        PanelName::Opp => Some("overlaySizeOpp"),
        PanelName::Bg | PanelName::Arena => None,
    }
}

/// 本面板的位置键（TS `TOOL_POS_KEY`）。
const fn pos_key(panel: PanelName) -> &'static str {
    match panel {
        PanelName::Deck => "overlayPosDeck",
        PanelName::Opp => "overlayPosOpp",
        PanelName::Bg => "overlayPosBg",
        PanelName::Arena => "overlayPosArena",
    }
}

/// 面板根节点 id（钉高要量它的 `offsetHeight`）。
const fn panel_id(panel: PanelName) -> &'static str {
    match panel {
        PanelName::Deck => "deck-panel",
        PanelName::Opp => "opp-panel",
        PanelName::Bg => "bg-panel",
        PanelName::Arena => "arena-draft-panel",
    }
}

/// 钉高写入值（TS 钉高按钮）：已钉（`h > 0`）→ 解钉写 0；未钉 → 写面板此刻高度（取整）。
fn pin_height_value(cur_h: f64, panel_offset_h: f64) -> i64 {
    if cur_h > 0.0 {
        0
    } else {
        panel_offset_h.round() as i64
    }
}

/// 当前生效卡组在库里的下标（TS `deckIndexOf`）：认哪一套是宿主的结论 `DeckVM.libDeckId`（库里那套的
/// `SavedDeck.id`；宿主先比卡组码文本、认不出再比牌表指纹，r14-host-gaps），这里只按 id 找行。
/// 没有卡组码、或库里没有同牌表的一套时宿主缺省，没有一行标 `.on`。
fn deck_index_of(decks: &[SavedDeck], lib_deck_id: Option<&str>) -> Option<usize> {
    let id = lib_deck_id.filter(|id| !id.is_empty())?;
    decks.iter().position(|d| d.id == id)
}

/// 卡组库一行的显示名（TS `displayDeckName(d.name, undefined, t('overlay.myDeck'))`：去首尾空白，空名退回缺省）。
fn deck_display_name(name: &str, fallback: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        fallback.to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// 切换卡组弹层里的一行。
#[derive(Clone, Debug, PartialEq)]
pub(super) struct DeckPickRow {
    name: String,
    code: String,
    on: bool,
}

fn deck_pick_rows(
    decks: &[SavedDeck],
    lib_deck_id: Option<&str>,
    fallback: &str,
) -> Vec<DeckPickRow> {
    let cur = deck_index_of(decks, lib_deck_id);
    decks
        .iter()
        .enumerate()
        .map(|(i, d)| DeckPickRow {
            name: deck_display_name(&d.name, fallback),
            code: d.code.clone(),
            on: cur == Some(i),
        })
        .collect()
}

/// 「区块」弹层的一格怎么翻（TS `blockToggles`：走既有本地折叠键，不写 `show*`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlockToggle {
    /// 固定折叠键（`OverlayFoldKey::as_str()`）
    Fold(&'static str),
    /// 备牌是一族（每组一把 `spare:<id>`）：这一格管整族
    SpareFamily,
    /// 墓地折叠态（w4-opp-b 的本包状态）
    Grave(Side),
}

/// 标签键 + 翻法（墓地那格的标签要带张数，渲染时再填）。
fn block_toggles(panel: PanelName) -> &'static [(&'static str, BlockToggle)] {
    const DECK: [(&str, BlockToggle); 5] = [
        ("overlay.hand", BlockToggle::Fold("myHand")),
        ("deck.sideboard", BlockToggle::SpareFamily),
        ("overlay.effects", BlockToggle::Fold("fxMine")),
        ("overlay.playOrderMine", BlockToggle::Fold("poMine")),
        ("overlay.graveyard", BlockToggle::Grave(Side::Mine)),
    ];
    const OPP: [(&str, BlockToggle); 4] = [
        ("overlay.secrets", BlockToggle::Fold("secrets")),
        ("overlay.effects", BlockToggle::Fold("fxOpp")),
        ("overlay.playOrderOpp", BlockToggle::Fold("poOpp")),
        ("overlay.graveyard", BlockToggle::Grave(Side::Opp)),
    ];
    match panel {
        PanelName::Deck => &DECK,
        PanelName::Opp => &OPP,
        PanelName::Bg | PanelName::Arena => &[],
    }
}

/* ───────────────────────── 弹层状态 ───────────────────────── */

/// 每块面板一份：最近一次画的是哪种弹层、第几次画（再开 / 区块翻转 / 钉高后 +1）、切换卡组弹层拉回来的库。
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct PopState {
    kind: Option<ToolKind>,
    rev: u32,
    /// `None` = 载入中（只画「载入中」一行）
    decks: Option<Vec<DeckPickRow>>,
}

thread_local! {
    static POPS: [ArcRwSignal<PopState>; 4] =
        std::array::from_fn(|_| ArcRwSignal::new(PopState::default()));
}

fn pop_state(panel: PanelName) -> ArcRwSignal<PopState> {
    POPS.with(|pops| pops[panel as usize].clone())
}

/// 原样再画一次（区块翻转 / 钉高之后）。
fn redraw(panel: PanelName) {
    pop_state(panel).update(|s| s.rev = s.rev.wrapping_add(1));
}

/// 打开前重画（TS `renderAdjustPop` / `renderBlocksPop` / `renderDeckPickPop`）：切换卡组弹层先画「载入中」，
/// 拉回卡组库后若弹层没被改画成别的（同一次 `rev`）再换成列表（TS 认 `loading.isConnected`）。
pub(super) fn render_pop(ctx: OverlayCtx, panel: PanelName, kind: ToolKind) {
    let state = pop_state(panel);
    let mut rev = 0;
    state.update(|s| {
        s.kind = Some(kind);
        s.rev = s.rev.wrapping_add(1);
        s.decks = None;
        rev = s.rev;
    });
    if kind != ToolKind::Deck {
        return;
    }
    leptos::task::spawn_local(async move {
        let decks = load_deck_lib().await;
        // 「当前那套」读宿主 `deck.libDeckId`（库存 / 改 / 删成功后宿主另推一帧，局外也是新的）
        let lib_deck_id = ctx
            .frame
            .deck
            .try_with_untracked(|d| d.as_ref().and_then(|d| d.lib_deck_id.clone()))
            .flatten();
        let fallback = ctx.tr.now().text("overlay.myDeck");
        let rows = deck_pick_rows(&decks, lib_deck_id.as_deref(), &fallback);
        pop_state(panel).maybe_update(|s| {
            let still = s.rev == rev && s.kind == Some(ToolKind::Deck);
            if still {
                s.decks = Some(rows);
            }
            still
        });
    });
}

/* ───────────────────────── 视图 ───────────────────────── */

/// 可点行的键盘激活（TS `makeKeyboardClickable`）：Enter / Space 阻止默认后转成一次点击。
fn kbd_click(ev: web_sys::KeyboardEvent) {
    let key = ev.key();
    if key != "Enter" && key != " " {
        return;
    }
    ev.prevent_default();
    if let Some(el) = ev
        .current_target()
        .and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok())
    {
        el.click();
    }
}

/// `toolRow(label)`：只有标签的一行。
fn label_row(label: String) -> AnyView {
    view! {
        <div class="trow">
            <span>{label}</span>
        </div>
    }
    .into_any()
}

/// `toolMoreLink`：末行「更多…」，点了回主窗某页（可带锚点）。
fn more_link(label: String, tab: &'static str, anchor: Option<&'static str>) -> AnyView {
    view! {
        <div class="trow more">
            <button
                type="button"
                class="btn ghost xs"
                on:click=move |ev: web_sys::MouseEvent| {
                    ev.stop_propagation();
                    host::focus_main(tab, anchor);
                }
            >
                <svg class="ic" aria-hidden="true">
                    <use href="#i-external"></use>
                </svg>
                <span>{label}</span>
            </button>
        </div>
    }
    .into_any()
}

/// `stepsControl`：分段档，每格可直接点选，最近的那格高亮。点选只写设置、不重画（同 TS）。
fn steps_row(label: String, values: &'static [f64], current: f64, key: &'static str) -> AnyView {
    let active = steps_active(values, current);
    let cells = values
        .iter()
        .map(|&v| {
            let on = (v - active).abs() < STEP_EPS;
            view! {
                <span
                    class=on.then_some("on")
                    on:click=move |ev: web_sys::MouseEvent| {
                        ev.stop_propagation();
                        set_setting_one(key, Value::from(v));
                    }
                >
                    {step_label(v)}
                </span>
            }
            .into_any()
        })
        .collect_view();
    view! {
        <div class="trow">
            <span>{label}</span>
            <span class="steps">{cells}</span>
        </div>
    }
    .into_any()
}

/// 「调整」弹层（TS `renderAdjustPop`）：不透明度、字号、钉高（卡组 / 对手）、复位位置、更多设置。
fn adjust_view(ctx: OverlayCtx, panel: PanelName, tr: &I18n) -> AnyView {
    // (不透明度, 字号, 本面板尺寸 (w, h))；首帧前没有设置：什么都不画（TS `if (!s) return`）
    let snapshot = ctx.frame.settings.with_untracked(|s| {
        s.as_ref().map(|s| {
            let size = match panel {
                PanelName::Deck => Some((s.overlay_size_deck.w, s.overlay_size_deck.h)),
                PanelName::Opp => Some((s.overlay_size_opp.w, s.overlay_size_opp.h)),
                PanelName::Bg | PanelName::Arena => None,
            };
            (s.overlay_opacity, s.overlay_font_scale, size)
        })
    });
    let Some((opacity, font_scale, size)) = snapshot else {
        return ().into_any();
    };
    let pin = size_key(panel).zip(size).map(|(key, (cur_w, cur_h))| {
        let label = tr.text("tools.pinHeight");
        let on_pin = move |ev: web_sys::MouseEvent| {
            ev.stop_propagation();
            let offset_h = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.get_element_by_id(panel_id(panel)))
                .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok())
                .map_or(0.0, |el| f64::from(el.offset_height()));
            let h = pin_height_value(cur_h, offset_h);
            set_setting_one(key, json!({ "w": cur_w, "h": h }));
            redraw(panel);
        };
        view! {
            <div class="trow">
                <span>{label.clone()}</span>
                <button
                    type="button"
                    class={if cur_h > 0.0 { "btn ghost xs on" } else { "btn ghost xs" }}
                    data-tip=label.clone()
                    title=label
                    on:click=on_pin
                >
                    <svg class="ic" aria-hidden="true">
                        <use href="#i-pin"></use>
                    </svg>
                </button>
            </div>
        }
    });
    let reset_label = tr.text("tools.resetPos");
    let reset = view! {
        <div class="trow">
            <span>{reset_label.clone()}</span>
            <button
                type="button"
                class="btn ghost xs"
                data-tip=reset_label.clone()
                title=reset_label
                on:click=move |ev: web_sys::MouseEvent| {
                    ev.stop_propagation();
                    set_setting_one(pos_key(panel), json!({ "x": -1, "y": -1 }));
                }
            >
                <svg class="ic" aria-hidden="true">
                    <use href="#i-reset"></use>
                </svg>
            </button>
        </div>
    };
    view! {
        {steps_row(tr.text("tools.opacity"), &OPACITY_STEPS, opacity, "overlayOpacity")}
        {steps_row(tr.text("tools.fontSize"), &FONT_STEPS, font_scale, "overlayFontScale")}
        {pin}
        {reset}
        {more_link(tr.text("tools.moreSettings"), "settings", Some("set-opacity"))}
    }
    .into_any()
}

/// 「切换卡组」弹层（TS `renderDeckPickPop`）：首行「下一套」（宿主 `deck-lib-next`），其后卡组库逐套
/// （当前那套 `.on`，点了换上那一套），末行回主窗卡组库；库为空时只有一句说明 + 回主窗。
fn deck_view(
    ctx: OverlayCtx,
    panel: PanelName,
    tr: &I18n,
    decks: Option<Vec<DeckPickRow>>,
) -> AnyView {
    let Some(decks) = decks else {
        return label_row(tr.text("tools.deckLoading"));
    };
    let open_lib = more_link(tr.text("tools.deckLibOpen"), "decklib", None);
    if decks.is_empty() {
        return view! {
            {label_row(tr.text("tools.deckLibEmpty"))}
            {open_lib}
        }
        .into_any();
    }
    let tr_handle = ctx.tr;
    let rows = decks
        .into_iter()
        .map(|d| {
            let code = d.code;
            view! {
                <div
                    class={if d.on { "trow clickable on" } else { "trow clickable" }}
                    tabindex="0"
                    role="button"
                    on:click=move |ev: web_sys::MouseEvent| {
                        ev.stop_propagation();
                        close_tool_pops(ctx);
                        apply_deck(code.clone());
                    }
                    on:keydown=kbd_click
                >
                    <span>{d.name}</span>
                </div>
            }
            .into_any()
        })
        .collect_view();
    view! {
        <div
            class="trow clickable"
            tabindex="0"
            role="button"
            on:click=move |ev: web_sys::MouseEvent| {
                ev.stop_propagation();
                close_tool_pops(ctx);
                switch_to_next_deck(tr_handle, panel);
            }
            on:keydown=kbd_click
        >
            <span>{tr.text("tools.deckNext")}</span>
            <svg class="ic" aria-hidden="true">
                <use href="#i-chevron-right"></use>
            </svg>
        </div>
        {rows}
        {open_lib}
    }
    .into_any()
}

fn block_collapsed(ctx: OverlayCtx, toggle: BlockToggle) -> bool {
    match toggle {
        BlockToggle::Fold(key) => ctx.ui.collapsed(key),
        BlockToggle::SpareFamily => ctx.ui.collapsed("spare"),
        BlockToggle::Grave(side) => grave_collapsed(side),
    }
}

/// 翻一格（TS `blockToggles` 的 `toggle`）；面板随折叠表 / 墓地信号自己重画（TS 再调一次 `render()`）。
fn flip_block(ctx: OverlayCtx, toggle: BlockToggle) {
    match toggle {
        BlockToggle::Fold(key) => ctx.ui.toggle(key),
        BlockToggle::SpareFamily => {
            // TS `setFoldFamily('spare', !overlayFold.spare)`：基键与全部 `spare:<id>` 写成同一态
            let family = "spare";
            let collapsed = !ctx
                .ui
                .folds
                .with_untracked(|m| m.get(family).copied().unwrap_or(false));
            ctx.ui.folds.update(|m| {
                m.insert(family.to_owned(), collapsed);
                for (key, value) in m.iter_mut() {
                    if overlay_fold_family(key) == family {
                        *value = collapsed;
                    }
                }
            });
        }
        BlockToggle::Grave(side) => set_grave_collapsed(side, !grave_collapsed(side)),
    }
}

/// 「区块」弹层（TS `renderBlocksPop`）：本面板的折叠开关逐格（折起 `i-chevron-right`，展开 `i-chevron-down`），
/// 末行回主窗设置的「显示哪些区块」。战棋面板只有末行。
fn blocks_view(ctx: OverlayCtx, panel: PanelName, tr: &I18n) -> AnyView {
    let rows = block_toggles(panel)
        .iter()
        .map(|&(key, toggle)| {
            let label = match toggle {
                BlockToggle::Grave(side) => {
                    let n = ctx
                        .frame
                        .grave
                        .with_untracked(|g| {
                            g.as_ref().map(|g| match side {
                                Side::Mine => g.mine_total,
                                Side::Opp => g.opp_total,
                            })
                        })
                        .flatten()
                        .unwrap_or(0)
                        .to_string();
                    tr.format(key, &[("n", n.as_str())])
                }
                BlockToggle::Fold(_) | BlockToggle::SpareFamily => tr.text(key),
            };
            let href = if block_collapsed(ctx, toggle) {
                "#i-chevron-right"
            } else {
                "#i-chevron-down"
            };
            view! {
                <div
                    class="trow clickable"
                    tabindex="0"
                    role="button"
                    on:click=move |ev: web_sys::MouseEvent| {
                        ev.stop_propagation();
                        flip_block(ctx, toggle);
                        redraw(panel);
                    }
                    on:keydown=kbd_click
                >
                    <span>{label}</span>
                    <svg class="ic" aria-hidden="true">
                        <use href=href></use>
                    </svg>
                </div>
            }
            .into_any()
        })
        .collect_view();
    view! {
        {rows}
        {more_link(tr.text("tools.showBlocks"), "settings", Some("set-show-counters"))}
    }
    .into_any()
}

/// `.tools-pop` 的内容：只订阅本面板的弹层状态；画的时候读设置 / 折叠态一律不订阅（打开那一刻的快照）。
pub(super) fn pop_body(ctx: OverlayCtx, panel: PanelName) -> impl IntoView {
    let state = pop_state(panel);
    move || {
        let PopState { kind, decks, .. } = state.get();
        untrack(move || {
            let tr = ctx.tr.now();
            match kind {
                Some(ToolKind::Adjust) => adjust_view(ctx, panel, &tr),
                Some(ToolKind::Blocks) => blocks_view(ctx, panel, &tr),
                Some(ToolKind::Deck) => deck_view(ctx, panel, &tr, decks),
                None => ().into_any(),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(id: &str, name: &str, code: &str) -> SavedDeck {
        SavedDeck {
            id: id.to_owned(),
            name: name.to_owned(),
            code: code.to_owned(),
            ..SavedDeck::default()
        }
    }

    /// overlayR5Dom IR-G1c-07：不透明度档位落在设置页滑杆 0.4–1 / step 0.02 的栅格上，两端与滑杆一致。
    #[test]
    fn opacity_steps_sit_on_settings_slider_grid() {
        let (min, max, step) = (0.4, 1.0, 0.02);
        for v in OPACITY_STEPS {
            let k = (v - min) / step;
            assert!(v >= min - 1e-9 && v <= max + 1e-9, "{v}");
            assert!((k - k.round()).abs() < 1e-6, "{v} 不在栅格上");
        }
        assert_eq!(OPACITY_STEPS[0], min);
        assert_eq!(OPACITY_STEPS[OPACITY_STEPS.len() - 1], max);
        assert_eq!(
            OPACITY_STEPS.map(step_label),
            ["40", "56", "70", "86", "100"].map(str::to_owned)
        );
        assert_eq!(
            FONT_STEPS.map(step_label),
            ["90", "100", "115"].map(str::to_owned)
        );
    }

    /// TS stepsControl：取最近的一格，同距取先出现的；浮点抖动（0.7000000000000001）仍落在 0.7。
    #[test]
    fn steps_active_picks_nearest_first_on_ties() {
        assert_eq!(steps_active(&OPACITY_STEPS, 0.700_000_000_000_000_1), 0.7);
        // 0.92 距 0.86 为 0.06、距 1.0 为 0.08；0.94 反过来（0.08 / 0.06）
        assert_eq!(steps_active(&OPACITY_STEPS, 0.92), 0.86);
        assert_eq!(steps_active(&OPACITY_STEPS, 0.94), 1.0);
        assert_eq!(steps_active(&OPACITY_STEPS, 0.97), 1.0);
        // 0.48 距 0.4 与 0.56 同为 0.08：取先出现的 0.4
        assert_eq!(steps_active(&[0.4, 0.56], 0.48), 0.4);
        assert_eq!(steps_active(&FONT_STEPS, 2.0), 1.15);
        assert_eq!(steps_active(&[], 0.5), 0.5);
    }

    #[test]
    fn pin_height_toggles_between_zero_and_measured() {
        assert_eq!(pin_height_value(320.0, 500.0), 0, "已钉高 → 解钉写 0");
        assert_eq!(
            pin_height_value(-1.0, 412.6),
            413,
            "自动高 → 钉成此刻高度（取整）"
        );
        assert_eq!(pin_height_value(0.0, 300.0), 300);
    }

    #[test]
    fn size_and_pos_keys_follow_ts_tables() {
        assert_eq!(size_key(PanelName::Deck), Some("overlaySizeDeck"));
        assert_eq!(size_key(PanelName::Opp), Some("overlaySizeOpp"));
        assert_eq!(size_key(PanelName::Bg), None);
        assert_eq!(pos_key(PanelName::Bg), "overlayPosBg");
        assert_eq!(pos_key(PanelName::Arena), "overlayPosArena");
    }

    /// overlayNextDeckDom：库里同牌表存了两份 + 另一套——标 `.on` 的是宿主 `deck.libDeckId` 指的那一套（宿主按 TS
    /// `deckIndexOf` 先文本后牌表指纹认出，可以是副本那份，前端不再按卡组码比对），空名退回缺省名。
    #[test]
    fn deck_pick_rows_mark_current_and_trim_names() {
        let decks = [
            saved("d1", "  冰法 ", "AAECAR8AAAA="),
            saved("d2", "冰法（副本）", "### 冰法\nAAECAR8AAAA="),
            saved("d3", "", "AAECAR8BAAA="),
        ];
        let marks = |id: Option<&str>| {
            deck_pick_rows(&decks, id, "我的卡组")
                .into_iter()
                .map(|r| (r.name, r.on))
                .collect::<Vec<_>>()
        };
        let named = |on: [bool; 3]| {
            vec![
                ("冰法".to_owned(), on[0]),
                ("冰法（副本）".to_owned(), on[1]),
                ("我的卡组".to_owned(), on[2]),
            ]
        };
        assert_eq!(marks(Some("d1")), named([true, false, false]));
        assert_eq!(
            marks(Some("d2")),
            named([false, true, false]),
            "宿主按牌表指纹认出的分享整段那份"
        );
        assert_eq!(
            deck_pick_rows(&decks, Some("d3"), "x")[2].code,
            "AAECAR8BAAA="
        );
        assert_eq!(marks(None), named([false; 3]), "宿主缺省：没有一行标 .on");
        assert_eq!(marks(Some("")), named([false; 3]));
        assert_eq!(marks(Some("gone")), named([false; 3]), "库里已删掉的 id");
        assert_eq!(
            marks(Some("AAECAR8AAAA=")),
            named([false; 3]),
            "按 id 找，不再拿卡组码文本比"
        );
    }

    /// 源码锁：「当前那套」只读宿主 `libDeckId`，前端不再按 `deck.code` 自己比对（r14-host-gaps §4 换读法）。
    #[test]
    fn deck_pick_reads_host_lib_deck_id() {
        let src = include_str!("tools_pop.rs");
        let render = &src[src.find("pub(super) fn render_pop(").expect("render_pop")..];
        let render = &render[..render.find("\n}\n").expect("render_pop 结尾")];
        assert!(render.contains("d.lib_deck_id.clone()"), "读宿主 libDeckId");
        assert!(!render.contains("d.code.clone()"), "不再取卡组码比对");
        let index_of = &src[src.find("fn deck_index_of(").expect("deck_index_of")..];
        let index_of = &index_of[..index_of.find("\n}\n").expect("deck_index_of 结尾")];
        assert!(index_of.contains("d.id == id") && !index_of.contains("d.code"));
    }

    /// overlayEntryDom deckBlocks：卡组面板五格（手牌 / 备牌整族 / 持续物 / 入场序 / 墓地），对手面板四格，战棋无格。
    #[test]
    fn block_toggles_follow_ts_order() {
        assert_eq!(
            block_toggles(PanelName::Deck)
                .iter()
                .map(|r| r.0)
                .collect::<Vec<_>>(),
            [
                "overlay.hand",
                "deck.sideboard",
                "overlay.effects",
                "overlay.playOrderMine",
                "overlay.graveyard"
            ]
        );
        assert_eq!(
            block_toggles(PanelName::Opp)[0].1,
            BlockToggle::Fold("secrets")
        );
        assert_eq!(
            block_toggles(PanelName::Opp)[3].1,
            BlockToggle::Grave(Side::Opp)
        );
        assert!(block_toggles(PanelName::Bg).is_empty());
        // 固定折叠键都在契约的折叠键表里（防拼写漂移）
        for &(_, toggle) in block_toggles(PanelName::Deck)
            .iter()
            .chain(block_toggles(PanelName::Opp))
        {
            if let BlockToggle::Fold(key) = toggle {
                assert!(
                    hm_contract::overlay::OverlayFoldKey::from_key(key).is_some(),
                    "{key}"
                );
            }
        }
    }
}
