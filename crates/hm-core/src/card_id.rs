//! cardId 归一化（TS: `src/shared/cardId.ts`）。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `stripSetPrefix` | [`strip_set_prefix`] |
//! | `isTheCoin` | [`is_the_coin`] |
//! | `cardIdLookupKeys` | [`card_id_lookup_keys`] |
//! | `groupIdSet`（`hs/handPools.ts` / `cards.ts` 各一份） | [`group_id_set`] |
//!
//! D-17 的唯一实现：别处不得再写 `replace(/^(CORE_|VAN_)/i, '')` 或自造多键查找。

use std::sync::OnceLock;

use regex::Regex;

/// 剥去 `CORE_` / `VAN_` 集合前缀（大小写不敏感）。
///
/// TS 返回新串；Rust 返回入参的切片（零拷贝），调用方需要 `String` 时自行 `to_owned`。
#[must_use]
pub fn strip_set_prefix(card_id: &str) -> &str {
    let bytes = card_id.as_bytes();
    for prefix in ["CORE_", "VAN_"] {
        let n = prefix.len();
        // 按字节比较：前缀全是 ASCII，命中后 `n` 必然落在字符边界上，切片不会 panic。
        if bytes.len() >= n && bytes[..n].eq_ignore_ascii_case(prefix.as_bytes()) {
            return &card_id[n..];
        }
    }
    card_id
}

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

/// TS 的 `/^(?:[A-Z][A-Z0-9]*_)(?:EVENT_)?COIN\d*$/i`。
fn coin_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        // 正则字面量与 TS 逐字符一致；`(?i)` 对应 TS 的 `/i`。
        Regex::new(r"(?i)^(?:[A-Z][A-Z0-9]*_)(?:EVENT_)?COIN\d*$").expect("内置正则必然可编译")
    })
}

/// `CORE_` / `VAN_` 复刻与基础 id 的互查键：
/// `[原 id, 剥前缀 id, CORE_+剥前缀, VAN_+剥前缀]`，去重保序。
///
/// 查表两端都用它建键 / 取键即可对上（解包键、云端表键与对局 id 前缀写法不一致）。
#[must_use]
pub fn card_id_lookup_keys(card_id: &str) -> Vec<String> {
    if card_id.is_empty() {
        return Vec::new();
    }
    let stripped = strip_set_prefix(card_id);
    let mut keys = vec![card_id.to_owned()];
    if stripped != card_id {
        keys.push(stripped.to_owned());
    }
    for prefix in ["CORE_", "VAN_"] {
        let alt = format!("{prefix}{stripped}");
        if !keys.contains(&alt) {
            keys.push(alt);
        }
    }
    keys
}

/// 把一组 id 展成多键集合（每个 id 的 [`card_id_lookup_keys`] 求并，保序去重）。
///
/// 手牌具名池（`hm_core::rules::hand_pools`）与卡库的 Firestone 分组判定共用（TD-03）。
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

#[cfg(test)]
mod tests {
    use super::{card_id_lookup_keys, is_the_coin, strip_set_prefix};

    #[test]
    fn strips_core_and_van_case_insensitively() {
        assert_eq!(strip_set_prefix("CORE_EX1_609"), "EX1_609");
        assert_eq!(strip_set_prefix("core_EX1_609"), "EX1_609");
        assert_eq!(strip_set_prefix("VAN_EX1_609"), "EX1_609");
        assert_eq!(strip_set_prefix("EX1_609"), "EX1_609");
        assert_eq!(strip_set_prefix("CORE"), "CORE");
        assert_eq!(strip_set_prefix(""), "");
        // 只剥一次（TS 的 `replace` 非全局）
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
