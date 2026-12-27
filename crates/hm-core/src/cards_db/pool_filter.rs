//! 卡库查询与规则表共用的声明式生成池过滤器。
//!
//! 只声明查询条件及组合规则，不加载规则表，也不访问卡库或 Tracker。

use serde::{Deserialize, Serialize};

/// 生成池的取材来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GenPoolSource {
    Collectible,
    /// 明确来自退环境系列；不受当前对局的标准 / 狂野格式裁剪。
    Past,
    Deck,
    Hand,
    Died,
    OppDied,
    OppDeck,
    OppClass,
    Played,
    /// 本局我方成功施放过的法术（聚合候选池，不包含被反制的打出）。
    Cast,
    OppCast,
    OppPlayed,
    /// 我方实际触发过的奥秘，不包括只施放、摧毁或偷取。
    SecretsTriggered,
    Discarded,
    /// 我方调度结束后的起手（不含幸运币），只看己方（如星光雏龙、超时空鳍侠）。
    StartingHand,
}

/// 由当前对局状态提供的费用。缺少所需观测时不展开候选。
///
/// 多数状态解出的是**精确**费用（「消耗等于 X」）；[`Self::is_upper_bound`] 为真的几种解出的是
/// **上限**（「可用的」= 消耗 ≤ X，`card-support-questions.md` Q9）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GenPoolCostState {
    BwonsamdiBoons,
    CorpsesUpTo8,
    ArmorUpTo10,
    WeaponAttack,
    SourceAttack,
    HandSizeAfterPlaying,
    SourceScript1,
    RemainingMana,
    /// 支付发现法术费用后剩余的最大可用法力值。
    AffordableAfterSpell,
    /// 本次发现成功结算时采用当次观测到的过量治疗值。
    ObservedOverheal,
    /// 鲁莽试验按当时的通用法术伤害加成提高召唤费用。
    UnexpectedResultsCost,
    /// 闪光射击（`DEEP_003`）：`1 + 通用法术伤害加成`（不含法伤翻倍，无观测时不出）。
    SpellDamagePlusOne,
    Leyline,
    /// 上限：剩余法力 − 查询卡自身当前费用（慌乱的造假者 `JAIL_986`「随机可用的法术」，
    /// Firestone 19.3.2 `frantic-forger.ts`：`manaLeft − forgerCost`，最低 0）。
    RemainingManaAfterSource,
    /// 上限：剩余法力 − 在场英雄技能实体的当前 `COST` + 灌注层数（月翼信使的英雄技能 `EDR_449p`「可用的牧师
    /// 随从或法术」，Firestone 19.3.2 `blessing-of-the-moon.ts`：`manaLeft − heroPowerCost + imbueLevel`，不钳零——
    /// 技能付不起时上限为负、整块不出；没有在场技能实体或它的费用未知也不出，不退回印刷费）。
    HeroPowerManaWithImbue,
}

impl GenPoolCostState {
    /// 解出的值是费用上限（`maxCost`）而不是精确费用。
    #[must_use]
    pub fn is_upper_bound(self) -> bool {
        matches!(
            self,
            Self::RemainingManaAfterSource
                | Self::HeroPowerManaWithImbue
                | Self::AffordableAfterSpell
        )
    }
}

/// 已观测的费用来源；不是目标选择或随机结果的预测。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GenPoolCostSource {
    FriendlyMinions,
    EnemyMinions,
    AllMinions,
    AdjacentMinions,
    BothBoardSlots,
    HandCards,
    HandMinions,
    HandSpells,
    DeckSpells,
    FriendlyWeapon,
    /// 本侧当前的动物伙伴费用（基准 3 + 本局生效过的升级，封顶 10；`card-support-questions.md` Q17 第 5b 批）：
    /// 驯服宠物 / 迁徙的雷象 / 自由漫步「把此后的动物伙伴换成费用 +1 / +2 的随机野兽」的目标费用 = 它 + `offset`。
    /// 由 tracker 按升级账算；历史有缺口（重连 / 中途接入）时累计档位说不准，不展开。
    AnimalCompanion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GenPoolTargeting {
    Spell,
    Battlecry,
    HeroPower,
}

