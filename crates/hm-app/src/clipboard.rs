//! 剪贴板卡组码监听（`mainShell.ts` 的剪贴板段）。
//!
//! 轮询剪贴板文本，发现**新的**卡组码就给主窗发 `clipboard-deck` 事件。
//! 节拍由 [`hm_domain::policy::clipboard_poll_interval_ms`] 决定：托盘隐藏且炉石未运行时降频
//! （8 s），否则 2 s。窗口重新显示时立即扫一次，避免漏掉卡组码。
//! 主窗藏在托盘时（U14）另发一条系统通知把人叫回来，通知不点名卡组码（[`hidden_deck_notice`]）。
//! r15 R14：通知有开关（`clipboardNotify`，默认开）；同一卡组码只发一次，主窗就绪补扫不重复发（[`deck_notice_once`]）。
//! Windows 通知点击经 WinRT 激活回调调度回主线程，复用托盘的主窗显示与剪贴板补扫入口；
//! 此回调只在当前进程仍运行时有效。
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

// 轮询调度状态 `ClipboardWatch`（纯数据、住在 `Ctx` 里）搬到 `crate::context`（WP-2C B4：context 不向上引用 clipboard）；
// 旧路径保留。

/// 扫一次剪贴板（TS `pollClipboard`）。读失败静默忽略。
pub fn poll_clipboard(app: &AppHandle) {
    let Ok(text) = app.clipboard().read_text() else {
        // 别的程序正占着剪贴板 / 内容不是文本：跳过这一拍
        return;
    };
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    // 当前卡组码读引擎发布的事实（S5：不取引擎锁）
    let current = ctx.engine().deck_code();
    let notify = ctx.with(|c| {
        let result = hm_core::deckstring::clipboard_deck_if_changed(
            &text,
            &c.last_clipboard_text,
            current.as_deref(),
        );
        c.last_clipboard_text = result.last_text;
        result.notify
    });
    let Some(code) = notify else { return };
    let Some(main) = crate::window_handles::main_window(app) else {
        return;
    };
    announce_deck(
        &LiveDeckFound {
            app,
            ctx: &ctx,
            main: &main,
        },
        &code,
    );
}

/// 识别到新卡组码之后的副作用（U14 / A2-02）：生产实现绑 `AppHandle` / 主窗 / `Ctx`，单测用记录桩。
trait DeckFoundEffects {
    /// 定向推 `clipboard-deck` 给主窗的导入横幅。
    fn emit_banner(&self, code: &str);
    /// 主窗是否可见——调窗口 API，**在 `Ctx` 锁外调用**（A2-02）；取不到按「可见」算。
    fn main_visible(&self) -> bool;
    /// 在 `Ctx` 锁内记下这段卡组码，按去重 / 开关 / 托盘 / 可见性取通知文案（[`deck_notice_once`]）。
    fn notice_in_lock(&self, code: &str, main_visible: bool) -> Option<(String, String)>;
    /// 发系统通知。
    fn show_notice(&self, title: &str, body: &str);
}

/// 推横幅 → 锁外取主窗可见性 → 锁内取文案 → 有文案才发通知。
///
/// U14：主窗藏在托盘时导入横幅没人看得见，另发一条系统通知把人叫回来（横幅照旧在主窗里等着）。
/// 可见性在 `Ctx` 锁外取（A2-02：持 `Ctx` 锁调窗口 API 会与主线程互等）。
fn announce_deck(fx: &impl DeckFoundEffects, code: &str) {
    fx.emit_banner(code);
    let visible = fx.main_visible();
    if let Some((title, body)) = fx.notice_in_lock(code, visible) {
        fx.show_notice(&title, &body);
    }
}

struct LiveDeckFound<'a> {
    app: &'a AppHandle,
    ctx: &'a AppContext,
    main: &'a tauri::WebviewWindow,
}

