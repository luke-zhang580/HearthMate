//! 全局热键组（`mainShell.ts` 的热键段，O5）。
//!
//! 七个键：整层开关 `hotkeyToggleOverlay` + [`crate::policy::OVERLAY_HOTKEY_BINDINGS`] 的六个。
//! 任一热键改动都要**整组重注册**（逐个注销上一轮注册成功的键，再逐个注册这一轮的）。
//!
//! 失败（被别的程序占用）逐个记下给状态页 / 设置页（IR-E-08），其余照常注册——
//! 一个键被占用不该把整组热键都废掉。
//!
//! # 本应用内的重复组合（IR2-J-12）
//!
//! 注册前按**解析后的组合**去重（[`hotkey_plan`]：修饰键顺序 / 大小写不同也算同一组合）：先出现的
//! 那一项（顺序 = 整层开关在前，其余按 [`OVERLAY_HOTKEY_BINDINGS`]）照常注册，后出现的不再去注册，
//! 记 `reason: duplicate` + `conflictsWith: <先占用的设置键>`。此前后一项照样去注册、撞上自家的注册，
//! 状态页说「可能被其它程序占用」，用户去找别的程序。出厂不设任何全局热键（全新安装由
//! `settings::first_run_overrides` 置空整层开关热键）。
//!
//! # 线程（IR2-J-01 / IR2-J-11）
//!
//! 插件（tauri-plugin-global-shortcut 2.3.2）有一把 `shortcuts` 锁：`unregister_all` 与多键注册在
//! **持这把锁**的同时把 Win32 调用投到事件循环主线程并阻塞等回包（`lib.rs:194-226`）；而 `WM_HOTKEY`
//! 在主线程的隐藏窗口过程里同步派发，插件的事件回调同样先取这把锁（`lib.rs:416-424`）。旧实现在
//! 命令线程上 `unregister_all`：改热键的那一刻用户按下任一已注册热键 → 主线程等锁、命令线程等主线程
//! → 整个应用永久卡死；托盘退出的收尾（`app::shutdown`）走的是同一条路径。
//!
//! 现在注册 / 注销**一律在主线程上执行**（[`schedule_apply`] / [`schedule_clear`] →
//! [`HotkeyBackend::run_on_main`]；已在主线程上时就地执行，boot 那一次也一样）：主线程上插件宏
//! 就地执行，没有跨线程等待，`WM_HOTKEY` 只能排在整段之前或之后。命令线程只算「要注册的清单」
//! （[`hotkey_plan`]）；注销也不再调插件的全量注销，逐个注销上一轮登记过的键（[`HotkeyRegistry`]）。
//!
//! 热键回调本身在主线程上：回调体只做投递（`spawn_blocking`，IR2-J-11），写设置 / 读卡组库 /
//! 取引擎锁都在阻塞池里，事件循环不跟着停；回调入口经 [`crate::supervise::guard_main`] 兜住 panic
//! （IR2-J-10）。
//!
//! # 加速键语法
//!
//! Electron 的 `globalShortcut` 用 `Alt+H` / `CommandOrControl+Shift+O`；
//! Tauri 的 `tauri-plugin-global-shortcut`（解析器是 `global-hotkey 0.8` 的 `Shortcut: FromStr`）
//! 基本是同一套，**唯一例外是回车**：Electron 认 `Return`，global-hotkey 只认 `Enter`
//! （IR2-C-02）。所以注册前与设置净化都先过 [`crate::policy::normalize_hotkey_accel`]：
//! 既有 settings.json 里的 `…+Return` 读盘即改写成 `…+Enter`。解析不了的串按「未配置」处理
//! （[`parse_accelerator`]），不让一个手改坏的设置值把整组热键带崩。
//!
//! 归一与「是不是同一个组合」的口径单源在 `hm_core::hotkey`（= `hm_contract::hotkey`，M-08 ②，WASM 批 3）：设置页
//! 捕获器（`hm-ui`）产出的加速键、本应用内重复的就地提示（IR2-G-22）与这里注册前的去重（[`hotkey_plan`]，IR2-J-12）
//! 是同一套规则——`tests::contract_parser_agrees_with_global_hotkey` 逐项对拍 `hm_core::hotkey::parse_accel` 与
//! global-hotkey 的解析结论，`tests::capture_table_matches_capture_main_keys` 锁住捕获器主键表与下面的
//! `CAPTURE_MAIN_KEYS` 双向一致。

use std::sync::Mutex;

use tauri::{AppHandle, Manager as _};
use tauri_plugin_global_shortcut::{GlobalShortcutExt as _, Shortcut, ShortcutState};

use hm_core::types::{HotkeyFailureReason, HotkeyRegisterFailure};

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

/// 一轮注册里的一项（命令线程上算好，IR2-J-01）。
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PlannedHotkey {
    /// 解析成功，待在主线程上注册
    Register {
        key: &'static str,
        accel: String,
        shortcut: Shortcut,
        /// `None` = 整层开关
        payload: Option<OverlayHotkeyPayload>,
    },
    /// 解析不了：直接记失败，不进主线程
    Unparsable(HotkeyRegisterFailure),
    /// 与前面某一项同一组合（IR2-J-12）：不去注册，直接记 `duplicate`，不进主线程
    Duplicate(HotkeyRegisterFailure),
}

