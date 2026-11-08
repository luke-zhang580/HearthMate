//! 游戏组的行：炉石安装目录、日志目录、进程、场景、日志配置、客户端配置与悬浮层开关。

use super::*;

/* ───────────────────────────── 游戏组 ───────────────────────────── */

/// `#st-hspath`（`app.ts`）：`hs.hsPath ?? hsPathMissingText()`，有值 ok、否则 err + `hsPathAct()`。
///
/// IR-D-07（真机验收 H-1）：手填目录被拒、自动探测另找到了炉石时，行上照写回落到的目录，但改 warn 并说明
/// 手填值没生效（被拒原因复述手填路径 +「已改用自动探测到的目录」），给「重新选择」——此前照常绿勾，
/// 用户看不出设置里那条路径没被采用。
pub(super) fn hs_path_line(hs: &HsVM, s: &StatusPageSettings) -> Line {
    let mut line = match hs.hs_path.as_deref() {
        Some(path) if !path.is_empty() => {
            match hs.hs_path_rejected.as_deref().filter(|c| !c.is_empty()) {
                Some(code) => Line::new(
                    StatusTone::Warn,
                    UiText::with_vars(
                        "status.hsPathFallback",
                        [
                            ("path", UiText::raw(path)),
                            ("reason", hs_path_reject_text(code, s)),
                        ],
                    ),
                )
                .act(act(StatusActionKind::RepickHsPath, "act.repick")),
                None => Line::new(StatusTone::Ok, UiText::raw(path)),
            }
        }
        // 空串：`??` 不回退，照写空串（JS 语义），档位按假值 err
        Some(path) => Line::new(StatusTone::Err, UiText::raw(path)).act(hs_path_act(hs)),
        None => Line::new(StatusTone::Err, hs_path_missing_text(hs, s)).act(hs_path_act(hs)),
    };
    // 首启旅程已经提供就地选目录动作，状态行只保留诊断，避免同一问题出现两个入口。
    if !s.onboarding_done {
        line.actions.clear();
    }
    line
}

/// `hsPathRejectedCode`（`app.ts`）：只在确实没找到炉石时算数。
pub(super) fn hs_path_rejected_code(hs: &HsVM) -> Option<&str> {
    if text_on(hs.hs_path.as_deref()) {
        return None;
    }
    hs.hs_path_rejected.as_deref().filter(|c| !c.is_empty())
}

/// `hsPathMissingText` + `hsPathRejectedText`（`app.ts`）：被拒说原因并复述设置里那条路径，否则「未找到」。
pub(crate) fn hs_path_missing_text(hs: &HsVM, s: &StatusPageSettings) -> UiText {
    match hs_path_rejected_code(hs) {
        None => k("status.notFound"),
        Some(code) => hs_path_reject_text(code, s),
    }
}

/// 被拒原因码 →「已指定的目录…：{手填路径}」（未知码按「不是炉石目录」说）。
pub(super) fn hs_path_reject_text(code: &str, s: &StatusPageSettings) -> UiText {
    let key = match code {
        "shape" => "status.hsPathRejected.shape",
        "missing" => "status.hsPathRejected.missing",
        _ => "status.hsPathRejected.notHs",
    };
    UiText::with_vars(key, [("path", UiText::raw(s.hs_path.as_str()))])
}

/// `#st-logsdir`（`app.ts`）。
pub(super) fn logs_dir_line(hs: &HsVM) -> Line {
    match hs.logs_dir.as_deref() {
        Some(dir) => Line::new(
            if dir.is_empty() {
                StatusTone::Warn
            } else {
                StatusTone::Ok
            },
            UiText::raw(dir),
        ),
        None => Line::new(StatusTone::Warn, k("status.notFound")),
    }
}

/// `#st-process`（`app.ts` + `shared/overlay/panel.ts` 的 `statusProcessKind`）。
pub(super) fn process_line(hs: &HsVM) -> Line {
    if flag_on(hs.process_detection_error) && !hs.process_running {
        Line::new(StatusTone::Err, k("status.processError"))
    } else if hs.process_running {
        Line::new(StatusTone::Ok, k("status.running"))
    } else {
        Line::new(StatusTone::Info, k("status.notRunning"))
    }
}

/// `sceneLabel`（`app.ts` + `panel.ts` 的 `sceneI18nKey`）：字典里没有 `scene.<raw>` 时回退
/// 「场景 {raw}」（`scene.unknown`）。
pub(super) fn scene_label(raw: &str) -> UiText {
    k(&format!("scene.{raw}")).or_missing(UiText::with_vars(
        "scene.unknown",
        [("raw", UiText::raw(raw))],
    ))
}

/// 日志配置行（`app.ts` 的 `renderLogConfigRow`，F2-01）。
pub(super) fn log_config_line(hs: &HsVM, s: &StatusPageSettings) -> Line {
    if let Some(err) = &hs.log_config_error {
        return Line::new(
            StatusTone::Err,
            UiText::with_vars("logConfig.error", [("err", err_text(err))]),
        )
        .act(act(StatusActionKind::Recheck, "act.retry"))
        .act(act(StatusActionKind::CopyLogConfig, "act.copyConfig"))
        .tip(err_tip(Some(err)));
    }
    if flag_on(hs.log_config_changed) {
        let line = Line::new(StatusTone::Warn, k("logConfig.changed"));
        // 引导卡展开期间第 2 步已经给了「我已重启」，这里不挂第二枚（IR2-G-11，`onboardCardOpen`）
        return if s.onboarding_done {
            line.act(act(StatusActionKind::Recheck, "act.restarted"))
        } else {
            line
        };
    }
    if flag_on(hs.logs_silent) {
        return Line::new(StatusTone::Warn, k("logConfig.silent"));
    }
    Line::new(StatusTone::Ok, k("logConfig.ok"))
}

/// 日志大小上限行：安装目录的 `client.config` 写不进去才露出（warn）。行上只说观测到的事实；手动改法、不改的后果
/// 与系统给的原文进悬停；原文为空时悬停只剩手动改法。
pub(super) fn client_config_line(input: &StatusInput<'_>) -> Option<Line> {
    let err = input.client_config_error?;
    let fix = k("clientConfig.manualFix");
    let tip = match err_tip(Some(err)) {
        Some(raw) => UiText::join(vec![fix, raw], "\n"),
        None => fix,
    };
    Some(Line::new(StatusTone::Warn, k("clientConfig.writeFailed")).tip(Some(tip)))
}

/// 悬浮层开关 / 锁定行（`app.ts` 的 `renderOverlaySwitchRow`，F2-02）。
pub(super) fn overlay_switch_line(f: StatusFlags) -> Option<Line> {
    if f.overlay_enabled && !f.click_through_locked {
        return None;
    }
    Some(if f.overlay_enabled {
        Line::new(StatusTone::Info, k("status.overlay.locked"))
            .act(act(StatusActionKind::UnlockOverlay, "act.unlock"))
    } else {
        Line::new(StatusTone::Warn, k("status.overlay.off"))
            .act(act(StatusActionKind::EnableOverlay, "act.enable"))
    })
}
