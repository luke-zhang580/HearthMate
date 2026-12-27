//! 奥秘助手的触发规则表与条件 DSL。
//!
//! 记录「我做了某动作而奥秘没有触发」时可以排除的奥秘。key 为基础 cardId
//!（`CORE_` / `VAN_` 前缀在匹配时会被归一化）。不在表里的奥秘不会被自动排除
//!（仍会显示在候选列表中，可手动排除），因此新卡 / 条件复杂的奥秘缺失时不会产生误判。
//!
//! # 奥秘助手点名的卡（此前写死在 `tracker/secrets.rs`）
//!
//! * `facelessEnigma`：「看 2 个随机奥秘，选一个为自己施放，另一个为对手施放」的牌（无面谜团
//!   `TIME_860`），值是 dbfId——日志只给 `CREATOR_DBID` 时按数值命中（与 `deckModel.json` 的
//!   `sideboards.dbfId` 同口径）。
//! * `pastSecretEnchantments`：过去来源奥秘身上的附魔 → 真正的来源卡（`NX2_001e` → `NX2_001`）：
//!   候选池要按来源卡的 `genPool` 过去池算，日志里的 CREATOR 却指向附魔。
//!
//! # 伤害维度评估后仍维持「不自动排除」的奥秘（2026-08 逐条复核，宁可漏排除）
//!
//! * **寒冰屏障 Ice Block（EX1_295）**：「宣告致死伤害而奥秘未触发」的三个分支里，
//!   a) 英雄真死 → 对局结束、排除无意义；b) 寒冰屏障真在场 → 必然触发揭示，
//!   现有「触发揭示作废整批排除」已覆盖；c) 英雄存活且无揭示 → 只可能是免疫 /
//!   伤害被改写 / 多段结算错位，恰好全是必须防御「不排除」的歧义场景。
//!   收益为零、误排除风险为正，故不解析 `PREDAMAGE`、不做寒冰屏障排除（仅手动）。

use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::card_id::strip_set_prefix;

use super::data::RuleLoader;
#[cfg(any(test, feature = "test-support"))]
use super::data::TableSource;
#[cfg(any(test, feature = "test-support"))]
use super::meta::{rule_table, RuleExpect, RuleTable};

