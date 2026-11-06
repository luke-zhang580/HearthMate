//! 契约枚举的线上字面量往返：`as_str`（= serde 名）与 `from_key`（反查）。
//!
//! 这些 inherent impl 原本散在 `hm-core` 各模块（`counters` / `markers` / `rules::deck_affect` /
//! `rules::oracles`）。类型迁到本 crate 后，孤儿规则不允许别的 crate 再给它们写 inherent impl，
//! 所以随类型一起搬来（2026-09-24，WASM 重写批 0）。它们只是 serde 名的手写镜像、不含业务计算，
//! 调用方写法不变（`id.as_str()` / `SpecialCounterId::from_key(..)`）。
//!
//! 每个 `as_str` 与该枚举的 `#[serde(rename…)]` 逐项一致，由本模块的用例锁住。

use crate::types::{
    AffectKind, CardsDbStatus, CounterVis, OracleKind, SpecialCounterId, TrackedMechanic,
    ORACLE_KINDS, SPECIAL_COUNTER_IDS,
};

impl SpecialCounterId {
    /// 序列化名（= TS 数组里的字面量，camelCase）。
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

impl TrackedMechanic {
    /// 与卡库一致的机制名称。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        use TrackedMechanic as M;
        match self {
            M::Taunt => "TAUNT",
            M::Deathrattle => "DEATHRATTLE",
            M::DivineShield => "DIVINE_SHIELD",
            M::Poisonous => "POISONOUS",
            M::Lifesteal => "LIFESTEAL",
            M::Rush => "RUSH",
            M::Charge => "CHARGE",
            M::Stealth => "STEALTH",
            M::Secret => "SECRET",
            M::Reborn => "REBORN",
            M::Windfury => "WINDFURY",
            M::Discover => "DISCOVER",
            M::Overload => "OVERLOAD",
            M::Combo => "COMBO",
            M::Outcast => "OUTCAST",
            M::Forge => "FORGE",
            M::Tradeable => "TRADEABLE",
            M::Titan => "TITAN",
            M::Battlecry => "BATTLECRY",
            M::ChooseOne => "CHOOSE_ONE",
            M::Inspire => "INSPIRE",
            M::Overheal => "OVERHEAL",
            M::SpellDamage => "SPELLPOWER",
            M::CantAttack => "CANT_ATTACK",
            M::HonorableKill => "HONORABLE_KILL",
            M::Frenzy => "FRENZY",
            M::Elusive => "ELUSIVE",
            M::Magnetic => "MAGNETIC",
            M::Echo => "ECHO",
            M::Freeze => "FREEZE",
            M::Colossal => "COLOSSAL",
            M::Enrage => "ENRAGED",
            M::StartOfGame => "START_OF_GAME_KEYWORD",
            M::Infuse => "INFUSE",
            M::Twinspell => "TWINSPELL",
            M::Excavate => "EXCAVATE",
            M::Quickdraw => "QUICKDRAW",
            M::Corrupt => "CORRUPT",
            M::Corrupted => "CORRUPTED_CARD",
            M::SideQuest => "SIDE_QUEST",
            M::Quest => "QUEST",
            M::Silence => "SILENCE",
            M::StarshipPiece => "STARSHIP_PIECE",
            M::Spellburst => "SPELLBURST",
            M::Gigantify => "GIGANTIFY",
            M::Miniaturize => "MINIATURIZE",
            M::Manathirst => "MANATHIRST",
            M::Dredge => "DREDGE",
            M::Overkill => "OVERKILL",
            M::MegaWindfury => "MEGA_WINDFURY",
            M::Rewind => "REWIND",
            M::Kindred => "KINDRED",
            M::Herald => "HERALD",
            M::Finale => "FINALE",
            M::Questline => "QUESTLINE",
            M::Fabled => "FABLED",
            M::FabledPlus => "FABLED_PLUS",
            M::Prepare => "PREPARE",
            M::Tourist => "TOURIST",
            M::Shatter => "SHATTER",
            M::WhenDrawn => "CASTS_WHEN_DRAWN",
            M::Dormant => "DORMANT",
            M::Immune => "IMMUNE",
            M::ImmuneWhileAttacking => "IMMUNE_WHILE_ATTACKING",
            M::Adapt => "ADAPT",
            M::Recruit => "RECRUIT",
            M::Imbue => "IMBUE",
            M::Assemble => "ASSEMBLE",
            M::Invoke => "INVOKE",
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

    use crate::types::{
        AffectKind, CardsDbStatus, CounterVis, OracleKind, SpecialCounterId, ORACLE_KINDS,
        SPECIAL_COUNTER_IDS, TRACKED_MECHANICS,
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
}
