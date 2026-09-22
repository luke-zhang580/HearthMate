//! 专用计数器 id 表与 Auto/Always/Never 模式（TS: `src/shared/counters.ts`）。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `CounterVis` / `CounterSideModes` / `CounterModes` | [`CounterVis`] / [`CounterSideModes`] / [`CounterModes`]（均在 [`crate::types`]） |
//! | `SPECIAL_COUNTER_IDS` / `SpecialCounterId` | [`SPECIAL_COUNTER_IDS`] / [`SpecialCounterId`] |
//! | `defaultCounterModes`（`hs/specialCounters`） | [`crate::types::default_counter_modes`] |
//! | `sanitizeCounterModes`（`hs/specialCounters`） | [`sanitize_counter_modes`] |
//!
//! TS 侧 `SPECIAL_COUNTER_IDS` 是 `SpecialCounterId` 的唯一定义源；Rust 侧两者都在
//! [`crate::types`]（P0-A 契约），本模块只补 id 的字符串往返与设置清洗。
//!
//! 三态可见性（`shouldShowCounter` / `counterVisSelectValue`）、`SINGLETON_COUNTER_IDS` /
//! `OPP_UNAVAILABLE_COUNTER_IDS` 与 `counterSideAvailable` 只有渲染层消费，不在 Rust 侧重复。

pub use crate::types::{
    default_counter_modes, CounterModes, CounterSideModes, CounterVis, SpecialCounterId,
    SPECIAL_COUNTER_IDS,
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

/// 读取设置里的计数器模式表（TS `hs/specialCounters.sanitizeCounterModes`）。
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
        assert_eq!(SPECIAL_COUNTER_IDS.len(), 54);
        assert_eq!(SpecialCounterId::from_key("nope"), None);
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
        assert_eq!(out.len(), 54);
        let row = out
            .get(&SpecialCounterId::Dragons)
            .expect("dragons 必在表内");
        assert_eq!(row.mine, CounterVis::Always);
        assert_eq!(row.opp, CounterVis::Auto);
    }
}