/// 由同一张变体表生成枚举（serde 名即表里的名字）、全集常量与 `as_str` / `from_name`，
/// 加一项只在调用处加一行。
macro_rules! dsl_names {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $($(#[$variant_meta:meta])* $variant:ident = $wire:literal,)+
        }
        $(#[$all_meta:meta])*
        pub const $all:ident;
    ) => {
        $(#[$meta])*
        pub enum $name {
            $($(#[$variant_meta])* #[serde(rename = $wire)] $variant,)+
        }

        $(#[$all_meta])*
        pub const $all: [$name; [$($wire),+].len()] = [$($name::$variant),+];

        impl $name {
            /// 规则 JSON 里的名字。
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $wire,)+
                }
            }

            /// 反查；未知名字返回 `None`。
            #[must_use]
            pub fn from_name(name: &str) -> Option<Self> {
                $all.into_iter().find(|v| v.as_str() == name)
            }
        }
    };
}

dsl_names! {
    /// 会检验奥秘的我方动作。
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
    pub enum SecretTrigger {
        /// 我方打出随从。
        MinionPlayed = "MINION_PLAYED",
        /// 我方使用法术。
        SpellPlayed = "SPELL_PLAYED",
        /// 我方打出武器。
        WeaponPlayed = "WEAPON_PLAYED",
        /// 我方攻击对方英雄（任意单位）。
        AttackHero = "ATTACK_HERO",
        /// 我方随从攻击对方英雄。
        AttackHeroByMinion = "ATTACK_HERO_BY_MINION",
        /// 我方攻击对方随从。
        AttackMinion = "ATTACK_MINION",
        /// 我方随从发起攻击（任意目标）。
        AttackByMinion = "ATTACK_BY_MINION",
        /// 我方发起任意攻击。
        AttackAny = "ATTACK_ANY",
        /// 对方随从死亡。
        OppMinionDied = "OPP_MINION_DIED",
        /// 我方回合结束。
        EndMyTurn = "END_MY_TURN",
        /// 我方结束回合时已确认没有剩余法力。
        EndMyTurnWithoutMana = "END_MY_TURN_WITHOUT_MANA",
        /// 我方用一次实际支付花完剩余法力。
        ManaExhausted = "MANA_EXHAUSTED",
        /// 我方从牌库抽牌（Shenanigans 第二张）。
        CardDrawn = "CARD_DRAWN",
        /// 我方打出任意牌（Azerite Vein：本回合入手）。
        CardPlayed = "CARD_PLAYED",
        /// 我方实际打出的牌推进本回合的成功出牌数。
        CardPlayCount = "CARD_PLAY_COUNT",
        /// 我方随从单次造成伤害（powerLog damage 事件；清算 CS3_016 用）。
        MinionDealtDamage = "MINION_DEALT_DAMAGE",
        /// 我方回合对手当前英雄实际受到伤害。
        OwnerHeroDamaged = "OWNER_HERO_DAMAGED",
        /// 奥秘方回合开始：正常交接到对手、对手的额外回合开始；我方额外回合不算（「当你的回合开始时」类）。
        OwnerTurnStart = "OWNER_TURN_START",
        /// 我方使用英雄技能（同实体效果和玩家次数对应；毒镖陷阱用）。
        HeroPowerUsed = "HERO_POWER_USED",
        /// 我方法术以随从为目标（PLAY 封口、未被反制才落账；扰咒术用）。
        SpellTargetsMinion = "SPELL_TARGETS_MINION",
    }
    /// 全部触发；触发表里不认识的名字装表时丢弃并留痕（表脏了就少排除几张，绝不按不认识的名字误排除）。
    pub const SECRET_TRIGGERS_ALL;
}

dsl_names! {
    /// 条件子句的算子；各自的判定见 [`eval_secret_clause`]。
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    pub enum SecretConditionOp {
        BoardFree = "boardFree",
        HandLt = "handLt",
        HandFree = "handFree",
        MinionsAtLeast = "minionsAtLeast",
        MinionsExactly = "minionsExactly",
        BoardFullyKnown = "boardFullyKnown",
        ActorPlayedAtLeast = "actorPlayedAtLeast",
        ActorDrawnAtLeast = "actorDrawnAtLeast",
        AttackerIsMinion = "attackerIsMinion",
        HasRedirectTarget = "hasRedirectTarget",
        TargetNoDivineShield = "targetNoDivineShield",
        DiedNoDeathrattle = "diedNoDeathrattle",
        OwnerDeathSurvivor = "ownerDeathSurvivor",
        DiedTurnAfterHandPlay = "diedTurnAfterHandPlay",
        ActorTurn = "actorTurn",
        PlayedEnteredHandThisTurn = "playedEnteredHandThisTurn",
        MinionDamageAtLeast = "minionDamageAtLeast",
        OwnerHeroUndamagedThisTurn = "ownerHeroUndamagedThisTurn",
        PlayedMinionNotImmune = "playedMinionNotImmune",
    }
    /// 全部算子；条件里写了别的名字，装表时整条按结构非法处理。
    pub const SECRET_CONDITION_OPS;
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
    /// 奥秘所有者公开的当前手牌上限。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_hand_limit: Option<i64>,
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
    /// 攻击事件：攻击者是英雄。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attacker_is_hero: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_redirect_target: Option<bool>,
    /// `OPP_MINION_DIED`：死亡随从带亡语（救赎 / 轮回可能被亡语召唤抢占场位）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub died_has_deathrattle: Option<bool>,
    /// Entity observed alive on the secret owner's board when its other minion died.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_death_survivor: Option<i64>,
    /// The minion was played from hand and died on the immediately following player-turn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub died_turn_after_hand_play: Option<bool>,
    /// 当前是动作方回合（绿洲盟军等排除 Hysteria 式敌回合攻击）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_actor_turn: Option<bool>,
    /// 奥秘所有者场上有卡库未确认类型的实体。
    ///
    /// 「恰好 N 个随从」类条件在未知实体存在时不得用下界计数下结论。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_has_unknown_in_play: Option<bool>,
    /// `MINION_DEALT_DAMAGE`：我方随从本次单笔打掉的生命值（`Meta=DAMAGE`；打在英雄身上扣掉护甲吸收的量，
    /// 与 HDT 一致，吸收量未知时省略）。
    ///
    /// 多段 / 多目标不累加——单笔口径只会低估（漏排除方向安全）。未知时省略，清算不得排除。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minion_damage_dealt: Option<i64>,
    /// 奥秘方英雄在我方本回合是否受过伤（生命值伤害与护甲下降都算；非公平游戏用）。
    ///
    /// 只在我方回合从交接起完整观测时给；额外回合边界、重连、中途接入时省略，非公平游戏不得排除。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_hero_damaged_this_turn: Option<bool>,
    /// `MINION_PLAYED`：刚打出的随从入场时是否带免疫（`IMMUNE=1`，绑票 `REV_828` 不会对其触发）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub played_minion_immune: Option<bool>,
}

impl SecretTriggerCtx {
    /// 叠加 tracker 采集的补充事实：`extra` 为 `Some` 的字段覆盖基底，`None` 保留基底。
    #[must_use]
    pub fn overlay(self, extra: &SecretTriggerCtx) -> Self {
        Self {
            owner_minions_in_play: extra.owner_minions_in_play.or(self.owner_minions_in_play),
            owner_board_occupancy: extra.owner_board_occupancy.or(self.owner_board_occupancy),
            actor_minions_in_play: extra.actor_minions_in_play.or(self.actor_minions_in_play),
            owner_hand_size: extra.owner_hand_size.or(self.owner_hand_size),
            owner_hand_limit: extra.owner_hand_limit.or(self.owner_hand_limit),
            actor_cards_played_this_turn: extra
                .actor_cards_played_this_turn
                .or(self.actor_cards_played_this_turn),
            actor_cards_drawn_this_turn: extra
                .actor_cards_drawn_this_turn
                .or(self.actor_cards_drawn_this_turn),
            played_entered_hand_this_turn: extra
                .played_entered_hand_this_turn
                .or(self.played_entered_hand_this_turn),
            target_has_divine_shield: extra
                .target_has_divine_shield
                .or(self.target_has_divine_shield),
            attacker_is_hero: extra.attacker_is_hero.or(self.attacker_is_hero),
            has_redirect_target: extra.has_redirect_target.or(self.has_redirect_target),
            died_has_deathrattle: extra.died_has_deathrattle.or(self.died_has_deathrattle),
            owner_death_survivor: extra.owner_death_survivor.or(self.owner_death_survivor),
            died_turn_after_hand_play: extra
                .died_turn_after_hand_play
                .or(self.died_turn_after_hand_play),
            is_actor_turn: extra.is_actor_turn.or(self.is_actor_turn),
            owner_has_unknown_in_play: extra
                .owner_has_unknown_in_play
                .or(self.owner_has_unknown_in_play),
            minion_damage_dealt: extra.minion_damage_dealt.or(self.minion_damage_dealt),
            owner_hero_damaged_this_turn: extra
                .owner_hero_damaged_this_turn
                .or(self.owner_hero_damaged_this_turn),
            played_minion_immune: extra.played_minion_immune.or(self.played_minion_immune),
        }
    }
}

/// 子句的算子作用于哪一方。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SecretSide {
    /// 奥秘方（对手）。
    Owner,
    /// 触发动作方（我方）。
    Actor,
}

/// 条件子句。`side` 缺省为奥秘方；仍存成 `Option`：写明的 `"owner"` 与缺省要各自原样写回
///（金标逐条对拍规则本身）。
///
/// 拒未知键：`"vaule": 3` 这类拼错会让算子缺值而永远判否，装表时就要留痕。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecretConditionClause {
    pub op: SecretConditionOp,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<SecretSide>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<i64>,
}

