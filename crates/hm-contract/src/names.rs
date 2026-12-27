//! 契约枚举的线上字面量往返：`as_str`（= serde 名）与 `from_key`（反查）。
//!
//! 这些 inherent impl 原本散在 `hm-core` 各模块（`counters` / `rules::deck_affect` / `rules::oracles`）。
//! 类型迁到本 crate 后，孤儿规则不允许别的 crate 再给它们写 inherent impl，
//! 所以随类型一起搬来（2026-09-24）。它们只是 serde 名的手写镜像、不含业务计算，
//! 调用方写法不变（`id.as_str()` / `SpecialCounterId::from_key(..)`）。`TrackedMechanic::as_str` 与变体、
//! `TRACKED_MECHANICS` 出自同一张表（`types.rs` 的 `tracked_mechanics!`），不在这里。
//!
//! 每个 `as_str` 与该枚举的 `#[serde(rename…)]` 逐项一致，由本模块的用例锁住。`SpecialCounterId` 反过来：
//! 它的 serde 按这里的 `as_str` / `from_key` 手写（为 wasm 体积不用派生），这张名字表就是线上名的唯一来源，
//! 用例锁住它等于原派生的 camelCase 名。

use std::fmt;

use serde::de::{self, Unexpected, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::types::{
    AffectKind, CardsDbStatus, CounterVis, OracleKind, SpecialCounterId, ORACLE_KINDS,
    SPECIAL_COUNTER_IDS,
};

impl SpecialCounterId {
    /// 序列化名（camelCase；设置 `counterModes` 的键，不可改）。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        use SpecialCounterId as C;
        match self {
            C::Fatigue => "fatigue",
            C::Died => "died",
            C::Drawn => "drawn",
            C::Played => "played",
            C::Atk => "atk",
            C::Schools => "schools",
            C::Corpses => "corpses",
            C::CorpsesSpent => "corpsesSpent",
            C::Excavate => "excavate",
            C::Dragons => "dragons",
            C::MaxResources => "maxResources",
            C::Overload => "overload",
            C::Spells => "spells",
            C::Elementals => "elementals",
            C::HeroPower => "heroPower",
            C::Menagerie => "menagerie",
            C::ClassPlayed => "classPlayed",
            C::Cthun => "cthun",
            C::Jade => "jade",
            C::Galakrond => "galakrond",
            C::CthunShattered => "cthunShattered",
            C::Pogo => "pogo",
            C::WatchPost => "watchPost",
            C::Libram => "libram",
            C::Relic => "relic",
            C::AbyssalCurse => "abyssalCurse",
            C::Imbue => "imbue",
            C::Starship => "starship",
            C::Secrets => "secrets",
            C::SecretsTriggered => "secretsTriggered",
            C::Holy => "holy",
            C::StarshipPieces => "starshipPieces",
            C::SpellsPlayed => "spellsPlayed",
            C::Combo => "combo",
            C::OtherClass => "otherClass",
            C::Shuffled => "shuffled",
            C::Discovers => "discovers",
            C::HeroAttacks => "heroAttacks",
            C::ElementalStreak => "elementalStreak",
            C::LocationsUsed => "locationsUsed",
            C::DamageOnTurn => "damageOnTurn",
            C::DragonsSummoned => "dragonsSummoned",
            C::PiratesSummoned => "piratesSummoned",
            C::Treants => "treants",
            C::TreantsDead => "treantsDead",
            C::EarthenGolem => "earthenGolem",
            C::VolatileSkeleton => "volatileSkeleton",
            C::ElwynnBoar => "elwynnBoar",
            C::ChaoticTendril => "chaoticTendril",
            C::Ceaseless => "ceaseless",
            C::DragonsInHand => "dragonsInHand",
            C::NotInDeck => "notInDeck",
            C::OverloadGame => "overloadGame",
            C::SpellMana => "spellMana",
            C::LibramReduction => "libramReduction",
            C::Herald => "herald",
            C::Kindred => "kindred",
            C::Rafaam => "rafaam",
            C::CthunAbilities => "cthunAbilities",
            C::DeathrattleSummons => "deathrattleSummons",
            C::MinionMana => "minionMana",
            C::DiedAll => "diedAll",
            C::BloodRunes => "bloodRunes",
            C::VoidSoul => "voidSoul",
            C::Archmage => "archmage",
            C::Ysondre => "ysondre",
            C::BigSpells => "bigSpells",
            C::Colossus => "colossus",
            C::Deathwing => "deathwing",
            C::FriendlyAttacks => "friendlyAttacks",
            C::BeastsSummoned => "beastsSummoned",
            C::Golakka => "golakka",
            C::Kiljaeden => "kiljaeden",
            C::TargetSpells => "targetSpells",
            C::Healed => "healed",
            C::Automaton => "automaton",
            C::JadeDisplay => "jadeDisplay",
            C::RecruitBuff => "recruitBuff",
            C::Protoss => "protoss",
            C::Ashalon => "ashalon",
            C::Leyline => "leyline",
            C::Asteroid => "asteroid",
            C::ComboThisTurn => "comboThisTurn",
            C::EnemyHeroHitsThisTurn => "enemyHeroHitsThisTurn",
            C::Discarded => "discarded",
            C::FelSpells => "felSpells",
            C::Renferal => "renferal",
            C::AnimalCompanion => "animalCompanion",
            C::TwoMana => "twoMana",
            C::DarkGifts => "darkGifts",
            C::WindrunnerSisters => "windrunnerSisters",
            C::AnimalCompanionAura => "animalCompanionAura",
            C::Bashana => "bashana",
            C::StarshipsLaunched => "starshipsLaunched",
            C::ColossusOfTheCold => "colossusOfTheCold",
            C::CthunCost => "cthunCost",
            C::SpellweaversBrilliance => "spellweaversBrilliance",
            C::DamageTakenThisTurn => "damageTakenThisTurn",
            C::TableFlip => "tableFlip",
            C::Queensguard => "queensguard",
            C::HeroPowerDamage => "heroPowerDamage",
            C::TotemsSummoned => "totemsSummoned",
            C::Outcast => "outcast",
            C::ChainedGuardian => "chainedGuardian",
            C::WeaponsEquipped => "weaponsEquipped",
            C::FrostSpells => "frostSpells",
            C::FleshGiant => "fleshGiant",
            C::GardensGrace => "gardensGrace",
            C::Shirvallah => "shirvallah",
            C::Lightray => "lightray",
            C::ThirstyDrifter => "thirstyDrifter",
            C::OverloadCardsPlayed => "overloadCardsPlayed",
            C::Overdraft => "overdraft",
            C::SpellsOnFriendly => "spellsOnFriendly",
            C::NonClassCardsAddedToHand => "nonClassCardsAddedToHand",
            C::DamageToOpponentThisTurn => "damageToOpponentThisTurn",
            C::Bolner => "bolner",
            C::BonelordFrostwhisper => "bonelordFrostwhisper",
            C::Hodir => "hodir",
            C::Freebird => "freebird",
            C::KaelthasSpellCycle => "kaelthasSpellCycle",
            C::CrashOfThunder => "crashOfThunder",
        }
    }

    /// 反查；不在 [`SPECIAL_COUNTER_IDS`] 里返回 `None`。
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        SPECIAL_COUNTER_IDS
            .iter()
            .copied()
            .find(|c| c.as_str() == key)
    }

    /// 该计数徽章在悬停时是否可查询视觉卡牌池（`#hm-pool-tooltip`）。
    ///
    /// 纯数值 / 回合速率计数器（如疲劳 `fatigue`）恒返回 `false`，保持 `#hm-tip` 文本气泡。
    #[must_use]
    pub const fn has_card_preview(self, zero: bool) -> bool {
        use SpecialCounterId as C;
        if matches!(
            self,
            C::Excavate
                | C::CthunShattered
                | C::CthunAbilities
                | C::Rafaam
                | C::WindrunnerSisters
                | C::VoidSoul
                | C::ChaoticTendril
                | C::AnimalCompanion
                | C::AnimalCompanionAura
                | C::Kiljaeden
                | C::Cthun
                | C::Jade
                | C::JadeDisplay
                | C::RecruitBuff
                | C::Ceaseless
                | C::Imbue
                | C::Herald
                | C::SpellMana
                | C::Protoss
                | C::Deathwing
                | C::Asteroid
                | C::Pogo
                | C::AbyssalCurse
                | C::Automaton
                | C::EarthenGolem
                | C::Golakka
                | C::HeroAttacks
                | C::Bashana
                | C::ColossusOfTheCold
                | C::CthunCost
                | C::SpellweaversBrilliance
                | C::TableFlip
                | C::FleshGiant
                | C::GardensGrace
                | C::Shirvallah
                | C::Hodir
                | C::Leyline
                | C::ComboThisTurn
                | C::EnemyHeroHitsThisTurn
                | C::FriendlyAttacks
                | C::OverloadGame
                | C::CrashOfThunder
                | C::KaelthasSpellCycle
                | C::Discovers
                | C::CorpsesSpent
                | C::BonelordFrostwhisper
                | C::LocationsUsed
                | C::Queensguard
                | C::NotInDeck
        ) {
            return true;
        }
        if zero {
            return false;
        }
        matches!(
            self,
            C::SpellsPlayed
                | C::Schools
                | C::Holy
                | C::FelSpells
                | C::FrostSpells
                | C::BigSpells
                | C::Secrets
                | C::SecretsTriggered
                | C::Libram
                | C::LibramReduction
                | C::Relic
                | C::Colossus
                | C::Combo
                | C::Outcast
                | C::OverloadCardsPlayed
                | C::Lightray
                | C::ThirstyDrifter
                | C::OtherClass
                | C::Dragons
                | C::DragonsInHand
                | C::Menagerie
                | C::Elementals
                | C::BloodRunes
                | C::Renferal
                | C::Freebird
                | C::Treants
                | C::TreantsDead
                | C::TotemsSummoned
                | C::WeaponsEquipped
                | C::VolatileSkeleton
                | C::ElwynnBoar
                | C::Archmage
                | C::Ysondre
                | C::Died
                | C::DiedAll
                | C::Discarded
                | C::Starship
                | C::StarshipPieces
                | C::StarshipsLaunched
                | C::WatchPost
                | C::Galakrond
                | C::Ashalon
                | C::DarkGifts
                | C::ChainedGuardian
                | C::Bolner
                | C::DeathrattleSummons
                | C::MinionMana
                | C::TwoMana
                | C::Shuffled
                | C::Kindred
                | C::DragonsSummoned
                | C::PiratesSummoned
                | C::BeastsSummoned
                | C::TargetSpells
        )
    }
}

