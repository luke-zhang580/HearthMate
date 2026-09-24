//! 全局热键组（`mainShell.ts` 的热键段，O5）。
//!
//! 七个键：整层开关 `hotkeyToggleOverlay` + [`crate::policy::OVERLAY_HOTKEY_BINDINGS`] 的六个。
//! 任一热键改动都要**整组重注册**（`unregister_all` 后重来）。
//!
//! 失败（被别的程序占用）只记第一个失败的加速键给状态页，其余照常注册——
//! 一个键被占用不该把整组热键都废掉。
//!
//! # 加速键语法
//!
//! Electron 的 `globalShortcut` 用 `Alt+H` / `CommandOrControl+Shift+O`；
//! Tauri 的 `tauri-plugin-global-shortcut`（解析器是 `global-hotkey 0.8` 的 `Shortcut: FromStr`）
//! 基本是同一套，**唯一例外是回车**：Electron 认 `Return`，global-hotkey 只认 `Enter`
//! （IR2-C-02）。所以注册前与设置净化都先过 [`crate::policy::normalize_hotkey_accel`]：
//! 既有 settings.json 里的 `…+Return` 读盘即改写成 `…+Enter`。解析不了的串按「未配置」处理
//! （[`parse_accelerator`]），不让一个手改坏的设置值把整组热键带崩。

use tauri::{AppHandle, Manager as _};
use tauri_plugin_global_shortcut::{GlobalShortcutExt as _, Shortcut};

use hm_core::types::HotkeyRegisterFailure;

use crate::context::AppContext;
use crate::policy::{self, OverlayHotkeyAction, OverlayHotkeyPayload, OVERLAY_HOTKEY_BINDINGS};

/// 整层开关热键的设置键（其余六个在 [`OVERLAY_HOTKEY_BINDINGS`]）。
const TOGGLE_OVERLAY_KEY: &str = "hotkeyToggleOverlay";

/// 解析加速键；空白与非法串都回 `None`（TS `overlayHotkeyAccel` + 注册失败兜底）。
#[must_use]
pub fn parse_accelerator(raw: &str) -> Option<Shortcut> {
    let accel = policy::normalize_hotkey_accel(policy::overlay_hotkey_accel(Some(raw)));
    if accel.is_empty() {
        return None;
    }
    accel.parse::<Shortcut>().ok()
}