/// 设置里的七个热键（设置键, 原始串, 动作）。
type WantedHotkey = (&'static str, String, Option<OverlayHotkeyPayload>);

/// 设置 → 注册清单（纯函数，顺序即设置顺序；空白串 = 未配置，跳过）。
///
/// 同一组合只注册先出现的那一项（IR2-J-12）：按解析后的键（`Shortcut::id`，修饰键顺序 / 大小写
/// 无关）比较，后出现的记 [`PlannedHotkey::Duplicate`]，点名先占用的设置键。
pub(crate) fn hotkey_plan(wanted: Vec<WantedHotkey>) -> Vec<PlannedHotkey> {
    // 已排进注册清单的（设置键, 组合）
    let mut taken: Vec<(&'static str, Shortcut)> = Vec::new();
    wanted
        .into_iter()
        .filter_map(|(key, raw, payload)| {
            let accel = policy::overlay_hotkey_accel(Some(&raw)).to_string();
            if accel.is_empty() {
                return None;
            }
            let Some(shortcut) = parse_accelerator(&accel) else {
                tracing::warn!("[hotkey] 无法解析加速键：{accel}");
                return Some(PlannedHotkey::Unparsable(HotkeyRegisterFailure {
                    key: key.to_string(),
                    accel,
                    ..HotkeyRegisterFailure::default()
                }));
            };
            let first = taken
                .iter()
                .find(|(_, s)| s.id() == shortcut.id())
                .map(|&(k, _)| k);
            if let Some(first) = first {
                tracing::warn!("[hotkey] {key} 与 {first} 同为 {accel}，不重复注册");
                return Some(PlannedHotkey::Duplicate(HotkeyRegisterFailure {
                    key: key.to_string(),
                    accel,
                    reason: Some(HotkeyFailureReason::Duplicate),
                    conflicts_with: Some(first.to_string()),
                }));
            }
            taken.push((key, shortcut));
            Some(PlannedHotkey::Register {
                key,
                accel,
                shortcut,
                payload,
            })
        })
        .collect()
}

/// 上一轮真正注册成功的键（IR2-J-01：逐个注销用，不再调插件的全量注销）。
///
/// 只在主线程任务里读写；锁只为满足 `Sync`，不会有争用。叶子锁：持锁期间不调插件。
#[derive(Debug, Default)]
pub struct HotkeyRegistry {
    registered: Mutex<Vec<Shortcut>>,
}

impl HotkeyRegistry {
    fn take(&self) -> Vec<Shortcut> {
        std::mem::take(&mut *crate::supervise::lock_recover(&self.registered).0)
    }

    fn push(&self, shortcut: Shortcut) {
        crate::supervise::lock_recover(&self.registered)
            .0
            .push(shortcut);
    }

    #[cfg(test)]
    fn snapshot(&self) -> Vec<Shortcut> {
        crate::supervise::lock_recover(&self.registered).0.clone()
    }
}

/// 热键注册的执行面（IR2-J-01）。生产 = 插件 + 事件循环主线程（`PluginBackend`）；
/// 测试 = 复刻插件锁语义的替身。
///
/// `unregister` / `register` **只许在 [`HotkeyBackend::run_on_main`] 投递的任务里调**
/// （[`schedule_apply`] / [`schedule_clear`] 是仅有的两个入口）。
pub(crate) trait HotkeyBackend: Clone + Send + 'static {
    /// 把任务投到事件循环主线程；已在主线程上时就地执行。
    fn run_on_main(&self, task: Box<dyn FnOnce() + Send>) -> Result<(), String>;
    /// 上一轮注册成功的键。
    fn registry(&self) -> &HotkeyRegistry;
    /// 注销一个（主线程上）。
    fn unregister(&self, shortcut: Shortcut) -> Result<(), String>;
    /// 注册一个并挂回调（主线程上）。
    fn register(
        &self,
        shortcut: Shortcut,
        payload: Option<OverlayHotkeyPayload>,
    ) -> Result<(), String>;
    /// 一轮的失败清单（实现方离开主线程再写 `Ctx` / 广播）。
    fn report(&self, failed: Vec<HotkeyRegisterFailure>);
}

/// 把一轮注册整段投到主线程（IR2-J-01）：逐个注销上一轮 → 逐个注册这一轮 → 回报失败清单。
pub(crate) fn schedule_apply<B: HotkeyBackend>(
    backend: &B,
    plan: Vec<PlannedHotkey>,
) -> Result<(), String> {
    let b = backend.clone();
    backend.run_on_main(Box::new(move || {
        let failed = apply_on_main(&b, plan);
        b.report(failed);
    }))
}

/// 注销全部（退出清理），同样投到主线程（IR2-J-01）；不回报。
pub(crate) fn schedule_clear<B: HotkeyBackend>(backend: &B) -> Result<(), String> {
    let b = backend.clone();
    backend.run_on_main(Box::new(move || {
        let _ = apply_on_main(&b, Vec::new());
    }))
}

/// 主线程任务体：返回失败清单（顺序同设置；解析失败与注册失败交错保序）。
fn apply_on_main<B: HotkeyBackend>(
    backend: &B,
    plan: Vec<PlannedHotkey>,
) -> Vec<HotkeyRegisterFailure> {
    for shortcut in backend.registry().take() {
        if let Err(e) = backend.unregister(shortcut) {
            tracing::warn!("[hotkey] 反注册失败：{e}");
        }
    }
    // 失败的每一个都记下（设置键 + 加速键，IR-E-08）：错误挂到对应那一行
    let mut failed = Vec::new();
    for item in plan {
        match item {
            PlannedHotkey::Unparsable(f) | PlannedHotkey::Duplicate(f) => failed.push(f),
            PlannedHotkey::Register {
                key,
                accel,
                shortcut,
                payload,
            } => match backend.register(shortcut, payload) {
                Ok(()) => backend.registry().push(shortcut),
                Err(e) => {
                    tracing::warn!("[hotkey] 注册失败 {accel}：{e}");
                    failed.push(HotkeyRegisterFailure {
                        key: key.to_string(),
                        accel,
                        ..HotkeyRegisterFailure::default()
                    });
                }
            },
        }
    }
    failed
}

/// 生产执行面：插件 + 事件循环主线程。
#[derive(Clone)]
struct PluginBackend {
    app: AppHandle,
}

impl PluginBackend {
    fn new(app: &AppHandle) -> Self {
        // 幂等：已托管时 `manage` 什么也不做
        app.manage(HotkeyRegistry::default());
        PluginBackend { app: app.clone() }
    }
}

impl HotkeyBackend for PluginBackend {
    fn run_on_main(&self, task: Box<dyn FnOnce() + Send>) -> Result<(), String> {
        self.app.run_on_main_thread(task).map_err(|e| e.to_string())
    }

    fn registry(&self) -> &HotkeyRegistry {
        self.app.state::<HotkeyRegistry>().inner()
    }

    fn unregister(&self, shortcut: Shortcut) -> Result<(), String> {
        self.app
            .global_shortcut()
            .unregister(shortcut)
            .map_err(|e| e.to_string())
    }

    fn register(
        &self,
        shortcut: Shortcut,
        payload: Option<OverlayHotkeyPayload>,
    ) -> Result<(), String> {
        let handle = self.app.clone();
        self.app
            .global_shortcut()
            .on_shortcut(shortcut, move |_app, _sc, event| {
                crate::supervise::guard_main("全局热键", || {
                    on_hotkey_event(&handle, event.state(), payload);
                });
            })
            .map_err(|e| e.to_string())
    }

    fn report(&self, failed: Vec<HotkeyRegisterFailure>) {
        let app = self.app.clone();
        tauri::async_runtime::spawn_blocking(move || set_hotkey_register_failures(&app, failed));
    }
}

/// 注册全部全局热键（TS `registerOverlayHotkey`）。
///
/// 命令线程上只读设置、算清单；注册整段投到事件循环主线程（IR2-J-01），本函数不等它跑完。
/// 单个键注册失败不算错误，只写进 `hotkeyRegisterError` / `hotkeyRegisterFailures` 供状态页提示
/// （主线程跑完后在阻塞池里写、变了才广播）。
///
/// # Errors
///
/// 上下文未装配，或排不进主线程（事件循环已退出）时返回错误串。
pub fn register_overlay_hotkeys(app: &AppHandle) -> Result<(), String> {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return Err("上下文未装配".to_string());
    };
    let wanted = ctx.with(|c| wanted_hotkeys(&c.settings));
    schedule_apply(&PluginBackend::new(app), hotkey_plan(wanted))
}

