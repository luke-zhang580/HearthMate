//! 卡库 / 内置快照 / 卡牌系列 / 官方卡表 / 衍生关系 / 卡组分析。
//!
//! # TS → Rust
//!
//! | TS | Rust |
//! | --- | --- |
//! | `archive/electron-ts:src/main/cards.ts` 的 `CardData` | [`CardData`]（= [`hm_core::cards_db::CardData`]），磁盘形态见 [`CardDataWire`] |
//! | `archive/electron-ts:src/main/cards.ts` 的 `CardsDb` 类 | [`db::CardsDb`] |
//! | `archive/electron-ts:src/main/cards.ts` 的 `cardDetailsLite` / `cardDetailsPayload` | [`hm_core::cards_db::CardData::to_lite`] + hm-app `ipc/cards.rs` 的 `get_card_details` 组装 |
//! | `archive/electron-ts:src/main/cardsSnapshot.ts` | [`snapshot`] |
//! | `archive/electron-ts:src/main/cardSets.ts` | [`sets`] |
//! | `archive/electron-ts:src/main/officialCards.ts` | [`official`] |
//! | （TS 版没有；F1-08 / WP-4F 国服官网卡库兜底） | [`cn_official`] |
//! | `archive/electron-ts:src/main/relatedData.ts` | [`related`] |
//! | `archive/electron-ts:src/main/firestonePack.ts` + `firestoneExtract.ts` | [`firestone`] |
//! | `archive/electron-ts:src/main/deckAnalysis.ts` | [`analysis`] |
//! | `src/shared/cardId.ts` | [`strip_set_prefix`] / [`card_id_lookup_keys`] / [`is_the_coin`]（转自 [`hm_core::card_id`]） |
//! | `archive/electron-ts:src/main/collate.ts` | [`compare_card_name`] / [`compare_key`]（转自 [`hm_core::collate`]，ICU4X zh 定序） |

//! # 内存形态与磁盘形态是两个类型
//!
//! [`CardData`] **就是** [`hm_core::cards_db::CardData`]：`hm_core::CardsDb` 的
//! `get / get_by_alias / get_by_dbf` 返回 `Option<&CardData>`（引用，不是拷贝），
//! 所以索引里存的必须是 hm-core 那个类型本身，不能是本包的等价物。
//!
//! 但磁盘契约管不了 hm-core：`cards-<locale>-v6.json` 的可选字段「缺省即不写」、
//! 整值 `f64` 要写成整数，这些 serde 细节不该爬进纯逻辑层。于是拆成两个类型：
//!
//! | 类型 | 职责 | serde |
//! | --- | --- | --- |
//! | [`CardData`]（hm-core） | 内存索引与全部查询的返回类型；`cost` 等为 `i64`，`collectible` / `bgPool` 为 `bool` | 无 |
//! | [`CardDataWire`] | 磁盘 / 网络形态（v6 缓存、随包快照、HSJSON 裁剪产物） | 有，逐字节对齐 TS |
//!
//! 转换只发生在**建索引那一刻**（消费 [`CardDataWire`] 的字段），落盘走的一直是
//! [`CardDataWire`]，因此 `bgPool` 这类「HSJSON 没给就不写」的字段不会因为内存里
//! 被摊平成 `false` 而多写进 JSON。两个结构体的 `From` 实现都是穷举字段的，
//! 任何一侧加字段都会直接编译不过。

pub mod analysis;
pub mod cn_official;
pub mod db;
pub mod firestone;
pub mod official;
pub mod related;
pub mod service;
pub mod sets;
pub mod snapshot;

pub use db::CardsDb;

pub use hm_core::card_id::{card_id_lookup_keys, is_the_coin, strip_set_prefix};
pub use hm_core::cards_db::{CardData, RuneCost};
pub use hm_core::collate::{compare_card_name, compare_key};

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

