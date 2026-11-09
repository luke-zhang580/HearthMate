//! 开机自启：插件 / 便携版命令、Windows 启动项计划与「任务管理器里已禁用」的判定。

use super::*;

/// 安装版插件与便携版注册表共用同一个登录项名，切换分发形态不会留下两项。
pub const AUTOSTART_ENTRY_NAME: &str = "HearthMate";

/// 这次自启对账从哪来。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoLaunchSource {
    /// 每次启动的例行对账：只修 Run 值（缺失 / 不带引号 / 路径过期），**不动**用户在任务管理器
    /// 「启动应用」里设的「已禁用」（Electron 版的 `autoLaunchNeedsWrite` 同样不看 StartupApproved）
    Boot,
    /// 用户在设置页主动改了「开机自启」：打开时连同 StartupApproved 一起置回启用
    UserToggle,
}

/// 启动期的自启例行对账（[`AutoLaunchSource::Boot`]）：只修 Run 值，不改任务管理器里的「已禁用」。
///
/// # Errors
///
/// 平台不支持 / 写失败时返回 [`AutoLaunchError`]。
pub fn apply_auto_launch_on_boot(app: &AppHandle) -> Result<(), AutoLaunchError> {
    auto_launch_on_boot(|source| apply_auto_launch(app, source)).map_err(AutoLaunchError)
}

/// 设置页主动改了「开机自启」（[`AutoLaunchSource::UserToggle`]）：打开时连同任务管理器的
/// 「已禁用」一起置回启用。
///
/// # Errors
///
/// 平台不支持 / 写失败时返回 [`AutoLaunchError`]。
pub fn apply_auto_launch_user_toggle(app: &AppHandle) -> Result<(), AutoLaunchError> {
    auto_launch_user_toggle(|source| apply_auto_launch(app, source)).map_err(AutoLaunchError)
}

/// 两个入口各自定死来源（A10：替掉钉 `boot` 与 `ipc::core` 实参的源码锁）：调用方不再传
/// [`AutoLaunchSource`]，入口与来源的对应（接上真判定）由单测按行为断言。
pub(super) fn auto_launch_on_boot<T>(apply: impl FnOnce(AutoLaunchSource) -> T) -> T {
    apply(AutoLaunchSource::Boot)
}

/// 见 [`auto_launch_on_boot`]。
pub(super) fn auto_launch_user_toggle<T>(apply: impl FnOnce(AutoLaunchSource) -> T) -> T {
    apply(AutoLaunchSource::UserToggle)
}

/// 开机自启（M8）：只在值真的变化时写登录项。入口见 [`apply_auto_launch_on_boot`] /
/// [`apply_auto_launch_user_toggle`]。
///
/// # Errors
///
/// 平台不支持 / 写失败时返回失败（类别 + 原文），同时写进 `autoLaunchError` 供状态页提示。
pub(super) fn apply_auto_launch(
    app: &AppHandle,
    source: AutoLaunchSource,
) -> Result<(), hm_contract::types::HostErrorVM> {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return Err(hm_core::err_kind::other("上下文未装配"));
    };
    let want = ctx.read_settings(|c| c.settings.flag("autoLaunch"));
    let portable = std::env::var("PORTABLE_EXECUTABLE_FILE").ok();
    // Windows 上安装版与便携版都走 winreg，写带引号的 Run 值（插件的 enable() 写
    // `format!("{} {}", path, args)`：不带引号、末尾多一个空格，CWE-428；也不核对路径）。
    // 便携版登记 PORTABLE_EXECUTABLE_FILE（不指向临时解压目录），安装版登记当前 exe
    #[cfg(windows)]
    let result = {
        let exe = portable.filter(|p| !p.trim().is_empty()).or_else(|| {
            std::env::current_exe()
                .ok()
                .map(|p| p.to_string_lossy().into_owned())
        });
        let desired = hm_domain::settings_rules::auto_launch_login_settings(want, exe.as_deref());
        apply_windows_auto_launch(&desired, source)
    };
    #[cfg(not(windows))]
    let result = {
        // 插件口径没有 StartupApproved：两种来源一样处理
        let _ = (portable, source);
        apply_plugin_auto_launch(app, want).map_err(hm_core::err_kind::other)
    };
    let message = result.as_ref().err().cloned();
    let changed = ctx.with(|c| {
        if c.auto_launch_error == message {
            return false;
        }
        c.auto_launch_error.clone_from(&message);
        true
    });
    if changed {
        broadcast(app);
    }
    result
}

