//! 对局 Oracle：查询卡 → 已观测集合（TS: `archive/electron-ts:src/main/hs/oracles.ts`）。
//!
//! **不是**发现 / 生成池。id 不含 `CORE_` / `VAN_`（查询时归一化）。无名称启发式。
//!
//! * `tess`：本局我方打出的「其他职业」牌（不含中立、不含自身职业）。
//!   Tess Greymane / Contraband Stash。
//! * `mixtape`：本局对手从手牌打出的已知牌（同 cardId 去重）。
//! * `held3`：持有期间施放的法术（Sivara / Tidepool Pupil 最多 3 张；
//!   Hedra / Mantle Shaper 不封顶）。按次入账，同名不去重；弹回手开始新持有期。
//! * `fizzle`：快照手牌；打出前为当前手牌，战吼后为冻结快照。
//! * `macaw`：将重复的上一个战吼随从（不含自身）。
//!
//! 未知身份只计数量，不推断。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `OracleKind` | [`OracleKind`]（在 [`crate::types`]） |
//! | `ORACLE_RULES` | `OracleTables::rules`（测试访问器） |
//! | `oracleBaseId` | [`oracle_base_id`] |
//! | `oracleOf` | [`OracleTables::oracle_of`] |
//! | `heldOracleCap` | [`OracleTables::held_oracle_cap`] |
//! | （无，Rust 新增，TD-E-109） | [`OracleTables::is_fizzle_source`]（`fizzleSources` 段） |
//!
//! # `fizzleSources`（TD-E-109）
//!
//! `fizzle` oracle 有两张查询卡（摄影师菲兹尔 `ETC_113` 与它洗进牌库的快照 `ETC_113t`），
//! 但**拍快照**的只有菲兹尔本体：打出它时记下当前手牌、打出前的预览要从手牌里去掉它自己。
//! 这一段登记拍快照的牌（此前 tracker 两处写死 `ETC_113`）。
//!
//! # 与 TS 的差异（已登记）
//!
//! `heldOracleCap` 在 TS 里未登记上限时返回 `Number.POSITIVE_INFINITY`；Rust 侧返回
//! `None`（语义相同：不封顶），避免把计数写成浮点。

use indexmap::{IndexMap, IndexSet};

// `ORACLE_KINDS` 与 `OracleKind::{as_str, from_key}` 随类型在 hm-contract（孤儿规则），这里重导出、旧路径不变
pub use crate::types::{OracleKind, ORACLE_KINDS};

use crate::card_id::strip_set_prefix;

use super::data::RuleLoader;
#[cfg(any(test, feature = "test-support"))]
use super::data::TableSource;
#[cfg(any(test, feature = "test-support"))]
use super::meta::{rule_table, RuleExpect, RuleMetaError, RuleTable};

/// 查询 id 归一化（剥 `CORE_` / `VAN_`）。
#[must_use]
pub fn oracle_base_id(card_id: &str) -> &str {
    strip_set_prefix(card_id)
}

pub(super) const FILE: &str = "oracles.json";
/// 规则文件的 schema 标识。
pub const SCHEMA: &str = "hearthmate.rules.oracles/1";

/// Oracle 规则表（`data/rules/oracles.json`）。
#[derive(Debug, Clone, Default)]
pub struct OracleTables {
    rules: IndexMap<String, OracleKind>,
    held_cap: IndexMap<String, i64>,
    /// 拍快照的牌（基础 id），见模块文档 `fizzleSources`。
    fizzle_sources: IndexSet<String>,
    /// 登记头；文件没装上时为 `None`：表不登记。
    #[cfg(any(test, feature = "test-support"))]
    source: Option<TableSource>,
}

impl OracleTables {
    pub(super) fn load(loader: &mut RuleLoader) -> Self {
        let file = loader.load_rule_file(FILE, SCHEMA);
        let raw = file.as_ref();
        // 未知种类丢弃并留痕（IR-A-07）
        let mut rules: IndexMap<String, OracleKind> = IndexMap::new();
        // 段形态不对（整段不是对象）同样留痕（IR2-I2-07）
        if let Some(map) = loader.object_section(FILE, "rules", raw.and_then(|v| v.get("rules"))) {
            for (id, value) in map {
                match value.as_str().and_then(OracleKind::from_key) {
                    Some(kind) => {
                        rules.insert(id.clone(), kind);
                    }
                    None => loader.note(FILE, format!("oracle {id} 的种类 {value} 未知，已丢弃")),
                }
            }
        }
        // 重放上限：Sivara / Pupil 为 3，其余按实际持有期全记；非正数与非数值丢弃并留痕。
        let mut held_cap = IndexMap::new();
        if let Some(map) =
            loader.object_section(FILE, "heldCap", raw.and_then(|v| v.get("heldCap")))
        {
            for (id, value) in map {
                match value.as_i64().filter(|n| *n > 0) {
                    Some(n) => {
                        held_cap.insert(id.clone(), n);
                    }
                    None => {
                        loader.note(FILE, format!("heldCap {id} 须为正整数（{value}），已丢弃"))
                    }
                }
            }
        }
        // 拍快照的牌：非字符串项留痕后丢弃（IR2-I2-07），键按基础 id 存
        let fizzle_sources: IndexSet<String> = loader
            .string_set_noted(
                FILE,
                "fizzleSources",
                raw.and_then(|v| v.get("fizzleSources")),
            )
            .into_iter()
            .map(|id| oracle_base_id(&id).to_owned())
            .collect();
        if let Some(doc) = raw {
            loader.verified_noted(FILE, None, Some(doc));
        }
        Self {
            rules,
            held_cap,
            fizzle_sources,
            #[cfg(any(test, feature = "test-support"))]
            source: raw.map(|doc| TableSource::of(doc, Some(doc))),
        }
    }

