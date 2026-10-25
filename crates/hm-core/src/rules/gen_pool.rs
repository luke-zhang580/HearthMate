//! OutFinder 式生成 / 发现池（TS: `archive/electron-ts:src/main/hs/outFinder.ts`）。
//!
//! 查询卡 → 符合规则的确定集合。`source` 缺省为收藏；牌库 / 手牌 / 已亡 / 对手已亡 /
//! 对手牌库 / 对手职业 / 本局已打出 / 对手已打出 / 本局弃牌为对局内集合。
//! 不是抽牌池剩余过滤器（见 [`super::pools::DrawPoolFilter`]），也不是 Oracle 已观测集合。
//! id 不含 `CORE_` / `VAN_`（查询时归一化）。无名称启发式；无规则则调用方隐藏。
//!
//! Discover 默认池：玩家职业 + 中立。`anyClass` 才跨职业；`classOnly` 仅本职业不含中立。
//! `poolClasses` 为固定职业集合（不含中立），不看玩家职业。
//! 职业未解析且非 `anyClass` / `poolClasses` 时不猜测。
//! 复刻 ID（`WON_` / `Core_` 等）单独入表，不把未核实的同名卡猜进来。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `GenPoolFilter` | [`GenPoolFilter`] |
//! | `GENERATED_GENPOOL` / `MANUAL_GENPOOL` / `GENPOOL_RULES` | [`GenPoolTables::generated`] / [`GenPoolTables::manual`] / [`GenPoolTables::rules`] |
//! | `genPoolOf` | [`GenPoolTables::gen_pool_of`] |
//! | `genPoolNeedsKlass` | [`gen_pool_needs_klass`] |
//! | `cardMatchesGenPoolShape` | [`card_matches_gen_pool_shape`] |
//! | `cardMatchesGenPool` | [`card_matches_gen_pool`] |

use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};

use crate::card_id::strip_set_prefix;
use crate::cards_db::matches_minion_race;

use super::data::RuleLoader;
use super::meta::{rule_table, RuleMetaError, RuleTable};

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

/// `CardsDb` 卡 → 生成池判定用的投影（TS 里直接传 `CardData`）。
#[must_use]
pub fn gen_pool_card_of(c: &crate::cards_db::CardData) -> GenPoolCard {
    GenPoolCard {
        id: Some(c.id.clone()),
        card_type: c.card_type.clone(),
        mechanics: c.mechanics.clone(),
        races: c.races.clone(),
        spell_school: c.spell_school.clone(),
        rarity: c.rarity.clone(),
        cost: c.cost,
        attack: c.attack,
        health: c.health,
        card_class: c.card_class.clone(),
        classes: c.classes.clone(),
    }
}

/// [`card_matches_gen_pool`] 看到的卡字段（`CardsDb` 卡的子集）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenPoolCard {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub card_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mechanics: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub races: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spell_school: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rarity: Option<String>,
    pub cost: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attack: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_class: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub classes: Option<Vec<String>>,
}

/// 该过滤器是否必须知道玩家职业才能展开。
#[must_use]
pub fn gen_pool_needs_klass(filter: &GenPoolFilter) -> bool {
    if let Some(branches) = filter.branches.as_deref().filter(|b| !b.is_empty()) {
        return branches.iter().any(|b| gen_pool_needs_klass(&b.filter));
    }
    if let Some(any) = filter.any.as_deref().filter(|a| !a.is_empty()) {
        return any
            .iter()
            .any(|sub| gen_pool_needs_klass(&filter.merged_with(sub)));
    }
    if filter.ids.as_deref().is_some_and(|ids| !ids.is_empty()) {
        return false;
    }
    if filter.exclude_player_class == Some(true) || filter.class_only == Some(true) {
        return true;
    }
    if filter
        .source
        .is_some_and(|s| s != GenPoolSource::Collectible)
    {
        return false;
    }
    filter.any_class != Some(true)
        && !filter
            .pool_classes
            .as_deref()
            .is_some_and(|c| !c.is_empty())
}

