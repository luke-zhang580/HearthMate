//! 奥秘助手的触发规则表与条件 DSL（TS: `archive/electron-ts:src/main/hs/secrets.ts`）。
//!
//! 记录「我做了某动作而奥秘没有触发」时可以排除的奥秘。key 为基础 cardId
//!（`CORE_` / `VAN_` 前缀在匹配时会被归一化）。不在表里的奥秘不会被自动排除
//!（仍会显示在候选列表中，可手动排除），因此新卡 / 条件复杂的奥秘缺失时不会产生误判。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `SecretTrigger` | [`SecretTrigger`] |
//! | `SecretTriggerCtx` | [`SecretTriggerCtx`] |
//! | `SecretConditionClause` / `SecretConditionRule` | [`SecretConditionClause`] / [`SecretConditionRule`] |
//! | `SECRET_TRIGGERS` | [`SecretTables::triggers`] |
//! | `SECRET_MANUAL_ONLY_IDS` | [`SecretTables::manual_only_ids`] |
//! | `registerSecretCodeCondition` | [`SecretTables::register_secret_code_condition`] |
//! | `compileSecretCondition` | [`SecretTables::compile_secret_condition`] |
//! | `normalizeSecretId` | [`SecretTables::normalize_secret_id`] |
//! | `secretTriggerInfo` | [`SecretTables::secret_trigger_info`] |
//! | `secretsEliminatedBy` | [`SecretTables::secrets_eliminated_by`] |
//! | `secretIdsFromRelatedCards` | [`SecretTables::secret_ids_from_related_cards`] |
//! | `secretSourceEliminations` | [`SecretTables::secret_source_eliminations`] |
//!
//! # 伤害维度评估后仍维持「不自动排除」的奥秘（2026-08 逐条复核，宁可漏排除）
//!
//! * **寒冰屏障 Ice Block（EX1_295）**：「宣告致死伤害而奥秘未触发」的三个分支里，
//!   a) 英雄真死 → 对局结束、排除无意义；b) 寒冰屏障真在场 → 必然触发揭示，
//!   现有「触发揭示作废整批排除」已覆盖；c) 英雄存活且无揭示 → 只可能是免疫 /
//!   伤害被改写 / 多段结算错位，恰好全是必须防御「不排除」的歧义场景。
//!   收益为零、误排除风险为正，故不解析 `PREDAMAGE`、不做寒冰屏障排除（仅手动）。
//! * **扰咒术 Spellbender（tt_010）**：需「法术指定随从目标」信息，本项目不跟踪法术目标。
//! * **英雄技能奥秘（如 Dart Trap LOE_021）**：无英雄技能语义事件流。
//! * **Rigged Faire Game**：需「奥秘方本回合是否受过伤」的合并口径与先后手回合号修正，
//!   未经真实日志实证。

use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::card_id::strip_set_prefix;

use super::data::RuleLoader;
use super::meta::{rule_table, RuleExpect, RuleTable};

/// 会检验奥秘的我方动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SecretTrigger {
    /// 我方打出随从。
    #[serde(rename = "MINION_PLAYED")]
    MinionPlayed,
    /// 我方使用法术。
    #[serde(rename = "SPELL_PLAYED")]
    SpellPlayed,
    /// 我方攻击对方英雄（任意单位）。
    #[serde(rename = "ATTACK_HERO")]
    AttackHero,
    /// 我方随从攻击对方英雄。
    #[serde(rename = "ATTACK_HERO_BY_MINION")]
    AttackHeroByMinion,
    /// 我方攻击对方随从。
    #[serde(rename = "ATTACK_MINION")]
    AttackMinion,
    /// 我方随从发起攻击（任意目标）。
    #[serde(rename = "ATTACK_BY_MINION")]
    AttackByMinion,
    /// 我方发起任意攻击。
    #[serde(rename = "ATTACK_ANY")]
    AttackAny,
    /// 对方随从死亡。
    #[serde(rename = "OPP_MINION_DIED")]
    OppMinionDied,
    /// 我方回合结束。
    #[serde(rename = "END_MY_TURN")]
    EndMyTurn,
    /// 我方从牌库抽牌（Shenanigans 第二张）。
    #[serde(rename = "CARD_DRAWN")]
    CardDrawn,
    /// 我方打出任意牌（Azerite Vein：本回合入手）。
    #[serde(rename = "CARD_PLAYED")]
    CardPlayed,
    /// 我方随从单次造成伤害（powerLog damage 事件；清算 CS3_016 用）。
    #[serde(rename = "MINION_DEALT_DAMAGE")]
    MinionDealtDamage,
}