/// 注册全部全局热键（TS `registerOverlayHotkey`）。
///
/// # Errors
///
/// `unregister_all` 失败时返回错误串（此时新的注册可能与旧的冲突）。
/// 单个键注册失败不算错误，只写进 `hotkeyRegisterError` 供状态页提示。
pub fn register_overlay_hotkeys(app: &AppHandle) -> Result<(), String> {
    let gs = app.global_shortcut();
    if let Err(e) = gs.unregister_all() {
        tracing::warn!("[hotkey] 反注册失败：{e}");
    }
    let Some(ctx) = app.try_state::<AppContext>() else {
        return Err("上下文未装配".to_string());
    };
    let mut wanted: Vec<(&'static str, String, Option<OverlayHotkeyPayload>)> =
        Vec::with_capacity(7);
    ctx.with(|c| {
        wanted.push((
            TOGGLE_OVERLAY_KEY,
            c.settings.text(TOGGLE_OVERLAY_KEY).to_string(),
            None,
        ));
        for (key, payload) in OVERLAY_HOTKEY_BINDINGS {
            wanted.push((key, c.settings.text(key).to_string(), Some(payload)));
        }
    });

    // 失败的每一个都记下（设置键 + 加速键，IR-E-08）：错误挂到对应那一行
    let mut failed: Vec<HotkeyRegisterFailure> = Vec::new();
    for (key, raw, payload) in wanted {
        let accel = policy::overlay_hotkey_accel(Some(&raw)).to_string();
        if accel.is_empty() {
            continue;
        }
        let Some(shortcut) = parse_accelerator(&accel) else {
            tracing::warn!("[hotkey] 无法解析加速键：{accel}");
            failed.push(HotkeyRegisterFailure {
                key: key.to_string(),
                accel,
            });
            continue;
        };
        let handle = app.clone();
        let registered = gs.on_shortcut(shortcut, move |_app, _sc, event| {
            // 只响应按下，否则一次按键会触发两遍（按下 + 抬起）
            if event.state() != tauri_plugin_global_shortcut::ShortcutState::Pressed {
                return;
            }
            // settings 读失败拒写会返回 Err；未捕获会打穿命令线程
            if let Err(e) = run_hotkey(&handle, payload) {
                tracing::warn!("[hotkey] 动作失败：{e}");
            }
        });
        if let Err(e) = registered {
            tracing::warn!("[hotkey] 注册失败 {accel}：{e}");
            failed.push(HotkeyRegisterFailure {
                key: key.to_string(),
                accel,
            });
        }
    }
    set_hotkey_register_failures(app, failed);
    Ok(())
}

/// 一次热键动作。
///
/// `toggle-lock` 与 `next-deck` 的**权威动作在主进程**（改设置 / 换卡组），
/// 推送只是让悬浮层能就地给一句反馈；`toggle-panel` 纯粹是渲染层的显隐，主进程只转发。
fn run_hotkey(app: &AppHandle, payload: Option<OverlayHotkeyPayload>) -> Result<(), String> {
    let Some(payload) = payload else {
        // 整层开关
        crate::tray::toggle_overlay_enabled(app);
        return Ok(());
    };
    match payload.action {
        OverlayHotkeyAction::ToggleLock => crate::tray::toggle_click_through_lock(app),
        OverlayHotkeyAction::NextDeck => switch_to_next_deck(app)?,
        OverlayHotkeyAction::TogglePanel => {}
    }
    send_overlay_hotkey(app, payload);
    Ok(())
}

/// 切换到卡组库里的下一套（O5）；库为空时什么也不做。
fn switch_to_next_deck(app: &AppHandle) -> Result<(), String> {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return Err("上下文未装配".to_string());
    };
    // 卡组码取自卡组库（锁外：DeckLibrary 的读会碰磁盘缓存）；「当前是哪套 → 换下一套」在同一次
    // 引擎持锁内（S5：不进 `Ctx`）
    let codes: Vec<String> = ctx
        .stores()
        .with_deck_lib(|lib| lib.list().into_iter().map(|d| d.code).collect());
    let err = ctx
        .engine()
        .with(|e| {
            let code = policy::next_deck_code(&codes, e.deck_code().as_deref())?;
            e.import_deck(&code)
        })
        .flatten();
    if let Some(e) = err {
        return Err(e);
    }
    crate::app::broadcast(app);
    Ok(())
}

/// 把热键事件推给悬浮层与独立面板（TS `sendOverlayHotkey`）。
///
/// 主窗不在收件人里：它自己有完整界面，用不着热键事件。
/// 每扇窗**定向**发一份（[`crate::app::emit_to_window`]，AR-04）：旧实现逐窗 `win.emit`
/// 实为全局广播，「悬浮层 + k 个面板」时悬浮层收 k+1 份，偶数次 toggle-panel 等于没翻。
pub fn send_overlay_hotkey<R: tauri::Runtime>(app: &AppHandle<R>, payload: OverlayHotkeyPayload) {
    let mut targets = vec![crate::windows::OVERLAY_LABEL.to_string()];
    targets.extend(policy::EXTRA_PANELS.iter().map(|p| p.label().to_string()));
    for label in targets {
        if app.get_webview_window(&label).is_none() {
            continue;
        }
        if let Err(e) =
            crate::app::emit_to_window(app, &label, policy::OVERLAY_HOTKEY_CHANNEL, payload)
        {
            tracing::warn!("[hotkey] 推送失败 {label}：{e}");
        }
    }
}

/// 状态页透出（D4）：仅在值变化时广播，避免设置保存路径上的重复推送。
fn set_hotkey_register_failures(app: &AppHandle, failed: Vec<HotkeyRegisterFailure>) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    if ctx.with(|c| note_hotkey_register_failures(c, failed)) {
        crate::app::broadcast(app);
    }
}