impl DeckFoundEffects for LiveDeckFound<'_> {
    fn emit_banner(&self, code: &str) {
        // 定向到主窗（AR-04）：`WebviewWindow::emit` 是全局广播
        if let Err(e) = crate::bus::emit_to_window(
            self.app,
            self.main.label(),
            hm_contract::ipc::events::CLIPBOARD_DECK,
            code,
        ) {
            tracing::warn!("[clipboard] 推送失败：{e}");
        }
    }

    fn main_visible(&self) -> bool {
        // 取不到按「可见」算——宁可少发一条，也不在用户眼前重复打扰
        self.main.is_visible().unwrap_or(true)
    }

    fn notice_in_lock(&self, code: &str, main_visible: bool) -> Option<(String, String)> {
        let (notify_on, i18n) = self.ctx.read_settings(|c| {
            (
                c.settings.flag("clipboardNotify"),
                std::sync::Arc::clone(&c.i18n),
            )
        });
        let (notice, repeat, notify_on, tray) = self.ctx.with(|c| {
            let repeat = c.last_announced_deck == code;
            let notice = deck_notice_once(
                &i18n,
                &mut c.last_announced_deck,
                code,
                notify_on,
                c.tray_present,
                main_visible,
            );
            (notice, repeat, notify_on, c.tray_present)
        });
        // U14 真机未见通知：判据逐项落日志（不写卡组码），下一轮一眼看出是「没发」还是「发了没出现」
        tracing::info!(
            "[clipboard] 识别到卡组码：{}（同一码 {repeat}，开关 {notify_on}，托盘 {tray}，主窗可见 {main_visible}）",
            if notice.is_some() {
                "发系统通知"
            } else {
                "不发系统通知"
            }
        );
        notice
    }

    fn show_notice(&self, title: &str, body: &str) {
        show_notice(self.app, title, body);
    }
}

/// r15 R14 / NEW-tray-01：锁内那一步。先记下这段卡组码（不论发不发通知），与上次宣告过的相同就不再发——
/// 主窗就绪补扫（[`on_main_renderer_ready`]）只清 `last_clipboard_text` 好让横幅重推，同一卡组码不会再弹一次通知；
/// 冷启动最小化时首拍发过、补扫再来，或主窗可见时已见过横幅、藏起来后页面重载，都只算一次。
/// 头一回见到、开关 `clipboardNotify` 开着，才按托盘 / 可见性取文案（[`hidden_deck_notice`]）。
pub(crate) fn deck_notice_once(
    i18n: &crate::context::I18n,
    last_announced: &mut String,
    code: &str,
    notify_on: bool,
    tray_present: bool,
    main_visible: bool,
) -> Option<(String, String)> {
    if last_announced.as_str() == code {
        return None;
    }
    last_announced.clear();
    last_announced.push_str(code);
    if !notify_on {
        return None;
    }
    hidden_deck_notice(i18n, tray_present, main_visible)
}

/// U14：主窗藏在托盘时识别到卡组码的系统通知文案（标题、正文）；不该发时 `None`。
///
/// 判据与降频节拍共用 [`hm_domain::policy::clipboard_hidden_to_tray`]：有托盘图标可回、主窗不可见。
/// 通知**不点名卡组码**：系统通知会留在通知中心里，卡组码只交给主窗的导入横幅。
pub(crate) fn hidden_deck_notice(
    i18n: &crate::context::I18n,
    tray_present: bool,
    main_visible: bool,
) -> Option<(String, String)> {
    if !hm_domain::policy::clipboard_hidden_to_tray(tray_present, main_visible) {
        return None;
    }
    Some((
        i18n.t("clipboard.notifyTitle", "检测到卡组码").to_string(),
        i18n.t(
            "clipboard.notifyBody",
            "点击通知打开 HearthMate，即可导入为当前卡组",
        )
        .to_string(),
    ))
}

/// 发一条系统通知（Windows toast，只在 Rust 侧调用）；非 Windows 是空实现。
///
/// C8 的「战绩没能保存」通知也经这里（`app.rs` 的 `notify_lost_matches`）。
///
/// U14 真机（c95f4a75）通知库里没有这条、日志也没有失败行：原先经 `tauri-plugin-notification` 2.4 发，插件在
/// 异步任务里 `let _ = notification.show()`，WinRT 的失败（如 AUMID 未登记）被整个吞掉，`show()` 恒回 `Ok`，
/// 这里的失败分支从来走不到。现直调 `tauri-winrt-notification`（插件底下同一个库，依赖树里本来就有）拿到结果：
/// 成功记 info、失败记 warn（带 HRESULT 原文）；发之前先按 `ensure_toast_aumid_registered` 登记通知来源。
#[cfg(not(windows))]
pub(crate) fn show_notice(_app: &AppHandle, _title: &str, _body: &str) {}