/// 退出清理：注销全部热键（IR2-J-01：投到主线程，不在收尾线程上持插件锁等主线程）。
pub fn unregister_overlay_hotkeys(app: &AppHandle) {
    if app.try_state::<HotkeyRegistry>().is_none() {
        // 从没注册过（smoke / 启动失败）：没有可注销的
        return;
    }
    if let Err(e) = schedule_clear(&PluginBackend::new(app)) {
        tracing::warn!("[hotkey] 退出时注销热键失败：{e}");
    }
}

/// 设置里的七个热键（整层开关在前，其余按 [`OVERLAY_HOTKEY_BINDINGS`] 的顺序）。
fn wanted_hotkeys(settings: &crate::settings::SettingsStore) -> Vec<WantedHotkey> {
    let mut wanted: Vec<WantedHotkey> = Vec::with_capacity(OVERLAY_HOTKEY_BINDINGS.len() + 1);
    wanted.push((
        TOGGLE_OVERLAY_KEY,
        settings.text(TOGGLE_OVERLAY_KEY).to_string(),
        None,
    ));
    for (key, payload) in OVERLAY_HOTKEY_BINDINGS {
        wanted.push((key, settings.text(key).to_string(), Some(payload)));
    }
    wanted
}

/// 热键回调（事件循环主线程上，IR2-J-11）：只认按下、只做投递。
///
/// 写设置（含凭据管理器）、读卡组库（会碰磁盘缓存）、取引擎锁都在阻塞池里做：旧实现在主线程上
/// 同步做，日志追赶的大批次持引擎锁期间按「下一套卡组」，所有窗口一起停摆。
fn on_hotkey_event(app: &AppHandle, state: ShortcutState, payload: Option<OverlayHotkeyPayload>) {
    // 只响应按下，否则一次按键会触发两遍（按下 + 抬起）
    if state != ShortcutState::Pressed {
        return;
    }
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        // settings 读失败拒写会返回 Err；阻塞池里的 panic 只废掉这一次动作
        if let Err(e) = run_hotkey(&handle, payload) {
            tracing::warn!("[hotkey] 动作失败：{e}");
        }
    });
}

/// 一次热键动作（阻塞池里）。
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

