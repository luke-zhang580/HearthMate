//! 契约里的单元变体枚举：线上是变体名字符串（或只有一个键、值为 null 的对象），按名字表读出下标再取变体。
//! derive 给每个枚举各编一份变体分派与 `deserialize_enum`；这里共用一个读取函数，每个枚举只留名字表与一次取值。
//! 名字表与契约的 `#[serde(rename…)]` 逐项一致：用例拿 derive 对拍，未知名字的报错列出 derive 的全部变体名，两边逐字相同。

use hm_contract::arena_draft::{
    ArenaDraftCondition, ArenaDraftListKind, ArenaDraftStageKind, ArenaStatTone,
};
use hm_contract::badges::CounterBadgeTone;
use hm_contract::bg::{BgOfferKind, SessionBgBucket};
use hm_contract::bg_panel::{BgCombatSide, BgPinKind, BgPlaceTone, BgSubChipKind};
use hm_contract::counters::{CounterSide, SpecialCounterId};
use hm_contract::deck_panel::{MetaNoteKind, MyOtherTag};
use hm_contract::ipc::{
    ArchetypeOrigin, ArenaModeSetResult, ArenaRecordTone, DraftSkipReason, RestoreEntryKind,
    TwitchAuthPhase,
};
use hm_contract::match_views::PlaceTone;
use hm_contract::opp_panel::{GravePoolKey, OppHandSource, OppHandTurnKind, OppSubChipKind};
use hm_contract::overlay::{OverlayFoldKey, OverlayHotkeyAction, OverlayPhase, OverlayScene};
use hm_contract::overlay_stage::OppHandMarkerBadge;
use hm_contract::presentation::UiTextFormat;
use hm_contract::settings_ui::{
    SettingButtonVariant, SettingGroup, SettingNormalWhen, SettingRowMode, SettingRowTag,
};
use hm_contract::skin::{SkinIssueCode, SkinTone};
use hm_contract::types::{
    AffectKind, ArenaMode, ArenaOfferSource, ArenaStatContext, ArenaStatsMode, ArenaWrKind,
    AssemblePoolSort, CardDetailStats, CardsDbStatus, CoinPlay, CounterVis, DeckKnownSource,
    DeckSource, DynamicRelatedKind, EffectKind, GraveKind, HighlightTargetZone,
    HotkeyFailureReason, HttpOverlayErrorKind, IcebeltDrawHint, MatchSide, MatchSummaryScope,
    MulliganAdvice, MulliganLingerMode, OppArenaLegendaryBucketsMode, OppHandCostKind,
    OppHandOrigin, OracleKind, OverlayAnchorEdge, OverlayCountersLayout, PoolSource, RankTier,
    SkinBase, SkinBgFit, SkinBgMode, SkinClassScheme, SkinSemanticScheme, StatusActionKind,
    StatusGroup, StatusHealthKind, StatusTone, StreakResult, TrackedMechanic, UiMode, WrTone,
    TRACKED_MECHANICS,
};
use serde::de::{Error as _, Unexpected};
use serde_json::{Error, Value};

use crate::value_de::{invalid_type, seq_with};

/// 专用计数器编号：仅收线上名字符串，与手写 `Deserialize` 同口径。
#[inline(never)]
pub(crate) fn special_counter_id(v: &Value) -> Result<SpecialCounterId, Error> {
    match v {
        Value::String(s) => SpecialCounterId::from_key(s)
            .ok_or_else(|| Error::invalid_value(Unexpected::Str(s), &"a special counter id")),
        other => Err(invalid_type(other, &"a special counter id")),
    }
}

/// 卡牌机制标记：仅收线上名字符串，与手写 `Deserialize` 同口径。
#[inline(never)]
pub(crate) fn tracked_mechanic(v: &Value) -> Result<TrackedMechanic, Error> {
    match v {
        Value::String(s) => TRACKED_MECHANICS
            .into_iter()
            .find(|m| m.as_str() == s)
            .ok_or_else(|| Error::invalid_value(Unexpected::Str(s), &"a supported card mechanic")),
        other => Err(invalid_type(other, &"a supported card mechanic")),
    }
}

