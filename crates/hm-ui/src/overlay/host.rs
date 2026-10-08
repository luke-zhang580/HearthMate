//! 悬浮层命令与事件薄壳（WASM-BRIEF-w4 §4.6）：TS `tauri/api.ts` 的 `createTauriOverlayApi`（悬浮层 / 独立面板窗的
//! 最小暴露面）。命令名用通道名（`bridge::command_name` 转 snake），具名参数与 TS `IPC_ARG_NAMES` 一致：
//!
//! | 函数 | 通道 | 具名参数 |
//! | --- | --- | --- |
//! | [`set_setting`] / [`set_setting_detached`] | `set-setting` | `patch`（先过 [`filter_overlay_patch`] 白名单） |
//! | [`deck_lib_list`] / [`load_deck_lib`] / [`probe_deck_lib`] | `deck-lib-list` | — |
//! | [`import_deck`] | `import-deck` | `text` |
//! | [`deck_lib_next`] | `deck-lib-next` | — |
//! | [`toggle_secret`] | `toggle-secret` | `cardId` |
//! | [`focus_main`] | `focus-main` | `target: { tab, anchor? }` |
//! | [`overlay_hint_shown`] | `overlay-hint-shown` | — |
//! | [`notify_main`] | `overlay-notify` | `notice: { kind, key }` |
//! | [`bg_pin`] | `bg-pin` | `payload` |
//! | [`report_ignore`] | `overlay-set-ignore` | `payload: { ignore, rects }`（同内容不重发） |
//!
//! 两路宿主事件（只收发给本窗口的，同 TS `listenOwn`）：[`on_overlay_hotkey`]（`overlay-hotkey`，载荷
//! `OverlayHotkeyPayload`，形状不符的丢弃）、[`on_overlay_peek`]（`overlay-peek`，只认布尔）。无宿主时都不挂。
//!
//! 失败口径照 TS：拖拽提交 / 置顶这类 fire-and-forget 失败只落日志（`bridge::report_error`），不弹 toast——悬浮层压在
//! 游戏上，没有主窗那样的反馈宿主。

use std::cell::{Cell, RefCell};

use hm_contract::bg_panel::{BgPinReply, BgPinRequest};
use hm_contract::ipc::{IpcApplied, IpcReply, IpcResult};
use hm_contract::overlay::{OverlayHotkeyPayload, OverlayIgnoreRequest};
use hm_contract::types::SavedDeck;
use serde_json::{json, Map, Value};

use super::ctx::OverlayUi;
use crate::bridge::{self, BridgeError};

/// 悬浮层 / 独立面板窗可写的设置键前缀（TS `OVERLAY_SETTING_KEY_PREFIXES`，宿主 `settings.rs` 同名常量）。
pub(crate) const OVERLAY_SETTING_KEY_PREFIXES: [&str; 2] = ["overlayPos", "overlaySize"];
/// 悬浮层就地工具条可写的显式键（TS `OVERLAY_INPANEL_KEYS`，宿主 `settings.rs` 同名常量）。
pub(crate) const OVERLAY_INPANEL_KEYS: [&str; 6] = [
    "overlayOpacity",
    "overlayFontScale",
    "clickThroughLocked",
    "bgPinnedMinions",
    "bgPinnedRaces",
    "bgPinsRemember",
];

/// 这个设置键悬浮层能不能写（前端先滤、宿主再滤，构成纵深）。
pub(crate) fn overlay_setting_allowed(key: &str) -> bool {
    OVERLAY_SETTING_KEY_PREFIXES
        .iter()
        .any(|p| key.starts_with(p))
        || OVERLAY_INPANEL_KEYS.contains(&key)
}

/// 补丁按白名单过滤（TS `setSetting` 的 `filtered`）：全部被滤掉时 `None`（不发命令）。
pub(crate) fn filter_overlay_patch(mut patch: Map<String, Value>) -> Option<Map<String, Value>> {
    patch.retain(|k, _| overlay_setting_allowed(k));
    (!patch.is_empty()).then_some(patch)
}

/// 悬浮层设置写入：只透传白名单键，全部被滤掉时不发命令、回 `None`（TS 回 `undefined`）。
pub(crate) async fn set_setting(
    patch: Map<String, Value>,
) -> Option<Result<IpcReply<IpcApplied>, BridgeError>> {
    let patch = filter_overlay_patch(patch)?;
    let reply = bridge::call("set-setting", json!({ "patch": Value::Object(patch) })).await;
    Some(reply.and_then(|r| bridge::decode_reply("set-setting", &r)))
}

/// 不等回包的设置写入（拖拽 / 拉伸提交、工具条档位）：失败只落日志；宿主拒收（`ok: false`）同样只记一条。
pub(crate) fn set_setting_detached(patch: Map<String, Value>) {
    leptos::task::spawn_local(async move {
        match set_setting(patch).await {
            Some(Err(err)) => bridge::report_error("set-setting", &err),
            Some(Ok(IpcReply::Failed(r))) => {
                leptos::logging::warn!("[hm-ui] set-setting 被拒：{:?}", r.error);
            }
            Some(Ok(IpcReply::Data(r))) if !r.ok => {
                leptos::logging::warn!("[hm-ui] set-setting 未生效：{:?}", r.error);
            }
            _ => {}
        }
    });
}

