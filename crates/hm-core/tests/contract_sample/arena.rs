//! 竞技场选秀悬浮层。

use hm_contract::arena_draft::{
    ArenaDraftCondition, ArenaDraftConditionalOption, ArenaDraftListKind, ArenaDraftListVM,
    ArenaDraftRedraftRowVM, ArenaDraftRedraftVM, ArenaDraftRowVM, ArenaDraftStageKind,
    ArenaDraftStageVM, ArenaDraftStatVM, ArenaDraftVM, ArenaDraftWidgetVM, ArenaDraftedCardVM,
    ArenaStatTone,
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
                low_data: Some(true),
                synergy_count: Some(2),
                hero_tip: Some(ui_text("arena.heroTip.MAGE")),
            }],
            with_head: true,
            note: Some(ui_text("status.health.errors")),
            redraft: Some(ui_text("status.health.errors")),
            miss: Some(ui_text("status.health.errors")),
            package_popup: Some(false),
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
        drafted: vec![ArenaDraftedCardVM {
            card_id: "CS2_106".into(),
            name: "炽炎战斧".into(),
            cost: 3,
            count: 1,
            rarity: Some("FREE".into()),
            card_type: Some("WEAPON".into()),
            pick_rate: Some(42.5),
            pick_rate_tip: Some(ui_text("arena.pickRateAllRuns")),
            deck_impact: Some(1.2),
            deck_impact_tip: Some(ui_text("status.health.errors")),
            linked_options: vec!["EX1_409".into()],
            discard_options: vec!["EX1_310".into()],
            conditional_options: vec![ArenaDraftConditionalOption {
                card_id: "EX1_391".into(),
                condition: ArenaDraftCondition::WeaponSlot,
            }],
        }],
        runes: Some(hm_contract::types::DeckRunes {
            blood: 2,
            frost: 1,
            unholy: 0,
        }),
    }
}
