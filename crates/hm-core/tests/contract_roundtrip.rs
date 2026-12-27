//! 契约类型的 `serde_json` 往返测试。
//!
//! 两层保护：
//!
//! 1. **饱和样本往返**：`tests/fixtures/appstate.sample.json` 是类型化样本 `tests/contract_sample/` 的落盘文本
//!    （`settings` 段 = 出厂值 `AppSettings::default()` + 像素位置的可选 `anchor`（出厂值没有它，
//!    饱和样本补一个以覆盖该路径），其余各段用契约类型逐字段写成「每个可选字段都有值」），
//!    由 `cargo xtask gen-contract-fixture` 重写、`appstate_sample_is_the_typed_sample` 逐字节核对。
//!    反序列化成 [`AppState`] 再序列化回来，必须与原 JSON **逐字段相等**——
//!    字段名拼错会被 serde 当未知字段丢掉，往返比对随即变红。
//! 2. **逐结构体默认值往返**：对下面登记的结构体执行 to_string → from_str，
//!    核对各字段规定的缺省省略、显式 null 与必填输出形态。

use std::path::Path;

use hm_contract::arena_draft::*;
use hm_contract::match_views::*;
use hm_contract::types::*;
use serde_json::Value;

mod contract_sample;

const SAMPLE: &str = include_str!("fixtures/appstate.sample.json");
const SAMPLE_PATH: &str = "tests/fixtures/appstate.sample.json";

/// 出厂设置的冻结夹具，与 hm-app tests/settings_compat.rs 共用，
///（生成方式与维护口径见那边的模块头）。
const FACTORY_DEFAULT_SETTINGS: &str =
    include_str!("../../hm-app/tests/fixtures/factory-default-settings.json");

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

/// 夹具逐字节就是类型化样本（`tests/contract_sample/`）的输出；`HM_CONTRACT_FIXTURE_BLESS=1` 时按样本重写夹具
/// （`cargo xtask gen-contract-fixture` 转调的就是这一条）。
#[test]
fn appstate_sample_is_the_typed_sample() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(SAMPLE_PATH);
    let on_disk = std::fs::read_to_string(&path).ok();
    let layout = on_disk
        .as_deref()
        .and_then(|text| serde_json::from_str::<Value>(text).ok());
    let want = contract_sample::render(layout.as_ref());
    if matches!(
        std::env::var("HM_CONTRACT_FIXTURE_BLESS").as_deref(),
        Ok("1" | "true")
    ) {
        std::fs::write(&path, &want).unwrap_or_else(|e| panic!("写 {SAMPLE_PATH} 失败：{e}"));
        println!(
            "── HM_CONTRACT_FIXTURE_BLESS=1：{SAMPLE_PATH} 已按类型化样本重写，不是一次对拍 ──"
        );
        return;
    }
    let got = on_disk.unwrap_or_else(|| panic!("读 {SAMPLE_PATH} 失败"));
    let diff = got
        .lines()
        .zip(want.lines())
        .enumerate()
        .find(|(_, (g, w))| g != w)
        .map_or_else(
            || {
                format!(
                    "行数不同：夹具 {}，样本 {}",
                    got.lines().count(),
                    want.lines().count()
                )
            },
            |(i, (g, w))| format!("第 {} 行：夹具 {g}，样本 {w}", i + 1),
        );
    assert!(
        got == want,
        "夹具不是类型化样本的输出（改了 tests/contract_sample/ 就用 HM_CONTRACT_FIXTURE_BLESS=1 重写夹具，不手改）：{diff}"
    );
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

/// 饱和样本必须覆盖 `CountersVM` 的 346 个字段。
/// （英雄技能次数 / 友方随从阵亡两对协同旗，312 → 316；
/// 亚基巨怪 / 狡诈的郊狼两枚回合窗口量各带值与协同旗，316 → 324；弃牌数 / 邪能法术数 / 雷弗拉尔三枚各带值与协同旗，324 → 336；动物伙伴一枚带值与协同旗，336 → 340；
/// 2 费打出一枚带值与协同旗，340 → 344；双方最高发掘层级，344 → 346）
#[test]
fn counters_sample_is_saturated() {
    let original: Value = serde_json::from_str(SAMPLE).expect("夹具不是合法 JSON");
    let counters = original["counters"].as_object().expect("counters 段缺失");
    assert_eq!(counters.len(), 346, "CountersVM 字段数变了，重新生成夹具");
    assert_eq!(counters["myExcavateMax"], 4);
    assert_eq!(counters["oppExcavateMax"], 3);
}

