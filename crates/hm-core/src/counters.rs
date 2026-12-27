//! 专用计数器的设置清洗与 Auto / Always / Never 显隐规则。
//!
//! 计数器类型、登记表与字符串往返由 `hm-contract` 定义，本模块重导出并提供设置清洗。
//! 侧可见性和设置小节的定义位于 `hm_contract::counters_ui`；
//! [`crate::counters::counter_tone`] 将设置小节映射为徽章色调，宿主徽章由 [`crate::counters::badges`] 生成。
//! [`crate::counters::should_show_counter`] 中 never 优先隐藏，always 显示，auto 使用调用方给出的协同判定。
//! [`crate::counters::sanitize_counter_modes`] 忽略未知模式，不让它覆盖已有默认值。

pub use hm_contract::badges::CounterBadgeTone;
pub use hm_contract::counters::{
    default_counter_modes, CounterModes, CounterSideModes, CounterVis, SpecialCounterId,
    SPECIAL_COUNTER_IDS,
};
/// 计数器在该侧是否可设置 / 可渲染：唯一定义在 `hm_contract::counters_ui`（设置页的专家补丁
/// `hm-domain::onboarding` 与悬浮层徽章 [`crate::counters::badges`] 读同一份）。
pub use hm_contract::counters_ui::counter_side_available;

use hm_contract::counters_ui::{counter_section, CounterSection};

/// 悬浮层计数徽章：`AppState.counterBadges` 的宿主口径。
pub mod badges;

/// 新增专用计数器的双侧扩展快照与代表卡插画映射（不侵入 `CountersVM` 346 字段金标线形状）。
#[derive(Debug, Clone, Default)]
pub struct ExtraCounters {
    /// 专用计数器双侧数值与协同状态。
    pub slots: indexmap::IndexMap<SpecialCounterId, ExtraCounterSides>,
    /// 静态默认代表卡插画（取自 `specialCounters.json` 的 `icons`）。
    pub icons: indexmap::IndexMap<SpecialCounterId, String>,
    /// 动态按侧代表卡插画覆盖（如灌注当前技能、伯尔纳首张战吼、祈求 / 兆示职业形态）。
    pub side_icons: indexmap::IndexMap<(SpecialCounterId, hm_contract::ipc::CounterSide), String>,
}

/// 单个扩展计数器的我方 / 对手双侧值。
#[derive(Debug, Clone, Default)]
pub struct ExtraCounterSides {
    pub mine: ExtraCounterVal,
    pub opp: ExtraCounterVal,
}

/// 单个扩展计数器在一侧的数值、协同与附加展示文案。
#[derive(Debug, Clone, Default)]
pub struct ExtraCounterVal {
    /// 主数值（`None` 表示缺省为 0）。
    pub value: Option<i64>,
    /// 副数值（如拉法姆总打出次数、已生效次数等）。
    pub secondary: Option<i64>,
    /// 该侧是否命中自动显示协同。
    pub synergy: bool,
    /// 可选文本标签（如伯尔纳本回合首张战吼卡名）。
    pub label: Option<String>,
}

/// 三态可见性：`never` 压过一切、`always` 连 0 也显示、`auto` 交给协同判定。
#[must_use]
pub fn should_show_counter(mode: CounterVis, auto: bool) -> bool {
    match mode {
        CounterVis::Never => false,
        CounterVis::Always => true,
        CounterVis::Auto => auto,
    }
}

/// 计数器所属设置小节的徽章色调；`game` 小节对应 `match` 色调：
/// 按设置页小节表 `counters_ui::counter_section` 一一映射，不另抄一份全量计数器的表（设置页五小节 = 悬浮层徽章分组）。
#[must_use]
pub fn counter_tone(id: SpecialCounterId) -> CounterBadgeTone {
    match counter_section(id) {
        CounterSection::Turn => CounterBadgeTone::Turn,
        CounterSection::Match => CounterBadgeTone::Match,
        CounterSection::Resource => CounterBadgeTone::Resource,
        CounterSection::Tribe => CounterBadgeTone::Tribe,
        CounterSection::Card => CounterBadgeTone::Card,
    }
}

