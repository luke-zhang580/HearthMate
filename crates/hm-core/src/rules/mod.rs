//! 规则表与 DSL（TS: `archive/electron-ts:src/main/hs/{ruleData,secrets,poolRules,specialCounters,outFinder,
//! handPools,oracles,deckAffect,ruleMeta,ruleTables}.ts` + `data/rules/*.json`）。
//!
//! 奥秘触发 / 复活与抽牌池 / 计数器 / 生成池 / oracle / 手牌联动这些表每个新系列都要改，
//! 因此住在 `data/rules/*.json`，每份自带 `schema` / `gameBuild` / `generatedAt`，
//! 启动时读一次装进 [`RuleSet`]。
//!
//! **失败策略**：读不到 / 解析失败 / schema 不符一律降级为空表并留痕
//!（[`RuleSet::rule_data_issues`]），绝不用半份表继续跑——奥秘助手宁可什么都不排除，
//! 也不能按残表误排除。
//!
//! # 模块与 TS 的对应
//!
//! | Rust | TS |
//! | --- | --- |
//! | [`data`] | `hs/ruleData.ts` |
//! | [`secrets`] | `hs/secrets.ts` |
//! | [`pools`] | `hs/poolRules.ts` |
//! | [`gen_pool`] | `hs/outFinder.ts` |
//! | [`special_counters`] | `hs/specialCounters.ts` |
//! | [`hand_pools`] | `hs/handPools.ts` |
//! | [`oracles`] | `hs/oracles.ts` |
//! | [`deck_affect`] | `hs/deckAffect.ts` |
//! | [`deck_model`] | （Rust 新增，WP-1B）备牌区类型 / 牌库整体变形 / 开局拆分 |
//! | [`meta`] | `hs/ruleMeta.ts` + `hs/ruleTables.ts` |
//!
//! # 查询函数的落点
//!
//! TS 侧大多是模块级自由函数（表是模块级常量）。Rust 侧表在 [`RuleSet`] 里，因此
//! **需要查表**的函数是 [`RuleSet`] 的方法，**纯判定**的函数（`cardMatchesDrawPool` /
//! `cardMatchesGenPool` / `cthunPiecesCount` …）仍是自由函数。函数名一律是 TS 名的
//! snake_case，`RulesProvider` 由 [`provider`] 逐条接上。
//!
//! # IO 例外
//!
//! 规格 §1 写「hm-core 不做 IO」。[`RuleSet::load`] 是唯一例外（只用 `std::fs` 读
//! `data/rules/*.json`，不引任何 IO crate），与 TS `ruleData.ts` 的 `readFileSync` 同位；
//! 需要完全无 IO 的场景用 [`RuleSet::from_texts`]。

pub mod data;
pub mod deck_affect;
pub mod deck_model;
pub mod gen_pool;
pub mod hand_pools;
pub mod meta;
pub mod oracles;
pub mod pools;
pub mod provider;
pub mod secrets;
pub mod special_counters;

use std::path::{Path, PathBuf};

use data::{RuleDataIssue, RuleLoader};
use deck_affect::{DeckAffectRule, DeckAffectTables};
use deck_model::{DeckModelTables, SideboardKind};
use gen_pool::{GenPoolFilter, GenPoolTables};
use meta::RuleTable;
use oracles::{OracleKind, OracleTables};
use pools::{DrawPoolFilter, PoolKind, PoolTables};
use secrets::{SecretTables, SecretTrigger, SecretTriggerCtx, SecretTriggerInfo};
use special_counters::SpecialCounterTables;

use crate::card_id::strip_set_prefix;

/// 七份规则文件的载入顺序（`gameBuild` 取第一份带非空值的文件）。
pub const RULE_FILES: [(&str, &str); 7] = [
    ("secrets.json", secrets::SCHEMA),
    ("poolRules.json", pools::SCHEMA),
    ("genPool.json", gen_pool::SCHEMA),
    ("specialCounters.json", special_counters::SCHEMA),
    ("oracles.json", oracles::SCHEMA),
    ("deckAffect.json", deck_affect::SCHEMA),
    ("deckModel.json", deck_model::SCHEMA),
];