/// 卡组库全部卡组（TS `deckLibList`）：失败信封（越权等）按 `Rejected` 交回。
pub(crate) async fn deck_lib_list() -> Result<Vec<SavedDeck>, BridgeError> {
    match bridge::cmd::<_, IpcReply<Vec<SavedDeck>>>("deck-lib-list", &()).await? {
        IpcReply::Data(decks) => Ok(decks),
        IpcReply::Failed(r) => Err(BridgeError::Rejected(r.error.unwrap_or_default())),
    }
}

thread_local! {
    /// [`probe_deck_lib`] 的在途标记（TS `deckLibProbe`）
    static DECK_LIB_PROBING: Cell<bool> = const { Cell::new(false) };
    /// [`overlay_hint_shown`] 通道失败时的会话内计数（TS `sessionHintsSeen`）
    static SESSION_HINTS_SEEN: Cell<u32> = const { Cell::new(0) };
    /// 上一次发出的穿透上报（[`report_ignore`] 同内容不重发）
    static LAST_IGNORE: RefCell<Option<OverlayIgnoreRequest>> = const { RefCell::new(None) };
}

/// 重新拉一次卡组库写进 `ui.deck_lib`（TS `loadDeckLib`：工具条「切换卡组」弹层每次打开都拉）。失败按空库（按钮给
/// 「卡组库为空」而不是静默什么都不做）。
pub(crate) fn load_deck_lib(ui: OverlayUi) {
    leptos::task::spawn_local(async move {
        let decks = match deck_lib_list().await {
            Ok(decks) => decks,
            Err(err) => {
                bridge::report_error("deck-lib-list", &err);
                Vec::new()
            }
        };
        ui.deck_lib.set(Some(decks));
        DECK_LIB_PROBING.set(false);
    });
}

/// 后台探测一次（TS `deckLibHasDecks` 的探测：缓存还没拉过、也没有在途的才拉；无卡组等待卡的教练行用）。
pub(crate) fn probe_deck_lib(ui: OverlayUi) {
    if ui.deck_lib.with_untracked(Option::is_some) || DECK_LIB_PROBING.replace(true) {
        return;
    }
    load_deck_lib(ui);
}

/// 换上一套卡组（TS `importDeck`）。
pub(crate) async fn import_deck(text: String) -> Result<IpcResult, BridgeError> {
    bridge::cmd("import-deck", &json!({ "text": text })).await
}

/// 卡组库的下一套（TS `deckLibNext`，宿主定位与导入，IR2-C-06）：`ok: false` 时 `error` 是 `empty` / `noOther` 等。
pub(crate) async fn deck_lib_next() -> Result<IpcResult, BridgeError> {
    bridge::cmd("deck-lib-next", &()).await
}

/// 奥秘候选手动排除 / 恢复（TS `toggleSecret`）：结果随下一帧回推，不等回包。
pub(crate) fn toggle_secret(card_id: &str) {
    let args = json!({ "cardId": card_id });
    leptos::task::spawn_local(async move {
        if let Err(err) = bridge::call("toggle-secret", args).await {
            bridge::report_error("toggle-secret", &err);
        }
    });
}

/// `focus-main` 的 `target`（TS `{ tab, anchor }`：`anchor` 缺省整键省略）。
pub(crate) fn focus_target(tab: &str, anchor: Option<&str>) -> Value {
    let mut target = Map::new();
    target.insert("tab".to_owned(), Value::from(tab));
    if let Some(anchor) = anchor {
        target.insert("anchor".to_owned(), Value::from(anchor));
    }
    Value::Object(target)
}

/// 把主窗叫到前台并深链（TS `focusMain(tab, anchor)`）。
pub(crate) fn focus_main(tab: &str, anchor: Option<&str>) {
    let args = json!({ "target": focus_target(tab, anchor) });
    leptos::task::spawn_local(async move {
        if let Err(err) = bridge::call("focus-main", args).await {
            bridge::report_error("focus-main", &err);
        }
    });
}

/// 教练提示真被看见了一次（TS `overlayHintShown`，主进程自增并落盘）。通道失败时退化为会话内计数
/// （[`session_hints_seen`]，TS `sessionHintsSeen++`）。
pub(crate) fn overlay_hint_shown() {
    leptos::task::spawn_local(async move {
        if bridge::call("overlay-hint-shown", Value::Null)
            .await
            .is_err()
        {
            SESSION_HINTS_SEEN.set(SESSION_HINTS_SEEN.get().saturating_add(1));
        }
    });
}

/// [`overlay_hint_shown`] 通道失败的次数（TS `coachVisible` 取 `max(overlayHintsSeen, sessionHintsSeen)`）。
pub(crate) fn session_hints_seen() -> u32 {
    SESSION_HINTS_SEEN.get()
}

