//! 规则表来源规范（TS: `archive/electron-ts:src/main/hs/ruleMeta.ts` + `ruleTables.ts`，C-12）。
//!
//! 每张硬编码卡牌 id 表都登记为一条 [`RuleTable`]，带 `src`（数据来源）与 `verified`
//!（最近一次逐 id 核对日期）。`crates/hm-golden/tests/rule_tables.rs` 用
//! `fixtures/rules/rule-cards.json`（HearthstoneJSON enUS 子集，`cargo xtask build-rule-fixture`
//! 生成）逐表校验「id 存在」与「类型 / 机制 / 系列 / 名称 / 卡文符合表语义」，并核对标准 /
//! 竞技场卡池里每张奥秘都有触发规则（B2-10；TS 侧 `ruleTables.test` 随归档删除后在 Rust 侧重建）。
//!
//! 登记只给金标对拍与规则表校验用，生产不构建：本模块与各表的 `rule_tables()` 只在测试 /
//! `test-support` 下编译；`verified` 的格式在装表时另行留痕（[`super::data::RuleLoader::verified_noted`]），
//! 宿主的规则数据告警照旧看得到。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `RuleTable` / `RuleExpect` | [`RuleTable`] / [`RuleExpect`] |
//! | `ruleTable(...)` | [`rule_table`] |
//! | `ALL_RULE_TABLES` | [`super::RuleSet::rule_tables`] |
//!
//! # 与 TS 的差异（已登记）
//!
//! * TS 的 `ruleTable()` 在 `verified` 格式非法时**模块加载即抛**；Rust 侧返回
//!   [`RuleMetaError`]，由 [`super::RuleSet::rule_tables_checked`] 单独交出、该表不登记
//!   （规格「运行期不 unwrap / 不 panic」）。
//! * `RuleExpect` 的 `namePattern` 等在 TS 里是 `RegExp` 字面量；Rust 侧存正则源码字符串
//!   （已含 `(?i)`），只有 `hm-golden` 的规则表校验会编译它们，hm-core 运行期不用。
//! * TS 的 `meta` 参数（`gameBuild` / `fetchedAt` / `support`）没有调用方传过值：`gameBuild` 直接取
//!   规则文件头，另外两项不收。

use std::fmt;

use serde::{Deserialize, Serialize};

use super::data::is_iso_date;

/// 表语义约束：全部可选，缺省只检查 id 存在。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleExpect {
    /// 允许的卡牌类型（MINION / SPELL / WEAPON / HERO / LOCATION …）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub types: Option<Vec<String>>,
    /// 必须带的机制标签。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mechanic: Option<String>,
    /// 名称须命中（正则源码，含 `(?i)`）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name_pattern: Option<String>,
    /// 名称或卡文任一命中即可（协同白名单常用：卡文提到该机制）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name_pattern_or_text: Option<String>,
    /// 卡文须命中。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_pattern: Option<String>,
    /// 全表必须来自同一系列（如迦拉克隆流派整套出自 DRAGONS）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub set: Option<String>,
    /// 免检 id：语义联系确实存在但不在卡名 / 卡文里。id 存在性仍然照查。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exceptions: Option<Vec<String>>,
}

impl RuleExpect {
    /// 只约束卡牌类型的表（最常见的一种 expect）。
    #[must_use]
    pub fn types(types: &[&str]) -> Self {
        Self {
            types: Some(types.iter().map(|s| (*s).to_owned()).collect()),
            ..Self::default()
        }
    }

    /// 只约束卡文正则的表。
    #[must_use]
    pub fn text(pattern: &str) -> Self {
        Self {
            text_pattern: Some(pattern.to_owned()),
            ..Self::default()
        }
    }

    /// 只约束卡名正则的表。
    #[must_use]
    pub fn name(pattern: &str) -> Self {
        Self {
            name_pattern: Some(pattern.to_owned()),
            ..Self::default()
        }
    }

