//! 首启引导的宿主 VM 与 `set-ui-mode` 的整份补丁（[`ui_mode_plan`]）。
//!
//! 首启四步的完成判定、文案与动作均由宿主提供。
//!
//! # 模式补丁（`set-ui-mode`）
//!
//! [`ui_mode_plan`] 在设置串行闸下（`ipc::core::write_ui_mode`）读当前值，用 [`ui_mode_show_patch`] /
//! [`ui_mode_counter_modes`] 拼出整份补丁，两个调用处写的键不同：
//!
//! | 调用处 | 写的键 |
//! | --- | --- |
//! | 首启第 4 步（`onboarding`） | `uiMode` + `onboardingModeSelected`；**引导未完成时**连带模块开关 + 计数器表 + `mode` 快照 |
//! | 设置页开关（`settings`） | `uiMode` + 模块开关 + 计数器表 + `mode` 快照（含 `uiMode` 旧值），不碰 `onboardingModeSelected` |
//!
//! 切专家**一键开启**全部模块（用户 09-24 裁决）、计数器 `auto` 抬成 `always`（手调的 `never` 保留）；
//! 切普通回到 `NORMAL_MODULE_OFF` 四项关、计数器全 `auto`、`showSession` 不动。计数器以「落盘值 ⊕
//! 渲染层待确认写入层」为底（请求里的 `pendingCounterModes`）。出厂设置必须等于普通模式补丁（ROADMAP U1，
//! `tests::defaults_equal_the_normal_ui_mode_patch` 锁住）。
//!
//! 模式补丁本体（`ui_mode_show_patch` / `UI_MODE_SHOW_KEYS` / `NORMAL_MODULE_OFF`）在 [`crate::ui_mode`]，
//! 计数器表口径在 `hm_contract::counters_ui`，本模块只引用。走真实 `SettingsStore` 落盘的引导开关
//! 用例（`toggling_a_privacy_switch_writes_the_setting`）在 hm-app 的 `onboarding.rs`。

use hm_contract::ipc::{CounterSide, SetUiModeRequest, UiModeSource};
use hm_contract::prev_settings::{
    compose_snapshot, SettingsSnapshotKind, PREV_SETTINGS_SNAPSHOT_KEY,
};
use hm_contract::types::{
    default_counter_modes, CardsDbStatus, CounterVis, OnboardStepVM, OnboardToggleVM, OnboardingVM,
    SpecialCounterId, StatusActionKind, StatusActionVM, UiMode, UiText,
};
use hm_core::counters::sanitize_counter_modes;
use serde_json::{Map, Value};

use crate::status_input::{flag_on, text_on, StatusInput};
use crate::status_page::{
    cards_downloading_text, cards_error_text, err_toast_text, hs_path_act, hs_path_missing_text,
    StatusPageSettings,
};
use crate::ui_mode::ui_mode_show_patch;
use hm_contract::counters_ui::ui_mode_counter_modes;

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

