//! 契约类型的 `serde_json` 往返测试。
//!
//! 两层保护：
//!
//! 1. **饱和样本往返**：`tests/fixtures/appstate.sample.json` 由 TS 侧
//!    `node scripts/gen-rust-contract-fixture.mjs` 生成（`settings` 段直接取自真实的
//!    `defaultSettings('en-US')`，`counters` 段由 `src/shared/types.ts` 的 `CountersVM`
//!    逐字段铺满，其余 VM 手写成「每个可选字段都有值」）。
//!    反序列化成 [`AppState`] 再序列化回来，必须与原 JSON **逐字段相等**——
//!    字段名拼错会被 serde 当未知字段丢掉，往返比对随即变红。
//! 2. **逐结构体默认值往返**：每个契约结构体都过一遍 `to_string → from_str`，
//!    锁住「可选字段缺省时不写出」与「必填字段恒写出」的口径。

use hm_core::types::*;
use serde_json::Value;

const SAMPLE: &str = include_str!("fixtures/appstate.sample.json");

/// canonical 比较：`1` 与 `1.0` 视为相等（规格 §2.3 的浮点口径）。
fn json_eq(a: &Value, b: &Value, path: &str, diffs: &mut Vec<String>) {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (
                x.as_f64().unwrap_or(f64::NAN),
                y.as_f64().unwrap_or(f64::NAN),
            );
            if (x - y).abs() >= 1e-9 {
                diffs.push(format!("{path}: {x} != {y}"));
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            if x.len() != y.len() {
                diffs.push(format!("{path}: 数组长度 {} != {}", x.len(), y.len()));
                return;
            }
            for (i, (x, y)) in x.iter().zip(y).enumerate() {
                json_eq(x, y, &format!("{path}[{i}]"), diffs);
            }
        }
        (Value::Object(x), Value::Object(y)) => {
            for (k, v) in x {
                match y.get(k) {
                    Some(w) => json_eq(v, w, &format!("{path}.{k}"), diffs),
                    None => diffs.push(format!("{path}.{k}: Rust 侧丢了这个字段")),
                }
            }
            for k in y.keys() {
                if !x.contains_key(k) {
                    diffs.push(format!("{path}.{k}: Rust 侧多出这个字段"));
                }
            }
        }
        _ if a == b => {}
        _ => diffs.push(format!("{path}: {a} != {b}")),
    }
}

#[test]
fn appstate_sample_roundtrips_field_for_field() {
    let original: Value = serde_json::from_str(SAMPLE).expect("夹具不是合法 JSON");
    let state: AppState = serde_json::from_str(SAMPLE).expect("AppState 反序列化失败");
    let back = serde_json::to_value(&state).expect("AppState 序列化失败");
    let mut diffs = Vec::new();
    json_eq(&original, &back, "$", &mut diffs);
    assert!(diffs.is_empty(), "往返不一致：\n{}", diffs.join("\n"));
}

/// 饱和样本必须真的把 `CountersVM` 的 212 个字段都铺满——否则上面那条断言是空转。
#[test]
fn counters_sample_is_saturated() {
    let original: Value = serde_json::from_str(SAMPLE).expect("夹具不是合法 JSON");
    let counters = original["counters"].as_object().expect("counters 段缺失");
    assert_eq!(counters.len(), 212, "CountersVM 字段数变了，重新生成夹具");
}

/// 可选字段缺省时不得出现在输出里（TS 的 `JSON.stringify` 会省略 undefined）。
#[test]
fn optional_fields_are_omitted_when_absent() {
    let card = CardVM {
        card_id: "CS2_029".into(),
        name: "火球术".into(),
        cost: 4,
        initial: 2,
        remaining: 1,
        ..CardVM::default()
    };
    assert_eq!(
        serde_json::to_string(&card).expect("序列化"),
        r#"{"cardId":"CS2_029","name":"火球术","cost":4,"initial":2,"remaining":1}"#
    );
}

/// `AppState` 里写成 `X | null` 的字段必须**显式输出 null**：
/// preload 的分片合并靠 `'settings' in src` 判断键在不在，跳过会让它失效。
#[test]
fn appstate_nullable_fields_serialize_as_null() {
    let s = serde_json::to_value(AppState::default()).expect("序列化");
    for key in [
        "deck",
        "secrets",
        "grave",
        "board",
        "counters",
        "effects",
        "discover",
        "session",
        "bg",
        "bgPool",
        "metaStats",
        "metaStatsSources",
        "cloud",
    ] {
        assert_eq!(s.get(key), Some(&Value::Null), "{key} 必须显式为 null");
    }
}