/// 已成功施放法术的目标，归属相对于当时的施法方。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CastTarget {
    Friendly,
    FriendlyMinion,
    Enemy,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GenPoolRelativeCost {
    pub source: GenPoolCostSource,
    #[serde(default)]
    pub offset: i64,
    /// 场面随从的进化/退化规则；精确同费召唤不使用此规则。
    #[serde(default)]
    pub evolve: bool,
    #[serde(default)]
    pub exclude_source: bool,
    pub targeting: Option<GenPoolTargeting>,
    /// 同时影响双方时，对手方向可与我方不同。
    pub opponent_offset: Option<i64>,
    /// 没有该费用候选时，尚无来源证明是空池还是特殊回退。
    #[serde(default)]
    pub missing_cost_unknown: bool,
    /// 只在已核实的输入费用范围内给出精确池。
    pub max_input_cost: Option<i64>,
    /// 费用口径尚待单卡证据时，仅在实际费与印刷费一致时展开。
    #[serde(default)]
    pub cost_must_match_printed: bool,
    /// 效果先尝试召唤此费用随从，再按当前费用变形；满场不添加目标。
    pub summon_before: Option<i64>,
    /// 同一实体可能连续遭受的次数（例如三发退化飞弹）。
    pub steps: Option<u8>,
    /// 对手手牌费用不可见时的保守最低费用回退（如走私炼金师 `JAIL_313`：至少 5 费）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opp_fallback_min_cost: Option<i64>,
}

/// Choose One 等互斥分支，分别展示。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GenPoolBranch {
    pub label: String,
    pub filter: GenPoolFilter,
}

