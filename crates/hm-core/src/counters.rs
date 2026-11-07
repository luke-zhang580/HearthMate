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
//! [`crate::types`]（P0-A 契约），本模块只补设置清洗。id 的字符串往返（`as_str` / `from_key`）
//! 随类型迁到 `hm-contract`（2026-09-24，孤儿规则要求 inherent impl 与类型同 crate），调用写法不变。
//!
//! WASM 批 4（O-03）起悬浮层计数徽章由宿主判定（[`badges`]），渲染层原先独享的几条口径随之移到这里。「侧可显」与
//! 「小节分组」两张表的**唯一定义**在 `hm_contract::counters_ui`（设置页 `hm-ui` 直接调、宿主 `set-ui-mode` 经
//! `hm_core::counters_ui` 调）：本模块重导出 [`counter_side_available`]，[`counter_tone`] 由
//! `counters_ui::counter_section` 一一映射（r13，NEW-r10-frames-02 / B-09：此前两边各抄一份、互不对拍）：
//!
//! | TS（`src/shared/counters.ts`） | Rust |
//! | --- | --- |
//! | `shouldShowCounter`（三态：never 压过一切、always 显示 0、auto 交给协同判定） | [`should_show_counter`] |
//! | `SINGLETON_COUNTER_IDS` / `OPP_UNAVAILABLE_COUNTER_IDS` / `counterSideAvailable` | [`counter_side_available`]（= `counters_ui` 那一份） |
//! | `CounterTone` / `SPECIAL_COUNTER_TONE`（设置页五小节 = 悬浮层徽章分组） | [`CounterBadgeTone`] / [`counter_tone`]（映射 `counters_ui::counter_section`） |
//!
//! `counterVisSelectValue`（设置页下拉把未知值当 auto）仍只在渲染层；宿主读设置走更严的
//! [`sanitize_counter_modes`]（未知值不覆盖）。

pub use crate::types::{
    default_counter_modes, CounterModes, CounterSideModes, CounterVis, SpecialCounterId,
    SPECIAL_COUNTER_IDS,
};
pub use hm_contract::badges::CounterBadgeTone;
/// 计数器在该侧是否可设置 / 可渲染（TS `counterSideAvailable`）：唯一定义在 `hm_contract::counters_ui`（设置页的专家补丁
/// `hm-app::onboarding` 与悬浮层徽章 [`badges`] 读同一份）。
pub use hm_contract::counters_ui::counter_side_available;

use hm_contract::counters_ui::{counter_section, CounterSection};

/// 悬浮层计数徽章（WASM 批 4，O-03）：`AppState.counterBadges` 的宿主口径。
pub mod badges;

/// 三态可见性（TS `shouldShowCounter`）：`never` 压过一切、`always` 连 0 也显示、`auto` 交给协同判定。
#[must_use]
pub fn should_show_counter(mode: CounterVis, auto: bool) -> bool {
    match mode {
        CounterVis::Never => false,
        CounterVis::Always => true,
        CounterVis::Auto => auto,
    }
}

