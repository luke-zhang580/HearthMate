//! 竞技场选秀悬浮层。

use hm_contract::arena_draft::{
    ArenaDraftListKind, ArenaDraftListVM, ArenaDraftRedraftRowVM, ArenaDraftRedraftVM,
    ArenaDraftRowVM, ArenaDraftStageKind, ArenaDraftStageVM, ArenaDraftStatVM, ArenaDraftVM,
    ArenaDraftWidgetVM, ArenaStatTone,
};

use super::ui_text;

pub(super) fn arena_draft() -> ArenaDraftVM {
    ArenaDraftVM {
        stage: ArenaDraftStageVM {
            kind: ArenaDraftStageKind::Offer,
            cards: vec![ArenaDraftWidgetVM {
                card_id: "CS2_029".into(),
                recommended: true,
                tip: ui_text("status.health.errors"),
                sample: Some(ui_text("status.health.errors")),
                stats: vec![ArenaDraftStatVM {
                    label: ui_text("status.health.errors"),
                    value: "1.20".into(),
                    tone: Some(ArenaStatTone::ImpactPos),
                }],
                package: Some("52.3 / 47.0 · 2/3".into()),
            }],
            with_head: true,
            note: Some(ui_text("status.health.errors")),
            redraft: Some(ui_text("status.health.errors")),
            miss: Some(ui_text("status.health.errors")),
        },
        list: ArenaDraftListVM {
            kind: ArenaDraftListKind::Offer,
            sub: Some(ui_text("status.health.errors")),
            waiting: Some(ui_text("status.health.errors")),
            stats_miss: Some(ui_text("status.health.errors")),
            rows: vec![ArenaDraftRowVM {
                card_id: "CS2_029".into(),
                right: Some(ui_text("status.health.errors")),
                pct: Some(ui_text("status.health.errors")),
                tip: Some(ui_text("status.health.errors")),
                package: Some(ui_text("status.health.errors")),
            }],
            redraft: Some(ArenaDraftRedraftVM {
                sub: ui_text("status.health.errors"),
                rows: vec![ArenaDraftRedraftRowVM {
                    card_id: "CS2_033".into(),
                    right: Some(ui_text("status.health.errors")),
                    pct: ui_text("status.health.errors"),
                    tip: Some(ui_text("status.health.errors")),
                }],
            }),
        },
    }
}