#[cfg(windows)]
pub(crate) fn show_notice(app: &AppHandle, title: &str, body: &str) {
    // AUMID 与 NSIS / MSI 写进开始菜单快捷方式的 System.AppUserModel.ID 同值（tauri.conf.json 的 identifier）
    let aumid = app.config().identifier.clone();
    let display_name = app
        .config()
        .product_name
        .clone()
        .unwrap_or_else(|| "HearthMate".to_string());
    let (title, body) = (title.to_string(), body.to_string());
    let handle = app.clone();
    // WinRT 调用可能阻塞片刻（首次激活工厂）：放阻塞池，不占调用方（剪贴板轮询 / 持久化线程）
    tauri::async_runtime::spawn_blocking(move || {
        ensure_toast_aumid_registered(&aumid, &display_name);
        let shown = tauri_winrt_notification::Toast::new(&aumid)
            .title(&title)
            .text1(&body)
            .sound(None)
            .on_activated(move |_| {
                let app = handle.clone();
                if let Err(e) = handle.run_on_main_thread(move || {
                    crate::supervise::guard_main("系统通知点击", || {
                        if app
                            .try_state::<AppContext>()
                            .is_some_and(|ctx| ctx.with(|c| c.is_quitting))
                        {
                            return;
                        }
                        if crate::window_handles::raise_main_window(&app) {
                            tauri::async_runtime::spawn_blocking(move || {
                                on_main_window_shown(&app);
                            });
                        }
                    });
                }) {
                    tracing::warn!("[notify] 系统通知点击无法调度主窗显示：{e}");
                }
                Ok(())
            })
            .show();
        match shown {
            Ok(()) => tracing::info!("[notify] 系统通知已交给 Windows（AUMID {aumid}）"),
            Err(e) => tracing::warn!("[notify] 系统通知发送失败（AUMID {aumid}）：{e}"),
        }
    });
}

/// 通知来源（AUMID）在注册表里的登记位置（`HKCU\…`）：未打包的桌面应用不靠开始菜单快捷方式、按这个键登记
/// 显示名即可发 toast（Windows 社区工具包 `ToastNotificationManagerCompat` 同一做法）。卸载时由
/// `windows/installer-hooks.nsh` 删掉。
#[cfg(any(windows, test))]
pub(crate) fn toast_aumid_registry_path(aumid: &str) -> String {
    format!("Software\\Classes\\AppUserModelId\\{aumid}")
}

/// 本进程第一次发通知前登记一次通知来源（显示名）。快捷方式缺失（便携运行、安装时未建开始菜单项、被用户删掉）
/// 时 `CreateToastNotifierWithId` 认不出这个 AUMID，toast 会被系统丢弃；登记失败只记日志，照常尝试发送。
#[cfg(windows)]
fn ensure_toast_aumid_registered(aumid: &str, display_name: &str) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;
        let path = toast_aumid_registry_path(aumid);
        let written = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(&path)
            .and_then(|(key, _)| key.set_value("DisplayName", &display_name));
        match written {
            Ok(()) => {
                tracing::info!("[notify] 已登记通知来源 HKCU\\{path}（显示名 {display_name}）")
            }
            Err(e) => tracing::warn!("[notify] 登记通知来源 HKCU\\{path} 失败：{e}"),
        }
    });
}

/// 主窗渲染层就绪（`renderer-ready`，IR-G-14）：开着监听就忘掉上次记账的剪贴板文本、补扫一次。
///
/// `clipboard-deck` 是**单播**事件，主窗订阅之前发出即丢；而 [`poll_clipboard`] 发出前已把文本记进
/// `last_clipboard_text`，此后同一段剪贴板不再提示。冷启动时轮询首拍立即触发，常常赶在渲染层订阅之前：
/// 启动前就复制好的卡组码永远等不到导入横幅。渲染层在订阅之后才发 `renderer-ready`，此刻补扫一次。
/// 页面刷新同样走这里（横幅是渲染层的内存态，刷新即丢，重弹一次正合适）。
///
/// 由 `renderer-ready` 命令在阻塞池里调用：读剪贴板在 Windows 上可能要等别的进程放手。
pub fn on_main_renderer_ready(app: &AppHandle) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let on = ctx.read_settings(|c| c.settings.flag("clipboardWatch"));
    let watching = ctx.with(|c| {
        if on {
            rearm_for_renderer_ready(&mut c.last_clipboard_text);
        }
        on
    });
    if watching {
        poll_clipboard(app);
    }
}