/// 卡牌库条目的**磁盘 / 网络形态**（`archive/electron-ts:src/main/cards.ts` 的 `CardData`）。
///
/// **磁盘格式**：`cards-<locale>-v6.json` 就是这个结构的数组；字段名与 TS 完全一致
/// （camelCase），可选字段缺省即不写。老缓存能被本结构直接读回来。
///
/// 内存索引用的是 [`CardData`]（hm-core 的那个），两者的分工见模块头。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardDataWire {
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
    pub rune_cost: Option<RuneCostWire>,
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

impl CardDataWire {
    /// `collectible === true`（TS 侧可选字段，缺省当 false）。
    #[must_use]
    pub fn is_collectible(&self) -> bool {
        self.collectible.unwrap_or(false)
    }

    /// 磁盘形态 → 内存形态（hm-core 的 [`CardData`]）。
    ///
    /// 数值一律取整：HSJSON 的 `cost` / `attack` / `health` / `techLevel` / `runeCost.*`
    /// 恒为整数（[`crate::cards::snapshot::is_valid_card_data`] 只放行有限值），
    /// 这里做唯一一次 `f64 → i64`；可选布尔按 TS 的「缺省当 false」摊平。
    #[must_use]
    pub fn to_core(&self) -> CardData {
        self.clone().into()
    }
}

impl From<CardDataWire> for CardData {
    /// 索引接管已解码卡表的字段；无需再克隆整份卡名、类型与关联列表。
    fn from(wire: CardDataWire) -> Self {
        Self {
            id: wire.id,
            dbf_id: wire.dbf_id,
            name: wire.name,
            cost: wire.cost as i64,
            card_type: wire.card_type,
            rarity: wire.rarity,
            card_class: wire.card_class,
            classes: wire.classes,
            set: wire.set,
            collectible: wire.collectible.unwrap_or(false),
            mechanics: wire.mechanics,
            entourage: wire.entourage,
            spell_school: wire.spell_school,
            rune_cost: wire.rune_cost.map(|rc| RuneCost {
                blood: rc.blood.unwrap_or(0.0) as i64,
                frost: rc.frost.unwrap_or(0.0) as i64,
                unholy: rc.unholy.unwrap_or(0.0) as i64,
            }),
            tech_level: wire.tech_level.map(|v| v as i64),
            races: wire.races,
            attack: wire.attack.map(|v| v as i64),
            health: wire.health.map(|v| v as i64),
            bg_pool: wire.bg_pool.unwrap_or(false),
            counterpart_dbf_id: wire.counterpart_dbf_id,
            deck_duplicate_dbf_id: wire.deck_duplicate_dbf_id,
        }
    }
}

/// 缓存与随包快照共用的类型化校验。字段类型由 serde 把关；可选字段 null 与缺省同义。
pub(crate) fn valid_wire_cards(cards: &[CardDataWire]) -> bool {
    const MAX_SAFE_INT: i64 = 9_007_199_254_740_991;
    let safe_positive = |n: i64| n > 0 && n <= MAX_SAFE_INT;
    !cards.is_empty()
        && cards.iter().all(|c| {
            !c.id.is_empty()
                && !c.name.is_empty()
                && safe_positive(c.dbf_id)
                && c.cost.is_finite()
                && c.counterpart_dbf_id.is_none_or(safe_positive)
                && c.deck_duplicate_dbf_id.is_none_or(safe_positive)
                && [c.tech_level, c.attack, c.health]
                    .into_iter()
                    .flatten()
                    .all(f64::is_finite)
                && c.rune_cost.is_none_or(|r| {
                    [r.blood, r.frost, r.unholy]
                        .into_iter()
                        .flatten()
                        .all(f64::is_finite)
                })
        })
}

impl From<&CardDataWire> for CardData {
    fn from(wire: &CardDataWire) -> Self {
        wire.to_core()
    }
}

