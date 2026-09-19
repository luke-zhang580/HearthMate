//! 剪贴板卡组码监听（`mainShell.ts` 的剪贴板段）。
//!
//! 轮询剪贴板文本，发现**新的**卡组码就给主窗发 `clipboard-deck` 事件。
//! 节拍由 [`crate::policy::clipboard_poll_interval_ms`] 决定：托盘隐藏且炉石未运行时降频
//! （8 s），否则 2 s。窗口重新显示时立即扫一次，避免漏掉卡组码。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `mainShell.pollClipboard` | [`poll_clipboard`] |
//! | `mainShell.syncClipboardWatch` / `clipboardPollMs` | [`sync_clipboard_watch`] |
//! | `deckstring.clipboardDeckIfChanged` | [`clipboard_deck_if_changed`]（W2 换 `hm_core::deckstring` 的真解码） |

use serde::Serialize;
use tauri::{AppHandle, Emitter as _, Manager as _};
use tauri_plugin_clipboard_manager::ClipboardExt as _;

use crate::context::AppContext;

/// `clipboard-deck` 事件的载荷（与 TS `clipboardDeckIfChanged().notify` 同形）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardDeck {
    /// 卡组码
    pub code: String,
    /// 卡组名（能从注释行读到时）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// 一次剪贴板判定的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardCheck {
    /// 本次读到的文本（存回上下文，作为「上一次」）
    pub last_text: String,
    /// 需要通知渲染层的卡组；`None` = 没变化 / 不是卡组码 / 就是当前这套
    pub notify: Option<ClipboardDeck>,
}

/// 卡组码的粗形状：Base64 且以 `AAE` 开头（炉石卡组码的固定前缀，版本 1 + 各种格式）。
///
/// 这里**只做形状判定**，真正的解码在 hm-core（W1-rules）。
/// 形状不对就不通知，省掉「每次复制一段普通文字都弹一次」。
#[must_use]
pub fn looks_like_deck_code(s: &str) -> bool {
    let t = s.trim();
    if t.len() < 16 || t.len() > 4096 || !t.starts_with("AAE") {
        return false;
    }
    t.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=')
}

/// 从多行剪贴板文本里挑出卡组码与（可选的）卡组名。
///
/// 炉石客户端复制出来的是「`### 卡组名` + 注释若干行 + 卡组码」。
#[must_use]
pub fn extract_deck(text: &str) -> Option<ClipboardDeck> {
    let mut name = None;
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("###") {
            let n = rest.trim();
            if !n.is_empty() {
                name = Some(n.to_string());
            }
            continue;
        }
        if looks_like_deck_code(t) {
            return Some(ClipboardDeck {
                code: t.to_string(),
                name,
            });
        }
    }
    None
}

/// 剪贴板变化判定（TS `clipboardDeckIfChanged`）。
///
/// 三道闸：文本没变不通知、不是卡组码不通知、就是当前这套也不通知。
#[must_use]
pub fn clipboard_deck_if_changed(
    text: &str,
    last_text: &str,
    current_deck_code: Option<&str>,
) -> ClipboardCheck {
    if text == last_text {
        return ClipboardCheck {
            last_text: text.to_string(),
            notify: None,
        };
    }
    let notify = extract_deck(text).filter(|d| Some(d.code.as_str()) != current_deck_code);
    ClipboardCheck {
        last_text: text.to_string(),
        notify,
    }
}

/// 扫一次剪贴板（TS `pollClipboard`）。读失败静默忽略。
pub fn poll_clipboard(app: &AppHandle) {
    let Ok(text) = app.clipboard().read_text() else {
        // 别的程序正占着剪贴板 / 内容不是文本：跳过这一拍
        return;
    };
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let notify = ctx.with(|c| {
        let current = c.tracker.deck_code();
        let result = clipboard_deck_if_changed(&text, &c.last_clipboard_text, current.as_deref());
        c.last_clipboard_text = result.last_text;
        result.notify
    });
    let Some(deck) = notify else { return };
    let Some(main) = crate::windows::main_window(app) else {
        return;
    };
    if let Err(e) = main.emit("clipboard-deck", &deck) {
        tracing::warn!("[clipboard] 推送失败：{e}");
    }
}