/// 计数器的数值从哪来：决定本局历史有缺口（客户端内重连、离场后重连、中途接入——
/// `PlayTimeline::mark_history_gap` 的几条路）之后，徽章还能不能当确定值显示。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryKind {
    /// 读玩家 / 实体**标签**或当前区状态（疲劳、残骸、发掘、法力、过载、克苏恩、青玉、灌注、场攻、手牌龙数……）：
    /// 重连的全量快照把标签原样带回来，缺口不影响。
    Tag,
    /// **整局**按事件累计（阵亡、抽牌、打出、施放、召唤、触发、附魔进场……）：缺口期间的事件没看到，
    /// 此后整局都只是下界，不出。
    Game,
    /// **回合窗口**累计（本回合 / 上一回合的出牌、施放、元素、延系）：缺口回合及其之前的窗口不可信；
    /// 两侧各自再完整走完一个回合（缺口回合 + 2 之后）重新可信，见 [`badges::HistoryGap`]。
    Turn,
}

/// 每个计数器的历史来源——穷举 [`SpecialCounterId`]，加计数器时必须在这里归类。
///
/// | 来源 | 计数器 |
/// | --- | --- |
/// | 标签（`Tag`） | `fatigue`（FATIGUE）、`atk`（场上随从 ATK）、`corpses` / `corpsesSpent`、`excavate`、`maxResources`、`overload` / `overloadGame`、`heroPower`（NUM_TIMES_HERO_POWER_USED_THIS_GAME）、`cthun` / `cthunShattered` / `cthunAbilities`、`jade`、`galakrond`（INVOKE_COUNTER）、`imbue`、`starship`、`starshipPieces`（场上零件）、`dragonsInHand`（手牌）、`herald`、`healed`（AMOUNT_HEALED_THIS_GAME）、`asteroid`（玩家标签 3559）、`animalCompanion`（玩家标签 4629） |
/// | 整局累计（`Game`） | `died` / `diedAll` / `drawn`、`schools` / `secrets` / `holy` / `spellsPlayed` / `spellMana` / `voidSoul` / `bigSpells` / `colossus` / `targetSpells`、`dragons` / `menagerie` / `classPlayed` / `otherClass` / `combo` / `pogo` / `libram` / `libramReduction` / `relic` / `chaoticTendril` / `rafaam` / `bloodRunes` / `notInDeck`、`watchPost` / `shuffled` / `discovers` / `heroAttacks` / `locationsUsed` / `damageOnTurn` / `friendlyAttacks`、`dragonsSummoned` / `piratesSummoned` / `treants` / `earthenGolem` / `beastsSummoned` / `deathrattleSummons`、`treantsDead` / `volatileSkeleton` / `elwynnBoar` / `archmage` / `ysondre`（墓地）、`ceaseless`、`minionMana`、`secretsTriggered`、`elementalStreak`（跨回合连击）、`abyssalCurse` / `deathwing` / `golakka` / `kiljaeden`（`TAG_SCRIPT_DATA_NUM_*` 按实体 / 控制者累计的最近值或和）、`automaton` / `jadeDisplay` / `recruitBuff` / `protoss`（附魔进场计数）、`ashalon`（附魔上的 `TAG_SCRIPT_DATA_NUM_1/2`）、`leyline`（三段里的减费段数 `LeylineCostEnchantments` 附魔进场计数；效果 / 触发两段虽是玩家标签 4288 / 4283，同一枚徽章按最弱的一段归类）、`discarded`（墓地）、`felSpells`（学派施放数）、`renferal`（打出记录）、`twoMana`（打出时的实付） |
/// | 回合窗口（`Turn`） | `played`、`spells`、`elementals`、`kindred`、`comboThisTurn`、`enemyHeroHitsThisTurn` |
///
/// `TAG_SCRIPT_DATA_NUM_*` 与 `ATTACHED` 一类按实体记的值归 `Game`，不归 `Tag`：全量快照里这些标签在定义块内
/// 先于 `CONTROLLER` 打印，tracker 收到时没有控制者、记不上，缺口期间的变化补不回来；`elementalStreak` 跨回合累计，
/// 缺口回合少数的一次元素会让此后整局的连击数偏低。
#[must_use]
pub fn reads_history(id: SpecialCounterId) -> HistoryKind {
    use HistoryKind as K;
    use SpecialCounterId as C;
    match id {
        C::Fatigue
        | C::Atk
        | C::Corpses
        | C::CorpsesSpent
        | C::Excavate
        | C::MaxResources
        | C::Overload
        | C::HeroPower
        | C::Cthun
        | C::Jade
        | C::Galakrond
        | C::CthunShattered
        | C::Imbue
        | C::Starship
        | C::StarshipPieces
        | C::DragonsInHand
        | C::OverloadGame
        | C::Herald
        | C::CthunAbilities
        | C::Healed
        | C::Asteroid
        | C::AnimalCompanion
        | C::TableFlip
        | C::Overdraft => K::Tag,
        C::Played
        | C::Spells
        | C::Elementals
        | C::Kindred
        | C::ComboThisTurn
        | C::EnemyHeroHitsThisTurn
        | C::SpellweaversBrilliance
        | C::DamageTakenThisTurn
        | C::Queensguard
        | C::DamageToOpponentThisTurn
        | C::Bolner
        | C::KaelthasSpellCycle
        | C::CrashOfThunder => K::Turn,
        C::Died
        | C::Drawn
        | C::Schools
        | C::Dragons
        | C::Menagerie
        | C::ClassPlayed
        | C::Pogo
        | C::WatchPost
        | C::Libram
        | C::Relic
        | C::AbyssalCurse
        | C::Secrets
        | C::Holy
        | C::SpellsPlayed
        | C::Combo
        | C::OtherClass
        | C::Shuffled
        | C::Discovers
        | C::HeroAttacks
        | C::ElementalStreak
        | C::LocationsUsed
        | C::DamageOnTurn
        | C::DragonsSummoned
        | C::PiratesSummoned
        | C::Treants
        | C::TreantsDead
        | C::EarthenGolem
        | C::VolatileSkeleton
        | C::ElwynnBoar
        | C::ChaoticTendril
        | C::Ceaseless
        | C::NotInDeck
        | C::SpellMana
        | C::LibramReduction
        | C::Rafaam
        | C::DeathrattleSummons
        | C::MinionMana
        | C::SecretsTriggered
        | C::DiedAll
        | C::BloodRunes
        | C::VoidSoul
        | C::Archmage
        | C::Ysondre
        | C::BigSpells
        | C::Colossus
        | C::Deathwing
        | C::FriendlyAttacks
        | C::BeastsSummoned
        | C::Golakka
        | C::Kiljaeden
        | C::TargetSpells
        | C::Automaton
        | C::JadeDisplay
        | C::RecruitBuff
        | C::Protoss
        | C::Ashalon
        | C::Leyline
        | C::Discarded
        | C::FelSpells
        | C::Renferal
        | C::TwoMana
        | C::DarkGifts
        | C::WindrunnerSisters
        | C::AnimalCompanionAura
        | C::Bashana
        | C::StarshipsLaunched
        | C::ColossusOfTheCold
        | C::CthunCost
        | C::HeroPowerDamage
        | C::TotemsSummoned
        | C::Outcast
        | C::ChainedGuardian
        | C::WeaponsEquipped
        | C::FrostSpells
        | C::FleshGiant
        | C::GardensGrace
        | C::Shirvallah
        | C::Lightray
        | C::ThirstyDrifter
        | C::OverloadCardsPlayed
        | C::SpellsOnFriendly
        | C::NonClassCardsAddedToHand
        | C::BonelordFrostwhisper
        | C::Hodir
        | C::Freebird => K::Game,
    }
}