    /// 外置表：查询卡 → oracle 种类（整表只给用例核对；查询走 [`OracleTables::oracle_of`]）。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn rules(&self) -> &IndexMap<String, OracleKind> {
        &self.rules
    }

    /// 拍快照的牌（基础 id）。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn fizzle_sources(&self) -> &IndexSet<String> {
        &self.fizzle_sources
    }

    /// 打出这张牌会拍下当前手牌的快照（id 归一化）；`fizzle` oracle 的查询卡不一定是它（`ETC_113t` 不是）。
    #[must_use]
    pub fn is_fizzle_source(&self, card_id: &str) -> bool {
        self.fizzle_sources.contains(oracle_base_id(card_id))
    }

    /// 查询卡 → oracle 种类（id 归一化）。
    #[must_use]
    pub fn oracle_of(&self, card_id: &str) -> Option<OracleKind> {
        self.rules.get(oracle_base_id(card_id)).copied()
    }

    /// Sivara / Pupil 重放上限 3；其余 `held3` 查询卡按实际持有期全记（返回 `None`）。
    #[must_use]
    pub fn held_oracle_cap(&self, card_id: &str) -> Option<i64> {
        self.held_cap.get(oracle_base_id(card_id)).copied()
    }

    /// 规则表登记（C-12）。
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn rule_tables(&self) -> Vec<Result<RuleTable, RuleMetaError>> {
        let Some(source) = &self.source else {
            return Vec::new();
        };
        vec![
            rule_table(
                "ORACLE_RULES",
                &source.src,
                &source.verified,
                self.rules.keys().cloned(),
                Some(RuleExpect::types(&["MINION", "SPELL"])),
                &source.game_build,
            ),
            // TD-E-109：拍快照的牌，卡文「Take a Snapshot of your current hand」
            rule_table(
                "FIZZLE_SOURCES",
                &source.src,
                &source.verified,
                self.fizzle_sources.iter().cloned(),
                Some(RuleExpect::text("(?i)take a snapshot")),
                &source.game_build,
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::{oracle_base_id, OracleKind, ORACLE_KINDS};

    #[test]
    fn kinds_round_trip() {
        for k in ORACLE_KINDS {
            assert_eq!(OracleKind::from_key(k.as_str()), Some(k));
        }
        assert_eq!(OracleKind::from_key("nope"), None);
        assert_eq!(oracle_base_id("CORE_GIL_598"), "GIL_598");
    }

    /// TD-E-109：拍快照的牌按基础 id 登记与查询；`fizzle` 查询卡不等于拍快照的牌；
    /// 非字符串项留痕后丢弃；登记成独立的规则表。
    #[test]
    fn fizzle_sources_load_from_their_section() {
        let mut texts = indexmap::IndexMap::new();
        texts.insert(
            super::FILE.to_owned(),
            serde_json::json!({
                "schema": super::SCHEMA,
                "src": "test",
                "verified": "2026-11-07",
                "rules": { "ETC_113": "fizzle", "ETC_113t": "fizzle" },
                "fizzleSources": ["CORE_ETC_113", 3]
            })
            .to_string(),
        );
        let mut loader = crate::rules::data::RuleLoader::from_texts(texts);
        let t = super::OracleTables::load(&mut loader);
        assert!(t.is_fizzle_source("ETC_113"), "登记时剥前缀");
        assert!(t.is_fizzle_source("CORE_ETC_113"), "查询剥前缀");
        assert!(
            !t.is_fizzle_source("ETC_113t"),
            "快照本身是 fizzle 查询卡，但不拍快照"
        );
        assert_eq!(t.oracle_of("ETC_113t"), Some(OracleKind::Fizzle));
        assert_eq!(t.fizzle_sources().len(), 1);
        let issues: Vec<String> = loader.issues().iter().map(ToString::to_string).collect();
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].contains("fizzleSources"), "{issues:?}");
        let names: Vec<String> = t
            .rule_tables()
            .into_iter()
            .map(|r| r.expect("登记合法").name)
            .collect();
        assert_eq!(names, ["ORACLE_RULES", "FIZZLE_SOURCES"]);
    }
}
