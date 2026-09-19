//! 卡库 / 内置快照 / 卡牌系列 / 官方卡表 / 衍生关系 / 卡组分析。
//!
//! # TS → Rust
//!
//! | TS | Rust |
//! | --- | --- |
//! | `src/main/cards.ts` 的 `CardData` | [`CardData`] |
//! | `src/main/cards.ts` 的 `CardsDb` 类 | [`db::CardsDb`] |
//! | `src/main/cards.ts` 的 `cardDetailsLite` / `cardDetailsPayload` | [`db::card_details_lite`] 等 |
//! | `src/main/cardsSnapshot.ts` | [`snapshot`] |
//! | `src/main/cardSets.ts` | [`sets`] |
//! | `src/main/officialCards.ts` | [`official`] |
//! | `src/main/relatedData.ts` | [`related`] |
//! | `src/main/firestonePack.ts` + `firestoneExtract.ts` | [`firestone`] |
//! | `src/main/deckAnalysis.ts` | [`analysis`] |
//! | `src/shared/cardId.ts` | [`strip_set_prefix`] / [`card_id_lookup_keys`] / [`is_the_coin`] |
//! | `src/main/collate.ts` | [`compare_card_name`] / [`compare_key`] |

pub mod analysis;
pub mod db;
pub mod firestone;
pub mod official;
pub mod related;
pub mod sets;
pub mod snapshot;

pub use db::CardsDb;

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

/// 卡牌库条目（`src/main/cards.ts` 的 `CardData`）。
///
/// **磁盘格式**：`cards-<locale>-v6.json` 就是这个结构的数组；字段名与 TS 完全一致
/// （camelCase），可选字段缺省即不写。老缓存能被本结构直接读回来。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardData {
    pub id: String,
    pub dbf_id: i64,
    pub name: String,
    #[serde(serialize_with = "serialize_f64_compact")]
    pub cost: f64,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub card_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rarity: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_class: Option<String>,
    /// HearthstoneJSON 多职业字段；存在时优先于 `card_class` 判定可用职业。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub classes: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub set: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collectible: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mechanics: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entourage: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spell_school: Option<String>,
    /// 死亡骑士符文消耗（HearthstoneJSON `runeCost`）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rune_cost: Option<RuneCost>,
    /// 酒馆战棋：酒馆等级（HearthstoneJSON `techLevel`）。
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_opt_f64_compact"
    )]
    pub tech_level: Option<f64>,
    /// 酒馆战棋：种族列表（HearthstoneJSON `races`；无则回退 `race`）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub races: Option<Vec<String>>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_opt_f64_compact"
    )]
    pub attack: Option<f64>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_opt_f64_compact"
    )]
    pub health: Option<f64>,
    /// 是否当前随从池成员（HearthstoneJSON `isBattlegroundsPoolMinion`）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg_pool: Option<bool>,
    /// `counterpartCards[0]`：同卡另一套的 dbfId（Firestone `getRootCardId`）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub counterpart_dbf_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deck_duplicate_dbf_id: Option<i64>,
}

impl CardData {
    /// `collectible === true`（TS 侧可选字段，缺省当 false）。
    #[must_use]
    pub fn is_collectible(&self) -> bool {
        self.collectible.unwrap_or(false)
    }

    /// 大写后的类型码；缺省为空串（与 TS 的 `(c.type ?? '').toUpperCase()` 一致）。
    #[must_use]
    pub fn type_upper(&self) -> String {
        self.card_type.as_deref().unwrap_or("").to_ascii_uppercase()
    }

    /// `mechanics` 是否含某标记。
    #[must_use]
    pub fn has_mechanic(&self, mechanic: &str) -> bool {
        self.mechanics
            .as_ref()
            .is_some_and(|m| m.iter().any(|x| x == mechanic))
    }

    /// 费用取整（VM 侧 `cost` 是 `i64`；HSJSON 的 cost 恒为整数，这里只做一次转换）。
    #[must_use]
    pub fn cost_i64(&self) -> i64 {
        self.cost as i64
    }
}

/// 死亡骑士符文消耗（`CardData.runeCost`）。
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuneCost {
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_opt_f64_compact"
    )]
    pub blood: Option<f64>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_opt_f64_compact"
    )]
    pub frost: Option<f64>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "serialize_opt_f64_compact"
    )]
    pub unholy: Option<f64>,
}

/* ───────────────────────── 整数形态的 f64 序列化 ───────────────────────── */

