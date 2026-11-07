//! 状态整帧、重新检测快照与首启引导共用读取器。文案字段仍由同一份 UiText 解码器处理。

use hm_contract::types::{
    OnboardStepVM, OnboardToggleVM, OnboardingVM, StatusActionVM, StatusHeroVM, StatusPageGroupVM,
    StatusPageRowVM, StatusPageVM, StatusPreviewVM, StatusSessionMetricVM, StatusSessionVM,
    StatusToastVM,
};
use serde_json::{Error, Value};

use crate::value_de::{seq_with, Fields};

use super::enums;

pub(super) fn status_page(v: &Value) -> Result<StatusPageVM, Error> {
    let f = Fields::of(v, "StatusPageVM")?;
    Ok(StatusPageVM {
        rows: f.req_with("rows", |v| seq_with(v, status_row))?,
        groups: f.req_with("groups", |v| seq_with(v, status_group))?,
        hero: f.req_with("hero", status_hero)?,
        session: f.req_with("session", status_session)?,
        preview: f.req_with("preview", status_preview)?,
        footer_tip: f.req("footerTip")?,
        restore_toast: f.opt_with("restoreToast", status_toast)?,
    })
}

pub(crate) fn status_row(v: &Value) -> Result<StatusPageRowVM, Error> {
    let f = Fields::of(v, "StatusPageRowVM")?;
    Ok(StatusPageRowVM {
        id: f.req("id")?,
        group: f.req_with("group", enums::status_group)?,
        tone: f.req_with("tone", enums::status_tone)?,
        text: f.req("text")?,
        tip_raw: f.opt("tipRaw")?,
        actions: f.req_with("actions", status_actions)?,
    })
}

fn status_actions(v: &Value) -> Result<Vec<StatusActionVM>, Error> {
    seq_with(v, status_action)
}

fn status_action(v: &Value) -> Result<StatusActionVM, Error> {
    let f = Fields::of(v, "StatusActionVM")?;
    Ok(StatusActionVM {
        kind: f.req_with("kind", enums::status_action_kind)?,
        label_key: f.req("labelKey")?,
        anchor: f.opt("anchor")?,
        message_key: f.opt("messageKey")?,
    })
}

fn status_group(v: &Value) -> Result<StatusPageGroupVM, Error> {
    let f = Fields::of(v, "StatusPageGroupVM")?;
    Ok(StatusPageGroupVM {
        group: f.req_with("group", enums::status_group)?,
        text: f.req("text")?,
    })
}

fn status_hero(v: &Value) -> Result<StatusHeroVM, Error> {
    let f = Fields::of(v, "StatusHeroVM")?;
    Ok(StatusHeroVM {
        tone: f.req_with("tone", enums::status_health_kind)?,
        lead: f.req("lead")?,
        fixes: f.req_with("fixes", status_actions)?,
    })
}

fn status_session(v: &Value) -> Result<StatusSessionVM, Error> {
    let f = Fields::of(v, "StatusSessionVM")?;
    Ok(StatusSessionVM {
        value: f.opt("value")?,
        sub: f.req("sub")?,
        bucket: f.opt_with("bucket", enums::session_bg_bucket)?,
        metrics: f.req_with("metrics", |v| seq_with(v, status_metric))?,
    })
}

fn status_metric(v: &Value) -> Result<StatusSessionMetricVM, Error> {
    let f = Fields::of(v, "StatusSessionMetricVM")?;
    Ok(StatusSessionMetricVM {
        metric: f.req("metric")?,
        label_key: f.req("labelKey")?,
        value: f.opt("value")?,
    })
}

fn status_preview(v: &Value) -> Result<StatusPreviewVM, Error> {
    let f = Fields::of(v, "StatusPreviewVM")?;
    Ok(StatusPreviewVM {
        label_key: f.req("labelKey")?,
        on: f.req("on")?,
    })
}

fn status_toast(v: &Value) -> Result<StatusToastVM, Error> {
    let f = Fields::of(v, "StatusToastVM")?;
    Ok(StatusToastVM {
        id: f.req("id")?,
        tone: f.req_with("tone", enums::status_tone)?,
        text: f.req("text")?,
        sticky: f.req("sticky")?,
    })
}

pub(super) fn onboarding(v: &Value) -> Result<OnboardingVM, Error> {
    let f = Fields::of(v, "OnboardingVM")?;
    Ok(OnboardingVM {
        active: f.req("active")?,
        steps: f.req_with("steps", |v| seq_with(v, onboard_step))?,
        ready: f.req("ready")?,
        all_done: f.req("allDone")?,
        ui_mode_pick: f.opt_with("uiModePick", enums::ui_mode)?,
        preview_mark_due: f.req("previewMarkDue")?,
        preview_step_value: f.req("previewStepValue")?,
        toggles: f.req_with("toggles", |v| seq_with(v, onboard_toggle))?,
    })
}