/// CardVM 中标为缺省省略的字段，在此样本无值时不写出。
#[test]
fn optional_fields_are_omitted_when_absent() {
    let card = CardVM {
        card_id: "CS2_029".into(),
        dbf_id: 315,
        name: "火球术".into(),
        cost: 4,
        initial: 2,
        remaining: 1,
        ..CardVM::default()
    };
    assert_eq!(
        serde_json::to_string(&card).expect("序列化"),
        r#"{"cardId":"CS2_029","dbfId":315,"name":"火球术","cost":4,"initial":2,"remaining":1}"#
    );
}

/// `AppState` 里写成 `X | null` 的字段必须**显式输出 null**：
/// 分片消费者区分键缺席与显式 null，不能把这些可空字段省略。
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

/// `hs.httpOverlayError` 是可选的结构化字段（`kind` / `port` / `detail`）——饱和样本带着它往返（上面那条），
/// 缺省时不写出、没有这个键的帧照样读得回。
#[test]
fn http_overlay_error_is_an_optional_hs_field() {
    let original: Value = serde_json::from_str(SAMPLE).expect("夹具不是合法 JSON");
    let error = &original["hs"]["httpOverlayError"];
    assert_eq!(error["kind"], "portInUse", "饱和样本要带上它：{error}");
    assert!(
        error["port"].is_u64() && error["detail"].is_string(),
        "{error}"
    );
    assert!(serde_field_names::<HsVM>().contains(&"httpOverlayError"));
    let absent = serde_json::to_value(HsVM::default()).expect("序列化");
    assert!(absent.get("httpOverlayError").is_none(), "缺省不写出");
    let hs: HsVM = serde_json::from_value(serde_json::json!({
        "processRunning": false,
        "updateSourceConfigured": false,
        "httpOverlayReady": false,
    }))
    .expect("没有新键的 hs 照样读得回");
    assert_eq!(hs.http_overlay_error, None);
}

/// Q16：`DynamicRelatedVM.titleKey`（弹层标题的本地化键）可选、驼峰键名；铺满可选字段往返逐字段相等。
#[test]
fn dynamic_related_title_key_roundtrips() {
    assert!(serde_field_names::<DynamicRelatedVM>().contains(&"titleKey"));
    let saturated = serde_json::json!({
        "kind": "genpool",
        "oracleKind": "tess",
        "affectKind": "buff",
        "titleKey": "pop.genPool.title",
        "cards": [],
        "unknownCount": 2,
        "poolSource": "collectible",
        "branches": [],
        "assemble": serde_json::to_value(AssemblePoolVM::default()).expect("序列化"),
    });
    let vm: DynamicRelatedVM = serde_json::from_value(saturated.clone()).expect("反序列化");
    assert_eq!(vm.title_key.as_deref(), Some("pop.genPool.title"));
    let back = serde_json::to_value(&vm).expect("序列化");
    let mut diffs = Vec::new();
    json_eq(&saturated, &back, "$", &mut diffs);
    assert!(diffs.is_empty(), "往返不一致：\n{}", diffs.join("\n"));
    let bare = serde_json::to_value(DynamicRelatedVM::default()).expect("序列化");
    assert!(bare.get("titleKey").is_none(), "缺省不写出");
}

