//! 首启引导的宿主 VM 与「普通 / 专家」模式补丁（WASM 重写批 2；台账 `ir2/raw/C.md` §1.1 M-02）。
//!
//! # 首启五步（`StatusVM.onboarding`）
//!
//! [`onboarding_vm`] 逐条对照 `app.ts` 的 `onboardStepModels`（:1035-1124）：每步的完成 / 出错 / 进行中判定、
//! `.state` 文案与按钮都由宿主给。第 4 步「预览」的完成条件有一半是渲染层的会话记忆（「本会话看见预览开过、
//! 现在关了」，TS `previewOpenSeen`）——宿主看不见窗口里发生过什么，这一半仍由渲染层判断并写
//! `{ onboardingStep: previewStepValue }`；落盘的位与「正在对局」由宿主判（[`OnboardingVM::preview_mark_due`]）。
//!
//! # 模式补丁（`set-ui-mode`）
//!
//! [`ui_mode_show_patch`] / [`ui_mode_counter_modes`] 是 `src/shared/uiMode.ts` 的 `uiModeShowPatch` /
//! `uiModeCounterModes` 的平移；[`ui_mode_plan`] 在设置串行闸下（`ipc::core::write_ui_mode`）读当前值拼出整份补丁，
//! 两个调用处的差别照 TS：
//!
//! | 调用处 | 写的键 | TS 出处 |
//! | --- | --- | --- |
//! | 首启第 5 步（`onboarding`） | `uiMode` + `onboardingStep`（点亮第 5 步那一位）；**引导未完成时**连带模块开关 + 计数器表 + `mode` 快照 | `app.ts:938-972` `applyUiMode` |
//! | 设置页开关（`settings`） | `uiMode` + 模块开关 + 计数器表 + `mode` 快照（含 `uiMode` 旧值），不碰 `onboardingStep` | `appSettings.ts:2615-2633` `uiModePatch` / `writeUiMode` |
//!
//! IR2-G-03（用户裁决 09-24）：切专家**一键开启**全部模块、计数器 `auto` 抬成 `always`（手调的 `never` 保留）；
//! 切普通回到 `NORMAL_MODULE_OFF` 四项关、计数器全 `auto`、`showSession` 不动。IR-E-22：计数器以「落盘值 ⊕
//! 渲染层待确认写入层」为底（请求里的 `pendingCounterModes`）。出厂设置必须等于普通模式补丁（2026-09-15 裁决 U1，
//! `tests::defaults_equal_the_normal_ui_mode_patch` 锁住）。

use hm_core::counters::sanitize_counter_modes;
use hm_core::ipc::{CounterSide, SetUiModeRequest, UiModeSource};
use hm_core::prev_settings::{compose_snapshot, SettingsSnapshotKind, PREV_SETTINGS_SNAPSHOT_KEY};
use hm_core::types::{
    default_counter_modes, CardsDbStatus, CounterVis, OnboardStepVM, OnboardToggleVM, OnboardingVM,
    SpecialCounterId, StatusActionKind, StatusActionVM, UiMode, UiText,
};
use serde_json::{Map, Value};

use crate::status::{flag_on, text_on, StatusInput};
use crate::status_page::{
    cards_downloading_text, hs_path_act, hs_path_missing_text, user_err_toast, StatusPageSettings,
};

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

/// 模式 → `show*` 补丁（`uiModeShowPatch`，`uiMode.ts:68-77`）：专家 12 键全开；普通四项关、其余七项开、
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

/// 计数器在该侧是否可设置（`counterSideAvailable`）与模式 → `counterModes` 全表（`uiModeCounterModes`）：口径单源在
/// `hm_contract::counters_ui`（M-08 ①，WASM 批 3 下沉）——设置页计数器表（`hm-ui` 直接调）与这里的 `set-ui-mode`
/// 补丁是同一份代码，不再各写一遍。旧路径 `hm_app::onboarding::{counter_side_available, ui_mode_counter_modes}` 照旧可用。
pub use hm_core::counters_ui::{counter_side_available, ui_mode_counter_modes};

/* ───────────────────────────── onboardingStep 的位编码（IR-E-06） ───────────────────────────── */

/// 只完成预览（旧值原义）。
const STEP_PREVIEW_ONLY: i64 = 4;
/// 只选了档。
const STEP_MODE_ONLY: i64 = 3;
/// 两步都完成（旧数据里的 5 一律按两步都完成读，R2）。
const STEP_BOTH: i64 = 5;

/// `onboardingStep` 里记的两件互相独立的事（`app.ts:917-932` 的 `onboardFlags` / `onboardStepValue`）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OnboardFlags {
    /// 第 4 步「悬浮层预览」已完成
    pub preview: bool,
    /// 第 5 步「选档」已完成
    pub mode: bool,
}

/// `onboardFlags(step)`。
#[must_use]
pub fn onboard_flags(step: i64) -> OnboardFlags {
    OnboardFlags {
        preview: step == STEP_PREVIEW_ONLY || step == STEP_BOTH,
        mode: step == STEP_MODE_ONLY || step == STEP_BOTH,
    }
}

/// `onboardStepValue(flags)`。
#[must_use]
pub fn onboard_step_value(flags: OnboardFlags) -> i64 {
    match (flags.preview, flags.mode) {
        (true, true) => STEP_BOTH,
        (true, false) => STEP_PREVIEW_ONLY,
        (false, true) => STEP_MODE_ONLY,
        (false, false) => 0,
    }
}

/* ───────────────────────────── 首启五步（`onboardStepModels`） ───────────────────────────── */