/// 计数器所属小节的徽章色调（TS `SPECIAL_COUNTER_TONE`；与悬浮层 `COUNTER_SPECS` 的 `tone` 逐项一致，`game` ≡ `match`）：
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
        assert_eq!(SPECIAL_COUNTER_IDS.len(), 78);
        assert_eq!(SpecialCounterId::from_key("nope"), None);
    }

    /// AR-13：计数器 id 表在 Rust 侧的三处登记互相一致——[`SPECIAL_COUNTER_IDS`] 不重复、
    /// [`SpecialCounterId`] 的 serde 名（设置 `counterModes` 的键）等于 `as_str`、
    /// `default_counter_modes()` 的键序等于 id 表。
    ///
    /// 与 TS 数组（`src/shared/counters.ts`）同序同集，原先由这里直接读 TS 源码逐项比对；
    /// r7-wasm0a 起 Rust 测试不再读 TS 源（WASM 重写批 0，Rust 为唯一真源）：id 表经对拍向量
    /// `specialCounterIds`（hm-app `tests/ts_contract.rs` 生成到 `src/shared/contract/vectors.ts`）
    /// 交给 `src/test/contractVectors.test.ts` 逐项比对，TS 改了数组没跟 Rust 就在那边红；
    /// Rust 多出的 id 由 TS 侧 `SPECIAL_COUNTER_IDS_COMPLETE` 编译期拦。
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

    /// R2：B2-21 之前的设置文件只有 54 项；读进来时新加的三项按 auto 补齐，老值原样保留。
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
        assert_eq!(out.len(), 78);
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
        ] {
            let row = out.get(&id).expect("新键已补齐");
            assert_eq!((row.mine, row.opp), (CounterVis::Auto, CounterVis::Auto));
        }
    }

    /// IR-G3-02（`src/test/sharedModules.test.ts`）：`shouldShowCounter` 三态——never 压过一切、always 连 0 也
    /// 显示、auto 交给协同判定。TS 表里 `undefined` 两行在 Rust 侧对应「模式表缺这一格按 auto」，见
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

    /// IR-G3-02 ①：对手侧不可得 / 单例计数器表（`counterSideAvailable`）——我方恒可用；对手侧只排除
    /// 单例（无界空宇）与对手日志不可得（发现次数 / 手牌龙数）；对手抽牌**张数**可得，`drawn` 不在内。
    #[test]
    fn counter_side_available_matches_the_shared_tables() {
        use super::counter_side_available;
        use crate::ipc::CounterSide;
        assert!(SPECIAL_COUNTER_IDS
            .iter()
            .all(|id| counter_side_available(*id, CounterSide::Mine)));
        let opp_unavailable: Vec<&str> = SPECIAL_COUNTER_IDS
            .iter()
            .filter(|id| !counter_side_available(**id, CounterSide::Opp))
            .map(|id| id.as_str())
            .collect();
        assert_eq!(opp_unavailable, ["discovers", "ceaseless", "dragonsInHand"]);
        assert!(counter_side_available(
            SpecialCounterId::Drawn,
            CounterSide::Opp
        ));
        assert_eq!(
            SPECIAL_COUNTER_IDS
                .iter()
                .filter(|id| counter_side_available(**id, CounterSide::Opp))
                .count(),
            75
        );
    }

    /// IR-E-04（`src/test/rendererR5Units.test.ts`）：每个计数器归哪一节与 TS `SPECIAL_COUNTER_TONE` 逐项相同
    /// （悬浮层 `COUNTER_SPECS` 的 `game` ≡ 这里的 `match`）；顺序即 [`SPECIAL_COUNTER_IDS`]。
    #[test]
    fn counter_tone_matches_special_counter_tone() {
        use super::{counter_tone, CounterBadgeTone as T};
        let want: [(&str, T); 78] = [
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
        ];
        let got: Vec<(&str, T)> = SPECIAL_COUNTER_IDS
            .iter()
            .map(|id| (id.as_str(), counter_tone(*id)))
            .collect();
        assert_eq!(got, want);
    }

    /// NEW-r10-frames-02 / B-09（r13）：悬浮层徽章与设置页读的「侧可显」「小节分组」是同一份——全部计数器 × 两侧逐格对拍
    /// 徽章路径（本模块）与设置页路径（`hm_core::counters_ui`，`hm-ui` 设置页与 `set-ui-mode` 用），徽章色调的线上字面量
    /// 等于设置页小节的 `data-counter-tone`。哪天有人在这里另抄一份表又改了一边，这条先红（C-22 当年修过的同类分叉）。
    #[test]
    fn badge_tables_are_the_settings_tables() {
        use super::{counter_side_available, counter_tone};
        use crate::counters_ui;
        use crate::ipc::CounterSide;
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
        assert_eq!(out.len(), 78);
        let row = out
            .get(&SpecialCounterId::Dragons)
            .expect("dragons 必在表内");
        assert_eq!(row.mine, CounterVis::Always);
        assert_eq!(row.opp, CounterVis::Auto);
    }
}