/// 战棋面板与 `bg-pin` 的结构体默认值往返（类型在 `hm_contract::bg_panel`，不在
/// `types` 的全量导入里，单列一条）；可选字段缺省不写出。
#[test]
fn bg_panel_types_roundtrip_their_default() {
    use hm_core::bg::panel::{BgPanelVM, BgPinReply, BgPinRequest, BgShopChipVM};
    fn roundtrip<T>(v: &T) -> String
    where
        T: serde::Serialize + for<'de> serde::Deserialize<'de> + PartialEq + std::fmt::Debug,
    {
        let s = serde_json::to_string(v).expect("序列化");
        let back: T = serde_json::from_str(&s).expect("反序列化");
        assert_eq!(&back, v, "{s}");
        s
    }
    assert_eq!(
        roundtrip(&BgPanelVM::default()),
        r#"{"sub":[],"heroes":[],"pins":{"minions":[],"races":[],"remember":false}}"#
    );
    assert_eq!(roundtrip(&BgPinRequest::default()), r#"{"op":"toggle"}"#);
    assert_eq!(
        roundtrip(&BgPinReply::default()),
        r#"{"ok":false,"pins":{"minions":[],"races":[],"remember":false}}"#
    );
    assert_eq!(
        roundtrip(&BgShopChipVM::default()),
        r#"{"cardId":"","name":"","want":false}"#
    );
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

/// `CounterModes` 是 `Record<SpecialCounterId, …>`：122 项、键是 camelCase 字面量、保序。
#[test]
fn counter_modes_cover_all_ids_in_order() {
    let modes = default_counter_modes();
    assert_eq!(modes.len(), 122);
    let json = serde_json::to_value(&modes).expect("序列化");
    let obj = json.as_object().expect("对象");
    assert_eq!(obj.len(), 122);
    let keys: Vec<&str> = obj.keys().map(String::as_str).collect();
    assert_eq!(keys[0], "fatigue");
    assert_eq!(keys[7], "corpsesSpent");
    assert_eq!(keys[53], "libramReduction");
    // 追加计数器保持登记顺序；旧设置缺少的键由净化器按 auto 补齐。
    assert_eq!(
        &keys[54..],
        [
            "herald",
            "kindred",
            "rafaam",
            "cthunAbilities",
            "deathrattleSummons",
            "minionMana",
            "secretsTriggered",
            "diedAll",
            "bloodRunes",
            "voidSoul",
            "archmage",
            "ysondre",
            "bigSpells",
            "colossus",
            "deathwing",
            "friendlyAttacks",
            "beastsSummoned",
            "golakka",
            "kiljaeden",
            "targetSpells",
            "healed",
            "automaton",
            "jadeDisplay",
            "recruitBuff",
            "protoss",
            "ashalon",
            "leyline",
            "asteroid",
            "comboThisTurn",
            "enemyHeroHitsThisTurn",
            "discarded",
            "felSpells",
            "renferal",
            "animalCompanion",
            "twoMana",
            "darkGifts",
            "windrunnerSisters",
            "animalCompanionAura",
            "bashana",
            "starshipsLaunched",
            "colossusOfTheCold",
            "cthunCost",
            "spellweaversBrilliance",
            "damageTakenThisTurn",
            "tableFlip",
            "queensguard",
            "heroPowerDamage",
            "totemsSummoned",
            "outcast",
            "chainedGuardian",
            "weaponsEquipped",
            "frostSpells",
            "fleshGiant",
            "gardensGrace",
            "shirvallah",
            "lightray",
            "thirstyDrifter",
            "overloadCardsPlayed",
            "overdraft",
            "spellsOnFriendly",
            "nonClassCardsAddedToHand",
            "damageToOpponentThisTurn",
            "bolner",
            "bonelordFrostwhisper",
            "hodir",
            "freebird",
            "kaelthasSpellCycle",
            "crashOfThunder",
        ]
    );
    assert_eq!(
        obj["fatigue"],
        serde_json::json!({ "mine": "auto", "opp": "auto" })
    );
}

/// 默认设置与冻结的出厂设置夹具逐字段比较，
///（`lang` 依系统 locale 变化，单独排除）。
///
/// 对照的是默认设置夹具，不是饱和样本；后者为覆盖可选 anchor 而补充值。
/// 出厂像素位置没有 anchor；样本与出厂值的关系由另一用例核对。
#[test]
fn default_settings_match_factory_snapshot() {
    let mut factory: Value = serde_json::from_str(FACTORY_DEFAULT_SETTINGS).expect("出厂设置夹具");
    let mut rs = serde_json::to_value(AppSettings::default()).expect("序列化");
    // 出厂快照采用 zh-CN，启动语言可以跟随系统，因此语言独立于这里的结构对拍。
    factory["lang"] = Value::Null;
    rs["lang"] = Value::Null;
    let mut diffs = Vec::new();
    json_eq(&factory, &rs, "settings", &mut diffs);
    assert!(
        diffs.is_empty(),
        "默认设置与出厂快照不一致：\n{}",
        diffs.join("\n")
    );
}

/// 饱和样本的 settings 段 = 出厂值 + 像素位置的 `anchor`（类型化样本 `tests/contract_sample/` 的
/// `settings`），除此之外一个值都不许漂：否则样本往返测的就不是用户真拿到的那套设置。
#[test]
fn sample_settings_are_defaults_plus_saturated_anchors() {
    let original: Value = serde_json::from_str(SAMPLE).expect("夹具");
    let mut sample = original["settings"].clone();
    let mut anchored = Vec::new();
    for (key, value) in sample.as_object_mut().expect("settings 段是对象") {
        if let Some(pos) = value.as_object_mut() {
            if pos.remove("anchor").is_some() {
                anchored.push(key.clone());
            }
        }
    }
    assert!(
        !anchored.is_empty(),
        "饱和样本的像素位置一个 anchor 都没有：D-7 的可选字段没被往返覆盖"
    );
    let mut factory: Value = serde_json::from_str(FACTORY_DEFAULT_SETTINGS).expect("出厂设置夹具");
    factory["lang"] = Value::Null;
    sample["lang"] = Value::Null;
    let mut diffs = Vec::new();
    json_eq(&factory, &sample, "settings", &mut diffs);
    assert!(
        diffs.is_empty(),
        "饱和样本的 settings 段（剔除 {anchored:?} 的 anchor 后）与出厂值不一致：\n{}",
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
    ArenaLegendaryBucketCardVM,
    ArenaLegendaryBucketVM,
    ArenaOfferCard,
    ArenaOfferVM,
    ArenaPackageHintVM,
    ArenaPick,
    ArenaRedraftCardVM,
    ArenaRedraftVM,
    ArenaRun,
    ArenaRunTally,
    ArenaSeasonVM,
    ArenaSideboardEntry,
    AssembleComponentVM,
    BgBoardCardVM,
    BgBoardSnapVM,
    BgCardRefVM,
    BgDuoBoardVM,
    BgDuoBoardsVM,
    BgHeroPickVM,
    BgHeroVM,
    BgHpCurvePointVM,
    BgOppMmrVM,
    BgPoolMinionVM,
    BgPoolTierVM,
    BgPoolVM,
    BgTierUpVM,
    BgVM,
    BoardMinionVM,
    BoardVM,
    CardBuffVM,
    CardDetailVM,
    CardDynamicPartVM,
    CardLiteVM,
    CardQueryContext,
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
    HotkeyRegisterFailure,
    HostErrorVM,
    HsVM,
    HsWindowVM,
    IngestIssue,
    MatchBgCombat,
    MatchBgCombatMinion,
    MatchPlayedCard,
    MatchRecord,
    // 分享图数字 / 分桶条行
    BgPlaceHeadlineVM,
    MatchShareBgHeroVM,
    MatchShareCardVM,
    WlBarRowVM,
    // 战绩页逐局序列 / 图表数值 / 单局留牌对比 / 可读段位
    MatchBgOnlyMetricsVM,
    MatchBgRatingSeriesVM,
    MatchMonthBarVM,
    MatchMonthTrendVM,
    MatchMulliganViewVM,
    MatchRankPointVM,
    MatchRankSeriesVM,
    MatchRatingCurveVM,
    MatchRatingPointVM,
    MatchRatingStatsVM,
    MulliganDecisionVM,
    RankLabelVM,
    TrendTickVM,
    // 战绩投影：四宫格行、战棋统计卡与原型对阵格。
    MatchBarRowsVM,
    MatchBgHeroRowVM,
    MatchBgBucketStatsVM,
    MatchBgStatsVM,
    ArchetypeCellVM,
    MatchSummary,
    MatchSummaryBg,
    MatchSummaryBgHero,
    MatchSummaryBucket,
    MatchSummaryFacets,
    MatchTimelinePlay,
    MemReaderVM,
    MetaStatEntry,
    MetaStatSourceEntry,
    NetHealthVM,
    OppArchetypeVM,
    OppCardVM,
    OppGuessCardVM,
    OppHandCardVM,
    OppHistoryVM,
    OppSummonedVM,
    OppVM,
    OverlayPixelPos,
    OverlayRatioPos,
    OverlaySize,
    PendingMatchWritesVM,
    PossibleCardVM,
    RankDetail,
    RankMedal,
    SavedDeck,
    SecretCardVM,
    SecretVM,
    SessionRecapVM,
    SideboardGroupVM,
    SpellSchoolCountVM,
    // 主窗壳的宿主 VM
    StatusGroupHealthVM,
    StatusHealthRowVM,
    StatusHealthVM,
    StatusPillVM,
    StatusVM,
    // 状态页整页与首启引导
    UiText,
    // 对手手牌入手回合与对手面板
    hm_core::opp_panel::OppHandTurnLabelVM,
    hm_core::opp_panel::OppSubChipVM,
    hm_core::opp_panel::OppPanelSectionsVM,
    hm_core::opp_panel::OppSecretsVM,
    hm_core::opp_panel::OppPanelVM,
    // 对手面板推测分节的键值提示一行（OppPanelVM.guessTip）
    hm_core::opp_panel::OppKvRowVM,
    StatusActionVM,
    StatusPageRowVM,
    StatusPageGroupVM,
    StatusHeroVM,
    StatusSessionMetricVM,
    StatusSessionVM,
    StatusToastVM,
    StatusPageVM,
    OnboardStepVM,
    OnboardToggleVM,
    OnboardingVM,
    StoreIssue,
    StreakVM,
    // 竞技场选秀悬浮层
    ArenaDraftStatVM,
    ArenaDraftWidgetVM,
    ArenaDraftStageVM,
    ArenaDraftRowVM,
    ArenaDraftRedraftRowVM,
    ArenaDraftRedraftVM,
    ArenaDraftListVM,
    ArenaDraftVM,
    // 卡组面板的逐行口径与面板级 VM
    hm_core::deck_panel::DrawWithinVM,
    hm_core::deck_panel::DrawOddsVM,
    hm_core::deck_panel::CardMetaVM,
    hm_core::deck_panel::MetaNotesVM,
    hm_core::deck_panel::PanelAlertVM,
    hm_core::deck_panel::SessionPillRowVM,
    hm_core::deck_panel::SessionPillVM,
    hm_core::deck_panel::DeckPanelVM,
);

/// 字面量枚举逐值往返（联合里的每个字面量都要能原样写回）。
#[test]
fn literal_enums_roundtrip_every_value() {
    fn check_listed<T>(values: &[T], expect: &[&str])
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
    /// 派生 `Deserialize` 的枚举：列表还必须恰好覆盖 serde 的全部线上变体，枚举加了变体而这里没跟上即红。
    fn check<T>(values: &[T], expect: &[&str])
    where
        T: serde::Serialize + for<'de> serde::Deserialize<'de> + PartialEq + std::fmt::Debug,
    {
        let mut listed = expect.to_vec();
        listed.sort_unstable();
        let mut wire = serde_variant_names::<T>().to_vec();
        wire.sort_unstable();
        assert_eq!(
            listed,
            wire,
            "{} 的逐值列表与线上变体不一致",
            std::any::type_name::<T>()
        );
        check_listed(values, expect);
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
            DeckKnownSource::PlacedByEffect,
        ],
        &[
            "reveal",
            "joust",
            "copied",
            "shuffledByMe",
            "dredge",
            "placedByEffect",
        ],
    );
    check(
        &[GraveKind::Died, GraveKind::Discarded, GraveKind::Milled],
        &["died", "discarded", "milled"],
    );
    check(
        &[
            EffectKind::Weapon,
            EffectKind::Quest,
            EffectKind::Location,
            EffectKind::Permanent,
            EffectKind::Conditional,
            EffectKind::Temporary,
            EffectKind::Objective,
        ],
        &[
            "weapon",
            "quest",
            "location",
            "permanent",
            "conditional",
            "temporary",
            "objective",
        ],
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
    // 线上名即短因键 `err.kind.<kind>` 的后缀
    check(
        &[
            ErrKind::Perm,
            ErrKind::Busy,
            ErrKind::Disk,
            ErrKind::Timeout,
            ErrKind::Net,
            ErrKind::Missing,
            ErrKind::Other,
        ],
        &["perm", "busy", "disk", "timeout", "net", "missing", "other"],
    );
    check(
        &[
            PoolSource::SecretsTriggered,
            PoolSource::Collectible,
            PoolSource::Deck,
            PoolSource::Hand,
            PoolSource::Died,
            PoolSource::OppDied,
            PoolSource::OppDeck,
            PoolSource::OppClass,
            PoolSource::Played,
            PoolSource::Cast,
            PoolSource::OppPlayed,
            PoolSource::OppCast,
            PoolSource::Discarded,
            PoolSource::StartingHand,
        ],
        &[
            "secretsTriggered",
            "collectible",
            "deck",
            "hand",
            "died",
            "oppDied",
            "oppDeck",
            "oppClass",
            "played",
            "cast",
            "oppPlayed",
            "oppCast",
            "discarded",
            "startingHand",
        ],
    );
    check(&[CoinPlay::Coin, CoinPlay::Play], &["coin", "play"]);
    check(
        &[UnsupportedMode::Mercenaries, UnsupportedMode::Duos],
        &["mercenaries", "duos"],
    );
    check(&[StreakResult::Won, StreakResult::Lost], &["WON", "LOST"]);
    check(
        &[
            StoreKind::Matches,
            StoreKind::Decks,
            StoreKind::Quality,
            StoreKind::Arena,
            StoreKind::Settings,
            StoreKind::Restore,
            StoreKind::Config,
        ],
        &[
            "matches", "decks", "quality", "arena", "settings", "restore", "config",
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
    // 热键注册失败的原因（缺省 = 系统拒绝，只有「与本应用另一项重复」写出）
    check(&[HotkeyFailureReason::Duplicate], &["duplicate"]);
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
    // 胜率色阶（字面量即渲染层 CSS 类名）
    check(
        &[WrTone::High, WrTone::Mid, WrTone::Low],
        &["wr-high", "wr-mid", "wr-low"],
    );
    // 天梯五段（字面量即 locales 的 `rank.<tier>`）
    check(
        &[
            RankTier::Bronze,
            RankTier::Silver,
            RankTier::Gold,
            RankTier::Platinum,
            RankTier::Diamond,
        ],
        &["bronze", "silver", "gold", "platinum", "diamond"],
    );
    // 状态行色档 / 本地化数值格式 / 修复动作种类 / 会话桶
    check(
        &[
            StatusTone::Ok,
            StatusTone::Info,
            StatusTone::Warn,
            StatusTone::Err,
            StatusTone::Unknown,
        ],
        &["ok", "info", "warn", "err", "unknown"],
    );
    check(
        &[
            UiTextFormat::LocalTime,
            UiTextFormat::Clock,
            UiTextFormat::Bytes,
        ],
        &["localTime", "clock", "bytes"],
    );
    check(
        &[
            StatusActionKind::DeepLink,
            StatusActionKind::RepickHsPath,
            StatusActionKind::Recheck,
            StatusActionKind::CopyLogConfig,
            StatusActionKind::EnableOverlay,
            StatusActionKind::UnlockOverlay,
            StatusActionKind::TogglePreview,
            StatusActionKind::RefreshCards,
            StatusActionKind::Explain,
            StatusActionKind::ExportDiagnostics,
            StatusActionKind::OpenBackups,
            StatusActionKind::OpenDataDir,
            StatusActionKind::OpenAbout,
            StatusActionKind::OpenArchetypes,
            StatusActionKind::RetryMemoryReader,
        ],
        &[
            "deepLink",
            "repickHsPath",
            "recheck",
            "copyLogConfig",
            "enableOverlay",
            "unlockOverlay",
            "togglePreview",
            "refreshCards",
            "explain",
            "exportDiagnostics",
            "openBackups",
            "openDataDir",
            "openAbout",
            "openArchetypes",
            "retryMemoryReader",
        ],
    );
    check(
        &[SessionBgBucket::Solo, SessionBgBucket::Duo],
        &["solo", "duo"],
    );
    // 计数徽章小节（`match` 即悬浮层旧名 `game`）
    {
        use hm_core::counters::badges::CounterBadgeTone;
        check(
            &[
                CounterBadgeTone::Turn,
                CounterBadgeTone::Match,
                CounterBadgeTone::Resource,
                CounterBadgeTone::Tribe,
                CounterBadgeTone::Card,
            ],
            &["turn", "match", "resource", "tribe", "card"],
        );
    }
    // 竞技场选秀舞台 / 列表的分支与舞台格类名（字面量即 CSS 类名）
    check(
        &[
            ArenaDraftStageKind::Offer,
            ArenaDraftStageKind::Redraft,
            ArenaDraftStageKind::Miss,
        ],
        &["offer", "redraft", "miss"],
    );
    check(
        &[
            ArenaDraftListKind::Offer,
            ArenaDraftListKind::Ready,
            ArenaDraftListKind::Redraft,
            ArenaDraftListKind::Waiting,
        ],
        &["offer", "ready", "redraft", "waiting"],
    );
    check(
        &[
            ArenaStatTone::ImpactPos,
            ArenaStatTone::ImpactNeg,
            ArenaStatTone::ImpactMid,
            ArenaStatTone::TierS,
            ArenaStatTone::TierA,
            ArenaStatTone::TierB,
            ArenaStatTone::TierC,
            ArenaStatTone::TierD,
            ArenaStatTone::TierE,
        ],
        &[
            "impact-pos",
            "impact-neg",
            "impact-mid",
            "tier-s",
            "tier-a",
            "tier-b",
            "tier-c",
            "tier-d",
            "tier-e",
        ],
    );
    check(
        &[AssemblePoolSort::Appearance, AssemblePoolSort::PickRate],
        &["appearance", "pickRate"],
    );
    check(
        &[
            MulliganLingerMode::Off,
            MulliganLingerMode::Sec5,
            MulliganLingerMode::Sec10,
            MulliganLingerMode::Persist,
        ],
        &["off", "5", "10", "persist"],
    );
    check(
        &[
            MulliganCoinFilter::Auto,
            MulliganCoinFilter::Play,
            MulliganCoinFilter::Coin,
            MulliganCoinFilter::All,
        ],
        &["auto", "play", "coin", "all"],
    );
    check(
        &[MulliganOppFilter::Current, MulliganOppFilter::All],
        &["current", "all"],
    );
    check(
        &[
            MulliganDataSource::Both,
            MulliganDataSource::Community,
            MulliganDataSource::Personal,
        ],
        &["both", "community", "personal"],
    );
    check(
        &[
            OppArenaLegendaryBucketsMode::Collapsed,
            OppArenaLegendaryBucketsMode::Expanded,
            OppArenaLegendaryBucketsMode::Off,
        ],
        &["collapsed", "expanded", "off"],
    );
    // 对手手牌来源 / 入手回合、墓地机制池、副标题 chip
    {
        use hm_core::opp_panel::{GravePoolKey, OppHandSource, OppHandTurnKind, OppSubChipKind};
        check(
            &[
                OppHandSource::Start,
                OppHandSource::Drawn,
                OppHandSource::Created,
                OppHandSource::Stolen,
                OppHandSource::Recovered,
            ],
            &["start", "drawn", "created", "stolen", "recovered"],
        );
        check(
            &[OppHandTurnKind::Start, OppHandTurnKind::Turn],
            &["start", "turn"],
        );
        check(
            &[
                GravePoolKey::Resurrect,
                GravePoolKey::Deathrattle,
                GravePoolKey::Murloc,
            ],
            &["resurrect", "deathrattle", "murloc"],
        );
        check(
            &[
                OppSubChipKind::Klass,
                OppSubChipKind::Name,
                OppSubChipKind::Archetype,
                OppSubChipKind::History,
            ],
            &["klass", "name", "archetype", "history"],
        );
    }
    // 胜率来源注记
    {
        use hm_core::deck_panel::MetaNoteKind;
        check(
            &[
                MetaNoteKind::Sample,
                MetaNoteKind::Cloud,
                MetaNoteKind::CloudUnsliced,
            ],
            &["sample", "cloud", "cloudUnsliced"],
        );
    }
    // 战棋面板的置顶类 / 命令动作 / 头部胶囊 / 名次色档 / 上次战斗的列
    {
        use hm_core::bg::panel::{BgCombatSide, BgPinKind, BgPinOp, BgPlaceTone, BgSubChipKind};
        check(
            &[
                BgPinKind::Minion,
                BgPinKind::Race,
                BgPinKind::Tier,
                BgPinKind::Mechanic,
            ],
            &["minion", "race", "tier", "mechanic"],
        );
        check(
            &[BgPinOp::Toggle, BgPinOp::Remember],
            &["toggle", "remember"],
        );
        check(
            &[
                BgSubChipKind::Turn,
                BgSubChipKind::Tier,
                BgSubChipKind::Gold,
                BgSubChipKind::Deity,
            ],
            &["turn", "tier", "gold", "deity"],
        );
        check(
            &[BgPlaceTone::Top1, BgPlaceTone::Top4, BgPlaceTone::Bottom],
            &["top1", "top4", "bottom"],
        );
        check(
            &[
                BgCombatSide::Mine,
                BgCombatSide::MyTeammate,
                BgCombatSide::Opp,
                BgCombatSide::OppTeammate,
            ],
            &["mine", "myTeammate", "opp", "oppTeammate"],
        );
    }
    // 战棋场均名次色档，字面量用于渲染层形状类名。
    check(
        &[PlaceTone::Good, PlaceTone::Neutral, PlaceTone::Bad],
        &["good", "neutral", "bad"],
    );
    // 状态页分组 / 行档位 / 汇总档位
    check(
        &[
            StatusGroup::Game,
            StatusGroup::Data,
            StatusGroup::Integrations,
            StatusGroup::System,
        ],
        &["game", "data", "integrations", "system"],
    );
    check(
        &[
            StatusRowKind::Err,
            StatusRowKind::Warn,
            StatusRowKind::Unknown,
        ],
        &["err", "warn", "unknown"],
    );
    check(
        &[
            StatusHealthKind::Ok,
            StatusHealthKind::Warn,
            StatusHealthKind::Err,
        ],
        &["ok", "warn", "err"],
    );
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
    // 手写 `Deserialize` 按 `TRACKED_MECHANICS` 解码，值域就是这张表，serde 报不出变体表
    check_listed(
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
            "BATTLECRY",
            "CHOOSE_ONE",
            "INSPIRE",
            "OVERHEAL",
            "SPELLPOWER",
            "CANT_ATTACK",
            "HONORABLE_KILL",
            "FRENZY",
            "ELUSIVE",
            "MAGNETIC",
            "ECHO",
            "FREEZE",
            "COLOSSAL",
            "ENRAGED",
            "START_OF_GAME_KEYWORD",
            "INFUSE",
            "TWINSPELL",
            "EXCAVATE",
            "QUICKDRAW",
            "CORRUPT",
            "CORRUPTED_CARD",
            "SIDE_QUEST",
            "QUEST",
            "SILENCE",
            "STARSHIP_PIECE",
            "SPELLBURST",
            "GIGANTIFY",
            "MINIATURIZE",
            "MANATHIRST",
            "DREDGE",
            "OVERKILL",
            "MEGA_WINDFURY",
            "REWIND",
            "KINDRED",
            "HERALD",
            "FINALE",
            "QUESTLINE",
            "FABLED",
            "FABLED_PLUS",
            "PREPARE",
            "TOURIST",
            "SHATTER",
            "CASTS_WHEN_DRAWN",
            "DORMANT",
            "IMMUNE",
            "IMMUNE_WHILE_ATTACKING",
            "ADAPT",
            "RECRUIT",
            "IMBUE",
            "ASSEMBLE",
            "INVOKE",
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

/// serde 派生的 `Deserialize` 把结构体的全部线上字段名（按 `rename_all` 改名后、含别名）交给
/// `Deserializer::deserialize_struct`；这个反序列化器只记下它们就报错收工——不靠夹具、不手抄就拿到完整的键集。
struct FieldNamesOf<'a>(&'a mut Option<&'static [&'static str]>);

impl<'de> serde::Deserializer<'de> for FieldNamesOf<'_> {
    type Error = serde::de::value::Error;

    fn deserialize_any<V: serde::de::Visitor<'de>>(self, _: V) -> Result<V::Value, Self::Error> {
        Err(serde::de::Error::custom("只认结构体"))
    }

    fn deserialize_struct<V: serde::de::Visitor<'de>>(
        self,
        _: &'static str,
        fields: &'static [&'static str],
        _: V,
    ) -> Result<V::Value, Self::Error> {
        *self.0 = Some(fields);
        Err(serde::de::Error::custom("字段名已记下"))
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map enum identifier ignored_any
    }
}

/// 派生 `Deserialize` 的结构体的线上字段名（无 `flatten` 时 serde 走 `deserialize_struct`）。
fn serde_field_names<T: serde::de::DeserializeOwned>() -> &'static [&'static str] {
    let mut fields = None;
    let probe = T::deserialize(FieldNamesOf(&mut fields));
    assert!(probe.is_err(), "探针反序列化器不产出值");
    fields.expect(
        "派生的 Deserialize 经 deserialize_struct 报出字段表（有 flatten 时走 map，这里不适用）",
    )
}

