//! `set-ui-mode`：普通 / 专家模式的调用处、计数器档位覆盖、请求与回包。

use super::*;

/* ───────────── `set-ui-mode`（普通 / 专家模式的宿主原子写） ───────────── */
//
// 宿主在设置串行闸下读当前值、构造补丁并按到达顺序写入。
// 专家模式开启全部模块，将计数器 auto 提升为 always，保留手调的 never；普通模式关闭
// NORMAL_MODULE_OFF 四项、计数器全 auto、showSession 不动。改动键的旧值进入 mode 恢复快照。

/// `set-ui-mode` 的调用处：两处写的键不同。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UiModeSource {
    /// 首启第 5 步：写 `uiMode` + `onboardingStep`（点亮第 5 步那一位）；引导未完成时才连带改模块开关与计数器表
    Onboarding,
    /// 设置页模式开关：每次都写 `uiMode` + 模块开关 + 计数器表，不碰 `onboardingStep`
    #[default]
    Settings,
}

/// 渲染层计数器表中的一格待确认写入：用户已修改，但 `set-setting` 尚未回流。宿主以「落盘值 ⊕ 这一层」为底算专家补丁。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CounterModeOverride {
    pub id: crate::types::SpecialCounterId,
    pub side: CounterSide,
    pub vis: crate::types::CounterVis,
}

ipc_contract! {
    /// `set-ui-mode` 的入参（通道入参名 `payload`）。
    pub struct SetUiModeRequest {
        pub mode: crate::types::UiMode,
        pub source: UiModeSource,
        /// 渲染层本会话已发出、尚未回流的「第 4 步预览完成」写入；只在 `onboarding` 时读
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub preview_done: Option<bool>,
        /// 计数器表的待确认写入层；缺省为空
        #[serde(default)]
        pub pending_counter_modes: Vec<CounterModeOverride>,
    }
}

ipc_contract! {
    /// `set-ui-mode` 的成功回包；失败走信封 `{ ok: false, error }`（`invalid` / `write` / `forbidden`）。
    pub struct SetUiModeReply {
        pub ok: bool,
        /// 「恢复上次设置」快照超过 16 KB、这次没存（渲染层据此提示 `toast.snapshotTooLarge`）
        pub snapshot_skipped: bool,
        /// 设置已落盘、但没生效的副作用名（同 `IpcApplied.applyErrors`）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub apply_errors: Option<Vec<String>>,
    }
}