/// 生成 / 发现池的声明式过滤器。
///
/// 拒未知键：`"spellschool"` 这类拼错会丢掉一条约束、让池静默放宽；
/// 反序列化失败的条目由 `typed_record` 丢弃并留痕。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GenPoolFilter {
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub card_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_set: Option<GenPoolSet>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclude_type: Option<String>,
    /// 多类型（如三职业 Discover 的随从 / 法术 / 武器，排除英雄）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub types: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mechanic: Option<String>,
    /// 机制任一命中即可（Firestone `or(battlecry, deathrattle, …)`，协同高亮 `TIME_064` / `BAR_317`）；
    /// 与 `mechanic` 并写时两者都要满足。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mechanics: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclude_mechanic: Option<String>,
    /// 随机召唤、场上随机变形和受同样限制的发现后直接召唤。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub random_to_board: Option<bool>,
    /// 指定生成器的独立禁配（例如净化的龙巢不能发现瑞亚丝塔萨）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclude_ids: Option<Vec<String>>,
    /// 排除已证实存在于生成方起始套牌中的卡牌。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclude_starting_deck: Option<bool>,
    /// 排除结算时已证实在另一方牌库中的卡牌。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclude_opponent_deck: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub race: Option<String>,
    /// 种族任一命中即可（Firestone `or(beast, undead)`，协同高亮 `TLC_EVENT_400` / `TTN_087`）；`ALL` 同样命中。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub races: Option<Vec<String>>,
    /// 至少两种不同随从类型；ALL 同样符合（如 Tortotem）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub multiple_races: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spell_school: Option<String>,
    /// 排除某个法术派系（如 `EDR_845` 非自然法术）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclude_spell_school: Option<String>,
    /// 明确要求的死亡骑士符文：BLOOD / FROST / UNHOLY。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rune: Option<String>,
    /// 仅我方本局尚未成功施放的七种派系法术；由 Tracker 按施放历史过滤。
    /// 获得法术不消耗派系；无派系法术不进池，全部施放过时返回空池。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uncast_spell_school: Option<bool>,
    /// 仅还有本局没打出过的类型的随从（`ALL` 恒算）；由 Tracker 按与万灵节计数同一套最大匹配过滤
    /// （`card-support-questions.md` Q19，登山地图 `TLC_464`）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unplayed_minion_type: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rarity: Option<String>,
    /// 排除某个稀有度（Firestone `not(legendary)`，协同高亮 `DINO_402`）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclude_rarity: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost_state: Option<GenPoolCostState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relative_cost: Option<GenPoolRelativeCost>,
    /// `costState` / `relativeCost` 的状态只在来源的**战吼**结算那一刻读取（`true`）：来源实体离手后战吼已经
    /// 结算，当前的手牌数 / 攻击 / 武器 / 同伴费用都不再是当时的输入，带实体的查询不出（与
    /// `RemainingMana` 分支同口径）。`false` 记录“虽是战吼牌，但亡语 / 持续效果会再读状态”（`WW_814` /
    /// `JAIL_122`），在场照常展开。只对带 `costState` / `relativeCost` 的规则有意义。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub battlecry_only: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_cost: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_cost: Option<i64>,
    /// 精确攻击力（如 Jepetto 的 1 攻已打出随从）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attack: Option<i64>,
    /// 攻击力下限（如 Giant Anaconda 从手牌召唤 ≥5 攻）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_attack: Option<i64>,
    /// 攻击力上限（Firestone `attackLessThan(n)` 写成 `n - 1`，协同高亮 `TLC_233` / `EX1_084`）；没有攻击力的牌不命中。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_attack: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub odd_attack: Option<bool>,
    /// 费用奇偶过滤（`true` = 奇数费，`false` = 偶数费）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub odd_cost: Option<bool>,
    /// 精确生命值（如 Jepetto 的 1 血已打出随从）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health: Option<i64>,
    /// 生命值上限（Firestone `healthLessThan(n)` 写成 `n - 1`，协同高亮 `OG_310`）；没有生命值的牌不命中。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_health: Option<i64>,
    /// 缺省排除发现或随机生成的来源。实际选到的实体由日志单独保存。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclude_self: Option<bool>,
    /// 牌面明确只取当前职业时，空池也不改用来源卡的职业。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no_class_fallback: Option<bool>,
    /// true：不限职业；缺省为玩家职业 + 中立。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub any_class: Option<bool>,
    /// true：仅玩家职业，不含中立（如 Wandmaker）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub class_only: Option<bool>,
    /// 精确职业数；多职业法术发现不能包含单职业或三职业卡。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub class_count: Option<usize>,
    /// 固定职业集合（如 Gadgetzan 三职业 Discover），不含中立。
    ///
    /// 有此字段时不看玩家职业，也不走 `anyClass` / `classOnly`。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pool_classes: Option<Vec<String>>,
    /// 排除这些职业的牌（Firestone `not(paladin)`，协同高亮 `JAIL_118`）：多职业卡看 `classes`，任一在列即排除；
    /// 中立牌只有列出 `NEUTRAL` 才排除。卡面事实，不看玩家职业。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclude_classes: Option<Vec<String>>,
    /// 缺省 `collectible`；其余为对局内集合。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<GenPoolSource>,
    /// true：其他职业牌，不含中立、不含玩家职业（如 Reconnaissance）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclude_player_class: Option<bool>,
    /// OR 子池（如 Beast / Secret / weapon）；命中任一即可。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub any: Option<Vec<GenPoolFilter>>,
    /// 合取子过滤器；父级条件及每个子过滤器都必须命中。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub all: Option<Vec<GenPoolFilter>>,
    /// Choose One 等互斥分支，分别展示。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branches: Option<Vec<GenPoolBranch>>,
    /// 仅本回合阵亡（依赖墓地记账的 `diedTurns`；缺回合则排除）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub died_this_turn: Option<bool>,
    /// 仅「你的上一个回合之后」阵亡：对手回合 + 当前你的回合（依赖 `diedTurns`）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub died_after_my_last_turn: Option<bool>,
    /// 仅保留当前匹配集合里费用最高的那些（并列都留）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub highest_cost: Option<bool>,
    /// 按费用降序取前 N 张不同卡；第 N 张所在费用档的同费候选全部保留（游戏随机选，
    /// 不按名称替它选定）。用于「三只最高费嘲讽」。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub highest_distinct: Option<i64>,
    /// 仅保留匹配集合里最后阵亡的那一张（并列 `lastSeq` 都留；缺序号则排除）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_died: Option<bool>,
    /// 仅本局我方打出时间线上最后一张匹配牌（跳过查询卡自身；无时间线则空）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_played: Option<bool>,
    /// 仅时间线上第一张匹配牌（可与 `playedThisTurn` 合用；无时间线则空）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_played: Option<bool>,
    /// 仅当前回合时间线上的已打出（依赖 `playTimeline.turn`；无时间线则空）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub played_this_turn: Option<bool>,
    /// 仅该侧上一已结束回合的记录；优先实际回合交接历史，缺失时才按轮流回合回落。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub played_last_turn: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cast_target: Option<CastTarget>,
    /// Successful manual plays/casts with per-occurrence evidence that they
    /// did not start in the actor's deck. Unknown provenance is not a match.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_in_initial_deck: Option<bool>,
    /// 至少有一个随从种族（「每类型各一只」的候选池，不猜具体哪一只）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_race: Option<bool>,
    /// 精确卡 ID（含不可收藏 token）。走 `cardsDb.get`，不走 `collectiblePool` / 格式裁剪。
    ///
    /// 用于 Discover 固定 token 集（如 Tavish Improved Secrets），
    /// 不要把别套 Improved 奥秘混进来。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ids: Option<Vec<String>>,
    /// true：精确 id 集（`ids`）也按发现的通用口径「本方职业 + 中立」逐张裁剪；本方职业拿不准时整块不出。
    ///
    /// `ids` 缺省整集照列、不看职业（固定 token 集本就不分职业）。米米尔隆 `BE_588` 的名单是 Firestone
    /// `discover-offerings` 全体玩家合并观测，各职业的牌混在一起，Firestone `mimiron.ts` 展示前再过
    /// `canBeDiscoveredByClass(当前职业)`，这里用本键对齐（H 01:21 (b)）。只对带 `ids` 的规则有意义，
    /// 没有 `ids` 时本就是缺省口径（`rule_tables` 护栏拒绝）；与 `anyClass` / `classOnly` /
    /// `excludePlayerClass` / `poolClasses` 互斥。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub player_class_or_neutral: Option<bool>,
    /// 收藏池的赛制固定为某一种，不随当前对局的格式（具象炉石 `WON_145`「标准模式可用的牌」：
    /// 狂野局里也只给标准池；Firestone 19.3.2 `avatar-of-hearthstone.ts` 同口径）。缺省随对局。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<GenPoolFormat>,
    /// true：生成进入手牌的碎裂（`SHATTER`）牌已直接合并为整卡（如 `CATA_202` 窃取的力量），
    /// 豁免手牌无 `SHATTERED` 标签时的碎裂牌过滤（对齐 Firestone `canEnterHandCombined`）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_enter_hand_combined: Option<bool>,
}

