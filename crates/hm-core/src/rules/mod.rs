//! 规则表与 DSL（TS: `archive/electron-ts:src/main/hs/{ruleData,secrets,poolRules,specialCounters,outFinder,
//! handPools,oracles,deckAffect,ruleMeta,ruleTables}.ts` + `data/rules/*.json`）。
//!
//! 奥秘触发 / 复活与抽牌池 / 计数器 / 生成池 / oracle / 手牌联动这些表每个新系列都要改，
//! 因此住在 `data/rules/*.json`，每份自带 `schema` / `gameBuild` / `generatedAt`，
//! 启动时读一次装进 [`crate::rules::RuleSet`]。
//!
//! **失败策略**：读不到 / 解析失败 / schema 不符一律降级为空表并留痕
//!（[`crate::rules::RuleSet::rule_data_issues`]），绝不用半份表继续跑——奥秘助手宁可什么都不排除，
//! 也不能按残表误排除。
//!
//! # 模块与 TS 的对应
//!
//! | Rust | TS |
//! | --- | --- |
//! | [`crate::rules::data`] | `hs/ruleData.ts` |
//! | [`crate::rules::secrets`] | `hs/secrets.ts` |
//! | [`crate::rules::pools`] | `hs/poolRules.ts` |
//! | [`crate::rules::gen_pool`] | `hs/outFinder.ts` |
//! | [`crate::rules::special_counters`] | `hs/specialCounters.ts` |
//! | [`crate::rules::hand_pools`] | `hs/handPools.ts` |
//! | [`crate::rules::oracles`] | `hs/oracles.ts` |
//! | [`crate::rules::deck_affect`] | `hs/deckAffect.ts` |
//! | [`crate::rules::deck_model`] | （Rust 新增，WP-1B）备牌区类型 / 牌库整体变形 / 开局拆分 |
//! | [`crate::rules::once_per_game`] | （Rust 新增，U-8）每局一次 |
//! | [`crate::rules::start_deck`] | （Rust 新增，Q24）起始牌库同组 |
//! | [`crate::rules::highlights`] | 协同高亮：Firestone 19.3.2 `card-highlight/card-id-selectors.ts` 的选择器数据化 |
//! | `meta`（规则表登记，只在测试 / `test-support` 下编译） | `hs/ruleMeta.ts` + `hs/ruleTables.ts` |
//!
//! # 查询函数的落点
//!
//! TS 侧大多是模块级自由函数（表是模块级常量）。Rust 侧表在 [`crate::rules::RuleSet`] 里，因此
//! **需要查表**的函数是 [`crate::rules::RuleSet`] 的方法，**纯判定**的函数（`cardMatchesDrawPool` /
//! `cardMatchesGenPool` / `cthunPiecesCount` …）仍是自由函数。函数名一律是 TS 名的
//! snake_case，`RulesProvider` 由 `crate::tracker::rules_impl` 逐条接上。
//!
//! # IO 例外
//!
//! 规格 §1 写「hm-core 不做 IO」。[`crate::rules::RuleSet::load`] 是唯一例外（只用 `std::fs` 读
//! `data/rules/*.json`，不引任何 IO crate），与 TS `ruleData.ts` 的 `readFileSync` 同位；
//! 需要完全无 IO 的场景用 [`crate::rules::RuleSet::from_texts`]。

pub mod assemble;
pub mod data;
pub mod deck_affect;
pub mod deck_model;
pub mod fabled;
pub mod gen_pool;
pub mod hand_pools;
pub mod highlights;
#[cfg(any(test, feature = "test-support"))]
pub mod meta;
pub mod once_per_game;
pub mod oracles;
pub mod pools;
pub mod secrets;
pub mod special_counters;
pub mod start_deck;

use std::path::{Path, PathBuf};

use data::{RuleDataIssue, RuleLoader};
use deck_affect::{DeckAffectRule, DeckAffectTables};
use deck_model::{DeckModelTables, SideboardKind};
use gen_pool::{GenPoolFilter, GenPoolTables};
use highlights::{HighlightRule, HighlightTables};
#[cfg(any(test, feature = "test-support"))]
use meta::{RuleMetaError, RuleTable};
use once_per_game::{OncePerGameRule, OncePerGameTables};
use oracles::{OracleKind, OracleTables};
use pools::{DrawPoolFilter, PoolKind, PoolTables};
use secrets::{SecretTables, SecretTrigger, SecretTriggerCtx, SecretTriggerInfo};
use special_counters::SpecialCounterTables;
use start_deck::StartDeckTables;

use crate::card_id::strip_set_prefix;

/// 一份规则文件登记出的表。
#[cfg(any(test, feature = "test-support"))]
type RuleTableRows = fn(&RuleSet) -> Vec<Result<RuleTable, RuleMetaError>>;

/// 每份规则文件与它登记的表；数组顺序就是 [`RuleSet::rule_tables`] 的登记顺序。
///
/// 写成字面量的三个文件名必须与 `pools` / `deck_affect` / `assemble` 模块私有的 `FILE` 相同。
#[cfg(any(test, feature = "test-support"))]
const RULE_FILES: [(&str, RuleTableRows); 11] = [
    ("poolRules.json", |s| s.pools.rule_tables()),
    (gen_pool::FILE, |s| s.gen_pool.rule_tables()),
    (oracles::FILE, |s| s.oracles.rule_tables()),
    ("deckAffect.json", |s| s.deck_affect.rule_tables()),
    (secrets::FILE, |s| s.secrets.rule_tables()),
    (special_counters::FILE, |s| s.special_counters.rule_tables()),
    (deck_model::FILE, |s| s.deck_model.rule_tables()),
    ("assemble.json", |s| s.assemble.rule_tables()),
    (once_per_game::FILE, |s| s.once_per_game.rule_tables()),
    (start_deck::FILE, |s| s.start_deck.rule_tables()),
    (highlights::FILE, |s| s.highlights.rule_tables()),
];

/// 全部外置规则表的装载结果。
///
/// 一次 [`RuleSet::load`] 读齐全部规则文件；此后只读，可跨线程共享（`Send + Sync`）。
#[derive(Debug, Clone, Default)]
pub struct RuleSet {
    secrets: SecretTables,
    pools: PoolTables,
    gen_pool: GenPoolTables,
    special_counters: SpecialCounterTables,
    oracles: OracleTables,
    deck_affect: DeckAffectTables,
    deck_model: DeckModelTables,
    assemble: assemble::AssembleTables,
    once_per_game: OncePerGameTables,
    start_deck: StartDeckTables,
    highlights: HighlightTables,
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
    /// `texts` 的键是文件名（如 `secrets.json`），缺哪份哪份按空表降级。
    #[must_use]
    pub fn from_texts(texts: &indexmap::IndexMap<String, String>) -> Self {
        let mut loader = RuleLoader::from_texts(texts.clone());
        Self::from_loader(&mut loader)
    }

