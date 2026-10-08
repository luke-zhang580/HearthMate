//! 全局热键与 Alt 窥视（TS `overlay.ts` 1841–1902、1939–1986：`hotkeyHiddenPanels` / `resetHotkeyHidesOnNewMatch` /
//! `handleOverlayHotkey` / `handleOverlayPeek`）。
//!
//! - `toggle-lock` / `next-deck`：权威动作宿主已做过（`hm-app` `hotkeys.rs::run_hotkey` 先翻设置 / 换卡组再推事件），这里
//!   **只做反馈**（IR-F-05）——每扇收到事件的窗口各执行一遍会让锁定互相抵消、卡组连跳几套。锁上：收起工具弹层 / 图例 /
//!   卡牌大图 / 自绘说明（事件可能先于翻转后的那一帧到达，窗壳那条路径还没看到锁定，IR-F-06）；解锁：把工具条亮几秒。
//!   `next-deck` 什么都不做（新卡组随下一帧到达）。
//! - `toggle-panel`：纯渲染层的显隐，本局有效（不写 `show*` 设置——那几个键不在悬浮层写白名单里，也不该落盘）；进入新一局
//!   放回来（IR-F-18，[`HotkeyBook`]）。
//! - `overlay-peek`：锁定态按住 Alt 的进出（D-12）。进入：`ui.peek` → `html[data-peek]`（`phase.rs` 写）；退出：收起 Alt 唤出的
//!   说明与卡牌大图（含钉住的）——窗口已回到穿透，它们等不来 mouseout。

use std::cell::RefCell;
use std::rc::Rc;

use hm_contract::overlay::{OverlayHotkeyAction, OverlayHotkeyPayload};
use leptos::prelude::*;

use super::ctx::{OverlayCtx, PanelName};
use super::host;

/// 校验过的热键事件（TS `parseOverlayHotkey` 的结果）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HotkeyEvent {
    ToggleLock,
    TogglePanel(PanelName),
    NextDeck,
}

impl HotkeyEvent {
    /// 载荷 → 事件：`toggle-panel` 的 `panel` 不在白名单里时整条丢弃；其余动作不看 `panel`。
    pub(crate) fn from_payload(p: &OverlayHotkeyPayload) -> Option<Self> {
        match p.action {
            OverlayHotkeyAction::ToggleLock => Some(Self::ToggleLock),
            OverlayHotkeyAction::NextDeck => Some(Self::NextDeck),
            OverlayHotkeyAction::TogglePanel => p
                .panel
                .as_deref()
                .and_then(PanelName::parse)
                .map(Self::TogglePanel),
        }
    }
}

/// 「下一局开始」的判定（TS `resetHotkeyHidesOnNewMatch`）：进入新一局（本局键 `matchStartedAt` 变了；宿主没给键时按
/// 「由局外进局内」）就放回热键收起的面板；一局之内（含结算画面、局间等待）保持收起。
#[derive(Debug, Default)]
pub(crate) struct HotkeyBook {
    last_in_game: bool,
    /// 上一次在局内看到的本局键（`None` = 没给键 / 还没进过局）
    match_key: Option<i64>,
}

impl HotkeyBook {
    /// 一帧的 `(inGame, matchStartedAt)` → 这一帧是不是新一局的开始。
    pub(crate) fn step(&mut self, in_game: bool, match_started_at: Option<i64>) -> bool {
        let risen = in_game && !self.last_in_game;
        self.last_in_game = in_game;
        if !in_game {
            return false;
        }
        let new_match = match match_started_at {
            Some(key) => self.match_key != Some(key),
            None => risen,
        };
        self.match_key = match_started_at;
        new_match
    }
}

/// 锁定态翻转的反馈（`toggle-lock`）：`was_locked` 是这一帧（多半还是翻转前）的锁定值，按它推断翻转后的方向。
fn lock_feedback(was_locked: bool) {
    if was_locked {
        super::tools::flash_panel_tools();
    } else {
        super::tools::collapse_floating_pops();
    }
}

fn handle_hotkey(ctx: OverlayCtx, payload: &OverlayHotkeyPayload) {
    let Some(ev) = HotkeyEvent::from_payload(payload) else {
        return;
    };
    // TS `if (!ev || !state) return`：首帧前不响应
    let Some(was_locked) = ctx
        .state
        .with_untracked(|s| s.as_ref().map(|s| s.settings.click_through_locked))
    else {
        return;
    };
    match ev {
        HotkeyEvent::ToggleLock => lock_feedback(was_locked),
        HotkeyEvent::TogglePanel(p) => ctx.ui.toggle_hotkey_hidden(p),
        HotkeyEvent::NextDeck => {}
    }
}