fn step(
    done: bool,
    err: bool,
    loading: bool,
    text: UiText,
    action: Option<StatusActionVM>,
) -> OnboardStepVM {
    OnboardStepVM {
        done,
        err,
        loading,
        text,
        action,
    }
}

fn step_action(kind: StatusActionKind, label_key: &str, anchor: Option<&str>) -> StatusActionVM {
    StatusActionVM {
        kind,
        label_key: label_key.to_string(),
        anchor: anchor.map(str::to_string),
        message_key: None,
    }
}

/// 第 1 步：安装目录（`app.ts:1045-1057`，IR-H2-08 / IR2-G-11；U11 起没找到时也给就地选目录）。
fn hs_path_step(input: &StatusInput<'_>, s: &StatusPageSettings) -> OnboardStepVM {
    let hs = input.hs;
    let ok = text_on(hs.hs_path.as_deref());
    let rejected = crate::status::hs_path_rejected(hs);
    let (text, action) = if ok {
        (UiText::raw(hs.hs_path.as_deref().unwrap_or("")), None)
    } else if rejected {
        // 手填的目录被拒：说原因并给「重新选择」，不再叫人再去指定一次
        (hs_path_missing_text(hs, s), Some(hs_path_act(hs)))
    } else {
        // 只是没找到时说这一步要做什么，不复述下方状态行的「未找到」；「手动指定」就地弹选目录框
        // （和被拒时同一动作），不再深链去设置页安装目录行——首启里跳走还得再找回来（U11）
        (
            UiText::key("onboard.hint.hsPath"),
            Some(step_action(
                StatusActionKind::RepickHsPath,
                "onboard.act.manualPath",
                None,
            )),
        )
    };
    step(ok, !ok, false, text, action)
}

/// 第 2 步：日志配置（`app.ts:1058-1074`，F2-01）。
fn log_config_step(input: &StatusInput<'_>) -> OnboardStepVM {
    let hs = input.hs;
    let err = hs.log_config_error.as_deref().filter(|e| !e.is_empty());
    let changed = flag_on(hs.log_config_changed);
    let silent = err.is_none() && !changed && flag_on(hs.logs_silent);
    let text = match err {
        Some(e) => UiText::with_vars("logConfig.error", [("err", user_err_toast(e))]),
        None if changed => UiText::key("onboard.hint.logConfigChanged"),
        None if silent => UiText::key("logConfig.silent"),
        None => UiText::key("logConfig.ok"),
    };
    // 先看「需要重启」再看「写失败」（TS 同序：两者同时成立时按钮是「我已重启」）
    let action = if changed {
        Some(step_action(
            StatusActionKind::Recheck,
            "onboard.act.restarted",
            None,
        ))
    } else if err.is_some() {
        Some(step_action(StatusActionKind::Recheck, "act.retry", None))
    } else {
        None
    };
    step(
        err.is_none() && !changed && !silent,
        err.is_some(),
        false,
        text,
        action,
    )
}

/// 第 3 步：卡牌数据（`app.ts:1075-1089`，IR2-G-11）。
fn cards_step(input: &StatusInput<'_>) -> OnboardStepVM {
    let db = input.cards_db;
    let text = match db.status {
        CardsDbStatus::Ready => UiText::with_vars(
            "cards.ready",
            [
                ("count", UiText::raw(db.count.to_string())),
                ("locale", UiText::raw(db.locale.as_str())),
            ],
        ),
        CardsDbStatus::Downloading => cards_downloading_text(db),
        CardsDbStatus::Error => UiText::with_vars(
            "cards.error",
            [("err", user_err_toast(db.error.as_deref().unwrap_or("?")))],
        ),
        // 尚未开始：说这一步会做什么，不复述下方状态行的「尚未加载」
        CardsDbStatus::Idle => UiText::key("onboard.hint.cards"),
    };
    let action = (db.status == CardsDbStatus::Error)
        .then(|| step_action(StatusActionKind::RefreshCards, "act.retry", None));
    step(
        db.status == CardsDbStatus::Ready,
        db.status == CardsDbStatus::Error,
        db.status == CardsDbStatus::Downloading,
        text,
        action,
    )
}

/// 第 4 步：悬浮层预览（`app.ts:1090-1112` + `previewStepDone` :1025-1032，IR-E-06 / IR2-G-01 / IR2-G-12）。
/// 宿主侧的完成条件：落盘的预览位，或正在对局（「开过又关掉」的会话记忆在渲染层，见模块头）。
fn preview_step(
    input: &StatusInput<'_>,
    s: &StatusPageSettings,
    flags: OnboardFlags,
) -> OnboardStepVM {
    let done = flags.preview || input.game.in_game;
    let enabled = input.flags.overlay_enabled;
    let text = UiText::key(if !enabled {
        "onboard.hint.previewDisabled"
    } else if s.overlay_preview {
        "onboard.hint.previewOn"
    } else {
        "onboard.hint.preview"
    });
    // 按钮文案随预览开关切换、与点击动作一致；总开关关着时「启用并预览」
    let action = (!done).then(|| {
        step_action(
            StatusActionKind::TogglePreview,
            if !enabled {
                "onboard.act.previewEnable"
            } else if s.overlay_preview {
                "onboard.act.previewClose"
            } else {
                "onboard.act.preview"
            },
            None,
        )
    });
    step(done, false, false, text, action)
}

/// 第 5 步：选档（`app.ts:1113-1122`，IR2-G-11：没选之前不写出厂的「普通」）。
fn ui_mode_step(s: &StatusPageSettings, flags: OnboardFlags) -> OnboardStepVM {
    let text = if flags.mode {
        UiText::key(match s.ui_mode {
            UiMode::Normal => "onboard.uiMode.normal",
            UiMode::Expert => "onboard.uiMode.expert",
        })
    } else {
        UiText::key("onboard.hint.uiModePick")
    };
    step(flags.mode, false, false, text, None)
}