/// 请主窗弹一条提示（TS `notifyMain(kind, key)`，主窗转 toast）。
pub(crate) fn notify_main(kind: &str, key: &str) {
    let args = json!({ "notice": { "kind": kind, "key": key } });
    leptos::task::spawn_local(async move {
        if let Err(err) = bridge::call("overlay-notify", args).await {
            bridge::report_error("overlay-notify", &err);
        }
    });
}

/// 战棋置顶（`bg-pin`，WP-4C）：回包带提交后的置顶快照。
pub(crate) async fn bg_pin(req: BgPinRequest) -> Result<IpcReply<BgPinReply>, BridgeError> {
    bridge::cmd("bg-pin", &json!({ "payload": req })).await
}

/// 穿透上报（`overlay-set-ignore`，TS `createIgnoreReporter` 的发送端）：与上一次发出的内容（`ignore` + 全部矩形）相同就
/// 不发。采样 / 合帧 / 节流（MutationObserver + rAF、16 ms 下限）在调用方（w4-frame `hit.rs`）。
pub(crate) fn report_ignore(req: &OverlayIgnoreRequest) {
    let same = LAST_IGNORE.with_borrow(|last| last.as_ref() == Some(req));
    if same {
        return;
    }
    LAST_IGNORE.with_borrow_mut(|last| *last = Some(req.clone()));
    let args = json!({ "payload": req });
    leptos::task::spawn_local(async move {
        if let Err(err) = bridge::call("overlay-set-ignore", args).await {
            bridge::report_error("overlay-set-ignore", &err);
        }
    });
}

/// 订阅 `overlay-hotkey`（全局热键推送，载荷形状不符的丢弃并记一条日志）。无宿主时不挂。壳根上订阅一次。
pub(crate) fn on_overlay_hotkey(cb: impl FnMut(OverlayHotkeyPayload) + 'static) {
    if let Err(err) = bridge::listen_event::<OverlayHotkeyPayload>("overlay-hotkey", cb) {
        if err != BridgeError::NoHost {
            leptos::logging::warn!("[hm-ui] 订阅 overlay-hotkey 失败：{err}");
        }
    }
}

/// 订阅 `overlay-peek`（锁定态按住 Alt 的临时交互进出，只认布尔）。无宿主时不挂。壳根上订阅一次。
pub(crate) fn on_overlay_peek(cb: impl FnMut(bool) + 'static) {
    if let Err(err) = bridge::listen_event::<bool>("overlay-peek", cb) {
        if err != BridgeError::NoHost {
            leptos::logging::warn!("[hm-ui] 订阅 overlay-peek 失败：{err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST_SETTINGS: &str = include_str!("../../../hm-app/src/settings.rs");

    /// 宿主 `settings.rs` 里 `const <name>: [&str; N] = [ … ];` 的全部字符串字面量（与 TS `tauriBridge.test.ts` 同一做法：
    /// 读宿主源码逐项对拍，宿主加了可写键而这里没跟时失败）。
    fn host_const(name: &str) -> Vec<String> {
        let head = format!("const {name}:");
        let start = HOST_SETTINGS.find(&head).expect("宿主有这个常量");
        let rest = &HOST_SETTINGS[start..];
        let body = &rest[rest.find("= [").expect("数组字面量")..rest.find("];").expect("数组结尾")];
        body.split('"')
            .skip(1)
            .step_by(2)
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn whitelist_matches_host_constants() {
        assert_eq!(
            host_const("OVERLAY_SETTING_KEY_PREFIXES"),
            OVERLAY_SETTING_KEY_PREFIXES
        );
        assert_eq!(host_const("OVERLAY_INPANEL_KEYS"), OVERLAY_INPANEL_KEYS);
    }

    #[test]
    fn patch_filter_keeps_only_whitelisted_keys() {
        let mut patch = Map::new();
        patch.insert("overlayPosDeck".into(), json!({ "x": 1, "y": 2 }));
        patch.insert("overlaySizeOpp".into(), json!({ "w": 300, "h": -1 }));
        patch.insert("clickThroughLocked".into(), json!(false));
        patch.insert("hsPath".into(), json!("C:/evil"));
        patch.insert("showSecrets".into(), json!(false));
        let kept = filter_overlay_patch(patch).expect("有可写键");
        let mut keys: Vec<&str> = kept.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            ["clickThroughLocked", "overlayPosDeck", "overlaySizeOpp"]
        );
        let mut only_bad = Map::new();
        only_bad.insert("uiMode".into(), json!("expert"));
        assert_eq!(filter_overlay_patch(only_bad), None, "全滤掉不发命令");
        assert_eq!(filter_overlay_patch(Map::new()), None);
        assert!(overlay_setting_allowed("overlayPosStreamerMaskBg"));
        assert!(!overlay_setting_allowed("overlayEnabled"), "前缀之外不放行");
    }

    #[test]
    fn focus_target_omits_missing_anchor() {
        assert_eq!(focus_target("settings", None), json!({ "tab": "settings" }));
        assert_eq!(
            focus_target("deck", Some("import-box")),
            json!({ "tab": "deck", "anchor": "import-box" })
        );
    }
}
