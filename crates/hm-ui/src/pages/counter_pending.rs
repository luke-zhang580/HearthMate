//! 计数器表「待确认写入层」的窗口级存储（IR-E-22 / R-16；NEW-w2-status-05）。
//!
//! TS 是 `settingsCounters.ts` 的模块级 `pendingCounterModes`（整窗口一份）：设置页计数器下拉 change 先记进这一层再
//! `set-setting { counterModes }`，表上的当前值与小节「已改动 n 项」= 落盘 ⊕ 这一层；界面模式切换（设置页开关、首启
//! 第 5 步，`appSettings.uiModePatch` → `counterModeValue`）的计数器补丁也以「落盘 ⊕ 这一层」为底。WASM 起这份补丁
//! 由宿主 `set-ui-mode` 在设置串行闸下拼，这一层随请求的 `pendingCounterModes` 带过去——否则「改一格计数器、紧接着切
//! 模式」而两条命令体执行顺序颠倒时，切模式读到旧表、按更晚的到达序整表写下，刚改的那一格被冲回旧值（验收 R7-2）。
//!
//! 规则（哪一格算待确认、何时撤层、整表怎么拼）全在 `hm_contract::counters_ui::PendingCounterModes`；这里只放整窗口
//! 一份的存储（`thread_local` 里的 `ArcRwSignal`：不挂页面 Owner，切页不丢，与 TS 模块级变量同寿命）与 `set-ui-mode`
//! 入参的拼法。
//!
//! 对外接口（批 3 设置页读写同一份，不另建）：
//! - [`pending_counters`]：响应式句柄。下拉 change → `.update(|p| p.set(id, side, vis))`，提交的整表
//!   `.with_untracked(|p| p.merged(&saved))`；提交失败 → `.update(|p| p.clear(id, side))`；计数器表
//!   `.with(|p| counter_table(&saved, mode, p))`（订阅：改一格标题立刻跟着变）；新帧到达 → [`reconcile`]。
//! - [`ui_mode_request`]：`set-ui-mode` 的入参（先按帧里的落盘值撤掉已追平的格，再带上剩下的）。

use hm_contract::counters_ui::PendingCounterModes;
use hm_contract::ipc::{SetUiModeRequest, UiModeSource};
use hm_contract::types::{CounterModes, UiMode};
use leptos::prelude::*;

thread_local! {
    static PENDING: ArcRwSignal<PendingCounterModes> = ArcRwSignal::new(PendingCounterModes::default());
}

/// 整窗口一份的待确认层（响应式句柄，克隆即同一份）。
pub(crate) fn pending_counters() -> ArcRwSignal<PendingCounterModes> {
    PENDING.with(ArcRwSignal::clone)
}

/// 新帧到达：落盘已追平的格撤掉（TS `syncCounterModesUi`）；真有格被撤掉才通知订阅方。
pub(crate) fn reconcile(saved: &CounterModes) {
    pending_counters().maybe_update(|p| {
        let before = p.overrides().len();
        p.reconcile(saved);
        p.overrides().len() != before
    });
}

/// `set-ui-mode` 的入参（纯函数）：待确认层按插入序原样带上，宿主以「落盘 ⊕ 这一层」为底拼计数器补丁（同一格以
/// 最后一次为准，TS `Map.set`）。
fn request_of(
    mode: UiMode,
    source: UiModeSource,
    preview_done: Option<bool>,
    pending: &PendingCounterModes,
) -> SetUiModeRequest {
    SetUiModeRequest {
        mode,
        source,
        preview_done,
        pending_counter_modes: pending.overrides().to_vec(),
    }
}

/// 本窗口此刻的 `set-ui-mode` 入参：`saved` = 帧里的落盘计数器表（首帧前 `None`，不撤层）。
/// `preview_done` 只有首启第 5 步带（本会话已发出、未回流的第 4 步落盘，TS `markedPreview`），设置页传 `None`。
pub(crate) fn ui_mode_request(
    mode: UiMode,
    source: UiModeSource,
    preview_done: Option<bool>,
    saved: Option<&CounterModes>,
) -> SetUiModeRequest {
    if let Some(saved) = saved {
        reconcile(saved);
    }
    pending_counters().with_untracked(|p| request_of(mode, source, preview_done, p))
}

#[cfg(test)]
mod tests {
    use hm_contract::ipc::CounterSide;
    use hm_contract::types::{CounterSideModes, CounterVis, SpecialCounterId};
    use serde_json::json;

    use super::*;

    /// 首启第 5 步（statusR5Dom「IR-E-06」）：没开过预览时 `previewDone: false`、待确认层为空——宿主据此只点亮第 5 步；
    /// 本会话已发出第 4 步落盘（IR2-G-01 之后）时 `previewDone: true`。线上形状与宿主 `parse_set_ui_mode` 同口径。
    #[test]
    fn onboarding_request_carries_the_preview_mark() {
        let empty = PendingCounterModes::default();
        let req = request_of(
            UiMode::Normal,
            UiModeSource::Onboarding,
            Some(false),
            &empty,
        );
        assert_eq!(
            serde_json::to_value(&req).unwrap(),
            json!({
                "mode": "normal",
                "source": "onboarding",
                "previewDone": false,
                "pendingCounterModes": []
            })
        );
        let req = request_of(UiMode::Expert, UiModeSource::Onboarding, Some(true), &empty);
        assert_eq!(req.preview_done, Some(true));
    }

    /// IR-E-22（settingsR5Dom「连续改两格不互相冲掉」的模式切换版）：设置页改了两格、`set-setting` 还没回流时切模式，
    /// 请求带上这两格（插入序，同一格再改原位覆盖）；落盘追平的格撤掉后不再带；设置页不带 `previewDone`。
    #[test]
    fn settings_request_carries_unconfirmed_counter_cells() {
        let mut pending = PendingCounterModes::default();
        pending.set(
            SpecialCounterId::Fatigue,
            CounterSide::Mine,
            CounterVis::Always,
        );
        pending.set(SpecialCounterId::Drawn, CounterSide::Opp, CounterVis::Never);
        pending.set(
            SpecialCounterId::Fatigue,
            CounterSide::Mine,
            CounterVis::Never,
        );
        let req = request_of(UiMode::Expert, UiModeSource::Settings, None, &pending);
        assert_eq!(
            serde_json::to_value(&req).unwrap(),
            json!({
                "mode": "expert",
                "source": "settings",
                "pendingCounterModes": [
                    { "id": "fatigue", "side": "mine", "vis": "never" },
                    { "id": "drawn", "side": "opp", "vis": "never" }
                ]
            })
        );
        // 宿主回流：fatigue 我方已落盘为 never → 撤掉；drawn 对手还没追平 → 留着
        let saved: CounterModes = [(
            SpecialCounterId::Fatigue,
            CounterSideModes {
                mine: CounterVis::Never,
                opp: CounterVis::Auto,
            },
        )]
        .into_iter()
        .collect();
        pending.reconcile(&saved);
        let req = request_of(UiMode::Normal, UiModeSource::Settings, None, &pending);
        assert_eq!(req.pending_counter_modes.len(), 1);
        assert_eq!(req.pending_counter_modes[0].id, SpecialCounterId::Drawn);
    }
}