/// 只在非 Windows 目标上编（A10 类型约束，替掉 `windows_autostart_never_goes_through_the_plugin`
/// 源码锁）：Windows 分支调它编不过，只能走 [`apply_windows_auto_launch`]。
#[cfg(not(windows))]
pub(super) fn apply_plugin_auto_launch(app: &AppHandle, want: bool) -> Result<(), String> {
    use tauri_plugin_autostart::ManagerExt as _;
    let manager = app.autolaunch();
    // 读不到就当需要写（Linux 上可能不可用）
    let current = manager.is_enabled().ok();
    if current == Some(want) {
        Ok(())
    } else if want {
        manager.enable().map_err(|e| e.to_string())
    } else {
        manager.disable().map_err(|e| e.to_string())
    }
}

/// 把 exe 路径变成注册表 Run 项的单一命令（便携版与安装版共用）。
///
/// 只接受绝对 Windows 路径，拒绝引号与控制字符，避免环境变量被拼成额外参数；
/// 结果一律带引号（路径含空格时不加引号，登录时 Windows 会先试 `C:\Program.exe`）。
pub fn portable_autostart_command(path: &str) -> Result<String, String> {
    let trimmed = path.trim();
    let candidate = trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(trimmed);
    if candidate.is_empty()
        || candidate.contains('"')
        || candidate.chars().any(char::is_control)
        || !windows_path_is_absolute(candidate)
    {
        return Err("自启路径不是安全的绝对 Windows 路径".to_string());
    }
    Ok(format!("\"{candidate}\""))
}

pub(super) fn windows_path_is_absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    let drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    let unc = path.starts_with(r"\\")
        && path[2..]
            .split(['\\', '/'])
            .filter(|part| !part.is_empty())
            .count()
            >= 2;
    drive || unc
}

/// Windows 自启要做什么（纯函数）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsAutostartPlan {
    /// 注册表已是期望状态
    Keep,
    /// 写（或改写）Run 值，并把任务管理器的 StartupApproved 置为启用（只在用户主动打开自启时）
    Write,
    /// 只写（或改写）Run 值，StartupApproved 原样保留（启动期对账）
    RepairRun,
    /// 删 Run 值（连同 StartupApproved 残留）
    Delete,
}

/// Windows 自启计划：Run 值必须**逐字**等于带引号的命令
/// （[`portable_autostart_command`]）才算已登记——插件写过的不带引号旧值、换了安装目录后的
/// 旧路径都会被改写。要开却没有可用命令（exe 路径不合规）时不写半截值。
///
/// 任务管理器里的「已禁用」：启动期对账（[`AutoLaunchSource::Boot`]）只修 Run 值、
/// 不碰 StartupApproved——用户在任务管理器里禁用之后，下一次手动打开应用不会把它静默改回「已启用」
/// （旧实现按插件 `is_enabled()` 口径视为未启用、每次启动都重新启用，相对 Electron 版回归）；
/// 只有用户在设置页主动打开自启（[`AutoLaunchSource::UserToggle`]）才一并置回启用。
#[must_use]
pub fn windows_autostart_plan(
    current_value: Option<&str>,
    task_manager_disabled: bool,
    want: bool,
    command: Option<&str>,
    source: AutoLaunchSource,
) -> WindowsAutostartPlan {
    match (want, command) {
        (true, Some(cmd)) => {
            let run_ok = current_value == Some(cmd);
            match source {
                AutoLaunchSource::Boot if run_ok => WindowsAutostartPlan::Keep,
                AutoLaunchSource::Boot => WindowsAutostartPlan::RepairRun,
                AutoLaunchSource::UserToggle if run_ok && !task_manager_disabled => {
                    WindowsAutostartPlan::Keep
                }
                AutoLaunchSource::UserToggle => WindowsAutostartPlan::Write,
            }
        }
        (true, None) => WindowsAutostartPlan::Keep,
        (false, _) if current_value.is_some() => WindowsAutostartPlan::Delete,
        (false, _) => WindowsAutostartPlan::Keep,
    }
}

/// 任务管理器「启动应用」的 StartupApproved 值是否表示禁用（与 auto-launch 0.5 同口径：
/// 末 8 字节全零 = 启用；读不懂（长度不足）按启用，不因为格式意外就去改用户的选择）。
#[must_use]
pub fn startup_approved_disabled(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && !bytes.iter().rev().take(8).all(|b| *b == 0)
}

