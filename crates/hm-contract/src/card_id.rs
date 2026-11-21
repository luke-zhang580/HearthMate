//! cardId 集合前缀归一与多键互查（全仓唯一实现）。
//!
//! 从 `hm_core::card_id` 移到这里：`hm-ui` 只依赖本 crate，悬浮层卡牌大图的 meta 行要按卡 id
//! 多键回查 `metaStats`，此前只能在 `hm-ui`
//! `overlay/zoom.rs` 逐行平移一份，与宿主没有任何对拍——「别处不得自造多键查找」在渲染层破了口。
//! 现收成本模块一份：宿主经 `hm_core::card_id` 重导出调用（原路径与全部调用点不变），`hm-ui` 直接调。
//! 幸运币判定 `is_the_coin` 要正则、多键集合 `group_id_set` 只有宿主用，二者留在 `hm_core::card_id`。
//!
//! 纯函数、无 IO、可编到 wasm32（同 [`crate::jsfmt`] 的例外）。写法不引入切片越界的 panic 分支（`get` 取前缀与余串），
//! 与原实现逐值相同：前缀全是 ASCII，按字节比中之后余串的起点必在字符边界上。

/// 会被剥掉的集合前缀（经典复刻 `CORE_` / 怀旧 `VAN_`），大小写不敏感；顺序即多键互查里补前缀的顺序。
const SET_PREFIXES: [&str; 2] = ["CORE_", "VAN_"];

// 呓语魔橱（117307）是独立核心卡，满怀希望的树妖（113328）不是它的原版。
// 共享归一入口必须保留这个区别，否则牌库数量、云端胜率和候选池都会串牌。
fn is_independent_set_card(card_id: &str) -> bool {
    card_id.eq_ignore_ascii_case("CORE_EDR_001")
}

/// 剥去 `CORE_` / `VAN_` 集合前缀（大小写不敏感，只剥一次）。已确认不是复刻的独立核心卡保留原 id。
///
/// 返回入参的切片（零拷贝），调用方需要 `String` 时自行 `to_owned`。
#[must_use]
pub fn strip_set_prefix(card_id: &str) -> &str {
    if is_independent_set_card(card_id) {
        return card_id;
    }
    let bytes = card_id.as_bytes();
    for prefix in SET_PREFIXES {
        let n = prefix.len();
        let hit = bytes
            .get(..n)
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()));
        if hit {
            // 命中的前 n 个字节全是 ASCII，`n` 必是字符边界：`get` 恒为 `Some`，回退分支只为不留 panic 路径
            return card_id.get(n..).unwrap_or(card_id);
        }
    }
    card_id
}

/// `CORE_` / `VAN_` 复刻与基础 id 的互查键：`[原 id, 剥前缀 id, CORE_+剥前缀, VAN_+剥前缀]`，去重保序。
/// 空 id 没有键，独立核心卡不参与别名互查。
///
/// 查表两端都用它建键 / 取键即可对上（解包键、云端表键与对局 id 的前缀写法不一致）。
#[must_use]
pub fn card_id_lookup_keys(card_id: &str) -> Vec<String> {
    if card_id.is_empty() {
        return Vec::new();
    }
    let stripped = strip_set_prefix(card_id);
    let mut keys = vec![card_id.to_owned()];
    if is_independent_set_card(card_id) {
        return keys;
    }
    if stripped != card_id {
        keys.push(stripped.to_owned());
    }
    for prefix in SET_PREFIXES {
        let alt = format!("{prefix}{stripped}");
        if !is_independent_set_card(&alt) && !keys.contains(&alt) {
            keys.push(alt);
        }
    }
    keys
}

/// 上游云统计偶发的混写核心前缀 `Core_<基础 id>`（独立核心卡与空 id 不生成此别名）。
#[must_use]
pub fn mixed_case_core_alias(card_id: &str) -> Option<String> {
    if card_id.is_empty() || is_independent_set_card(card_id) {
        return None;
    }
    let alt = format!("Core_{}", strip_set_prefix(card_id));
    (!is_independent_set_card(&alt)).then_some(alt)
}

#[cfg(test)]
mod tests {
    use super::{card_id_lookup_keys, strip_set_prefix};

    /// 逐条对拍的向量，
    /// 外加只剥一次、小写 `van_`、非 ASCII 余串三条边界。
    #[test]
    fn strip_set_prefix_matches_ts_vectors() {
        let cases = [
            ("CORE_CS2_029", "CS2_029"),
            ("VAN_EX1_001", "EX1_001"),
            ("core_EX1_002", "EX1_002"),
            ("CS2_029", "CS2_029"),
            ("CORE", "CORE"),
            ("", ""),
            // 只剥一次
            ("CORE_VAN_X", "VAN_X"),
            ("van_EX1_609", "EX1_609"),
            // 前缀之后是多字节字符：余串从字符边界起，不 panic
            ("CORE_卡牌", "卡牌"),
            // 前 5 字节落在多字节字符中间：不是前缀，原样返回
            ("卡牌_X", "卡牌_X"),
        ];
        for (input, want) in cases {
            assert_eq!(strip_set_prefix(input), want, "输入 {input:?}");
        }
    }

    /// 同上，多键：原 id 打头、剥前缀其次、再按 `CORE_` → `VAN_` 补，去重保序；空 id 无键。
    #[test]
    fn lookup_keys_match_ts_vectors() {
        let cases: [(&str, &[&str]); 6] = [
            ("CORE_CS2_029", &["CORE_CS2_029", "CS2_029", "VAN_CS2_029"]),
            ("VAN_EX1_001", &["VAN_EX1_001", "EX1_001", "CORE_EX1_001"]),
            (
                "core_EX1_002",
                &["core_EX1_002", "EX1_002", "CORE_EX1_002", "VAN_EX1_002"],
            ),
            ("CS2_029", &["CS2_029", "CORE_CS2_029", "VAN_CS2_029"]),
            ("CORE", &["CORE", "CORE_CORE", "VAN_CORE"]),
            ("", &[]),
        ];
        for (input, want) in cases {
            assert_eq!(card_id_lookup_keys(input), want, "输入 {input:?}");
        }
    }

    /// 建键 / 取键两端对得上（多键互查的用途本身）：同一张牌的三种写法，任一写法的键集都含另外两种写法。
    #[test]
    fn lookup_keys_link_every_spelling_of_one_card() {
        let spellings = ["EX1_609", "CORE_EX1_609", "VAN_EX1_609"];
        for a in spellings {
            let keys = card_id_lookup_keys(a);
            for b in spellings {
                assert!(keys.iter().any(|k| k == b), "{a} 的键集缺 {b}：{keys:?}");
            }
        }
    }

    #[test]
    fn mixed_case_core_alias_respects_independent_cards() {
        assert_eq!(
            super::mixed_case_core_alias("CS2_029").as_deref(),
            Some("Core_CS2_029")
        );
        assert_eq!(
            super::mixed_case_core_alias("CORE_CS2_029").as_deref(),
            Some("Core_CS2_029")
        );
        assert_eq!(super::mixed_case_core_alias("CORE_EDR_001"), None);
        assert_eq!(super::mixed_case_core_alias("EDR_001"), None);
        assert_eq!(super::mixed_case_core_alias(""), None);
    }
}