/// 渲染层（重新）就绪：忘掉上次记账的剪贴板文本，下一次扫描按「新内容」判定（IR-G-14）。
pub(crate) fn rearm_for_renderer_ready(last_text: &mut String) {
    last_text.clear();
}

/// 哪个窗口的 `renderer-ready` 要补扫剪贴板（IR-G-14）：只有主窗订阅 `clipboard-deck`，悬浮层 / 独立面板就绪不补扫。
#[must_use]
pub(crate) fn rescans_on_renderer_ready(label: &str) -> bool {
    label == hm_domain::labels::MAIN_LABEL
}

/// 主窗显示之后（TS `mainWin.on('show')`，A2-12）：开着监听就立即扫一次，再按新的可见性重算节拍——
/// 隐藏到托盘期间降到 8 s 的节拍，主窗回来后要回到 2 s；显示期间复制的卡组码也不用等下一拍。
///
/// 由 [`crate::windows::show_main_window`] 放进阻塞池调用：读剪贴板在 Windows 上可能要等别的
/// 进程放手，不占事件循环。
pub fn on_main_window_shown(app: &AppHandle) {
    let watching = app
        .try_state::<AppContext>()
        .is_some_and(|ctx| ctx.read_settings(|c| c.settings.flag("clipboardWatch")));
    if watching {
        poll_clipboard(app);
    }
    sync_clipboard_watch(app);
}