impl From<&CardData> for CardDataWire {
    /// 内存形态 → 磁盘形态。
    ///
    /// **只用于测试与工具**：正常落盘路径写的一直是下载 / 快照解出来的原始
    /// [`CardDataWire`]，不经过这一步。原因是 `bgPool` / `collectible` 在 TS 侧是
    /// 「HSJSON 给了才写」的可选字段，而内存形态已经摊平成 `bool`，反向转换只能
    /// 无条件写出来——那会让 `cards-*-v6.json` 比 TS 版多出字段。
    fn from(core: &CardData) -> Self {
        Self {
            id: core.id.clone(),
            dbf_id: core.dbf_id,
            name: core.name.clone(),
            cost: core.cost as f64,
            card_type: core.card_type.clone(),
            rarity: core.rarity.clone(),
            card_class: core.card_class.clone(),
            classes: core.classes.clone(),
            set: core.set.clone(),
            collectible: Some(core.collectible),
            mechanics: core.mechanics.clone(),
            entourage: core.entourage.clone(),
            spell_school: core.spell_school.clone(),
            rune_cost: core.rune_cost.map(|rc| RuneCostWire {
                blood: Some(rc.blood as f64),
                frost: Some(rc.frost as f64),
                unholy: Some(rc.unholy as f64),
            }),
            tech_level: core.tech_level.map(|v| v as f64),
            races: core.races.clone(),
            attack: core.attack.map(|v| v as f64),
            health: core.health.map(|v| v as f64),
            bg_pool: Some(core.bg_pool),
            counterpart_dbf_id: core.counterpart_dbf_id,
            deck_duplicate_dbf_id: core.deck_duplicate_dbf_id,
        }
    }
}

/// 大写后的类型码；缺省为空串（与 TS 的 `(c.type ?? '').toUpperCase()` 一致）。
///
/// [`CardData`] 是 hm-core 的类型，本包加不了固有方法，写成自由函数。
#[must_use]
pub fn type_upper(card: &CardData) -> String {
    card.card_type.as_deref().unwrap_or("").to_ascii_uppercase()
}