/// 一轮注册的失败清单写进 `Ctx`；返回是否变了（变了才广播）。
///
/// 全部失败项进 `hotkey_register_failures`（IR-E-08：设置页按设置键挂到各自那一行，状态页深链到
/// 第一个失败的行）；`hotkey_register_error` 仍是第一个失败的加速键（兼容字段）。旧实现只记第一个，
/// 设置页又只挂在「显示 / 隐藏悬浮层」那一行：把「锁定」设成被占用的组合，变红的却是好好的 Alt+H。
pub(crate) fn note_hotkey_register_failures(
    c: &mut crate::context::Ctx,
    failed: Vec<HotkeyRegisterFailure>,
) -> bool {
    let first = failed.first().map(|f| f.accel.clone());
    if c.hotkey_register_failures == failed && c.hotkey_register_error == first {
        return false;
    }
    c.hotkey_register_error = first;
    c.hotkey_register_failures = failed;
    true
}

#[cfg(test)]
mod tests {
    use super::parse_accelerator;
    use crate::policy::{normalize_hotkey_accel, overlay_hotkey_accel, OVERLAY_HOTKEY_BINDINGS};

    #[test]
    fn blank_accelerators_are_unconfigured() {
        assert_eq!(overlay_hotkey_accel(Some("   ")), "");
        assert_eq!(overlay_hotkey_accel(None), "");
        assert!(parse_accelerator("").is_none());
        assert!(parse_accelerator("   ").is_none());
    }

    /// settings.json 里的既有加速键串不用迁移：Tauri 与 Electron 用同一套语法。
    #[test]
    fn electron_style_accelerators_parse() {
        for accel in ["Alt+H", "Control+Shift+O", "CommandOrControl+Alt+L", "F8"] {
            assert!(
                parse_accelerator(accel).is_some(),
                "{accel} 解析不了，老用户的热键会失效"
            );
        }
    }

    /// IR2-C-02：设置页热键捕获（`appSettings.ts` 的 `mainKeyOf`）能产出的全部主键名。
    /// `src/test/hotkeyCapture.test.ts` 读这张表，断言捕获器的每个产出都在表里；
    /// 这里断言表里每一项配上修饰键都能被 global-hotkey 解析。
    const CAPTURE_MAIN_KEYS: &[&str] = &[
        "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R",
        "S", "T", "U", "V", "W", "X", "Y", "Z", "0", "1", "2", "3", "4", "5", "6", "7", "8", "9",
        "num0", "num1", "num2", "num3", "num4", "num5", "num6", "num7", "num8", "num9", "F1", "F2",
        "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14", "F15", "F16",
        "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24", "Space", "Enter", "Tab", "`", "-",
        "=", "[", "]", "\\", ";", "'", ",", ".", "/", "Up", "Down", "Left", "Right", "Home", "End",
        "PageUp", "PageDown", "Insert",
    ];

    #[test]
    fn every_capturable_main_key_parses() {
        for key in CAPTURE_MAIN_KEYS {
            for accel in [format!("Ctrl+{key}"), format!("Ctrl+Alt+Shift+{key}")] {
                assert!(
                    parse_accelerator(&accel).is_some(),
                    "设置页能捕获的 {accel} 在 global-hotkey 里解析不了，热键永远注册失败"
                );
            }
        }
    }

    /// IR2-C-02 红测：旧捕获器写下的 `Return`（Electron 语法）也要能注册，且与 `Enter` 是同一个键。
    #[test]
    fn electron_return_is_enter() {
        for (old, new) in [
            ("Ctrl+Return", "Ctrl+Enter"),
            ("Alt+return", "Alt+Enter"),
            ("Shift+RETURN", "Shift+Enter"),
        ] {
            let parsed = parse_accelerator(old);
            assert!(parsed.is_some(), "{old} 解析不了：含回车的热键永远注册失败");
            assert_eq!(
                parsed,
                parse_accelerator(new),
                "{old} 应与 {new} 是同一个键"
            );
        }
        assert_eq!(normalize_hotkey_accel("  Ctrl+Return "), "Ctrl+Enter");
        // 不是回车的段原样保留（含大小写），空白串仍是「未配置」
        assert_eq!(normalize_hotkey_accel("Alt+h"), "Alt+h");
        assert_eq!(normalize_hotkey_accel("   "), "");
    }