    fn from_loader(loader: &mut RuleLoader) -> Self {
        // 载入顺序决定全局 gameBuild：取第一份带非空值的文件。
        let secrets = SecretTables::load(loader);
        let pools = PoolTables::load(loader);
        let gen_pool = GenPoolTables::load(loader);
        let special_counters = SpecialCounterTables::load(loader);
        let oracles = OracleTables::load(loader);
        let deck_affect = DeckAffectTables::load(loader);
        let deck_model = DeckModelTables::load(loader);
        let assemble = assemble::AssembleTables::load(loader);
        let once_per_game = OncePerGameTables::load(loader);
        let start_deck = StartDeckTables::load(loader);
        let highlights = HighlightTables::load(loader);
        // 各表的 `verified` 格式已由各自的 `load` 经 `RuleLoader::verified_noted` 留痕（规则表登记本身只在测试 /
        // test-support 下编译，不在这里构建）
        let mut set = Self {
            secrets,
            pools,
            gen_pool,
            special_counters,
            oracles,
            deck_affect,
            deck_model,
            assemble,
            once_per_game,
            start_deck,
            highlights,
            game_build: loader.rule_game_build().to_owned(),
            issues: loader.issues().to_vec(),
        };
        // 拼装半段引用的生成池分支要真的存在（复审 H-135：`DINO_434` 的过滤器只在 genPool.json 写一份）
        let dangling = set.assemble.unresolved_gen_pool_branches(&set.gen_pool);
        if !dangling.is_empty() {
            set.issues.push(RuleDataIssue {
                file: "assemble.json".to_owned(),
                reason: format!(
                    "relationOverrides 引用的生成池分支不存在 {dangling:?}（genPool.json 该组件缺条目或分支 label 不符），该半段不出"
                ),
            });
        }
        set
    }

    /// 载入过程中出现的问题（文件缺失 / JSON 坏 / schema 不符 / 条目结构非法）；正常为空。
    #[must_use]
    pub fn rule_data_issues(&self) -> &[RuleDataIssue] {
        &self.issues
    }

    /// 第一份带非空 `gameBuild` 的文件的值（TS `ruleGameBuild` 同语义）；未载入时空串。
    ///
    /// 逐表登记**不**用它：规则表登记的 `gameBuild` 由各表随自己的登记头记下所在文件头的值，
    /// 各份表核对到哪个 build 各写各的。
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

    pub fn assemble(&self) -> &assemble::AssembleTables {
        &self.assemble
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

    /// 每局一次表（U-8）。
    #[must_use]
    pub fn once_per_game(&self) -> &OncePerGameTables {
        &self.once_per_game
    }

    /// 起始牌库同组表（Q24）。
    #[must_use]
    pub fn start_deck(&self) -> &StartDeckTables {
        &self.start_deck
    }

    /// 协同高亮表（Q28）；查询走 [`RuleSet::highlight_of`]，整表只给规则表校验看。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn highlights(&self) -> &HighlightTables {
        &self.highlights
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

    /// TS `poolRules.hasDeclaredPoolRule`：该 id 是否已有声明式池规则（生成池 / 抽牌池）。生产按各表自己的
    /// 查询函数分派，这个并查只给金标对拍用。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn has_declared_pool_rule(&self, card_id: &str) -> bool {
        let base = strip_set_prefix(card_id);
        self.gen_pool.rules().contains_key(base) || self.pools.draw_pool_of(card_id).is_some()
    }

    /// TS `poolRules.poolKindOf`：查询卡 → 墓地池种类，只认白名单，不按卡名猜。
    #[must_use]
    pub fn pool_kind_of(&self, card_id: &str) -> Option<PoolKind> {
        self.pools
            .pool_rules()
            .get(strip_set_prefix(card_id))
            .copied()
    }

    /// TS `poolRules.drawPoolOf`。
    #[must_use]
    pub fn draw_pool_of(&self, card_id: &str) -> Option<&DrawPoolFilter> {
        self.pools.draw_pool_of(card_id)
    }

    /// 牌库清单（标题不是“抽牌池”，或分几支依次取牌）。
    #[must_use]
    pub fn deck_list_of(&self, card_id: &str) -> Option<&pools::DeckListRule> {
        self.pools.deck_list_of(card_id)
    }

    /// “如果你的牌库里没有 X”的 X。
    #[must_use]
    pub fn deck_condition_of(&self, card_id: &str) -> Option<&DrawPoolFilter> {
        self.pools.deck_condition_of(card_id)
    }

    /// 手牌条件（本局 / 本回合 / 上回合 / 牌库张数 / 起始随从总消耗）。
    #[must_use]
    pub fn hand_condition_of(&self, card_id: &str) -> Option<&pools::HandCondition> {
        self.pools.hand_condition_of(card_id)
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

    /// 查询卡 → 每局一次规则（U-8；id 归一化）。
    #[must_use]
    pub fn once_per_game_of(&self, card_id: &str) -> Option<OncePerGameRule> {
        self.once_per_game.once_per_game_of(card_id)
    }

    /// TS `deckAffect.deckAffectOf`。
    #[must_use]
    pub fn deck_affect_of(&self, card_id: &str) -> Option<&DeckAffectRule> {
        self.deck_affect.deck_affect_of(card_id)
    }

    /// 查询卡 → 协同高亮规则（精确 id 优先，再按系列前缀回退）。
    #[must_use]
    pub fn highlight_of(&self, card_id: &str) -> Option<&HighlightRule> {
        self.highlights.highlight_of(card_id)
    }

    /* ───────────── 规则表登记（只给金标对拍与规则表校验用，测试 / test-support 下编译） ───────────── */

    /// TS `ruleTables.ALL_RULE_TABLES`：全部登记在案的规则表，顺序与 TS 一致
    ///（poolRules → genPool → oracles → deckAffect → secrets → specialCounters），
    /// Rust 新增的 deckModel、assemble 排在最后。
    ///
    /// `verified` 格式非法的表会被跳过（装表时已按文件留痕在 [`RuleSet::rule_data_issues`] 里）。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn rule_tables(&self) -> Vec<RuleTable> {
        self.rule_tables_checked().0
    }

