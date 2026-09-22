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
//! | `deckstring.clipboardDeckIfChanged` | [`hm_core::deckstring::clipboard_deck_if_changed`]（直接用 hm-core 那份） |
//!
//! # 载荷是**一个字符串**
//!
//! TS：`mainWin.webContents.send('clipboard-deck', result.notify)`，`notify` 就是卡组码。
//! 前端 shim 也按字符串收（`createEventFanout<string>`，非字符串一律丢弃），
//! 所以这里发对象会被静默丢掉——曾经就是这样，整条剪贴板导入提示都到不了渲染层。
//!
//! 判定同样不自己写：形状判定挡不住「`AAE` 开头但解不开的 base64」，而 TS 用的是
//! `extractDeckstring`（逐行找出**能真正解码**的那一行），hm-core 的同名函数是它的逐行翻译。

use tauri::{AppHandle, Manager as _};
use tauri_plugin_clipboard_manager::ClipboardExt as _;

use crate::context::AppContext;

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
        let result = hm_core::deckstring::clipboard_deck_if_changed(
            &text,
            &c.last_clipboard_text,
            current.as_deref(),
        );
        c.last_clipboard_text = result.last_text;
        result.notify
    });
    let Some(code) = notify else { return };
    let Some(main) = crate::windows::main_window(app) else {
        return;
    };
    // 定向到主窗（AR-04）：`WebviewWindow::emit` 是全局广播
    if let Err(e) = crate::app::emit_to_window(app, main.label(), "clipboard-deck", &code) {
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
    use hm_core::deckstring::clipboard_deck_if_changed;

    /// 金标 `fixtures/golden/deckstring/vectors.json` 里的一条真码（能真正解开）。
    const CODE: &str = "AAEBAd7wBBWe+Qan/Aaq/Abl/galhQe0jwfBjweFlQfSlweLmAf8rwePsQfQsgfTsgftsgeEvQem4Aeo4Aer4Afg9gfm9gcDw/wGp+AH++AHAangBwMA";

    /// 三道闸门与 TS `clipboardDeckIfChanged` 一致；载荷是**码本身**，不是对象。
    #[test]
    fn three_gates_before_notifying() {
        // 1. 文本没变
        let same = clipboard_deck_if_changed(CODE, CODE, None);
        assert!(same.notify.is_none());
        // 2. 不是卡组码：文本仍要记账，否则会反复解码
        let junk = clipboard_deck_if_changed("random text", "", None);
        assert!(junk.notify.is_none());
        assert_eq!(junk.last_text, "random text");
        // 3. 就是当前这套
        assert!(clipboard_deck_if_changed(CODE, "", Some(CODE))
            .notify
            .is_none());
        // 真的该通知：客户端粘贴的整段文本里也能抠出来
        let pasted = format!("### 龙牧\n# 职业：牧师\n#\n{CODE}\n#\n# 复制到剪贴板…");
        assert_eq!(
            clipboard_deck_if_changed(&pasted, "", Some("OTHER")).notify,
            Some(CODE.to_string())
        );
    }

    /// 形状对但解不开的串不通知——这正是本包原先自写的形状判定挡不住的那一类。
    #[test]
    fn shape_alone_is_not_enough() {
        let fake = "AAE".to_string() + &"A".repeat(40);
        assert!(clipboard_deck_if_changed(&fake, "", None).notify.is_none());
    }
}