// 线上名就是 `as_str`（为 wasm 体积手写，见枚举文档）。反序列化只收字符串，值与 map 键（设置 `counterModes`）
// 同一条路；未知名字报 invalid value——派生报的 unknown variant 要附全部变体名，得在包里多存一张名字表。
impl Serialize for SpecialCounterId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for SpecialCounterId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct IdVisitor;
        impl Visitor<'_> for IdVisitor {
            type Value = SpecialCounterId;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a special counter id")
            }
            fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
                SpecialCounterId::from_key(value)
                    .ok_or_else(|| E::invalid_value(Unexpected::Str(value), &self))
            }
        }
        deserializer.deserialize_str(IdVisitor)
    }
}

impl CounterVis {
    /// 序列化名。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            CounterVis::Auto => "auto",
            CounterVis::Always => "always",
            CounterVis::Never => "never",
        }
    }
}

impl AffectKind {
    /// 序列化名。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            AffectKind::CostReduce => "costReduce",
            AffectKind::Buff => "buff",
        }
    }
}

impl OracleKind {
    /// 序列化名。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            OracleKind::Tess => "tess",
            OracleKind::Mixtape => "mixtape",
            OracleKind::Held3 => "held3",
            OracleKind::Fizzle => "fizzle",
            OracleKind::Macaw => "macaw",
        }
    }

    /// 反查；未知 kind 返回 `None`。
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        ORACLE_KINDS.into_iter().find(|k| k.as_str() == key)
    }
}

