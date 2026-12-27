//! 悬浮层：阶段机、对手面板与卡组面板。

use hm_contract::deck_panel::{
    BoardStageSlotVM, BoardStageVM, DeckLiveCostVM, DeckPanelVM, DeckVsClassVM, MyOtherCardVM,
    MyOtherTag, PanelAlertVM, SessionPillRowVM, SessionPillVM,
};
use hm_contract::mulligan::MulliganAdvice;
use hm_contract::opp_panel::{
    OppKvRowVM, OppPanelSectionsVM, OppPanelVM, OppSecretsVM, OppSubChipKind, OppSubChipVM,
};
use hm_contract::overlay::{
    OverlayFoldKey, OverlayPanelsVM, OverlayPhase, OverlayScene, OverlaySoloVM, OverlayVM,
};
use hm_contract::overlay_stage::{
    MulliganDeckRowVM, MulliganFilterPillVM, MulliganStageCardVM, MulliganStageVM,
    OppHandMarkerBadge, OppHandMarkerChipVM, OppHandMarkersVM,
};
use hm_contract::presentation::StatusTone;

use super::ui_text;

pub(super) fn overlay() -> OverlayVM {
    OverlayVM {
        scene: OverlayScene::Opp,
        match_key: "1758268800000|1".into(),
        settling: false,
        power_revision: Some(7),
        trackers_in_background: true,
        phase: Some(OverlayPhase::NoDeck),
        panels: OverlayPanelsVM {
            deck: true,
            opp: true,
            bg: false,
            arena_stage: false,
            arena_deck: true,
            secret_cands: true,
            mulligan_stage: false,
            opp_hand_markers: true,
            secrets_in_deck: false,
        },
        solo: OverlaySoloVM {
            deck_phase: Some(OverlayPhase::Waiting),
            bg: false,
            arena: false,
        },
        auto_expand: vec![
            OverlayFoldKey::FxMine,
            OverlayFoldKey::FxOpp,
            OverlayFoldKey::Secrets,
        ],
        mulligan: Some(MulliganStageVM {
            cards: vec![MulliganStageCardVM {
                card_id: "CS2_029".into(),
                name: "火球术".into(),
                pos: Some(1),
                keep_pct: Some(61.5),
                keep_wr: Some(52.25),
                tone: Some(MulliganAdvice::Keep),
                advice: ui_text("status.health.errors"),
                keep_text: ui_text("status.health.errors"),
                wr_text: ui_text("status.health.errors"),
                wr_label: Some(ui_text("status.health.errors")),
                wr_impact: Some(ui_text("status.health.errors")),
                wr_impact_label: Some(ui_text("status.health.errors")),
                personal_keep: Some(ui_text("status.health.errors")),
                sample: Some(ui_text("status.health.errors")),
                tip: Some(ui_text("status.health.errors")),
            }],
            with_head: true,
            miss: Some(ui_text("deck.matchupSample")),
            slice: Some(ui_text("slice.rank.diamond_through_legend")),
            slice_key: Some("constructedRank".into()),
            slice_next: Some("top_1k_legend".into()),
            filters: vec![MulliganFilterPillVM {
                setting_key: "mulliganCoinFilter".into(),
                next_value: "play".into(),
                label: ui_text("overlay.mullCoinAutoPlay"),
                active: Some(false),
                tip: Some(ui_text("overlay.mullCoinTip")),
            }],
            sample_pill: Some(ui_text("overlay.mullSampleSummary")),
            deck: vec![MulliganDeckRowVM {
                card_id: "CS2_029".into(),
                name: "火球术".into(),
                cost: 4,
                rarity: Some("FREE".into()),
                count: 2,
                keep_pct: Some(61.5),
                wr_impact: Some(1.25),
                personal_keep: Some(75.0),
                personal_wr_impact: Some(2.4),
                drawn_wr: Some(54.2),
                sample: Some(1280),
                tip: Some(ui_text("status.health.errors")),
                in_hand: Some(true),
                mulliganed: Some(false),
            }],
        }),
        hand_markers: Some(OppHandMarkersVM {
            compact: false,
            chips: vec![OppHandMarkerChipVM {
                turn: ui_text("status.health.errors"),
                badge: Some(OppHandMarkerBadge::Stolen),
                prepared: Some(true),
                health_payment: Some(true),
                temporary: Some(true),
                cost: Some(4),
                name: Some("暴风城勇…".into()),
                buffs: Some(2),
                aged: Some(true),
                round: Some(2),
                prepare_discount: Some(2),
                sequence_info: Some("#1".into()),
                immolate_turns: Some(2),
            }],
        }),
    }
}