/// 收藏池的固定赛制（[`GenPoolFilter::format`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GenPoolFormat {
    Standard,
    Wild,
}

/// 发现效果的印刷系列范围；最新扩展系列需结合对局构建号判定。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GenPoolSet {
    LatestExpansion,
    Ids(Vec<String>),
}

impl GenPoolFilter {
    /// 无状态收藏池查询前先解析最新已发布系列；对局构建号未经核实时最新扩展池保持未知。
    #[must_use]
    pub fn collectible_filter_at_build(&self, game_build: Option<i64>) -> Option<Self> {
        let mut filter = self.without_source();
        if filter.card_set == Some(GenPoolSet::LatestExpansion) {
            // 255790 为黑暗帝国上线后的首个已核对版本号，此后未轮换前均沿用 BE。
            let set = match game_build? {
                255_790.. => "BE",
                _ => return None,
            };
            filter.card_set = Some(GenPoolSet::Ids(vec![set.into()]));
        }
        if let Some(any) = &filter.any {
            let mut resolved = Vec::with_capacity(any.len());
            for child in any {
                resolved.push(child.collectible_filter_at_build(game_build)?);
            }
            filter.any = Some(resolved);
        }
        if let Some(all) = &filter.all {
            let mut resolved = Vec::with_capacity(all.len());
            for child in all {
                resolved.push(child.collectible_filter_at_build(game_build)?);
            }
            filter.all = Some(resolved);
        }
        if let Some(branches) = &filter.branches {
            let mut resolved = Vec::with_capacity(branches.len());
            for branch in branches {
                let mut next = branch.clone();
                next.filter = branch.filter.collectible_filter_at_build(game_build)?;
                resolved.push(next);
            }
            filter.branches = Some(resolved);
        }
        Some(filter)
    }