impl CardsDbStatus {
    /// 序列化名：卡组页与卡组库的分析缓存按它拼卡库代次。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            CardsDbStatus::Idle => "idle",
            CardsDbStatus::Downloading => "downloading",
            CardsDbStatus::Ready => "ready",
            CardsDbStatus::Error => "error",
        }
    }
}

#[cfg(test)]
mod tests {
    use serde::Serialize;
    use serde_json::json;

    use crate::types::{
        default_counter_modes, AffectKind, CardsDbStatus, CounterModes, CounterVis, OracleKind,
        SpecialCounterId, ORACLE_KINDS, SPECIAL_COUNTER_IDS, TRACKED_MECHANICS,
    };

    /// `as_str` 恰好是 serde 名（设置 / 契约里写出的那个字面量）。
    fn assert_serde_name<T: Serialize>(value: T, name: &str) {
        assert_eq!(
            serde_json::to_value(value).expect("序列化"),
            serde_json::json!(name),
            "{name}：as_str 与 serde 名不一致"
        );
    }

    #[test]
    fn as_str_is_the_serde_name() {
        for id in SPECIAL_COUNTER_IDS {
            assert_serde_name(id, id.as_str());
        }
        for vis in [CounterVis::Auto, CounterVis::Always, CounterVis::Never] {
            assert_serde_name(vis, vis.as_str());
        }
        for m in TRACKED_MECHANICS {
            assert_serde_name(m, m.as_str());
        }
        for k in [AffectKind::CostReduce, AffectKind::Buff] {
            assert_serde_name(k, k.as_str());
        }
        for k in ORACLE_KINDS {
            assert_serde_name(k, k.as_str());
        }
        for s in [
            CardsDbStatus::Idle,
            CardsDbStatus::Downloading,
            CardsDbStatus::Ready,
            CardsDbStatus::Error,
        ] {
            assert_serde_name(s, s.as_str());
        }
    }

