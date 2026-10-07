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
//! [`tests::defaults_equal_the_normal_ui_mode_patch`] 锁住）。

use hm_core::counters::sanitize_counter_modes;
use hm_core::ipc::{CounterSide, SetUiModeRequest, UiModeSource};
use hm_core::types::{
    default_counter_modes, CardsDbStatus, CounterModes, CounterSideModes, CounterVis,
    OnboardStepVM, OnboardingVM, SpecialCounterId, StatusActionKind, StatusActionVM, UiMode,
    UiText, SPECIAL_COUNTER_IDS,
};
use serde_json::{Map, Value};

use crate::status::{flag_on, text_on, StatusInput};
use crate::status_page::{
    cards_downloading_text, hs_path_act, hs_path_missing_text, user_err, StatusPageSettings,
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

/// 计数器在该侧是否可设置 / 可渲染（`src/shared/counters.ts:116-119` 的 `counterSideAvailable`）：我方恒可；
/// 对手侧排除单例计数器（`SINGLETON_COUNTER_IDS` = 无界空宇）与对手不可得的（`OPP_UNAVAILABLE_COUNTER_IDS` =
/// 发现次数 / 手牌龙数）。
#[must_use]
pub fn counter_side_available(id: SpecialCounterId, side: CounterSide) -> bool {
    side == CounterSide::Mine
        || !matches!(
            id,
            SpecialCounterId::Ceaseless
                | SpecialCounterId::Discovers
                | SpecialCounterId::DragonsInHand
        )
}

/// 模式 → `counterModes` 全表（`uiModeCounterModes`，`uiMode.ts:87-103`）：普通一律 `auto`；专家把 `auto`
/// 抬成 `always`、手调的 `never` 保留；对手侧不可得的恒 `auto`。`read` 给出「当前值」（宿主：落盘 ⊕ 待确认层）。
#[must_use]
pub fn ui_mode_counter_modes(
    mode: UiMode,
    read: impl Fn(SpecialCounterId, CounterSide) -> CounterVis,
) -> CounterModes {
    let pick = |id: SpecialCounterId, side: CounterSide| {
        if !counter_side_available(id, side) || mode == UiMode::Normal {
            return CounterVis::Auto;
        }
        match read(id, side) {
            CounterVis::Auto => CounterVis::Always,
            other => other,
        }
    };
    SPECIAL_COUNTER_IDS
        .iter()
        .map(|&id| {
            (
                id,
                CounterSideModes {
                    mine: pick(id, CounterSide::Mine),
                    opp: pick(id, CounterSide::Opp),
                },
            )
        })
        .collect()
}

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

/// 第 1 步：安装目录（`app.ts:1045-1057`，IR-H2-08 / IR2-G-11）。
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
        // 只是没找到时说这一步要做什么，不复述下方状态行的「未找到」
        (
            UiText::key("onboard.hint.hsPath"),
            Some(step_action(
                StatusActionKind::DeepLink,
                "onboard.act.manualPath",
                Some("set-hspath"),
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
        Some(e) => UiText::with_vars("logConfig.error", [("err", user_err(e))]),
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
            [("err", user_err(db.error.as_deref().unwrap_or("?")))],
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
    }
}

/* ───────────────────────────── 「恢复上次设置」快照槽位（`appSettings.ts:1224-1290`） ───────────────────────────── */

/// 快照的两类（`SnapshotKind`）：引导选档 / 专家开关写 `mode`，外观预设写 `skin`。顺序即序列化顺序。
const SNAPSHOT_KINDS: [&str; 2] = ["mode", "skin"];

/// `parseSnapshotSlot`：新格式（`__v: 2`）按类取；旧格式按 `__kind` 归到那一类；认不出当空。
fn parse_snapshot_slot(raw: &str) -> Map<String, Value> {
    let text = if raw.is_empty() { "{}" } else { raw };
    let Ok(Value::Object(parsed)) = serde_json::from_str::<Value>(text) else {
        return Map::new();
    };
    let mut slot = Map::new();
    if parsed.get("__v").and_then(Value::as_f64) == Some(2.0) {
        for kind in SNAPSHOT_KINDS {
            if let Some(part) = parsed.get(kind).filter(|p| p.is_object()) {
                slot.insert(kind.to_string(), part.clone());
            }
        }
        return slot;
    }
    let legacy = parsed.get("__kind").and_then(Value::as_str).unwrap_or("");
    if !SNAPSHOT_KINDS.contains(&legacy) {
        return slot;
    }
    let mut rest = parsed.clone();
    rest.remove("__kind");
    slot.insert(legacy.to_string(), Value::Object(rest));
    slot
}

/// `serializeSnapshotSlot`：两类都空时写 `{}`。
fn serialize_snapshot_slot(slot: &Map<String, Value>) -> String {
    let mut out = Map::new();
    out.insert("__v".to_string(), Value::from(2));
    let mut any = false;
    for kind in SNAPSHOT_KINDS {
        let Some(part) = slot
            .get(kind)
            .filter(|p| p.as_object().is_some_and(|o| !o.is_empty()))
        else {
            continue;
        };
        out.insert(kind.to_string(), part.clone());
        any = true;
    }
    if any {
        Value::Object(out).to_string()
    } else {
        "{}".to_string()
    }
}

/// `composeSnapshot(prev, 'mode', body)`：换掉 `mode` 一类、`skin` 原样保留；合起来超限先舍掉另一类，
/// 这一类自己都放不下回 `None`（不写半截）。上限与宿主净化同一个值（UTF-8 字节，IR-G1c-09）。
fn compose_mode_snapshot(prev_raw: &str, body: Map<String, Value>) -> Option<String> {
    let limit = crate::settings::setting_json_max_bytes("prevSettingsSnapshot");
    let mut slot = parse_snapshot_slot(prev_raw);
    slot.insert("mode".to_string(), Value::Object(body.clone()));
    let json = serialize_snapshot_slot(&slot);
    if json.len() <= limit {
        return Some(json);
    }
    let mut alone = Map::new();
    alone.insert("mode".to_string(), Value::Object(body));
    let json = serialize_snapshot_slot(&alone);
    (json.len() <= limit).then_some(json)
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