    /// 合并父过滤器与子过滤器；`any` 只取子项，`all` 在双方都有时串联。
    ///
    /// 「JSON 里不存在的键不会覆盖父值」——所以是 `sub.x.or(self.x)` 而不是直接取 `sub.x`。
    #[must_use]
    pub fn merged_with(&self, sub: &Self) -> Self {
        Self {
            card_type: sub.card_type.clone().or_else(|| self.card_type.clone()),
            card_set: sub.card_set.clone().or_else(|| self.card_set.clone()),
            exclude_type: sub
                .exclude_type
                .clone()
                .or_else(|| self.exclude_type.clone()),
            types: sub.types.clone().or_else(|| self.types.clone()),
            mechanic: sub.mechanic.clone().or_else(|| self.mechanic.clone()),
            mechanics: sub.mechanics.clone().or_else(|| self.mechanics.clone()),
            exclude_mechanic: sub
                .exclude_mechanic
                .clone()
                .or_else(|| self.exclude_mechanic.clone()),
            random_to_board: sub.random_to_board.or(self.random_to_board),
            exclude_ids: sub.exclude_ids.clone().or_else(|| self.exclude_ids.clone()),
            exclude_starting_deck: sub.exclude_starting_deck.or(self.exclude_starting_deck),
            exclude_opponent_deck: sub.exclude_opponent_deck.or(self.exclude_opponent_deck),
            race: sub.race.clone().or_else(|| self.race.clone()),
            races: sub.races.clone().or_else(|| self.races.clone()),
            multiple_races: sub.multiple_races.or(self.multiple_races),
            spell_school: sub
                .spell_school
                .clone()
                .or_else(|| self.spell_school.clone()),
            exclude_spell_school: sub
                .exclude_spell_school
                .clone()
                .or_else(|| self.exclude_spell_school.clone()),
            rune: sub.rune.clone().or_else(|| self.rune.clone()),
            uncast_spell_school: sub.uncast_spell_school.or(self.uncast_spell_school),
            unplayed_minion_type: sub.unplayed_minion_type.or(self.unplayed_minion_type),
            rarity: sub.rarity.clone().or_else(|| self.rarity.clone()),
            exclude_rarity: sub
                .exclude_rarity
                .clone()
                .or_else(|| self.exclude_rarity.clone()),
            cost: sub.cost.or(self.cost),
            cost_state: sub.cost_state.or(self.cost_state),
            relative_cost: sub
                .relative_cost
                .clone()
                .or_else(|| self.relative_cost.clone()),
            battlecry_only: sub.battlecry_only.or(self.battlecry_only),
            min_cost: sub.min_cost.or(self.min_cost),
            max_cost: sub.max_cost.or(self.max_cost),
            attack: sub.attack.or(self.attack),
            min_attack: sub.min_attack.or(self.min_attack),
            max_attack: sub.max_attack.or(self.max_attack),
            odd_attack: sub.odd_attack.or(self.odd_attack),
            odd_cost: sub.odd_cost.or(self.odd_cost),
            health: sub.health.or(self.health),
            max_health: sub.max_health.or(self.max_health),
            exclude_self: sub.exclude_self.or(self.exclude_self),
            no_class_fallback: sub.no_class_fallback.or(self.no_class_fallback),
            any_class: sub.any_class.or(self.any_class),
            class_only: sub.class_only.or(self.class_only),
            class_count: sub.class_count.or(self.class_count),
            pool_classes: sub
                .pool_classes
                .clone()
                .or_else(|| self.pool_classes.clone()),
            exclude_classes: sub
                .exclude_classes
                .clone()
                .or_else(|| self.exclude_classes.clone()),
            source: sub.source.or(self.source),
            exclude_player_class: sub.exclude_player_class.or(self.exclude_player_class),
            any: sub.any.clone(),
            all: match (&self.all, &sub.all) {
                (Some(a), Some(b)) => Some(a.iter().chain(b).cloned().collect()),
                (a, b) => b.clone().or_else(|| a.clone()),
            },
            branches: sub.branches.clone().or_else(|| self.branches.clone()),
            died_this_turn: sub.died_this_turn.or(self.died_this_turn),
            died_after_my_last_turn: sub.died_after_my_last_turn.or(self.died_after_my_last_turn),
            highest_cost: sub.highest_cost.or(self.highest_cost),
            highest_distinct: sub.highest_distinct.or(self.highest_distinct),
            last_died: sub.last_died.or(self.last_died),
            last_played: sub.last_played.or(self.last_played),
            first_played: sub.first_played.or(self.first_played),
            played_this_turn: sub.played_this_turn.or(self.played_this_turn),
            played_last_turn: sub.played_last_turn.or(self.played_last_turn),
            cast_target: sub.cast_target.or(self.cast_target),
            not_in_initial_deck: sub.not_in_initial_deck.or(self.not_in_initial_deck),
            has_race: sub.has_race.or(self.has_race),
            ids: sub.ids.clone().or_else(|| self.ids.clone()),
            player_class_or_neutral: sub.player_class_or_neutral.or(self.player_class_or_neutral),
            format: sub.format.or(self.format),
            can_enter_hand_combined: sub.can_enter_hand_combined.or(self.can_enter_hand_combined),
        }
    }
}

