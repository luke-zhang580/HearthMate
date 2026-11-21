//! 独立面板与悬浮层热键：面板表与显示判定、热键组的绑定与加速键规范化。

use super::*;

/* ───────────────────────────── 独立面板 ───────────────────────────── */

/// 四个独立面板。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExtraPanel {
    Deck,
    Opp,
    Bg,
    Arena,
}

/// 四个独立面板的固定顺序（hm-app `windows::destroy_extra_windows` 的落盘顺序依赖它）。
pub const EXTRA_PANELS: [ExtraPanel; 4] = [
    ExtraPanel::Deck,
    ExtraPanel::Opp,
    ExtraPanel::Bg,
    ExtraPanel::Arena,
];

impl ExtraPanel {
    /// 面板名：`overlay-hotkey` 载荷里的 `panel`。
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            ExtraPanel::Deck => "deck",
            ExtraPanel::Opp => "opp",
            ExtraPanel::Bg => "bg",
            ExtraPanel::Arena => "arena",
        }
    }

    /// 窗口 label：`panel-<name>`（capabilities 的 `panel-*` 与 `ipc::role_of` 都按它走）。
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            ExtraPanel::Deck => "panel-deck",
            ExtraPanel::Opp => "panel-opp",
            ExtraPanel::Bg => "panel-bg",
            ExtraPanel::Arena => "panel-arena",
        }
    }

    /// URL query，只放行登记过的面板名。
    #[must_use]
    pub fn search(self) -> &'static str {
        match self {
            ExtraPanel::Deck => "panel=deck",
            ExtraPanel::Opp => "panel=opp",
            ExtraPanel::Bg => "panel=bg",
            ExtraPanel::Arena => "panel=arena",
        }
    }

    /// 独立面板窗标题的文案键。
    #[must_use]
    pub fn title_key(self) -> &'static str {
        match self {
            ExtraPanel::Deck => "win.extraDeckTitle",
            ExtraPanel::Opp => "win.extraOppTitle",
            ExtraPanel::Bg => "win.extraBgTitle",
            ExtraPanel::Arena => "win.extraArenaTitle",
        }
    }

    /// 字典缺 [`Self::title_key`] 时的窗口标题。
    #[must_use]
    pub fn title_fallback(self) -> &'static str {
        match self {
            ExtraPanel::Deck => "HearthMate — Deck",
            ExtraPanel::Opp => "HearthMate — Opponent",
            ExtraPanel::Bg => "HearthMate — Battlegrounds",
            ExtraPanel::Arena => "HearthMate — Arena",
        }
    }

    /// 面板窗位置 / 尺寸在 settings.json 里的键名（camelCase）。
    #[must_use]
    pub fn bounds_setting_key(self) -> &'static str {
        match self {
            ExtraPanel::Deck => "extraWinDeckBounds",
            ExtraPanel::Opp => "extraWinOppBounds",
            ExtraPanel::Bg => "extraWinBgBounds",
            ExtraPanel::Arena => "extraWinArenaBounds",
        }
    }

    /// 双屏独立面板相对主屏中心的横向偏移。
    #[must_use]
    pub fn offset_x(self) -> f64 {
        match self {
            ExtraPanel::Deck => -170.0,
            ExtraPanel::Opp => 170.0,
            ExtraPanel::Bg => -340.0,
            ExtraPanel::Arena => 340.0,
        }
    }
}

/// 独立面板窗显隐的输入。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExtraPanelShowInput {
    /// 全屏层该不该显示（[`overlay_should_show`] 的结论）
    pub overlay_show: bool,
    /// 本局（或刚结束的那局）是战棋
    pub battlegrounds: bool,
    /// 竞技场选秀进行中（[`overlay_scene_flags`] 的第二项）
    pub arena_drafting: bool,
    /// 炉石在后台时收起双方构筑追踪器独立窗（Deck / Opp）
    pub trackers_in_background: bool,
}