/// 全部外置规则表的装载结果。
///
/// 一次 [`RuleSet::load`] 读齐七份 JSON；此后只读，可跨线程共享（`Send + Sync`）。
#[derive(Debug, Clone, Default)]
pub struct RuleSet {
    secrets: SecretTables,
    pools: PoolTables,
    gen_pool: GenPoolTables,
    special_counters: SpecialCounterTables,
    oracles: OracleTables,
    deck_affect: DeckAffectTables,
    deck_model: DeckModelTables,
    game_build: String,
    issues: Vec<RuleDataIssue>,
}

impl RuleSet {
    /// 从一个 `data/rules` 目录装表。
    ///
    /// 目录不存在 / 文件缺失时逐表降级为空表并留痕（见 [`RuleSet::rule_data_issues`]）。
    #[must_use]
    pub fn load(dir: &Path) -> Self {
        Self::load_from_dirs(&[dir.to_path_buf()])
    }

    /// 多候选目录版本（对应 TS 的 `candidateDirs()`：先编译产物同级，再 `cwd`）。
    #[must_use]
    pub fn load_from_dirs(dirs: &[PathBuf]) -> Self {
        let mut loader = RuleLoader::new(dirs.to_vec());
        Self::from_loader(&mut loader)
    }

    /// 不碰磁盘的版本：直接给出每份文件的文本（测试与嵌入式场景用）。
    ///
    /// `texts` 的键是文件名（见 [`RULE_FILES`]），缺哪份哪份按空表降级。
    #[must_use]
    pub fn from_texts(texts: &indexmap::IndexMap<String, String>) -> Self {
        let mut loader = RuleLoader::from_texts(texts.clone());
        Self::from_loader(&mut loader)
    }

    fn from_loader(loader: &mut RuleLoader) -> Self {
        // 顺序即 RULE_FILES：gameBuild 取第一份带非空值的文件。
        let secrets = SecretTables::load(loader);
        let pools = PoolTables::load(loader);
        let gen_pool = GenPoolTables::load(loader);
        let special_counters = SpecialCounterTables::load(loader);
        let oracles = OracleTables::load(loader);
        let deck_affect = DeckAffectTables::load(loader);
        let deck_model = DeckModelTables::load(loader);
        Self {
            secrets,
            pools,
            gen_pool,
            special_counters,
            oracles,
            deck_affect,
            deck_model,
            game_build: loader.rule_game_build().to_owned(),
            issues: loader.issues().to_vec(),
        }
    }

    /// 载入过程中出现的问题（文件缺失 / JSON 坏 / schema 不符 / 条目结构非法）；正常为空。
    #[must_use]
    pub fn rule_data_issues(&self) -> &[RuleDataIssue] {
        &self.issues
    }

    /// 规则表对应的游戏 build；未载入时空串。[`RuleSet::rule_tables`] 用它填
    /// 每条 [`RuleTable`] 的 `gameBuild`。
    #[must_use]
    pub fn rule_game_build(&self) -> &str {
        &self.game_build
    }

    /* ─────────────────────────── 子表访问 ─────────────────────────── */

    /// 奥秘触发表与条件 DSL。
    #[must_use]
    pub fn secrets(&self) -> &SecretTables {
        &self.secrets
    }

    /// 可变借用（用于 [`SecretTables::register_secret_code_condition`]）。
    pub fn secrets_mut(&mut self) -> &mut SecretTables {
        &mut self.secrets
    }

    /// 墓地池 + 抽牌池表。
    #[must_use]
    pub fn pools(&self) -> &PoolTables {
        &self.pools
    }

    /// 生成 / 发现池表。
    #[must_use]
    pub fn gen_pool(&self) -> &GenPoolTables {
        &self.gen_pool
    }

    /// 计数器协同卡白名单与玩家标签表。
    #[must_use]
    pub fn special_counters(&self) -> &SpecialCounterTables {
        &self.special_counters
    }

    /// Oracle 表。
    #[must_use]
    pub fn oracles(&self) -> &OracleTables {
        &self.oracles
    }

    /// 牌库 / 手牌联动表。
    #[must_use]
    pub fn deck_affect(&self) -> &DeckAffectTables {
        &self.deck_affect
    }

    /// 卡组模型表（备牌区类型 / 牌库整体变形 / 开局拆分）。
    #[must_use]
    pub fn deck_model(&self) -> &DeckModelTables {
        &self.deck_model
    }

    /// 备牌区主人的类型（`deckModel.json` 的 `sideboards`；未登记 = `None`）。
    #[must_use]
    pub fn sideboard_kind(
        &self,
        owner_card_id: Option<&str>,
        owner_dbf: i64,
    ) -> Option<SideboardKind> {
        self.deck_model.sideboard_kind(owner_card_id, owner_dbf)
    }