/// 一条条件型奥秘的声明式规则：`{ all: [子句…] }`，子句全部成立才可排除；没有子句时永不自动排除。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecretConditionRule {
    pub all: Vec<SecretConditionClause>,
}

/// 奥秘助手 UI 用：某候选会被哪类动作检验、是否仅手动、是否条件型。
///
/// `Default` 是「没有任何信息」（不在表内也不标仅手动），空规则表（tracker 的 `NoRules`）用它。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    /// 无面谜团一类「选一个给自己、另一个给对手」的牌（基础 id → dbfId）。
    faceless_enigma: IndexMap<String, i64>,
    fixed_creator_secrets: IndexMap<String, Vec<String>>,
    /// 过去来源奥秘的附魔（基础 id）→ 来源卡（基础 id）。
    past_secret_enchantments: IndexMap<String, String>,
    /// 打出随从在其战吼块内自亡后不再触发的奥秘（如镜像实体 `EX1_294`）。
    require_played_minion_alive: IndexSet<String>,
    /// 登记头；文件没装上时为 `None`：表不登记。
    #[cfg(any(test, feature = "test-support"))]
    source: Option<TableSource>,
}

pub(super) const FILE: &str = "secrets.json";
/// 规则文件的 schema 标识。
pub const SCHEMA: &str = "hearthmate.rules.secrets/1";