impl GenPoolFilter {
    /// 展开 `any` 子池时的合并口径。
    ///
    /// 与 [`GenPoolFilter::merged_with`] 的差别：父的十个「相对过滤器 / 结构字段」
    /// （`highestCost` / `highestDistinct` / `lastDied` / `lastPlayed` / `firstPlayed` /
    /// `playedThisTurn` / `playedLastTurn` / `branches` / `ids` / `playerClassOrNeutral`）先被显式清空，
    /// 只有子池自己写了才生效。
    /// `playerClassOrNeutral` 只对 `ids` 有意义，随 `ids` 一起清：否则子池继承到一个没有 `ids` 的开关，
    /// `rule_tables` 护栏会把合并后的子池判成「没有 `ids` 却写该键」。
    /// 相对过滤器要在**合并后的整体结果**上再施加一次（见调用点），
    /// 在子池内先做会把「最高费」算成每个子池各自的最高费。
    #[must_use]
    pub fn merged_for_any_branch(&self, sub: &Self) -> Self {
        let mut base = self.clone();
        base.any = None;
        base.highest_cost = None;
        base.highest_distinct = None;
        base.last_died = None;
        base.last_played = None;
        base.first_played = None;
        base.played_this_turn = None;
        base.played_last_turn = None;
        base.branches = None;
        base.ids = None;
        base.player_class_or_neutral = None;
        base.merged_with(sub)
    }

    /// 清除取材来源条件：对局内集合不再按来源二次裁剪。
    #[must_use]
    pub fn without_source(&self) -> Self {
        Self {
            source: None,
            ..self.clone()
        }
    }

    /// 清除取材来源和任意职业开关，其余条件保留。
    #[must_use]
    pub fn without_source_and_any_class(&self) -> Self {
        Self {
            source: None,
            any_class: None,
            ..self.clone()
        }
    }

    /// 是否属于「时间线相对过滤器」：下列条件任一成立即走出牌时间线。
    #[must_use]
    pub fn needs_play_timeline(&self) -> bool {
        self.last_played == Some(true)
            || self.first_played == Some(true)
            || self.played_this_turn == Some(true)
            || self.played_last_turn == Some(true)
            || self.cast_target.is_some()
    }
}