    /// 同上，另返回登记失败的表（TS 侧这类错误会在模块加载时抛出）。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn rule_tables_checked(&self) -> (Vec<RuleTable>, Vec<RuleMetaError>) {
        let mut ok = Vec::new();
        let mut bad = Vec::new();
        for (_, row) in self.rule_table_rows() {
            match row {
                Ok(t) => ok.push(t),
                Err(e) => bad.push(e),
            }
        }
        (ok, bad)
    }

    /// 登记成功的表，带所在文件名（规则表校验按文件核对 `gameBuild` 用）。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn rule_tables_by_file(&self) -> Vec<(&'static str, RuleTable)> {
        self.rule_table_rows()
            .into_iter()
            .filter_map(|(file, row)| row.ok().map(|t| (file, t)))
            .collect()
    }

    /// 逐份文件登记的表，带文件名（规则表校验按文件核对）。
    ///
    /// 每张表的 `gameBuild` 取**它自己文件头**的值，随各表的登记头一起读出。
    #[cfg(any(test, feature = "test-support"))]
    fn rule_table_rows(&self) -> Vec<(&'static str, Result<RuleTable, RuleMetaError>)> {
        RULE_FILES
            .into_iter()
            .flat_map(|(file, tables)| tables(self).into_iter().map(move |row| (file, row)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{PoolKind, RuleSet, RULE_FILES};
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
        let issues: Vec<String> = rules
            .rule_data_issues()
            .iter()
            .map(ToString::to_string)
            .collect();
        for (file, _) in RULE_FILES {
            assert!(
                issues.iter().any(|i| i.contains(file)),
                "{file}：{issues:?}"
            );
        }
        assert_eq!(rules.rule_game_build(), "");
        assert!(rules.secrets().triggers().is_empty());
        assert!(rules.pools().pool_rules().is_empty());
        assert!(rules.gen_pool().rules().is_empty());
        // 空表下一律不排除、不下结论。
        assert!(rules
            .secrets_eliminated_by(super::SecretTrigger::MinionPlayed, None)
            .is_empty());
        assert!(rules.pool_kind_of("BRM_017").is_none());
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
        // 全局值 = 第一份（secrets.json）文件头；逐表登记不用它（IR-A2-08）
        // 2026-11-04：8 表按 build 256589 差分复核，记录见补丁 SOP。
        assert_eq!(rules.rule_game_build(), "256589");
        // R21c / R21d：毒镖陷阱、非公平游戏、扰咒术 + Tavish 的 9 张强化奥秘（70 → 82）；条件 +2、强化版 +6（45 → 53）
        assert_eq!(rules.secrets().triggers().len(), 82);
        assert_eq!(rules.secrets().conditions().len(), 53);
        assert_eq!(rules.secrets().manual_only_ids().len(), 5);
        // IR-A2-01：generated 删自相矛盾的 TLC_479（452 → 451）；EDR_001 改精确 key
        // CORE_EDR_001（条数不变）；manual 补 EDR_001（梦境牌）与 TLC_479（邪能野兽）两条（121 → 123）
        // 37.0：`cargo xtask build-genpool --cards`（HSJSON 255026）生成段 +8（BE_055 / 220 / 256 / 264 / 749 / 780 / 854、
        // EDR_271），JAIL_200 改（451 → 459）；
        // 2026-11-07 复审 H-135：删掉被 manual 段同 id 覆盖的 28 条死条目（459 → 431），两段从此不重叠；
        // 秘制配料 JAIL_201 挪到 manual（431 → 430）
        assert_eq!(rules.gen_pool().generated().len(), 430);
        // 37.0 黑暗帝国的统治：manual 补 BE 22 条（生成器只扫可收集卡、且解析不了的子句）（123 → 145）
        // 2026-11-03～04 全卡首批：复制 / 回手、腐蚀分支、未施放学派等（145 → 167）；
        // 256589：DINO_434 双生成池、JAIL_379 牌库法术池（167 → 169）。
        // 2026-11-05：候选池遗漏与古神 +172（→ 341）、运行时费用池 +63（→ 404）、过去系列 +23（→ 427）、
        // 变体候选 R18 +10（→ 437）、施放历史 R19 +4（→ 441）、来源历史 R20 +3（→ 444）；
        // 2026-11-06：R22a 生成器与普德的食人魔帮众 +20（→ 464）；`card-support-questions.md` Q14 卡面无限定词的生成段 19 条
        // 改手写覆盖（不排除同名）、新登记“其他 / 另一 / 不同”5 张（→ 488）；
        // 2026-11-07：`card-support-questions.md` Q8 小朋友 `JAIL_458t4` 的任意职业战吼随从池（→ 489）；
        // `card-support-questions.md` Q19 登山地图 `TLC_464` 的“没打出过的类型”池（→ 490）；
        // R22b 幼虫三张（→ 493）；R22 N2 起始手牌池两张（→ 495）；`card-support-questions.md` Q8 克罗米 `TIME_103` 改走抽牌池（→ 494）；
        // 第十二轮 L1（Firestone 19.3.2 真缺口的规则数据组）25 条：戈隆巨人 / 符文剑 / 埃博克的打出记录池、米米尔隆观测名单、
        // 腐臭吞噬者 19 张变形、商品卖家 / 卡洛夫 / 具象炉石、福尔摩斯与秘会硬币的固定身份、11 张衍生卡复用父卡过滤器、
        // 造假者与月神祝福的「可用的」费用上限（→ 519）。
        // H-118：泥沼巨钳龙虾人 BT_106 的相邻随从池在手里算不出、在场时战吼已结算，永远展不开，删（→ 518）。
        // `card-support-questions.md` Q17 第 5b 批动物伙伴升级 `MEND_300` / `MEND_303` / `MEND_307`（→ 521，L5c；复审 G2-L5c-1
        // 改成「当前伙伴费用 + 偏移」的野兽池，条数不变）。
        // 复审 H-134：狂野版猛禽先驱 `CORE_EDR_004` 剥前缀后的键 `EDR_004`（→ 522，L12）；秘制配料 `JAIL_201` 从生成段挪到手写段
        // （卡文「随机德鲁伊牌」不限类型，生成器按类型写法与之不同；→ 523）。
        // Reviewed fixed identities preserve exact target versions, including Classic variants.
        assert_eq!(rules.gen_pool().manual().len(), 626);
        assert_eq!(rules.oracles().rules().len(), 10);
        // U-8：HSJSON 256589 卡文带“每局一次”的 7 张
        assert_eq!(rules.once_per_game().rules().len(), 7);
        // `card-support-questions.md` Q24：CardDefs 256589 七组的可收藏成员，与 Firestone 19.3.2 逐张相同
        let groups: Vec<(&str, usize)> = rules
            .start_deck()
            .groups()
            .iter()
            .map(|(key, g)| (key.as_str(), g.ids.len()))
            .collect();
        assert_eq!(
            groups,
            [
                ("CTHUN", 31),
                ("GALAKROND", 23),
                ("IMBUE", 19),
                ("HERALD", 21),
                ("ZERG", 17),
                ("PROTOSS", 17),
                ("TERRAN", 14)
            ]
        );
        // 37.0 黑暗帝国的统治：BE_008 / BE_094 / BE_566 / BE_728 / BE_993（15 → 20）；
        // R18 补给线增益半张 CATA_820t2（→ 21）；R21a 牌库高亮 7 条（→ 28）；
        // `card-support-questions.md` Q16 不分减费 / 加成的“受影响的牌”3 条（→ 31）；`card-support-questions.md` Q14 给牌库里“其他”牌加成的 3 条（→ 34）
        // `card-support-questions.md` Q14 绿色拉法姆 `TIME_005t2` 加成手牌里的其他拉法姆（→ 35）
        assert_eq!(rules.deck_affect().rules().len(), 35);
        // IR-A2-06-r1 / r2：「复制对手牌」的生成者（卡文「复制对手 / 敌方的牌进手牌或牌库」）
        let creators = rules
            .rule_tables()
            .into_iter()
            .find(|t| t.name == "COPIED_FROM_OPPONENT_CREATORS")
            .map(|t| t.ids.len());
        assert_eq!(creators, Some(50));
        let table_len = |name: &str| {
            rules
                .rule_tables()
                .into_iter()
                .find(|t| t.name == name)
                .map(|t| t.ids.len())
        };
        // `card-support-questions.md` Q16：乐坛灾星玛加萨、克洛诺戈尔；“如果你的牌库里没有 X”的 50 张（复刻与原版共用，44 条；
        // 复审 H-77 补了 4 条）；R12 L3a "started with no duplicates / spells" 的 10 张看起始卡组（→ 54）；
        // 第十二轮 L3b 手牌条件 7 张（`conditionKind`：CATA_557 / CATA_EVENT_002 / CATA_213 /
        // MEND_041 / MEND_043 / JAIL_311 / JAIL_456，54 → 61）
        assert_eq!(table_len("DECK_LIST_RULES"), Some(2));
        assert_eq!(table_len("DECK_CONDITION_RULES"), Some(61));
        // H-119：给手牌赋予亡语的附魔——骑士塔瑞萨 `DRG_235e`、装备瓦兰奈尔 `LOOT_500e`（卡文核过：
        // 附魔自带 Deathrattle，来源卡写「in your hand」；给场上随从的不收）
        assert_eq!(table_len("DEATHRATTLE_GRANTING_ENCHANTMENTS"), Some(2));
        // `card-support-questions.md` Q17：第 1 批全场阵亡、鲜血符文两张激活牌表（52 → 54），第 2 批 7 张（54 → 61），
        // 第 3 批 8 张（61 → 69），第 4 批 8 张（69 → 77），第 5a 批 6 张（77 → 83）；
        // `card-support-20261106` R12：英雄技能次数 / 友方随从阵亡两枚现成计数器的自动显示表（83 → 85）、
        // 亚基巨怪 / 狡诈的郊狼两张（85 → 87）；TD-E-109：tracker 写死的两位古神协同表与四古神表（87 → 90）；
        // 第十二轮 L2b 弃牌数 / 邪能法术数 / 雷弗拉尔 3 张（90 → 93）；第 5b 批动物伙伴 / 塔雅 3 张（93 → 96，L5c）；
        // 复审 G2-L5c-4：锐目侦察兵 `LOOKOUT_IDS` 从 `tracker/pools.rs` 迁出（96 → 97，L17）
        assert_eq!(rules.special_counters().tables().len(), 98);
        // TD-E-109：此前写死在 tracker 里的卡号迁进各表的新段
        assert_eq!(rules.secrets().faceless_enigma().len(), 1);
        assert_eq!(rules.secrets().past_secret_enchantments().len(), 3);
        assert_eq!(rules.oracles().fizzle_sources().len(), 1);
        assert_eq!(rules.deck_affect().passive_hero_powers().len(), 1);
        assert_eq!(rules.deck_model().setup_deck_copy_creators().len(), 1);
        // Standard 16 and wild 37 rows normalize to 50 distinct creator keys.
        assert_eq!(rules.deck_model().unreliable_creators().len(), 50);
        assert_eq!(rules.deck_model().creator_display_parents().len(), 30);
        // `card-support-questions.md` Q17 第 4 批：治疗量 `AMOUNT_HEALED_THIS_GAME`（23 → 24）；
        // 第 5a 批：魔网额外触发、小行星额外伤害（24 → 26）；第 5b 批：塔雅的 `EXTRA_ANIMAL_COMPANION`（26 → 27，复审 G2-L5c-2）
        assert_eq!(rules.special_counters().player_counter_tags().len(), 27);
        assert_eq!(rules.deck_model().sideboards().len(), 4);
        assert_eq!(rules.deck_model().taint_on_play().len(), 6);
        assert_eq!(rules.deck_model().consumed_at_start().len(), 1);
        // 静态高亮表按来源卡号登记，多分支保留各自区域。
        assert_eq!(rules.highlights().rules().len(), 687);
        assert_eq!(
            rules
                .highlights()
                .rules()
                .values()
                .filter(|r| r.branches.is_some())
                .count(),
            28
        );

        let (tables, bad) = rules.rule_tables_checked();
        assert!(bad.is_empty(), "登记失败：{bad:?}");
        // IR-A2-08：每张表的 gameBuild 取自己文件头，不被第一份文件的值统一覆盖——
        // deckModel.json 按 build 256589 核过，登记出来须保留这一版本。
        for t in tables.iter().filter(|t| t.name.starts_with("DECK_MODEL_")) {
            assert_eq!(t.game_build.as_deref(), Some("256589"), "{}", t.name);
        }
        // 逐文件：登记值 = 该文件头（文件头的值直接读 JSON，不经装表逻辑）
        for (file, t) in rules.rule_tables_by_file() {
            let text = std::fs::read_to_string(repo_rules_dir().join(file)).expect("读规则文件");
            let doc: serde_json::Value = serde_json::from_str(&text).expect("规则文件是 JSON");
            assert_eq!(
                t.game_build.as_deref(),
                doc["gameBuild"].as_str(),
                "{file} 的 {} 未取自己文件头的 gameBuild",
                t.name
            );
        }
        for file in ["deckModel.json", "poolRules.json", "specialCounters.json"] {
            assert!(
                rules
                    .rule_tables_by_file()
                    .iter()
                    .any(|(f, t)| *f == file && t.game_build.as_deref() == Some("256589")),
                "{file}"
            );
        }
    }

    /* ─────── IR-A-07：装表前的非法项一律留痕（`repo_rules_load_clean` 才能红） ─────── */

    /// 只给一份规则文件装表，返回该文件名下的留痕（其余文件按读不到降级，不看）。
    fn load_one(file: &str, doc: &serde_json::Value) -> (RuleSet, Vec<String>) {
        let mut texts = indexmap::IndexMap::new();
        texts.insert(file.to_owned(), doc.to_string());
        let rules = RuleSet::from_texts(&texts);
        let issues = rules
            .rule_data_issues()
            .iter()
            .filter(|i| i.file == file)
            .map(ToString::to_string)
            .collect();
        (rules, issues)
    }

    fn has(issues: &[String], needle: &str) -> bool {
        issues.iter().any(|i| i.contains(needle))
    }

    #[test]
    fn ir_a_07_unknown_secret_trigger_and_op_are_recorded() {
        use super::secrets::{SecretTrigger, SecretTriggerCtx};
        let (rules, issues) = load_one(
            "secrets.json",
            &serde_json::json!({
                "schema": super::secrets::SCHEMA,
                "triggers": {
                    "X": ["MINION_PLAYED", "MINION_PLAYD"],
                    "Y": ["SPELL_PLAYED"],
                },
                "conditions": {
                    "X": { "all": [{ "op": "boardfree" }] },
                    // 值写成字符串：结构非法
                    "Y": { "all": [{ "op": "handLt", "value": "3" }] },
                },
            }),
        );
        assert!(has(&issues, "MINION_PLAYD"), "未知触发名要留痕：{issues:?}");
        assert!(has(&issues, "boardfree"), "未知算子要留痕：{issues:?}");
        assert!(has(&issues, "条件 Y"), "结构非法的条件要留痕：{issues:?}");
        // 认识的部分照常装表
        assert_eq!(
            rules.secrets().triggers().get("X"),
            Some(&vec![SecretTrigger::MinionPlayed])
        );
        // 结构非法的条件不能整条丢掉——丢了等于「无条件」，会把 Y 按每次施法都排除（fail-open）；
        // 按永不自动排除登记
        let ctx = SecretTriggerCtx {
            owner_hand_size: Some(0),
            ..SecretTriggerCtx::default()
        };
        assert!(
            !rules
                .secrets_eliminated_by(SecretTrigger::SpellPlayed, Some(&ctx))
                .contains(&"Y".to_owned()),
            "条件读不懂的奥秘不得被自动排除"
        );
    }

    /// 算子与 `side` 在装表时就解析成枚举：拼错的名字整条按结构非法登记成空规则（永不自动排除）
    /// 并留痕，不以字符串留在表里等求值时才判否。
    #[test]
    fn unknown_condition_op_or_side_fails_at_load() {
        let (rules, issues) = load_one(
            "secrets.json",
            &serde_json::json!({
                "schema": super::secrets::SCHEMA,
                "triggers": { "X": ["MINION_PLAYED"], "Y": ["MINION_PLAYED"] },
                "conditions": {
                    "X": { "all": [{ "op": "boardfree" }, { "op": "handLt", "value": 3 }] },
                    "Y": { "all": [{ "op": "minionsAtLeast", "side": "enemy", "value": 1 }] },
                },
            }),
        );
        for id in ["X", "Y"] {
            assert!(has(&issues, &format!("条件 {id} 结构非法")), "{issues:?}");
            assert_eq!(
                rules.secrets().conditions().get(id),
                Some(&super::secrets::SecretConditionRule::default()),
                "{id}"
            );
        }
        assert!(has(&issues, "boardfree"), "{issues:?}");
        assert!(has(&issues, "enemy"), "{issues:?}");
    }

    /// U-5 D5-10：`{ "impl": "code" }` 没有任何实现，与其他写错的条件一样走结构非法路径。
    #[test]
    fn impl_condition_is_rejected_at_load() {
        use super::secrets::{SecretTrigger, SecretTriggerCtx};
        let (rules, issues) = load_one(
            "secrets.json",
            &serde_json::json!({
                "schema": super::secrets::SCHEMA,
                "triggers": { "X": ["MINION_PLAYED"] },
                "conditions": { "X": { "impl": "code" } },
            }),
        );
        assert!(has(&issues, "条件 X 结构非法"), "{issues:?}");
        assert!(rules
            .secrets_eliminated_by(
                SecretTrigger::MinionPlayed,
                Some(&SecretTriggerCtx::default())
            )
            .is_empty());
    }

    /// 缺 `verified` 不再套旧日期——装表时按文件 / 段留痕，登记（测试侧）同样失败；文件没装上时
    /// 这些表不登记，只留读不到那一条。
    #[test]
    fn missing_verified_is_recorded_not_defaulted() {
        let gen_pool = serde_json::json!({
            "schema": super::gen_pool::SCHEMA,
            "generated": { "src": "test", "verified": "", "rules": {} },
            "manual": { "src": "test", "rules": {} },
        });
        let cases = [
            (
                "secrets.json",
                serde_json::json!({ "schema": super::secrets::SCHEMA, "src": "test" }),
                "verified 缺失",
                "SECRET_TRIGGERS",
            ),
            (
                "oracles.json",
                serde_json::json!({ "schema": super::oracles::SCHEMA, "src": "test" }),
                "verified 缺失",
                "ORACLE_RULES",
            ),
            (
                "deckModel.json",
                serde_json::json!({ "schema": super::deck_model::SCHEMA, "src": "test" }),
                "verified 缺失",
                "DECK_MODEL_SIDEBOARD_OWNERS",
            ),
            (
                "specialCounters.json",
                serde_json::json!({ "schema": super::special_counters::SCHEMA }),
                "verified 缺失",
                "DRAGON_COUNTER_CARDS",
            ),
            (
                "genPool.json",
                gen_pool.clone(),
                "generated.verified 须为 YYYY-MM-DD，实为 \"\"",
                "GENERATED_GENPOOL",
            ),
            (
                "genPool.json",
                gen_pool,
                "manual.verified 缺失",
                "MANUAL_GENPOOL",
            ),
        ];
        for (file, doc, needle, table) in &cases {
            let (rules, issues) = load_one(file, doc);
            assert!(has(&issues, needle), "{file}：{issues:?}");
            let (_, bad) = rules.rule_tables_checked();
            assert!(
                bad.iter().any(
                    |e| e.to_string() == format!("ruleTable {table}: verified 须为 YYYY-MM-DD")
                ),
                "{file}：{bad:?}"
            );
        }
        let missing = RuleSet::load(&PathBuf::from("/nonexistent-hm-rules"));
        for (file, _, _, _) in &cases {
            let reasons: Vec<&str> = missing
                .rule_data_issues()
                .iter()
                .filter(|i| i.file == *file)
                .map(|i| i.reason.as_str())
                .collect();
            assert_eq!(reasons, ["not found"], "{file}");
        }
        assert!(
            missing.rule_tables_checked().1.is_empty(),
            "文件没装上时不登记，也就没有登记失败"
        );
    }

    #[test]
    fn ir_a_07_bad_pool_kind_and_draw_pool_key_are_recorded() {
        let (rules, issues) = load_one(
            "poolRules.json",
            &serde_json::json!({
                "schema": super::pools::SCHEMA,
                "pool": { "rules": { "A": "resurect", "B": "murloc" } },
                "drawPool": { "rules": {
                    "C": { "type": "MINION", "minCosts": 3 },
                    "D": { "type": "SPELL" },
                } },
            }),
        );
        assert!(has(&issues, "resurect"), "未知墓地池种类要留痕：{issues:?}");
        assert!(has(&issues, "minCosts"), "抽牌池键名拼错要留痕：{issues:?}");
        assert!(rules.pools().pool_rules().contains_key("B"));
        assert!(!rules.pools().pool_rules().contains_key("A"));
        // 拼错的键不是丢约束（过滤器静默放宽成「牌库里所有随从」），而是整条不用
        assert!(rules.draw_pool_of("C").is_none());
        assert!(rules.draw_pool_of("D").is_some());
    }

    #[test]
    fn ir_a_07_bad_oracle_kind_and_held_cap_are_recorded() {
        let (rules, issues) = load_one(
            "oracles.json",
            &serde_json::json!({
                "schema": super::oracles::SCHEMA,
                "rules": { "A": "tes", "B": "held3" },
                "heldCap": { "B": 0, "C": "3", "D": 3 },
            }),
        );
        assert!(
            has(&issues, "oracle A"),
            "未知 oracle 种类要留痕：{issues:?}"
        );
        assert!(has(&issues, "heldCap B"), "非正上限要留痕：{issues:?}");
        assert!(has(&issues, "heldCap C"), "非数值上限要留痕：{issues:?}");
        assert!(rules.oracles().rules().contains_key("B"));
        assert!(!rules.oracles().rules().contains_key("A"));
        assert_eq!(rules.held_oracle_cap("D"), Some(3));
        assert_eq!(rules.held_oracle_cap("B"), None);
    }

    #[test]
    fn ir_a_07_bad_player_counter_tag_kind_is_recorded() {
        let (rules, issues) = load_one(
            "specialCounters.json",
            &serde_json::json!({
                "schema": super::special_counters::SCHEMA,
                "tables": { "DRAGON_COUNTER_CARDS": ["X"], "DRAGON_COUNTER_CARD": ["Y"] },
                "playerCounterTags": { "CORPSES": "corpse", "JADE_GOLEM": "jade" },
            }),
        );
        assert!(has(&issues, "corpse"), "未知计数器种类要留痕：{issues:?}");
        assert!(
            has(&issues, "DRAGON_COUNTER_CARD"),
            "表名拼错要留痕：{issues:?}"
        );
        assert_eq!(rules.special_counters().player_counter_tags().len(), 1);
    }

    #[test]
    fn ir_a_07_gen_pool_filter_rejects_unknown_keys() {
        let (rules, issues) = load_one(
            "genPool.json",
            &serde_json::json!({
                "schema": super::gen_pool::SCHEMA,
                "generated": { "rules": {
                    "A": { "type": "SPELL", "spellschool": "FIRE" },
                    "OK": { "type": "SPELL", "spellSchool": "FIRE" },
                } },
                "manual": { "rules": {
                    "B": { "branches": [{ "label": "x", "filter": { "minCosts": 1 } }] },
                } },
            }),
        );
        assert!(has(&issues, "spellschool"), "{issues:?}");
        assert!(
            has(&issues, "minCosts"),
            "分支里的过滤器同样拒未知键：{issues:?}"
        );
        assert!(rules.gen_pool_of("A").is_none(), "不得按放宽的过滤器出池");
        assert!(rules.gen_pool_of("B").is_none());
        assert!(rules.gen_pool_of("OK").is_some());
    }

    /// 复审 H-135：生成段与手写段同 id 的那份生成条目是死数据，装表要留痕（覆盖照旧生效）。
    #[test]
    fn h135_gen_pool_sections_must_not_overlap() {
        let (rules, issues) = load_one(
            "genPool.json",
            &serde_json::json!({
                "schema": super::gen_pool::SCHEMA,
                "generated": { "rules": {
                    "A": { "type": "SPELL", "anyClass": true, "excludeSelf": false },
                    "B": { "type": "MINION", "cost": 8 },
                } },
                "manual": { "rules": {
                    "B": { "type": "MINION", "cost": 8, "excludeMechanic": "COLOSSAL" },
                    "C": { "type": "SPELL" },
                } },
            }),
        );
        assert!(has(&issues, "同 id [\"B\"]"), "{issues:?}");
        assert!(!has(&issues, "\"A\""), "不重叠的 id 不留痕：{issues:?}");
        // 覆盖照旧：合并表取手写段那份，三条都在
        assert_eq!(
            rules
                .gen_pool_of("B")
                .and_then(|f| f.exclude_mechanic.as_deref()),
            Some("COLOSSAL")
        );
        assert_eq!(rules.gen_pool().rules().len(), 3);
    }

    #[test]
    fn ir_a_07_deck_affect_rule_rejects_unknown_keys() {
        let (rules, issues) = load_one(
            "deckAffect.json",
            &serde_json::json!({
                "schema": super::deck_affect::SCHEMA,
                "rules": {
                    "A": { "affect": "costReduce", "source": "hand", "spellschool": "FIRE" },
                    "B": { "affect": "buff", "source": "deck", "type": "MINION" },
                    "C": { "affect": "costReduce", "source": "hand",
                           "any": [{ "race": "BEAST", "minCosts": 2 }] },
                },
            }),
        );
        assert!(has(&issues, "spellschool"), "{issues:?}");
        assert!(has(&issues, "minCosts"), "any 子池同样拒未知键：{issues:?}");
        assert!(rules.deck_affect_of("A").is_none());
        assert!(rules.deck_affect_of("C").is_none());
        assert!(rules.deck_affect_of("B").is_some());
    }

    /// `verified` 非法：装表时按文件留痕（宿主的 `rule_data_issues` 告警看得到），表照常装、查询不受影响；
    /// 登记（测试侧）该文件的表都失败。
    #[test]
    fn ir_a_07_bad_verified_date_is_recorded_at_load() {
        let (rules, issues) = load_one(
            "oracles.json",
            &serde_json::json!({
                "schema": super::oracles::SCHEMA,
                "verified": "2026-9-9",
                "rules": { "A": "tess" },
            }),
        );
        assert_eq!(
            issues,
            ["oracles.json: verified 须为 YYYY-MM-DD，实为 \"2026-9-9\""]
        );
        assert!(rules.oracles().rules().contains_key("A"));
        let (ok, bad) = rules.rule_tables_checked();
        assert!(ok.iter().all(|t| !t.name.starts_with("ORACLE_")), "{ok:?}");
        assert!(
            bad.iter().any(|e| e.to_string().contains("ORACLE_RULES")),
            "{bad:?}"
        );
    }

    /* ─────── IR2-I2-07：段级形态错与非对象 / 非字符串条目同样留痕 ─────── */

    /// 仓库里的 `secrets.json` 只把 `conditions` 改成数组：旧实现不留痕，45 张条件奥秘变成
    /// 「无条件可排除」（fail-open）。修后留痕并整份触发表按空表降级（一律不自动排除）。
    #[test]
    fn ir2_i2_07_repo_secrets_with_array_conditions_fail_close() {
        use super::secrets::{SecretTrigger, SecretTriggerCtx};
        let text = std::fs::read_to_string(repo_rules_dir().join("secrets.json"))
            .expect("读仓库 secrets.json");
        let mut doc: serde_json::Value = serde_json::from_str(&text).expect("secrets.json 是 JSON");
        doc["conditions"] = serde_json::json!([]);
        let (rules, issues) = load_one("secrets.json", &doc);
        assert!(!issues.is_empty(), "段形态错必须留痕");
        assert!(has(&issues, "整份 triggers 按空表降级"), "{issues:?}");
        assert!(
            rules
                .secrets_eliminated_by(
                    SecretTrigger::MinionPlayed,
                    Some(&SecretTriggerCtx::default())
                )
                .is_empty(),
            "条件闸读不全时一律不自动排除"
        );
    }

    /// `manualOnly` 写成对象、或混进非字符串项：同样 fail-close。
    #[test]
    fn ir2_i2_07_malformed_manual_only_fails_close() {
        use super::secrets::{SecretTrigger, SecretTriggerCtx};
        for manual in [
            serde_json::json!({ "X": "说明" }),
            serde_json::json!(["Y", 3]),
        ] {
            let (rules, issues) = load_one(
                "secrets.json",
                &serde_json::json!({
                    "schema": super::secrets::SCHEMA,
                    "triggers": { "X": ["MINION_PLAYED"], "Y": ["MINION_PLAYED"] },
                    "manualOnly": manual,
                }),
            );
            assert!(has(&issues, "manualOnly"), "{manual}: {issues:?}");
            assert!(
                has(&issues, "整份 triggers 按空表降级"),
                "{manual}: {issues:?}"
            );
            assert!(rules.secrets().triggers().is_empty(), "{manual}");
            assert!(rules
                .secrets_eliminated_by(
                    SecretTrigger::MinionPlayed,
                    Some(&SecretTriggerCtx::default())
                )
                .is_empty());
        }
    }

    /// 其余六份表：整段不是对象 / 数组、条目值类型不对，旧实现一律静默丢弃，现逐条留痕。
    #[test]
    fn ir2_i2_07_section_shape_and_entry_type_errors_are_recorded() {
        let cases: [(&str, serde_json::Value, &[&str]); 7] = [
            (
                "deckModel.json",
                serde_json::json!({ "schema": super::deck_model::SCHEMA, "taintOnPlay": { "A": 1 } }),
                &["taintOnPlay 的条目 A"],
            ),
            (
                "deckAffect.json",
                serde_json::json!({ "schema": super::deck_affect::SCHEMA, "rules": { "A": "costReduce" } }),
                &["rules 的条目 A"],
            ),
            (
                "poolRules.json",
                serde_json::json!({ "schema": super::pools::SCHEMA, "pool": { "rules": ["murloc"] } }),
                &["段 pool.rules"],
            ),
            (
                "genPool.json",
                serde_json::json!({
                    "schema": super::gen_pool::SCHEMA,
                    "generated": { "rules": { "A": "SPELL" } },
                    "manual": "x",
                }),
                &["generated.rules 的条目 A", "段 manual"],
            ),
            (
                "oracles.json",
                serde_json::json!({ "schema": super::oracles::SCHEMA, "rules": ["tess"] }),
                &["段 rules"],
            ),
            (
                "specialCounters.json",
                serde_json::json!({
                    "schema": super::special_counters::SCHEMA,
                    "tables": { "DRAGON_COUNTER_CARDS": ["X", 3] },
                    "playerCounterTags": [],
                }),
                &[
                    "tables.DRAGON_COUNTER_CARDS 含非字符串项",
                    "段 playerCounterTags",
                ],
            ),
            (
                "secrets.json",
                serde_json::json!({
                    "schema": super::secrets::SCHEMA,
                    "triggers": { "X": "MINION_PLAYED", "Z": ["MINION_PLAYED", 7] },
                    "aliases": { "Y": 1 },
                }),
                &[
                    "triggers 的条目 X",
                    "triggers 的条目 Z 含非字符串项",
                    "aliases 的条目 Y",
                ],
            ),
        ];
        for (file, doc, needles) in cases {
            let (_rules, issues) = load_one(file, &doc);
            for needle in needles {
                assert!(
                    has(&issues, needle),
                    "{file} 缺留痕「{needle}」：{issues:?}"
                );
            }
        }
    }

    /// 普德的食人魔帮众包括石拳食人魔；Tavish 的强化奥秘池是 256589 里全部 9 张。
    #[test]
    fn r22a_pools_follow_the_rulings() {
        let rules = RuleSet::load(&repo_rules_dir());
        let ids = |id: &str| {
            rules
                .gen_pool_of(id)
                .and_then(|f| f.ids.clone())
                .unwrap_or_default()
        };
        assert!(ids("WW_421").iter().any(|i| i == "CS2_200"));
        assert_eq!(ids("AV_113").len(), 9);
    }

    /// `card-support-questions.md` Q8：魔导师晨拥只重施有派系的法术，七个构筑派系各一支。
    #[test]
    fn magister_dawngrasp_keeps_only_spells_with_a_school() {
        let rules = RuleSet::load(&repo_rules_dir());
        let schools: Vec<String> = rules
            .gen_pool_of("AV_200")
            .and_then(|f| f.any.clone())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|leaf| leaf.spell_school)
            .collect();
        assert_eq!(
            schools,
            ["ARCANE", "FEL", "FIRE", "FROST", "HOLY", "NATURE", "SHADOW"]
        );
    }

    /// 卡面写“其他 / 另一 / 不同的”排除同名复制；没写这类限定词的对局内来源不排除。
    #[test]
    fn same_name_copies_follow_the_card_wording() {
        let rules = RuleSet::load(&repo_rules_dir());
        let draw = |id: &str| rules.draw_pool_of(id).and_then(|f| f.exclude_self);
        for id in ["VAC_518", "YOG_510", "RLK_830", "BE_801"] {
            assert_eq!(draw(id), Some(true), "{id}");
        }
        let gen = |id: &str| rules.gen_pool_of(id).map(|f| f.exclude_self);
        for id in [
            "RLK_217",
            "REV_015",
            "CORE_REV_015",
            "DAL_052",
            "EDR_540",
            "TLC_888",
            "TLC_451",
            "DRG_089",
        ] {
            assert_eq!(gen(id), Some(None), "{id}：缺省即排除同名");
        }
        for id in ["DS1_184", "TIME_701", "BAR_325", "TIME_850t1", "MIS_102"] {
            assert_eq!(
                gen(id),
                Some(Some(false)),
                "{id}：卡面没有限定词，同名复制照常算"
            );
        }
        let tyr = rules
            .gen_pool_of("TTN_857")
            .and_then(|f| f.branches.clone())
            .unwrap_or_default();
        let atk4 = tyr
            .iter()
            .find(|b| b.label == "atk4")
            .map(|b| b.filter.exclude_self);
        assert_eq!(
            atk4,
            Some(Some(false)),
            "提尔自己是 4 攻，只有这一支涉及同名"
        );
    }

    /// `card-support-questions.md` Q16：牌库清单与其他动态区块共用一个位置，同一张卡不能再登记别的规则；条件卡的区块另占一处，
    /// 可以与生成池等并存。条件卡按卡文分类登记。
    #[test]
    fn deck_lists_and_conditions_load_from_repo_tables() {
        let rules = RuleSet::load(&repo_rules_dir());
        for id in ["JAM_036", "TIME_032"] {
            assert!(rules.deck_list_of(id).is_some(), "{id}");
            assert!(
                rules.draw_pool_of(id).is_none()
                    && rules.deck_affect_of(id).is_none()
                    && rules.gen_pool_of(id).is_none()
                    && rules.oracle_of(id).is_none()
                    && rules.pool_kind_of(id).is_none(),
                "{id} 另有动态区块规则，牌库清单会被挡住"
            );
        }
        let condition = |id: &str| {
            serde_json::to_value(
                rules
                    .deck_condition_of(id)
                    .unwrap_or_else(|| panic!("deckCondition 缺 {id}")),
            )
            .expect("序列化")
        };
        assert_eq!(
            condition("TIME_449"),
            serde_json::json!({ "type": "MINION" })
        );
        assert_eq!(
            condition("CORE_LOE_011"),
            serde_json::json!({ "duplicates": true })
        );
        assert_eq!(
            condition("JAIL_035"),
            serde_json::json!({ "neutral": true })
        );
        assert_eq!(condition("ICC_853"), serde_json::json!({ "cost": 4 }));
        assert_eq!(condition("CORE_ICC_851"), serde_json::json!({ "cost": 2 }));
        assert_eq!(condition("ICC_852"), serde_json::json!({ "cost": 3 }));
        assert_eq!(
            condition("CORE_REV_951"),
            serde_json::json!({ "neutral": true })
        );
        assert_eq!(
            condition("CFM_020"),
            serde_json::json!({ "duplicates": true })
        );
        assert_eq!(
            condition("GIL_838"),
            serde_json::json!({ "oddCost": false })
        );
        assert_eq!(condition("GIL_530"), serde_json::json!({ "oddCost": true }));
        // 游戏开始时判定的不登记：巴库、吉恩、穆格·兹伊
        for id in ["GIL_826", "GIL_692", "JAIL_800"] {
            assert!(rules.deck_condition_of(id).is_none(), "{id}");
        }
        assert!(
            rules.gen_pool_of("DRG_089").is_some(),
            "红龙女王的生成池照旧"
        );
        assert!(rules.deck_condition_of("DRG_089").is_some());
    }

    /// 第十二轮 L3b：七张手牌条件卡登在 `deckCondition` 段（`conditionKind`），不落进牌库过滤器那张表，
    /// 也没有别的动态区块规则抢位置。
    #[test]
    fn hand_conditions_load_from_repo_tables() {
        use super::pools::HandCondition;
        let rules = RuleSet::load(&repo_rules_dir());
        let want = [
            ("CATA_557", HandCondition::PlayedThisGame),
            (
                "CATA_EVENT_002",
                HandCondition::SchoolThisTurn {
                    school: "FIRE".to_owned(),
                },
            ),
            ("CATA_213", HandCondition::StartMinionCost { total: 100 }),
            ("MEND_041", HandCondition::LastTurnNoMinion),
            ("MEND_043", HandCondition::LastTurnNoMinion),
            ("JAIL_311", HandCondition::DeckAtLeast { min: 25 }),
            ("JAIL_456", HandCondition::DeckAtLeast { min: 25 }),
        ];
        for (id, rule) in &want {
            assert_eq!(rules.hand_condition_of(id), Some(rule), "{id}");
            assert_eq!(
                rules.hand_condition_of(&format!("CORE_{id}")),
                Some(rule),
                "{id}"
            );
            assert!(rules.deck_condition_of(id).is_none(), "{id} 不是牌库过滤器");
            assert!(
                rules.draw_pool_of(id).is_none()
                    && rules.deck_affect_of(id).is_none()
                    && rules.gen_pool_of(id).is_none()
                    && rules.oracle_of(id).is_none()
                    && rules.pool_kind_of(id).is_none(),
                "{id} 另有动态区块规则"
            );
        }
        assert!(rules.hand_condition_of("TIME_449").is_none());
    }

    /// 多分支生成池的形状约束。手牌 / 牌库来源、不附加卡牌条件的裸分支是允许的：每支有自己的
    /// `unknownCount`，宿主按支数隐藏牌，界面把背面牌画在那一支的页签里（纠缠宿命 `TIME_432` 的我方 /
    /// 对手牌库两支就是这种形状）。要守的是界面与查询依赖的形状：`branches` 写了就不能是空表（空表会
    /// 让顶层过滤器退化成裸收藏池）；每支 `label` 非空且同一池里不重复（页签文案键 `pop.pool_<label>`、
    /// 按标签取支都靠它）；分支过滤器里不再嵌套 `branches`（宿主只在最外层展开分支，嵌套的展不开、整支不出）。
    #[test]
    fn gen_pool_branches_keep_a_displayable_shape() {
        let rules = RuleSet::load(&repo_rules_dir());
        let mut found = Vec::new();
        for (id, filter) in rules.gen_pool().rules() {
            let Some(branches) = filter.branches.as_deref() else {
                continue;
            };
            if branches.is_empty() {
                found.push(format!("{id}: branches 为空表"));
            }
            let mut labels: Vec<&str> = Vec::new();
            for b in branches {
                if b.label.is_empty() || labels.contains(&b.label.as_str()) {
                    found.push(format!("{id}:{:?} 标签为空或重复", b.label));
                }
                labels.push(&b.label);
                if b.filter.branches.is_some() {
                    found.push(format!("{id}:{} 嵌套了 branches", b.label));
                }
            }
        }
        assert!(found.is_empty(), "{found:?}");
    }

    /// 墓地池只认显式登记：恩佐斯一族按各自卡效分流。
    #[test]
    fn grave_pools_come_only_from_registered_ids() {
        let rules = RuleSet::load(&repo_rules_dir());
        // 「恩佐斯，深渊之神」要的是“各种类型一只”的生成池，不是亡语池。
        assert!(rules.has_declared_pool_rule("DMF_002"));
        assert_eq!(rules.pool_kind_of("DMF_002"), None);
        // 「恩佐斯，梦境之末」的复活技能取阵亡的亡语随从；复刻的玛瑙主教与原版同池。
        assert_eq!(rules.pool_kind_of("BE_017"), Some(PoolKind::Deathrattle));
        assert_eq!(rules.pool_kind_of("WON_057"), Some(PoolKind::Resurrect));
        // 中文卡名「复活」的 DRG_099t2 实际是召唤一条龙。
        assert_eq!(rules.pool_kind_of("DRG_099t2"), None);
    }

    /// 37.0「黑暗帝国的统治」（BE，按 HSJSON build 255026 卡文核对）新增条目的接线：
    /// deckAffect 5 条（手牌 / 牌库减费、加身材），genPool 手写段 22 条（古神池、牌库复制池、
    /// 生成器不扫的衍生卡与解析不了的子句）。
    #[test]
    fn black_empire_rule_entries_load_from_repo_tables() {
        let rules = RuleSet::load(&repo_rules_dir());
        assert!(
            rules.rule_data_issues().is_empty(),
            "{:?}",
            rules.rule_data_issues()
        );
        let affect = |id: &str| {
            serde_json::to_value(
                rules
                    .deck_affect_of(id)
                    .unwrap_or_else(|| panic!("deckAffect 缺 {id}")),
            )
            .expect("序列化")
        };
        // 虫蛀缠蟒：选一张手牌洗回牌库，费用 -1（不限类型）
        let wriggler = affect("BE_566");
        assert_eq!(wriggler["affect"], "costReduce");
        assert_eq!(wriggler["source"], "hand");
        assert!(wriggler.get("type").is_none(), "{wriggler}");
        // 腐蚀者扎卡兹：手牌与牌库里的随从 -1（表只能挂一侧，取牌库）
        let zakajz = affect("BE_728");
        assert_eq!(zakajz["source"], "deck");
        assert_eq!(zakajz["type"], "MINION");
        assert_eq!(affect("BE_993")["spellSchool"], "SHADOW");
        assert_eq!(affect("BE_094")["affect"], "buff");
        assert_eq!(affect("BE_008")["type"], "SPELL");

        let pool = |id: &str| {
            serde_json::to_value(
                rules
                    .gen_pool_of(id)
                    .unwrap_or_else(|| panic!("genPool 缺 {id}")),
            )
            .expect("序列化")
        };
        // 德雷阿佳丝：剩余牌库候选与抽不到时的四古神随机池分开呈现。
        let old_gods = pool("BE_703");
        assert_eq!(
            old_gods["branches"][0]["filter"]["ids"],
            serde_json::json!(["BE_009", "BE_013", "BE_017", "BE_784"])
        );
        assert_eq!(old_gods["branches"][0]["filter"]["source"], "deck");
        assert_eq!(
            old_gods["branches"][1]["filter"]["ids"],
            old_gods["branches"][0]["filter"]["ids"]
        );
        // 亚煞极的子嗣：随机召唤法力值 ≥8 的随从
        let spawn = pool("BE_784t2");
        assert_eq!(spawn["minCost"], 8);
        assert_eq!(spawn["type"], "MINION");
        assert_eq!(spawn["anyClass"], true);
        assert_eq!(spawn["excludeSelf"], false);
        // 阿米图特：为牌库里每张神圣法术洗入复制——池取自己方牌库
        let amitut = pool("BE_143");
        assert_eq!(amitut["branches"][0]["label"], "shuffleCastWhenDrawn");
        assert_eq!(amitut["branches"][0]["filter"]["source"], "deck");
        assert_eq!(amitut["branches"][0]["filter"]["spellSchool"], "HOLY");
        // 腐臭吞噬者各变体：召唤两个随机 N 费随从
        for (t, cost) in [("1", 3), ("17", 3), ("9", 6), ("10", 9)] {
            assert_eq!(pool(&format!("BE_781t{t}"))["cost"], cost, "BE_781t{t}");
        }
        assert_eq!(pool("BE_541")["source"], "hand");
    }
}
