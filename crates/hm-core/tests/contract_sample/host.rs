//! 宿主与数据层：`hs`、卡库、今日会话、本地 meta 统计与云端摘要。

use hm_contract::match_views::WrTone;
use hm_contract::types::{
    ArenaDeckFrameStat, ArenaOfferCard, ArenaOfferSource, ArenaOfferVM, ArenaPowerSample,
    ArenaRedraftCardVM, ArenaRedraftVM, ArenaSeasonModeVM, ArenaSeasonVM, ArenaStatContext,
    ArenaStatsMode, ArenaWrKind, CardsDbFirestone, CardsDbRelatedError, CardsDbSource,
    CardsDbStatus, CardsDbVM, CatchupPhase, CatchupVM, CloudArchetypeStat, CloudArenaClassRow,
    CloudArenaClassesVM, CloudConstructedVM, CloudSource, CloudVM, CoinPlay, DipRect, ErrKind,
    HostErrorVM, HotkeyFailureReason, HotkeyRegisterFailure, HsVM, HsWindowMode, HsWindowVM,
    HttpOverlayErrorKind, HttpOverlayErrorVM, IngestIssue, IngestIssueKind, LoopHealthEntryVM,
    LoopHealthVM, LostMatchesVM, MemReaderVM, MetaStatEntry, MetaStatSource, MetaStatSourceEntry,
    NetHealthVM, PendingMatchWritesVM, RankDetail, RankMedal, RestoreNoticeKind, RestoreNoticeVM,
    SecretIssueKind, SessionRecapVM, StoreIssue, StoreIssueKind, StoreKind, StreakResult, StreakVM,
};
use indexmap::IndexMap;

use super::{map, ui_text};