/// 混合联合 `'top' | 'bottom' | number` 的 untagged 表达：三种形态都要往返。
#[test]
fn deck_position_union_roundtrips() {
    for (json, expect) in [
        (r#""top""#, DeckPosition::Named(DeckPositionNamed::Top)),
        (
            r#""bottom""#,
            DeckPosition::Named(DeckPositionNamed::Bottom),
        ),
        ("7", DeckPosition::Index(7)),
    ] {
        let v: DeckPosition = serde_json::from_str(json).expect("反序列化");
        assert_eq!(v, expect);
        assert_eq!(serde_json::to_string(&v).expect("序列化"), json);
    }
}

/// `CounterModes` 是 `Record<SpecialCounterId, …>`：57 项、键是 camelCase 字面量、保序。
#[test]
fn counter_modes_cover_all_ids_in_order() {
    let modes = default_counter_modes();
    assert_eq!(modes.len(), 57);
    let json = serde_json::to_value(&modes).expect("序列化");
    let obj = json.as_object().expect("对象");
    assert_eq!(obj.len(), 57);
    let keys: Vec<&str> = obj.keys().map(String::as_str).collect();
    assert_eq!(keys[0], "fatigue");
    assert_eq!(keys[7], "corpsesSpent");
    assert_eq!(keys[53], "libramReduction");
    // B2-21 的新机制计数器追加在末尾：老设置文件缺这三键时由净化器按 auto 补齐
    assert_eq!(&keys[54..], ["herald", "kindred", "rafaam"]);
    assert_eq!(
        obj["fatigue"],
        serde_json::json!({ "mine": "auto", "opp": "auto" })
    );
}

/// 默认设置必须与 `archive/electron-ts:src/main/settings.ts` 的 `defaultSettings` 逐字段一致
///（夹具里的 settings 段就是从那边导出来的；`lang` 依系统 locale 变化，单独排除）。
#[test]
fn default_settings_match_ts() {
    let original: Value = serde_json::from_str(SAMPLE).expect("夹具");
    let mut ts = original["settings"].clone();
    let mut rs = serde_json::to_value(AppSettings::default()).expect("序列化");
    // TS 夹具用 'en-US' 生成（defaultSettings 按 OS locale 选），Rust 的 Default 取 zh-CN
    ts["lang"] = Value::Null;
    rs["lang"] = Value::Null;
    let mut diffs = Vec::new();
    json_eq(&ts, &rs, "settings", &mut diffs);
    assert!(
        diffs.is_empty(),
        "默认设置与 TS 不一致：\n{}",
        diffs.join("\n")
    );
}

/// 逐结构体往返：默认值序列化后必须能原样读回。
macro_rules! roundtrip_default {
    ($($t:ty),+ $(,)?) => {
        #[test]
        fn every_contract_type_roundtrips_its_default() {
            $({
                let v = <$t>::default();
                let s = serde_json::to_string(&v)
                    .unwrap_or_else(|e| panic!("{} 序列化失败：{e}", stringify!($t)));
                let back: $t = serde_json::from_str(&s)
                    .unwrap_or_else(|e| panic!("{} 反序列化失败：{e}（{s}）", stringify!($t)));
                assert_eq!(v, back, "{} 往返不一致", stringify!($t));
            })+
        }
    };
}

roundtrip_default!(
    AppState,
    AppSettings,
    ArenaDeckFrameStat,
    ArenaDeckEntry,
    ArenaOfferCard,
    ArenaOfferVM,
    // WP-4D（F1-06）
    ArenaPackageHintVM,
    ArenaPick,
    // WP-4D（F1-06）
    ArenaRedraftCardVM,
    ArenaRedraftVM,
    ArenaRun,
    ArenaSeasonVM,
    BgBoardCardVM,
    BgBoardSnapVM,
    BgCardRefVM,
    BgDuoBoardVM,
    BgDuoBoardsVM,
    BgHeroPickVM,
    BgHeroVM,
    BgHpCurvePointVM,
    BgMinionTraits,
    BgOppMmrVM,
    BgPoolMinionVM,
    BgPoolTierVM,
    BgPoolVM,
    BgSimContextVM,
    BgSimResultVM,
    BgSimSampleStepVM,
    BgSimSampleVM,
    BgSimTiersVM,
    BgTierUpVM,
    BgVM,
    BoardMinionVM,
    BoardVM,
    CardBuffVM,
    CardDetailVM,
    CardLiteVM,
    CardVM,
    CardsDbFirestone,
    CardsDbRelatedError,
    CardsDbVM,
    CatchupVM,
    CloudArchetypeStat,
    CloudArenaClassRow,
    CloudArenaClassesVM,
    CloudConstructedVM,
    CloudVM,
    CounterSideModes,
    CountersVM,
    CreatedCardVM,
    DeckAnalysis,
    DeckAnalysisRarity,
    DeckAnalysisSideboard,
    DeckAnalysisTypes,
    DeckKnownCardVM,
    DeckRecord,
    DeckRunes,
    DeckVM,
    DipRect,
    DiscoverCardVM,
    DiscoverVM,
    DynamicRelatedBranchVM,
    DynamicRelatedVM,
    EffectVM,
    EffectsVM,
    ExtraWinBounds,
    GameVM,
    GraveCardVM,
    GravePoolBadgeVM,
    GravePoolCardVM,
    GravePoolsVM,
    GraveVM,
    HsVM,
    HsWindowVM,
    MatchBgCombat,
    MatchBgCombatMinion,
    MatchPlayedCard,
    MatchRecord,
    MatchSummary,
    MatchSummaryBg,
    MatchSummaryBgHero,
    MatchSummaryBucket,
    MatchSummaryFacets,
    MatchTimelinePlay,
    MemReaderVM,
    MetaStatEntry,
    MetaStatSourceEntry,
    OppArchetypeVM,
    OppCardVM,
    OppGuessCardVM,
    OppHandCardVM,
    OppHistoryVM,
    OppSummonedVM,
    OppVM,
    OverlayPixelPos,
    OverlayPos,
    OverlayRatioPos,
    OverlaySize,
    OwnHandCardVM,
    PendingMatchWritesVM,
    PossibleCardVM,
    RankDetail,
    RankMedal,
    SavedDeck,
    SecretCardVM,
    SecretVM,
    SessionRecapVM,
    SideboardGroupVM,
    SimMinion,
    SpellSchoolCountVM,
    StoreIssue,
    StreakVM,
);

/// 字面量枚举逐值往返（联合里的每个字面量都要能原样写回）。
#[test]
fn literal_enums_roundtrip_every_value() {
    fn check<T>(values: &[T], expect: &[&str])
    where
        T: serde::Serialize + for<'de> serde::Deserialize<'de> + PartialEq + std::fmt::Debug,
    {
        assert_eq!(values.len(), expect.len());
        for (v, want) in values.iter().zip(expect) {
            let s = serde_json::to_string(v).expect("序列化");
            assert_eq!(s, format!("\"{want}\""));
            let back: T = serde_json::from_str(&s).expect("反序列化");
            assert_eq!(&back, v);
        }
    }

    check(
        &[DeckSource::Auto, DeckSource::Manual, DeckSource::None],
        &["auto", "manual", "none"],
    );
    check(
        &[
            OppHandOrigin::Start,
            OppHandOrigin::Drawn,
            OppHandOrigin::Created,
        ],
        &["start", "drawn", "created"],
    );
    check(
        &[
            DeckKnownSource::Reveal,
            DeckKnownSource::Joust,
            DeckKnownSource::Copied,
            DeckKnownSource::ShuffledByMe,
            DeckKnownSource::Dredge,
        ],
        &["reveal", "joust", "copied", "shuffledByMe", "dredge"],
    );
    check(
        &[GraveKind::Died, GraveKind::Discarded, GraveKind::Milled],
        &["died", "discarded", "milled"],
    );
    check(
        &[EffectKind::Weapon, EffectKind::Quest, EffectKind::Location],
        &["weapon", "quest", "location"],
    );
    check(
        &[
            DynamicRelatedKind::Sideboard,
            DynamicRelatedKind::Affected,
            DynamicRelatedKind::Drawpool,
            DynamicRelatedKind::Oracle,
            DynamicRelatedKind::Genpool,
        ],
        &["sideboard", "affected", "drawpool", "oracle", "genpool"],
    );
    check(
        &[
            OracleKind::Tess,
            OracleKind::Mixtape,
            OracleKind::Held3,
            OracleKind::Fizzle,
            OracleKind::Macaw,
        ],
        &["tess", "mixtape", "held3", "fizzle", "macaw"],
    );
    check(
        &[AffectKind::CostReduce, AffectKind::Buff],
        &["costReduce", "buff"],
    );
    check(
        &[
            PoolSource::Collectible,
            PoolSource::Deck,
            PoolSource::Hand,
            PoolSource::Died,
            PoolSource::OppDied,
            PoolSource::OppDeck,
            PoolSource::OppClass,
            PoolSource::Played,
            PoolSource::OppPlayed,
            PoolSource::Discarded,
        ],
        &[
            "collectible",
            "deck",
            "hand",
            "died",
            "oppDied",
            "oppDeck",
            "oppClass",
            "played",
            "oppPlayed",
            "discarded",
        ],
    );
    check(&[BgSimEngine::Pro, BgSimEngine::Basic], &["pro", "basic"]);
    check(
        &[DamageRangeKind::MinMax, DamageRangeKind::P10P90],
        &["min-max", "p10-p90"],
    );
    check(
        &[BgSimOutcome::Won, BgSimOutcome::Lost, BgSimOutcome::Tied],
        &["won", "lost", "tied"],
    );
    check(
        &[
            BgSimUnknownInput::MyTier,
            BgSimUnknownInput::MyHealth,
            BgSimUnknownInput::MyHero,
            BgSimUnknownInput::OppTier,
            BgSimUnknownInput::OppHealth,
            BgSimUnknownInput::OppHero,
            BgSimUnknownInput::OppGlobalInfo,
        ],
        &[
            "myTier",
            "myHealth",
            "myHero",
            "oppTier",
            "oppHealth",
            "oppHero",
            "oppGlobalInfo",
        ],
    );
    check(
        &[
            BgSimUnsupportedReason::Duo,
            BgSimUnsupportedReason::Trinket,
            BgSimUnsupportedReason::DarkGift,
            BgSimUnsupportedReason::Anomaly,
            BgSimUnsupportedReason::MegaWindfury,
            BgSimUnsupportedReason::Unsupported,
        ],
        &[
            "duo",
            "trinket",
            "dark-gift",
            "anomaly",
            "mega-windfury",
            "unsupported",
        ],
    );
    check(&[BgPoolRemainingDoubt::Duo], &["duo"]);
    check(&[CoinPlay::Coin, CoinPlay::Play], &["coin", "play"]);
    check(&[UnsupportedMode::Mercenaries], &["mercenaries"]);
    check(&[StreakResult::Won, StreakResult::Lost], &["WON", "LOST"]);
    check(
        &[
            StoreKind::Matches,
            StoreKind::Decks,
            StoreKind::Quality,
            StoreKind::Arena,
            StoreKind::Settings,
            StoreKind::Restore,
        ],
        &[
            "matches", "decks", "quality", "arena", "settings", "restore",
        ],
    );
    check(
        &[
            StoreIssueKind::Corrupt,
            StoreIssueKind::ReadError,
            StoreIssueKind::ArchiveFailed,
            StoreIssueKind::PersistFailed,
        ],
        &["corrupt", "read-error", "archive-failed", "persist-failed"],
    );
    check(
        &[
            HsWindowMode::Windowed,
            HsWindowMode::Borderless,
            HsWindowMode::Fullscreen,
            HsWindowMode::Unknown,
        ],
        &["windowed", "borderless", "fullscreen", "unknown"],
    );
    check(
        &[
            CardsDbStatus::Idle,
            CardsDbStatus::Downloading,
            CardsDbStatus::Ready,
            CardsDbStatus::Error,
        ],
        &["idle", "downloading", "ready", "error"],
    );
    check(
        &[
            CardsDbSource::Bundled,
            CardsDbSource::Cache,
            CardsDbSource::Network,
        ],
        &["bundled", "cache", "network"],
    );
    check(&[Lang::ZhCn, Lang::EnUs], &["zh-CN", "en-US"]);
    check(
        &[ProxyMode::System, ProxyMode::Direct, ProxyMode::Manual],
        &["system", "direct", "manual"],
    );
    check(
        &[
            ConstructedRankSlice::LegendDiamond,
            ConstructedRankSlice::Legend,
        ],
        &["legend-diamond", "legend"],
    );
    check(
        &[
            ConstructedTimeSlice::LastPatch,
            ConstructedTimeSlice::PastSeven,
            ConstructedTimeSlice::PastThree,
        ],
        &["last-patch", "past-seven", "past-three"],
    );
    check(&[BgMmrSlice::Mmr100], &["mmr-100"]);
    check(
        &[
            BgTimeSlice::LastPatch,
            BgTimeSlice::PastSeven,
            BgTimeSlice::PastThree,
        ],
        &["last-patch", "past-seven", "past-three"],
    );
    check(
        &[
            ArenaTimeSlice::LastPatch,
            ArenaTimeSlice::CurrentSeason,
            ArenaTimeSlice::Past3,
            ArenaTimeSlice::Past7,
            ArenaTimeSlice::Past20,
        ],
        &[
            "last-patch",
            "current-season",
            "past-3",
            "past-7",
            "past-20",
        ],
    );
    check(
        &[SkinBase::Dark, SkinBase::Light, SkinBase::Auto],
        &["dark", "light", "auto"],
    );
    check(&[SkinBgMode::Color, SkinBgMode::Image], &["color", "image"]);
    check(
        &[SkinBgFit::Cover, SkinBgFit::Contain, SkinBgFit::Tile],
        &["cover", "contain", "tile"],
    );
    check(
        &[SkinClassScheme::Wow, SkinClassScheme::Frame],
        &["wow", "frame"],
    );
    check(
        &[
            SkinSemanticScheme::Default,
            SkinSemanticScheme::Deuteranopia,
            SkinSemanticScheme::Tritanopia,
            SkinSemanticScheme::HighContrast,
        ],
        &["default", "deuteranopia", "tritanopia", "high-contrast"],
    );
    check(&[UiMode::Normal, UiMode::Expert], &["normal", "expert"]);
    check(
        &[CounterVis::Auto, CounterVis::Always, CounterVis::Never],
        &["auto", "always", "never"],
    );
    check(&[MatchSide::Me, MatchSide::Opp], &["me", "opp"]);
    check(
        &[MatchSummaryScope::Active, MatchSummaryScope::All],
        &["active", "all"],
    );
    check(&[ArenaWrKind::Deck, ArenaWrKind::Drawn], &["deck", "drawn"]);
    check(&[ArenaOfferSource::Memory], &["memory"]);
    check(
        &[ArenaStatsMode::Normal, ArenaStatsMode::Underground],
        &["normal", "underground"],
    );
    check(
        &[ArenaMode::Normal, ArenaMode::Underground],
        &["normal", "underground"],
    );
    check(
        &[
            MetaStatSource::Sample,
            MetaStatSource::Local,
            MetaStatSource::Cloud,
        ],
        &["sample", "local", "cloud"],
    );
    check(&[CloudSource::Firestone], &["Firestone"]);
    check(
        &[CatchupPhase::Scan, CatchupPhase::Replay],
        &["scan", "replay"],
    );
    check(
        &[
            OverlayPixelPosKey::OverlayPosDeck,
            OverlayPixelPosKey::OverlayPosOpp,
            OverlayPixelPosKey::OverlayPosBg,
            OverlayPixelPosKey::OverlayPosArena,
            OverlayPixelPosKey::OverlayPosMulligan,
        ],
        &[
            "overlayPosDeck",
            "overlayPosOpp",
            "overlayPosBg",
            "overlayPosArena",
            "overlayPosMulligan",
        ],
    );
    check(
        &[
            OverlayRatioPosKey::OverlayPosStreamerMask,
            OverlayRatioPosKey::OverlayPosStreamerMaskBg,
        ],
        &["overlayPosStreamerMask", "overlayPosStreamerMaskBg"],
    );
    check(
        &TRACKED_MECHANICS,
        &[
            "TAUNT",
            "DEATHRATTLE",
            "DIVINE_SHIELD",
            "POISONOUS",
            "LIFESTEAL",
            "RUSH",
            "CHARGE",
            "STEALTH",
            "SECRET",
            "REBORN",
            "WINDFURY",
            "DISCOVER",
            "OVERLOAD",
            "COMBO",
            "OUTCAST",
            "FORGE",
            "TRADEABLE",
            "TITAN",
        ],
    );
    check(
        &[
            ArenaStatContext::Global,
            ArenaStatContext::Deathknight,
            ArenaStatContext::Demonhunter,
            ArenaStatContext::Druid,
            ArenaStatContext::Hunter,
            ArenaStatContext::Mage,
            ArenaStatContext::Paladin,
            ArenaStatContext::Priest,
            ArenaStatContext::Rogue,
            ArenaStatContext::Shaman,
            ArenaStatContext::Warlock,
            ArenaStatContext::Warrior,
        ],
        &[
            "global",
            "deathknight",
            "demonhunter",
            "druid",
            "hunter",
            "mage",
            "paladin",
            "priest",
            "rogue",
            "shaman",
            "warlock",
            "warrior",
        ],
    );
}
