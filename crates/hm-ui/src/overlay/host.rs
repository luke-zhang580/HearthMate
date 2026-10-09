//! 悬浮层命令与事件薄壳（WASM-BRIEF-w4 §4.6）：TS `tauri/api.ts` 的 `createTauriOverlayApi`（悬浮层 / 独立面板窗的
//! 最小暴露面）。命令名用通道名（`bridge::command_name` 转 snake），具名参数与 TS `IPC_ARG_NAMES` 一致：
//!
//! | 函数 | 通道 | 具名参数 |
//! | --- | --- | --- |
//! | [`set_setting`] / [`set_setting_detached`] | `set-setting` | `patch`（先过 [`filter_overlay_patch`] 白名单） |
//! | [`deck_lib_list`] | `deck-lib-list` | — |
//! | [`import_deck`] | `import-deck` | `text` |
//! | [`deck_lib_next`] | `deck-lib-next` | — |
//! | [`toggle_secret`] | `toggle-secret` | `cardId` |
//! | [`focus_main`] | `focus-main` | `target: { tab, anchor? }` |
//! | [`overlay_hint_shown`] | `overlay-hint-shown` | — |
//! | [`notify_main`] | `overlay-notify` | `notice: { kind, key }` |
//! | [`bg_pin`] | `bg-pin` | `payload` |
//! | [`report_ignore`] | `overlay-set-ignore` | `payload: { ignore, rects }`（去重在调用方 `hit.rs`，落定结局回调给它） |
//!
//! 两路宿主事件（只收发给本窗口的，同 TS `listenOwn`）：[`on_overlay_hotkey`]（`overlay-hotkey`，载荷
//! `OverlayHotkeyPayload`，形状不符的丢弃）、[`on_overlay_peek`]（`overlay-peek`，只认布尔）。无宿主时都不挂。
//!
//! 失败口径照 TS：拖拽提交 / 置顶这类 fire-and-forget 失败只落日志（`bridge::report_error`），不弹 toast——悬浮层压在
//! 游戏上，没有主窗那样的反馈宿主。

use std::cell::Cell;