/// 卡片底部的就地开关（外审 U4，用户裁定 10-09：首启**在引导中提示**内存读取与云统计）：照实显示设置当前值，
/// 渲染层切换时经 `set-setting` 写 [`OnboardToggleVM::patch`]。**不改默认值**——新装与老用户的出厂值都不动，
/// 跳过引导也不另弹窗（状态页的相关行照旧）。云统计只从 Firestone 下载公开统计（`hm-data` 的 `cloud/*` 只有
/// GET 静态文件），文案照此写、不夸大。
fn onboard_toggles(input: &StatusInput<'_>) -> Vec<OnboardToggleVM> {
    let toggle = |key: &str, id: &str, label: &str, hint: &str, on: bool| OnboardToggleVM {
        key: key.to_string(),
        id: id.to_string(),
        label_key: label.to_string(),
        hint_key: hint.to_string(),
        on,
    };
    vec![
        toggle(
            "memoryReaderEnabled",
            "onboard-memory-reader",
            "onboard.privacy.memory",
            "onboard.privacy.memoryHint",
            input.flags.memory_reader_enabled,
        ),
        toggle(
            "cloudStatsEnabled",
            "onboard-cloud-stats",
            "onboard.privacy.cloud",
            "onboard.privacy.cloudHint",
            input.flags.cloud_stats_enabled,
        ),
    ]
}

/// 首启引导卡（`StatusVM.onboarding`）。
#[must_use]
pub fn onboarding_vm(input: &StatusInput<'_>, s: &StatusPageSettings) -> OnboardingVM {
    let flags = onboard_flags(s.onboarding_step);
    let steps = vec![
        hs_path_step(input, s),
        log_config_step(input),
        cards_step(input),
        preview_step(input, s, flags),
        ui_mode_step(s, flags),
    ];
    let ready = steps.iter().filter(|st| st.done).fold(0, |n, _| n + 1);
    OnboardingVM {
        active: !s.onboarding_done,
        all_done: steps.iter().all(|st| st.done),
        steps,
        ready,
        // 第 5 步分段：本步没做之前两项都不选中（IR2-G-11，`syncUiModeSeg` :982-987）
        ui_mode_pick: flags.mode.then_some(s.ui_mode),
        preview_mark_due: !s.onboarding_done && !flags.preview && input.game.in_game,
        preview_step_value: onboard_step_value(OnboardFlags {
            preview: true,
            mode: flags.mode,
        }),
        toggles: onboard_toggles(input),
    }
}

/* ───────────────────────────── 「恢复上次设置」快照槽位（`appSettings.ts:1224-1290`） ───────────────────────────── */

/// `composeSnapshot(prev, 'mode', body)`：换掉 `mode` 一类、`skin` 原样保留；合起来超限先舍掉另一类，
/// 这一类自己都放不下回 `None`（不写半截）。上限与宿主净化同一个值（UTF-8 字节，IR-G1c-09）。槽位格式与读写的
/// 口径单源在 `hm_contract::prev_settings`（M-08 ③：`restore-prev-settings` 与设置页读同一份）。
fn compose_mode_snapshot(prev_raw: &str, body: Map<String, Value>) -> Option<String> {
    compose_snapshot(
        prev_raw,
        SettingsSnapshotKind::Mode,
        body,
        crate::settings::setting_json_max_bytes(PREV_SETTINGS_SNAPSHOT_KEY),
    )
}

/* ───────────────────────────── set-ui-mode 的补丁 ───────────────────────────── */

/// `set-ui-mode` 的入参（通道入参 `payload`）；形状不对回 `None`（命令体回 `invalid`）。
#[must_use]
pub fn parse_set_ui_mode(payload: Option<&Value>) -> Option<SetUiModeRequest> {
    serde_json::from_value(payload?.clone()).ok()
}

/// [`ui_mode_plan`] 的结论：要写的补丁（未净化）与「快照放不下、这次没存」。
#[derive(Debug, Clone, PartialEq)]
pub struct UiModePlan {
    pub patch: Map<String, Value>,
    pub snapshot_skipped: bool,
}

fn ui_mode_name(mode: UiMode) -> &'static str {
    match mode {
        UiMode::Normal => "normal",
        UiMode::Expert => "expert",
    }
}