/// 切换到卡组库里的下一套（O5）：与悬浮层工具条的 `deck-lib-next` 同走
/// [`crate::ipc::deck::switch_to_next_deck`]（IR2-C-06，「下一套卡组」只剩宿主这一份实现）；
/// 库为空 / 库里没有别的牌表时什么也不做。
fn switch_to_next_deck(app: &AppHandle) -> Result<(), String> {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return Err("上下文未装配".to_string());
    };
    if let crate::ipc::deck::NextDeckOutcome::Failed(e) =
        crate::ipc::deck::switch_to_next_deck(app, &ctx)
    {
        return Err(e);
    }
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

    /// M-08 ②：设置页捕获器的主键表（`hm_core::hotkey::CAPTURE_KEYS`，`hm-ui` 调的那一份）与上面
    /// `CAPTURE_MAIN_KEYS`（TS `hotkeyCapture.test.ts` 读的那一份）双向一致，捕获器产出的整串也都能注册。
    #[test]
    fn capture_table_matches_capture_main_keys() {
        use hm_core::hotkey::{accel_from_event, HotkeyKeydown, CAPTURE_KEYS};
        let ours: std::collections::BTreeSet<&str> = CAPTURE_KEYS.iter().map(|&(_, k)| k).collect();
        let theirs: std::collections::BTreeSet<&str> = CAPTURE_MAIN_KEYS.iter().copied().collect();
        assert_eq!(ours, theirs, "捕获器主键表与 CAPTURE_MAIN_KEYS 漂移");
        assert_eq!(ours.len(), CAPTURE_KEYS.len(), "捕获器主键名重复");
        for (code, _) in CAPTURE_KEYS {
            let accel = accel_from_event(&HotkeyKeydown {
                code,
                ctrl_key: true,
                alt_key: true,
                ..HotkeyKeydown::default()
            })
            .expect("能捕获");
            assert!(parse_accelerator(&accel).is_some(), "{accel} 注册不了");
        }
    }

    /// M-08 ② / IR2-J-12：`hm_core::hotkey::parse_accel`（设置页判本应用内重复用的那一份）与注册前的
    /// 「归一 + global-hotkey 解析」逐项同结论——能不能解析、修饰键集合、键码名都一样（键码名 = `Code` 的 Display）。
    /// 于是设置页的「已被『X』使用」与宿主的 `duplicate` 是同一条规则。macOS 上 `CommandOrControl` 是 Super，
    /// 与 Windows 口径不同，不在那里对拍。
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn contract_parser_agrees_with_global_hotkey() {
        use hm_core::hotkey::{parse_accel, CAPTURE_KEYS};
        use tauri_plugin_global_shortcut::Modifiers;
        let mut samples: Vec<String> = Vec::new();
        for (_, key) in CAPTURE_KEYS {
            samples.push(key.to_string());
            samples.push(format!("Ctrl+{key}"));
            samples.push(format!("alt+shift+super+{}", key.to_lowercase()));
        }
        samples.extend(
            [
                "Control+Shift+O",
                "CommandOrControl+Alt+L",
                "CmdOrCtrl+X",
                "CommandOrCtrl+Y",
                "CmdOrControl+Z",
                "Option+Cmd+F5",
                "Command+F6",
                "ctrl+keyx",
                "SHIFT+DIGIT5",
                "Alt+Numpad9",
                "Alt+NumpadAdd",
                "Alt+NumPlus",
                "Alt+NumpadPlus",
                "Alt+NumAdd",
                "Alt+NumpadDecimal",
                "Alt+NumDivide",
                "Alt+NumpadEnter",
                "Alt+NumEnter",
                "Alt+NumpadEqual",
                "Alt+NumMultiply",
                "Alt+NumpadSubtract",
                "Alt+Escape",
                "Alt+Esc",
                "Alt+PrintScreen",
                "Alt+Pause",
                "Alt+PauseBreak",
                "Alt+CapsLock",
                "Alt+ScrollLock",
                "Alt+NumLock",
                "Alt+Backspace",
                "Alt+Delete",
                "Alt+VolumeUp",
                "Alt+AudioVolumeDown",
                "Alt+VolumeMute",
                "Alt+MediaPlay",
                "Alt+MediaPause",
                "Alt+MediaPlayPause",
                "Alt+MediaTrackPrev",
                "Alt+MediaTrackPrevious",
                "Alt+MediaTrackNext",
                "Alt+MediaStop",
                "Alt+ArrowLeft",
                "Alt+Backquote",
                "Alt+BracketLeft",
                "Alt+Semicolon",
                "Alt+Return",
                "Ctrl + Shift + H",
                "  Shift+Ctrl+h  ",
                "Ctrl+ı",
                "F24",
                "KeyQ",
                "Digit0",
                "Numpad3",
                "Return",
                "",
                "Ctrl",
                "Ctrl+Shift",
                "Ctrl++",
                "+H",
                "Ctrl+A+B",
                "Ctrl+H+Shift",
                "Ctrl+F25",
                "Ctrl+F01",
                "Ctrl+Hyper",
                "Ctrl+Key",
                "Ctrl+Digit",
                "Ctrl+Num",
                "Ctrl+Numpad10",
                "NotAKey+++",
                "💥",
            ]
            .map(str::to_string),
        );
        for s in &samples {
            let ours = parse_accel(s);
            let theirs = parse_accelerator(s);
            assert_eq!(ours.is_some(), theirs.is_some(), "{s:?}：能否解析不一致");
            if let (Some(a), Some(b)) = (ours, theirs) {
                assert_eq!(
                    (a.ctrl, a.alt, a.shift, a.super_key),
                    (
                        b.mods.contains(Modifiers::CONTROL),
                        b.mods.contains(Modifiers::ALT),
                        b.mods.contains(Modifiers::SHIFT),
                        b.mods.contains(Modifiers::SUPER),
                    ),
                    "{s:?}：修饰键不一致"
                );
                assert_eq!(a.code, b.key.to_string(), "{s:?}：主键不一致");
            }
        }
        // 「同一个组合」⇔ 宿主 Shortcut::id 相等（hotkey_plan 的去重口径）
        for (a, b) in [
            ("Ctrl+Return", "ctrl+enter"),
            ("Control+H", "Ctrl+H"),
            ("Shift+Alt+F1", "Alt+Shift+F1"),
            ("Ctrl+H", "Ctrl+Shift+H"),
            ("Alt+num1", "Alt+1"),
        ] {
            let same_id = matches!(
                (parse_accelerator(a), parse_accelerator(b)),
                (Some(x), Some(y)) if x.id() == y.id()
            );
            assert_eq!(hm_core::hotkey::same_accel(a, b), same_id, "{a} / {b}");
        }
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
                ..HotkeyRegisterFailure::default()
            },
            HotkeyRegisterFailure {
                key: "hotkeyNextDeck".to_string(),
                accel: "Ctrl+N".to_string(),
                ..HotkeyRegisterFailure::default()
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

    /// 源码里 `head` 起、到下一个顶格 `}` 为止的函数体（接线守卫用）。
    fn fn_body<'a>(src: &'a str, head: &str) -> &'a str {
        src.split(head)
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .unwrap_or_else(|| panic!("找不到 {head}"))
    }

    fn prod(src: &str) -> &str {
        src.split("\n#[cfg(test)]\nmod tests").next().unwrap_or(src)
    }

    /// IR2-J-01 源码守卫：热键的注册 / 注销只经主线程任务进入。
    ///
    /// - hotkeys.rs / app.rs 的生产代码里不再调插件的全量注销（它持插件锁跨主线程往返）；
    /// - 注册入口只经 `schedule_apply`（→ `run_on_main`），退出注销只经 `schedule_clear`；
    /// - 插件句柄（`global_shortcut()`）只出现在 `PluginBackend` 的实现里。
    #[test]
    fn hotkey_plugin_calls_only_run_inside_main_thread_tasks() {
        let src = prod(include_str!("hotkeys.rs"));
        let app_src = prod(include_str!("app.rs"));
        let full_unregister = concat!("unregister", "_all(");
        assert_eq!(src.matches(full_unregister).count(), 0, "hotkeys.rs");
        assert_eq!(app_src.matches(full_unregister).count(), 0, "app.rs");
        assert!(fn_body(src, "pub fn register_overlay_hotkeys(").contains("schedule_apply("));
        assert!(fn_body(src, "pub fn unregister_overlay_hotkeys(").contains("schedule_clear("));
        for head in [
            "pub(crate) fn schedule_apply<",
            "pub(crate) fn schedule_clear<",
        ] {
            assert!(
                fn_body(src, head).contains("backend.run_on_main("),
                "{head} 没有投到主线程"
            );
        }
        let plugin_impl = fn_body(src, "impl HotkeyBackend for PluginBackend {");
        let handle = concat!("global_shortcut", "()");
        assert_eq!(
            src.matches(handle).count(),
            plugin_impl.matches(handle).count(),
            "插件句柄出现在 PluginBackend 之外"
        );
        assert!(
            app_src.contains("crate::hotkeys::unregister_overlay_hotkeys(app)"),
            "退出清理没有走主线程注销"
        );
    }

    /// IR2-J-11 / IR2-J-10 源码守卫：热键回调体以 `guard_main(` 开头，只做投递——写设置 / 卡组库 /
    /// 引擎锁都在 `spawn_blocking` 里。
    #[test]
    fn hotkey_callback_only_dispatches_off_the_main_thread() {
        let src = prod(include_str!("hotkeys.rs"));
        let plugin_impl = fn_body(src, "impl HotkeyBackend for PluginBackend {");
        let callback = plugin_impl
            .split(".on_shortcut(shortcut, move |_app, _sc, event| {")
            .nth(1)
            .expect("on_shortcut 回调");
        assert!(
            callback
                .trim_start()
                .starts_with("crate::supervise::guard_main("),
            "热键回调没有经 guard_main 兜住 panic（IR2-J-10）"
        );
        let body = fn_body(src, "fn on_hotkey_event(");
        let (before, after) = body
            .split_once("spawn_blocking(move ||")
            .expect("回调体要投到阻塞池");
        for forbidden in [
            "run_hotkey(",
            "toggle_setting_flag(",
            ".engine()",
            ".stores()",
            "toggle_",
        ] {
            assert!(
                !before.contains(forbidden),
                "主线程上直接做了 {forbidden}（IR2-J-11）"
            );
        }
        assert!(after.contains("run_hotkey(&handle, payload)"));
    }
}