/// 死亡骑士符文消耗的磁盘形态（`CardDataWire.runeCost`）。
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuneCostWire {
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

/* ─────────────────────────────── 原子写 ─────────────────────────────── */

/// 原子写 JSON：转发 [`crate::fs::write_json_atomic`]（TS `cards.ts` 的 `writeJsonAtomic`，缺省
/// fsync 档 = [`AtomicWriteOptions::durable`](crate::fs::AtomicWriteOptions::durable)，不缩进）。
///
/// 保留文件错误的动作、路径与来源；状态投影时才转成文字。
///
/// # Errors
/// 序列化失败、建目录失败、写临时文件失败、`rename` 失败。
pub(crate) fn write_json_atomic<T: serde::Serialize + ?Sized>(
    path: &std::path::Path,
    value: &T,
) -> Result<(), crate::fs::FsError> {
    crate::fs::write_json_atomic(path, &value, None, crate::fs::AtomicWriteOptions::durable())
}

/// 原子写字节：转发 [`crate::fs::write_file_atomic`] 的**省 fsync 档**
/// （[`AtomicWriteOptions::fast`](crate::fs::AtomicWriteOptions::fast)）。
///
/// 唯一调用方是卡图缓存：TS `cardArtCache.ts` 用的是不带 fsync 的 `fs.promises.writeFile`，
/// 缓存可再生、写得频繁，只要 rename 的原子性（不留半张图），不要三次 fsync。
///
/// # Errors
/// 建目录 / 写临时文件 / `rename` 失败。
pub(crate) fn write_bytes_atomic(
    path: &std::path::Path,
    bytes: &[u8],
) -> Result<(), crate::fs::FsError> {
    crate::fs::write_file_atomic(path, bytes, crate::fs::AtomicWriteOptions::fast())
}

/* ───────────────────── src/shared/cardId.ts / archive/electron-ts:src/main/collate.ts ─────────────────────

   两组函数都已由 hm-core 落地（`hm_core::card_id` / `hm_core::collate`），本包在文件
   顶部 re-export，不再自己实现：

   - `strip_set_prefix` / `card_id_lookup_keys` / `is_the_coin`：
     `hm_core::card_id`，与本包原实现逐条同口径（单测在 hm-core 那边）。
   - `compare_card_name` / `compare_key`：`hm_core::collate`，走 ICU4X 的 zh 默认
     （拼音）整理，与 Node `Intl.Collator(['zh-Hans-CN','zh'])` 逐字一致。
     本包原先那版是**无 ICU 的退化实现**（ASCII 大小写不敏感 + 码点序），
     曾以 `knownDivergence: cards/collate` 登记在本文件的文档注释里；
     hm-core 的 ICU4X 版合入后该偏差不复存在，登记随实现一并撤销。
*/

/// 卡池排序键：先费用后卡名（TS 里反复出现的
/// `(a, b) => a.cost - b.cost || compareCardName(a.name, b.name)`）。
#[must_use]
pub fn compare_by_cost_then_name(a: &CardData, b: &CardData) -> Ordering {
    a.cost
        .cmp(&b.cost)
        .then_with(|| compare_card_name(&a.name, &b.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_data_round_trips_v6_cache_shape() {
        // 逐字节兼容锁：TS 写出来的 cards-*-v6.json 条目必须能原样读回、原样写回。
        let text = r#"{"id":"CS2_029","dbfId":315,"name":"火球术","cost":4,"type":"SPELL","rarity":"FREE","cardClass":"MAGE","set":"CORE","collectible":true,"mechanics":["SECRET"],"attack":0}"#;
        let card: CardDataWire = serde_json::from_str(text).expect("parse");
        assert_eq!(card.id, "CS2_029");
        assert_eq!(card.dbf_id, 315);
        assert!(card.is_collectible());
        let core: CardData = card.clone().into();
        assert_eq!(core.cost, 4);
        assert!(core.collectible);
        assert!(core.has_mechanic("SECRET"));
        let back = serde_json::to_value(&card).expect("serialize");
        let orig: serde_json::Value = serde_json::from_str(text).expect("parse json");
        assert_eq!(back, orig);
    }

    /// 「另记」：卡库的原子写转发 `crate::fs`——字节与共享实现逐字相同（紧凑 JSON），
    /// 覆盖旧文件、不留临时文件；父路径是文件时如实报错。
    #[test]
    fn cards_atomic_writes_forward_to_shared_fs() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = dir.path().join("sub").join("cards-zhCN-v6.json");
        let value = serde_json::json!({ "a": [1, 2.5, "中"], "b": null });
        write_json_atomic(&file, &value).expect("首写");
        write_json_atomic(&file, &value).expect("覆盖写");
        assert_eq!(
            std::fs::read(&file).expect("读回"),
            crate::fs::to_json_bytes(&value, None).expect("共享序列化")
        );
        let art = dir.path().join("art").join("x.png");
        write_bytes_atomic(&art, b"\x89PNG").expect("写字节");
        assert_eq!(std::fs::read(&art).expect("读回"), b"\x89PNG");
        for d in [
            file.parent().expect("父目录"),
            art.parent().expect("父目录"),
        ] {
            let leftovers: Vec<_> = std::fs::read_dir(d)
                .expect("列目录")
                .filter_map(Result::ok)
                .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
                .collect();
            assert!(leftovers.is_empty(), "不留临时文件：{leftovers:?}");
        }
        let blocker = dir.path().join("blocker");
        std::fs::write(&blocker, "x").expect("占位文件");
        let err = write_json_atomic(&blocker.join("f.json"), &value).expect_err("父路径是文件");
        assert!(matches!(err, crate::fs::FsError::Io { .. }));
    }
}
