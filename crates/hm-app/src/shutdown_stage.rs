//! 退出清理的步骤号（wp18 S-1）：`app::shutdown_steps` 每步开始前记在 `context::RuntimeFlags` 上，
//! 重启看门狗（`restart_guard`）读它判断清理停在哪一步。单独成叶子模块，免得 `context` 为了一个枚举
//! 依赖 `restart_guard`（后者要读 `context`、被 `windows` 调用，会把 hm-app 的模块环拉大）。

/// 退出清理走到哪一步（`app::shutdown_steps` 每步开始前记一次）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ShutdownStage {
    /// 还没进退出清理（事件循环没处理到退出请求）
    NotStarted = 0,
    /// 置退出中、设置与几何落盘、排空落库链、存储检查点
    Checkpoint = 1,
    Integrations = 2,
    Panels = 3,
    Hotkeys = 4,
    Tray = 5,
    CloseLogger = 6,
    /// 清理全部完成（其后是 Tauri 自己的 `RunEvent::Exit` 收尾与拉起新进程）
    Done = 7,
}

impl ShutdownStage {
    /// 日志里的步骤名。
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::NotStarted => "未开始",
            Self::Checkpoint => "检查点落盘",
            Self::Integrations => "集成停机",
            Self::Panels => "面板几何与销毁",
            Self::Hotkeys => "热键注销",
            Self::Tray => "托盘销毁",
            Self::CloseLogger => "关日志",
            Self::Done => "清理完成",
        }
    }

    /// [`crate::context::RuntimeFlags`] 里存的原始值 → 步骤（越界按「清理完成」）。
    #[must_use]
    pub const fn from_u8(raw: u8) -> Self {
        match raw {
            0 => Self::NotStarted,
            1 => Self::Checkpoint,
            2 => Self::Integrations,
            3 => Self::Panels,
            4 => Self::Hotkeys,
            5 => Self::Tray,
            6 => Self::CloseLogger,
            _ => Self::Done,
        }
    }
}