#[inline(never)]
pub(crate) fn tracked_mechanics(v: &Value) -> Result<Vec<TrackedMechanic>, Error> {
    seq_with(v, tracked_mechanic)
}

/// 单元变体在 `names` 里的下标，口径同 derive 经 `ObjDe::deserialize_enum`：字符串即变体名；对象须恰有一个键，键是变体名、
/// 值须为 null；其余报错。先认变体名再看值，报错文案与 derive 相同。
fn variant(v: &Value, names: &'static [&'static str]) -> Result<usize, Error> {
    let (name, payload) = match v {
        Value::String(s) => (s.as_str(), None),
        Value::Object(map) => {
            let mut entries = map.iter();
            match (entries.next(), entries.next()) {
                (Some((key, value)), None) => (key.as_str(), Some(value)),
                _ => {
                    return Err(Error::invalid_value(
                        Unexpected::Map,
                        &"map with a single key",
                    ))
                }
            }
        }
        other => return Err(invalid_type(other, &"string or map")),
    };
    let index = names
        .iter()
        .position(|n| *n == name)
        .ok_or_else(|| Error::unknown_variant(name, names))?;
    match payload {
        None | Some(Value::Null) => Ok(index),
        Some(other) => Err(invalid_type(other, &"unit")),
    }
}

/// 每个枚举一个读取函数：名字与变体按契约的声明顺序成对写出。
macro_rules! unit_enums {
    ($($read:ident: $ty:ty { $($wire:literal => $variant:ident),+ $(,)? })+) => {
        $(
            pub(crate) fn $read(v: &Value) -> Result<$ty, Error> {
                Ok([$(<$ty>::$variant),+][variant(v, &[$($wire),+])?])
            }
        )+

        #[cfg(test)]
        const PARITY: &[fn()] = &[$(|| tests::check(stringify!($read), $read, &[$($wire),+])),+];
    };
}

