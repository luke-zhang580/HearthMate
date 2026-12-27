//! 战棋：对局 VM、随从池与悬浮层战棋面板。

use hm_contract::bg::{
    BgBoardCardVM, BgBoardSnapVM, BgCardRefVM, BgDuoBoardVM, BgDuoBoardsVM, BgHeroPickVM, BgHeroVM,
    BgHpCurvePointVM, BgOfferCandidateVM, BgOfferKind, BgOfferVM, BgOppMmrVM, BgPoolMinionVM,
    BgPoolTierVM, BgPoolVM, BgTierUpVM, SessionBgBucket,
};
use hm_contract::bg_panel::{
    BgCombatColumnVM, BgCombatSide, BgEnvVM, BgHeroBoardVM, BgHeroCloudVM, BgHeroPickRowVM,
    BgHeroRowVM, BgHeroTierVM, BgHpCurveVM, BgKvRowVM, BgKvTipVM, BgLastCombatVM, BgOfferPanelVM,
    BgOfferRowVM, BgPanelVM, BgPinKind, BgPinsVM, BgPlaceTone, BgPlaceVM, BgPoolPanelVM,
    BgPoolPinnedVM, BgRaceChipVM, BgRecentBoardVM, BgSessionLineVM, BgSessionMetricVM,
    BgShopChipVM, BgSubChipKind, BgSubChipVM, BgTribesVM,
};
use hm_contract::deck_panel::PanelAlertVM;
use hm_contract::presentation::StatusTone;
use hm_contract::types::{BgVM, CardLiteVM};

use super::ui_text;

pub(super) fn bg() -> BgVM {
    BgVM {
        heroes: vec![BgHeroVM {
            hero_card_id: "TB_BaconShop_HERO_01".into(),
            name: "英雄".into(),
            health: 30,
            armor: 5,
            tech_level: Some(4),
            place: Some(2),
            is_mine: Some(true),
            is_next_opponent: Some(false),
            is_last_combat_opponent: Some(true),
            last_board: Some(vec![bg_board_card()]),
            player_name: None,
            boards: Some(vec![BgBoardSnapVM {
                turn: 5,
                cards: vec![bg_board_card()],
            }]),
            trinkets: Some(vec![BgCardRefVM {
                card_id: "TRK_1".into(),
                name: "饰品".into(),
            }]),
            hero_power_card_id: None,
            quest_rewards: None,
            tier_ups: Some(vec![BgTierUpVM { tier: 3, turn: 6 }]),
            avg_place: Some(4.25),
            top4_pct: Some(52.5),
            top1_pct: Some(13.5),
            cloud_n: Some(12000),
            is_teammate: Some(false),
        }],
        my_combat_board: Some(BgBoardSnapVM {
            turn: 6,
            cards: vec![bg_board_card()],
        }),
        duo_boards: Some(BgDuoBoardsVM {
            my_teammate: Some(BgDuoBoardVM {
                hero_card_id: Some("H1".into()),
                hero_name: Some("队友".into()),
                board: BgBoardSnapVM {
                    turn: 6,
                    cards: vec![bg_board_card()],
                },
            }),
            opp_teammate: Some(BgDuoBoardVM {
                hero_card_id: Some("H3".into()),
                hero_name: Some("对手队友".into()),
                board: BgBoardSnapVM {
                    turn: 6,
                    cards: vec![BgBoardCardVM {
                        taunt: None,
                        divine_shield: None,
                        poisonous: None,
                        venomous: None,
                        windfury: None,
                        reborn: None,
                        tech_level: None,
                        cleave: None,
                        mega_windfury: None,
                        enchant_script_nums2: None,
                        enchant_card_ids: None,
                        enchant_script_nums: None,
                        card_id: "BG_CS2_030".into(),
                        name: "随从乙".into(),
                        cost: 2,
                        atk: Some(2),
                        health: Some(3),
                    }],
                },
            }),
        }),
        anomaly: Some(BgCardRefVM {
            card_id: "ANOM_1".into(),
            name: "异常".into(),
        }),
        my_trinkets: Some(vec![BgCardRefVM {
            card_id: "TRK_1".into(),
            name: "饰品".into(),
        }]),
        seen_races: Some(vec!["MURLOC".into()]),
        available_races: Some(vec!["MURLOC".into(), "BEAST".into()]),
        triples_near: Some(vec![BgCardRefVM {
            card_id: "BG_CS2_029".into(),
            name: "随从".into(),
        }]),
        gold: Some(7),
        gold_next: Some(8),
        blood_gem_atk: Some(2),
        blood_gem_health: Some(2),
        deity_atk: Some(8),
        deity_health: Some(12),
        hp_curve: Some(vec![
            BgHpCurvePointVM {
                turn: 1,
                mine: 40,
                opp: Some(38),
            },
            BgHpCurvePointVM {
                turn: 2,
                mine: 36,
                opp: None,
            },
        ]),
        shop: Some(vec![CardLiteVM {
            retained_cost: Some(2),
            generation_cost: Some(3),
            generation_discount: Some(1),
            generation_stat_bonus: Some([1, 2]),
            finale_bonus: Some([2, 1]),
            card_id: "BG_CS2_029".into(),
            name: "随从".into(),
            cost: 3,
            card_type: Some("MINION".into()),
            rarity: Some("RARE".into()),
            attack: Some(3),
            health: Some(4),
            mechanics: Some(vec!["TAUNT".into(), "DEATHRATTLE".into()]),
            pos: Some(2),
            copies: Some(2),
            odds_bp: Some(3333),
        }]),
        opp_mmr: Some(vec![BgOppMmrVM {
            name: "Foo".into(),
            rating: 9000,
            rank: Some(12),
        }]),
        shop_slots: Some(vec![
            hm_contract::bg::BgShopSlotVM {
                entity_id: 42,
                position: 1,
                minion_card_id: Some("BG_MECH_G".into()),
                normal_card_id: Some("BG_MECH".into()),
                tier: Some(2),
                mechanics: vec!["TAUNT".into()],
                races: vec!["MECHANICAL".into()],
                golden: Some(true),
                card_advice: Some(BgCardRefVM {
                    card_id: "BG_SOURCE".into(),
                    name: "随从".into(),
                }),
                tribe_advice: Some(BgCardRefVM {
                    card_id: "BG_TRIBE".into(),
                    name: "机械".into(),
                }),
                ..Default::default()
            },
            hm_contract::bg::BgShopSlotVM {
                entity_id: 43,
                position: 2,
                spell: Some(BgCardRefVM {
                    card_id: "BG_SPELL".into(),
                    name: "酒馆法术".into(),
                }),
                ..Default::default()
            },
        ]),
        hero_picks: Some(vec![BgHeroPickVM {
            hero_card_id: "H2".into(),
            name: "候选".into(),
            avg_place: Some(4.1),
            top4_pct: Some(55.5),
            top1_pct: Some(14.25),
            cloud_n: Some(999),
        }]),
        offer: Some(BgOfferVM {
            kind: BgOfferKind::DarkGift,
            candidates: vec![BgOfferCandidateVM {
                card_id: "BG25_040".into(),
                name: "候选".into(),
                stat_id: Some("BG36_MidGameEffect_000t13".into()),
                gift_name: Some("礼品".into()),
                cloud_avg_place: Some(3.77),
                cloud_pick_pct: Some(33.6),
                cloud_n: Some(37860),
                my_offered: Some(4),
                my_picked: Some(2),
                my_avg_place: Some(3.5),
            }],
        }),
        is_duo: Some(true),
    }
}