pub(super) fn opp_panel() -> OppPanelVM {
    OppPanelVM {
        chips: vec![OppSubChipVM {
            kind: OppSubChipKind::Archetype,
            text: ui_text("status.health.errors"),
            prio: 1,
        }],
        sub_tip: Some(ui_text("status.health.errors")),
        hand_count: Some(ui_text("status.health.errors")),
        mulligan: Some(ui_text("status.health.errors")),
        sections: OppPanelSectionsVM {
            secrets: true,
            grave: true,
            effects: false,
            play_order: true,
            guess: true,
        },
        guess_inferred: true,
        secrets: Some(OppSecretsVM {
            title: ui_text("status.health.errors"),
            possible: Some(ui_text("status.health.errors")),
            filter_hint: Some(ui_text("status.health.errors")),
            demo: false,
            float_ready: true,
            active_slots: Some(2),
            cand_meta: vec![hm_contract::opp_panel::SecretCandMetaVM {
                card_id: "CORE_EX1_287".into(),
                card_class: Some("MAGE".into()),
                slot_hits: 2,
                narrowest_pool: 3,
            }],
        }),
        alerts: Some(vec![PanelAlertVM {
            tone: StatusTone::Unknown,
            text: ui_text("status.health.errors"),
        }]),
        ingest_alerts: Some(vec![PanelAlertVM {
            tone: StatusTone::Err,
            text: ui_text("status.health.errors"),
        }]),
        guess_tip: Some(vec![OppKvRowVM {
            key: ui_text("status.health.errors"),
            value: ui_text("status.health.errors"),
        }]),
    }
}

pub(super) fn deck_panel() -> DeckPanelVM {
    DeckPanelVM {
        alerts: vec![PanelAlertVM {
            tone: StatusTone::Unknown,
            text: ui_text("status.health.errors"),
        }],
        session: Some(SessionPillVM {
            face: ui_text("status.health.errors"),
            rows: vec![SessionPillRowVM {
                label_key: "session.bgAvg".into(),
                label_template: Some(true),
                value: "3.3".into(),
            }],
        }),
        think: Some(ui_text("status.health.errors")),
        turn_no: Some(ui_text("status.health.errors")),
        vs_class: Some(DeckVsClassVM {
            opp_class: "MAGE".into(),
            w: 4,
            l: 2,
            rate: 67.0,
        }),
        my_other: vec![MyOtherCardVM {
            card_id: "CS2_029".into(),
            name: "火球术".into(),
            cost: 4,
            rarity: Some("FREE".into()),
            count: 1,
            tag: MyOtherTag::Transformed,
            into_name: Some("绵羊".into()),
            into_card_id: Some("CS2_tk1".into()),
        }],
        live_costs: vec![DeckLiveCostVM {
            card_id: "CS2_029".into(),
            cost: 2,
            base_cost: 4,
        }],
        board_stage: Some(BoardStageVM {
            my_slots: 2,
            opp_slots: 1,
            mine: vec![BoardStageSlotVM {
                entity_id: 11,
                card_id: "CS2_182".into(),
                zone_pos: 1,
                order: 1,
                global_index: 1,
                has_deathrattle: true,
            }],
            opp: vec![BoardStageSlotVM {
                entity_id: 22,
                card_id: "CS2_189".into(),
                zone_pos: 1,
                order: 1,
                global_index: 2,
                has_deathrattle: true,
            }],
        }),
    }
}
