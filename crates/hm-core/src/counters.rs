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
//! 三态可见性（`shouldShowCounter` / `counterVisSelectValue`）、`SINGLETON_COUNTER_IDS` /
//! `OPP_UNAVAILABLE_COUNTER_IDS` 与 `counterSideAvailable` 只有渲染层消费，不在 Rust 侧重复。

pub use crate::types::{
    default_counter_modes, CounterModes, CounterSideModes, CounterVis, SpecialCounterId,
    SPECIAL_COUNTER_IDS,
};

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
        assert_eq!(SPECIAL_COUNTER_IDS.len(), 57);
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
        assert_eq!(out.len(), 57);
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
        ] {
            let row = out.get(&id).expect("新键已补齐");
            assert_eq!((row.mine, row.opp), (CounterVis::Auto, CounterVis::Auto));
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
        assert_eq!(out.len(), 57);
        let row = out
            .get(&SpecialCounterId::Dragons)
            .expect("dragons 必在表内");
        assert_eq!(row.mine, CounterVis::Always);
        assert_eq!(row.opp, CounterVis::Auto);
    }
}