/// 同一手法用于枚举：派生的 `Deserialize` 把全部线上变体名（按 `rename` 改名后）交给
/// `Deserializer::deserialize_enum`，这里只记下它们就报错收工。
struct VariantNamesOf<'a>(&'a mut Option<&'static [&'static str]>);

impl<'de> serde::Deserializer<'de> for VariantNamesOf<'_> {
    type Error = serde::de::value::Error;

    fn deserialize_any<V: serde::de::Visitor<'de>>(self, _: V) -> Result<V::Value, Self::Error> {
        Err(serde::de::Error::custom("只认枚举"))
    }

    fn deserialize_enum<V: serde::de::Visitor<'de>>(
        self,
        _: &'static str,
        variants: &'static [&'static str],
        _: V,
    ) -> Result<V::Value, Self::Error> {
        *self.0 = Some(variants);
        Err(serde::de::Error::custom("变体名已记下"))
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map struct identifier ignored_any
    }
}

/// 派生 `Deserialize` 的枚举的线上变体名（手写的 `Deserialize` 不走 `deserialize_enum`，拿不到）。
fn serde_variant_names<T: serde::de::DeserializeOwned>() -> &'static [&'static str] {
    let mut variants = None;
    let probe = T::deserialize(VariantNamesOf(&mut variants));
    assert!(probe.is_err(), "探针反序列化器不产出值");
    variants.unwrap_or_else(|| {
        panic!(
            "{} 没有经 deserialize_enum 报出变体表；手写 Deserialize 的枚举改用 check_listed",
            std::any::type_name::<T>()
        )
    })
}

