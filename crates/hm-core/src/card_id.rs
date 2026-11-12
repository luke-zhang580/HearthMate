//! cardId 归一化。
//!
//! 系列前缀剥除与多键查找统一使用本模块重导出的函数，避免调用方自造归一化口径。
//!
//! [`crate::card_id::strip_set_prefix`] / [`crate::card_id::card_id_lookup_keys`]
//! 定义在 [`hm_contract::card_id`]（纯函数、可编到 wasm32），这里重导出。
//! 宿主经 `hm_core::card_id` 调用，`hm-ui` 直接调用 hm-contract 中的同一实现。
//! 逐值用例在 hm-contract `card_id::tests`，本模块的同名用例验证重导出仍遵循同一口径。

use std::sync::OnceLock;

use regex::Regex;

pub use hm_contract::card_id::{card_id_lookup_keys, strip_set_prefix};

/// 开局幸运币（后手判定）。
///
/// 经典 id 是 `GAME_005`；各资料片有皮肤变体（`REV_COIN2` / `TLC_COIN1` /
/// `JAIL_EVENT_COIN` …）。不认附魔 `GAME_005e`、剧情多枚币。
#[must_use]
pub fn is_the_coin(card_id: &str) -> bool {
    if card_id.is_empty() {
        return false;
    }
    let id = strip_set_prefix(card_id);
    if id == "GAME_005" {
        return true;
    }
    coin_re().is_match(id)
}

/// 幸运币皮肤的卡号形状：`<系列>_COIN[n]` / `<系列>_EVENT_COIN[n]`（数字可省，系列段以字母开头；大小写不敏感）。
fn coin_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(?:[A-Z][A-Z0-9]*_)(?:EVENT_)?COIN\d*$").expect("内置正则必然可编译")
    })
}

/// 把一组 id 展成多键集合（每个 id 的 [`crate::card_id::card_id_lookup_keys`] 求并，保序去重）。
///
/// 手牌具名池（`hm_core::rules::hand_pools`）与卡库的 Firestone 分组判定共用。
#[must_use]
pub fn group_id_set<S: AsRef<str>>(ids: &[S]) -> indexmap::IndexSet<String> {
    let mut out = indexmap::IndexSet::new();
    for id in ids {
        for key in card_id_lookup_keys(id.as_ref()) {
            out.insert(key);
        }
    }
    out
}

/// This Deathrattle fills the other player’s hand exclusively with Coins.
pub(crate) const TIMELESS_CHEST: &str = "TIME_713t";
pub(crate) const ELEMENTAL_OF_MADNESS: &str = "BE_870";

#[cfg(test)]
mod tests {
    // `strip_set_prefix` / `card_id_lookup_keys` 经 `super` 取的是重导出（定义在 hm-contract）：这两条锁的是
    // 宿主路径 `hm_core::card_id::…` 仍指向同一口径；逐值向量在 hm-contract `card_id::tests`。
    use super::{card_id_lookup_keys, is_the_coin, strip_set_prefix};

    #[test]
    fn strips_core_and_van_case_insensitively() {
        assert_eq!(strip_set_prefix("CORE_EX1_609"), "EX1_609");
        assert_eq!(strip_set_prefix("core_EX1_609"), "EX1_609");
        assert_eq!(strip_set_prefix("VAN_EX1_609"), "EX1_609");
        assert_eq!(strip_set_prefix("EX1_609"), "EX1_609");
        assert_eq!(strip_set_prefix("CORE"), "CORE");
        assert_eq!(strip_set_prefix(""), "");
        // 只剥一次，不循环剥
        assert_eq!(strip_set_prefix("CORE_VAN_X"), "VAN_X");
    }

    #[test]
    fn recognizes_coin_skins_only() {
        assert!(is_the_coin("GAME_005"));
        assert!(is_the_coin("CORE_GAME_005"));
        assert!(is_the_coin("REV_COIN2"));
        assert!(is_the_coin("TLC_COIN1"));
        assert!(is_the_coin("JAIL_EVENT_COIN"));
        assert!(!is_the_coin("GAME_005e"));
        assert!(!is_the_coin(""));
        assert!(!is_the_coin("COIN"));
        assert!(!is_the_coin("_COIN"));
    }

    #[test]
    fn lookup_keys_dedupe_and_keep_order() {
        assert_eq!(
            card_id_lookup_keys("EX1_609"),
            vec!["EX1_609", "CORE_EX1_609", "VAN_EX1_609"]
        );
        assert_eq!(
            card_id_lookup_keys("CORE_EX1_609"),
            vec!["CORE_EX1_609", "EX1_609", "VAN_EX1_609"]
        );
        assert!(card_id_lookup_keys("").is_empty());
    }
}