/// 按设置启停轮询（TS `syncClipboardWatch`）。
///
/// 节拍变了要重建定时器；没变则什么都不做（避免无谓重建）。
/// 定时器本身是一个 `spawn` 的循环，靠 `clipboard_poll_interval` 这个「代际」值自行退出。
pub fn sync_clipboard_watch(app: &AppHandle) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let want = ctx.with(|c| {
        if !c.settings.flag("clipboardWatch") {
            c.clipboard_poll_interval = 0;
            return 0;
        }
        let visible = crate::windows::main_window(app)
            .and_then(|w| w.is_visible().ok())
            .unwrap_or(false);
        let hidden_to_tray = crate::policy::clipboard_hidden_to_tray(
            c.settings.flag("minimizeToTray"),
            true,
            visible,
        );
        crate::policy::clipboard_poll_interval_ms(hidden_to_tray, c.hs_process_running)
    });
    if want == 0 {
        return;
    }
    let already = ctx.with(|c| {
        if c.clipboard_poll_interval == want {
            return true;
        }
        c.clipboard_poll_interval = want;
        false
    });
    if already {
        return;
    }
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_millis(want));
        loop {
            ticker.tick().await;
            let Some(ctx) = handle.try_state::<AppContext>() else {
                return;
            };
            // 节拍变了（别的循环接手）或开关关了 / 正在退出：本循环退场
            let keep = ctx.with(|c| c.clipboard_poll_interval == want && !c.is_quitting);
            if !keep {
                return;
            }
            poll_clipboard(&handle);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{clipboard_deck_if_changed, extract_deck, looks_like_deck_code, ClipboardDeck};

    const CODE: &str = "AAECAaIHBPCsBJGuBLKuBMCuBA0AAA==";

    #[test]
    fn deck_code_shape() {
        assert!(looks_like_deck_code(CODE));
        assert!(looks_like_deck_code(&format!("  {CODE}  ")));
        assert!(!looks_like_deck_code("hello world"));
        assert!(!looks_like_deck_code("AAE"), "太短");
        assert!(
            !looks_like_deck_code("BBECAaIHBPCsBJGuBLKuBMCuBA0AAA=="),
            "前缀不对"
        );
        assert!(!looks_like_deck_code(&"A".repeat(5000)), "太长");
        assert!(
            !looks_like_deck_code("AAEC AaIHBPCsBJGuBLKuBMCuBA=="),
            "含空格"
        );
    }

    #[test]
    fn extracts_name_and_code_from_client_paste() {
        let text = format!("### 龙牧\n# 职业：牧师\n#\n{CODE}\n#\n# 复制到剪贴板…");
        let deck = extract_deck(&text).expect("能读出卡组");
        assert_eq!(deck.code, CODE);
        assert_eq!(deck.name.as_deref(), Some("龙牧"));
        // 只有码没有名字
        let bare = extract_deck(CODE).expect("能读出卡组");
        assert_eq!(bare.name, None);
        assert!(extract_deck("just some text").is_none());
        assert!(extract_deck("").is_none());
    }

    #[test]
    fn three_gates_before_notifying() {
        // 1. 文本没变
        let same = clipboard_deck_if_changed(CODE, CODE, None);
        assert!(same.notify.is_none());
        assert_eq!(same.last_text, CODE);
        // 2. 不是卡组码
        let junk = clipboard_deck_if_changed("random text", "", None);
        assert!(junk.notify.is_none());
        assert_eq!(
            junk.last_text, "random text",
            "文本仍要记账，否则会反复判定"
        );
        // 3. 就是当前这套
        let current = clipboard_deck_if_changed(CODE, "", Some(CODE));
        assert!(current.notify.is_none());
        // 真的该通知
        let hit = clipboard_deck_if_changed(CODE, "", Some("OTHER"));
        assert_eq!(
            hit.notify,
            Some(ClipboardDeck {
                code: CODE.to_string(),
                name: None
            })
        );
    }

    #[test]
    fn payload_serializes_without_absent_name() {
        let d = ClipboardDeck {
            code: "x".to_string(),
            name: None,
        };
        assert_eq!(
            serde_json::to_string(&d).expect("序列化"),
            r#"{"code":"x"}"#
        );
        let named = ClipboardDeck {
            code: "x".to_string(),
            name: Some("n".to_string()),
        };
        assert_eq!(
            serde_json::to_string(&named).expect("序列化"),
            r#"{"code":"x","name":"n"}"#
        );
    }
}