    /// 只约束「卡名或卡文」正则的表。
    #[must_use]
    pub fn name_or_text(pattern: &str) -> Self {
        Self {
            name_pattern_or_text: Some(pattern.to_owned()),
            ..Self::default()
        }
    }

    /// 只约束系列的表。
    #[must_use]
    pub fn set(set: &str) -> Self {
        Self {
            set: Some(set.to_owned()),
            ..Self::default()
        }
    }

    /// 追加免检 id。
    #[must_use]
    pub fn with_exceptions(mut self, ids: &[&str]) -> Self {
        self.exceptions = Some(ids.iter().map(|s| (*s).to_owned()).collect());
        self
    }

    /// 追加类型约束。
    #[must_use]
    pub fn with_types(mut self, types: &[&str]) -> Self {
        self.types = Some(types.iter().map(|s| (*s).to_owned()).collect());
        self
    }
}

/// 一张登记在案的规则表。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleTable {
    /// 表名（导出常量名）。
    pub name: String,
    /// 数据来源，如 `HSJSON enUS cards.json` / `Firestone counters/impl`。
    pub src: String,
    /// 逐 id 核对日期 `YYYY-MM-DD`。
    pub verified: String,
    /// 表内全部卡牌 id（不含 `CORE_` / `VAN_` 前缀的基础 id 或精确 token id）。
    pub ids: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expect: Option<RuleExpect>,
    /// 核对时所对照的游戏 / 客户端 build（所在规则文件头的 `gameBuild`）；缺省表示文件头没写。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_build: Option<String>,
}

/// 登记失败原因。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RuleMetaError {
    /// `verified` 不是 `YYYY-MM-DD`。
    #[error("ruleTable {name}: verified 须为 YYYY-MM-DD")]
    BadVerified { name: String },
}

/// 登记一张规则表；`verified` 必须是 `YYYY-MM-DD`。
///
/// `game_build` 是所在规则文件头的 `gameBuild`（规则表已外置，登记处不必再手写一遍）；空串记作没写。
///
/// # Errors
/// `verified` 格式非法时返回 [`RuleMetaError::BadVerified`]（TS 侧是 `throw`）。
pub fn rule_table<I, S>(
    name: &str,
    src: &str,
    verified: &str,
    ids: I,
    expect: Option<RuleExpect>,
    game_build: &str,
) -> Result<RuleTable, RuleMetaError>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    if !is_iso_date(verified) {
        return Err(RuleMetaError::BadVerified {
            name: name.to_owned(),
        });
    }
    Ok(RuleTable {
        name: name.to_owned(),
        src: src.to_owned(),
        verified: verified.to_owned(),
        ids: ids.into_iter().map(Into::into).collect(),
        expect,
        game_build: Some(game_build.to_owned()).filter(|b| !b.is_empty()),
    })
}

impl fmt::Display for RuleTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} ({} 条, {} @ {})",
            self.name,
            self.ids.len(),
            self.src,
            self.verified
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{rule_table, RuleExpect, RuleMetaError};

    #[test]
    fn rejects_bad_verified_date() {
        let err = rule_table("T", "src", "2026-9-9", ["A"], None, "244584").unwrap_err();
        assert_eq!(
            err,
            RuleMetaError::BadVerified {
                name: "T".to_owned()
            }
        );
        assert!(rule_table("T", "src", "", ["A"], None, "244584").is_err());
    }

    #[test]
    fn game_build_comes_from_the_file_header() {
        let t = rule_table(
            "T",
            "src",
            "2026-09-09",
            ["A", "B"],
            Some(RuleExpect::types(&["SPELL"])),
            "244584",
        )
        .expect("合法登记");
        assert_eq!(t.game_build.as_deref(), Some("244584"));
        assert_eq!(t.ids, vec!["A", "B"]);
        assert_eq!(t.to_string(), "T (2 条, src @ 2026-09-09)");

        let t = rule_table("T", "src", "2026-09-09", ["A"], None, "").expect("合法登记");
        assert_eq!(t.game_build, None, "文件头没写 gameBuild 就不填");
    }
}