/// 把整值 `f64` 写成 JSON 整数（`4` 而不是 `4.0`）。
///
/// **磁盘逐字节兼容所需**：TS 侧 `JSON.stringify(4)` 出的是 `4`，Rust 默认 `f64`
/// 序列化出 `4.0`。两者语义相同，但 `cards-*-v6.json` / 云信封这些文件是要和 TS 版
/// 互读的，字节形态保持一致更省心（降级回 TS 版时也不会出现「多了个 .0」的 diff）。
pub(crate) fn serialize_f64_compact<S: serde::Serializer>(
    value: &f64,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    if value.is_finite() && value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_991.0 {
        serializer.serialize_i64(*value as i64)
    } else {
        serializer.serialize_f64(*value)
    }
}

/// [`serialize_f64_compact`] 的 `Option` 版（与 `skip_serializing_if` 搭配）。
pub(crate) fn serialize_opt_f64_compact<S: serde::Serializer>(
    value: &Option<f64>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match value {
        Some(v) => serialize_f64_compact(v, serializer),
        None => serializer.serialize_none(),
    }
}

/* ───────────────────────── 原子写（临时实现） ───────────────────────── */

/// 原子写 JSON（同目录临时文件 + `rename`）。
///
/// > **临时实现**。`src/main/fsSafe.ts` → `hm_data::fs` 归 **W1-stores**；那个模块落地后
/// > 本函数改为转发（签名刻意保持一致：`Result<(), String>`，错误文本进
/// > `persistError` / `relatedPersistError` 一类的状态字段）。
/// > 这里只做本包必须的最小口径：同目录 `.tmp-<pid>-<nanos>` + `rename`，
/// > 不含 fsync 档位与 `.corrupt-<ts>` 备份（那两件是 W1-stores 的职责）。
///
/// # Errors
/// 序列化失败、建目录失败、写临时文件失败、`rename` 失败。
pub(crate) fn write_json_atomic<T: serde::Serialize + ?Sized>(
    path: &std::path::Path,
    value: &T,
) -> Result<(), String> {
    let text = serde_json::to_string(value).map_err(|e| e.to_string())?;
    write_bytes_atomic(path, text.as_bytes())
}

/// 原子写字节。见 [`write_json_atomic`] 的临时实现说明。
///
/// # Errors
/// 建目录 / 写临时文件 / `rename` 失败。
pub(crate) fn write_bytes_atomic(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path
        .parent()
        .ok_or_else(|| format!("no parent dir for {}", path.display()))?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let tmp = dir.join(format!(
        ".{}.tmp-{}-{nanos}",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("out"),
        std::process::id()
    ));
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e.to_string())
        }
    }
}

/* ───────────────────────── src/shared/cardId.ts ───────────────────────── */

/// 剥去 `CORE_` / `VAN_` 集合前缀（大小写不敏感）。
///
/// > 唯一实现在 TS 侧的 `src/shared/cardId.ts`；架构表把它归给 `hm-core::card_id`
/// > （W1-rules）。那个模块尚未落地，本包先在这里实现；波次 2 合并时若 hm-core 已有，
/// > 改成 re-export 即可（行为必须一致，本文件的单测就是口径锁）。
#[must_use]
pub fn strip_set_prefix(card_id: &str) -> &str {
    for prefix in ["CORE_", "VAN_"] {
        if card_id.len() >= prefix.len() && card_id[..prefix.len()].eq_ignore_ascii_case(prefix) {
            return &card_id[prefix.len()..];
        }
    }
    card_id
}

/// `CORE_` / `VAN_` 复刻与基础 id 的互查键：`[原 id, 剥前缀 id, CORE_+剥前缀, VAN_+剥前缀]`，
/// 去重保序。查表两端都用它建键 / 取键。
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
        if !keys.iter().any(|k| k == &alt) {
            keys.push(alt);
        }
    }
    keys
}

/// 开局幸运币（后手判定）。经典 id 是 `GAME_005`；各资料片有皮肤变体
/// （`REV_COIN2` / `TLC_COIN1` / `JAIL_EVENT_COIN`…）。不认附魔 `GAME_005e`、剧情多枚币。
#[must_use]
pub fn is_the_coin(card_id: &str) -> bool {
    if card_id.is_empty() {
        return false;
    }
    let id = strip_set_prefix(card_id);
    if id == "GAME_005" {
        return true;
    }
    // TS：/^(?:[A-Z][A-Z0-9]*_)(?:EVENT_)?COIN\d*$/i
    let Some((prefix, rest)) = id.split_once('_') else {
        return false;
    };
    if prefix.is_empty() {
        return false;
    }
    let mut chars = prefix.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric()) {
        return false;
    }
    let tail = rest.strip_prefix("EVENT_").unwrap_or(rest);
    let Some(digits) = strip_prefix_ci(tail, "COIN") else {
        return false;
    };
    digits.chars().all(|c| c.is_ascii_digit())
}

fn strip_prefix_ci<'a>(value: &'a str, prefix: &str) -> Option<&'a str> {
    if value.len() >= prefix.len() && value[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&value[prefix.len()..])
    } else {
        None
    }
}

/* ───────────────────────── src/main/collate.ts ───────────────────────── */