/// 与 TS `SECRET_TRIGGER_NAMES` 同集；未知触发名一律丢弃。
pub const SECRET_TRIGGERS_ALL: [SecretTrigger; 12] = {
    use SecretTrigger as T;
    [
        T::MinionPlayed,
        T::SpellPlayed,
        T::AttackHero,
        T::AttackHeroByMinion,
        T::AttackMinion,
        T::AttackByMinion,
        T::AttackAny,
        T::OppMinionDied,
        T::EndMyTurn,
        T::CardDrawn,
        T::CardPlayed,
        T::MinionDealtDamage,
    ]
};

impl SecretTrigger {
    /// 日志 / JSON 里的触发名（全大写下划线）。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        use SecretTrigger as T;
        match self {
            T::MinionPlayed => "MINION_PLAYED",
            T::SpellPlayed => "SPELL_PLAYED",
            T::AttackHero => "ATTACK_HERO",
            T::AttackHeroByMinion => "ATTACK_HERO_BY_MINION",
            T::AttackMinion => "ATTACK_MINION",
            T::AttackByMinion => "ATTACK_BY_MINION",
            T::AttackAny => "ATTACK_ANY",
            T::OppMinionDied => "OPP_MINION_DIED",
            T::EndMyTurn => "END_MY_TURN",
            T::CardDrawn => "CARD_DRAWN",
            T::CardPlayed => "CARD_PLAYED",
            T::MinionDealtDamage => "MINION_DEALT_DAMAGE",
        }
    }

    /// 反查；未知触发名返回 `None`（表脏了就少排除几张，绝不按不认识的名字误排除）。
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        SECRET_TRIGGERS_ALL
            .iter()
            .copied()
            .find(|t| t.as_str() == name)
    }
}

/// 触发条件上下文：由 tracker 在触发时刻采集。
///
/// 字段缺省（`None`）表示「无法确认」，此时条件型奥秘一律不排除。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretTriggerCtx {
    /// 奥秘所有者（对手）场上随从数。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_minions_in_play: Option<i64>,
    /// 奥秘所有者场上占格数（随从 + 地标；召唤类满场判定用，缺省回退随从数）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_board_occupancy: Option<i64>,
    /// 触发动作方（我方）场上随从数；`MINION_PLAYED` 时为打出该随从**之前**的数量。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actor_minions_in_play: Option<i64>,
    /// 奥秘所有者手牌数。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_hand_size: Option<i64>,
    /// 动作方本回合已打出的牌数（抄袭用）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actor_cards_played_this_turn: Option<i64>,
    /// 动作方本回合已从牌库抽牌数（含本张；Shenanigans 用）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actor_cards_drawn_this_turn: Option<i64>,
    /// 刚打出的牌是否本回合才入手（非调度 / 开局）。未知时省略，Azerite Vein 不得排除。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub played_entered_hand_this_turn: Option<bool>,
    /// 攻击事件：目标当前带圣盾（自动防御矩阵不触发）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_has_divine_shield: Option<bool>,
    /// 攻击事件：攻击者是英雄（误导需要第三方可选目标）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attacker_is_hero: Option<bool>,
    /// `OPP_MINION_DIED`：死亡随从带亡语（救赎 / 轮回可能被亡语召唤抢占场位）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub died_has_deathrattle: Option<bool>,
    /// 当前是动作方回合（绿洲盟军等排除 Hysteria 式敌回合攻击）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_actor_turn: Option<bool>,
    /// 奥秘所有者场上有卡库未确认类型的实体。
    ///
    /// 「恰好 N 个随从」类条件在未知实体存在时不得用下界计数下结论。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_has_unknown_in_play: Option<bool>,
    /// `MINION_DEALT_DAMAGE`：我方随从本次单笔造成的伤害量（`DAMAGE` 标签一次增量）。
    ///
    /// 护甲吸收的部分不产生增量、多段 / 多目标不累加——单笔口径是真实造成量的下界，
    /// 只会低估（漏排除方向安全）。未知时省略，清算不得排除。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minion_damage_dealt: Option<i64>,
}

