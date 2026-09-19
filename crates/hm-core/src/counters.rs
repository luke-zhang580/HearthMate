//! 专用计数器 id 表与 Auto/Always/Never 模式（TS: `src/shared/counters.ts`）。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `CounterVis` / `CounterSideModes` / `CounterModes` | [`CounterVis`] / [`CounterSideModes`] / [`CounterModes`]（均在 [`crate::types`]） |
//! | `SPECIAL_COUNTER_IDS` / `SpecialCounterId` | [`SPECIAL_COUNTER_IDS`] / [`SpecialCounterId`] |
//! | `shouldShowCounter` | [`should_show_counter`] |
//! | `counterVisSelectValue` | [`counter_vis_select_value`] |
//! | `SINGLETON_COUNTER_IDS` | [`SINGLETON_COUNTER_IDS`] |
//! | `OPP_UNAVAILABLE_COUNTER_IDS` | [`OPP_UNAVAILABLE_COUNTER_IDS`] |
//! | `counterSideAvailable` | [`counter_side_available`] |
//! | `defaultCounterModes`（`hs/specialCounters`） | [`crate::types::default_counter_modes`] |
//! | `sanitizeCounterModes`（`hs/specialCounters`） | [`sanitize_counter_modes`] |
//!
//! TS 侧 `SPECIAL_COUNTER_IDS` 是 `SpecialCounterId` 的唯一定义源；Rust 侧两者都在
//! [`crate::types`]（P0-A 契约），本模块只补纯函数与两张子集表。

use serde::{Deserialize, Serialize};

pub use crate::types::{
    default_counter_modes, CounterModes, CounterSideModes, CounterVis, SpecialCounterId,
    SPECIAL_COUNTER_IDS,
};

/// 计数器的「我方 / 对手」两侧（TS 的 `'mine' | 'opp'`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CounterSide {
    Mine,
    Opp,
}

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

/// 三态可见性：`never` 压过一切，`always` 显示 0，`auto` 交给协同判定。
///
/// `mode` 缺省（TS 的 `undefined`）等价于 `auto`。
#[must_use]
pub fn should_show_counter(mode: Option<CounterVis>, auto: bool) -> bool {
    match mode {
        Some(CounterVis::Never) => false,
        Some(CounterVis::Always) => true,
        _ => auto,
    }
}

/// 设置页下拉：只认 `always` / `never`，其余当 `auto`。
#[must_use]
pub fn counter_vis_select_value(value: &str) -> CounterVis {
    match value {
        "always" => CounterVis::Always,
        "never" => CounterVis::Never,
        _ => CounterVis::Auto,
    }
}

/// 只有一份、不分敌我的计数器（无界空宇：双方事件合计，费用对双方同值）。
///
/// 悬浮层不渲染对手侧徽章，设置页不给对手侧下拉。
pub const SINGLETON_COUNTER_IDS: [SpecialCounterId; 1] = [SpecialCounterId::Ceaseless];

/// 对手侧日志不可得的计数器：悬浮层与设置页同表（C-22 之前是两份手抄）。
///
/// 口径以悬浮层实际渲染为准：发现次数与手牌龙数在对手侧无从得知；`drawn` 的对手抽牌
/// **张数**是可得的，只有抽到的**身份**不可知，因此不在表内。
pub const OPP_UNAVAILABLE_COUNTER_IDS: [SpecialCounterId; 2] =
    [SpecialCounterId::Discovers, SpecialCounterId::DragonsInHand];

/// 该侧是否存在可设置 / 可渲染的计数器（singleton 与对手侧不可得都只有我方一份）。
#[must_use]
pub fn counter_side_available(id: SpecialCounterId, side: CounterSide) -> bool {
    if side == CounterSide::Mine {
        return true;
    }
    !SINGLETON_COUNTER_IDS.contains(&id) && !OPP_UNAVAILABLE_COUNTER_IDS.contains(&id)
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

/// 严格解析（`counter_vis_select_value` 会把未知值当 auto，这里要「未知则不覆盖」）。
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
    use super::{
        counter_side_available, counter_vis_select_value, sanitize_counter_modes,
        should_show_counter, CounterSide, CounterVis, SpecialCounterId, SPECIAL_COUNTER_IDS,
    };

    #[test]
    fn ids_are_unique_and_round_trip() {
        for id in SPECIAL_COUNTER_IDS {
            assert_eq!(SpecialCounterId::from_key(id.as_str()), Some(id));
        }
        assert_eq!(SPECIAL_COUNTER_IDS.len(), 54);
        assert_eq!(SpecialCounterId::from_key("nope"), None);
    }

    #[test]
    fn visibility_precedence() {
        assert!(!should_show_counter(Some(CounterVis::Never), true));
        assert!(should_show_counter(Some(CounterVis::Always), false));
        assert!(should_show_counter(Some(CounterVis::Auto), true));
        assert!(!should_show_counter(None, false));
        assert_eq!(counter_vis_select_value("nonsense"), CounterVis::Auto);
    }

    #[test]
    fn opp_side_hides_singleton_and_unavailable() {
        assert!(counter_side_available(
            SpecialCounterId::Ceaseless,
            CounterSide::Mine
        ));
        assert!(!counter_side_available(
            SpecialCounterId::Ceaseless,
            CounterSide::Opp
        ));
        assert!(!counter_side_available(
            SpecialCounterId::Discovers,
            CounterSide::Opp
        ));
        assert!(counter_side_available(
            SpecialCounterId::Drawn,
            CounterSide::Opp
        ));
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