pub(super) fn bg_pool() -> BgPoolVM {
    BgPoolVM {
        tiers: vec![BgPoolTierVM {
            tier: 1,
            minions: vec![BgPoolMinionVM {
                card_id: "BG_CS2_029".into(),
                name: "随从".into(),
                races: vec!["MURLOC".into()],
                mechanics: vec!["TAUNT".into()],
                seen: Some(3),
                remaining: Some(15),
            }],
        }],
    }
}

pub(super) fn bg_panel() -> BgPanelVM {
    BgPanelVM {
        sub: vec![BgSubChipVM {
            kind: BgSubChipKind::Turn,
            text: ui_text("status.health.errors"),
            prio: 1,
        }],
        gold_tip: Some(ui_text("status.health.errors")),
        shop_marks: Some(vec![hm_contract::bg_panel::BgShopMarkVM {
            entity_id: 42,
            pinned: true,
            triple: true,
            suggested: Some(true),
        }]),
        highlight_golden: Some(true),
        suggest_cards: Some(true),
        suggest_tribes: Some(true),
        env: Some(BgEnvVM {
            tribes: Some(BgTribesVM {
                label: ui_text("status.health.errors"),
                tip: Some(ui_text("status.health.errors")),
                approx: true,
                races: vec![BgRaceChipVM {
                    race: "MURLOC".into(),
                    text: ui_text("status.health.errors"),
                    pinned: true,
                }],
            }),
            shop: vec![BgShopChipVM {
                card_id: "BG_MURLOC".into(),
                name: "鱼人".into(),
                want: true,
                pin: Some(BgPinKind::Race),
                golden: Some(true),
                suggested: Some(true),
                tip: Some(ui_text("status.health.errors")),
            }],
            opp_mmr: Some(ui_text("status.health.errors")),
        }),
        hp_curve: Some(BgHpCurveVM {
            mine_points: "0,2 100,5.6".into(),
            opp_points: Some("0,2 100,9.2".into()),
            mine_legend: ui_text("status.health.errors"),
            opp_legend: Some(ui_text("status.health.errors")),
            tip: BgKvTipVM {
                title: ui_text("status.health.errors"),
                rows: vec![BgKvRowVM {
                    key: ui_text("status.health.errors"),
                    value: ui_text("status.health.errors"),
                }],
            },
        }),
        hero_picks: Some(vec![BgHeroPickRowVM {
            hero_card_id: "TB_BaconShop_HERO_01".into(),
            name: "英雄".into(),
            stat: ui_text("status.health.errors"),
        }]),
        offer: Some(BgOfferPanelVM {
            kind: BgOfferKind::DarkGift,
            title: ui_text("status.health.errors"),
            hint: ui_text("status.health.errors"),
            rows: vec![BgOfferRowVM {
                card_id: "BG_A".into(),
                label: ui_text("status.health.errors"),
                cloud: ui_text("status.health.errors"),
                mine: ui_text("status.health.errors"),
            }],
        }),
        heroes: vec![BgHeroRowVM {
            hero_card_id: "TB_BaconShop_HERO_01".into(),
            place: Some(BgPlaceVM {
                tone: BgPlaceTone::Top4,
                tip: ui_text("status.health.errors"),
            }),
            hp_text: "10+3".into(),
            hp_low: true,
            tier: Some(BgHeroTierVM {
                last_up_round: Some(6),
                tip: BgKvTipVM {
                    title: ui_text("status.health.errors"),
                    rows: vec![BgKvRowVM {
                        key: ui_text("status.health.errors"),
                        value: ui_text("status.health.errors"),
                    }],
                },
            }),
            cloud: Some(BgHeroCloudVM {
                text: ui_text("status.health.errors"),
                tip: ui_text("status.health.errors"),
            }),
            trinkets: Some("甲 · 乙".into()),
            board: Some(BgHeroBoardVM {
                latest: Some(1),
                recent: vec![BgRecentBoardVM {
                    index: 1,
                    label: ui_text("status.health.errors"),
                }],
                encounters: ui_text("status.health.errors"),
            }),
        }],
        last_combat: Some(BgLastCombatVM {
            opp_board: Some(BgBoardSnapVM {
                turn: 9,
                cards: vec![BgBoardCardVM {
                    taunt: None,
                    divine_shield: None,
                    poisonous: None,
                    venomous: None,
                    windfury: None,
                    reborn: None,
                    tech_level: None,
                    cleave: None,
                    mega_windfury: None,
                    enchant_script_nums2: None,
                    enchant_card_ids: None,
                    enchant_script_nums: None,
                    card_id: "BG_O".into(),
                    name: "随从".into(),
                    cost: 2,
                    atk: Some(3),
                    health: Some(4),
                }],
            }),
            columns: vec![BgCombatColumnVM {
                side: BgCombatSide::OppTeammate,
                title: ui_text("status.health.errors"),
            }],
        }),
        session: Some(BgSessionLineVM {
            bucket: SessionBgBucket::Duo,
            text: ui_text("status.health.errors"),
            metrics: vec![BgSessionMetricVM {
                label_key: "session.duoAvg".into(),
                value: "2.3".into(),
            }],
            places: Some("1×1 · 4×1".into()),
        }),
        pins: BgPinsVM {
            minions: vec!["BG_MECH".into()],
            races: vec!["MURLOC".into()],
            remember: true,
            tiers: vec!["2".into()],
            mechanics: vec!["TAUNT".into()],
        },
        pool: Some(BgPoolPanelVM {
            races: vec![BgRaceChipVM {
                race: "MECHANICAL".into(),
                text: ui_text("status.health.errors"),
                pinned: false,
            }],
            pinned: vec![BgPoolPinnedVM {
                tier: 1,
                card_id: "BG_MECH".into(),
            }],
            pinned_rows: vec!["BG_MECH".into(), "BG_MURLOC".into()],
            pinned_minions: vec!["BG_MECH".into()],
        }),
        alerts: Some(vec![PanelAlertVM {
            tone: StatusTone::Err,
            text: ui_text("status.health.errors"),
        }]),
    }
}

fn bg_board_card() -> BgBoardCardVM {
    BgBoardCardVM {
        taunt: None,
        divine_shield: None,
        poisonous: None,
        venomous: None,
        windfury: None,
        reborn: None,
        tech_level: None,
        cleave: None,
        mega_windfury: None,
        enchant_script_nums2: None,
        enchant_card_ids: None,
        enchant_script_nums: None,
        card_id: "BG_CS2_029".into(),
        name: "随从".into(),
        cost: 3,
        atk: Some(5),
        health: Some(6),
    }
}