/// 条件子句。算子作用于奥秘方（`owner`）还是触发动作方（`actor`）由 `side` 决定。
///
/// `side` 存成 `Option<String>` 而不是枚举：TS 里未知字面量既不等于 `'owner'`
/// 也不等于 `'actor'`，各算子对它的处置不同（`boardFree` 判否、`minionsAtLeast` 退回
/// owner 口径），枚举化会抹掉这层差别。
///
/// 拒未知键（IR-A-07）：`"vaule": 3` 这类拼错会让算子缺值而永远判否，装表时就要留痕。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecretConditionClause {
    pub op: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<i64>,
}

impl SecretConditionClause {
    fn side_or_owner(&self) -> &str {
        self.side.as_deref().unwrap_or("owner")
    }
}

/// 一条条件型奥秘的声明式规则。
///
/// 每条是 `{ all: [子句…] }`，子句只有 13 种算子。DSL 表达不了的条件写
/// `{ "impl": "code" }`，由 [`SecretTables::register_secret_code_condition`] 在代码里
/// 补一个兜底判定；没补的按「永不排除」处理。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecretConditionRule {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub all: Option<Vec<SecretConditionClause>>,
    /// DSL 覆盖不了：转交同 id 的代码兜底。
    #[serde(rename = "impl", skip_serializing_if = "Option::is_none")]
    pub impl_kind: Option<String>,
}

/// 代码兜底条件（与 JSON 里的 `impl: "code"` 配对）。
///
/// 用裸函数指针而非 `Box<dyn Fn>`：[`SecretTables`] 要 `Debug` + `Clone`，
/// 且兜底条件都是无捕获的纯判定。
pub type SecretCodeCondition = fn(&SecretTriggerCtx) -> bool;

/// 奥秘助手 UI 用：某候选会被哪类动作检验、是否仅手动、是否条件型。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretTriggerInfo {
    /// 会被哪些我方动作检验（触发表；空 = 不在表内）。
    pub triggers: Vec<SecretTrigger>,
    /// 不在触发表 / 明确永不自动排除：只能手动排除。
    pub manual_only: bool,
    /// 动作发生也未必触发（满场 / 满手 / 出牌数等条件），排除更保守。
    pub conditional: bool,
}

/// [`SecretTables::secret_ids_from_related_cards`] 的入参（`CardsDb` 卡的子集）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelatedCardLite {
    pub id: String,
    pub card_type: Option<String>,
    pub mechanics: Vec<String>,
}

/// 奥秘规则表（`data/rules/secrets.json`）。
#[derive(Debug, Clone, Default)]
pub struct SecretTables {
    triggers: IndexMap<String, Vec<SecretTrigger>>,
    conditions: IndexMap<String, SecretConditionRule>,
    manual_only: IndexSet<String>,
    aliases: IndexMap<String, String>,
    by_trigger: IndexMap<SecretTrigger, Vec<String>>,
    code_conditions: IndexMap<String, SecretCodeCondition>,
    src: String,
    verified: String,
}

const FILE: &str = "secrets.json";
/// 规则文件的 schema 标识。
pub const SCHEMA: &str = "hearthmate.rules.secrets/1";

