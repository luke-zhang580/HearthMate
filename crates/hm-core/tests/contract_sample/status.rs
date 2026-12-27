//! 主窗壳：健康汇总、状态页整页与首启引导。

use hm_contract::bg::SessionBgBucket;
use hm_contract::presentation::StatusTone;
use hm_contract::types::{
    OnboardStepVM, OnboardToggleVM, OnboardingVM, StatusActionKind, StatusActionVM, StatusGroup,
    StatusGroupHealthVM, StatusHealthKind, StatusHealthRowVM, StatusHealthVM, StatusHeroVM,
    StatusPageGroupVM, StatusPageRowVM, StatusPageVM, StatusPillVM, StatusPreviewVM, StatusRowKind,
    StatusSessionMetricVM, StatusSessionVM, StatusToastVM, StatusVM, UiMode,
};

use super::ui_text;

pub(super) fn status() -> StatusVM {
    StatusVM {
        health: StatusHealthVM {
            kind: StatusHealthKind::Err,
            err: 1,
            warn: 1,
            unknown: 1,
            rows: vec![StatusHealthRowVM {
                id: "st-hspath".into(),
                group: StatusGroup::Game,
                kind: StatusRowKind::Err,
            }],
            groups: vec![StatusGroupHealthVM {
                group: StatusGroup::Game,
                err: 1,
                pending: 1,
            }],
            first_err: Some("st-hspath".into()),
            first_warn: Some("st-cards".into()),
            first_unknown: Some("st-mem".into()),
            pill: StatusPillVM {
                key: "status.health.pending".into(),
                n: Some(1),
                plural: false,
            },
        },
        arena_context: true,
        page: StatusPageVM {
            rows: vec![StatusPageRowVM {
                id: "st-hspath".into(),
                group: StatusGroup::Game,
                tone: StatusTone::Err,
                text: ui_text("status.health.errors"),
                tip_raw: Some(ui_text("status.health.errors")),
                actions: vec![StatusActionVM {
                    kind: StatusActionKind::DeepLink,
                    label_key: "act.manualPath".into(),
                    anchor: Some("set-hspath".into()),
                    message_key: Some("status.localUnresolved.why".into()),
                }],
            }],
            groups: vec![StatusPageGroupVM {
                group: StatusGroup::Game,
                text: ui_text("status.health.errors"),
            }],
            hero: StatusHeroVM {
                tone: StatusHealthKind::Err,
                lead: ui_text("status.health.errors"),
                fixes: vec![StatusActionVM {
                    kind: StatusActionKind::Recheck,
                    label_key: "act.retry".into(),
                    anchor: Some("st-hspath".into()),
                    message_key: Some("status.localUnresolved.why".into()),
                }],
            },
            session: StatusSessionVM {
                value: Some(ui_text("status.health.errors")),
                sub: ui_text("status.health.errors"),
                bucket: Some(SessionBgBucket::Solo),
                metrics: vec![StatusSessionMetricVM {
                    metric: "bgAvg".into(),
                    label_key: "session.metric.bgAvg".into(),
                    value: Some("3".into()),
                }],
            },
            preview: StatusPreviewVM {
                label_key: "btn.overlayPreview.off".into(),
                on: false,
            },
            footer_tip: true,
            restore_toast: Some(StatusToastVM {
                id: 1,
                tone: StatusTone::Info,
                text: ui_text("status.health.errors"),
                sticky: false,
            }),
        },
        onboarding: OnboardingVM {
            active: true,
            steps: vec![OnboardStepVM {
                done: false,
                err: true,
                loading: false,
                text: ui_text("status.health.errors"),
                action: Some(StatusActionVM {
                    kind: StatusActionKind::RepickHsPath,
                    label_key: "onboard.act.manualPath".into(),
                    anchor: Some("set-hspath".into()),
                    message_key: Some("status.localUnresolved.why".into()),
                }),
            }],
            ready: 1,
            all_done: false,
            ui_mode_pick: Some(UiMode::Normal),
            preview_mark_due: false,
            preview_step_value: 0,
            toggles: vec![OnboardToggleVM {
                key: "memoryReaderEnabled".into(),
                id: "onboard-memory-reader".into(),
                label_key: "onboard.privacy.memory".into(),
                hint_key: "onboard.privacy.memoryHint".into(),
                on: true,
            }],
        },
    }
}