impl SecretTables {
    /// 从 `data/rules/secrets.json` 装表；读不到按空表降级（`loader` 已留痕）。
    pub(super) fn load(loader: &mut RuleLoader) -> Self {
        let file = loader.load_rule_file(FILE, SCHEMA);
        let raw = file.as_ref();

        // 未知触发名一律丢弃并留痕（拼错的名字此前静默消失，奥秘少排除也没人知道）；
        // 空列表对应的条目不登记。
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
        let fixed_creator_secrets = loader
            .string_list_record_noted(
                FILE,
                "fixedCreatorSecrets",
                raw.and_then(|v| v.get("fixedCreatorSecrets")),
            )
            .into_iter()
            .filter(|(_, secrets)| !secrets.is_empty())
            .collect();
        // dbfId 须为正整数（与 oracles 的 `heldCap` 同口径）；非法条目丢弃并留痕
        let mut faceless_enigma: IndexMap<String, i64> = IndexMap::new();
        if let Some(map) = loader.object_section(
            FILE,
            "facelessEnigma",
            raw.and_then(|v| v.get("facelessEnigma")),
        ) {
            for (id, value) in map {
                match value.as_i64().filter(|n| *n > 0) {
                    Some(dbf) => {
                        faceless_enigma.insert(strip_set_prefix(id).to_owned(), dbf);
                    }
                    None => loader.note(
                        FILE,
                        format!("facelessEnigma {id} 的 dbfId 须为正整数（{value}），已丢弃"),
                    ),
                }
            }
        }
        let past_secret_enchantments: IndexMap<String, String> = loader
            .string_record_noted(
                FILE,
                "pastSecretEnchantments",
                raw.and_then(|v| v.get("pastSecretEnchantments")),
            )
            .into_iter()
            .map(|(k, v)| {
                (
                    strip_set_prefix(&k).to_owned(),
                    strip_set_prefix(&v).to_owned(),
                )
            })
            .collect();

        let require_played_minion_alive = raw
            .and_then(|v| v.get("requirePlayedMinionAlive"))
            .map(|sec| loader.string_set_noted(FILE, "requirePlayedMinionAlive", Some(sec)))
            .unwrap_or_default();

        // 条件 / 仅手动两段是挡住自动排除的闸：段形态写错（`conditions` 不是对象、
        // `manualOnly` 不是字符串数组或混进了非字符串项）时读出来的只是半份闸——45 + 5 张奥秘会
        // 变成「无条件可排除」（fail-open）。整份触发表按空表降级（一律不自动排除）并留痕。
        if !gate_sections_well_formed(conditions_section, manual_section) {
            loader.note(
                FILE,
                "conditions / manualOnly 段形态非法：整份 triggers 按空表降级（奥秘一律不自动排除）",
            );
            triggers.clear();
        }

        // 触发 → 候选奥秘 id 的倒排索引（装表时建一次，不再每次触发重建 70 项表）。
        let mut by_trigger: IndexMap<SecretTrigger, Vec<String>> = IndexMap::new();
        for (id, list) in &triggers {
            for t in list {
                by_trigger.entry(*t).or_default().push(id.clone());
            }
        }

        if let Some(doc) = raw {
            loader.verified_noted(FILE, None, Some(doc));
        }
        Self {
            triggers,
            conditions,
            manual_only,
            aliases,
            by_trigger,
            faceless_enigma,
            fixed_creator_secrets,
            past_secret_enchantments,
            require_played_minion_alive,
            #[cfg(any(test, feature = "test-support"))]
            source: raw.map(|doc| TableSource::of(doc, Some(doc))),
        }
    }

    /// Fixed secret subset of an effect that also produces other kinds of cards.
    pub(super) fn fixed_creator_secrets(&self, card_id: &str) -> Option<&[String]> {
        self.fixed_creator_secrets
            .get(strip_set_prefix(card_id))
            .map(Vec::as_slice)
    }

