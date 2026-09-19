//! IPC 命令面。
//!
//! # 通道名 ↔ 命令名的映射（本包选定的一种，其余包照此办理）
//!
//! Electron 版的 49 条通道名是 **kebab-case**（`get-state` / `deck-lib-save` / …，
//! 登记面见 `src/main/ipcSchema.ts` 的 `IPC_CHANNEL_POLICY`）。Tauri v2 的
//! `#[tauri::command]` **不支持重命名命令本身**——`rename_all` 只作用于**参数名**，
//! 命令名恒等于函数名。因此两种可选做法里：
//!
//! 1. ~~`#[tauri::command(rename_all = "kebab-case")]`~~ ——做不到，该属性改的是参数；
//! 2. **本包采用**：函数名 = 通道名的 snake_case 形式，`generate_handler!` 登记，
//!    前端 shim 在 `invoke()` 里把通道名的 `-` 换成 `_`：
//!
//!    ```ts
//!    // src/renderer/src/tauri/api.ts（W1-frontend 交付）
//!    const cmd = (channel: string) => channel.replace(/-/g, '_');
//!    export const invokeIpc = (channel: string, args?: unknown) =>
//!      window.__TAURI__.core.invoke(cmd(channel), args as Record<string, unknown>);
//!    ```
//!
//!    通道名里只有小写字母与 `-`，`-`→`_` 是**单射**，不会把两条通道映到同一个命令。
//!    渲染层其余代码继续按 kebab-case 通道名书写，契约不变。
//!
//! **参数名**保持 Tauri 默认的 `rename_all = "camelCase"`：前端照旧传
//! `{ cardId, premium }`，Rust 侧写 `card_id: String, premium: Option<i64>`。
//!
//! # 角色 ACL
//!
//! Tauri v2 的 capabilities **只管插件命令**，应用自己用 `generate_handler!` 注册的命令
//! 不受 capability 约束。因此 `ipcSchema.ts` 的 `MAIN_ONLY / OVERLAY_WINDOWS /
//! ALL_WINDOWS` 三档必须在命令体内自己判：按 `Window::label()` 求角色（见 [`role_of`]），
//! 不在白名单里就返回 `ipc_forbidden()`——与 TS 端 `ipcSenderAllowed` 同样 fail-close。
//! 三份 capability 文件（`capabilities/{main,overlay,panel}.json`）负责的是**插件面**的
//! 最小权限，两者是纵深，不是替代。
//!
//! 本提交只落 `get_state` 一条（对应通道 `get-state`）与 `state` 事件推送 demo，
//! 其余 48 条在 W1-shell 补齐。

use std::sync::atomic::{AtomicI64, Ordering};

use hm_core::types::AppState;
use serde::Serialize;

/// 窗口角色，与 `src/main/ipcSchema.ts` 的 `IpcRole` 逐值对应。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum IpcRole {
    /// 主窗口（全量 API）
    Main,
    /// 全屏悬浮层
    Overlay,
    /// 独立面板（双屏，复用悬浮层的最小暴露面）
    Extra,
}

/// 窗口 label → 角色。未登记的 label 返回 `None`，调用方一律拒绝（fail-close）。
///
/// label 约定与 capabilities 一致：`main` / `overlay` / `panel-<deck|opp|bg|arena>`。
#[must_use]
pub fn role_of(label: &str) -> Option<IpcRole> {
    match label {
        "main" => Some(IpcRole::Main),
        "overlay" => Some(IpcRole::Overlay),
        _ if label.starts_with("panel-") => Some(IpcRole::Extra),
        _ => None,
    }
}

/// `ipcSchema.ts` 的 `ipcSenderAllowed`：未登记角色一律 false。
#[must_use]
pub fn role_allowed(role: Option<IpcRole>, allowed: &[IpcRole]) -> bool {
    role.is_some_and(|r| allowed.contains(&r))
}

/// 三档角色白名单（与 TS 端同名常量对应）。
pub const ALL_WINDOWS: &[IpcRole] = &[IpcRole::Main, IpcRole::Overlay, IpcRole::Extra];
pub const MAIN_ONLY: &[IpcRole] = &[IpcRole::Main];
pub const OVERLAY_WINDOWS: &[IpcRole] = &[IpcRole::Overlay, IpcRole::Extra];

/// 状态序号发生器。`AppState.seq` 单调递增，渲染层据此丢弃乱序到达的旧快照
/// （`src/main/preload.ts:34-41` 的 `seqOf` / `keepNewest` 语义）。
#[derive(Debug, Default)]
pub struct StateSeq(AtomicI64);