/// 第 1 步：安装目录（U11 起没找到时也给就地选目录）。
fn hs_path_step(input: &StatusInput<'_>, s: &StatusPageSettings) -> OnboardStepVM {
    let hs = input.hs;
    let ok = text_on(hs.hs_path.as_deref());
    let rejected = crate::status_input::hs_path_rejected(hs);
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

/// 第 2 步：日志配置。
fn log_config_step(input: &StatusInput<'_>) -> OnboardStepVM {
    let hs = input.hs;
    let err = hs.log_config_error.as_ref();
    let changed = flag_on(hs.log_config_changed);
    let silent = err.is_none() && !changed && flag_on(hs.logs_silent);
    let text = match err {
        Some(e) => UiText::with_vars("logConfig.error", [("err", err_toast_text(e))]),
        None if changed => UiText::key("onboard.hint.logConfigChanged"),
        None if silent => UiText::key("logConfig.silent"),
        None => UiText::key("logConfig.ok"),
    };
    // 先看「需要重启」再看「写失败」（两者同时成立时按钮是「我已重启」）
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

/// 第 3 步：卡牌数据。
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
        CardsDbStatus::Error => cards_error_text(db.error.as_ref(), err_toast_text),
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

/// 第 4 步：选档（没选之前不写出厂的「普通」）。
fn ui_mode_step(s: &StatusPageSettings) -> OnboardStepVM {
    let text = if s.onboarding_mode_selected {
        UiText::key(match s.ui_mode {
            UiMode::Normal => "onboard.uiMode.normal",
            UiMode::Expert => "onboard.uiMode.expert",
        })
    } else {
        UiText::key("onboard.hint.uiModePick")
    };
    step(s.onboarding_mode_selected, false, false, text, None)
}

/// 卡片底部的就地开关（用户裁定 10-09：首启**在引导中提示**内存读取与云统计）：照实显示设置当前值，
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
    let steps = vec![
        hs_path_step(input, s),
        log_config_step(input),
        cards_step(input),
        ui_mode_step(s),
    ];
    let ready = steps.iter().filter(|st| st.done).fold(0, |n, _| n + 1);
    OnboardingVM {
        active: !s.onboarding_done,
        all_done: steps.iter().all(|st| st.done),
        steps,
        ready,
        // 第 4 步分段：本步没做之前两项都不选中（`syncUiModeSeg` :982-987）
        ui_mode_pick: s.onboarding_mode_selected.then_some(s.ui_mode),
        toggles: onboard_toggles(input),
    }
}

/* ───────────────────────────── 「恢复上次设置」快照槽位 ───────────────────────────── */

/// `composeSnapshot(prev, 'mode', body)`：换掉 `mode` 一类、`skin` 原样保留；合起来超限先舍掉另一类，
/// 这一类自己都放不下回 `None`（不写半截）。上限与宿主净化同一个值（UTF-8 字节）。槽位格式与读写的
/// 口径单源在 `hm_contract::prev_settings`（`restore-prev-settings` 与设置页读同一份）。
fn compose_mode_snapshot(prev_raw: &str, body: Map<String, Value>) -> Option<String> {
    compose_snapshot(
        prev_raw,
        SettingsSnapshotKind::Mode,
        body,
        crate::settings_rules::setting_json_max_bytes(PREV_SETTINGS_SNAPSHOT_KEY),
    )
}

/* ───────────────────────────── set-ui-mode 的补丁 ───────────────────────────── */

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
        patch.insert("onboardingModeSelected".to_string(), Value::Bool(true));
    }
    // 设置页每次都改模块；首启只在引导未完成时改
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
        // 待确认层同一格写过多次时以最后一次为准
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
        serde_json::to_value(modes).expect("计数器模式表的键是字符串、值是枚举"),
    ));
    // 被改动键的旧值进 `mode` 快照：首启不含 `uiMode`，设置页含（`snapshotOf(s, keys(patch))`）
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
    use crate::status_input::StatusFlags;
    use crate::status_page::test_render::render;
    use crate::ui_mode::{NORMAL_MODULE_OFF, UI_MODE_SHOW_KEYS};
    use hm_contract::counters_ui::counter_side_available;
    use hm_contract::ipc::CounterModeOverride;
    use hm_contract::types::{CardsDbVM, ErrKind, GameVM, HostErrorVM, HsVM, SPECIAL_COUNTER_IDS};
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

    fn pending(mode_selected: bool) -> StatusPageSettings {
        StatusPageSettings {
            onboarding_done: false,
            onboarding_mode_selected: mode_selected,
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
                client_config_error: None,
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

    /// uiMode.test「uiModeCounterModes：专家把 auto 抬成 always，但保留用户手调的 never」；对手侧不可得的恒 auto。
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

    /// ROADMAP U1（2026-09-15 裁决）：出厂设置就是普通模式那套模块开关（`default_settings_map()` 与
    /// `ui_mode_show_patch(UiMode::Normal)` 逐键一致），
    /// 且出厂的 `show*` 布尔键恰好是 `UI_MODE_SHOW_KEYS`（同序）——新增模块漏登记就红。
    #[test]
    fn defaults_equal_the_normal_ui_mode_patch() {
        let defaults = crate::settings_rules::default_settings_map();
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

    #[test]
    fn selecting_interface_mode_completes_ready_onboarding() {
        let (hs, db, game) = (healthy_hs(), ready_db(), GameVM::default());
        let waiting = vm(&hs, &db, &game, overlay_on(), &pending(false));
        assert_eq!(waiting.steps.len(), 4);
        assert_eq!(waiting.ready, 3);
        assert!(!waiting.all_done);
        assert_eq!(waiting.ui_mode_pick, None);
        assert_eq!(render(&waiting.steps[3].text), "onboard.hint.uiModePick");

        let req = SetUiModeRequest {
            mode: UiMode::Normal,
            source: UiModeSource::Onboarding,
            ..SetUiModeRequest::default()
        };
        let patch = ui_mode_plan(&crate::settings_rules::default_settings_map(), &req).patch;
        assert_eq!(patch["uiMode"], json!("normal"));
        assert_eq!(patch["onboardingModeSelected"], json!(true));
        let ready = vm(&hs, &db, &game, overlay_on(), &pending(true));
        assert!(ready.all_done);
        assert_eq!(ready.ready, 4);
        assert_eq!(ready.ui_mode_pick, Some(UiMode::Normal));
        assert_eq!(render(&ready.steps[3].text), "onboard.uiMode.normal");

        let no_cards = vm(
            &hs,
            &CardsDbVM::default(),
            &game,
            overlay_on(),
            &pending(true),
        );
        assert!(!no_cards.all_done);
    }

    /// 首启第 1 步：被拒说原因 +「重新选择」；没找到给提示 +「手动指定」
    /// （两者都是就地选目录的 `RepickHsPath`，不再深链设置页）。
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
            ..pending(false)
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
        let step1 = vm(&missing, &db, &game, overlay_on(), &pending(false))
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
        let ok = vm(&healthy_hs(), &db, &game, overlay_on(), &pending(false))
            .steps
            .swap_remove(0);
        assert!(ok.done && ok.action.is_none());
        assert_eq!(render(&ok.text), "C:\\Hearthstone");
    }

    /// 第 2 / 3 步：日志配置的四态与按钮、卡牌数据的四态。
    /// 引导里恒两个就地开关（内存读取、云统计，页面顺序），勾选照实读设置当前值；不计入四步。
    #[test]
    fn privacy_toggles_show_the_current_settings() {
        let (hs, db, game) = (healthy_hs(), ready_db(), GameVM::default());
        let ons = |ob: &OnboardingVM| {
            ob.toggles
                .iter()
                .map(|t| (t.key.clone(), t.on))
                .collect::<Vec<_>>()
        };
        let off = vm(&hs, &db, &game, StatusFlags::default(), &pending(false));
        assert_eq!(
            ons(&off),
            [
                ("memoryReaderEnabled".to_string(), false),
                ("cloudStatsEnabled".to_string(), false)
            ]
        );
        let ids: Vec<_> = off.toggles.iter().map(|t| t.id.clone()).collect();
        assert_eq!(ids, ["onboard-memory-reader", "onboard-cloud-stats"]);
        assert_eq!(off.steps.len(), 4, "开关不算一步");
        let memory_only = StatusFlags {
            memory_reader_enabled: true,
            ..StatusFlags::default()
        };
        let mixed = vm(&hs, &db, &game, memory_only, &pending(false));
        assert_eq!(
            ons(&mixed),
            [
                ("memoryReaderEnabled".to_string(), true),
                ("cloudStatsEnabled".to_string(), false)
            ]
        );
    }

    #[test]
    fn log_config_and_cards_steps() {
        let game = GameVM::default();
        let db = ready_db();
        let step2 = |hs: HsVM| {
            vm(&hs, &db, &game, overlay_on(), &pending(false))
                .steps
                .swap_remove(1)
        };
        let host_err = |kind: ErrKind, detail: &str| HostErrorVM {
            kind,
            detail: detail.into(),
        };
        let err = step2(HsVM {
            log_config_error: Some(host_err(ErrKind::Perm, "拒绝访问。 (os error 5)")),
            ..healthy_hs()
        });
        assert!(err.err && !err.done);
        assert_eq!(render(&err.text), "logConfig.error|err=err.kind.perm");
        assert_eq!(err.action.expect("按钮").label_key, "act.retry");
        let weird = step2(HsVM {
            log_config_error: Some(host_err(
                ErrKind::Other,
                "weird failure at D:\\data\\log.config",
            )),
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
            vm(&hs, &db, &game, overlay_on(), &pending(false))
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
        assert_eq!(
            render(&failed.text),
            "cards.errorNoDetail",
            "没有原因就只说失败"
        );
        // U12：引导步骤没有悬停，认不出的系统错误串落 toast 口径「详情已记入日志」，不出现「（悬停查看详情）」
        let weird = step3(CardsDbVM {
            status: CardsDbStatus::Error,
            error: Some(host_err(
                ErrKind::Other,
                "rename D:\\data\\cards-zhCN-v7.json 失败：boom",
            )),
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

    /// 设置页开关（`writeUiMode`）：每次都改模块与计数器表，快照含 `uiMode` 旧值；首启在引导完成后只写档位与首启选档标志。
    #[test]
    fn settings_source_always_patches_modules_with_a_mode_snapshot() {
        let current = crate::settings_rules::default_settings_map();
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
            !plan.patch.contains_key("onboardingModeSelected"),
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
        // 首启、引导已完成：只写档位与首启选档标志，不碰模块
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
        assert_eq!(keys, vec!["onboardingModeSelected", "uiMode"]);
        // 首启、引导未完成：快照不含 uiMode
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

    /// 计数器以「落盘值 ⊕ 待确认层」为底——落盘是 never 的格子被待确认层改回 auto，专家抬成 always；
    /// 待确认层里的 never 保留；同一格写过多次以最后一次为准。
    #[test]
    fn pending_counter_layer_is_the_base() {
        let mut current = crate::settings_rules::default_settings_map();
        current.insert(
            "counterModes".into(),
            json!({ "fatigue": { "mine": "never", "opp": "never" }, "died": { "mine": "never", "opp": "auto" } }),
        );
        let over = |id, side, vis| CounterModeOverride { id, side, vis };
        let req = SetUiModeRequest {
            mode: UiMode::Expert,
            source: UiModeSource::Settings,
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

    /// `composeSnapshot`：换 `mode` 一类、`skin` 一类保留；旧格式 `__kind` 槽位当空、整份覆盖；合起来超限先舍掉
    /// `skin`；`mode` 自己都放不下回 None（调用方回 `snapshotSkipped`）。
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
        assert_eq!(
            compose_mode_snapshot(
                r#"{"__kind":"skin","skinBase":"light"}"#,
                body(json!({ "a": 1 }))
            )
            .as_deref(),
            Some(r#"{"__v":2,"mode":{"a":1}}"#)
        );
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
}