    /* ────────────────── TS 同名查询函数（snake_case） ────────────────── */

    /// TS `secrets.normalizeSecretId`。
    #[must_use]
    pub fn normalize_secret_id(&self, card_id: &str) -> String {
        self.secrets.normalize_secret_id(card_id)
    }

    /// TS `secrets.secretTriggerInfo`。
    #[must_use]
    pub fn secret_trigger_info(&self, card_id: &str) -> SecretTriggerInfo {
        self.secrets.secret_trigger_info(card_id)
    }

    /// TS `secrets.secretsEliminatedBy`。
    #[must_use]
    pub fn secrets_eliminated_by(
        &self,
        trigger: SecretTrigger,
        ctx: Option<&SecretTriggerCtx>,
    ) -> Vec<String> {
        self.secrets.secrets_eliminated_by(trigger, ctx)
    }

    /// TS `secrets.secretSourceEliminations`。
    #[must_use]
    pub fn secret_source_eliminations(
        &self,
        pool_ids: &[String],
        allowed: Option<&[String]>,
    ) -> Vec<String> {
        self.secrets.secret_source_eliminations(pool_ids, allowed)
    }

    /// TS `poolRules.hasDeclaredPoolRule`：该 id 是否已有声明式池规则
    ///（生成池 / 抽牌池）——有则名称兜底让位（表级不变量 C-01）。
    #[must_use]
    pub fn has_declared_pool_rule(&self, card_id: &str) -> bool {
        let base = strip_set_prefix(card_id);
        self.gen_pool.rules().contains_key(base) || self.pools.draw_pool_rules().contains_key(base)
    }

    /// TS `poolRules.poolKindOf`：查询卡 → 墓地池种类；先查白名单，再按名称兜底。
    ///
    /// 名称兜底的前提：无声明式规则且 `card_type` 是随从 / 法术（或未知）。
    #[must_use]
    pub fn pool_kind_of(
        &self,
        card_id: &str,
        name: Option<&str>,
        card_type: Option<&str>,
    ) -> Option<PoolKind> {
        let base = strip_set_prefix(card_id);
        if let Some(kind) = self.pools.pool_rules().get(base) {
            return Some(*kind);
        }
        if self.has_declared_pool_rule(base) {
            return None;
        }
        pools::pool_kind_by_name(name, card_type)
    }

    /// TS `poolRules.drawPoolOf`。
    #[must_use]
    pub fn draw_pool_of(&self, card_id: &str) -> Option<&DrawPoolFilter> {
        self.pools.draw_pool_of(card_id)
    }

    /// TS `outFinder.genPoolOf`。
    #[must_use]
    pub fn gen_pool_of(&self, card_id: &str) -> Option<&GenPoolFilter> {
        self.gen_pool.gen_pool_of(card_id)
    }

    /// TS `oracles.oracleOf`。
    #[must_use]
    pub fn oracle_of(&self, card_id: &str) -> Option<OracleKind> {
        self.oracles.oracle_of(card_id)
    }

    /// TS `oracles.heldOracleCap`（未登记上限时 `None` = 不封顶）。
    #[must_use]
    pub fn held_oracle_cap(&self, card_id: &str) -> Option<i64> {
        self.oracles.held_oracle_cap(card_id)
    }

    /// TS `deckAffect.deckAffectOf`。
    #[must_use]
    pub fn deck_affect_of(&self, card_id: &str) -> Option<&DeckAffectRule> {
        self.deck_affect.deck_affect_of(card_id)
    }

    /* ─────────────────────────── 规则表登记 ─────────────────────────── */

    /// TS `ruleTables.ALL_RULE_TABLES`：全部登记在案的规则表，顺序与 TS 一致
    ///（poolRules → genPool → oracles → deckAffect → secrets → specialCounters），
    /// Rust 新增的 deckModel 排在最后。
    ///
    /// `verified` 格式非法的表会被跳过（原因已在 [`RuleSet::rule_data_issues`] 里）。
    #[must_use]
    pub fn rule_tables(&self) -> Vec<RuleTable> {
        self.rule_tables_checked().0
    }