/// Windows 自启：安装版与便携版同一条 winreg 路径，写带引号的当前 exe。
#[cfg(windows)]
pub(super) fn apply_windows_auto_launch(
    desired: &hm_domain::settings_rules::LoginItemSettings,
    source: AutoLaunchSource,
) -> Result<(), hm_contract::types::HostErrorVM> {
    use hm_core::err_kind::{io_error, other};
    use winreg::enums::{RegType::REG_BINARY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};
    use winreg::{RegKey, RegValue};

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED_KEY: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    const APPROVED_ENABLED: [u8; 12] = [0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let value_name = AUTOSTART_ENTRY_NAME;
    let not_found = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let current_value = hkcu
        .open_subkey_with_flags(RUN_KEY, KEY_READ)
        .ok()
        .and_then(|key| key.get_value::<String, _>(value_name).ok());
    let task_manager_disabled = hkcu
        .open_subkey_with_flags(APPROVED_KEY, KEY_READ)
        .ok()
        .and_then(|key| key.get_raw_value(value_name).ok())
        .is_some_and(|v| startup_approved_disabled(&v.bytes));
    let command = match desired.path.as_deref() {
        Some(path) if desired.open_at_login => {
            Some(portable_autostart_command(path).map_err(other)?)
        }
        Some(_) => None,
        None if desired.open_at_login => return Err(other("自启路径缺失")),
        None => None,
    };
    let plan = windows_autostart_plan(
        current_value.as_deref(),
        task_manager_disabled,
        desired.open_at_login,
        command.as_deref(),
        source,
    );
    match plan {
        WindowsAutostartPlan::Keep => Ok(()),
        WindowsAutostartPlan::Write | WindowsAutostartPlan::RepairRun => {
            let command = command.ok_or_else(|| other("自启命令缺失"))?;
            let (key, _) = hkcu.create_subkey(RUN_KEY).map_err(|e| io_error(&e))?;
            key.set_value(value_name, &command)
                .map_err(|e| io_error(&e))?;
            if plan == WindowsAutostartPlan::RepairRun {
                // 启动期对账：任务管理器里的「已禁用」是用户的选择，不改
                return Ok(());
            }
            // 用户主动打开：任务管理器里禁用过就置回启用（键可能不存在，不存在就不建）。原本禁用着却
            // 写不进去时 Run 值虽在、登录时也不会启动，按失败报出（进 autoLaunchError）
            let reenabled = hkcu
                .open_subkey_with_flags(APPROVED_KEY, KEY_SET_VALUE)
                .and_then(|approved| {
                    approved.set_raw_value(
                        value_name,
                        &RegValue {
                            vtype: REG_BINARY,
                            bytes: APPROVED_ENABLED.to_vec(),
                        },
                    )
                });
            match reenabled {
                Ok(()) => {}
                Err(e) if not_found(&e) => {}
                Err(e) if task_manager_disabled => {
                    return Err(hm_contract::types::HostErrorVM {
                        kind: hm_core::err_kind::of_io(&e),
                        detail: format!("任务管理器的启用标记写入失败：{e}"),
                    });
                }
                Err(e) => {
                    tracing::warn!("[autostart] 任务管理器的启用标记写入失败（原本未禁用）：{e}")
                }
            }
            Ok(())
        }
        WindowsAutostartPlan::Delete => {
            match hkcu.open_subkey_with_flags(RUN_KEY, KEY_SET_VALUE) {
                Ok(key) => match key.delete_value(value_name) {
                    Ok(()) => {}
                    Err(e) if not_found(&e) => {}
                    Err(e) => return Err(io_error(&e)),
                },
                Err(e) if not_found(&e) => {}
                Err(e) => return Err(io_error(&e)),
            }
            // StartupApproved 残留删不掉不影响关闭自启（Run 值已删），记 warn
            match hkcu
                .open_subkey_with_flags(APPROVED_KEY, KEY_SET_VALUE)
                .and_then(|approved| approved.delete_value(value_name))
            {
                Ok(()) => {}
                Err(e) if not_found(&e) => {}
                Err(e) => tracing::warn!("[autostart] 任务管理器的启用标记清理失败：{e}"),
            }
            Ok(())
        }
    }
}