use hm_contract::bg_panel::{BgPinReply, BgPinRequest};
use hm_contract::ipc::{IpcApplied, IpcReply, IpcResult};
use hm_contract::overlay::{OverlayHotkeyPayload, OverlayIgnoreRequest};
use hm_contract::types::SavedDeck;
use serde_json::{json, Map, Value};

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
///
/// 本文件三个「数据或失败信封」回包（`set-setting` / `deck-lib-list` / `bg-pin`）一律经 [`bridge::decode_ipc_reply`] /
/// [`bridge::cmd_reply`] 解（r15 s3-size）：不经 `IpcReply` 手写的 `Deserialize`——那一路先把回包树拷成一份新
/// `Value`，再按 `serde_json` 的 `&Value` 后端逐变体试，悬浮层包因此给 `IpcResult` / `UiText` / 皮肤问题 / 卡面详情等
/// 回包类型整套多编一份 `&Value` 解码（W-9）。两路成败、变体、报错文本逐例相同（`bridge` 单测
/// `ipc_reply_from_tree_matches_the_contract_impl`）。
pub(crate) async fn set_setting(
    patch: Map<String, Value>,
) -> Option<Result<IpcReply<IpcApplied>, BridgeError>> {
    let patch = filter_overlay_patch(patch)?;
    let reply = bridge::call("set-setting", json!({ "patch": Value::Object(patch) })).await;
    Some(reply.and_then(|r| bridge::decode_ipc_reply("set-setting", &r)))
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
    match bridge::cmd_reply::<_, Vec<SavedDeck>>("deck-lib-list", &()).await? {
        IpcReply::Data(decks) => Ok(decks),
        IpcReply::Failed(r) => Err(BridgeError::Rejected(r.error.unwrap_or_default())),
    }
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

/// 教练提示真被看见了一次（TS `overlayHintShown`，主进程自增并落盘）。不等回包；通道失败时调 `on_fail`——TS
/// `.catch(() => sessionHintsSeen++)`：会话内退化计数（`tools::coach_visible`）只在落盘失败时涨（审计 a #105）。
pub(crate) fn overlay_hint_shown(on_fail: fn()) {
    leptos::task::spawn_local(async move {
        if let Err(err) = bridge::call("overlay-hint-shown", Value::Null).await {
            bridge::report_error("overlay-hint-shown", &err);
            on_fail();
        }
    });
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
    bridge::cmd_reply("bg-pin", &json!({ "payload": req })).await
}

/// 穿透上报（`overlay-set-ignore`，TS `createIgnoreReporter` 的发送端）：每次调用都发。去重（与上一次发出的 `ignore` +
/// 全部矩形相同就不发）与采样 / 合帧 / 节流（MutationObserver + rAF、16 ms 下限）都在调用方（w4-frame `hit.rs`），去重
/// 记录全模块只有那一份。落定后把「要不要重发」（`ignore_error_needs_resend`）交给 `settled`：宿主拒绝时调用方作废
/// 去重记录，下一次采样必然重发（W4：改前这里另记一份同内容的 `LAST_IGNORE`，两层都是先记账再发、失败不清，IPC 失败
/// 一次宿主就一直用旧矩形）。
///
/// 无宿主（普通浏览器 / 回放测量页）不重发：去重记录留着，同内容的采样仍在调用方被挡住，不会每帧空转；日志照旧只报
/// 第一次（`NO_HOST_LOGGED` 是独立的一格，与去重记录无关）。
///
/// 已 panic（[`crate::fatal::panicked`]）就什么都不做：trap 之后观察器 / rAF 仍会重入 wasm，报出的非空矩形会盖掉 panic
/// hook 发的空矩形、悬浮层重新挡住游戏点击（NEW-r14-ovl-shell-01）。`bridge::call` 在异步段首次轮询时才真发，panic 之前
/// 排下、还没发出的那次在发之前再看一眼（那时也不回调 `settled`）。
pub(crate) fn report_ignore(req: &OverlayIgnoreRequest, settled: impl FnOnce(bool) + 'static) {
    if crate::fatal::panicked() {
        return;
    }
    let args = json!({ "payload": req });
    leptos::task::spawn_local(async move {
        if crate::fatal::panicked() {
            return;
        }
        let resend = match bridge::call("overlay-set-ignore", args).await {
            Ok(_) => false,
            Err(err) => {
                if ignore_error_worth_logging(&err, &NO_HOST_LOGGED) {
                    bridge::report_error("overlay-set-ignore", &err);
                }
                ignore_error_needs_resend(&err)
            }
        };
        settled(resend);
    });
}

thread_local! {
    /// 无宿主（普通浏览器 / 回放测量页）时的 `overlay-set-ignore` 失败已经报过一次（w4-d2 §10.1：此前每帧一条 console.error）
    static NO_HOST_LOGGED: Cell<bool> = const { Cell::new(false) };
}

/// 穿透上报失败要不要落日志：无宿主只报第一次，其余失败（宿主拒绝等）照旧每次都报。
fn ignore_error_worth_logging(
    err: &BridgeError,
    no_host_logged: &'static std::thread::LocalKey<Cell<bool>>,
) -> bool {
    *err != BridgeError::NoHost || !no_host_logged.replace(true)
}

/// 穿透上报失败后要不要重发（W4）：只有宿主拒绝（invoke 的 Promise reject）——宿主没收下这次矩形。无宿主是常态、重发只会
/// 空转；编码失败每次都一样；回包解码失败时宿主已经收下了矩形。
fn ignore_error_needs_resend(err: &BridgeError) -> bool {
    matches!(err, BridgeError::Rejected(_))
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

    /// w4-d2 §10.1：无宿主时 `overlay-set-ignore` 失败只报第一次；宿主拒绝等其余失败每次照报（有宿主时行为不变）。
    #[test]
    fn set_ignore_no_host_is_logged_once() {
        thread_local! {
            static SAID: Cell<bool> = const { Cell::new(false) };
        }
        let rejected = BridgeError::Rejected("x".to_owned());
        assert!(ignore_error_worth_logging(&rejected, &SAID));
        assert!(ignore_error_worth_logging(&BridgeError::NoHost, &SAID));
        assert!(!ignore_error_worth_logging(&BridgeError::NoHost, &SAID));
        assert!(!ignore_error_worth_logging(&BridgeError::NoHost, &SAID));
        assert!(ignore_error_worth_logging(&rejected, &SAID), "其余失败照报");
    }

    /// W4：只有宿主拒绝（宿主没收下矩形）才让调用方作废去重记录重发；无宿主不重发（否则同内容每帧空转），编码失败
    /// 每次都一样，解码失败时宿主已经收下。
    #[test]
    fn only_host_rejection_resends_ignore_report() {
        assert!(ignore_error_needs_resend(&BridgeError::Rejected(
            "x".to_owned()
        )));
        assert!(!ignore_error_needs_resend(&BridgeError::NoHost));
        assert!(!ignore_error_needs_resend(&BridgeError::Encode(
            "x".to_owned()
        )));
        assert!(!ignore_error_needs_resend(&BridgeError::Decode(
            "x".to_owned()
        )));
    }

    /// NEW-r14-ovl-shell-01：已 panic 时上报函数什么都不做（不排发送、不回调）；源码锁同步段开头、异步段真发之前
    /// 各有一道 `panicked()` 早退。W4：上报函数不另记去重（只有 `hit.rs` 那一份），落定结局在真发之后交回调用方。
    #[test]
    fn report_ignore_is_silent_after_panic() {
        thread_local! {
            static SETTLED: Cell<bool> = const { Cell::new(false) };
        }
        assert!(!crate::fatal::panicked());
        crate::fatal::mark_panicked();
        let req = OverlayIgnoreRequest {
            ignore: false,
            rects: vec![hm_contract::overlay::OverlayRectVM {
                x: 1.0,
                y: 2.0,
                w: 3.0,
                h: 4.0,
            }],
        };
        report_ignore(&req, |_| SETTLED.set(true));
        assert!(!SETTLED.get(), "已 panic：不排发送、不回调");
        let body = include_str!("host.rs")
            .split("fn report_ignore(")
            .nth(1)
            .and_then(|b| b.split("\n}\n").next())
            .unwrap_or_default();
        assert_eq!(
            body.lines().nth(1).map(str::trim),
            Some("if crate::fatal::panicked() {"),
            "同步段第一句就早退"
        );
        assert!(!body.contains("with_borrow"), "上报函数不另记去重");
        let spawn = body.find("spawn_local(").expect("异步发送");
        let gate = body[spawn..].find("crate::fatal::panicked()");
        let call = body[spawn..].find("bridge::call(");
        assert!(
            matches!((gate, call), (Some(g), Some(c)) if g < c),
            "异步段真发之前再看一眼"
        );
        let settle = body[spawn..].find("settled(resend)");
        assert!(
            matches!((call, settle), (Some(c), Some(s)) if c < s),
            "落定结局在真发之后交回调用方"
        );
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