/// 按当前设置（`SettingsStore::raw`，含默认值）拼 `set-ui-mode` 的整份补丁。调用方持设置串行闸。
#[must_use]
pub fn ui_mode_plan(current: &Map<String, Value>, req: &SetUiModeRequest) -> UiModePlan {
    let flag = |key: &str| current.get(key).and_then(Value::as_bool).unwrap_or(false);
    let mut patch = Map::new();
    patch.insert("uiMode".to_string(), Value::from(ui_mode_name(req.mode)));
    if req.source == UiModeSource::Onboarding {
        // 只点亮第 5 步；第 4 步照旧由它自己的条件决定（IR-E-06），渲染层在途的预览写入一并带上
        let step = current
            .get("onboardingStep")
            .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
            .unwrap_or(0);
        let value = onboard_step_value(OnboardFlags {
            preview: onboard_flags(step).preview || req.preview_done == Some(true),
            mode: true,
        });
        patch.insert("onboardingStep".to_string(), Value::from(value));
    }
    // 设置页每次都改模块；首启只在引导未完成时改（`app.ts:949`）
    let apply_modules = match req.source {
        UiModeSource::Settings => true,
        UiModeSource::Onboarding => !flag("onboardingDone"),
    };
    if !apply_modules {
        return UiModePlan {
            patch,
            snapshot_skipped: false,
        };
    }
    let mut changes: Vec<(String, Value)> = ui_mode_show_patch(req.mode)
        .into_iter()
        .map(|(key, on)| (key.to_string(), Value::Bool(on)))
        .collect();
    let base =
        sanitize_counter_modes(current.get("counterModes")).unwrap_or_else(default_counter_modes);
    let read = |id: SpecialCounterId, side: CounterSide| {
        // 待确认层同一格写过多次时以最后一次为准（TS 是 Map.set）
        req.pending_counter_modes
            .iter()
            .rev()
            .find(|o| o.id == id && o.side == side)
            .map(|o| o.vis)
            .unwrap_or_else(|| {
                base.get(&id).map_or(CounterVis::Auto, |m| match side {
                    CounterSide::Mine => m.mine,
                    CounterSide::Opp => m.opp,
                })
            })
    };
    let modes = ui_mode_counter_modes(req.mode, read);
    changes.push((
        "counterModes".to_string(),
        serde_json::to_value(modes).unwrap_or(Value::Null),
    ));
    // 被改动键的旧值进 `mode` 快照：首启不含 `uiMode`（`app.ts:954-955`），设置页含（`snapshotOf(s, keys(patch))`）
    let mut body = Map::new();
    if req.source == UiModeSource::Settings {
        body.insert(
            "uiMode".to_string(),
            current.get("uiMode").cloned().unwrap_or(Value::Null),
        );
    }
    for (key, _) in &changes {
        body.insert(
            key.clone(),
            current.get(key).cloned().unwrap_or(Value::Null),
        );
    }
    for (key, value) in changes {
        patch.insert(key, value);
    }
    let prev = current
        .get("prevSettingsSnapshot")
        .and_then(Value::as_str)
        .unwrap_or("");
    let snapshot_skipped = match compose_mode_snapshot(prev, body) {
        Some(json) => {
            patch.insert("prevSettingsSnapshot".to_string(), Value::from(json));
            false
        }
        None => true,
    };
    UiModePlan {
        patch,
        snapshot_skipped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::StatusFlags;
    use crate::status_page::test_render::render;
    use hm_core::ipc::CounterModeOverride;
    use hm_core::types::{CardsDbVM, GameVM, HsVM, SPECIAL_COUNTER_IDS};
    use serde_json::json;

    fn healthy_hs() -> HsVM {
        HsVM {
            hs_path: Some("C:\\Hearthstone".into()),
            logs_dir: Some("C:\\Hearthstone\\Logs".into()),
            process_running: true,
            ..HsVM::default()
        }
    }

    fn ready_db() -> CardsDbVM {
        CardsDbVM {
            status: CardsDbStatus::Ready,
            locale: "zhCN".into(),
            count: 9000,
            ..CardsDbVM::default()
        }
    }

    fn pending(step: i64) -> StatusPageSettings {
        StatusPageSettings {
            onboarding_done: false,
            onboarding_step: step,
            show_session: true,
            ..StatusPageSettings::default()
        }
    }

    fn vm(
        hs: &HsVM,
        db: &CardsDbVM,
        game: &GameVM,
        flags: StatusFlags,
        s: &StatusPageSettings,
    ) -> OnboardingVM {
        onboarding_vm(
            &StatusInput {
                hs,
                cards_db: db,
                game,
                flags,
                cloud_degraded: false,
                archetypes_stale: false,
                archetypes_patch: None,
                has_arena_match: false,
            },
            s,
        )
    }

    fn overlay_on() -> StatusFlags {
        StatusFlags {
            overlay_enabled: true,
            ..StatusFlags::default()
        }
    }

    /// uiMode.test「uiModeShowPatch：专家全开、普通只关 NORMAL_MODULE_OFF 四项」+ showSession 不进普通补丁。
    #[test]
    fn ui_mode_show_patch_matches_ts() {
        let expert = ui_mode_show_patch(UiMode::Expert);
        assert_eq!(expert.len(), UI_MODE_SHOW_KEYS.len());
        assert_eq!(UI_MODE_SHOW_KEYS.len(), 12, "D-5 删 showBgSim：13 → 12");
        assert!(
            expert.iter().all(|(_, on)| *on),
            "IR2-G-03：专家一键开启全部模块"
        );
        let normal = ui_mode_show_patch(UiMode::Normal);
        let mut off: Vec<&str> = normal
            .iter()
            .filter(|(_, on)| !on)
            .map(|(k, _)| *k)
            .collect();
        off.sort_unstable();
        let mut want = NORMAL_MODULE_OFF.to_vec();
        want.sort_unstable();
        assert_eq!(off, want);
        assert!(
            !normal.iter().any(|(k, _)| *k == "showSession"),
            "普通模式不碰 showSession"
        );
        assert!(
            normal.iter().any(|(k, on)| *k == "showGrave" && *on),
            "墓地两档都开"
        );
        assert!(
            normal
                .iter()
                .any(|(k, on)| *k == "showOppHandMarkers" && *on),
            "对手手牌标记两档都开"
        );
    }

    /// uiMode.test「uiModeCounterModes：专家把 auto 抬成 always，但保留用户手调的 never」；对手侧不可得的恒 auto（C-22）。
    #[test]
    fn counter_modes_expert_keeps_never_and_lifts_auto() {
        let id = SPECIAL_COUNTER_IDS[0];
        let never = ui_mode_counter_modes(UiMode::Expert, |_, _| CounterVis::Never);
        assert_eq!(never[&id].mine, CounterVis::Never);
        let auto = ui_mode_counter_modes(UiMode::Expert, |_, _| CounterVis::Auto);
        assert_eq!(auto[&id].mine, CounterVis::Always);
        assert_eq!(
            ui_mode_counter_modes(UiMode::Normal, |_, _| CounterVis::Never)[&id].mine,
            CounterVis::Auto
        );
        assert_eq!(auto.len(), SPECIAL_COUNTER_IDS.len());
        for sole in [
            SpecialCounterId::Ceaseless,
            SpecialCounterId::Discovers,
            SpecialCounterId::DragonsInHand,
        ] {
            assert_eq!(auto[&sole].opp, CounterVis::Auto, "{sole:?} 对手侧不可得");
            assert_eq!(auto[&sole].mine, CounterVis::Always);
        }
        assert!(
            counter_side_available(SpecialCounterId::Drawn, CounterSide::Opp),
            "对手抽牌张数可得"
        );
    }

    /// 2026-09-15 裁决 U1：出厂设置就是普通模式那套模块开关（`defaultSettings` 与 `uiModeShowPatch('normal')` 逐键一致），
    /// 且出厂的 `show*` 布尔键恰好是 `UI_MODE_SHOW_KEYS`（同序）——新增模块漏登记就红。
    #[test]
    fn defaults_equal_the_normal_ui_mode_patch() {
        let defaults = crate::settings::default_settings_map();
        assert_eq!(defaults.get("uiMode"), Some(&json!("normal")));
        for (key, on) in ui_mode_show_patch(UiMode::Normal) {
            assert_eq!(
                defaults.get(key),
                Some(&json!(on)),
                "出厂 {key} 应与普通模式补丁一致"
            );
        }
        let show: Vec<&str> = defaults
            .iter()
            .filter(|(key, value)| key.starts_with("show") && value.is_boolean())
            .map(|(key, _)| key.as_str())
            .collect();
        assert_eq!(show, UI_MODE_SHOW_KEYS.to_vec());
    }

    /// `onboardFlags` / `onboardStepValue` 的位编码（IR-E-06）：4 = 只预览、3 = 只选档、5 = 都完成；旧数据的 5 按都完成读。
    #[test]
    fn onboarding_step_bits() {
        for (step, preview, mode) in [
            (0, false, false),
            (3, false, true),
            (4, true, false),
            (5, true, true),
            (1, false, false),
        ] {
            assert_eq!(
                onboard_flags(step),
                OnboardFlags { preview, mode },
                "step {step}"
            );
        }
        for step in [0, 3, 4, 5] {
            assert_eq!(onboard_step_value(onboard_flags(step)), step);
        }
    }

    /// statusR5Dom「IR-E-06：第 5 步直接选档不点亮第 4 步『预览』，五步不会因此全绿折叠」：宿主拼的 `onboardingStep`
    /// 只加选档那一位；回流后第 5 步绿、第 4 步仍待办；旧数据 4 / 5 照常读。
    #[test]
    fn onboarding_step_five_does_not_light_step_four() {
        let mut current = crate::settings::default_settings_map();
        current.insert("onboardingDone".into(), json!(false));
        current.insert("onboardingStep".into(), json!(0));
        let req = SetUiModeRequest {
            mode: UiMode::Normal,
            source: UiModeSource::Onboarding,
            ..SetUiModeRequest::default()
        };
        let plan = ui_mode_plan(&current, &req);
        assert_eq!(plan.patch["uiMode"], json!("normal"));
        assert_eq!(
            plan.patch["onboardingStep"],
            json!(3),
            "选档写成了「两步都完成」"
        );
        // 渲染层在途的「预览完成」一并带上（TS `markedPreview`）
        let with_preview = SetUiModeRequest {
            preview_done: Some(true),
            ..req.clone()
        };
        assert_eq!(
            ui_mode_plan(&current, &with_preview).patch["onboardingStep"],
            json!(5)
        );
        current.insert("onboardingStep".into(), json!(4));
        assert_eq!(
            ui_mode_plan(&current, &req).patch["onboardingStep"],
            json!(5)
        );
        let (hs, db, game) = (healthy_hs(), ready_db(), GameVM::default());
        let steps = |step: i64| vm(&hs, &db, &game, overlay_on(), &pending(step)).steps;
        let s3 = steps(3);
        assert!(s3[4].done && !s3[3].done, "第 5 步绿、第 4 步仍待办");
        let s4 = steps(4);
        assert!(s4[3].done && !s4[4].done, "只完成预览时第 5 步不该绿");
        let s5 = steps(5);
        assert!(s5[3].done && s5[4].done);
        let all = vm(&hs, &db, &game, overlay_on(), &pending(5));
        assert!(all.all_done);
        assert_eq!(all.ready, 5);
        assert_eq!(all.ui_mode_pick, Some(UiMode::Normal));
        assert_eq!(
            vm(&hs, &db, &game, overlay_on(), &pending(4)).ui_mode_pick,
            None,
            "IR2-G-11：没选过档两项都不选中"
        );
        assert_eq!(render(&s3[4].text), "onboard.uiMode.normal");
        assert_eq!(render(&s4[4].text), "onboard.hint.uiModePick");
    }

    /// statusR5Dom「IR2-G-01：第 4 步按钮文案随预览开关切换，与点击动作一致」+ IR2-G-12（总开关关着时「启用并预览」）；
    /// 正在对局算完成，并提示渲染层把预览位落盘。
    #[test]
    fn preview_step_labels_follow_the_toggle() {
        let (hs, db) = (healthy_hs(), ready_db());
        let game = GameVM::default();
        let step4 = |flags: StatusFlags, preview: bool| {
            let s = StatusPageSettings {
                overlay_preview: preview,
                ..pending(0)
            };
            vm(&hs, &db, &game, flags, &s).steps.swap_remove(3)
        };
        let off = step4(overlay_on(), false);
        assert!(!off.done);
        assert_eq!(render(&off.text), "onboard.hint.preview");
        let act = off.action.expect("未完成给按钮");
        assert_eq!(
            (act.kind, act.label_key.as_str()),
            (StatusActionKind::TogglePreview, "onboard.act.preview")
        );
        let on = step4(overlay_on(), true);
        assert_eq!(render(&on.text), "onboard.hint.previewOn");
        assert_eq!(
            on.action.expect("按钮").label_key,
            "onboard.act.previewClose"
        );
        let disabled = step4(StatusFlags::default(), true);
        assert_eq!(render(&disabled.text), "onboard.hint.previewDisabled");
        assert_eq!(
            disabled.action.expect("按钮").label_key,
            "onboard.act.previewEnable"
        );
        let in_game = GameVM {
            in_game: true,
            ..GameVM::default()
        };
        let playing = vm(&hs, &db, &in_game, overlay_on(), &pending(3));
        assert!(playing.steps[3].done && playing.steps[3].action.is_none());
        assert!(playing.preview_mark_due);
        assert_eq!(playing.preview_step_value, 5, "保留已选档那一位");
        assert_eq!(
            vm(&hs, &db, &game, overlay_on(), &pending(0)).preview_step_value,
            4
        );
    }

    /// statusR5Dom「IR-H2-08：首启第 1 步同口径」：被拒说原因 +「重新选择」；没找到给提示 +「手动指定」
    /// （U11：两者都是就地选目录的 `RepickHsPath`，不再深链设置页）。
    #[test]
    fn hs_path_step_states() {
        let (db, game) = (ready_db(), GameVM::default());
        let rejected = HsVM {
            hs_path: None,
            hs_path_rejected: Some("notHs".into()),
            ..healthy_hs()
        };
        let s = StatusPageSettings {
            hs_path: "D:\\Games\\Battle.net".into(),
            ..pending(0)
        };
        let step1 = vm(&rejected, &db, &game, overlay_on(), &s)
            .steps
            .swap_remove(0);
        assert!(step1.err && !step1.done);
        assert_eq!(
            render(&step1.text),
            "status.hsPathRejected.notHs|path=D:\\Games\\Battle.net"
        );
        assert_eq!(
            step1.action.expect("按钮").kind,
            StatusActionKind::RepickHsPath
        );
        let missing = HsVM {
            hs_path: None,
            ..healthy_hs()
        };
        let step1 = vm(&missing, &db, &game, overlay_on(), &pending(0))
            .steps
            .swap_remove(0);
        assert_eq!(render(&step1.text), "onboard.hint.hsPath");
        let act = step1.action.expect("按钮");
        assert_eq!(
            (act.kind, act.label_key.as_str(), act.anchor.as_deref()),
            (
                StatusActionKind::RepickHsPath,
                "onboard.act.manualPath",
                None
            ),
            "U11：没找到也就地弹选目录框，不深链设置页"
        );
        let ok = vm(&healthy_hs(), &db, &game, overlay_on(), &pending(0))
            .steps
            .swap_remove(0);
        assert!(ok.done && ok.action.is_none());
        assert_eq!(render(&ok.text), "C:\\Hearthstone");
    }

    /// 第 2 / 3 步：日志配置的四态与按钮、卡牌数据的四态（`app.ts:1058-1089`）。
    /// 外审 U4：引导里恒两个就地开关（内存读取、云统计，页面顺序），勾选照实读设置当前值；不计入五步。
    #[test]
    fn privacy_toggles_show_the_current_settings() {
        let (hs, db, game) = (healthy_hs(), ready_db(), GameVM::default());
        let ons = |ob: &OnboardingVM| {
            ob.toggles
                .iter()
                .map(|t| (t.key.clone(), t.on))
                .collect::<Vec<_>>()
        };
        let off = vm(&hs, &db, &game, StatusFlags::default(), &pending(0));
        assert_eq!(
            ons(&off),
            [
                ("memoryReaderEnabled".to_string(), false),
                ("cloudStatsEnabled".to_string(), false)
            ]
        );
        let ids: Vec<_> = off.toggles.iter().map(|t| t.id.clone()).collect();
        assert_eq!(ids, ["onboard-memory-reader", "onboard-cloud-stats"]);
        assert_eq!(off.steps.len(), 5, "开关不算一步");
        let memory_only = StatusFlags {
            memory_reader_enabled: true,
            ..StatusFlags::default()
        };
        let mixed = vm(&hs, &db, &game, memory_only, &pending(0));
        assert_eq!(
            ons(&mixed),
            [
                ("memoryReaderEnabled".to_string(), true),
                ("cloudStatsEnabled".to_string(), false)
            ]
        );
    }

    /// 外审 U4：新装默认值不变（两项都开）；引导里切换写 `{ <key>: on }`，走设置写入路径后设置值变了、
    /// 引导开关随之变，只动被切换的那一项，重读盘仍是新值。
    #[test]
    fn toggling_a_privacy_switch_writes_the_setting() {
        use crate::settings::{sanitize_settings_patch, FileSecretStore, SettingsStore};
        let dir = tempfile::tempdir().expect("临时目录");
        let open = || {
            SettingsStore::load(
                dir.path().join("settings.json"),
                Box::new(FileSecretStore::new(dir.path())),
                1_700_000_000_000,
            )
        };
        let (hs, db, game) = (healthy_hs(), ready_db(), GameVM::default());
        let toggles = |store: &SettingsStore| {
            vm(
                &hs,
                &db,
                &game,
                StatusFlags::from_settings(store),
                &StatusPageSettings::from_settings(store),
            )
            .toggles
        };
        let ons = |ts: &[OnboardToggleVM]| ts.iter().map(|t| t.on).collect::<Vec<_>>();
        let mut store = open();
        let fresh = toggles(&store);
        assert_eq!(
            ons(&fresh),
            [true, true],
            "新装默认值不变：内存读取与云统计都开"
        );
        let memory = fresh.first().expect("内存读取开关");
        assert_eq!(memory.patch(false), json!({ "memoryReaderEnabled": false }));
        store
            .set(&sanitize_settings_patch(&memory.patch(false)))
            .expect("写盘");
        assert!(!store.flag("memoryReaderEnabled"));
        let after = toggles(&store);
        assert_eq!(ons(&after), [false, true], "只动被切换的那一项");
        assert!(!open().flag("memoryReaderEnabled"), "已落盘");
        let cloud = after.get(1).expect("云统计开关");
        store
            .set(&sanitize_settings_patch(&cloud.patch(false)))
            .expect("写盘");
        store
            .set(&sanitize_settings_patch(&memory.patch(true)))
            .expect("写盘");
        assert_eq!(ons(&toggles(&store)), [true, false]);
        assert!(!store.flag("cloudStatsEnabled"));
    }

    #[test]
    fn log_config_and_cards_steps() {
        let game = GameVM::default();
        let db = ready_db();
        let step2 = |hs: HsVM| {
            vm(&hs, &db, &game, overlay_on(), &pending(0))
                .steps
                .swap_remove(1)
        };
        let err = step2(HsVM {
            log_config_error: Some("EPERM: operation not permitted".into()),
            ..healthy_hs()
        });
        assert!(err.err && !err.done);
        assert_eq!(render(&err.text), "logConfig.error|err=err.kind.perm");
        assert_eq!(err.action.expect("按钮").label_key, "act.retry");
        let weird = step2(HsVM {
            log_config_error: Some("weird failure at D:\\data\\log.config".into()),
            ..healthy_hs()
        });
        assert_eq!(
            render(&weird.text),
            "logConfig.error|err=err.kind.otherToast",
            "U12：引导步骤不说「悬停查看详情」"
        );
        let changed = step2(HsVM {
            log_config_changed: Some(true),
            ..healthy_hs()
        });
        assert_eq!(render(&changed.text), "onboard.hint.logConfigChanged");
        assert_eq!(
            changed.action.expect("按钮").label_key,
            "onboard.act.restarted"
        );
        let silent = step2(HsVM {
            logs_silent: Some(true),
            ..healthy_hs()
        });
        assert!(!silent.done && silent.action.is_none());
        assert_eq!(render(&silent.text), "logConfig.silent");
        assert!(step2(healthy_hs()).done);
        let hs = healthy_hs();
        let step3 = |db: CardsDbVM| {
            vm(&hs, &db, &game, overlay_on(), &pending(0))
                .steps
                .swap_remove(2)
        };
        let ready = step3(ready_db());
        assert!(ready.done);
        assert_eq!(render(&ready.text), "cards.ready|count=9000,locale=zhCN");
        let downloading = step3(CardsDbVM {
            status: CardsDbStatus::Downloading,
            ..CardsDbVM::default()
        });
        assert!(downloading.loading && !downloading.done);
        let failed = step3(CardsDbVM {
            status: CardsDbStatus::Error,
            ..CardsDbVM::default()
        });
        assert!(failed.err);
        assert_eq!(render(&failed.text), "cards.error|err=?");
        // U12：引导步骤没有悬停，认不出的系统错误串落 toast 口径「详情已记入日志」，不出现「（悬停查看详情）」
        let weird = step3(CardsDbVM {
            status: CardsDbStatus::Error,
            error: Some("EWEIRD: something".into()),
            ..CardsDbVM::default()
        });
        assert_eq!(render(&weird.text), "cards.error|err=err.kind.otherToast");
        assert_eq!(
            failed.action.expect("按钮").kind,
            StatusActionKind::RefreshCards
        );
        assert_eq!(
            render(&step3(CardsDbVM::default()).text),
            "onboard.hint.cards"
        );
    }

    /// 设置页开关（`writeUiMode`）：每次都改模块与计数器表，快照含 `uiMode` 旧值；首启在引导完成后只写档位与步骤位。
    #[test]
    fn settings_source_always_patches_modules_with_a_mode_snapshot() {
        let current = crate::settings::default_settings_map();
        let req = SetUiModeRequest {
            mode: UiMode::Expert,
            source: UiModeSource::Settings,
            ..SetUiModeRequest::default()
        };
        let plan = ui_mode_plan(&current, &req);
        assert!(!plan.snapshot_skipped);
        for key in UI_MODE_SHOW_KEYS {
            assert_eq!(plan.patch[key], json!(true), "{key}");
        }
        assert_eq!(
            plan.patch["counterModes"]["fatigue"],
            json!({ "mine": "always", "opp": "always" })
        );
        assert_eq!(
            plan.patch["counterModes"]["ceaseless"],
            json!({ "mine": "always", "opp": "auto" })
        );
        assert!(
            !plan.patch.contains_key("onboardingStep"),
            "设置页不碰引导步骤"
        );
        let snapshot: serde_json::Value = serde_json::from_str(
            plan.patch["prevSettingsSnapshot"]
                .as_str()
                .expect("快照是 JSON 文本"),
        )
        .expect("合法 JSON");
        assert_eq!(snapshot["__v"], json!(2));
        assert_eq!(snapshot["mode"]["uiMode"], json!("normal"));
        assert_eq!(snapshot["mode"]["showEffects"], json!(false));
        assert!(snapshot["mode"]["counterModes"].is_object());
        // 首启、引导已完成：只写档位与第 5 步那一位，不碰模块（`app.ts:949`）
        let mut done = current.clone();
        done.insert("onboardingDone".into(), json!(true));
        let plan = ui_mode_plan(
            &done,
            &SetUiModeRequest {
                source: UiModeSource::Onboarding,
                ..req.clone()
            },
        );
        let mut keys: Vec<&str> = plan.patch.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, vec!["onboardingStep", "uiMode"]);
        // 首启、引导未完成：快照不含 uiMode（`app.ts:954-955`）
        let mut fresh = current;
        fresh.insert("onboardingDone".into(), json!(false));
        let plan = ui_mode_plan(
            &fresh,
            &SetUiModeRequest {
                source: UiModeSource::Onboarding,
                ..req
            },
        );
        let snapshot: serde_json::Value =
            serde_json::from_str(plan.patch["prevSettingsSnapshot"].as_str().expect("快照"))
                .expect("JSON");
        assert!(snapshot["mode"].get("uiMode").is_none());
        assert_eq!(snapshot["mode"]["showCounters"], json!(false));
    }

    /// IR-E-22：计数器以「落盘值 ⊕ 待确认层」为底——落盘是 never 的格子被待确认层改回 auto，专家抬成 always；
    /// 待确认层里的 never 保留；同一格写过多次以最后一次为准。
    #[test]
    fn pending_counter_layer_is_the_base() {
        let mut current = crate::settings::default_settings_map();
        current.insert(
            "counterModes".into(),
            json!({ "fatigue": { "mine": "never", "opp": "never" }, "died": { "mine": "never", "opp": "auto" } }),
        );
        let over = |id, side, vis| CounterModeOverride { id, side, vis };
        let req = SetUiModeRequest {
            mode: UiMode::Expert,
            source: UiModeSource::Settings,
            preview_done: None,
            pending_counter_modes: vec![
                over(
                    SpecialCounterId::Fatigue,
                    CounterSide::Mine,
                    CounterVis::Never,
                ),
                over(
                    SpecialCounterId::Fatigue,
                    CounterSide::Mine,
                    CounterVis::Auto,
                ),
                over(SpecialCounterId::Drawn, CounterSide::Opp, CounterVis::Never),
            ],
        };
        let modes = &ui_mode_plan(&current, &req).patch["counterModes"];
        assert_eq!(
            modes["fatigue"],
            json!({ "mine": "always", "opp": "never" })
        );
        assert_eq!(modes["died"], json!({ "mine": "never", "opp": "always" }));
        assert_eq!(modes["drawn"], json!({ "mine": "always", "opp": "never" }));
        // 普通：一律 auto
        let normal = SetUiModeRequest {
            mode: UiMode::Normal,
            ..req
        };
        assert_eq!(
            ui_mode_plan(&current, &normal).patch["counterModes"]["fatigue"],
            json!({ "mine": "auto", "opp": "auto" })
        );
    }

    /// `composeSnapshot`（IR2-G-25）：换 `mode` 一类、`skin` 一类保留（含旧格式 `__kind`）；合起来超限先舍掉 `skin`；
    /// `mode` 自己都放不下回 None（调用方回 `snapshotSkipped`）。
    #[test]
    fn mode_snapshot_keeps_skin_and_respects_the_byte_limit() {
        let body = |v: serde_json::Value| v.as_object().expect("对象").clone();
        let json = compose_mode_snapshot(
            r#"{"__v":2,"skin":{"skinBase":"dark"}}"#,
            body(json!({ "uiMode": "normal" })),
        )
        .expect("放得下");
        let v: serde_json::Value = serde_json::from_str(&json).expect("JSON");
        assert_eq!(
            v,
            json!({ "__v": 2, "mode": { "uiMode": "normal" }, "skin": { "skinBase": "dark" } })
        );
        let legacy = compose_mode_snapshot(
            r#"{"__kind":"skin","skinBase":"light"}"#,
            body(json!({ "a": 1 })),
        )
        .expect("放得下");
        let v: serde_json::Value = serde_json::from_str(&legacy).expect("JSON");
        assert_eq!(v["skin"], json!({ "skinBase": "light" }));
        assert_eq!(
            compose_mode_snapshot("not json", body(json!({ "a": 1 }))).as_deref(),
            Some(r#"{"__v":2,"mode":{"a":1}}"#)
        );
        // 「中」UTF-8 三字节：5 500 个 ≈ 16.5 KB，合上 mode 超 16 KiB 上限，舍掉 skin 后放得下
        let big_skin = format!(r#"{{"__v":2,"skin":{{"x":"{}"}}}}"#, "中".repeat(5_500));
        let json =
            compose_mode_snapshot(&big_skin, body(json!({ "a": 1 }))).expect("舍掉 skin 后放得下");
        assert_eq!(json, r#"{"__v":2,"mode":{"a":1}}"#);
        let huge = body(json!({ "x": "中".repeat(6_000) }));
        assert_eq!(compose_mode_snapshot("", huge), None);
    }

    /// 入参：严格按契约读，形状不对回 None（命令体回 invalid）。
    #[test]
    fn parse_set_ui_mode_rejects_bad_shapes() {
        assert!(parse_set_ui_mode(None).is_none());
        assert!(parse_set_ui_mode(Some(&json!("expert"))).is_none());
        assert!(parse_set_ui_mode(Some(&json!({ "mode": "expert" }))).is_none());
        let ok = parse_set_ui_mode(Some(&json!({ "mode": "expert", "source": "onboarding" })))
            .expect("合法");
        assert_eq!(
            (ok.mode, ok.source),
            (UiMode::Expert, UiModeSource::Onboarding)
        );
    }
}