impl SecretTables {
    /// 从 `data/rules/secrets.json` 装表；读不到按空表降级（`loader` 已留痕）。
    pub(super) fn load(loader: &mut RuleLoader) -> Self {
        let file = loader.load_rule_file(FILE, SCHEMA);
        let raw = file.as_ref();

        // 未知触发名一律丢弃并留痕（IR-A-07：拼错的名字此前静默消失，奥秘少排除也没人知道）；
        // 丢空的条目整条不登记（TS 的 `.filter(list.length > 0)`）。
        let mut triggers: IndexMap<String, Vec<SecretTrigger>> = IndexMap::new();
        let trigger_section = raw.and_then(|v| v.get("triggers"));
        for (id, names) in loader.string_list_record_noted(FILE, "triggers", trigger_section) {
            let mut list: Vec<SecretTrigger> = Vec::new();
            for n in &names {
                match SecretTrigger::from_name(n) {
                    Some(t) => list.push(t),
                    None => loader.note(FILE, format!("奥秘 {id} 的触发名 {n} 未知，已丢弃")),
                }
            }
            if !list.is_empty() {
                triggers.insert(id, list);
            }
        }

        let conditions_section = raw.and_then(|v| v.get("conditions"));
        let manual_section = raw.and_then(|v| v.get("manualOnly"));
        let conditions = load_conditions(loader, conditions_section);
        let manual_only = loader.string_set_noted(FILE, "manualOnly", manual_section);
        let aliases =
            loader.string_record_noted(FILE, "aliases", raw.and_then(|v| v.get("aliases")));

        // 条件 / 仅手动两段是挡住自动排除的闸（IR2-I2-07）：段形态写错（`conditions` 不是对象、
        // `manualOnly` 不是字符串数组或混进了非字符串项）时读出来的只是半份闸——45 + 5 张奥秘会
        // 变成「无条件可排除」（fail-open）。整份触发表按空表降级（一律不自动排除）并留痕。
        if !gate_sections_well_formed(conditions_section, manual_section) {
            loader.note(
                FILE,
                "conditions / manualOnly 段形态非法：整份 triggers 按空表降级（奥秘一律不自动排除）",
            );
            triggers.clear();
        }

        // 触发 → 候选奥秘 id 的倒排索引（装表时建一次，不再每次触发重建 70 项表；C-15）。
        let mut by_trigger: IndexMap<SecretTrigger, Vec<String>> = IndexMap::new();
        for (id, list) in &triggers {
            for t in list {
                by_trigger.entry(*t).or_default().push(id.clone());
            }
        }

        let (src, verified) = super::data::src_and_verified(raw);
        Self {
            triggers,
            conditions,
            manual_only,
            aliases,
            by_trigger,
            code_conditions: IndexMap::new(),
            src: src.unwrap_or_else(|| "HSJSON enUS cards.json".to_owned()),
            verified: verified.unwrap_or_else(|| "2026-09-09".to_owned()),
        }
    }

    /// 奥秘触发表：基础 id → 会检验它的我方动作。
    #[must_use]
    pub fn triggers(&self) -> &IndexMap<String, Vec<SecretTrigger>> {
        &self.triggers
    }

    /// 条件型奥秘的 DSL 规则表。
    #[must_use]
    pub fn conditions(&self) -> &IndexMap<String, SecretConditionRule> {
        &self.conditions
    }

    /// 永不自动排除的奥秘（条件在日志里不可知或口径未实证）。
    ///
    /// 这是唯一一份「仅手动」表达：条件表里的常量 false 条件由此派生（C-07），
    /// 只加集合不会漏条件，只加条件不会漏 UI 标记。
    #[must_use]
    pub fn manual_only_ids(&self) -> &IndexSet<String> {
        &self.manual_only
    }

    /// 核心系列 / 复刻卡的 id 别名（如 Caverns of Time 狙击复刻 `WON_018` → `EX1_609`）。
    #[must_use]
    pub fn aliases(&self) -> &IndexMap<String, String> {
        &self.aliases
    }