fn onboard_step(v: &Value) -> Result<OnboardStepVM, Error> {
    let f = Fields::of(v, "OnboardStepVM")?;
    Ok(OnboardStepVM {
        done: f.req("done")?,
        err: f.req("err")?,
        loading: f.req("loading")?,
        text: f.req("text")?,
        action: f.opt_with("action", status_action)?,
    })
}

fn onboard_toggle(v: &Value) -> Result<OnboardToggleVM, Error> {
    let f = Fields::of(v, "OnboardToggleVM")?;
    Ok(OnboardToggleVM {
        key: f.req("key")?,
        id: f.req("id")?,
        label_key: f.req("labelKey")?,
        hint_key: f.req("hintKey")?,
        on: f.req("on")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_de::parity::{check_tree_with, sample};
    use hm_contract::types::{StatusActionKind, UiMode};
    use serde_json::json;

    fn text() -> Value {
        json!({"key":"status.test", "plural":2,
            "vars":{"z/~":{"raw":"C:\\Game"}, "a":{"format":"bytes","num":1024.5}},
            "fallback":{"parts":[{"raw":"第一段"},{"key":"second"}],"sepKey":"list.sep","sep":" / "}})
    }

    fn actions() -> Value {
        use StatusActionKind::*;
        serde_json::to_value(
            [
                DeepLink,
                RepickHsPath,
                Recheck,
                CopyLogConfig,
                EnableOverlay,
                UnlockOverlay,
                RefreshCards,
                Explain,
                ExportDiagnostics,
                OpenBackups,
                OpenDataDir,
                OpenAbout,
                OpenArchetypes,
                RetryMemoryReader,
                TogglePreview,
            ]
            .into_iter()
            .map(|kind| StatusActionVM {
                kind,
                label_key: "act.test".into(),
                anchor: Some("set-proxy-mode".into()),
                message_key: Some("status.why".into()),
            })
            .collect::<Vec<_>>(),
        )
        .unwrap()
    }

    #[test]
    fn status_tree_preserves_actions_session_and_nested_text() {
        let mut page = sample()["status"]["page"].clone();
        page["rows"][0]["text"] = text();
        page["rows"][0]["tipRaw"] = text();
        page["rows"][0]["actions"] = actions();
        page["hero"]["lead"] = text();
        page["hero"]["fixes"] = actions();
        page["session"] = json!({"value":text(),"sub":text(),"bucket":"duo",
            "metrics":[{"metric":"bgAvg","labelKey":"avg","value":"3.7"},
                {"metric":"bgTop4","labelKey":"top4","value":null}]});
        page["restoreToast"] = json!({"id":i64::MAX,"tone":"warn","text":text(),"sticky":true});
        page["preview"] = json!({"labelKey":"btn.overlayPreview.on","on":true});
        let decoded = status_page(&page).unwrap();
        assert_eq!(decoded.rows[0].actions.len(), 15);
        assert_eq!(decoded.hero.fixes, decoded.rows[0].actions);
        assert_eq!(decoded.session.metrics[0].value.as_deref(), Some("3.7"));
        assert_eq!(decoded.restore_toast.unwrap().id, i64::MAX);
        check_tree_with(page, status_page);
    }

    #[test]
    fn onboarding_tree_preserves_steps_mode_and_privacy_toggles() {
        let all_actions = actions();
        for mode in [None, Some(UiMode::default())] {
            let wire = json!({"active":true,"ready":3,"allDone":false,"uiModePick":mode,
                "previewMarkDue":true,"previewStepValue":i64::MAX,
                "steps":[
                    {"done":false,"err":true,"loading":false,"text":text(),"action":all_actions[0]},
                    {"done":true,"err":false,"loading":true,"text":text(),"action":null}],
                "toggles":[
                    {"key":"memoryReaderEnabled","id":"onboard-memory","labelKey":"memory","hintKey":"memory.hint","on":true},
                    {"key":"cloudStatsEnabled","id":"onboard-cloud","labelKey":"cloud","hintKey":"cloud.hint","on":false}]});
            let decoded = onboarding(&wire).unwrap();
            assert!(decoded.steps[0].err && decoded.steps[1].loading);
            assert_eq!(decoded.ui_mode_pick, mode);
            assert!(decoded.toggles[0].on && !decoded.toggles[1].on);
            check_tree_with(wire, onboarding);
        }
    }
}