/// 读取设置里的计数器模式表。
///
/// 非对象（含 `null` / 数组 / 字符串）返回 `None`；对象则在全 `auto` 的默认表上
/// 逐项覆盖，未知键与非法值一律忽略。
#[must_use]
pub fn sanitize_counter_modes(raw: Option<&serde_json::Value>) -> Option<CounterModes> {
    let src = match raw {
        Some(serde_json::Value::Object(map)) => map,
        _ => return None,
    };
    let mut out = default_counter_modes();
    for id in SPECIAL_COUNTER_IDS {
        let Some(serde_json::Value::Object(row)) = src.get(id.as_str()) else {
            continue;
        };
        let Some(entry) = out.get_mut(&id) else {
            continue;
        };
        if let Some(v) = row.get("mine").and_then(|v| v.as_str()).and_then(vis_of) {
            entry.mine = v;
        }
        if let Some(v) = row.get("opp").and_then(|v| v.as_str()).and_then(vis_of) {
            entry.opp = v;
        }
    }
    Some(out)
}

/// 严格解析（渲染层 `counterVisSelectValue` 会把未知值当 auto，这里要「未知则不覆盖」）。
fn vis_of(s: &str) -> Option<CounterVis> {
    match s {
        "auto" => Some(CounterVis::Auto),
        "always" => Some(CounterVis::Always),
        "never" => Some(CounterVis::Never),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{sanitize_counter_modes, CounterVis, SpecialCounterId, SPECIAL_COUNTER_IDS};

    #[test]
    fn ids_are_unique_and_round_trip() {
        for id in SPECIAL_COUNTER_IDS {
            assert_eq!(SpecialCounterId::from_key(id.as_str()), Some(id));
        }
        assert_eq!(SPECIAL_COUNTER_IDS.len(), 122);
        assert_eq!(SpecialCounterId::from_key("nope"), None);
    }

    /// 计数器 id 表在 Rust 侧的三处登记互相一致——[`SPECIAL_COUNTER_IDS`] 不重复、
    /// [`SpecialCounterId`] 的 serde 名（设置 `counterModes` 的键）等于 `as_str`、
    /// `default_counter_modes()` 的键序等于 id 表。
    #[test]
    fn ids_agree_with_serde_names_and_default_order() {
        let rust: Vec<&str> = SPECIAL_COUNTER_IDS.iter().map(|c| c.as_str()).collect();
        let unique: std::collections::BTreeSet<&str> = rust.iter().copied().collect();
        assert_eq!(unique.len(), rust.len(), "SPECIAL_COUNTER_IDS 有重复项");
        for id in SPECIAL_COUNTER_IDS {
            assert_eq!(
                serde_json::to_value(id).expect("序列化"),
                serde_json::json!(id.as_str()),
                "{} 的 serde 名与 as_str 不一致",
                id.as_str()
            );
        }
        let defaults: Vec<&str> = super::default_counter_modes()
            .keys()
            .map(|c| c.as_str())
            .collect();
        assert_eq!(defaults, rust, "default_counter_modes 的键序与 id 表不一致");
    }

    /// 只含登记表前 54 项的旧设置读入后，缺项按 auto 补齐，已有值保持。
    #[test]
    fn sanitize_fills_counters_added_after_the_file_was_written() {
        let mut old = serde_json::Map::new();
        for id in &SPECIAL_COUNTER_IDS[..54] {
            old.insert(
                id.as_str().to_owned(),
                serde_json::json!({ "mine": "never", "opp": "always" }),
            );
        }
        let out = sanitize_counter_modes(Some(&serde_json::Value::Object(old)))
            .expect("对象应产出模式表");
        assert_eq!(out.len(), 122);
        let libram = out
            .get(&SpecialCounterId::LibramReduction)
            .expect("老键仍在");
        assert_eq!(
            (libram.mine, libram.opp),
            (CounterVis::Never, CounterVis::Always)
        );
        for id in [
            SpecialCounterId::Herald,
            SpecialCounterId::Kindred,
            SpecialCounterId::Rafaam,
            SpecialCounterId::CthunAbilities,
            SpecialCounterId::DeathrattleSummons,
            SpecialCounterId::MinionMana,
            SpecialCounterId::DiedAll,
            SpecialCounterId::BloodRunes,
            SpecialCounterId::VoidSoul,
            SpecialCounterId::Archmage,
            SpecialCounterId::Ysondre,
            SpecialCounterId::BigSpells,
            SpecialCounterId::Colossus,
            SpecialCounterId::Deathwing,
            SpecialCounterId::FriendlyAttacks,
            SpecialCounterId::BeastsSummoned,
            SpecialCounterId::Golakka,
            SpecialCounterId::Kiljaeden,
            SpecialCounterId::TargetSpells,
            SpecialCounterId::Healed,
            SpecialCounterId::Automaton,
            SpecialCounterId::JadeDisplay,
            SpecialCounterId::RecruitBuff,
            SpecialCounterId::Protoss,
            SpecialCounterId::Ashalon,
            SpecialCounterId::Leyline,
            SpecialCounterId::Asteroid,
            SpecialCounterId::ComboThisTurn,
            SpecialCounterId::EnemyHeroHitsThisTurn,
            SpecialCounterId::Discarded,
            SpecialCounterId::FelSpells,
            SpecialCounterId::Renferal,
            SpecialCounterId::AnimalCompanion,
            SpecialCounterId::TwoMana,
        ] {
            let row = out.get(&id).expect("新键已补齐");
            assert_eq!((row.mine, row.opp), (CounterVis::Auto, CounterVis::Auto));
        }
    }

    /// 三态显隐：never 优先隐藏、always 连 0 也显示、auto 使用协同判定。
    /// 模式表缺项按 auto 处理，见
    /// `badges::tests::missing_mode_reads_as_auto`。
    #[test]
    fn should_show_counter_three_states() {
        use super::should_show_counter;
        for (mode, auto, shown) in [
            (CounterVis::Never, true, false),
            (CounterVis::Never, false, false),
            (CounterVis::Always, false, true),
            (CounterVis::Always, true, true),
            (CounterVis::Auto, true, true),
            (CounterVis::Auto, false, false),
        ] {
            assert_eq!(
                should_show_counter(mode, auto),
                shown,
                "{mode:?} / auto={auto}"
            );
        }
    }

    /// 对手侧不可得 / 单例计数器表（`counterSideAvailable`）——我方恒可用；对手侧只排除
    /// 单例（无界空宇）与对手日志不可得（发现次数 / 手牌龙数）；对手抽牌**张数**可得，`drawn` 不在内。
    #[test]
    fn counter_side_available_matches_the_shared_tables() {
        use super::counter_side_available;
        use hm_contract::ipc::CounterSide;
        assert!(SPECIAL_COUNTER_IDS
            .iter()
            .all(|id| counter_side_available(*id, CounterSide::Mine)));
        let opp_unavailable: Vec<&str> = SPECIAL_COUNTER_IDS
            .iter()
            .filter(|id| !counter_side_available(**id, CounterSide::Opp))
            .map(|id| id.as_str())
            .collect();
        assert_eq!(
            opp_unavailable,
            ["ceaseless", "dragonsInHand", "nonClassCardsAddedToHand"]
        );
        assert!(counter_side_available(
            SpecialCounterId::Drawn,
            CounterSide::Opp
        ));
        assert!(counter_side_available(
            SpecialCounterId::Discovers,
            CounterSide::Opp
        ));
        assert_eq!(
            SPECIAL_COUNTER_IDS
                .iter()
                .filter(|id| counter_side_available(**id, CounterSide::Opp))
                .count(),
            119
        );
    }

    /// 逐项检查计数器所属小节与徽章色调。
    /// （悬浮层 `COUNTER_SPECS` 的 `game` ≡ 这里的 `match`）；顺序即 [`SPECIAL_COUNTER_IDS`]。
    #[test]
    fn counter_tone_matches_special_counter_tone() {
        use super::{counter_tone, CounterBadgeTone as T};
        let want: [(&str, T); 122] = [
            ("fatigue", T::Resource),
            ("died", T::Match),
            ("drawn", T::Match),
            ("played", T::Turn),
            ("atk", T::Turn),
            ("schools", T::Match),
            ("corpses", T::Resource),
            ("corpsesSpent", T::Resource),
            ("excavate", T::Card),
            ("dragons", T::Tribe),
            ("maxResources", T::Resource),
            ("overload", T::Resource),
            ("spells", T::Turn),
            ("elementals", T::Tribe),
            ("heroPower", T::Match),
            ("menagerie", T::Tribe),
            ("classPlayed", T::Match),
            ("cthun", T::Card),
            ("jade", T::Card),
            ("galakrond", T::Card),
            ("cthunShattered", T::Card),
            ("pogo", T::Card),
            ("watchPost", T::Card),
            ("libram", T::Card),
            ("relic", T::Card),
            ("abyssalCurse", T::Card),
            ("imbue", T::Card),
            ("starship", T::Card),
            ("secrets", T::Match),
            ("holy", T::Match),
            ("starshipPieces", T::Card),
            ("spellsPlayed", T::Match),
            ("combo", T::Match),
            ("otherClass", T::Match),
            ("shuffled", T::Match),
            ("discovers", T::Match),
            ("heroAttacks", T::Match),
            ("elementalStreak", T::Tribe),
            ("locationsUsed", T::Match),
            ("damageOnTurn", T::Match),
            ("dragonsSummoned", T::Tribe),
            ("piratesSummoned", T::Tribe),
            ("treants", T::Tribe),
            ("treantsDead", T::Tribe),
            ("earthenGolem", T::Tribe),
            ("volatileSkeleton", T::Card),
            ("elwynnBoar", T::Card),
            ("chaoticTendril", T::Card),
            ("ceaseless", T::Card),
            ("dragonsInHand", T::Tribe),
            ("notInDeck", T::Match),
            ("overloadGame", T::Resource),
            ("spellMana", T::Resource),
            ("libramReduction", T::Card),
            ("herald", T::Card),
            ("kindred", T::Tribe),
            ("rafaam", T::Card),
            ("cthunAbilities", T::Card),
            ("deathrattleSummons", T::Card),
            ("minionMana", T::Card),
            ("secretsTriggered", T::Match),
            ("diedAll", T::Match),
            ("bloodRunes", T::Card),
            ("voidSoul", T::Card),
            ("archmage", T::Card),
            ("ysondre", T::Card),
            ("bigSpells", T::Match),
            ("colossus", T::Card),
            ("deathwing", T::Card),
            ("friendlyAttacks", T::Match),
            ("beastsSummoned", T::Tribe),
            ("golakka", T::Card),
            ("kiljaeden", T::Card),
            ("targetSpells", T::Match),
            ("healed", T::Match),
            ("automaton", T::Card),
            ("jadeDisplay", T::Card),
            ("recruitBuff", T::Card),
            ("protoss", T::Card),
            ("ashalon", T::Card),
            ("leyline", T::Card),
            ("asteroid", T::Card),
            ("comboThisTurn", T::Turn),
            ("enemyHeroHitsThisTurn", T::Turn),
            ("discarded", T::Match),
            ("felSpells", T::Match),
            ("renferal", T::Card),
            ("animalCompanion", T::Card),
            ("twoMana", T::Match),
            ("darkGifts", T::Card),
            ("windrunnerSisters", T::Card),
            ("animalCompanionAura", T::Card),
            ("bashana", T::Card),
            ("starshipsLaunched", T::Card),
            ("colossusOfTheCold", T::Card),
            ("cthunCost", T::Card),
            ("spellweaversBrilliance", T::Turn),
            ("damageTakenThisTurn", T::Turn),
            ("tableFlip", T::Card),
            ("queensguard", T::Turn),
            ("heroPowerDamage", T::Match),
            ("totemsSummoned", T::Tribe),
            ("outcast", T::Match),
            ("chainedGuardian", T::Card),
            ("weaponsEquipped", T::Match),
            ("frostSpells", T::Match),
            ("fleshGiant", T::Match),
            ("gardensGrace", T::Resource),
            ("shirvallah", T::Resource),
            ("lightray", T::Match),
            ("thirstyDrifter", T::Match),
            ("overloadCardsPlayed", T::Resource),
            ("overdraft", T::Resource),
            ("spellsOnFriendly", T::Match),
            ("nonClassCardsAddedToHand", T::Match),
            ("damageToOpponentThisTurn", T::Turn),
            ("bolner", T::Turn),
            ("bonelordFrostwhisper", T::Card),
            ("hodir", T::Card),
            ("freebird", T::Card),
            ("kaelthasSpellCycle", T::Turn),
            ("crashOfThunder", T::Turn),
        ];
        let got: Vec<(&str, T)> = SPECIAL_COUNTER_IDS
            .iter()
            .map(|id| (id.as_str(), counter_tone(*id)))
            .collect();
        assert_eq!(got, want);
    }

    /// 每个计数器的历史来源逐项钉死（标签 / 整局累计 / 回合窗口），顺序即 [`SPECIAL_COUNTER_IDS`]；
    /// 加计数器时这里与 `reads_history` 一起改。玩家标签那一列与 `specialCounters.json` 的 `playerCounterTags`
    /// 对得上（疲劳走 `FATIGUE` 事件、场攻 / 星舰零件 / 手牌龙数读当前区状态）。
    #[test]
    fn reads_history_matches_the_classification_table() {
        use super::{reads_history, HistoryKind as K};
        let want: [(&str, K); 122] = [
            ("fatigue", K::Tag),
            ("died", K::Game),
            ("drawn", K::Game),
            ("played", K::Turn),
            ("atk", K::Tag),
            ("schools", K::Game),
            ("corpses", K::Tag),
            ("corpsesSpent", K::Tag),
            ("excavate", K::Tag),
            ("dragons", K::Game),
            ("maxResources", K::Tag),
            ("overload", K::Tag),
            ("spells", K::Turn),
            ("elementals", K::Turn),
            ("heroPower", K::Tag),
            ("menagerie", K::Game),
            ("classPlayed", K::Game),
            ("cthun", K::Tag),
            ("jade", K::Tag),
            ("galakrond", K::Tag),
            ("cthunShattered", K::Tag),
            ("pogo", K::Game),
            ("watchPost", K::Game),
            ("libram", K::Game),
            ("relic", K::Game),
            ("abyssalCurse", K::Game),
            ("imbue", K::Tag),
            ("starship", K::Tag),
            ("secrets", K::Game),
            ("holy", K::Game),
            ("starshipPieces", K::Tag),
            ("spellsPlayed", K::Game),
            ("combo", K::Game),
            ("otherClass", K::Game),
            ("shuffled", K::Game),
            ("discovers", K::Game),
            ("heroAttacks", K::Game),
            ("elementalStreak", K::Game),
            ("locationsUsed", K::Game),
            ("damageOnTurn", K::Game),
            ("dragonsSummoned", K::Game),
            ("piratesSummoned", K::Game),
            ("treants", K::Game),
            ("treantsDead", K::Game),
            ("earthenGolem", K::Game),
            ("volatileSkeleton", K::Game),
            ("elwynnBoar", K::Game),
            ("chaoticTendril", K::Game),
            ("ceaseless", K::Game),
            ("dragonsInHand", K::Tag),
            ("notInDeck", K::Game),
            ("overloadGame", K::Tag),
            ("spellMana", K::Game),
            ("libramReduction", K::Game),
            ("herald", K::Tag),
            ("kindred", K::Turn),
            ("rafaam", K::Game),
            ("cthunAbilities", K::Tag),
            ("deathrattleSummons", K::Game),
            ("minionMana", K::Game),
            ("secretsTriggered", K::Game),
            ("diedAll", K::Game),
            ("bloodRunes", K::Game),
            ("voidSoul", K::Game),
            ("archmage", K::Game),
            ("ysondre", K::Game),
            ("bigSpells", K::Game),
            ("colossus", K::Game),
            ("deathwing", K::Game),
            ("friendlyAttacks", K::Game),
            ("beastsSummoned", K::Game),
            ("golakka", K::Game),
            ("kiljaeden", K::Game),
            ("targetSpells", K::Game),
            ("healed", K::Tag),
            ("automaton", K::Game),
            ("jadeDisplay", K::Game),
            ("recruitBuff", K::Game),
            ("protoss", K::Game),
            ("ashalon", K::Game),
            ("leyline", K::Game),
            ("asteroid", K::Tag),
            ("comboThisTurn", K::Turn),
            ("enemyHeroHitsThisTurn", K::Turn),
            ("discarded", K::Game),
            ("felSpells", K::Game),
            ("renferal", K::Game),
            ("animalCompanion", K::Tag),
            ("twoMana", K::Game),
            ("darkGifts", K::Game),
            ("windrunnerSisters", K::Game),
            ("animalCompanionAura", K::Game),
            ("bashana", K::Game),
            ("starshipsLaunched", K::Game),
            ("colossusOfTheCold", K::Game),
            ("cthunCost", K::Game),
            ("spellweaversBrilliance", K::Turn),
            ("damageTakenThisTurn", K::Turn),
            ("tableFlip", K::Tag),
            ("queensguard", K::Turn),
            ("heroPowerDamage", K::Game),
            ("totemsSummoned", K::Game),
            ("outcast", K::Game),
            ("chainedGuardian", K::Game),
            ("weaponsEquipped", K::Game),
            ("frostSpells", K::Game),
            ("fleshGiant", K::Game),
            ("gardensGrace", K::Game),
            ("shirvallah", K::Game),
            ("lightray", K::Game),
            ("thirstyDrifter", K::Game),
            ("overloadCardsPlayed", K::Game),
            ("overdraft", K::Tag),
            ("spellsOnFriendly", K::Game),
            ("nonClassCardsAddedToHand", K::Game),
            ("damageToOpponentThisTurn", K::Turn),
            ("bolner", K::Turn),
            ("bonelordFrostwhisper", K::Game),
            ("hodir", K::Game),
            ("freebird", K::Game),
            ("kaelthasSpellCycle", K::Turn),
            ("crashOfThunder", K::Turn),
        ];
        let got: Vec<(&str, K)> = SPECIAL_COUNTER_IDS
            .iter()
            .map(|id| (id.as_str(), reads_history(*id)))
            .collect();
        assert_eq!(got, want);
        assert_eq!(
            want.iter().filter(|(_, k)| *k == K::Turn).count(),
            13,
            "回合窗口类共 13 枚"
        );
    }

    /// 悬浮层徽章与设置页读的「侧可显」「小节分组」是同一份——全部计数器 × 两侧逐格对拍
    /// 徽章路径（本模块）与设置页路径（`hm_contract::counters_ui`，`hm-ui` 设置页与 `set-ui-mode` 用），徽章色调的线上字面量
    /// 等于设置页小节的 `data-counter-tone`。哪天有人在这里另抄一份表又改了一边，这条先红。
    #[test]
    fn badge_tables_are_the_settings_tables() {
        use super::{counter_side_available, counter_tone};
        use hm_contract::counters_ui;
        use hm_contract::ipc::CounterSide;
        for id in SPECIAL_COUNTER_IDS {
            for side in [CounterSide::Mine, CounterSide::Opp] {
                assert_eq!(
                    counter_side_available(id, side),
                    counters_ui::counter_side_available(id, side),
                    "{} / {side:?}",
                    id.as_str()
                );
            }
            assert_eq!(
                serde_json::to_value(counter_tone(id)).expect("序列化"),
                serde_json::json!(counters_ui::counter_section(id).as_str()),
                "{} 的徽章色调与设置页小节不同",
                id.as_str()
            );
        }
    }

    #[test]
    fn sanitize_rejects_non_objects_and_ignores_unknown_keys() {
        assert!(sanitize_counter_modes(None).is_none());
        assert!(sanitize_counter_modes(Some(&serde_json::Value::Null)).is_none());
        assert!(sanitize_counter_modes(Some(&serde_json::json!("x"))).is_none());
        assert!(sanitize_counter_modes(Some(&serde_json::json!([]))).is_none());
        let out = sanitize_counter_modes(Some(&serde_json::json!({
            "dragon": { "mine": "always" },
            "dragons": { "mine": "always", "opp": "bogus" }
        })))
        .expect("对象应产出模式表");
        assert_eq!(out.len(), 122);
        let row = out
            .get(&SpecialCounterId::Dragons)
            .expect("dragons 必在表内");
        assert_eq!(row.mine, CounterVis::Always);
        assert_eq!(row.opp, CounterVis::Auto);
    }
}