/// 按设置启停轮询（TS `syncClipboardWatch`）。
///
/// 节拍变了要重建定时器；没变则什么都不做（避免无谓重建）。
/// 定时器本身是一个 `spawn` 的循环，靠 [`crate::context::ClipboardWatch`] 的代际自行退出。
///
/// **主窗可见性在进 `Ctx` 锁之前取**（A2-02）：非主线程上的 `is_visible()` 要投递到事件循环、
/// 阻塞等回包，而主线程处理托盘 / 热键 / 关窗 / 窗口销毁时也要取 `Ctx`——持着锁问主线程
/// 即互等死锁，整个进程冻住。调用方有进程探测（tokio）、设置副作用（阻塞池）与主线程。
pub fn sync_clipboard_watch(app: &AppHandle) {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return;
    };
    let visible = crate::window_handles::main_window(app)
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);
    let watching = ctx.read_settings(|c| c.settings.flag("clipboardWatch"));
    let spawn = ctx.with(|c| {
        if !watching {
            c.clipboard_watch.stop();
            return None;
        }
        let hidden_to_tray = hm_domain::policy::clipboard_hidden_to_tray(c.tray_present, visible);
        let want =
            hm_domain::policy::clipboard_poll_interval_ms(hidden_to_tray, c.hs_process_running);
        c.clipboard_watch
            .retune(want)
            .map(|generation| (want, generation))
    });
    let Some((want, generation)) = spawn else {
        return;
    };
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_millis(want));
        // 休眠唤醒后不补拍（C6）：连读一串剪贴板只会得到同一份内容
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            let Some(ctx) = handle.try_state::<AppContext>() else {
                return;
            };
            // 别的循环接手了（节拍重排）或开关关了 / 正在退出：本循环退场
            let keep = ctx.with(|c| c.clipboard_watch.is_current(generation) && !c.is_quitting);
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

    /// A2-12：节拍 A → B → A 在旧循环的一个周期内翻转（隐藏到托盘 ↔ 炉石起停）时，
    /// 最早那条 A 循环醒来必须退场。旧实现拿节拍值当代际：它看到节拍又等于 A 就接着跑，
    /// 与新起的 A 循环并存，重复轮询（重复 OpenClipboard）逐次累积。
    #[test]
    fn retune_back_to_an_old_interval_retires_the_old_loop() {
        let mut w = crate::context::ClipboardWatch::default();
        let a = w.retune(2_000).expect("起 A 循环");
        assert!(w.is_current(a));
        assert_eq!(w.retune(2_000), None, "节拍没变不重起");
        let b = w.retune(8_000).expect("起 B 循环");
        let a2 = w.retune(2_000).expect("再起一条 A 循环");
        assert!(!w.is_current(a), "A → B → A 之后最早那条 A 循环必须退场");
        assert!(!w.is_current(b));
        assert!(w.is_current(a2), "只剩最新那一条");
        // 关掉监听：全部退场；再打开同一节拍要起新循环
        w.stop();
        assert!(!w.is_current(a2));
        let a3 = w.retune(2_000).expect("重新打开");
        assert!(w.is_current(a3) && !w.is_current(a2));
    }

    /// IR-G-14（A10：源码锁换成判定）：只有主窗就绪时补扫剪贴板（`renderer-ready` 命令体按这条判定调
    /// `on_main_renderer_ready`）；悬浮层 / 独立面板不收 `clipboard-deck`，就绪时不补扫。补扫本身的效果见下一条。
    #[test]
    fn main_renderer_ready_rescans_the_clipboard() {
        assert!(super::rescans_on_renderer_ready(
            hm_domain::labels::MAIN_LABEL
        ));
        assert!(!super::rescans_on_renderer_ready(
            hm_domain::labels::OVERLAY_LABEL
        ));
        assert!(!super::rescans_on_renderer_ready(""));
    }

    /// IR-G-14：首拍扫到卡组码、通知却在主窗订阅前发出而丢失（文本已记账）——之后同一段剪贴板不再
    /// 提示；渲染层就绪时忘掉记账再扫一次，同一个码照常通知。
    #[test]
    fn renderer_ready_rearms_a_code_whose_notice_was_lost() {
        let first = clipboard_deck_if_changed(CODE, "", None);
        assert_eq!(
            first.notify.as_deref(),
            Some(CODE),
            "首拍扫到了（通知发出即丢）"
        );
        let mut last = first.last_text;
        assert!(
            clipboard_deck_if_changed(CODE, &last, None)
                .notify
                .is_none(),
            "夹具：不重置的话同一段剪贴板永不再提示"
        );
        super::rearm_for_renderer_ready(&mut last);
        assert_eq!(
            clipboard_deck_if_changed(CODE, &last, None)
                .notify
                .as_deref(),
            Some(CODE)
        );
        // 已经是当前卡组：照旧不提示
        assert!(clipboard_deck_if_changed(CODE, &last, Some(CODE))
            .notify
            .is_none());
    }

    /// U14：只有「有托盘图标可回、主窗不可见」时才发系统通知；文案走字典，缺键回落中文。
    #[test]
    fn system_notice_only_when_hidden_to_tray() {
        let mut i18n = crate::context::I18n::default();
        assert_eq!(
            super::hidden_deck_notice(&i18n, true, true),
            None,
            "主窗可见：横幅就在眼前"
        );
        assert_eq!(
            super::hidden_deck_notice(&i18n, false, false),
            None,
            "没有托盘图标：无处可回"
        );
        let (title, body) = super::hidden_deck_notice(&i18n, true, false).expect("藏在托盘");
        assert_eq!(title, "检测到卡组码");
        assert!(body.contains("点击通知"), "{body}");

        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::create_dir_all(dir.path().join("locales")).expect("建目录");
        std::fs::write(
            dir.path().join("locales/en-US.json"),
            r#"{"clipboard.notifyTitle":"T","clipboard.notifyBody":"B"}"#,
        )
        .expect("写字典");
        i18n.load(&dir.path().join("locales"), "en-US");
        assert_eq!(
            super::hidden_deck_notice(&i18n, true, false),
            Some(("T".to_string(), "B".to_string()))
        );
    }

    /// r15 R14 / NEW-tray-01：同一卡组码只发一次系统通知——冷启动最小化时首拍发过，主窗就绪补扫（忘掉文本记账、
    /// 横幅重推）不再发；主窗可见时已见过横幅，藏到托盘后补扫也不发；换了卡组码照常发。开关 `clipboardNotify` 关着
    /// 一律不发，但照样记下，免得打开开关后补扫把旧码再弹一次。
    #[test]
    fn deck_notice_once_per_code_and_respects_switch() {
        let i18n = crate::context::I18n::default();
        let mut announced = String::new();
        let mut once = |code: &str, notify_on: bool, main_visible: bool| {
            super::deck_notice_once(&i18n, &mut announced, code, notify_on, true, main_visible)
                .is_some()
        };
        // 1. 冷启动最小化：首拍发；主窗就绪补扫（文本记账已清）同一码不再发
        let mut last = clipboard_deck_if_changed(CODE, "", None).last_text;
        assert!(once(CODE, true, false), "藏在托盘、头一回：发");
        super::rearm_for_renderer_ready(&mut last);
        let rescan = clipboard_deck_if_changed(CODE, &last, None).notify;
        assert_eq!(rescan.as_deref(), Some(CODE), "补扫照样重推横幅");
        assert!(!once(CODE, true, false), "补扫不重复弹通知");
        // 2. 换一个码照常发；回到旧码也算新宣告
        assert!(once("AAECAOTHER", true, false));
        assert!(once(CODE, true, false));
        // 3. 主窗可见时见过横幅：藏起来后页面重载补扫，不再发
        assert!(!once("AAECVISIBLE", true, true), "主窗可见：不发");
        assert!(!once("AAECVISIBLE", true, false), "同一码已宣告过");
        // 4. 开关关着：不发，但记下；打开后补扫同一码也不发，新码照常发
        assert!(!once("AAECMUTED", false, false), "开关关着不发");
        assert!(!once("AAECMUTED", true, false));
        assert!(once("AAECNEXT", true, false));
        // 没有托盘图标：开关开着也不发（无处可回）
        let mut fresh = String::new();
        assert_eq!(
            super::deck_notice_once(&i18n, &mut fresh, CODE, true, false, false),
            None
        );
        assert_eq!(fresh, CODE, "不发也记下");
    }

    /// U14 / A2-02：识别到卡组码后先推 `clipboard-deck` 横幅，再在 `Ctx` 锁外取主窗可见性，
    /// 然后才进锁取文案（可见性当参数传进去）；有文案才发通知。记录桩记下调用序与「取可见性时是否在锁内」。
    #[test]
    fn poll_emits_banner_then_notices_outside_the_lock() {
        use std::cell::{Cell, RefCell};
        struct Rec {
            visible: bool,
            in_lock: Cell<bool>,
            log: RefCell<Vec<String>>,
        }
        impl super::DeckFoundEffects for Rec {
            fn emit_banner(&self, code: &str) {
                self.log.borrow_mut().push(format!("banner:{code}"));
            }
            fn main_visible(&self) -> bool {
                assert!(!self.in_lock.get(), "主窗可见性必须在 Ctx 锁外取");
                self.log.borrow_mut().push("visible".to_string());
                self.visible
            }
            fn notice_in_lock(&self, code: &str, main_visible: bool) -> Option<(String, String)> {
                self.in_lock.set(true);
                self.log
                    .borrow_mut()
                    .push(format!("lock:{code}:{main_visible}"));
                let out = (!main_visible).then(|| ("T".to_string(), "B".to_string()));
                self.in_lock.set(false);
                out
            }
            fn show_notice(&self, title: &str, body: &str) {
                self.log.borrow_mut().push(format!("notice:{title}/{body}"));
            }
        }
        let run = |visible| {
            let rec = Rec {
                visible,
                in_lock: Cell::new(false),
                log: RefCell::new(Vec::new()),
            };
            super::announce_deck(&rec, "AAECODE");
            rec.log.into_inner()
        };
        assert_eq!(
            run(false),
            [
                "banner:AAECODE",
                "visible",
                "lock:AAECODE:false",
                "notice:T/B"
            ],
            "藏在托盘：推横幅 → 锁外取可见性 → 锁内取文案 → 发通知"
        );
        assert_eq!(
            run(true),
            ["banner:AAECODE", "visible", "lock:AAECODE:true"],
            "主窗可见：横幅照推、不发通知"
        );
    }

    /// 形状对但解不开的串不通知——这正是本包原先自写的形状判定挡不住的那一类。
    #[test]
    fn shape_alone_is_not_enough() {
        let fake = "AAE".to_string() + &"A".repeat(40);
        assert!(clipboard_deck_if_changed(&fake, "", None).notify.is_none());
    }

    /// U14：通知来源按 identifier 登记在 HKCU 的 AppUserModelId 下（`installer-hooks.nsh` 卸载时删同一路径）。
    #[test]
    fn toast_aumid_is_registered_under_classes_app_user_model_id() {
        assert_eq!(
            super::toast_aumid_registry_path("com.hearthmate.app"),
            "Software\\Classes\\AppUserModelId\\com.hearthmate.app"
        );
    }
}
