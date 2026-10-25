//! 卡库查询与规则表共用的声明式生成池过滤器。
//!
//! 只声明查询条件及组合规则，不加载规则表，也不访问卡库或 Tracker。

use serde::{Deserialize, Serialize};

/// 生成池的取材来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GenPoolSource {
    Collectible,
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
    Discarded,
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
/// 拒未知键（IR-A-07）：`"spellschool"` 这类拼错会丢掉一条约束、让池静默放宽；
/// 反序列化失败的条目由 `typed_record` 丢弃并留痕。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GenPoolFilter {
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub card_type: Option<String>,
    /// 多类型（如三职业 Discover 的随从 / 法术 / 武器，排除英雄）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub types: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mechanic: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub race: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spell_school: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rarity: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<i64>,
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
    /// 精确生命值（如 Jepetto 的 1 血已打出随从）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health: Option<i64>,
    /// 缺省 true：Discover 不会发现来源卡自身（游戏规则）。
    ///
    /// 随机生成 / 召唤 / 施放（Add a random …）可以产生自身（`BOT_533` 自己就是元素），
    /// `build-genpool.mjs` 对非 Discover 子句一律写 `excludeSelf: false`（C-06）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclude_self: Option<bool>,
    /// true：不限职业；缺省为玩家职业 + 中立。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub any_class: Option<bool>,
    /// true：仅玩家职业，不含中立（如 Wandmaker）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub class_only: Option<bool>,
    /// 固定职业集合（如 Gadgetzan 三职业 Discover），不含中立。
    ///
    /// 有此字段时不看玩家职业，也不走 `anyClass` / `classOnly`。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pool_classes: Option<Vec<String>>,
    /// 缺省 `collectible`；其余为对局内集合。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<GenPoolSource>,
    /// true：其他职业牌，不含中立、不含玩家职业（如 Reconnaissance）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclude_player_class: Option<bool>,
    /// OR 子池（如 Beast / Secret / weapon）；命中任一即可。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub any: Option<Vec<GenPoolFilter>>,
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
    /// 按费用降序取前 N 张不同卡（并列按名称）。用于「三只最高费嘲讽」。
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
    /// 仅该侧上一回合时间线上的已打出（我方回合看 turn-2，对方回合看 turn-1）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub played_last_turn: Option<bool>,
    /// 至少有一个随从种族（「每类型各一只」的候选池，不猜具体哪一只）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_race: Option<bool>,
    /// 精确卡 ID（含不可收藏 token）。走 `cardsDb.get`，不走 `collectiblePool` / 格式裁剪。
    ///
    /// 用于 Discover 固定 token 集（如 Tavish Improved Secrets），
    /// 不要把别套 Improved 奥秘混进来。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ids: Option<Vec<String>>,
}

impl GenPoolFilter {
    /// 复刻 TS 的 `{ ...filter, any: undefined, ...sub }`。
    ///
    /// 「JSON 里不存在的键不会覆盖父值」——所以是 `sub.x.or(self.x)` 而不是直接取 `sub.x`。
    #[must_use]
    pub fn merged_with(&self, sub: &Self) -> Self {
        Self {
            card_type: sub.card_type.clone().or_else(|| self.card_type.clone()),
            types: sub.types.clone().or_else(|| self.types.clone()),
            mechanic: sub.mechanic.clone().or_else(|| self.mechanic.clone()),
            race: sub.race.clone().or_else(|| self.race.clone()),
            spell_school: sub
                .spell_school
                .clone()
                .or_else(|| self.spell_school.clone()),
            rarity: sub.rarity.clone().or_else(|| self.rarity.clone()),
            cost: sub.cost.or(self.cost),
            min_cost: sub.min_cost.or(self.min_cost),
            max_cost: sub.max_cost.or(self.max_cost),
            attack: sub.attack.or(self.attack),
            min_attack: sub.min_attack.or(self.min_attack),
            health: sub.health.or(self.health),
            exclude_self: sub.exclude_self.or(self.exclude_self),
            any_class: sub.any_class.or(self.any_class),
            class_only: sub.class_only.or(self.class_only),
            pool_classes: sub
                .pool_classes
                .clone()
                .or_else(|| self.pool_classes.clone()),
            source: sub.source.or(self.source),
            exclude_player_class: sub.exclude_player_class.or(self.exclude_player_class),
            any: sub.any.clone(),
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
            has_race: sub.has_race.or(self.has_race),
            ids: sub.ids.clone().or_else(|| self.ids.clone()),
        }
    }
}

impl GenPoolFilter {
    /// TS `trackerPools.resolveGenPoolCards` 展开 `any` 子池时的合并口径。
    ///
    /// 与 [`GenPoolFilter::merged_with`] 的差别：父的九个「相对过滤器 / 结构字段」
    /// （`highestCost` / `highestDistinct` / `lastDied` / `lastPlayed` / `firstPlayed` /
    /// `playedThisTurn` / `playedLastTurn` / `branches` / `ids`）先被显式清空，
    /// 只有子池自己写了才生效——TS 那一大串 `xxx: undefined` 就是这个意思。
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
        base.merged_with(sub)
    }

    /// TS `{ ...filter, source: undefined }`：对局内集合不再按「取材来源」二次裁剪。
    #[must_use]
    pub fn without_source(&self) -> Self {
        Self {
            source: None,
            ..self.clone()
        }
    }

    /// TS `{ ...filter, source: undefined, anyClass: undefined }`。
    #[must_use]
    pub fn without_source_and_any_class(&self) -> Self {
        Self {
            source: None,
            any_class: None,
            ..self.clone()
        }
    }

    /// 是否属于「时间线相对过滤器」（TS 里四选一即走 `timelineCards`）。
    #[must_use]
    pub fn needs_play_timeline(&self) -> bool {
        self.last_played == Some(true)
            || self.first_played == Some(true)
            || self.played_this_turn == Some(true)
            || self.played_last_turn == Some(true)
    }
}
