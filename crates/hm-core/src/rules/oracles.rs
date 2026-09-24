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
//! | `ORACLE_RULES` | [`OracleTables::rules`] |
//! | `oracleBaseId` | [`oracle_base_id`] |
//! | `oracleOf` | [`OracleTables::oracle_of`] |
//! | `heldOracleCap` | [`OracleTables::held_oracle_cap`] |
//!
//! # 与 TS 的差异（已登记）
//!
//! `heldOracleCap` 在 TS 里未登记上限时返回 `Number.POSITIVE_INFINITY`；Rust 侧返回
//! `None`（语义相同：不封顶），避免把计数写成浮点。

use indexmap::IndexMap;

pub use crate::types::OracleKind;

use crate::card_id::strip_set_prefix;

use super::data::RuleLoader;
use super::meta::{rule_table, RuleExpect, RuleMetaError, RuleTable};

/// 与 TS `ORACLE_KINDS` 同集；未知 kind 一律丢弃，不让脏数据进查询路径。
pub const ORACLE_KINDS: [OracleKind; 5] = [
    OracleKind::Tess,
    OracleKind::Mixtape,
    OracleKind::Held3,
    OracleKind::Fizzle,
    OracleKind::Macaw,
];

impl OracleKind {
    /// 序列化名。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            OracleKind::Tess => "tess",
            OracleKind::Mixtape => "mixtape",
            OracleKind::Held3 => "held3",
            OracleKind::Fizzle => "fizzle",
            OracleKind::Macaw => "macaw",
        }
    }

    /// 反查；未知 kind 返回 `None`。
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        ORACLE_KINDS.into_iter().find(|k| k.as_str() == key)
    }
}

/// 查询 id 归一化（剥 `CORE_` / `VAN_`）。
#[must_use]
pub fn oracle_base_id(card_id: &str) -> &str {
    strip_set_prefix(card_id)
}

const FILE: &str = "oracles.json";
/// 规则文件的 schema 标识。
pub const SCHEMA: &str = "hearthmate.rules.oracles/1";

/// Oracle 规则表（`data/rules/oracles.json`）。
#[derive(Debug, Clone, Default)]
pub struct OracleTables {
    rules: IndexMap<String, OracleKind>,
    held_cap: IndexMap<String, i64>,
    src: String,
    verified: String,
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
        let (src, verified) = super::data::src_and_verified(raw);
        Self {
            rules,
            held_cap,
            src: src.unwrap_or_else(|| "HSJSON enUS cards.json".to_owned()),
            verified: verified.unwrap_or_else(|| "2026-09-09".to_owned()),
        }
    }

    /// 外置表：查询卡 → oracle 种类。
    #[must_use]
    pub fn rules(&self) -> &IndexMap<String, OracleKind> {
        &self.rules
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
    pub(super) fn rule_tables(&self, game_build: &str) -> Vec<Result<RuleTable, RuleMetaError>> {
        vec![rule_table(
            "ORACLE_RULES",
            &self.src,
            &self.verified,
            self.rules.keys().cloned(),
            Some(RuleExpect::types(&["MINION", "SPELL"])),
            None,
            game_build,
        )]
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
}