unit_enums! {
    affect_kind: AffectKind { "costReduce" => CostReduce, "buff" => Buff }
    archetype_origin: ArchetypeOrigin {
        "none" => None, "bundled" => Bundled, "user" => User, "refreshed" => Refreshed,
    }
    arena_draft_condition: ArenaDraftCondition {
        "weaponSlot" => WeaponSlot, "heroAttackBonus" => HeroAttackBonus,
        "discoverThenCast" => DiscoverThenCast, "randomPirate" => RandomPirate,
        "obtainCoin" => ObtainCoin, "holdCoin" => HoldCoin, "upgradeCoin" => UpgradeCoin,
        "generateOutcast" => GenerateOutcast, "drawOutcast" => DrawOutcast,
        "provideTreant" => ProvideTreant,
        "controlMech" => ControlMech, "controlMurloc" => ControlMurloc,
        "obtainEnemyTargetSpell" => ObtainEnemyTargetSpell,
        "targetEnemyWithQuickdraw" => TargetEnemyWithQuickdraw,
        "targetEnemyWithoutQuickdraw" => TargetEnemyWithoutQuickdraw,
    }
    arena_draft_list_kind: ArenaDraftListKind {
        "offer" => Offer, "redraft" => Redraft, "ready" => Ready, "waiting" => Waiting,
    }
    arena_draft_stage_kind: ArenaDraftStageKind {
        "offer" => Offer, "redraft" => Redraft, "miss" => Miss,
    }
    arena_stat_tone: ArenaStatTone {
        "impact-pos" => ImpactPos, "impact-neg" => ImpactNeg, "impact-mid" => ImpactMid,
        "tier-s" => TierS, "tier-a" => TierA, "tier-b" => TierB,
        "tier-c" => TierC, "tier-d" => TierD, "tier-e" => TierE,
    }
    bg_combat_side: BgCombatSide {
        "mine" => Mine, "myTeammate" => MyTeammate, "opp" => Opp, "oppTeammate" => OppTeammate,
    }
    bg_offer_kind: BgOfferKind { "trinket" => Trinket, "darkGift" => DarkGift }
    bg_pin_kind: BgPinKind {
        "minion" => Minion, "race" => Race, "tier" => Tier, "mechanic" => Mechanic,
    }
    bg_place_tone: BgPlaceTone { "top1" => Top1, "top4" => Top4, "bottom" => Bottom }
    bg_sub_chip_kind: BgSubChipKind {
        "turn" => Turn, "tier" => Tier, "gold" => Gold, "deity" => Deity,
    }
    arena_mode: ArenaMode { "normal" => Normal, "underground" => Underground }
    opp_arena_legendary_buckets_mode: OppArenaLegendaryBucketsMode {
        "collapsed" => Collapsed, "expanded" => Expanded, "off" => Off,
    }
    arena_mode_set_result: ArenaModeSetResult {
        "ok" => Ok, "unchanged" => Unchanged, "notFound" => NotFound,
    }
    arena_offer_source: ArenaOfferSource { "memory" => Memory }
    arena_record_tone: ArenaRecordTone { "ok" => Good, "err" => Bad }
    arena_stat_context: ArenaStatContext {
        "global" => Global, "deathknight" => Deathknight, "demonhunter" => Demonhunter,
        "druid" => Druid, "hunter" => Hunter, "mage" => Mage, "paladin" => Paladin,
        "priest" => Priest, "rogue" => Rogue, "shaman" => Shaman, "warlock" => Warlock,
        "warrior" => Warrior,
    }
    arena_stats_mode: ArenaStatsMode { "normal" => Normal, "underground" => Underground }
    arena_wr_kind: ArenaWrKind { "deck" => Deck, "drawn" => Drawn }
    card_detail_stats: CardDetailStats { "onSummon" => OnSummon, "onTransform" => OnTransform }
    cards_db_status: CardsDbStatus {
        "idle" => Idle, "downloading" => Downloading, "ready" => Ready, "error" => Error,
    }
    coin_play: CoinPlay { "coin" => Coin, "play" => Play }
    counter_badge_tone: CounterBadgeTone {
        "turn" => Turn, "match" => Match, "resource" => Resource, "tribe" => Tribe, "card" => Card,
    }
    counter_side: CounterSide { "mine" => Mine, "opp" => Opp }
    counter_vis: CounterVis { "auto" => Auto, "always" => Always, "never" => Never }
    deck_known_source: DeckKnownSource {
        "reveal" => Reveal, "joust" => Joust, "copied" => Copied, "shuffledByMe" => ShuffledByMe,
        "dredge" => Dredge, "placedByEffect" => PlacedByEffect,
    }
    deck_source: DeckSource { "auto" => Auto, "manual" => Manual, "none" => None }
    draft_skip_reason: DraftSkipReason {
        "detail" => Detail, "class" => Class, "cores" => Cores, "invalid" => Invalid,
    }
    dynamic_related_kind: DynamicRelatedKind {
        "sideboard" => Sideboard, "affected" => Affected, "drawpool" => Drawpool,
        "oracle" => Oracle, "genpool" => Genpool,
    }
    effect_kind: EffectKind {
        "weapon" => Weapon, "quest" => Quest, "location" => Location, "permanent" => Permanent,
        "conditional" => Conditional, "temporary" => Temporary, "objective" => Objective,
    }
    grave_kind: GraveKind { "died" => Died, "discarded" => Discarded, "milled" => Milled }
    grave_pool_key: GravePoolKey {
        "resurrect" => Resurrect, "deathrattle" => Deathrattle, "murloc" => Murloc,
    }
    highlight_target_zone: HighlightTargetZone {
        "hand" => Hand, "deck" => Deck, "startingDeck" => StartingDeck,
        "addedDeck" => AddedDeck, "board" => Board, "graveyard" => Graveyard,
    }
    hotkey_failure_reason: HotkeyFailureReason { "duplicate" => Duplicate }
    http_overlay_error_kind: HttpOverlayErrorKind { "portInUse" => PortInUse, "other" => Other }
    icebelt_draw_hint: IcebeltDrawHint {
        "pairContainsNonMinion" => PairContainsNonMinion, "nonMinion" => NonMinion,
    }
    match_side: MatchSide { "me" => Me, "opp" => Opp }
    match_summary_scope: MatchSummaryScope { "active" => Active, "all" => All }
    meta_note_kind: MetaNoteKind {
        "sample" => Sample, "cloud" => Cloud, "cloudUnsliced" => CloudUnsliced,
    }
    my_other_tag: MyOtherTag {
        "played" => Played, "countered" => Countered, "burned" => Burned,
        "discarded" => Discarded, "transformed" => Transformed, "stolen" => Stolen,
    }
    mulligan_advice: MulliganAdvice { "keep" => Keep, "swap" => Swap, "mid" => Mid }
    opp_hand_cost_kind: OppHandCostKind {
        "preTransform" => PreTransform, "costTransform" => CostTransform,
    }
    opp_hand_marker_badge: OppHandMarkerBadge {
        "stolen" => Stolen, "forged" => Forged, "gift" => Gift, "created" => Created,
        "recovered" => Recovered, "dredged" => Dredged,
    }
    opp_hand_origin: OppHandOrigin { "start" => Start, "drawn" => Drawn, "created" => Created }
    opp_hand_source: OppHandSource {
        "start" => Start, "drawn" => Drawn, "created" => Created, "stolen" => Stolen,
        "recovered" => Recovered,
    }
    opp_hand_turn_kind: OppHandTurnKind { "start" => Start, "turn" => Turn }
    opp_sub_chip_kind: OppSubChipKind {
        "klass" => Klass, "name" => Name, "archetype" => Archetype, "history" => History,
    }
    oracle_kind: OracleKind {
        "tess" => Tess, "mixtape" => Mixtape, "held3" => Held3, "fizzle" => Fizzle,
        "macaw" => Macaw,
    }
    overlay_anchor_edge: OverlayAnchorEdge { "left" => Left, "right" => Right, "center" => Center }
    overlay_fold_key: OverlayFoldKey {
        "secrets" => Secrets, "fxMine" => FxMine, "fxOpp" => FxOpp, "voidMine" => VoidMine,
        "voidOpp" => VoidOpp, "godfreyMine" => GodfreyMine, "godfreyOpp" => GodfreyOpp,
        "poMine" => PoMine, "poOpp" => PoOpp, "myOther" => MyOther, "spare" => Spare,
    }
    overlay_hotkey_action: OverlayHotkeyAction {
        "toggle-lock" => ToggleLock, "toggle-panel" => TogglePanel, "next-deck" => NextDeck,
    }
    overlay_phase: OverlayPhase { "waiting" => Waiting, "nodeck" => NoDeck }
    overlay_scene: OverlayScene {
        "wait" => Wait, "mull" => Mull, "mine" => Mine, "opp" => Opp,
    }
    place_tone: PlaceTone { "good" => Good, "neutral" => Neutral, "bad" => Bad }
    pool_source: PoolSource {
        "secretsTriggered" => SecretsTriggered, "collectible" => Collectible, "deck" => Deck,
        "hand" => Hand, "died" => Died, "oppDied" => OppDied, "oppDeck" => OppDeck,
        "oppClass" => OppClass, "played" => Played, "cast" => Cast, "oppPlayed" => OppPlayed,
        "oppCast" => OppCast, "discarded" => Discarded, "startingHand" => StartingHand,
    }
    rank_tier: RankTier {
        "bronze" => Bronze, "silver" => Silver, "gold" => Gold, "platinum" => Platinum,
        "diamond" => Diamond,
    }
    restore_entry_kind: RestoreEntryKind { "file" => File, "tree" => Tree }
    session_bg_bucket: SessionBgBucket { "solo" => Solo, "duo" => Duo }
    setting_button_variant: SettingButtonVariant { "secondary" => Secondary, "ghost" => Ghost }
    setting_group: SettingGroup {
        "appearance" => Appearance, "overlay" => Overlay, "modules" => Modules,
        "counters" => Counters, "system" => System, "streamer" => Streamer, "data" => Data,
    }
    setting_normal_when: SettingNormalWhen {
        "updateSourceConfigured" => UpdateSourceConfigured, "expertActive" => ExpertActive,
    }
    setting_row_mode: SettingRowMode {
        "expertOnly" => ExpertOnly, "both" => Both, "normalOnly" => NormalOnly,
    }
    setting_row_tag: SettingRowTag { "label" => Label, "div" => Div }
    skin_base: SkinBase { "dark" => Dark, "light" => Light, "auto" => Auto }
    skin_bg_fit: SkinBgFit { "cover" => Cover, "contain" => Contain, "tile" => Tile }
    skin_bg_mode: SkinBgMode { "color" => Color, "image" => Image }
    skin_class_scheme: SkinClassScheme { "wow" => Wow, "frame" => Frame }
    skin_issue_code: SkinIssueCode {
        "imageSrc" => ImageSrc, "tooLarge" => TooLarge, "jsonParse" => JsonParse,
        "notObject" => NotObject, "schemaVersionInvalid" => SchemaVersionInvalid,
        "schemaVersionTooNew" => SchemaVersionTooNew, "badColor" => BadColor,
        "badRgbTriple" => BadRgbTriple, "maskOpaque" => MaskOpaque,
        "glassMinAlpha" => GlassMinAlpha, "motionReduce" => MotionReduce,
        "classScheme" => ClassScheme, "semanticScheme" => SemanticScheme,
        "v1SemanticOnly" => V1SemanticOnly, "unknownKeys" => UnknownKeys,
        "contrastFallback" => ContrastFallback, "warnAmber" => WarnAmber,
        "hueGuard" => HueGuard, "contrastFixed" => ContrastFixed,
    }
    skin_semantic_scheme: SkinSemanticScheme {
        "default" => Default, "deuteranopia" => Deuteranopia, "tritanopia" => Tritanopia,
        "high-contrast" => HighContrast,
    }
    skin_tone: SkinTone { "dark" => Dark, "light" => Light }
    status_action_kind: StatusActionKind {
        "deepLink" => DeepLink, "repickHsPath" => RepickHsPath, "recheck" => Recheck,
        "copyLogConfig" => CopyLogConfig, "enableOverlay" => EnableOverlay,
        "unlockOverlay" => UnlockOverlay, "refreshCards" => RefreshCards, "explain" => Explain,
        "exportDiagnostics" => ExportDiagnostics, "openBackups" => OpenBackups,
        "openDataDir" => OpenDataDir, "openAbout" => OpenAbout,
        "openArchetypes" => OpenArchetypes, "retryMemoryReader" => RetryMemoryReader,
        "togglePreview" => TogglePreview,
    }
    status_group: StatusGroup {
        "game" => Game, "data" => Data, "integrations" => Integrations, "system" => System,
    }
    status_health_kind: StatusHealthKind { "ok" => Ok, "warn" => Warn, "err" => Err }
    status_tone: StatusTone {
        "ok" => Ok, "info" => Info, "warn" => Warn, "err" => Err, "unknown" => Unknown,
    }
    streak_result: StreakResult { "WON" => Won, "LOST" => Lost }
    twitch_auth_phase: TwitchAuthPhase {
        "idle" => Idle, "waiting" => Waiting, "success" => Success, "expired" => Expired,
        "denied" => Denied, "error" => Error,
    }
    ui_mode: UiMode { "normal" => Normal, "expert" => Expert }
    overlay_counters_layout: OverlayCountersLayout {
        "panel" => Panel, "hub" => Hub, "both" => Both,
    }
    assemble_pool_sort: AssemblePoolSort {
        "appearance" => Appearance, "pickRate" => PickRate,
    }
    mulligan_linger_mode: MulliganLingerMode {
        "off" => Off, "5" => Sec5, "10" => Sec10, "persist" => Persist,
    }
    ui_text_format: UiTextFormat {
        "localTime" => LocalTime, "clock" => Clock, "bytes" => Bytes,
    }
    wr_tone: WrTone { "wr-high" => High, "wr-mid" => Mid, "wr-low" => Low }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_de::ObjDe;
    use serde::de::DeserializeOwned;
    use serde::Deserialize;
    use serde_json::json;

    /// 一个枚举的全套对拍：名字表里每个名字的字符串与对象形态、对象值不是 null、多键 / 空对象、未知名字、大小写不同、
    /// 错类型，与 derive（`ObjDe` 后端）同值或同报错文案，与 `serde_json` 的 `&Value` 后端同成败。未知名字的报错列出
    /// derive 的全部变体名，名字表多一个、少一个或顺序不同都在这里失败。
    pub(super) fn check<T: DeserializeOwned + PartialEq + std::fmt::Debug>(
        what: &str,
        ours: fn(&Value) -> Result<T, Error>,
        names: &[&str],
    ) {
        let same = |v: Value| {
            let mine = ours(&v).map_err(|e| e.to_string());
            let derive = T::deserialize(ObjDe(&v)).map_err(|e| e.to_string());
            assert_eq!(mine, derive, "{what}：{v}");
            assert_eq!(
                mine.is_ok(),
                T::deserialize(&v).is_ok(),
                "{what}（serde_json）：{v}"
            );
        };
        for name in names {
            assert!(ours(&json!(name)).is_ok(), "{what}：{name} 解得出");
            let keyed = |value: Value| {
                let mut map = serde_json::Map::new();
                map.insert((*name).to_owned(), value);
                Value::Object(map)
            };
            let mut two_keys = keyed(Value::Null);
            two_keys["other"] = Value::Null;
            for v in [
                json!(name),
                keyed(Value::Null),
                keyed(json!(1)),
                keyed(json!({})),
                two_keys,
                json!([name]),
                json!(name.to_uppercase()),
                json!(format!(" {name}")),
            ] {
                same(v);
            }
        }
        for v in [
            json!("unknown-variant"),
            json!(""),
            json!(null),
            json!(true),
            json!(0),
            json!(-1),
            json!(1.5),
            json!([]),
            json!({}),
            json!({ "unknown-variant": null }),
        ] {
            same(v);
        }
    }

    #[test]
    fn unit_enums_decode_like_the_derive() {
        for check in PARITY {
            check();
        }
    }

    /// 在字段位置上：必填缺键、可选缺键 / null 与 derive 同口径（经 `Fields` 的 `req_with` / `opt_with`）。
    #[test]
    fn enum_fields_keep_required_and_optional_rules() {
        use crate::value_de::Fields;
        #[derive(Debug, PartialEq, Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Probe {
            tone: StatusTone,
            rate_tone: Option<WrTone>,
        }
        fn probe(v: &Value) -> Result<Probe, Error> {
            let f = Fields::of(v, "Probe")?;
            Ok(Probe {
                tone: f.req_with("tone", status_tone)?,
                rate_tone: f.opt_with("rateTone", wr_tone)?,
            })
        }
        for v in [
            json!({"tone": "warn", "rateTone": "wr-low"}),
            json!({"tone": "warn", "rateTone": null}),
            json!({"tone": "warn"}),
            json!({"rateTone": "wr-low"}),
            json!({"tone": null}),
            json!({"tone": "warn", "rateTone": "low"}),
            json!({"tone": {"err": null}, "rateTone": {"wr-high": null}}),
        ] {
            assert_eq!(
                probe(&v).map_err(|e| e.to_string()),
                Probe::deserialize(ObjDe(&v)).map_err(|e| e.to_string()),
                "{v}"
            );
        }
    }
}