    /// 登记一条代码兜底条件（与 JSON 里的 `impl: "code"` 配对）。
    ///
    /// 目前表内无 `impl: "code"` 条目——现有条件都能用 13 个算子表达；保留入口是为了
    /// 新卡不必先扩 DSL。
    pub fn register_secret_code_condition(&mut self, card_id: &str, f: SecretCodeCondition) {
        self.code_conditions.insert(card_id.to_owned(), f);
    }

    /// 核心系列 / 复刻卡归一化到基础 id（触发表按基础 id 索引）。
    #[must_use]
    pub fn normalize_secret_id(&self, card_id: &str) -> String {
        let base = strip_set_prefix(card_id);
        self.aliases
            .get(base)
            .cloned()
            .unwrap_or_else(|| base.to_owned())
    }

    /// 把一条 DSL 规则编译成判定函数（TS `compileSecretCondition`）。
    ///
    /// `impl: "code"` 走注册表（未登记恒 false）；空规则视为表脏，按永不排除处理。
    pub fn compile_secret_condition<'a>(
        &'a self,
        card_id: &str,
        rule: &'a SecretConditionRule,
    ) -> impl Fn(&SecretTriggerCtx) -> bool + 'a {
        let code = (rule.impl_kind.as_deref() == Some("code"))
            .then(|| self.code_conditions.get(card_id).copied());
        move |ctx| match code {
            Some(Some(f)) => f(ctx),
            Some(None) => false,
            None => {
                let clauses: Vec<&SecretConditionClause> = rule
                    .all
                    .as_deref()
                    .unwrap_or_default()
                    .iter()
                    .filter(|c| !c.op.is_empty())
                    .collect();
                // 空规则等于「无条件」，但那应该写成不登记这条；出现即视为表脏。
                !clauses.is_empty() && clauses.iter().all(|c| eval_secret_clause(c, ctx))
            }
        }
    }

    /// 该 id 是否登记了条件（含仅手动派生的常量 false）。
    #[must_use]
    pub fn has_secret_trigger_condition(&self, normalized_id: &str) -> bool {
        self.manual_only.contains(normalized_id) || self.conditions.contains_key(normalized_id)
    }

    /// 求值该 id 的条件；没有条件时返回 `true`（= 不受条件限制）。
    ///
    /// 对应 TS 的 `SECRET_TRIGGER_CONDITIONS`（`{...CONDITIONAL_SECRETS,
    /// ...manualOnly→NEVER}`）：仅手动表压过条件表，故先查仅手动。
    #[must_use]
    pub fn eval_secret_trigger_condition(
        &self,
        normalized_id: &str,
        ctx: &SecretTriggerCtx,
    ) -> bool {
        if self.manual_only.contains(normalized_id) {
            return false;
        }
        match self.conditions.get(normalized_id) {
            Some(rule) => self.compile_secret_condition(normalized_id, rule)(ctx),
            None => true,
        }
    }

    /// 奥秘助手 UI 用：某候选会被哪类动作检验、是否仅手动、是否条件型。
    #[must_use]
    pub fn secret_trigger_info(&self, card_id: &str) -> SecretTriggerInfo {
        let nid = self.normalize_secret_id(card_id);
        let triggers = self.triggers.get(&nid).cloned().unwrap_or_default();
        let manual_only = triggers.is_empty() || self.manual_only.contains(&nid);
        let conditional = !manual_only && self.has_secret_trigger_condition(&nid);
        SecretTriggerInfo {
            triggers,
            manual_only,
            conditional,
        }
    }

    /// 返回该动作可排除的奥秘列表。
    ///
    /// 条件型奥秘仅在 `ctx` 能确认条件满足时列入；不传 `ctx`（或字段缺失）时一律保留。
    #[must_use]
    pub fn secrets_eliminated_by(
        &self,
        trigger: SecretTrigger,
        ctx: Option<&SecretTriggerCtx>,
    ) -> Vec<String> {
        let empty = SecretTriggerCtx::default();
        let c = ctx.unwrap_or(&empty);
        let mut out = Vec::new();
        for id in self
            .by_trigger
            .get(&trigger)
            .map(Vec::as_slice)
            .unwrap_or(&[])
        {
            if !self.eval_secret_trigger_condition(id, c) {
                continue;
            }
            out.push(id.clone());
        }
        out
    }

    /// 创建者 RELATED 全是奥秘时，返回归一化 id；混有非奥秘或空池则不下结论。
    #[must_use]
    pub fn secret_ids_from_related_cards(
        &self,
        related: &[RelatedCardLite],
    ) -> Option<Vec<String>> {
        if related.is_empty() {
            return None;
        }
        let mut ids: Vec<String> = Vec::new();
        let mut seen: IndexSet<String> = IndexSet::new();
        for c in related {
            if c.id.is_empty() {
                continue;
            }
            if c.card_type.as_deref() == Some("ENCHANTMENT") {
                continue;
            }
            let is_secret = c.card_type.as_deref() == Some("SPELL")
                && c.mechanics.iter().any(|m| m == "SECRET");
            if !is_secret {
                return None;
            }
            let nid = self.normalize_secret_id(&c.id);
            if nid.is_empty() || seen.contains(&nid) {
                continue;
            }
            seen.insert(nid.clone());
            ids.push(nid);
        }
        (!ids.is_empty()).then_some(ids)
    }

    /// 在职业池上把「来源不可能」的奥秘标成排除。
    ///
    /// 允许集与职业池无交集时整表放弃（fail-close，不把候选洗空）。
    #[must_use]
    pub fn secret_source_eliminations(
        &self,
        pool_ids: &[String],
        allowed: Option<&[String]>,
    ) -> Vec<String> {
        let Some(allowed) = allowed.filter(|a| !a.is_empty()) else {
            return Vec::new();
        };
        if pool_ids.is_empty() {
            return Vec::new();
        }
        let allow: IndexSet<String> = allowed
            .iter()
            .map(|id| self.normalize_secret_id(id))
            .collect();
        let mut out = Vec::new();
        for id in pool_ids {
            let nid = self.normalize_secret_id(id);
            if !allow.contains(&nid) {
                out.push(nid);
            }
        }
        if out.len() == pool_ids.len() {
            return Vec::new();
        }
        out
    }

    /// 规则表登记（C-12）：触发表内全是奥秘法术。
    pub(super) fn rule_tables(
        &self,
        game_build: &str,
    ) -> Vec<Result<RuleTable, super::meta::RuleMetaError>> {
        vec![rule_table(
            "SECRET_TRIGGERS",
            &self.src,
            &self.verified,
            self.triggers.keys().cloned(),
            Some(RuleExpect {
                types: Some(vec!["SPELL".to_owned()]),
                mechanic: Some("SECRET".to_owned()),
                ..RuleExpect::default()
            }),
            None,
            game_build,
        )]
    }
}