    #[test]
    fn broken_accelerator_does_not_take_the_group_down() {
        // 手改坏的设置值按「未配置」处理，注册流程继续跑完其余六个
        assert!(parse_accelerator("NotAKey+++").is_none());
        assert!(parse_accelerator("💥").is_none());
    }

    /// AR-04 回归：悬浮层 + 1 个独立面板时，一次热键每扇悬浮窗**只收一份**。
    ///
    /// 旧实现对每扇窗 `win.emit(..)`，而 Tauri v2 的 `WebviewWindow::emit` 是全局广播
    /// （所有监听器都收）→ 悬浮层收 2 份，toggle-panel 翻两次等于没翻；主窗也被波及。
    #[test]
    fn hotkey_reaches_each_overlay_window_exactly_once() {
        use crate::policy::{OverlayHotkeyAction, OverlayHotkeyPayload, OVERLAY_HOTKEY_CHANNEL};
        let app = crate::test_support::mock_app(&["main", "overlay", "panel-deck"]);
        let got = crate::test_support::count_window_events(
            app.handle(),
            &["main", "overlay", "panel-deck"],
            OVERLAY_HOTKEY_CHANNEL,
        );
        super::send_overlay_hotkey(
            app.handle(),
            OverlayHotkeyPayload {
                action: OverlayHotkeyAction::TogglePanel,
                panel: Some(crate::policy::ExtraPanel::Deck),
            },
        );
        assert_eq!(crate::test_support::count(&got, "overlay"), 1);
        assert_eq!(crate::test_support::count(&got, "panel-deck"), 1);
        assert_eq!(
            crate::test_support::count(&got, "main"),
            0,
            "主窗不在收件人里"
        );
    }

    /// IR-E-08：注册失败的每一个热键都按设置键记下（设置页挂到对应那一行）；兼容字段仍是第一个
    /// 失败的加速键；同一份清单再写一次不算变化（不重复广播），全部成功后清空。
    #[test]
    fn every_failed_hotkey_is_recorded_by_setting_key() {
        use hm_core::types::HotkeyRegisterFailure;
        let dir = tempfile::tempdir().expect("临时目录");
        let app = crate::context::test_context(dir.path());
        let failed = vec![
            HotkeyRegisterFailure {
                key: "hotkeyToggleLock".to_string(),
                accel: "Ctrl+L".to_string(),
            },
            HotkeyRegisterFailure {
                key: "hotkeyNextDeck".to_string(),
                accel: "Ctrl+N".to_string(),
            },
        ];
        assert!(app.with(|c| super::note_hotkey_register_failures(c, failed.clone())));
        let (first, all) = app.with(|c| {
            (
                c.hotkey_register_error.clone(),
                c.hotkey_register_failures.clone(),
            )
        });
        assert_eq!(first.as_deref(), Some("Ctrl+L"), "兼容字段仍是第一个失败的");
        assert_eq!(all, failed, "锁定 / 下一套两个失败都要记下，不只第一个");
        assert!(
            !app.with(|c| super::note_hotkey_register_failures(c, failed.clone())),
            "清单没变不广播"
        );
        assert!(app.with(|c| super::note_hotkey_register_failures(c, Vec::new())));
        assert!(app
            .with(|c| c.hotkey_register_error.is_none() && c.hotkey_register_failures.is_empty()));
    }

    #[test]
    fn seven_hotkeys_total() {
        // 六个绑定 + 整层开关
        assert_eq!(OVERLAY_HOTKEY_BINDINGS.len() + 1, 7);
    }
}