    #[test]
    fn from_key_round_trips_and_rejects_unknown() {
        for id in SPECIAL_COUNTER_IDS {
            assert_eq!(SpecialCounterId::from_key(id.as_str()), Some(id));
        }
        assert_eq!(SpecialCounterId::from_key("nope"), None);
        for k in ORACLE_KINDS {
            assert_eq!(OracleKind::from_key(k.as_str()), Some(k));
        }
        assert_eq!(OracleKind::from_key("nope"), None);
    }

    /// `SpecialCounterId` 的手写 serde 与原派生逐字节相同：线上名 = 变体名首字母小写（serde `rename_all = "camelCase"`
    /// 对变体名的规则）= `as_str`；值与 map 键（设置 `counterModes`）两种位置、`Value` 与文本两种后端都往返。
    #[test]
    fn special_counter_serde_keeps_the_derived_names() {
        for id in SPECIAL_COUNTER_IDS {
            let variant = format!("{id:?}");
            let camel = format!("{}{}", variant[..1].to_ascii_lowercase(), &variant[1..]);
            assert_eq!(id.as_str(), camel, "{variant} 的线上名变了");
            let text = serde_json::to_string(&id).expect("序列化");
            assert_eq!(text, format!("\"{camel}\""));
            assert_eq!(
                serde_json::from_str::<SpecialCounterId>(&text).expect("文本"),
                id
            );
            let value = serde_json::to_value(id).expect("序列化");
            assert_eq!(
                serde_json::from_value::<SpecialCounterId>(value).expect("值"),
                id
            );
        }
        let modes = default_counter_modes();
        let value = serde_json::to_value(&modes).expect("序列化");
        let keys: Vec<&str> = value
            .as_object()
            .expect("对象")
            .keys()
            .map(String::as_str)
            .collect();
        let names: Vec<&str> = SPECIAL_COUNTER_IDS.iter().map(|id| id.as_str()).collect();
        assert_eq!(keys, names);
        let text = serde_json::to_string(&modes).expect("序列化");
        assert_eq!(text, value.to_string());
        assert_eq!(
            serde_json::from_str::<CounterModes>(&text).expect("文本"),
            modes
        );
        assert_eq!(
            serde_json::from_value::<CounterModes>(value).expect("值"),
            modes
        );
    }

    /// 反例：只收认得的字符串——未知名字（含大小写、空白不同）与非字符串都报错，map 键同样。
    #[test]
    fn special_counter_rejects_unknown_names() {
        for bad in [
            json!("nope"),
            json!("Fatigue"),
            json!(" fatigue"),
            json!(""),
            json!(0),
            json!(null),
            json!(["fatigue"]),
            json!({ "fatigue": null }),
        ] {
            assert!(
                serde_json::from_value::<SpecialCounterId>(bad.clone()).is_err(),
                "{bad}"
            );
            assert!(
                serde_json::from_str::<SpecialCounterId>(&bad.to_string()).is_err(),
                "{bad}"
            );
        }
        let err = serde_json::from_value::<SpecialCounterId>(json!("nope")).expect_err("未知名字");
        assert!(err.to_string().contains("\"nope\""), "{err}");
        let row = json!({ "mine": "auto", "opp": "auto" });
        let modes = json!({ "fatigue": row, "nope": row });
        assert!(serde_json::from_value::<CounterModes>(modes.clone()).is_err());
        assert!(serde_json::from_str::<CounterModes>(&modes.to_string()).is_err());
    }
}