pub(super) fn hs() -> HsVM {
    HsVM {
        app_version: Some("0.9.0".into()),
        hs_path: Some("C:/Hearthstone".into()),
        logs_dir: Some("C:/Hearthstone/Logs".into()),
        scene: Some("GAMEPLAY".into()),
        process_running: true,
        process_detection_error: Some(false),
        log_config_changed: Some(true),
        log_config_error: Some(HostErrorVM {
            kind: ErrKind::Perm,
            detail: "Access is denied. (os error 5)".into(),
        }),
        logs_silent: Some(true),
        hs_path_rejected: Some("notHs".into()),
        log_ingest_error: Some("catchup budget exceeded".into()),
        loop_health: Some(LoopHealthVM {
            restarts: 1,
            loops: vec![
                LoopHealthEntryVM {
                    name: "StoreFlush".into(),
                    last_tick_at: Some(1758268800200),
                    restarts: 1,
                },
                LoopHealthEntryVM {
                    name: "DrainPersister".into(),
                    last_tick_at: None,
                    restarts: 0,
                },
            ],
        }),
        update_available: Some("v1.2.3".into()),
        update_check_error: Some(HostErrorVM {
            kind: ErrKind::Timeout,
            detail: "request timed out".into(),
        }),
        update_source_configured: true,
        auto_launch_error: Some(HostErrorVM {
            kind: ErrKind::Perm,
            detail: "Access is denied. (os error 5)".into(),
        }),
        pending_match_writes: Some(PendingMatchWritesVM {
            retrying: 2,
            failed: 1,
            spill_error: Some(HostErrorVM {
                kind: ErrKind::Disk,
                detail: "There is not enough space on the disk. (os error 112)".into(),
            }),
        }),
        lost_matches: Some(LostMatchesVM {
            count: 1,
            last_at: 1700000000000,
        }),
        store_issues: Some(vec![
            StoreIssue {
                store: StoreKind::Matches,
                kind: StoreIssueKind::Corrupt,
                ts: 1758268800123,
                backup: Some("matches.corrupt-1.json".into()),
                dropped: Some(3),
                total: Some(10),
                detail: Some("bad json".into()),
                error: None,
            },
            StoreIssue {
                store: StoreKind::Arena,
                kind: StoreIssueKind::ReadError,
                ts: 1758268800124,
                backup: None,
                dropped: None,
                total: None,
                detail: Some("wal".into()),
                error: Some(HostErrorVM {
                    kind: ErrKind::Busy,
                    detail: "The process cannot access the file because it is being used by another process. (os error 32)".into(),
                }),
            },
        ]),
        restore_notice: Some(RestoreNoticeVM {
            kind: RestoreNoticeKind::Deferred,
            files: 3,
            attempts: 1,
            error: Some(HostErrorVM {
                kind: ErrKind::Busy,
                detail: "The process cannot access the file because it is being used by another process. (os error 32)".into(),
            }),
            pending_set_aside: Some(false),
            ts: 1758268800125,
        }),
        obs_connected: Some(true),
        obs_foreign_recording: Some(false),
        obs_auth_error: Some("bad password".into()),
        obs_secret_issue: Some(SecretIssueKind::Missing),
        extra_deck_window_ready: Some(true),
        twitch_connected: Some(false),
        twitch_auth_error: Some("login failed".into()),
        twitch_secret_issue: Some(SecretIssueKind::BackendError),
        obs_remote_blocked: Some(true),
        http_overlay_ready: Some(true),
        http_overlay_error: Some(HttpOverlayErrorVM {
            kind: HttpOverlayErrorKind::PortInUse,
            port: Some(9666),
            detail: "address in use".into(),
        }),
        http_overlay_token_reset: Some(false),
        cloud_stats_updated_at: Some(1758268800000),
        cloud_stats_fetched_at: Some(1758268800100),
        cloud_stats_stale_at: Some(1758268000000),
        mem_reader: Some(MemReaderVM {
            attached: true,
            scene: Some(1),
            rank: Some("D5".into()),
            bg_rating: Some(8123),
            bg_duos_rating: Some(7456),
            arena_choices: Some(vec![
                "CS2_029".into(),
                "CS2_032".into(),
                "EX1_050".into(),
            ]),
            arena_packages: Some(vec![
                vec![
                    "CS2_029".into(),
                    "CS2_032".into(),
                ],
            ]),
            arena_package_popup: Some(vec![
                "EX1_050".into(),
            ]),
            arena_selection_mode: None,
            offsets_suspect: Some(false),
            hover_card_id: Some("CS2_029".into()),
            hover_context: Some(hm_contract::types::CardQueryContext {
                side: hm_contract::types::MatchSide::Me,
                entity_id: Some(42),
                match_started_at: 1758268000000,
            }),
            hover_anchor: Some([0.45, 0.85]),
            bg_shop: Some(vec![
                "BG_CS2_029".into(),
            ]),
            rank_detail: Some(RankDetail {
                standard: Some(RankMedal {
                    league: Some(4),
                    stars: Some(3),
                    legend: Some(120),
                    star_scale: Some(50),
                }),
                wild: Some(RankMedal {
                    league: Some(5),
                    stars: Some(2),
                    legend: Some(999),
                    star_scale: Some(50),
                }),
            }),
            bg_races: Some(vec![
                "MURLOC".into(),
                "BEAST".into(),
            ]),
            arena_deck_frame_stats: Some(map([
                ("run:none:5", ArenaDeckFrameStat {
                    frames: 12,
                    first_ts: 1,
                    last_ts: 99,
                }),
            ])),
            access_denied: Some(false),
            arena_miss: Some("no-draft-scene".into()),
        }),
        hs_window: Some(HsWindowVM {
            client: DipRect {
                x: 0.0,
                y: 0.0,
                width: 2560.0,
                height: 1440.0,
            },
            monitor_work: Some(DipRect {
                x: 0.0,
                y: 0.0,
                width: 2560.0,
                height: 1392.0,
            }),
            foreground: Some(true),
            minimized: Some(false),
            mode: Some(HsWindowMode::Borderless),
            dpi: Some(144),
            updated_at: 1758268800123,
        }),
        arena_runs_total: Some(87),
        arena_season: Some(ArenaSeasonVM {
            start_ts: 1756000000000,
            normal: Some(ArenaSeasonModeVM {
                games: 7,
                wins: 18,
                losses: 6,
                avg_wins: Some(5.25),
                high_wins: 6,
            }),
            underground: Some(ArenaSeasonModeVM {
                games: 5,
                wins: 12,
                losses: 3,
                avg_wins: Some(6.5),
                high_wins: 4,
            }),
        }),
        arena_offer: Some(ArenaOfferVM {
            cards: vec![
                ArenaOfferCard {
                    card_id: "CS2_029".into(),
                    name: "火球术".into(),
                    cost: 4,
                    wr: Some(56.5),
                    class_tier: Some("A".into()),
                    hero_power_global: Some(ArenaPowerSample { wr: 51.5, n: 2400 }),
                    wr_kind: Some(ArenaWrKind::Deck),
                    wr_tone: Some(WrTone::High),
                    n: Some(1200),
                    pick_rate: Some(41.2),
                    pick_rate_high_wins: Some(48.1),
                    high_win_threshold: Some(6),
                    pick_rate_impact: Some(6.9),
                    offered_n: Some(3000),
                    wr_lower_bound: Some(54.1),
                    played_wr: Some(57.2),
                    played_n: Some(900),
                    deck_impact: Some(2.5),
                    drawn_impact: Some(1.75),
                    projected_deck_score: Some(53.4),
                    deck_adj: Some(-0.5),
                    rank_score: Some(88.25),
                    recommended: Some(true),
                    synergies: Some(vec![
                        "spell".into(),
                    ]),
                    low_data: Some(false),
                    is_package_card: Some(true),
                    package_of: Some("EX1_050".into()),
                    package_avg: Some(58.5),
                    package_min: Some(51.25),
                    package_size: Some(3),
                    package_scored: Some(2),
                    rarity: Some("LEGENDARY".into()),
                },
            ],
            source: ArenaOfferSource::Memory,
            hero_power_choice: Some(true),
            power_baseline: Some(ui_text("arena.powerBaseline")),
            stats_mode: Some(ArenaStatsMode::Underground),
            stats_context: Some(ArenaStatContext::Mage),
            class_wr: Some(51.5),
        }),
        arena_draft_mode: Some("Underground".into()),
        card_sets_degraded: Some(true),
        catchup: Some(CatchupVM {
            phase: CatchupPhase::Replay,
            bytes_done: 1024,
            bytes_total: 65536,
        }),
        arena_redraft: Some(ArenaRedraftVM {
            run_id: "run-17".into(),
            cards: vec![
                ArenaRedraftCardVM {
                    card_id: "CS2_029".into(),
                    name: "火球术".into(),
                    cost: 4,
                    count: 1,
                    rarity: Some("FREE".into()),
                    score: Some(61.5),
                    wr: Some(56.5),
                    wr_tone: Some(hm_contract::types::WrTone::High),
                    wr_kind: Some(ArenaWrKind::Drawn),
                    n: Some(800),
                    deck_impact: Some(1.5),
                    low_data: Some(false),
                    replace_count: Some(1),
                    unredraftable: Some(false),
                },
            ],
            replace_n: 5,
            stats_mode: Some(ArenaStatsMode::Underground),
            stats_context: Some(ArenaStatContext::Mage),
        }),
        net_health: Some(NetHealthVM {
            slow: true,
            slow_since: Some(1758268700000),
            cn_fallback_error: Some(HostErrorVM {
                kind: ErrKind::Other,
                detail: "cn cards request failed: HTTP 503".into(),
            }),
        }),
        log_ingest_issues: Some(vec![
            IngestIssue {
                kind: IngestIssueKind::ReadFailing,
                n: 3,
                file: "Power.log".into(),
                detail: Some("os error 32".into()),
            },
        ]),
        hotkey_register_failures: Some(vec![
            HotkeyRegisterFailure {
                key: "hotkeyToggleOverlay".into(),
                accel: "Alt+H".into(),
                reason: None,
                conflicts_with: None,
            },
            HotkeyRegisterFailure {
                key: "hotkeyNextDeck".into(),
                accel: "Alt+H".into(),
                reason: Some(HotkeyFailureReason::Duplicate),
                conflicts_with: Some("hotkeyToggleOverlay".into()),
            },
        ]),
    }
}