    /// 无面谜团一类的牌（基础 id → dbfId）。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn faceless_enigma(&self) -> &IndexMap<String, i64> {
        &self.faceless_enigma
    }

    /// 过去来源奥秘的附魔 → 来源卡。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn past_secret_enchantments(&self) -> &IndexMap<String, String> {
        &self.past_secret_enchantments
    }

    /// 这张来源卡是不是无面谜团一类（「选一个给自己、另一个给对手」）：先按卡牌 id（去系列前缀），
    /// 日志只给 `CREATOR_DBID` 时再按 dbfId。两项都缺 / 都不命中返回 `false`。
    #[must_use]
    pub fn is_faceless_enigma(&self, card_id: Option<&str>, dbf_id: Option<i64>) -> bool {
        card_id
            .filter(|id| !id.is_empty())
            .is_some_and(|id| self.faceless_enigma.contains_key(strip_set_prefix(id)))
            || dbf_id.is_some_and(|dbf| self.faceless_enigma.values().any(|d| *d == dbf))
    }

    /// 过去来源奥秘身上的附魔（CREATOR 指向它）→ 真正的来源卡；不是登记过的附魔返回 `None`。
    #[must_use]
    pub fn past_secret_source(&self, creator_card_id: &str) -> Option<&str> {
        self.past_secret_enchantments
            .get(strip_set_prefix(creator_card_id))
            .map(String::as_str)
    }

    /// 奥秘触发表：基础 id → 会检验它的我方动作。
    #[must_use]
    pub fn triggers(&self) -> &IndexMap<String, Vec<SecretTrigger>> {
        &self.triggers
    }

    /// 条件型奥秘的 DSL 规则表。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn conditions(&self) -> &IndexMap<String, SecretConditionRule> {
        &self.conditions
    }

    /// 永不自动排除的奥秘（条件在日志里不可知或口径未实证）。
    ///
    /// 这是唯一一份「仅手动」表达：条件表里的常量 false 条件由此派生，
    /// 只加集合不会漏条件，只加条件不会漏 UI 标记。生产路径经 [`SecretTables::secret_trigger_info`] /
    /// [`SecretTables::eval_secret_trigger_condition`] 查它，整表只给金标对拍与规则表校验读。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn manual_only_ids(&self) -> &IndexSet<String> {
        &self.manual_only
    }

    /// 核心系列 / 复刻卡的 id 别名（如 Caverns of Time 狙击复刻 `WON_018` → `EX1_609`）。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn aliases(&self) -> &IndexMap<String, String> {
        &self.aliases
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

    /// 将一条 DSL 规则转成判定函数；结构非法的条目已在装表时丢弃并留痕。
    ///
    /// 空规则不自动排除。判定时直接遍历子句，不创建临时列表。
    pub fn compile_secret_condition<'a>(
        &'a self,
        rule: &'a SecretConditionRule,
    ) -> impl Fn(&SecretTriggerCtx) -> bool + 'a {
        let clauses = rule.all.as_slice();
        move |ctx| !clauses.is_empty() && clauses.iter().all(|c| eval_secret_clause(c, ctx))
    }

    /// 该 id 是否登记了条件（含仅手动派生的常量 false）。
    #[must_use]
    pub fn has_secret_trigger_condition(&self, normalized_id: &str) -> bool {
        self.manual_only.contains(normalized_id) || self.conditions.contains_key(normalized_id)
    }

    /// 求值该 id 的条件；没有条件时返回 `true`（= 不受条件限制）。
    ///
    /// 仅手动表优先于条件表，命中时直接返回 `false`。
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
            Some(rule) => self.compile_secret_condition(rule)(ctx),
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

    /// 打出随从在其战吼块内阵亡后不再触发该奥秘（如镜像实体 `EX1_294`）。
    #[must_use]
    pub fn secret_requires_played_minion_alive(&self, normalized_id: &str) -> bool {
        self.require_played_minion_alive
            .contains(&self.normalize_secret_id(normalized_id))
    }

    /// 规则表登记：触发表内全是奥秘法术。
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn rule_tables(&self) -> Vec<Result<RuleTable, super::meta::RuleMetaError>> {
        let Some(source) = &self.source else {
            return Vec::new();
        };
        vec![
            rule_table(
                "SECRET_TRIGGERS",
                &source.src,
                &source.verified,
                self.triggers.keys().cloned(),
                Some(RuleExpect {
                    types: Some(vec!["SPELL".to_owned()]),
                    mechanic: Some("SECRET".to_owned()),
                    ..RuleExpect::default()
                }),
                &source.game_build,
            ),
            // 无面谜团一类——卡文「选一个为自己施放，另一个为对手施放」
            rule_table(
                "FACELESS_ENIGMA_IDS",
                &source.src,
                &source.verified,
                self.faceless_enigma.keys().cloned(),
                Some(RuleExpect::text("(?i)pick one to cast for yourself")),
                &source.game_build,
            ),
            // 过去来源奥秘的附魔（键）与它们的来源卡（值，卡文「from the past」）
            rule_table(
                "PAST_SECRET_ENCHANTMENTS",
                &source.src,
                &source.verified,
                self.past_secret_enchantments.keys().cloned(),
                Some(RuleExpect::types(&["ENCHANTMENT"])),
                &source.game_build,
            ),
            rule_table(
                "PAST_SECRET_SOURCES",
                &source.src,
                &source.verified,
                self.past_secret_enchantments
                    .values()
                    .cloned()
                    .collect::<IndexSet<String>>(),
                Some(RuleExpect::text("(?i)from the\\s+past")),
                &source.game_build,
            ),
        ]
    }
}