fn handle_peek(ctx: OverlayCtx, active: bool) {
    ctx.ui.peek.set(active);
    if !active {
        super::tip::hide_tip();
        // TS `if (cardPopCtl.activeCardId()) hideCardPop()`：钉住的也收
        if crate::components::card_zoom::card_zoom_active() {
            crate::components::card_zoom::hide_card_zoom();
        }
    }
}

/// 热键 / 窥视的接线（壳根上调用一次）：订阅两路宿主事件，新一局放回热键收起的面板。
pub(crate) fn install(ctx: OverlayCtx) {
    let input = Memo::new(move |_| {
        ctx.frame
            .game
            .with(|g| g.as_ref().map(|g| (g.in_game, g.match_started_at)))
    });
    let book = Rc::new(RefCell::new(HotkeyBook::default()));
    Effect::new(move |_| {
        let Some((in_game, key)) = input.get() else {
            return;
        };
        let hidden = ctx.ui.hotkey_hidden;
        if book.borrow_mut().step(in_game, key) && hidden.with_untracked(|h| h.contains(&true)) {
            hidden.set([false; 4]);
        }
    });
    host::on_overlay_hotkey(move |payload| handle_hotkey(ctx, &payload));
    host::on_overlay_peek(move |active| handle_peek(ctx, active));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payload(action: OverlayHotkeyAction, panel: Option<&str>) -> OverlayHotkeyPayload {
        OverlayHotkeyPayload {
            action,
            panel: panel.map(str::to_owned),
        }
    }

    /// TS `parseOverlayHotkey`：`toggle-panel` 要合法面板名；其余动作不看 `panel`。
    #[test]
    fn payload_validation_matches_ts() {
        use OverlayHotkeyAction as A;
        assert_eq!(
            HotkeyEvent::from_payload(&payload(A::ToggleLock, None)),
            Some(HotkeyEvent::ToggleLock)
        );
        assert_eq!(
            HotkeyEvent::from_payload(&payload(A::NextDeck, Some("junk"))),
            Some(HotkeyEvent::NextDeck)
        );
        assert_eq!(
            HotkeyEvent::from_payload(&payload(A::TogglePanel, Some("opp"))),
            Some(HotkeyEvent::TogglePanel(PanelName::Opp))
        );
        assert_eq!(
            HotkeyEvent::from_payload(&payload(A::TogglePanel, Some("arena"))),
            Some(HotkeyEvent::TogglePanel(PanelName::Arena))
        );
        assert_eq!(
            HotkeyEvent::from_payload(&payload(A::TogglePanel, None)),
            None
        );
        assert_eq!(
            HotkeyEvent::from_payload(&payload(A::TogglePanel, Some("main"))),
            None
        );
    }

    /// 宿主的线上载荷（`hm-app` `OVERLAY_HOTKEY_BINDINGS` 序列化出来的形状）按契约类型解得出，非法的解不出。
    #[test]
    fn wire_payloads_decode() {
        let p: OverlayHotkeyPayload =
            serde_json::from_str(r#"{"action":"toggle-panel","panel":"bg"}"#).expect("合法");
        assert_eq!(
            HotkeyEvent::from_payload(&p),
            Some(HotkeyEvent::TogglePanel(PanelName::Bg))
        );
        let p: OverlayHotkeyPayload =
            serde_json::from_str(r#"{"action":"toggle-lock"}"#).expect("合法");
        assert_eq!(HotkeyEvent::from_payload(&p), Some(HotkeyEvent::ToggleLock));
        for bad in [
            r#"{"action":"toggleLock"}"#,
            r#"{"panel":"deck"}"#,
            r#""toggle-lock""#,
            "null",
        ] {
            assert!(
                serde_json::from_str::<OverlayHotkeyPayload>(bad).is_err(),
                "{bad}"
            );
        }
    }

    /// IR-F-18：只在新一局开始时放回；同一局里（含结算 / 局间等待）不放；宿主没给键时按「由局外进局内」。
    #[test]
    fn hotkey_hides_reset_only_on_new_match() {
        let mut b = HotkeyBook::default();
        assert!(!b.step(false, None), "局外");
        assert!(b.step(true, Some(100)), "进第一局");
        assert!(!b.step(true, Some(100)), "同一局");
        assert!(!b.step(false, Some(100)), "结算 / 局间");
        assert!(!b.step(false, None));
        assert!(b.step(true, Some(200)), "下一局");
        assert!(!b.step(true, Some(200)));
        // 宿主没给键：按上升沿
        let mut b = HotkeyBook::default();
        assert!(b.step(true, None), "局外 → 局内");
        assert!(!b.step(true, None));
        assert!(!b.step(false, None));
        assert!(b.step(true, None));
        // 键从无到有也算新一局
        assert!(b.step(true, Some(5)));
    }

    /// 源码锁（overlayPanelsIrDom「IR-F-06：锁定翻转（托盘 / 主窗 / 热键任一来源）收起已固定的卡图大图、图例与工具弹层」，
    /// r15-test-ledger G25）：
    /// - 统一收起 `tools::collapse_floating_pops` 收工具弹层、图例、卡牌大图（`hide_card_zoom` 含钉住的）与自绘说明；
    /// - 托盘 / 主窗 / 工具条锁定经设置回推：壳在「刚锁上」那一帧收（`phase::locked_just_now`，首帧与解锁不收，
    ///   `phase::tests::lock_flip_ignores_first_frame` 锁判定）；
    /// - 锁定热键：事件可能先于新一帧到，按翻转前的锁定值当场收（解锁方向改亮工具条）。
    ///
    /// DOM 层面的「三者真的 hidden」交 D2 探针（ts-test-ledger.md §3.3）。
    #[test]
    fn lock_paths_collapse_floating_pops() {
        let fn_body = |src: &'static str, head: &str| -> &'static str {
            src.split(head)
                .nth(1)
                .and_then(|b| b.split("\n}\n").next())
                .unwrap_or_default()
        };
        let collapse = fn_body(
            include_str!("tools.rs"),
            "pub(crate) fn collapse_floating_pops() {",
        );
        for call in [
            "close_tool_pops(ctx)",
            "legend::hide_legend()",
            "card_zoom::hide_card_zoom()",
            "tip::hide_tip()",
        ] {
            assert!(collapse.contains(call), "统一收起缺 {call}：{collapse}");
        }
        let feedback = fn_body(
            include_str!("hotkey.rs"),
            "fn lock_feedback(was_locked: bool) {",
        );
        let (unlock, lock) = feedback.split_once("} else {").unwrap_or_default();
        assert!(unlock.contains("flash_panel_tools()"), "{feedback}");
        assert!(lock.contains("collapse_floating_pops()"), "{feedback}");
        let phase = include_str!("phase.rs");
        let effect = phase
            .split("locked_just_now(prev.flatten(), now)")
            .nth(1)
            .and_then(|b| b.split("now\n").next())
            .unwrap_or_default();
        assert!(effect.contains("collapse_floating_pops()"), "{effect}");
    }

    /// r15 重评 r14-ovl-fix-a §2「热键收起不接重涂」——保持现状：TS `toggle-panel` 虽调 `render()`，宿主帧没变时各面板
    /// 指纹早退、`anyDirty` 为假，不跑 `reconcileCardPop` / `popSynergy.repaint`（`overlay.ts` 715–723）；只有真的重建了
    /// 内容（放回竞技场舞台时 `invalidateOverlayFps(['arena'])`、卡组面板收起后对手面板接手整局告警）才重涂。hm-ui 的热键
    /// 收起只翻面板根 class；真有行增删时由壳的本地重建观察（`<body>` 子树的子节点增删）排重涂 + 锚点核对——两边都是
    /// 「重建才重涂」。热键路径不直接重涂 / 核对：锚点行在 `display:none` 下矩形全 0，核对会把大图挪到视口边距处。
    #[test]
    fn toggle_panel_only_flips_hotkey_hidden() {
        let src = include_str!("hotkey.rs");
        let body = &src[src.find("fn handle_hotkey(").expect("handle_hotkey")..];
        let body = &body[..body.find("\n}\n").expect("handle_hotkey 结尾")];
        assert!(body.contains("HotkeyEvent::TogglePanel(p) => ctx.ui.toggle_hotkey_hidden(p),"));
        assert!(
            !body.contains("repaint") && !body.contains("reconcile"),
            "{body}"
        );
        let shell = include_str!("mod.rs");
        let observe = &shell[shell
            .find("fn observe_local_rebuilds(")
            .expect("observe_local_rebuilds")..];
        let observe = &observe[..observe.find("\n}\n").expect("observe_local_rebuilds 结尾")];
        assert!(observe.contains("set_subtree(true)") && observe.contains("set_child_list(true)"));
    }
}