pub(super) fn cards_db() -> CardsDbVM {
    CardsDbVM {
        revision: 1,
        status: CardsDbStatus::Ready,
        locale: "zhCN".into(),
        count: 5123,
        downloaded_bytes: Some(1048576),
        total_bytes: Some(4194304),
        error: Some(HostErrorVM {
            kind: ErrKind::Net,
            detail: "network error: offline".into(),
        }),
        related_error: Some(CardsDbRelatedError {
            message: "page failed".into(),
            page: Some(3),
            attempts: Some(2),
        }),
        firestone: Some(CardsDbFirestone {
            version: "14.2.1".into(),
            related: 812,
        }),
        source: Some(CardsDbSource::Cache),
        build: Some(231234),
        game_build: Some(231300),
        latest_build: Some(231234),
        catchup_next_at: Some(1758270600000),
    }
}

pub(super) fn session() -> SessionRecapVM {
    SessionRecapVM {
        wins: 4,
        losses: 2,
        tied: 1,
        streak: Some(StreakVM {
            result: StreakResult::Won,
            count: 3,
        }),
        bg_games: 2,
        bg_avg_place: Some(3.5),
        bg_places: Some(vec![1, 0, 1]),
        bg_top1: Some(1),
        bg_top4: Some(2),
        bg_rating_delta: Some(-25),
        bg_duo_games: Some(3),
        bg_duo_avg_place: Some(2.25),
        bg_duo_top1: Some(1),
        bg_duo_top2: Some(2),
        bg_duo_rating_delta: Some(40),
        bg_duo_places: Some(vec![1, 1, 0, 1]),
    }
}