/// 饱和样本的**顶层**也必须饱和——`AppState` 的每个线上键都在、且值不是 `null`。
/// 主窗投影的归类守卫（hm-ui `app::frame` 的 `every_app_state_field_is_classified`）从「样本反序列化再序列化」取顶层键：
/// 带 `skip_serializing_if` 的新字段在样本里缺席时序列化后键就消失，守卫照样绿；可空字段写成 `null` 时上面的往返用例
/// 也覆盖不到它的子树。键集取自 serde 自己的字段表（[`serde_field_names`]），`AppState` 加字段而样本没跟上即红。
#[test]
fn appstate_sample_is_saturated_at_the_top_level() {
    let original: Value = serde_json::from_str(SAMPLE).expect("夹具不是合法 JSON");
    let sample = original.as_object().expect("夹具顶层是对象");
    let fields = serde_field_names::<AppState>();
    assert!(
        fields.len() >= 32,
        "AppState 字段表读少了：{}",
        fields.len()
    );
    let missing: Vec<&str> = fields
        .iter()
        .copied()
        .filter(|k| sample.get(*k).is_none_or(Value::is_null))
        .collect();
    assert!(
        missing.is_empty(),
        "饱和样本缺这些顶层键或值为 null（在 tests/contract_sample/ 补上，再 `cargo xtask gen-contract-fixture` 重写夹具）：{missing:?}"
    );
    let extra: Vec<&String> = sample
        .keys()
        .filter(|k| !fields.contains(&k.as_str()))
        .collect();
    assert!(
        extra.is_empty(),
        "样本里有 AppState 没有的顶层键：{extra:?}"
    );
}
