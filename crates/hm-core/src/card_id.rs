//! `src/shared/cardId.ts` 的机械翻译：cardId 归一（D-17 唯一实现）。
//!
//! TS 侧用正则；这里逐字符手写等价实现，避免把 `regex` 拉进这三个热点函数
//! （`strip_set_prefix` 在逐事件路径上每张牌都要调一次）。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `stripSetPrefix` | [`strip_set_prefix`] |
//! | `isTheCoin` | [`is_the_coin`] |
//! | `cardIdLookupKeys` | [`card_id_lookup_keys`] |

/// 剥去 `CORE_` / `VAN_` 集合前缀（大小写不敏感）。
///
/// TS：`cardId.replace(/^(CORE_|VAN_)/i, '')` —— 只剥一次（`replace` 非全局）。
#[must_use]
pub fn strip_set_prefix(card_id: &str) -> &str {
    for prefix in ["CORE_", "VAN_"] {
        if card_id.len() >= prefix.len() && card_id[..prefix.len()].eq_ignore_ascii_case(prefix) {
            return &card_id[prefix.len()..];
        }
    }
    card_id
}

/// 开局幸运币（后手判定）。
///
/// TS：`GAME_005` 或 `/^(?:[A-Z][A-Z0-9]*_)(?:EVENT_)?COIN\d*$/i`。
/// 不认附魔 `GAME_005e`、剧情多枚币。
#[must_use]
pub fn is_the_coin(card_id: &str) -> bool {
    if card_id.is_empty() {
        return false;
    }
    let id = strip_set_prefix(card_id);
    if id == "GAME_005" {
        return true;
    }
    coin_pattern(id)
}

/// `^(?:[A-Z][A-Z0-9]*_)(?:EVENT_)?COIN\d*$`，大小写不敏感。
fn coin_pattern(id: &str) -> bool {
    let bytes = id.as_bytes();
    // `[A-Z]`
    if bytes.is_empty() || !bytes[0].is_ascii_alphabetic() {
        return false;
    }
    // `[A-Z0-9]*_`：取第一个下划线；前缀必须全是字母数字
    let Some(us) = bytes.iter().position(|b| *b == b'_') else {
        return false;
    };
    if !bytes[1..us].iter().all(u8::is_ascii_alphanumeric) {
        return false;
    }
    let mut rest = &id[us + 1..];
    // `(?:EVENT_)?`
    if rest.len() >= 6 && rest[..6].eq_ignore_ascii_case("EVENT_") {
        rest = &rest[6..];
    }
    // `COIN\d*`
    if rest.len() < 4 || !rest[..4].eq_ignore_ascii_case("COIN") {
        return false;
    }
    rest[4..].bytes().all(|b| b.is_ascii_digit())
}

/// `CORE_` / `VAN_` 复刻与基础 id 的互查键：`[原 id, 剥前缀 id, CORE_+剥前缀, VAN_+剥前缀]`，
/// 去重保序。
#[must_use]
pub fn card_id_lookup_keys(card_id: &str) -> Vec<String> {
    if card_id.is_empty() {
        return Vec::new();
    }
    let stripped = strip_set_prefix(card_id);
    let mut keys = vec![card_id.to_string()];
    if stripped != card_id {
        keys.push(stripped.to_string());
    }
    for prefix in ["CORE_", "VAN_"] {
        let alt = format!("{prefix}{stripped}");
        if !keys.contains(&alt) {
            keys.push(alt);
        }
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::{card_id_lookup_keys, is_the_coin, strip_set_prefix};

    #[test]
    fn strips_only_the_leading_set_prefix() {
        assert_eq!(strip_set_prefix("CORE_CS2_029"), "CS2_029");
        assert_eq!(strip_set_prefix("core_CS2_029"), "CS2_029");
        assert_eq!(strip_set_prefix("VAN_EX1_001"), "EX1_001");
        assert_eq!(strip_set_prefix("CS2_029"), "CS2_029");
        // 只剥一次
        assert_eq!(strip_set_prefix("CORE_VAN_X"), "VAN_X");
    }

    #[test]
    fn recognises_coin_variants() {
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
    fn lookup_keys_are_deduped_and_ordered() {
        assert_eq!(
            card_id_lookup_keys("CS2_029"),
            vec!["CS2_029", "CORE_CS2_029", "VAN_CS2_029"]
        );
        assert_eq!(
            card_id_lookup_keys("CORE_CS2_029"),
            vec!["CORE_CS2_029", "CS2_029", "VAN_CS2_029"]
        );
        assert!(card_id_lookup_keys("").is_empty());
    }
}