/// 形态匹配：类型 / 机制 / 种族 / 学派 / 稀有度 / 费用 / 攻血 / 精确 id，**不看职业**。
///
/// 对局内集合（牌库 / 手牌 / 墓地 …）只用这一半（`trackerRelated.zoneMatchesGenPool`）。
#[must_use]
pub fn card_matches_gen_pool_shape(card: &GenPoolCard, filter: &GenPoolFilter) -> bool {
    if let Some(ids) = filter.ids.as_deref().filter(|i| !i.is_empty()) {
        let id = card.id.as_deref().map(strip_set_prefix).unwrap_or_default();
        if id.is_empty() || !ids.iter().any(|x| strip_set_prefix(x) == id) {
            return false;
        }
    }
    if let Some(any) = filter.any.as_deref().filter(|a| !a.is_empty()) {
        return any
            .iter()
            .any(|sub| card_matches_gen_pool_shape(card, &filter.merged_with(sub)));
    }
    if filter.card_type.is_some() && card.card_type != filter.card_type {
        return false;
    }
    if let Some(types) = filter.types.as_deref().filter(|t| !t.is_empty()) {
        let t = card.card_type.as_deref().unwrap_or_default();
        if !types.iter().any(|x| x == t) {
            return false;
        }
    }
    if let Some(mechanic) = &filter.mechanic {
        if !card
            .mechanics
            .as_deref()
            .unwrap_or_default()
            .iter()
            .any(|m| m == mechanic)
        {
            return false;
        }
    }
    if let Some(race) = &filter.race {
        if !matches_minion_race(card.races.as_deref().unwrap_or_default(), race) {
            return false;
        }
    }
    if filter.has_race == Some(true) && !card.races.as_deref().is_some_and(|r| !r.is_empty()) {
        return false;
    }
    if filter.spell_school.is_some() && card.spell_school != filter.spell_school {
        return false;
    }
    if filter.rarity.is_some() && card.rarity != filter.rarity {
        return false;
    }
    if filter.cost.is_some_and(|c| card.cost != c) {
        return false;
    }
    if filter.min_cost.is_some_and(|c| card.cost < c) {
        return false;
    }
    if filter.max_cost.is_some_and(|c| card.cost > c) {
        return false;
    }
    if filter.attack.is_some() && card.attack != filter.attack {
        return false;
    }
    if filter
        .min_attack
        .is_some_and(|a| card.attack.unwrap_or(0) < a)
    {
        return false;
    }
    if filter.health.is_some() && card.health != filter.health {
        return false;
    }
    true
}

/// 职业匹配：`poolClasses` > `excludePlayerClass` > `anyClass` > 玩家职业 + 中立
///（`classOnly` 不含中立）。
///
/// 多职业卡只属于 `classes` 明列职业；即使兼容字段写成 `NEUTRAL` 也不能泄漏给其它职业。
fn card_matches_gen_pool_class(
    card: &GenPoolCard,
    filter: &GenPoolFilter,
    klass: Option<&str>,
) -> bool {
    let classes: Vec<&str> = card
        .classes
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(String::as_str)
        .filter(|c| !c.is_empty())
        .collect();
    if let Some(allowed) = filter.pool_classes.as_deref().filter(|c| !c.is_empty()) {
        if !classes.is_empty() {
            return classes.iter().any(|c| allowed.iter().any(|a| a == c));
        }
        return card
            .card_class
            .as_deref()
            .filter(|c| !c.is_empty())
            .is_some_and(|cc| allowed.iter().any(|a| a == cc));
    }
    if filter.exclude_player_class == Some(true) {
        let Some(klass) = klass.filter(|k| !k.is_empty()) else {
            return false;
        };
        if !classes.is_empty() {
            return classes.iter().all(|c| *c != klass && *c != "NEUTRAL");
        }
        return card
            .card_class
            .as_deref()
            .filter(|c| !c.is_empty())
            .is_some_and(|cc| cc != "NEUTRAL" && cc != klass);
    }
    if filter.any_class == Some(true) {
        return true;
    }
    let Some(klass) = klass.filter(|k| !k.is_empty()) else {
        return false;
    };
    if !classes.is_empty() {
        return classes.contains(&klass);
    }
    let Some(cc) = card.card_class.as_deref().filter(|c| !c.is_empty()) else {
        return false;
    };
    if filter.class_only == Some(true) {
        return cc == klass;
    }
    cc == "NEUTRAL" || cc == klass
}

/// 形态 + 职业的完整匹配。
#[must_use]
pub fn card_matches_gen_pool(
    card: &GenPoolCard,
    filter: &GenPoolFilter,
    klass: Option<&str>,
) -> bool {
    if let Some(any) = filter.any.as_deref().filter(|a| !a.is_empty()) {
        // any 子池各自带职业约束（如 SCH_181 手牌 anyClass + 牌库本职业），逐子池整体判定。
        return any
            .iter()
            .any(|sub| card_matches_gen_pool(card, &filter.merged_with(sub), klass));
    }
    card_matches_gen_pool_shape(card, filter) && card_matches_gen_pool_class(card, filter, klass)
}

const FILE: &str = "genPool.json";
/// 规则文件的 schema 标识。
pub const SCHEMA: &str = "hearthmate.rules.genPool/1";