impl StateSeq {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 取下一个序号（从 1 开始）。
    pub fn next(&self) -> i64 {
        self.0.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// 当前序号（不自增）。
    pub fn current(&self) -> i64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// 生成一帧 `AppState`。
///
/// 本提交返回默认值 + 递增 `seq`；W1-shell 换成 hm-core / hm-data 装配出的真实状态。
#[must_use]
pub fn snapshot(seq: &StateSeq) -> AppState {
    AppState {
        seq: seq.next(),
        ..AppState::default()
    }
}

/// 通道 `get-state`。前端 shim 把 `get-state` 映射成 `get_state`。
#[tauri::command]
pub fn get_state(seq: tauri::State<'_, StateSeq>) -> AppState {
    snapshot(&seq)
}

#[cfg(test)]
mod tests {
    use super::{
        role_allowed, role_of, IpcRole, StateSeq, ALL_WINDOWS, MAIN_ONLY, OVERLAY_WINDOWS,
    };

    #[test]
    fn labels_map_to_roles() {
        assert_eq!(role_of("main"), Some(IpcRole::Main));
        assert_eq!(role_of("overlay"), Some(IpcRole::Overlay));
        assert_eq!(role_of("panel-deck"), Some(IpcRole::Extra));
        assert_eq!(role_of("panel-arena"), Some(IpcRole::Extra));
        // 未登记 label（被注入的 webview / 已销毁窗口）拿不到角色
        assert_eq!(role_of("panel"), None);
        assert_eq!(role_of(""), None);
        assert_eq!(role_of("Main"), None);
    }

    #[test]
    fn acl_is_fail_close() {
        assert!(!role_allowed(None, ALL_WINDOWS));
        assert!(role_allowed(role_of("main"), MAIN_ONLY));
        assert!(!role_allowed(role_of("overlay"), MAIN_ONLY));
        assert!(role_allowed(role_of("panel-bg"), OVERLAY_WINDOWS));
        assert!(!role_allowed(role_of("main"), OVERLAY_WINDOWS));
    }

    #[test]
    fn seq_is_monotonic_and_starts_at_one() {
        let seq = StateSeq::new();
        assert_eq!(seq.current(), 0);
        assert_eq!(seq.next(), 1);
        assert_eq!(seq.next(), 2);
        assert_eq!(seq.current(), 2);
    }

    /// 通道名 → 命令名的映射必须是单射（模块头注释的前提）。
    #[test]
    fn channel_to_command_is_injective() {
        // ipcSchema.ts IPC_CHANNEL_POLICY 的全部键（49 条）
        const CHANNELS: &[&str] = &[
            "get-state",
            "renderer-ready",
            "set-lang",
            "set-setting",
            "import-deck",
            "clear-deck",
            "import-opp-deck",
            "clear-opp-deck",
            "refresh-cards",
            "get-match-page",
            "get-match-summary",
            "get-archive-summary",
            "get-arena-runs",
            "set-arena-mode",
            "set-match-note",
            "deck-lib-list",
            "analyze-deck",
            "deck-lib-save",
            "deck-lib-update",
            "deck-lib-delete",
            "deck-lib-save-current",
            "overlay-set-ignore",
            "open-logs-dir",
            "recheck-log-config",
            "get-card-details",
            "toggle-secret",
            "get-http-overlay-url",
            "rotate-http-overlay-token",
            "simulate-bg-battle",
            "export-matches-csv",
            "backup-data",
            "export-diagnostics",
            "restore-data",
            "clear-matches",
            "save-share-image",
            "encode-deck",
            "decode-deck",
            "import-opp-from-match",
            "export-match-replay",
            "search-cards",
            "hero-dbf-for-class",
            "get-deck-stats",
            "skin-pick-image",
            "skin-remove-image",
            "skin-export",
            "skin-import",
            "focus-main",
            "overlay-hint-shown",
            "overlay-notify",
        ];
        assert_eq!(
            CHANNELS.len(),
            49,
            "ipcSchema.ts 登记的通道数变了，同步这里"
        );
        let mut commands: Vec<String> = CHANNELS.iter().map(|c| c.replace('-', "_")).collect();
        commands.sort();
        let before = commands.len();
        commands.dedup();
        assert_eq!(before, commands.len(), "`-`→`_` 之后出现重名命令");
        for c in CHANNELS {
            assert!(
                c.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'),
                "通道名 {c} 超出 [a-z-]，映射前提不再成立"
            );
        }
    }
}