/// IR2-J-01：复刻插件锁语义的替身 + 模拟的事件循环主线程，复现「命令线程持插件锁等主线程 ×
/// 主线程的 `WM_HOTKEY` 回调等同一把锁」的锁顺序。
#[cfg(test)]
mod lock_order_tests {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc, Mutex};
    use std::thread::ThreadId;
    use std::time::Duration;

    use hm_core::types::{HotkeyFailureReason, HotkeyRegisterFailure};
    use tauri_plugin_global_shortcut::Shortcut;

    use super::{
        apply_on_main, hotkey_plan, parse_accelerator, schedule_apply, schedule_clear,
        HotkeyBackend, HotkeyRegistry, PlannedHotkey,
    };
    use crate::policy::OverlayHotkeyPayload;

    type Task = Box<dyn FnOnce() + Send>;
    type Hook = Box<dyn FnOnce() + Send>;

    struct Inner {
        main_tx: Mutex<mpsc::Sender<Task>>,
        main_id: ThreadId,
        /// 插件的 `shortcuts` 锁：id → 这一键被按下的次数
        shortcuts: Mutex<HashMap<u32, Arc<AtomicUsize>>>,
        registry: HotkeyRegistry,
        reports: Mutex<Vec<Vec<HotkeyRegisterFailure>>>,
        /// 注册时要拒掉的键（模拟「被别的程序占用」）
        rejected: Mutex<Vec<u32>>,
        /// 离开主线程的插件调用拿到锁之后执行一次（用例在这里塞进一个 `WM_HOTKEY`）
        on_locked_off_main: Mutex<Option<Hook>>,
        off_main_calls: AtomicUsize,
        deadlocked: AtomicBool,
        timeout: Duration,
    }

    /// 替身。主线程 = 一条按 FIFO 执行任务的线程：`run_on_main` 投来的任务与模拟的 `WM_HOTKEY`
    /// 排在同一个队列里，与 Win32 消息循环同构。
    #[derive(Clone)]
    struct FakePlugin(Arc<Inner>);

    fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    impl FakePlugin {
        fn spawn(timeout: Duration) -> Self {
            let (tx, rx) = mpsc::channel::<Task>();
            let (id_tx, id_rx) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = id_tx.send(std::thread::current().id());
                while let Ok(task) = rx.recv() {
                    task();
                }
            });
            let main_id = id_rx.recv().expect("主线程 id");
            FakePlugin(Arc::new(Inner {
                main_tx: Mutex::new(tx),
                main_id,
                shortcuts: Mutex::new(HashMap::new()),
                registry: HotkeyRegistry::default(),
                reports: Mutex::new(Vec::new()),
                rejected: Mutex::new(Vec::new()),
                on_locked_off_main: Mutex::new(None),
                off_main_calls: AtomicUsize::new(0),
                deadlocked: AtomicBool::new(false),
                timeout,
            }))
        }

        fn on_main(&self) -> bool {
            std::thread::current().id() == self.0.main_id
        }

        fn post(&self, task: Task) {
            lock(&self.0.main_tx).send(task).expect("主线程还在");
        }

        /// 等主线程把此刻之前排进队列的任务全部跑完。
        fn drain(&self) {
            let (tx, rx) = mpsc::channel();
            self.post(Box::new(move || {
                let _ = tx.send(());
            }));
            rx.recv_timeout(Duration::from_secs(20))
                .expect("主线程卡死了");
        }

        /// 模拟 `WM_HOTKEY`：主线程上**持插件锁**调回调（插件 `lib.rs:416-424` 的形状）；
        /// `entered` 在取锁之前报到。
        fn press(&self, shortcut: Shortcut, entered: Option<mpsc::Sender<()>>) {
            let me = self.clone();
            self.post(Box::new(move || {
                if let Some(tx) = entered {
                    let _ = tx.send(());
                }
                let guard = lock(&me.0.shortcuts);
                if let Some(hits) = guard.get(&shortcut.id()) {
                    hits.fetch_add(1, Ordering::SeqCst);
                }
            }));
        }

        /// 下一次离开主线程的插件调用一拿到锁，用户就按下 `shortcut`（并等主线程开始处理它）。
        fn press_while_plugin_lock_is_held(&self, shortcut: Shortcut) {
            let me = self.clone();
            *lock(&self.0.on_locked_off_main) = Some(Box::new(move || {
                let (tx, rx) = mpsc::channel();
                me.press(shortcut, Some(tx));
                let _ = rx.recv_timeout(Duration::from_secs(20));
            }));
        }

        /// 插件的一次 Win32 调用。主线程上就地执行；离开主线程时按插件全量注销 / 多键注册的形状：
        /// **先取锁，再持锁把任务投到主线程并阻塞等回包**（`lib.rs:194-226`，最坏情形）。
        fn plugin_call(
            &self,
            op: impl FnOnce(&mut HashMap<u32, Arc<AtomicUsize>>) -> Result<(), String>,
        ) -> Result<(), String> {
            if self.on_main() {
                return op(&mut lock(&self.0.shortcuts));
            }
            self.0.off_main_calls.fetch_add(1, Ordering::SeqCst);
            let mut guard = lock(&self.0.shortcuts);
            let hook = lock(&self.0.on_locked_off_main).take();
            if let Some(hook) = hook {
                hook();
            }
            let (tx, rx) = mpsc::channel();
            self.post(Box::new(move || {
                let _ = tx.send(());
            }));
            if rx.recv_timeout(self.0.timeout).is_err() {
                self.0.deadlocked.store(true, Ordering::SeqCst);
                return Err("主线程在等插件锁、本线程持锁在等主线程：互等".to_string());
            }
            op(&mut guard)
        }

        fn registered_ids(&self) -> Vec<u32> {
            let mut ids: Vec<u32> = lock(&self.0.shortcuts).keys().copied().collect();
            ids.sort_unstable();
            ids
        }

        fn hits(&self, shortcut: Shortcut) -> usize {
            lock(&self.0.shortcuts)
                .get(&shortcut.id())
                .map_or(0, |h| h.load(Ordering::SeqCst))
        }

        fn reports(&self) -> Vec<Vec<HotkeyRegisterFailure>> {
            lock(&self.0.reports).clone()
        }
    }

    impl HotkeyBackend for FakePlugin {
        fn run_on_main(&self, task: Task) -> Result<(), String> {
            if self.on_main() {
                task();
            } else {
                self.post(task);
            }
            Ok(())
        }

        fn registry(&self) -> &HotkeyRegistry {
            &self.0.registry
        }

        fn unregister(&self, shortcut: Shortcut) -> Result<(), String> {
            self.plugin_call(move |m| {
                m.remove(&shortcut.id());
                Ok(())
            })
        }

        fn register(
            &self,
            shortcut: Shortcut,
            _payload: Option<OverlayHotkeyPayload>,
        ) -> Result<(), String> {
            let rejected = lock(&self.0.rejected).contains(&shortcut.id());
            self.plugin_call(move |m| {
                if rejected {
                    return Err("HotKey already registered".to_string());
                }
                m.insert(shortcut.id(), Arc::new(AtomicUsize::new(0)));
                Ok(())
            })
        }

        fn report(&self, failed: Vec<HotkeyRegisterFailure>) {
            lock(&self.0.reports).push(failed);
        }
    }

    fn sc(accel: &str) -> Shortcut {
        parse_accelerator(accel).expect("合法加速键")
    }

    fn plan(items: &[(&'static str, &str)]) -> Vec<PlannedHotkey> {
        hotkey_plan(
            items
                .iter()
                .map(|(k, a)| (*k, (*a).to_string(), None))
                .collect(),
        )
    }

    /// 替身确实复现了缺陷：在命令线程上直接跑注册（旧实现的形状），插件锁一到手主线程就来了
    /// `WM_HOTKEY` → 两边互等（这里靠超时脱困并记下）。否则下一条用例什么也证明不了。
    #[test]
    fn fake_plugin_reproduces_the_deadlock_when_registration_runs_off_the_main_thread() {
        let fake = FakePlugin::spawn(Duration::from_millis(300));
        schedule_apply(&fake, plan(&[("hotkeyToggleOverlay", "Alt+H")])).expect("排进主线程");
        fake.drain();
        assert_eq!(fake.registered_ids(), vec![sc("Alt+H").id()]);
        fake.press_while_plugin_lock_is_held(sc("Alt+H"));
        // 用例线程 = 命令线程：直接调主线程任务体
        let _ = apply_on_main(
            &fake,
            plan(&[
                ("hotkeyToggleOverlay", "Alt+H"),
                ("hotkeyNextDeck", "Ctrl+Alt+N"),
            ]),
        );
        fake.drain();
        assert!(
            fake.0.deadlocked.load(Ordering::SeqCst),
            "离开主线程持插件锁等主线程时，挂起的 WM_HOTKEY 应当让两边互等"
        );
    }

    /// IR2-J-01：改热键与按热键同时发生——注册 / 注销整段在主线程上执行，没有任何插件调用
    /// 离开主线程，也就没有「持锁等主线程」；挂起的 `WM_HOTKEY` 排在整段之前或之后照常派发。
    #[test]
    fn hotkey_changes_run_on_the_main_thread_and_survive_a_concurrent_press() {
        let fake = FakePlugin::spawn(Duration::from_secs(2));
        schedule_apply(&fake, plan(&[("hotkeyToggleOverlay", "Alt+H")])).expect("排进主线程");
        fake.drain();
        // 旧实现在这里会被塞进 WM_HOTKEY 而互等
        fake.press_while_plugin_lock_is_held(sc("Alt+H"));
        fake.press(sc("Alt+H"), None);
        schedule_apply(
            &fake,
            plan(&[
                ("hotkeyToggleOverlay", "Alt+H"),
                ("hotkeyNextDeck", "Ctrl+Alt+N"),
            ]),
        )
        .expect("排进主线程");
        fake.press(sc("Alt+H"), None);
        fake.drain();
        assert!(
            !fake.0.deadlocked.load(Ordering::SeqCst),
            "插件锁 × 主线程互等（IR2-J-01）"
        );
        assert_eq!(
            fake.0.off_main_calls.load(Ordering::SeqCst),
            0,
            "注册 / 注销必须在主线程上执行"
        );
        let mut want = vec![sc("Alt+H").id(), sc("Ctrl+Alt+N").id()];
        want.sort_unstable();
        assert_eq!(fake.registered_ids(), want);
        assert_eq!(fake.0.registry.snapshot().len(), 2, "登记表与插件一致");
        assert_eq!(fake.hits(sc("Alt+H")), 1, "重注册之后的按键照常派发");
        let reports = fake.reports();
        assert_eq!(reports.len(), 2, "两轮各回报一次");
        assert!(
            reports.iter().all(Vec::is_empty),
            "两轮都没有失败：{reports:?}"
        );
    }

    /// IR2-J-01：退出清理的注销同样在主线程上执行，注销的是上一轮登记过的全部键。
    #[test]
    fn shutdown_unregisters_every_hotkey_on_the_main_thread() {
        let fake = FakePlugin::spawn(Duration::from_secs(2));
        schedule_apply(
            &fake,
            plan(&[
                ("hotkeyToggleOverlay", "Alt+H"),
                ("hotkeyToggleLock", "Ctrl+Alt+L"),
            ]),
        )
        .expect("排进主线程");
        fake.drain();
        fake.press_while_plugin_lock_is_held(sc("Alt+H"));
        schedule_clear(&fake).expect("排进主线程");
        fake.drain();
        assert!(fake.registered_ids().is_empty(), "退出后不留热键");
        assert!(fake.0.registry.snapshot().is_empty());
        assert_eq!(fake.0.off_main_calls.load(Ordering::SeqCst), 0);
        assert!(!fake.0.deadlocked.load(Ordering::SeqCst));
        assert_eq!(
            fake.reports().len(),
            1,
            "退出清理不回报（不在退出途中广播）"
        );
    }

    /// 失败清单按设置顺序：解析失败与注册失败交错保序；被占用的键不进登记表（下一轮不会去注销它）。
    #[test]
    fn failures_keep_setting_order_and_rejected_keys_are_not_registered() {
        let fake = FakePlugin::spawn(Duration::from_secs(2));
        lock(&fake.0.rejected).push(sc("Ctrl+L").id());
        schedule_apply(
            &fake,
            plan(&[
                ("hotkeyToggleOverlay", "Alt+H"),
                ("hotkeyNextDeck", "NotAKey+++"),
                ("hotkeyToggleLock", "  Ctrl+L  "),
                ("hotkeyTogglePanelDeck", "   "),
            ]),
        )
        .expect("排进主线程");
        fake.drain();
        assert_eq!(
            fake.reports(),
            vec![vec![
                HotkeyRegisterFailure {
                    key: "hotkeyNextDeck".to_string(),
                    accel: "NotAKey+++".to_string(),
                    ..HotkeyRegisterFailure::default()
                },
                HotkeyRegisterFailure {
                    key: "hotkeyToggleLock".to_string(),
                    accel: "Ctrl+L".to_string(),
                    ..HotkeyRegisterFailure::default()
                },
            ]]
        );
        assert_eq!(fake.0.registry.snapshot(), vec![sc("Alt+H")]);
    }

    /// IR2-J-12：本应用两项设置填了同一组合——注册前去重，后出现的那一项不去注册，记 `duplicate`
    /// 并点名先占用的设置键；组合按解析后的键比较（大小写 / 修饰键顺序不同也算同一组合）。
    /// 修前第二项照样去注册、撞上自家的注册，报的是不带原因的失败（界面说「可能被其它程序占用」）。
    #[test]
    fn same_combo_twice_is_reported_as_duplicate_and_registered_once() {
        let fake = FakePlugin::spawn(Duration::from_secs(2));
        schedule_apply(
            &fake,
            plan(&[
                ("hotkeyToggleOverlay", "Alt+H"),
                ("hotkeyPanelOpp", "alt+h"),
                ("hotkeyNextDeck", "Ctrl+Alt+N"),
                ("hotkeyToggleLock", "Alt+Ctrl+N"),
            ]),
        )
        .expect("排进主线程");
        fake.drain();
        assert_eq!(
            fake.reports(),
            vec![vec![
                HotkeyRegisterFailure {
                    key: "hotkeyPanelOpp".to_string(),
                    accel: "alt+h".to_string(),
                    reason: Some(HotkeyFailureReason::Duplicate),
                    conflicts_with: Some("hotkeyToggleOverlay".to_string()),
                },
                HotkeyRegisterFailure {
                    key: "hotkeyToggleLock".to_string(),
                    accel: "Alt+Ctrl+N".to_string(),
                    reason: Some(HotkeyFailureReason::Duplicate),
                    conflicts_with: Some("hotkeyNextDeck".to_string()),
                },
            ]]
        );
        let mut want = vec![sc("Alt+H").id(), sc("Ctrl+Alt+N").id()];
        want.sort_unstable();
        assert_eq!(fake.registered_ids(), want, "重复的那一项不去注册");
        assert_eq!(fake.0.registry.snapshot().len(), 2, "登记表里没有重复项");
    }

    /// IR2-J-12：去重发生在命令线程算清单时（不进主线程）；被系统拒绝的那一项（先占用者）照旧不带原因。
    #[test]
    fn duplicate_is_planned_before_registration_and_rejected_first_keeps_no_reason() {
        let planned = plan(&[
            ("hotkeyToggleOverlay", "Ctrl+L"),
            ("hotkeyNextDeck", "Ctrl+L"),
        ]);
        assert!(matches!(planned[0], PlannedHotkey::Register { .. }));
        let PlannedHotkey::Duplicate(dup) = &planned[1] else {
            panic!("第二项应记为重复：{:?}", planned[1]);
        };
        assert_eq!(dup.conflicts_with.as_deref(), Some("hotkeyToggleOverlay"));
        let fake = FakePlugin::spawn(Duration::from_secs(2));
        lock(&fake.0.rejected).push(sc("Ctrl+L").id());
        schedule_apply(&fake, planned).expect("排进主线程");
        fake.drain();
        let reports = fake.reports();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].len(), 2);
        assert_eq!(reports[0][0].key, "hotkeyToggleOverlay");
        assert_eq!(reports[0][0].reason, None, "被系统拒绝的不是「重复」");
        assert_eq!(reports[0][1].reason, Some(HotkeyFailureReason::Duplicate));
        assert!(fake.registered_ids().is_empty());
    }
}