/// 装 `conditions` 段（IR-A-07）。
///
/// * 算子 / `side` / `impl` 不认识：照常登记（求值时整条判否 = 永不排除），但留痕；
/// * 条目结构非法（值不是对象、字段类型错、键名拼错）：**不能丢条目**——丢了等于「无条件」，
///   该奥秘会被每一次触发动作排除（fail-open）。改登记一条空规则（求值恒 false = 永不自动排除）
///   并留痕。
fn load_conditions(
    loader: &mut RuleLoader,
    section: Option<&Value>,
) -> IndexMap<String, SecretConditionRule> {
    let mut out = IndexMap::new();
    let Some(map) = loader.object_section(FILE, "conditions", section) else {
        return out;
    };
    for (id, value) in map {
        let rule = match serde_json::from_value::<SecretConditionRule>(value.clone()) {
            Ok(rule) => rule,
            Err(err) => {
                loader.note(
                    FILE,
                    format!("条件 {id} 结构非法（{err}），按永不自动排除登记"),
                );
                out.insert(id.clone(), SecretConditionRule::default());
                continue;
            }
        };
        for clause in rule.all.as_deref().unwrap_or_default() {
            if !SECRET_DSL_OPS.contains(&clause.op.as_str()) {
                loader.note(
                    FILE,
                    format!("条件 {id} 的算子 {} 未知（该奥秘永不自动排除）", clause.op),
                );
            }
            if let Some(side) = clause.side.as_deref() {
                if side != "owner" && side != "actor" {
                    loader.note(FILE, format!("条件 {id} 的 side {side} 未知"));
                }
            }
        }
        if let Some(kind) = rule.impl_kind.as_deref() {
            if kind != "code" {
                loader.note(
                    FILE,
                    format!("条件 {id} 的 impl {kind} 未知（该奥秘永不自动排除）"),
                );
            }
        }
        out.insert(id.clone(), rule);
    }
    out
}