/// 装 `conditions` 段。
///
/// 条目结构非法（值不是对象、字段类型错、键名拼错、算子或 `side` 不认识）时**不能丢条目**——
/// 丢了等于「无条件」，该奥秘会被每一次触发动作排除（fail-open）。改登记一条空规则
///（求值恒 false = 永不自动排除）并留痕。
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
                SecretConditionRule::default()
            }
        };
        out.insert(id.clone(), rule);
    }
    out
}

/// `conditions` / `manualOnly` 两段的形态是否合法：缺席算合法（空表），存在则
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

fn minions_of(c: &SecretTriggerCtx, side: SecretSide) -> Option<i64> {
    match side {
        SecretSide::Owner => c.owner_minions_in_play,
        SecretSide::Actor => c.actor_minions_in_play,
    }
}

/// 单条子句求值；所需 ctx 字段缺省一律 `false`（= 无法确认 = 不排除）。
#[must_use]
pub fn eval_secret_clause(clause: &SecretConditionClause, c: &SecretTriggerCtx) -> bool {
    use SecretConditionOp as Op;
    let side = clause.side.unwrap_or(SecretSide::Owner);
    let owner = side == SecretSide::Owner;
    let value = clause.value;
    match clause.op {
        Op::BoardFree => owner && owner_board_free(c),
        Op::HandLt => {
            let size = if owner { c.owner_hand_size } else { None };
            matches!((value, size), (Some(v), Some(s)) if s < v)
        }
        Op::HandFree => {
            owner
                && matches!((c.owner_hand_size, c.owner_hand_limit), (Some(n), Some(limit)) if n < limit)
        }
        Op::MinionsAtLeast => {
            let n = minions_of(c, side);
            matches!((value, n), (Some(v), Some(n)) if n >= v)
        }
        Op::MinionsExactly => {
            let n = minions_of(c, side);
            matches!((value, n), (Some(v), Some(n)) if n == v)
        }
        Op::BoardFullyKnown => owner && c.owner_has_unknown_in_play != Some(true),
        Op::ActorPlayedAtLeast => {
            matches!((value, c.actor_cards_played_this_turn), (Some(v), Some(n)) if n >= v)
        }
        Op::ActorDrawnAtLeast => {
            matches!((value, c.actor_cards_drawn_this_turn), (Some(v), Some(n)) if n >= v)
        }
        Op::AttackerIsMinion => c.attacker_is_hero == Some(false),
        Op::HasRedirectTarget => c.has_redirect_target == Some(true),
        Op::TargetNoDivineShield => c.target_has_divine_shield == Some(false),
        Op::DiedNoDeathrattle => c.died_has_deathrattle == Some(false),
        Op::OwnerDeathSurvivor => owner && c.owner_death_survivor.is_some_and(|id| id > 0),
        Op::DiedTurnAfterHandPlay => c.died_turn_after_hand_play == Some(true),
        Op::ActorTurn => c.is_actor_turn == Some(true),
        Op::PlayedEnteredHandThisTurn => c.played_entered_hand_this_turn == Some(true),
        Op::MinionDamageAtLeast => {
            matches!((value, c.minion_damage_dealt), (Some(v), Some(n)) if n >= v)
        }
        Op::OwnerHeroUndamagedThisTurn => owner && c.owner_hero_damaged_this_turn == Some(false),
        Op::PlayedMinionNotImmune => c.played_minion_immune == Some(false),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        eval_secret_clause, SecretConditionClause, SecretConditionOp as Op, SecretSide,
        SecretTrigger, SecretTriggerCtx, SECRET_CONDITION_OPS, SECRET_TRIGGERS_ALL,
    };

    fn clause(op: Op, side: Option<SecretSide>, value: Option<i64>) -> SecretConditionClause {
        SecretConditionClause { op, side, value }
    }

    #[test]
    fn names_round_trip_through_serde() {
        for t in SECRET_TRIGGERS_ALL {
            assert_eq!(SecretTrigger::from_name(t.as_str()), Some(t));
            assert_eq!(serde_json::to_value(t).ok(), Some(t.as_str().into()));
        }
        assert_eq!(SecretTrigger::from_name("NOPE"), None);
        for op in SECRET_CONDITION_OPS {
            assert_eq!(Op::from_name(op.as_str()), Some(op));
            assert_eq!(serde_json::to_value(op).ok(), Some(op.as_str().into()));
        }
    }

    #[test]
    fn unknown_op_and_side_names_do_not_deserialize() {
        for bad in [
            serde_json::json!({ "op": "nope" }),
            serde_json::json!({ "op": "" }),
            serde_json::json!({ "op": "boardFree", "side": "enemy" }),
        ] {
            assert!(
                serde_json::from_value::<SecretConditionClause>(bad.clone()).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn missing_ctx_fields_are_never_satisfied() {
        let empty = SecretTriggerCtx::default();
        for op in SECRET_CONDITION_OPS {
            // boardFullyKnown 是唯一的例外：仅显式观察到未知实体时判否，
            // 字段缺省即视为「没有未知实体」。它从不单独成条，总与计数类子句并列，
            // 那些子句在空 ctx 上判否，整条仍然不排除。
            if op == Op::BoardFullyKnown {
                continue;
            }
            assert!(
                !eval_secret_clause(&clause(op, None, Some(1)), &empty),
                "{} 在空 ctx 上不得判真",
                op.as_str()
            );
        }
    }

    #[test]
    fn board_free_prefers_occupancy_and_is_owner_only() {
        let ctx = SecretTriggerCtx {
            owner_minions_in_play: Some(5),
            owner_board_occupancy: Some(7),
            ..SecretTriggerCtx::default()
        };
        assert!(!eval_secret_clause(
            &clause(Op::BoardFree, Some(SecretSide::Owner), None),
            &ctx
        ));
        let ctx = SecretTriggerCtx {
            owner_minions_in_play: Some(3),
            actor_minions_in_play: Some(3),
            ..SecretTriggerCtx::default()
        };
        assert!(eval_secret_clause(&clause(Op::BoardFree, None, None), &ctx));
        assert!(!eval_secret_clause(
            &clause(Op::BoardFree, Some(SecretSide::Actor), None),
            &ctx
        ));
    }

    #[test]
    fn actor_side_reads_actor_fields() {
        let ctx = SecretTriggerCtx {
            owner_minions_in_play: Some(0),
            actor_minions_in_play: Some(4),
            ..SecretTriggerCtx::default()
        };
        assert!(eval_secret_clause(
            &clause(Op::MinionsAtLeast, Some(SecretSide::Actor), Some(4)),
            &ctx
        ));
        assert!(!eval_secret_clause(
            &clause(Op::MinionsAtLeast, Some(SecretSide::Owner), Some(4)),
            &ctx
        ));
        assert!(eval_secret_clause(
            &clause(Op::MinionsExactly, Some(SecretSide::Actor), Some(4)),
            &ctx
        ));
    }

    #[test]
    fn board_fully_known_only_when_not_unknown() {
        let mut ctx = SecretTriggerCtx::default();
        // ownerHasUnknownInPlay 缺省时仍视为没有已知的未知实体。
        assert!(eval_secret_clause(
            &clause(Op::BoardFullyKnown, None, None),
            &ctx
        ));
        ctx.owner_has_unknown_in_play = Some(true);
        assert!(!eval_secret_clause(
            &clause(Op::BoardFullyKnown, None, None),
            &ctx
        ));
        ctx.owner_has_unknown_in_play = Some(false);
        assert!(eval_secret_clause(
            &clause(Op::BoardFullyKnown, None, None),
            &ctx
        ));
    }

    /// 非公平游戏：只有确认奥秘方英雄本回合没受伤才成立；未知、受过伤、写成我方都不成立。
    #[test]
    fn owner_hero_undamaged_needs_an_observed_false() {
        let mut ctx = SecretTriggerCtx::default();
        let owner = clause(
            Op::OwnerHeroUndamagedThisTurn,
            Some(SecretSide::Owner),
            None,
        );
        assert!(!eval_secret_clause(&owner, &ctx));
        ctx.owner_hero_damaged_this_turn = Some(true);
        assert!(!eval_secret_clause(&owner, &ctx));
        ctx.owner_hero_damaged_this_turn = Some(false);
        assert!(eval_secret_clause(&owner, &ctx));
        let actor = clause(
            Op::OwnerHeroUndamagedThisTurn,
            Some(SecretSide::Actor),
            None,
        );
        assert!(!eval_secret_clause(&actor, &ctx));
    }

    /// 叠加只覆盖 `extra` 里给了的字段，基底其余字段原样保留。
    #[test]
    fn ctx_overlay_keeps_base_when_extra_absent() {
        let base = SecretTriggerCtx {
            owner_minions_in_play: Some(2),
            is_actor_turn: Some(true),
            ..SecretTriggerCtx::default()
        };
        let merged = base.overlay(&SecretTriggerCtx {
            attacker_is_hero: Some(true),
            ..SecretTriggerCtx::default()
        });
        assert_eq!(merged.owner_minions_in_play, Some(2));
        assert_eq!(merged.is_actor_turn, Some(true));
        assert_eq!(merged.attacker_is_hero, Some(true));
        let overridden = base.overlay(&SecretTriggerCtx {
            owner_minions_in_play: Some(9),
            ..SecretTriggerCtx::default()
        });
        assert_eq!(overridden.owner_minions_in_play, Some(9));
    }

    /// 写出的 `"owner"` 与缺省各自原样写回（金标逐条对拍规则本身）。
    #[test]
    fn rule_round_trips_explicit_and_default_side() {
        let doc = serde_json::json!({ "all": [
            { "op": "boardFree", "side": "owner" },
            { "op": "handLt", "value": 10 },
            { "op": "minionsAtLeast", "side": "actor", "value": 1 },
        ] });
        let rule: super::SecretConditionRule =
            serde_json::from_value(doc.clone()).expect("合法规则");
        assert_eq!(serde_json::to_value(&rule).ok(), Some(doc));
    }

    /// 无面谜团按卡牌 id（去系列前缀）或 dbfId 命中；过去来源奥秘的附魔映射到来源卡。
    /// 非法条目（dbfId 非正 / 非数值、来源卡不是字符串）丢弃并留痕。
    #[test]
    fn faceless_enigma_and_past_secret_enchantments_load_from_their_sections() {
        let doc = serde_json::json!({
            "schema": super::SCHEMA,
            "src": "t",
            "verified": "2026-11-07",
            "facelessEnigma": { "TIME_860": 119_740, "BAD_1": 0, "BAD_2": "119740" },
            "pastSecretEnchantments": { "NX2_001e": "NX2_001", "BAD_3": 7 },
        });
        let mut texts = indexmap::IndexMap::new();
        texts.insert(super::FILE.to_owned(), doc.to_string());
        let mut loader = crate::rules::data::RuleLoader::from_texts(texts);
        let t = super::SecretTables::load(&mut loader);
        let issues: Vec<String> = loader.issues().iter().map(ToString::to_string).collect();
        assert_eq!(t.faceless_enigma().len(), 1, "{issues:?}");
        assert!(t.is_faceless_enigma(Some("TIME_860"), None));
        assert!(
            t.is_faceless_enigma(Some("CORE_TIME_860"), None),
            "按去系列前缀命中"
        );
        assert!(
            t.is_faceless_enigma(None, Some(119_740)),
            "只给 CREATOR_DBID 时按 dbfId 命中"
        );
        assert!(!t.is_faceless_enigma(Some(""), Some(1)));
        assert!(!t.is_faceless_enigma(None, None));
        assert!(
            !t.is_faceless_enigma(Some("BAD_1"), Some(0)),
            "非法条目不进表"
        );
        assert_eq!(t.past_secret_source("NX2_001e"), Some("NX2_001"));
        assert_eq!(
            t.past_secret_source("NX2_001"),
            None,
            "只映射附魔，不映射来源卡本身"
        );
        assert_eq!(t.past_secret_source("BAD_3"), None);
        assert!(issues.iter().any(|i| i.contains("BAD_1")), "{issues:?}");
        assert!(issues.iter().any(|i| i.contains("BAD_2")), "{issues:?}");
        assert!(issues.iter().any(|i| i.contains("BAD_3")), "{issues:?}");
        let names: Vec<String> = t
            .rule_tables()
            .into_iter()
            .map(|r| r.expect("登记合法").name)
            .collect();
        assert_eq!(
            names,
            [
                "SECRET_TRIGGERS",
                "FACELESS_ENIGMA_IDS",
                "PAST_SECRET_ENCHANTMENTS",
                "PAST_SECRET_SOURCES"
            ]
        );
    }
}