/// 某一扇独立面板窗该不该显示。
///
/// 全屏层该显示是前提；再按面板所属模式分：选秀期只出竞技场窗，战棋局只出战棋窗，其余
/// （构筑 / 竞技场对局、预览）只出卡组与对手两扇。旧口径四扇窗同一个结论：构筑局里战棋 /
/// 竞技场两扇只剩实心底色、无边框无拖动区，叠在主屏中央拖不走也关不掉（关掉走丢窗补建）。
#[must_use]
pub fn extra_panel_should_show(panel: ExtraPanel, i: &ExtraPanelShowInput) -> bool {
    if !i.overlay_show {
        return false;
    }
    match panel {
        ExtraPanel::Arena => i.arena_drafting,
        _ if i.arena_drafting => false,
        ExtraPanel::Bg => i.battlegrounds,
        ExtraPanel::Deck | ExtraPanel::Opp => !i.battlegrounds && !i.trackers_in_background,
    }
}

/* ───────────────────────────── 热键组 ───────────────────────────── */

/// 宿主 → 悬浮层的热键事件通道。
pub const OVERLAY_HOTKEY_CHANNEL: &str = hm_contract::ipc::events::OVERLAY_HOTKEY;

/// 一个悬浮层热键（宿主侧，推送时经 [`OverlayHotkey::payload`] 转成契约载荷）：
/// `panel` 只在 `toggle-panel` 时给。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverlayHotkey {
    pub action: OverlayHotkeyAction,
    pub panel: Option<ExtraPanel>,
}

impl OverlayHotkey {
    /// `overlay-hotkey` 事件载荷：面板转成 [`ExtraPanel::name`]。
    #[must_use]
    pub fn payload(self) -> OverlayHotkeyPayload {
        OverlayHotkeyPayload {
            action: self.action,
            panel: self.panel.map(|p| p.name().to_owned()),
        }
    }
}

/// 热键设置键 → 动作。
///
/// `toggle-lock` 与 `next-deck` 的**权威动作在宿主**（改设置 / 换卡组），
/// 推送只是让悬浮层能就地给一句反馈；`toggle-panel` 纯粹是渲染层的显隐，宿主只转发。
pub const OVERLAY_HOTKEY_BINDINGS: [(&str, OverlayHotkey); 6] = [
    (
        "hotkeyToggleLock",
        OverlayHotkey {
            action: OverlayHotkeyAction::ToggleLock,
            panel: None,
        },
    ),
    (
        "hotkeyPanelDeck",
        OverlayHotkey {
            action: OverlayHotkeyAction::TogglePanel,
            panel: Some(ExtraPanel::Deck),
        },
    ),
    (
        "hotkeyPanelOpp",
        OverlayHotkey {
            action: OverlayHotkeyAction::TogglePanel,
            panel: Some(ExtraPanel::Opp),
        },
    ),
    (
        "hotkeyPanelBg",
        OverlayHotkey {
            action: OverlayHotkeyAction::TogglePanel,
            panel: Some(ExtraPanel::Bg),
        },
    ),
    (
        "hotkeyPanelArena",
        OverlayHotkey {
            action: OverlayHotkeyAction::TogglePanel,
            panel: Some(ExtraPanel::Arena),
        },
    ),
    (
        "hotkeyNextDeck",
        OverlayHotkey {
            action: OverlayHotkeyAction::NextDeck,
            panel: None,
        },
    ),
];

/// 加速键归一：去首尾空白，空白串 = 未配置。
///
/// 口径单源在 [`hm_contract::hotkey::normalize_accel`]：设置页捕获器
/// （`hm-ui`）、设置净化与注册前（`hotkeys::parse_accelerator`）共用这一份。
#[must_use]
pub fn normalize_hotkey_accel(raw: &str) -> String {
    hm_contract::hotkey::normalize_accel(raw)
}