/// `conditions` / `manualOnly` 两段的形态是否合法（IR2-I2-07）：缺席算合法（空表），存在则
/// `conditions` 必须是对象、`manualOnly` 必须是全由字符串组成的数组。
fn gate_sections_well_formed(conditions: Option<&Value>, manual_only: Option<&Value>) -> bool {
    let conditions_ok = conditions.is_none_or(Value::is_object);
    let manual_ok = manual_only.is_none_or(|v| {
        v.as_array()
            .is_some_and(|list| list.iter().all(Value::is_string))
    });
    conditions_ok && manual_ok
}

/// 奥秘方场上有空位（召唤类触发前提）：优先占格口径（随从 + 地标），缺省回退随从数。
fn owner_board_free(c: &SecretTriggerCtx) -> bool {
    let n = c.owner_board_occupancy.or(c.owner_minions_in_play);
    n.is_some_and(|n| n < 7)
}

fn minions_of(c: &SecretTriggerCtx, side: &str) -> Option<i64> {
    if side == "actor" {
        c.actor_minions_in_play
    } else {
        c.owner_minions_in_play
    }
}

/// 单条子句求值；所需 ctx 字段缺省一律 `false`（= 无法确认 = 不排除）。
///
/// 13 个算子与 TS `evalSecretClause` 的 `switch` 一一对应；未知算子整条判否，
/// 绝不当成「条件已满足」。
#[must_use]
pub fn eval_secret_clause(clause: &SecretConditionClause, c: &SecretTriggerCtx) -> bool {
    let side = clause.side_or_owner();
    let value = clause.value;
    match clause.op.as_str() {
        "boardFree" => side == "owner" && owner_board_free(c),
        "handLt" => {
            let size = if side == "owner" {
                c.owner_hand_size
            } else {
                None
            };
            matches!((value, size), (Some(v), Some(s)) if s < v)
        }
        "minionsAtLeast" => {
            let n = minions_of(c, side);
            matches!((value, n), (Some(v), Some(n)) if n >= v)
        }
        "minionsExactly" => {
            let n = minions_of(c, side);
            matches!((value, n), (Some(v), Some(n)) if n == v)
        }
        "boardFullyKnown" => side == "owner" && c.owner_has_unknown_in_play != Some(true),
        "actorPlayedAtLeast" => {
            matches!((value, c.actor_cards_played_this_turn), (Some(v), Some(n)) if n >= v)
        }
        "actorDrawnAtLeast" => {
            matches!((value, c.actor_cards_drawn_this_turn), (Some(v), Some(n)) if n >= v)
        }
        "attackerIsMinion" => c.attacker_is_hero == Some(false),
        "targetNoDivineShield" => c.target_has_divine_shield == Some(false),
        "diedNoDeathrattle" => c.died_has_deathrattle == Some(false),
        "actorTurn" => c.is_actor_turn == Some(true),
        "playedEnteredHandThisTurn" => c.played_entered_hand_this_turn == Some(true),
        "minionDamageAtLeast" => {
            matches!((value, c.minion_damage_dealt), (Some(v), Some(n)) if n >= v)
        }
        // 不认识的算子：整条判否，绝不当成「条件已满足」。
        _ => false,
    }
}