    /// 同上，另返回登记失败的表（TS 侧这类错误会在模块加载时抛出）。
    #[must_use]
    pub fn rule_tables_checked(&self) -> (Vec<RuleTable>, Vec<meta::RuleMetaError>) {
        let build = &self.game_build;
        let mut ok = Vec::new();
        let mut bad = Vec::new();
        let all = self
            .pools
            .rule_tables(build)
            .into_iter()
            .chain(self.gen_pool.rule_tables(build))
            .chain(self.oracles.rule_tables(build))
            .chain(self.deck_affect.rule_tables(build))
            .chain(self.secrets.rule_tables(build))
            .chain(self.special_counters.rule_tables(build))
            .chain(self.deck_model.rule_tables(build));
        for row in all {
            match row {
                Ok(t) => ok.push(t),
                Err(e) => bad.push(e),
            }
        }
        (ok, bad)
    }
}

#[cfg(test)]
mod tests {
    use super::{RuleSet, RULE_FILES};
    use std::path::PathBuf;

    fn repo_rules_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("data")
            .join("rules")
    }

    #[test]
    fn missing_dir_degrades_to_empty_tables_with_issues() {
        let rules = RuleSet::load(&PathBuf::from("/nonexistent-hm-rules"));
        assert_eq!(rules.rule_data_issues().len(), RULE_FILES.len());
        assert_eq!(rules.rule_game_build(), "");
        assert!(rules.secrets().triggers().is_empty());
        assert!(rules.pools().pool_rules().is_empty());
        assert!(rules.gen_pool().rules().is_empty());
        // 空表下一律不排除、不下结论。
        assert!(rules
            .secrets_eliminated_by(super::SecretTrigger::MinionPlayed, None)
            .is_empty());
        assert!(rules.pool_kind_of("BRM_017", None, None).is_none());
    }

    #[test]
    fn schema_mismatch_is_recorded_and_table_stays_empty() {
        let dir = std::env::temp_dir().join(format!("hm-rules-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("建临时目录");
        std::fs::write(
            dir.join("secrets.json"),
            r#"{"schema":"wrong/1","triggers":{"X":["MINION_PLAYED"]}}"#,
        )
        .expect("写临时文件");
        let rules = RuleSet::load(&dir);
        assert!(rules.secrets().triggers().is_empty());
        let issue = rules
            .rule_data_issues()
            .iter()
            .find(|i| i.file == "secrets.json")
            .expect("应留痕");
        assert!(issue.reason.starts_with("schema wrong/1 ≠ "), "{issue}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn repo_rules_load_clean() {
        let rules = RuleSet::load(&repo_rules_dir());
        assert!(
            rules.rule_data_issues().is_empty(),
            "仓库内规则表不应有任何载入问题：{:?}",
            rules.rule_data_issues()
        );
        assert_eq!(rules.rule_game_build(), "244584");
        assert_eq!(rules.secrets().triggers().len(), 70);
        assert_eq!(rules.secrets().conditions().len(), 45);
        assert_eq!(rules.secrets().manual_only_ids().len(), 5);
        // IR-A2-01：generated 删自相矛盾的 TLC_479（452 → 451）；EDR_001 改精确 key
        // CORE_EDR_001（条数不变）；manual 补 EDR_001（梦境牌）与 TLC_479（邪能野兽）两条（121 → 123）
        assert_eq!(rules.gen_pool().generated().len(), 451);
        assert_eq!(rules.gen_pool().manual().len(), 123);
        assert_eq!(rules.oracles().rules().len(), 10);
        assert_eq!(rules.deck_affect().rules().len(), 16);
        assert_eq!(rules.special_counters().tables().len(), 50);
        assert_eq!(rules.special_counters().player_counter_tags().len(), 19);
        assert_eq!(rules.deck_model().sideboards().len(), 4);
        assert_eq!(rules.deck_model().taint_on_play().len(), 2);
        assert_eq!(rules.deck_model().consumed_at_start().len(), 1);

        let (tables, bad) = rules.rule_tables_checked();
        assert!(bad.is_empty(), "登记失败：{bad:?}");
        assert!(tables
            .iter()
            .all(|t| t.game_build.as_deref() == Some("244584")));
    }

    #[test]
    fn declared_rules_win_over_name_fallback() {
        let rules = RuleSet::load(&repo_rules_dir());
        // DMF_002「恩佐斯，深海之神」有生成池规则，不得被恩佐斯正则判成亡语池。
        assert!(rules.has_declared_pool_rule("DMF_002"));
        assert_eq!(
            rules.pool_kind_of("DMF_002", Some("恩佐斯，深海之神"), Some("MINION")),
            None
        );
    }
}
