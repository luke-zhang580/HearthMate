//! 普通 / 专家模式的显示补丁（[`ui_mode_show_patch`]、[`UI_MODE_SHOW_KEYS`]、[`NORMAL_MODULE_OFF`]）。
//!
//! 从 hm-app `src/onboarding.rs` 拆出（WP-2C W3 / P3-1）：设置页元数据（[`crate::settings_ui_schema`] 的「显示内容」
//! 两档）只取这几项，改引本模块后断开 ui_schema → onboarding → status_page → ui_schema 的域内环。
//! [`crate::onboarding`] 的 `ui_mode_plan` 拼 `set-ui-mode` 补丁时也取这里。

use hm_contract::types::UiMode;

/* ───────────────────────────── 模式补丁（`src/shared/uiMode.ts`） ───────────────────────────── */

/// 悬浮层模块开关全集（`UI_MODE_SHOW_KEYS`，顺序即设置页「模块开关」组的顺序）。
pub const UI_MODE_SHOW_KEYS: [&str; 12] = [
    "showOpponentPanel",
    "showSecrets",
    "showOppHandMarkers",
    "showCounters",
    "showGrave",
    "showTimer",
    "showOppDeckGuess",
    "showEffects",
    "showPlayOrder",
    "showBgPanel",
    "showDiscover",
    "showSession",
];

/// 普通模式关掉的模块（`NORMAL_MODULE_OFF`）：持续物 / 入场顺序 / 发现助手 / 机制计数器。
pub const NORMAL_MODULE_OFF: [&str; 4] = [
    "showEffects",
    "showPlayOrder",
    "showDiscover",
    "showCounters",
];

/// 普通模式一律不碰的键（`NORMAL_UNTOUCHED`）：`showSession` 同时管状态页「今日会话」。
const NORMAL_UNTOUCHED: [&str; 1] = ["showSession"];

/// 模式 → `show*` 补丁（`uiModeShowPatch`，`uiMode.ts`）：专家 12 键全开；普通四项关、其余七项开、
/// `showSession` 不在补丁里。顺序同 [`UI_MODE_SHOW_KEYS`]。
#[must_use]
pub fn ui_mode_show_patch(mode: UiMode) -> Vec<(&'static str, bool)> {
    let normal = mode == UiMode::Normal;
    UI_MODE_SHOW_KEYS
        .iter()
        .filter(|key| !(normal && NORMAL_UNTOUCHED.contains(key)))
        .map(|key| (*key, !(normal && NORMAL_MODULE_OFF.contains(key))))
        .collect()
}