/// DSL 里出现过的 13 个算子名（供自检与文档；未知算子照旧判否）。
pub const SECRET_DSL_OPS: [&str; 13] = [
    "boardFree",
    "handLt",
    "minionsAtLeast",
    "minionsExactly",
    "boardFullyKnown",
    "actorPlayedAtLeast",
    "actorDrawnAtLeast",
    "attackerIsMinion",
    "targetNoDivineShield",
    "diedNoDeathrattle",
    "actorTurn",
    "playedEnteredHandThisTurn",
    "minionDamageAtLeast",
];

#[cfg(test)]
mod tests {
    use super::{
        eval_secret_clause, SecretConditionClause, SecretTrigger, SecretTriggerCtx, SECRET_DSL_OPS,
        SECRET_TRIGGERS_ALL,
    };

    fn clause(op: &str, side: Option<&str>, value: Option<i64>) -> SecretConditionClause {
        SecretConditionClause {
            op: op.to_owned(),
            side: side.map(str::to_owned),
            value,
        }
    }

    #[test]
    fn trigger_names_round_trip() {
        for t in SECRET_TRIGGERS_ALL {
            assert_eq!(SecretTrigger::from_name(t.as_str()), Some(t));
        }
        assert_eq!(SecretTrigger::from_name("NOPE"), None);
    }

    #[test]
    fn missing_ctx_fields_are_never_satisfied() {
        let empty = SecretTriggerCtx::default();
        for op in SECRET_DSL_OPS {
            // boardFullyKnown 是唯一的例外：TS 写的是 `ownerHasUnknownInPlay !== true`，
            // 字段缺省即视为「没有未知实体」。它从不单独成条，总与计数类子句并列，
            // 那些子句在空 ctx 上判否，整条仍然不排除。
            if op == "boardFullyKnown" {
                continue;
            }
            assert!(
                !eval_secret_clause(&clause(op, None, Some(1)), &empty),
                "{op} 在空 ctx 上不得判真"
            );
        }
        assert!(!eval_secret_clause(
            &clause("unknownOp", None, None),
            &empty
        ));
    }

    #[test]
    fn board_free_prefers_occupancy_and_rejects_unknown_side() {
        let ctx = SecretTriggerCtx {
            owner_minions_in_play: Some(5),
            owner_board_occupancy: Some(7),
            ..SecretTriggerCtx::default()
        };
        assert!(!eval_secret_clause(
            &clause("boardFree", Some("owner"), None),
            &ctx
        ));
        // side 是未知字面量时 boardFree 判否（既不是 owner 也不走 actor 口径）。
        assert!(!eval_secret_clause(
            &clause("boardFree", Some("x"), None),
            &ctx
        ));
        let ctx = SecretTriggerCtx {
            owner_minions_in_play: Some(3),
            ..SecretTriggerCtx::default()
        };
        assert!(eval_secret_clause(&clause("boardFree", None, None), &ctx));
    }

    #[test]
    fn actor_side_reads_actor_fields() {
        let ctx = SecretTriggerCtx {
            owner_minions_in_play: Some(0),
            actor_minions_in_play: Some(4),
            ..SecretTriggerCtx::default()
        };
        assert!(eval_secret_clause(
            &clause("minionsAtLeast", Some("actor"), Some(4)),
            &ctx
        ));
        assert!(!eval_secret_clause(
            &clause("minionsAtLeast", Some("owner"), Some(4)),
            &ctx
        ));
        assert!(eval_secret_clause(
            &clause("minionsExactly", Some("actor"), Some(4)),
            &ctx
        ));
    }

    #[test]
    fn board_fully_known_only_when_not_unknown() {
        let mut ctx = SecretTriggerCtx::default();
        // ownerHasUnknownInPlay 缺省时 TS 也判真（`!== true`）。
        assert!(eval_secret_clause(
            &clause("boardFullyKnown", None, None),
            &ctx
        ));
        ctx.owner_has_unknown_in_play = Some(true);
        assert!(!eval_secret_clause(
            &clause("boardFullyKnown", None, None),
            &ctx
        ));
        ctx.owner_has_unknown_in_play = Some(false);
        assert!(eval_secret_clause(
            &clause("boardFullyKnown", None, None),
            &ctx
        ));
    }
}