/// 生成池表（`data/rules/genPool.json`）：`generated` 段 + 手写 `manual` 段。
#[derive(Debug, Clone, Default)]
pub struct GenPoolTables {
    generated: IndexMap<String, GenPoolFilter>,
    manual: IndexMap<String, GenPoolFilter>,
    rules: IndexMap<String, GenPoolFilter>,
    generated_src: String,
    generated_verified: String,
    manual_src: String,
    manual_verified: String,
}

/// 来源卡与过滤器显式引用的卡都属于规则表；递归覆盖 OR 子池和互斥分支。
fn rule_card_ids(rules: &IndexMap<String, GenPoolFilter>) -> IndexSet<String> {
    fn collect(filter: &GenPoolFilter, ids: &mut IndexSet<String>) {
        ids.extend(filter.ids.iter().flatten().cloned());
        for sub in filter.any.iter().flatten() {
            collect(sub, ids);
        }
        for branch in filter.branches.iter().flatten() {
            collect(&branch.filter, ids);
        }
    }

    let mut ids = rules.keys().cloned().collect();
    for filter in rules.values() {
        collect(filter, &mut ids);
    }
    ids
}

impl GenPoolTables {
    pub(super) fn load(loader: &mut RuleLoader) -> Self {
        let file = loader.load_rule_file(FILE, SCHEMA);
        let raw = file.as_ref();
        let gen_section = raw.and_then(|v| v.get("generated"));
        let man_section = raw.and_then(|v| v.get("manual"));

        // 段形态不对（整段不是对象）同样留痕（IR2-I2-07）
        loader.object_section(FILE, "generated", gen_section);
        loader.object_section(FILE, "manual", man_section);
        let generated = loader.typed_record::<GenPoolFilter>(
            FILE,
            "generated.rules",
            gen_section.and_then(|v| v.get("rules")),
        );
        let manual = loader.typed_record::<GenPoolFilter>(
            FILE,
            "manual.rules",
            man_section.and_then(|v| v.get("rules")),
        );
        // TS 的 `{ ...GENERATED_GENPOOL, ...MANUAL_GENPOOL }`：同 id 由手写段覆盖，
        // 键序为「生成段原序 + 手写段新增键」。
        let mut rules = generated.clone();
        for (id, filter) in &manual {
            rules.insert(id.clone(), filter.clone());
        }

        let (generated_src, generated_verified) = super::data::src_and_verified(gen_section);
        let (manual_src, manual_verified) = super::data::src_and_verified(man_section);
        Self {
            generated,
            manual,
            rules,
            generated_src: generated_src.unwrap_or_else(|| {
                "HSJSON enUS cards.collectible.json via scripts/build-genpool.mjs".to_owned()
            }),
            generated_verified: generated_verified
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "2026-09-09".to_owned()),
            manual_src: manual_src.unwrap_or_else(|| "HSJSON enUS cards.json".to_owned()),
            manual_verified: manual_verified.unwrap_or_else(|| "2026-09-09".to_owned()),
        }
    }

    /// 由 `scripts/build-genpool.mjs` 从 HSJSON 扫出的声明式生成 / 发现池。
    #[must_use]
    pub fn generated(&self) -> &IndexMap<String, GenPoolFilter> {
        &self.generated
    }

    /// 手写补充规则（对局内集合 / token 固定集）。
    #[must_use]
    pub fn manual(&self) -> &IndexMap<String, GenPoolFilter> {
        &self.manual
    }

    /// 两段合并后的查询表（手写段覆盖同 id 的生成段）。
    #[must_use]
    pub fn rules(&self) -> &IndexMap<String, GenPoolFilter> {
        &self.rules
    }

    /// 查询卡 → 生成池过滤器（id 归一化）。
    ///
    /// IR-A2-01：`CORE_`/`VAN_` 剥前缀后同名不代表同一张卡（如 `CORE_EDR_001`
    /// 呓语魔橱 ≠ `EDR_001` 满怀希望的树妖），先精确 id 查表，查不到再退到剥前缀，
    /// 这样碰撞的两张卡各自按精确 id 登记后就不会互相覆盖。
    #[must_use]
    pub fn gen_pool_of(&self, card_id: &str) -> Option<&GenPoolFilter> {
        self.rules
            .get(card_id)
            .or_else(|| self.rules.get(strip_set_prefix(card_id)))
    }

    /// 规则表登记（C-12）：生成表的核对日期由 `build-genpool.mjs` 写入。
    pub(super) fn rule_tables(&self, game_build: &str) -> Vec<Result<RuleTable, RuleMetaError>> {
        vec![
            rule_table(
                "GENERATED_GENPOOL",
                &self.generated_src,
                &self.generated_verified,
                rule_card_ids(&self.generated),
                None,
                None,
                game_build,
            ),
            rule_table(
                "MANUAL_GENPOOL",
                &self.manual_src,
                &self.manual_verified,
                rule_card_ids(&self.manual),
                None,
                None,
                game_build,
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::{
        card_matches_gen_pool, card_matches_gen_pool_shape, gen_pool_needs_klass, GenPoolCard,
        GenPoolFilter, GenPoolSource, GenPoolTables,
    };

    fn card(class: &str, classes: Option<Vec<&str>>) -> GenPoolCard {
        GenPoolCard {
            id: Some("EX1_001".to_owned()),
            card_type: Some("MINION".to_owned()),
            cost: 3,
            card_class: Some(class.to_owned()),
            classes: classes.map(|c| c.into_iter().map(str::to_owned).collect()),
            ..GenPoolCard::default()
        }
    }

    #[test]
    fn neutral_is_visible_unless_class_only() {
        let f = GenPoolFilter::default();
        assert!(card_matches_gen_pool(
            &card("NEUTRAL", None),
            &f,
            Some("MAGE")
        ));
        let f = GenPoolFilter {
            class_only: Some(true),
            ..GenPoolFilter::default()
        };
        assert!(!card_matches_gen_pool(
            &card("NEUTRAL", None),
            &f,
            Some("MAGE")
        ));
        assert!(card_matches_gen_pool(&card("MAGE", None), &f, Some("MAGE")));
    }

    #[test]
    fn multi_class_cards_do_not_leak_via_neutral_field() {
        let c = card("NEUTRAL", Some(vec!["ROGUE", "WARRIOR"]));
        let f = GenPoolFilter::default();
        assert!(!card_matches_gen_pool(&c, &f, Some("MAGE")));
        assert!(card_matches_gen_pool(&c, &f, Some("ROGUE")));
    }

    #[test]
    fn unknown_class_is_not_guessed() {
        let f = GenPoolFilter::default();
        assert!(!card_matches_gen_pool(&card("NEUTRAL", None), &f, None));
        let f = GenPoolFilter {
            any_class: Some(true),
            ..GenPoolFilter::default()
        };
        assert!(card_matches_gen_pool(&card("NEUTRAL", None), &f, None));
    }

    #[test]
    fn needs_klass_follows_source_and_flags() {
        assert!(gen_pool_needs_klass(&GenPoolFilter::default()));
        assert!(!gen_pool_needs_klass(&GenPoolFilter {
            any_class: Some(true),
            ..GenPoolFilter::default()
        }));
        assert!(!gen_pool_needs_klass(&GenPoolFilter {
            source: Some(GenPoolSource::Died),
            ..GenPoolFilter::default()
        }));
        assert!(gen_pool_needs_klass(&GenPoolFilter {
            source: Some(GenPoolSource::Died),
            class_only: Some(true),
            ..GenPoolFilter::default()
        }));
        assert!(!gen_pool_needs_klass(&GenPoolFilter {
            ids: Some(vec!["EX1_001".to_owned()]),
            ..GenPoolFilter::default()
        }));
    }

    #[test]
    fn exact_ids_normalize_set_prefix() {
        let f = GenPoolFilter {
            ids: Some(vec!["CORE_EX1_001".to_owned()]),
            ..GenPoolFilter::default()
        };
        assert!(card_matches_gen_pool_shape(&card("MAGE", None), &f));
        let mut other = card("MAGE", None);
        other.id = Some("EX1_002".to_owned());
        assert!(!card_matches_gen_pool_shape(&other, &f));

        // 元信息必须登记所有显式引用，不能只登记来源卡；分支下仍可嵌套 any / branches。
        let nested: GenPoolFilter = serde_json::from_value(serde_json::json!({
            "ids": ["DIRECT"],
            "any": [{
                "ids": ["ANY"],
                "branches": [{"label": "nested", "filter": {"ids": ["NESTED"]}}]
            }],
            "branches": [{"label": "shuffleIntoDeck", "filter": {
                "ids": ["BE_153t", "DIRECT"],
                "any": [{"ids": ["INNER_ANY"]}]
            }}]
        }))
        .unwrap();
        let rules: indexmap::IndexMap<_, _> = [("SOURCE".to_owned(), nested)].into_iter().collect();
        let tables = GenPoolTables {
            generated: rules.clone(),
            manual: rules,
            generated_verified: "2026-10-18".to_owned(),
            manual_verified: "2026-10-18".to_owned(),
            ..GenPoolTables::default()
        };
        for table in tables.rule_tables("244584") {
            assert_eq!(
                table.unwrap().ids,
                ["SOURCE", "DIRECT", "ANY", "NESTED", "BE_153t", "INNER_ANY"],
                "generated / manual 都递归收集并去重"
            );
        }
    }
}