pub(super) fn meta_stats() -> IndexMap<String, MetaStatEntry> {
    map([(
        "CS2_029",
        MetaStatEntry {
            wr: Some(55.5),
            mull_keep: Some(61.25),
            mull_wr: Some(58.5),
            wr_n: Some(1200),
            mull_keep_n: Some(800),
            mull_wr_n: Some(700),
            wr_reliable: Some(true),
            mull_keep_reliable: Some(false),
            mull_wr_reliable: Some(true),
            wr_sliced: Some(true),
            mull_keep_sliced: Some(false),
            mull_wr_sliced: Some(true),
        },
    )])
}

pub(super) fn meta_stats_sources() -> IndexMap<String, MetaStatSourceEntry> {
    map([(
        "CS2_029",
        MetaStatSourceEntry {
            wr: Some(MetaStatSource::Cloud),
            mull_keep: Some(MetaStatSource::Local),
            mull_wr: Some(MetaStatSource::Sample),
        },
    )])
}

pub(super) fn cloud() -> CloudVM {
    CloudVM {
        degraded: Some(true),
        archetypes_stale: Some(true),
        archetypes_patch: Some("36.2".into()),
        archetypes: Some(map([("奥秘法", CloudArchetypeStat { wr: 53.5, n: 12000 })])),
        constructed: Some(CloudConstructedVM {
            source: CloudSource::Firestone,
            format: "standard".into(),
            rank: "legend-diamond".into(),
            time: "last-patch".into(),
            updated_at: Some(1758268800000),
            fetched_at: Some(1758268800100),
            aggregate: false,
            archetype_id: Some(17),
            archetype_name: Some("奥秘法".into()),
            matched_cards: Some(22),
            coin_play: Some(CoinPlay::Play),
            opponent_class: Some("mage".into()),
        }),
        arena_classes: Some(CloudArenaClassesVM {
            underground: Some(vec![CloudArenaClassRow {
                player_class: "mage".into(),
                games: 120,
                wins: 480,
                wr: 55.5,
                wr_tone: WrTone::Mid,
            }]),
            normal: Some(vec![CloudArenaClassRow {
                player_class: "rogue".into(),
                games: 90,
                wins: 300,
                wr: 51.25,
                wr_tone: WrTone::Mid,
            }]),
        }),
    }
}