/// 卡名定序（TS 的 `compareCardName`，`Intl.Collator(['zh-Hans-CN','zh'])`）。
///
/// # 已知偏差（`knownDivergence: cards/collate`）
///
/// TS 用 ICU 的 zh 定序：汉字按**拼音**排。Rust 标准库没有 ICU，本仓库也不打算为排序
/// 引入 `icu_collator`（数据包 >10 MB，且九个 worktree 共用 target）。这里的口径是：
///
/// 1. ASCII 段按**大小写不敏感**比较（与 ICU 的拉丁一级权重一致，`Ace` < `ace` 只在
///    末位平手键上体现），
/// 2. 非 ASCII 退化为码点序。
///
/// 影响面：只有**中文卡名列表的显示顺序**（奥秘候选池、生成池、衍生卡浮窗）。
/// 数值、命中判定、金标 JSON 的键序（canonical JSON 自己排序）都不受影响。
/// 波次 2 若接入 ICU，替换本函数一处即可。
#[must_use]
pub fn compare_card_name(a: &str, b: &str) -> Ordering {
    let mut ai = a.chars();
    let mut bi = b.chars();
    loop {
        match (ai.next(), bi.next()) {
            (None, None) => break,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let (lx, ly) = (lower_ascii(x), lower_ascii(y));
                if lx != ly {
                    return lx.cmp(&ly);
                }
            }
        }
    }
    // 一级权重相同：按原串码点序定末位，保证全序且确定。
    a.cmp(b)
}

fn lower_ascii(c: char) -> char {
    if c.is_ascii_uppercase() {
        c.to_ascii_lowercase()
    } else {
        c
    }
}

/// 键序定序（TS 的 `compareKey`）：cardId / race / school 等 ASCII 键按码点序，
/// 不受系统 locale 影响。
#[must_use]
pub fn compare_key(a: &str, b: &str) -> Ordering {
    a.cmp(b)
}

/// 卡池排序键：先费用后卡名（TS 里反复出现的
/// `(a, b) => a.cost - b.cost || compareCardName(a.name, b.name)`）。
#[must_use]
pub fn compare_by_cost_then_name(a: &CardData, b: &CardData) -> Ordering {
    a.cost
        .partial_cmp(&b.cost)
        .unwrap_or(Ordering::Equal)
        .then_with(|| compare_card_name(&a.name, &b.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_set_prefix_is_case_insensitive() {
        assert_eq!(strip_set_prefix("CORE_CS2_029"), "CS2_029");
        assert_eq!(strip_set_prefix("Core_CS2_029"), "CS2_029");
        assert_eq!(strip_set_prefix("VAN_EX1_001"), "EX1_001");
        assert_eq!(strip_set_prefix("CS2_029"), "CS2_029");
        assert_eq!(strip_set_prefix(""), "");
    }

    #[test]
    fn lookup_keys_match_ts_order_and_dedupe() {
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

    #[test]
    fn the_coin_variants() {
        assert!(is_the_coin("GAME_005"));
        assert!(is_the_coin("CORE_GAME_005"));
        assert!(is_the_coin("REV_COIN2"));
        assert!(is_the_coin("TLC_COIN1"));
        assert!(is_the_coin("JAIL_EVENT_COIN"));
        assert!(!is_the_coin("GAME_005e"));
        assert!(!is_the_coin(""));
        assert!(!is_the_coin("COIN"));
    }

    #[test]
    fn compare_card_name_is_case_insensitive_first() {
        assert_eq!(compare_card_name("apple", "Banana"), Ordering::Less);
        assert_eq!(compare_card_name("Apple", "apple"), Ordering::Less);
        assert_eq!(compare_card_name("same", "same"), Ordering::Equal);
    }

    #[test]
    fn compare_key_is_code_point_order() {
        assert_eq!(compare_key("A", "a"), Ordering::Less);
        assert_eq!(compare_key("b", "a"), Ordering::Greater);
    }

    #[test]
    fn card_data_round_trips_v6_cache_shape() {
        // 逐字节兼容锁：TS 写出来的 cards-*-v6.json 条目必须能原样读回、原样写回。
        let text = r#"{"id":"CS2_029","dbfId":315,"name":"火球术","cost":4,"type":"SPELL","rarity":"FREE","cardClass":"MAGE","set":"CORE","collectible":true,"mechanics":["SECRET"],"attack":0}"#;
        let card: CardData = serde_json::from_str(text).expect("parse");
        assert_eq!(card.id, "CS2_029");
        assert_eq!(card.dbf_id, 315);
        assert!(card.is_collectible());
        assert!(card.has_mechanic("SECRET"));
        let back = serde_json::to_value(&card).expect("serialize");
        let orig: serde_json::Value = serde_json::from_str(text).expect("parse json");
        assert_eq!(back, orig);
    }
}
