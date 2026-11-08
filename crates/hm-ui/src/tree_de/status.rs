//! 状态整帧、重新检测快照与首启引导共用读取器。文案字段仍由同一份 UiText 解码器处理。

use hm_contract::types::{
    OnboardStepVM, OnboardToggleVM, OnboardingVM, StatusActionVM, StatusHeroVM, StatusPageGroupVM,
    StatusPageRowVM, StatusPageVM, StatusPreviewVM, StatusSessionMetricVM, StatusSessionVM,
    StatusToastVM,
};
use serde_json::{Error, Value};

use crate::value_de::{seq_with, struct_readers};

use super::enums;

struct_readers! {
    pub(super) fn status_page -> StatusPageVM {
        req rows: |v| seq_with(v, status_row),
        req groups: |v| seq_with(v, status_group),
        req hero: status_hero,
        req session: status_session,
        req preview: status_preview,
        req footer_tip,
        opt restore_toast: status_toast,
    }

    pub(crate) fn status_row -> StatusPageRowVM {
        req id,
        req group: enums::status_group,
        req tone: enums::status_tone,
        req text,
        opt tip_raw,
        req actions: status_actions,
    }
}

fn status_actions(v: &Value) -> Result<Vec<StatusActionVM>, Error> {
    seq_with(v, status_action)
}

struct_readers! {
    fn status_action -> StatusActionVM {
        req kind: enums::status_action_kind,
        req label_key,
        opt anchor,
        opt message_key,
    }

    fn status_group -> StatusPageGroupVM {
        req group: enums::status_group,
        req text,
    }

    fn status_hero -> StatusHeroVM {
        req tone: enums::status_health_kind,
        req lead,
        req fixes: status_actions,
    }

    fn status_session -> StatusSessionVM {
        opt value,
        req sub,
        opt bucket: enums::session_bg_bucket,
        req metrics: |v| seq_with(v, status_metric),
    }

    fn status_metric -> StatusSessionMetricVM {
        req metric,
        req label_key,
        opt value,
    }

    fn status_preview -> StatusPreviewVM {
        req label_key,
        req on,
    }

    fn status_toast -> StatusToastVM {
        req id,
        req tone: enums::status_tone,
        req text,
        req sticky,
    }

    pub(super) fn onboarding -> OnboardingVM {
        req active,
        req steps: |v| seq_with(v, onboard_step),
        req ready,
        req all_done,
        opt ui_mode_pick: enums::ui_mode,
        req preview_mark_due,
        req preview_step_value,
        req toggles: |v| seq_with(v, onboard_toggle),
    }

    fn onboard_step -> OnboardStepVM {
        req done,
        req err,
        req loading,
        req text,
        opt action: status_action,
    }

    fn onboard_toggle -> OnboardToggleVM {
        req key,
        req id,
        req label_key,
        req hint_key,
        req on,
    }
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
