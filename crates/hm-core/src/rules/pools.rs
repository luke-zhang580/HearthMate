//! 墓地机制池与抽牌池规则表。
//!
//! 白名单覆盖「查询墓地的牌」（复活术 / 恩佐斯 / 任何鳍等），不是池内成员本身。
//! 只认表里登记的卡，不按卡名猜：新卡要显式登记。
//!
//! `deckCondition` 段登两类条件卡：“如果你的牌库里没有 X”的 X 是一条 [`DrawPoolFilter`]
//! （[`PoolTables::deck_condition_of`]）；带 `conditionKind` 键的是看对局状态的手牌条件
//! （[`HandCondition`]，[`PoolTables::hand_condition_of`]），判定在 `tracker::condition_hints`。

use indexmap::IndexMap;
#[cfg(any(test, feature = "test-support"))]
use indexmap::IndexSet;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::card_id::strip_set_prefix;
use crate::cards_db::{matches_minion_race, SUPPLEMENT_ACTIONS, SUPPLEMENT_TAGS};

use super::data::RuleLoader;
#[cfg(any(test, feature = "test-support"))]
use super::data::TableSource;
#[cfg(any(test, feature = "test-support"))]
use super::meta::{rule_table, RuleExpect, RuleMetaError, RuleTable};

/// 墓地池种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PoolKind {
    Resurrect,
    Deathrattle,
    Murloc,
    Mech,
    Taunt,
}

impl PoolKind {
    /// 序列化名。
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            PoolKind::Resurrect => "resurrect",
            PoolKind::Deathrattle => "deathrattle",
            PoolKind::Murloc => "murloc",
            PoolKind::Mech => "mech",
            PoolKind::Taunt => "taunt",
        }
    }

    /// 反查；未知种类返回 `None`（脏值丢弃）。
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        [
            PoolKind::Resurrect,
            PoolKind::Deathrattle,
            PoolKind::Murloc,
            PoolKind::Mech,
            PoolKind::Taunt,
        ]
        .into_iter()
        .find(|k| k.as_str() == key)
    }
}

/// 已知抽牌池：从剩余牌库抽取「确定集合」的查询卡的声明式过滤器。
///
/// 不含发现 / 生成；无名称启发式。id 不含 `CORE_` / `VAN_`（查询时归一化）。
///
/// 拒未知键：`"minCosts"` 这类拼错不是丢条目而是**丢约束**——过滤器静默放宽成
/// 「牌库里所有随从」，比没有更坏。反序列化失败的条目由装表处丢弃并留痕。
/// 键名清单见 [`DRAW_POOL_FILTER_KEYS`]（`deckAffect` 平铺同一组键时靠它拒未知键）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DrawPoolFilter {
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub card_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mechanic: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub race: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_cost: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_cost: Option<i64>,
    /// 牌库 attack 精确匹配（如 Crystology 抽 1 攻、Holy Eggbearer 抽 0 攻）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attack: Option<i64>,
    /// 牌库 health 精确匹配（如 Salhet's Pride 抽 1 血随从）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health: Option<i64>,
    /// 至少有一个随从种族（不同类型各抽一只的候选并集）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_race: Option<bool>,
    /// 法术学派精确匹配（如 Herald of Lokholar 抽冰霜法术）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spell_school: Option<String>,
    /// 精确卡牌 id 集（剥 `CORE_` / `VAN_` 后比较），如「抽一张圣契」列出全部圣契。
    ///
    /// 取代原先的 `namePrefix`：卡库按界面语言装卡名，英文前缀比本地化卡名在
    /// 中文界面下恒不命中。过滤器拒未知键，旧写法 `namePrefix` 装表即留痕、整条不用。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ids: Option<Vec<String>>,
    /// OR 子池（如 Countess 的突袭 / 吸血 / 亡语）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub any: Option<Vec<DrawPoolFilter>>,
    /// 稀有度精确匹配（如 The Kingslayers 抽传说牌）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rarity: Option<String>,
    /// `true`：剔除与查询卡同一身份（剥前缀后）的牌，用于「抽一张不同的 / 另一张」。
    /// 缺省不剔除。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclude_self: Option<bool>,
    /// 牌库中「不在起始套牌里」的牌：`true` 只取已知洗入牌，`false` 只取卡组剩余。
    /// 只能由 [`select_draw_pool`] 按来源集合判定，单卡匹配不看它。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_in_initial_deck: Option<bool>,
    /// 只留当前匹配集合中费用最高的牌（并列都留），如「抽你费用最高的随从」。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub highest_cost: Option<bool>,
    /// 只留当前匹配集合中费用最低的牌（并列都留）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lowest_cost: Option<bool>,
    /// `true` 只取中立牌，`false` 只取职业牌（判定见 [`neutral_of`]）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub neutral: Option<bool>,
    /// `true` 只取奇数费，`false` 只取偶数费（按卡库费用）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub odd_cost: Option<bool>,
    /// 牌库清单专用：只留牌库里有两张及以上的牌（剥前缀后同一身份合并计张）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duplicates: Option<bool>,
    /// 牌库清单专用：按张数取费用最高的前 N 张，末档同费的都留（游戏在其中随机）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub highest_cost_copies: Option<i64>,
    /// 牌库清单专用：按张数取费用最低的前 N 张，末档同费的都留。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lowest_cost_copies: Option<i64>,
    /// `true`：只留本侧本局打出过同名牌（剥前缀后比）的，如克罗米 `TIME_103`“抽取你本局使用过的牌的另一张复制”。
    /// 要看打出记录，由 tracker 先筛候选，单卡匹配不看它。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub played_this_game: Option<bool>,
    /// 条件卡专用：`true` 看**起始卡组**（导入卡组的起始张数，不随抽牌 / 洗入变化），如孤胆游侠雷诺 `WW_0700`
    /// 「如果你的套牌里没有相同的牌」（enUS "If your deck started with no duplicates"）、妖术长官 `JAIL_806`
    /// 「如果你的套牌中没有法术牌」（"started with no spells"）——zhCN 用「套牌」指起始卡组，看当前牌库的
    /// 雷诺·杰克逊 `LOE_011` 则是「牌库」。
    /// 只能写在条件卡过滤器顶层，由 tracker 换成起始卡组清单后再按其余键判；抽牌池 / 牌库清单 / 联动规则装表时拒收。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_deck: Option<bool>,
}

/// [`DrawPoolFilter`] 在 JSON 里的全部键名（与结构体同集，单测锁住）。
///
/// `deckAffect.json` 用 `#[serde(flatten)]` 把过滤器平铺进联动规则，serde 的
/// `deny_unknown_fields` 与 `flatten` 不能同用，拒未知键只能按这张表手查。
pub const DRAW_POOL_FILTER_KEYS: [&str; 24] = [
    "type",
    "mechanic",
    "race",
    "cost",
    "minCost",
    "maxCost",
    "attack",
    "health",
    "hasRace",
    "spellSchool",
    "ids",
    "any",
    "rarity",
    "excludeSelf",
    "notInInitialDeck",
    "highestCost",
    "lowestCost",
    "neutral",
    "oddCost",
    "duplicates",
    "highestCostCopies",
    "lowestCostCopies",
    "playedThisGame",
    "startDeck",
];

/// 只能对整个候选集合判定的键（单卡匹配看不到）。手牌来源的联动规则没有这些集合，装表时拒收。
#[must_use]
pub fn uses_set_keys(filter: &DrawPoolFilter) -> bool {
    filter.exclude_self.is_some()
        || filter.not_in_initial_deck.is_some()
        || filter.played_this_game.is_some()
        || filter.highest_cost.is_some()
        || filter.lowest_cost.is_some()
        || uses_deck_list_keys(filter)
        || filter.any.iter().flatten().any(uses_set_keys)
}

/// 要按张数判定、只有牌库清单（[`select_deck_list`]）实现的键，以及只有条件卡认的「看起始卡组」键；
/// 抽牌池与联动规则装表时拒收。
#[must_use]
pub fn uses_deck_list_keys(filter: &DrawPoolFilter) -> bool {
    filter.duplicates.is_some()
        || filter.highest_cost_copies.is_some()
        || filter.lowest_cost_copies.is_some()
        || filter.start_deck.is_some()
        || filter.any.iter().flatten().any(uses_deck_list_keys)
}

/// 手牌来源的联动规则换成生成池过滤器时带不过去的单卡键，装表时拒收。
#[must_use]
pub fn uses_deck_only_card_keys(filter: &DrawPoolFilter) -> bool {
    filter.neutral.is_some()
        || filter.odd_cost.is_some()
        || filter.any.iter().flatten().any(uses_deck_only_card_keys)
}

impl DrawPoolFilter {
    /// 合并父子过滤器：父过滤器去掉 `any` 后，
    /// 被子过滤器里**出现过**的字段覆盖（JSON 里不存在的键不会覆盖父值）。
    #[must_use]
    pub(crate) fn merged_with(&self, sub: &Self) -> Self {
        Self {
            card_type: sub.card_type.clone().or_else(|| self.card_type.clone()),
            mechanic: sub.mechanic.clone().or_else(|| self.mechanic.clone()),
            race: sub.race.clone().or_else(|| self.race.clone()),
            cost: sub.cost.or(self.cost),
            min_cost: sub.min_cost.or(self.min_cost),
            max_cost: sub.max_cost.or(self.max_cost),
            attack: sub.attack.or(self.attack),
            health: sub.health.or(self.health),
            has_race: sub.has_race.or(self.has_race),
            spell_school: sub
                .spell_school
                .clone()
                .or_else(|| self.spell_school.clone()),
            ids: sub.ids.clone().or_else(|| self.ids.clone()),
            // 父的 `any` 被显式清掉；子若自带 `any` 则带上（递归再展开）。
            any: sub.any.clone(),
            rarity: sub.rarity.clone().or_else(|| self.rarity.clone()),
            exclude_self: sub.exclude_self.or(self.exclude_self),
            not_in_initial_deck: sub.not_in_initial_deck.or(self.not_in_initial_deck),
            highest_cost: sub.highest_cost.or(self.highest_cost),
            lowest_cost: sub.lowest_cost.or(self.lowest_cost),
            neutral: sub.neutral.or(self.neutral),
            odd_cost: sub.odd_cost.or(self.odd_cost),
            duplicates: sub.duplicates.or(self.duplicates),
            highest_cost_copies: sub.highest_cost_copies.or(self.highest_cost_copies),
            lowest_cost_copies: sub.lowest_cost_copies.or(self.lowest_cost_copies),
            played_this_game: sub.played_this_game.or(self.played_this_game),
            start_deck: sub.start_deck.or(self.start_deck),
        }
    }
}

/// 声明式过滤器能看到的卡字段（`CardsDb` 卡的子集；`deckAffect` 同口径）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DrawPoolCard {
    /// 卡牌 id（`ids` 过滤器用；缺省时 `ids` 过滤器一律不命中）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub card_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mechanics: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub races: Option<Vec<String>>,
    pub cost: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attack: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spell_school: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rarity: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_class: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub classes: Option<Vec<String>>,
}

/// 卡库卡面投影成抽牌池与联动判定所需字段。
#[must_use]
pub fn draw_pool_card_of(c: &crate::cards_db::CardData) -> DrawPoolCard {
    DrawPoolCard {
        id: Some(c.id.clone()),
        card_type: c.card_type.clone(),
        mechanics: c.mechanics.clone(),
        races: c.races.clone(),
        cost: c.cost,
        attack: c.attack,
        health: c.health,
        spell_school: c.spell_school.clone(),
        name: Some(c.name.clone()),
        rarity: c.rule_rarity(),
        card_class: c.card_class.clone(),
        classes: c.classes.clone(),
    }
}

/// 是否中立牌：`Some(true)` 只属中立，`Some(false)` 属于一个或几个职业，`None` 拿不准（卡库没有职业信息）。
///
/// 多职业牌不算中立牌（`card-support-questions.md` Q23 甲）：`cardClass` 写中立、`classes` 又列了几个职业的
/// （龙争虎斗加基森的三职业牌、通灵学园的双职业牌等），和 `cardClass` 缺省、只列职业的（穿越时空的 `END_*` 等）一样按职业牌算。
#[must_use]
pub fn neutral_of(card: &DrawPoolCard) -> Option<bool> {
    let classes: Vec<&str> = card
        .classes
        .iter()
        .flatten()
        .map(String::as_str)
        .filter(|c| !c.is_empty())
        .collect();
    let only_neutral = classes.iter().all(|c| *c == "NEUTRAL");
    match card.card_class.as_deref().filter(|c| !c.is_empty()) {
        Some("NEUTRAL") => Some(only_neutral),
        Some(_) => Some(false),
        None if classes.is_empty() => None,
        None => Some(only_neutral),
    }
}

/// 按查询卡从候选集合里选抽牌池：单卡条件之外，再处理只能对集合判定的键。
///
/// `initial` 是卡组剩余（起始套牌内），`created` 是已知身份的洗入牌；`created` 为 `None`
/// 表示这一侧没有可靠的来源账，任何分支要求 `notInInitialDeck` 时返回 `None`（未知，不猜）。
/// 费用最高 / 最低按 `any` 的每个分支在各自的匹配集合上求，再取并集。
#[must_use]
pub fn select_draw_pool(
    query_card_id: &str,
    filter: &DrawPoolFilter,
    initial: &[crate::cards_db::CardData],
    created: Option<&[crate::cards_db::CardData]>,
) -> Option<Vec<crate::cards_db::CardData>> {
    let branches: Vec<DrawPoolFilter> = match filter.any.as_deref().filter(|a| !a.is_empty()) {
        Some(any) => any.iter().map(|sub| filter.merged_with(sub)).collect(),
        None => vec![filter.clone()],
    };
    let query = strip_set_prefix(query_card_id);
    let mut keep: Vec<&str> = Vec::new();
    for branch in &branches {
        let pools: [Option<&[crate::cards_db::CardData]>; 2] = match branch.not_in_initial_deck {
            Some(true) => [Some(created?), None],
            Some(false) => [Some(initial), None],
            None => [Some(initial), created],
        };
        let matched: Vec<&crate::cards_db::CardData> = pools
            .into_iter()
            .flatten()
            .flatten()
            .filter(|c| branch.exclude_self != Some(true) || strip_set_prefix(&c.id) != query)
            .filter(|c| card_matches_draw_pool(&draw_pool_card_of(c), branch))
            .collect();
        let bound = match (branch.highest_cost, branch.lowest_cost) {
            (Some(true), _) => matched.iter().map(|c| c.cost).max(),
            (_, Some(true)) => matched.iter().map(|c| c.cost).min(),
            _ => None,
        };
        for c in matched {
            if bound.is_none_or(|b| c.cost == b) && !keep.contains(&c.id.as_str()) {
                keep.push(c.id.as_str());
            }
        }
    }
    let mut out: Vec<crate::cards_db::CardData> = Vec::new();
    for c in initial.iter().chain(created.unwrap_or_default()) {
        if keep.contains(&c.id.as_str()) && !out.iter().any(|x| x.id == c.id) {
            out.push(c.clone());
        }
    }
    Some(out)
}

/// 补充表才有的机制标签（[`SUPPLEMENT_TAGS`] / [`SUPPLEMENT_ACTIONS`]）：补充事实未知的牌上，它们有没有都说不准。
#[must_use]
pub fn is_supplement_mechanic(tag: &str) -> bool {
    SUPPLEMENT_TAGS.contains(&tag) || SUPPLEMENT_ACTIONS.contains(&tag)
}

/// 抽牌池的成员是否取决于补充事实：过滤器（含 `any` 各支）点名补充标签，候选里却有补充事实未知、卡面上没有
/// 这个标签、其余逐张条件都过得了的牌——它可能另带这个标签。“不在起始套牌”“费用最高 / 最低”这类集合条件不看，宁可多判拿不准。
#[must_use]
pub fn draw_pool_depends_on_facts<'a>(
    query_card_id: &str,
    filter: &DrawPoolFilter,
    candidates: impl IntoIterator<Item = &'a crate::cards_db::CardData>,
    facts_unknown: &dyn Fn(&crate::cards_db::CardData) -> bool,
) -> bool {
    let named: Vec<(String, bool, DrawPoolFilter)> = draw_pool_leaves(filter)
        .into_iter()
        .filter_map(|leaf| {
            let tag = leaf
                .mechanic
                .clone()
                .filter(|m| is_supplement_mechanic(m))?;
            let exclude_self = leaf.exclude_self == Some(true);
            let rest = DrawPoolFilter {
                mechanic: None,
                exclude_self: None,
                not_in_initial_deck: None,
                highest_cost: None,
                lowest_cost: None,
                ..leaf
            };
            Some((tag, exclude_self, rest))
        })
        .collect();
    if named.is_empty() {
        return false;
    }
    let query = strip_set_prefix(query_card_id);
    candidates.into_iter().any(|c| {
        facts_unknown(c)
            && named.iter().any(|(tag, exclude_self, rest)| {
                !c.has_mechanic(tag)
                    && !(*exclude_self && strip_set_prefix(&c.id) == query)
                    && card_matches_draw_pool(&draw_pool_card_of(c), rest)
            })
    })
}

/// 把 `any` 展开成各支（子过滤器覆盖父过滤器里出现过的字段，嵌套的 `any` 接着展开）。
fn draw_pool_leaves(filter: &DrawPoolFilter) -> Vec<DrawPoolFilter> {
    match filter.any.as_deref().filter(|a| !a.is_empty()) {
        Some(any) => any
            .iter()
            .flat_map(|sub| draw_pool_leaves(&filter.merged_with(sub)))
            .collect(),
        None => vec![filter.clone()],
    }
}

/// 牌库里的一格：一种牌和它的张数。前一支只随机取走了末档几张时，这一档剩下的牌合成一格：
/// 只知道总张数，不知道剩下的各是哪张。
#[derive(Debug, Clone)]
struct DeckSlot<'a> {
    cards: Vec<&'a crate::cards_db::CardData>,
    count: i64,
}

impl DeckSlot<'_> {
    fn cost(&self) -> i64 {
        self.cards.first().map_or(0, |c| c.cost)
    }
}

struct PickedSlots<'a> {
    candidates: Vec<&'a crate::cards_db::CardData>,
    rest: Vec<DeckSlot<'a>>,
}

/// 牌库清单能判定的过滤器：要按来源、打出记录或按不同卡判定的键（`notInInitialDeck`、`playedThisGame`、
/// `highestCost`、`lowestCost`）不支持，「看起始卡组」（`startDeck`）只有条件卡认（见 `deck_condition_supports`），
/// `any` 的子过滤器里不能有集合键，按张数取最高与取最低不能同时写。
#[must_use]
pub fn deck_list_supports(filter: &DrawPoolFilter) -> bool {
    filter.not_in_initial_deck.is_none()
        && filter.played_this_game.is_none()
        && filter.highest_cost.is_none()
        && filter.lowest_cost.is_none()
        && filter.start_deck.is_none()
        && !(filter.highest_cost_copies.is_some() && filter.lowest_cost_copies.is_some())
        && !filter.any.iter().flatten().any(uses_set_keys)
}

/// 条件卡（“如果你的牌库里 / 套牌里没有 X”）能判定的过滤器：顶层可写 `startDeck`（tracker 据此换成起始卡组清单），
/// 其余同牌库清单，但不能按张数取最高 / 最低。
fn deck_condition_supports(filter: &DrawPoolFilter) -> bool {
    let rest = DrawPoolFilter {
        start_deck: None,
        ..filter.clone()
    };
    deck_list_supports(&rest)
        && rest.highest_cost_copies.is_none()
        && rest.lowest_cost_copies.is_none()
}

fn deck_slots(deck: &[(crate::cards_db::CardData, i64)]) -> Vec<DeckSlot<'_>> {
    deck.iter()
        .filter(|(_, n)| *n > 0)
        .map(|(card, n)| DeckSlot {
            cards: vec![card],
            count: *n,
        })
        .collect()
}

fn pick_slots<'a>(
    query_card_id: &str,
    filter: &DrawPoolFilter,
    slots: &[DeckSlot<'a>],
) -> Option<PickedSlots<'a>> {
    if !deck_list_supports(filter) {
        return None;
    }
    let query = strip_set_prefix(query_card_id);
    let matches = |c: &crate::cards_db::CardData| {
        !(filter.exclude_self == Some(true) && strip_set_prefix(&c.id) == query)
            && card_matches_draw_pool(&draw_pool_card_of(c), filter)
    };
    let mut eligible: Vec<usize> = Vec::new();
    for (i, slot) in slots.iter().enumerate() {
        let hits = slot.cards.iter().filter(|c| matches(c)).count();
        if hits == slot.cards.len() {
            eligible.push(i);
        } else if hits > 0 {
            return None;
        }
    }
    if let Some(want) = filter.duplicates {
        if eligible.iter().any(|&i| slots[i].cards.len() > 1) {
            return None;
        }
        // 同一张牌的 `CORE_X` 与 `X` 两种写法都在时，游戏算不算重复没有证据（`card-support-questions.md` Q16）
        let mut forms: IndexMap<&str, &str> = IndexMap::new();
        for &i in &eligible {
            let id = slots[i].cards[0].id.as_str();
            if forms
                .insert(strip_set_prefix(id), id)
                .is_some_and(|other| other != id)
            {
                return None;
            }
        }
        let mut copies: IndexMap<&str, i64> = IndexMap::new();
        for &i in &eligible {
            *copies
                .entry(strip_set_prefix(&slots[i].cards[0].id))
                .or_default() += slots[i].count;
        }
        eligible.retain(|&i| (copies[strip_set_prefix(&slots[i].cards[0].id)] >= 2) == want);
    }
    let (n, highest) = match (filter.highest_cost_copies, filter.lowest_cost_copies) {
        (Some(n), _) => (n, true),
        (_, Some(n)) => (n, false),
        _ => {
            return Some(PickedSlots {
                candidates: eligible
                    .iter()
                    .flat_map(|&i| slots[i].cards.iter().copied())
                    .collect(),
                rest: slots.to_vec(),
            });
        }
    };
    eligible.sort_by_key(|&i| {
        let cost = slots[i].cost();
        if highest {
            -cost
        } else {
            cost
        }
    });
    let mut need = n.max(0);
    let mut taken: Vec<usize> = Vec::new();
    let mut boundary: Vec<usize> = Vec::new();
    let mut boundary_left = 0;
    let mut candidates = Vec::new();
    let mut k = 0;
    while k < eligible.len() && need > 0 {
        let cost = slots[eligible[k]].cost();
        let level: Vec<usize> = eligible[k..]
            .iter()
            .copied()
            .take_while(|&i| slots[i].cost() == cost)
            .collect();
        k += level.len();
        let total: i64 = level.iter().map(|&i| slots[i].count).sum();
        candidates.extend(level.iter().flat_map(|&i| slots[i].cards.iter().copied()));
        if total <= need {
            need -= total;
            taken.extend(level);
        } else {
            boundary_left = total - need;
            need = 0;
            boundary = level;
        }
    }
    let mut rest: Vec<DeckSlot<'a>> = slots
        .iter()
        .enumerate()
        .filter(|(i, _)| !taken.contains(i) && !boundary.contains(i))
        .map(|(_, slot)| slot.clone())
        .collect();
    if !boundary.is_empty() {
        rest.push(DeckSlot {
            cards: boundary
                .iter()
                .flat_map(|&i| slots[i].cards.iter().copied())
                .collect(),
            count: boundary_left,
        });
    }
    Some(PickedSlots { candidates, rest })
}

/// 按过滤器从牌库里挑牌。`deck` 是牌库里的每种牌和张数（卡组剩余与已知洗入牌按身份合并），
/// 返回顺序同 `deck`；过滤器有牌库清单不支持的键（见 [`deck_list_supports`]）时返回 `None`。
#[must_use]
pub fn select_deck_list(
    query_card_id: &str,
    filter: &DrawPoolFilter,
    deck: &[(crate::cards_db::CardData, i64)],
) -> Option<Vec<crate::cards_db::CardData>> {
    let slots = deck_slots(deck);
    let picked = pick_slots(query_card_id, filter, &slots)?;
    Some(picked.candidates.into_iter().cloned().collect())
}

/// 依次取牌的几支（克洛诺戈尔：你先抽费用最高的两张，对手再抽剩下的牌里费用最低的两张）。
///
/// 后一支看的是前一支取走之后的牌库：整档取走的扣掉；末档同费、游戏随机取走其中几张的，
/// 剩下的张数合成一格，后一支取到这一格时这一档的牌都是候选。剩下的那格里有的牌符合后一支的
/// 单卡条件、有的不符合时拿不准，返回 `None`。
#[must_use]
pub fn select_deck_list_branches(
    query_card_id: &str,
    branches: &[&DrawPoolFilter],
    deck: &[(crate::cards_db::CardData, i64)],
) -> Option<Vec<Vec<crate::cards_db::CardData>>> {
    let mut slots = deck_slots(deck);
    let mut out = Vec::with_capacity(branches.len());
    for filter in branches {
        let picked = pick_slots(query_card_id, filter, &slots)?;
        out.push(picked.candidates.into_iter().cloned().collect());
        slots = picked.rest;
    }
    Some(out)
}

/// 卡是否落在抽牌池过滤器里。
#[must_use]
pub fn card_matches_draw_pool(card: &DrawPoolCard, filter: &DrawPoolFilter) -> bool {
    if let Some(any) = filter.any.as_deref().filter(|a| !a.is_empty()) {
        return any
            .iter()
            .any(|sub| card_matches_draw_pool(card, &filter.merged_with(sub)));
    }
    if filter.card_type.is_some() && card.card_type != filter.card_type {
        return false;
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
    if let Some(ids) = filter.ids.as_deref().filter(|i| !i.is_empty()) {
        let id = card.id.as_deref().map(strip_set_prefix).unwrap_or_default();
        if id.is_empty() || !ids.iter().any(|x| strip_set_prefix(x) == id) {
            return false;
        }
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
    if filter.health.is_some() && card.health != filter.health {
        return false;
    }
    if filter.neutral.is_some() && neutral_of(card) != filter.neutral {
        return false;
    }
    if filter
        .odd_cost
        .is_some_and(|odd| (card.cost.rem_euclid(2) == 1) != odd)
    {
        return false;
    }
    true
}

const FILE: &str = "poolRules.json";
/// 规则文件的 schema 标识。
pub const SCHEMA: &str = "hearthmate.rules.poolRules/1";

/// 牌库清单区块的标题。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeckListTitle {
    /// 抽到后会留在手里的牌（乐坛灾星玛加萨：抽到的法术交给对手）。
    #[serde(rename = "keptAfterDraw")]
    KeptAfterDraw,
}

impl DeckListTitle {
    /// 界面文案键。
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            DeckListTitle::KeptAfterDraw => "pop.keptAfterDraw",
        }
    }
}

/// 牌库清单的一支。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeckListBranch {
    /// 界面按 `pop.pool_<label>` 取文案。
    pub label: String,
    pub filter: DrawPoolFilter,
}

/// 牌库清单：列出牌库里的牌，但不是“抽牌池”——要么标题不同，要么分几支依次取牌。
/// `filter` 与 `branches` 恰好写一个。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeckListRule {
    /// 缺省时界面用抽牌池的标题。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<DeckListTitle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<DrawPoolFilter>,
    /// 依次取牌，见 [`select_deck_list_branches`]。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branches: Option<Vec<DeckListBranch>>,
}

impl DeckListRule {
    fn well_formed(&self) -> bool {
        match (&self.filter, self.branches.as_deref()) {
            (Some(filter), None) => deck_list_supports(filter),
            (None, Some(branches)) if !branches.is_empty() => {
                branches.iter().enumerate().all(|(i, b)| {
                    !b.label.is_empty()
                        && deck_list_supports(&b.filter)
                        && branches[..i].iter().all(|a| a.label != b.label)
                })
            }
            _ => false,
        }
    }
}

/// 手牌条件（`deckCondition` 段里带 `conditionKind` 的条目）：卡文“如果你本局 / 本回合 / 上回合……”
/// “如果你的牌库有 N 张或以上”“如果你起始随从的总消耗为 N”这类看对局状态、不看牌库内容的条件。
/// 只登我方视角能判的；判定与条件区块在 `tracker::condition_hints`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandCondition {
    ExcavatedTwice,
    FiveCorpses,
    TenManaCrystals,
    EquippedWeapon,
    FriendlyMinion(BoardAlly),
    /// 本局打出过另一张同名牌（希尔瓦娜斯的胜利 `CATA_557`）。
    PlayedThisGame,
    /// 本回合施放过该学派（大写）的法术（怨毒焰魔 `CATA_EVENT_002`）。装表目前只收
    /// [`SCHOOL_THIS_TURN_SCHOOLS`] 里的学派，见那里的说明。
    SchoolThisTurn {
        school: String,
    },
    /// 上回合没有打出随从（年迈的荒语者 `MEND_041` / 根心之石 `MEND_043`）。
    LastTurnNoMinion,
    LastTurnSpell,
    /// 牌库有 `min` 张或以上（顽强的防御者 `JAIL_311` / P1CK-P0K3T `JAIL_456`）。
    DeckAtLeast {
        min: i64,
    },
    /// 起始卡组里随从的费用之和恰为 `total`（威拉诺兹 `CATA_213`）。
    StartMinionCost {
        total: i64,
    },
    /// 起始卡组至少有 `min` 种费用（导航员伊莉斯 `TLC_100`）。
    StartDistinctCosts {
        min: i64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardAlly {
    Murloc,
    Mech,
    Treant,
}

impl HandCondition {
    /// 条件不满足时条件区块的标题键（满足时一律 `pop.conditionMet`）。
    #[must_use]
    pub fn title_key(&self) -> &'static str {
        match self {
            HandCondition::ExcavatedTwice => "pop.needsTwoExcavations",
            HandCondition::FiveCorpses => "pop.needsFiveCorpses",
            HandCondition::TenManaCrystals => "pop.needsTenManaCrystals",
            HandCondition::EquippedWeapon => "pop.conditionWeaponRequired",
            HandCondition::FriendlyMinion(BoardAlly::Murloc) => "pop.conditionNeedsMurloc",
            HandCondition::FriendlyMinion(BoardAlly::Mech) => "pop.conditionNeedsMech",
            HandCondition::FriendlyMinion(BoardAlly::Treant) => "pop.conditionNeedsTreant",
            HandCondition::PlayedThisGame => "pop.conditionPlayedThisGame",
            HandCondition::SchoolThisTurn { .. } => "pop.conditionSchoolThisTurn",
            HandCondition::LastTurnSpell => "pop.conditionLastTurnSpell",
            HandCondition::LastTurnNoMinion => "pop.conditionLastTurnMinions",
            HandCondition::DeckAtLeast { .. } => "pop.conditionDeckSize",
            HandCondition::StartMinionCost { .. } => "pop.conditionStartMinionCost",
            HandCondition::StartDistinctCosts { .. } => "pop.conditionStartDistinctCosts",
        }
    }
}

/// `schoolThisTurn` 装表接受的学派（大写）。不满足时的标题键 `pop.conditionSchoolThisTurn` 文案写死「火焰」，
/// 学派没有走变量：登进第二个学派的卡时，先把标题改成带 `{school}` 变量，再往这里加。
/// 写别的学派的条目丢弃并留痕，不会出现数据说冰霜、标题说火焰的区块。
pub const SCHOOL_THIS_TURN_SCHOOLS: [&str; 1] = ["FIRE"];

/// `conditionKind` 的取值（JSON 写法）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum HandConditionKind {
    ExcavatedTwice,
    FiveCorpses,
    TenManaCrystals,
    EquippedWeapon,
    FriendlyMurloc,
    FriendlyMech,
    FriendlyTreant,
    PlayedThisGame,
    SchoolThisTurn,
    LastTurnNoMinion,
    LastTurnSpell,
    DeckAtLeast,
    StartMinionCost,
    StartDistinctCosts,
}

/// 手牌条件条目的 JSON 形状：`conditionKind` + 跟着类型走的参数。拒未知键；
/// 参数与类型不配（缺、多、值不合法）的条目由 [`HandConditionRaw::resolve`] 拒收。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct HandConditionRaw {
    condition_kind: HandConditionKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    school: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    min: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    total: Option<i64>,
}

impl HandConditionRaw {
    /// 学派 / 张数 / 总费用只跟着自己的条件类型出现：`schoolThisTurn` 的 `school` 要在
    /// [`SCHOOL_THIS_TURN_SCHOOLS`] 里（大小写不限），`deckAtLeast` 要正的 `min`，`startMinionCost` 要非负的
    /// `total`，其余不得带参数。
    fn resolve(self) -> Option<HandCondition> {
        let Self {
            condition_kind,
            school,
            min,
            total,
        } = self;
        match (condition_kind, school, min, total) {
            (HandConditionKind::ExcavatedTwice, None, None, None) => {
                Some(HandCondition::ExcavatedTwice)
            }
            (HandConditionKind::FiveCorpses, None, None, None) => Some(HandCondition::FiveCorpses),
            (HandConditionKind::TenManaCrystals, None, None, None) => {
                Some(HandCondition::TenManaCrystals)
            }
            (HandConditionKind::EquippedWeapon, None, None, None) => {
                Some(HandCondition::EquippedWeapon)
            }
            (HandConditionKind::FriendlyMurloc, None, None, None) => {
                Some(HandCondition::FriendlyMinion(BoardAlly::Murloc))
            }
            (HandConditionKind::FriendlyMech, None, None, None) => {
                Some(HandCondition::FriendlyMinion(BoardAlly::Mech))
            }
            (HandConditionKind::FriendlyTreant, None, None, None) => {
                Some(HandCondition::FriendlyMinion(BoardAlly::Treant))
            }
            (HandConditionKind::PlayedThisGame, None, None, None) => {
                Some(HandCondition::PlayedThisGame)
            }
            (HandConditionKind::SchoolThisTurn, Some(school), None, None)
                if SCHOOL_THIS_TURN_SCHOOLS
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case(&school)) =>
            {
                Some(HandCondition::SchoolThisTurn {
                    school: school.to_uppercase(),
                })
            }
            (HandConditionKind::LastTurnSpell, None, None, None) => {
                Some(HandCondition::LastTurnSpell)
            }
            (HandConditionKind::LastTurnNoMinion, None, None, None) => {
                Some(HandCondition::LastTurnNoMinion)
            }
            (HandConditionKind::DeckAtLeast, None, Some(min), None) if min > 0 => {
                Some(HandCondition::DeckAtLeast { min })
            }
            (HandConditionKind::StartMinionCost, None, None, Some(total)) if total >= 0 => {
                Some(HandCondition::StartMinionCost { total })
            }
            (HandConditionKind::StartDistinctCosts, None, Some(min), None) if min > 0 => {
                Some(HandCondition::StartDistinctCosts { min })
            }
            _ => None,
        }
    }
}

/// `deckCondition.rules` 按键分成两张子表：带 `conditionKind` 的是手牌条件，其余是牌库过滤器。
/// 段不是对象时留痕一次，两张子表都按缺席处理。
fn split_condition_rules(
    loader: &mut RuleLoader,
    raw: Option<&Value>,
) -> (Option<Value>, Option<Value>) {
    let Some(map) = loader.object_section(FILE, "deckCondition.rules", raw) else {
        return (None, None);
    };
    let (hand, deck): (
        serde_json::Map<String, Value>,
        serde_json::Map<String, Value>,
    ) = map
        .iter()
        .map(|(id, value)| (id.clone(), value.clone()))
        .partition(|(_, value)| value.get("conditionKind").is_some());
    (Some(Value::Object(deck)), Some(Value::Object(hand)))
}

/// 墓地池 + 抽牌池 + 牌库清单 + 条件卡四张表（`data/rules/poolRules.json`）。
#[derive(Debug, Clone, Default)]
pub struct PoolTables {
    pool_rules: IndexMap<String, PoolKind>,
    draw_pool_rules: IndexMap<String, DrawPoolFilter>,
    deck_list_rules: IndexMap<String, DeckListRule>,
    deck_condition_rules: IndexMap<String, DrawPoolFilter>,
    /// `deckCondition` 段里的手牌条件（与 `deck_condition_rules` 不重键）。
    hand_condition_rules: IndexMap<String, HandCondition>,
    /// 四段各自的登记头；文件没装上时为 `None`：表不登记。
    #[cfg(any(test, feature = "test-support"))]
    sources: Option<PoolSources>,
}

/// `poolRules.json` 四段的登记头（`pool` / `drawPool` / `deckList` / `deckCondition`）。
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Default)]
struct PoolSources {
    pool: TableSource,
    draw: TableSource,
    list: TableSource,
    condition: TableSource,
}

impl PoolTables {
    pub(super) fn load(loader: &mut RuleLoader) -> Self {
        let file = loader.load_rule_file(FILE, SCHEMA);
        let raw = file.as_ref();
        let pool_section = raw.and_then(|v| v.get("pool"));
        let draw_section = raw.and_then(|v| v.get("drawPool"));
        let list_section = raw.and_then(|v| v.get("deckList"));
        let condition_section = raw.and_then(|v| v.get("deckCondition"));
        // 段形态不对（整段不是对象）同样留痕
        loader.object_section(FILE, "pool", pool_section);
        loader.object_section(FILE, "drawPool", draw_section);
        loader.object_section(FILE, "deckList", list_section);
        loader.object_section(FILE, "deckCondition", condition_section);

        // 未知池种类一律丢弃：错的池比没有更坏。丢弃要留痕。
        let mut pool_rules: IndexMap<String, PoolKind> = IndexMap::new();
        if let Some(map) = loader.object_section(
            FILE,
            "pool.rules",
            pool_section.and_then(|v| v.get("rules")),
        ) {
            for (id, value) in map {
                match value.as_str().and_then(PoolKind::from_key) {
                    Some(kind) => {
                        pool_rules.insert(id.clone(), kind);
                    }
                    None => loader.note(FILE, format!("墓地池 {id} 的种类 {value} 未知，已丢弃")),
                }
            }
        }
        let mut draw_pool_rules = loader.typed_record::<DrawPoolFilter>(
            FILE,
            "drawPool.rules",
            draw_section.and_then(|v| v.get("rules")),
        );
        draw_pool_rules.retain(|id, filter| {
            let ok = !uses_deck_list_keys(filter);
            if !ok {
                loader.note(
                    FILE,
                    format!("抽牌池 {id} 用了只有牌库清单支持的键，已丢弃"),
                );
            }
            ok
        });
        let mut deck_list_rules = loader.typed_record::<DeckListRule>(
            FILE,
            "deckList.rules",
            list_section.and_then(|v| v.get("rules")),
        );
        deck_list_rules.retain(|id, rule| {
            let ok = rule.well_formed();
            if !ok {
                loader.note(
                    FILE,
                    format!("牌库清单 {id} 须恰好写 filter 或 branches 之一，过滤器只能用牌库清单支持的键，已丢弃"),
                );
            }
            ok
        });
        let (deck_rules, hand_rules) =
            split_condition_rules(loader, condition_section.and_then(|v| v.get("rules")));
        let mut deck_condition_rules =
            loader.typed_record::<DrawPoolFilter>(FILE, "deckCondition.rules", deck_rules.as_ref());
        deck_condition_rules.retain(|id, filter| {
            let ok = deck_condition_supports(filter);
            if !ok {
                loader.note(FILE, format!("条件卡 {id} 的过滤器用了不支持的键，已丢弃"));
            }
            ok
        });
        let mut hand_condition_rules: IndexMap<String, HandCondition> = IndexMap::new();
        for (id, raw) in loader.typed_record::<HandConditionRaw>(
            FILE,
            "deckCondition.rules",
            hand_rules.as_ref(),
        ) {
            match raw.resolve() {
                Some(rule) => {
                    hand_condition_rules.insert(id, rule);
                }
                None => loader.note(
                    FILE,
                    format!("条件卡 {id} 的手牌条件参数与 conditionKind 不配，已丢弃"),
                ),
            }
        }

        if raw.is_some() {
            loader.verified_noted(FILE, Some("pool"), pool_section);
            loader.verified_noted(FILE, Some("drawPool"), draw_section);
            loader.verified_noted(FILE, Some("deckList"), list_section);
            loader.verified_noted(FILE, Some("deckCondition"), condition_section);
        }
        Self {
            pool_rules,
            draw_pool_rules,
            deck_list_rules,
            deck_condition_rules,
            hand_condition_rules,
            #[cfg(any(test, feature = "test-support"))]
            sources: raw.map(|doc| PoolSources {
                pool: TableSource::of(doc, pool_section),
                draw: TableSource::of(doc, draw_section),
                list: TableSource::of(doc, list_section),
                condition: TableSource::of(doc, condition_section),
            }),
        }
    }

    /// 墓地池查询卡 → 池种类。
    #[must_use]
    pub fn pool_rules(&self) -> &IndexMap<String, PoolKind> {
        &self.pool_rules
    }

    /// 查询卡 → 抽牌池过滤器：先查精确 id，再查剥前缀后的 id。
    /// 只有复刻身份、没有原版的卡（`CORE_EDR_003`）只能按精确 id 登记。
    #[must_use]
    pub fn draw_pool_of(&self, card_id: &str) -> Option<&DrawPoolFilter> {
        self.draw_pool_rules
            .get(card_id)
            .or_else(|| self.draw_pool_rules.get(strip_set_prefix(card_id)))
    }

    /// 查询卡 → 牌库清单：先查精确 id，再查剥前缀后的 id。
    #[must_use]
    pub fn deck_list_of(&self, card_id: &str) -> Option<&DeckListRule> {
        self.deck_list_rules
            .get(card_id)
            .or_else(|| self.deck_list_rules.get(strip_set_prefix(card_id)))
    }

    /// 查询卡 → “如果你的牌库里没有 X”的 X：先查精确 id，再查剥前缀后的 id。
    #[must_use]
    pub fn deck_condition_of(&self, card_id: &str) -> Option<&DrawPoolFilter> {
        self.deck_condition_rules
            .get(card_id)
            .or_else(|| self.deck_condition_rules.get(strip_set_prefix(card_id)))
    }

    /// 查询卡 → 手牌条件（[`HandCondition`]）：先查精确 id，再查剥前缀后的 id。
    #[must_use]
    pub fn hand_condition_of(&self, card_id: &str) -> Option<&HandCondition> {
        self.hand_condition_rules
            .get(card_id)
            .or_else(|| self.hand_condition_rules.get(strip_set_prefix(card_id)))
    }

    /// 本模块规则表登记：查询卡都是随从 / 法术 / 武器 / 英雄牌；池按条件算出的成员不在表里，过滤器点名的卡
    /// 另登记一张。两类条件卡同登 `DECK_CONDITION_RULES`。
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn rule_tables(&self) -> Vec<Result<RuleTable, RuleMetaError>> {
        let Some(sources) = &self.sources else {
            return Vec::new();
        };
        let mut named = IndexSet::new();
        for filter in self.draw_pool_rules.values() {
            draw_filter_ids(filter, &mut named);
        }
        vec![
            rule_table(
                "POOL_RULES",
                &sources.pool.src,
                &sources.pool.verified,
                self.pool_rules.keys().cloned(),
                Some(RuleExpect::types(&["MINION", "SPELL"])),
                &sources.pool.game_build,
            ),
            rule_table(
                "DRAW_POOL_RULES",
                &sources.draw.src,
                &sources.draw.verified,
                self.draw_pool_rules.keys().cloned(),
                Some(RuleExpect::types(&[
                    "MINION",
                    "SPELL",
                    "WEAPON",
                    "HERO",
                    "LOCATION",
                    "HERO_POWER",
                ])),
                &sources.draw.game_build,
            ),
            rule_table(
                "DRAW_POOL_NAMED_IDS",
                &sources.draw.src,
                &sources.draw.verified,
                named,
                None,
                &sources.draw.game_build,
            ),
            rule_table(
                "DECK_LIST_RULES",
                &sources.list.src,
                &sources.list.verified,
                self.deck_list_rules.keys().cloned(),
                Some(RuleExpect::types(&["MINION", "SPELL"])),
                &sources.list.game_build,
            ),
            // 孤胆游侠雷诺 `WW_0700` 是英雄牌（"If your deck started with no duplicates"）
            rule_table(
                "DECK_CONDITION_RULES",
                &sources.condition.src,
                &sources.condition.verified,
                self.deck_condition_rules
                    .keys()
                    .chain(self.hand_condition_rules.keys())
                    .cloned(),
                Some(RuleExpect::types(&[
                    "MINION", "SPELL", "WEAPON", "LOCATION", "HERO",
                ])),
                &sources.condition.game_build,
            ),
        ]
    }
}

/// 抽牌池过滤器点名的卡（`ids`，含 OR 子池）：同来源卡一样登记，补丁日写错时对照夹具会红。
#[cfg(any(test, feature = "test-support"))]
pub(super) fn draw_filter_ids(filter: &DrawPoolFilter, out: &mut IndexSet<String>) {
    out.extend(filter.ids.iter().flatten().cloned());
    for sub in filter.any.iter().flatten() {
        draw_filter_ids(sub, out);
    }
}

#[cfg(test)]
mod tests {
    use super::{card_matches_draw_pool, DrawPoolCard, DrawPoolFilter};

    fn beast(cost: i64) -> DrawPoolCard {
        DrawPoolCard {
            card_type: Some("MINION".to_owned()),
            races: Some(vec!["BEAST".to_owned()]),
            cost,
            ..DrawPoolCard::default()
        }
    }

    #[test]
    fn filters_apply_all_fields() {
        let f = DrawPoolFilter {
            card_type: Some("MINION".to_owned()),
            race: Some("BEAST".to_owned()),
            max_cost: Some(3),
            ..DrawPoolFilter::default()
        };
        assert!(card_matches_draw_pool(&beast(3), &f));
        assert!(!card_matches_draw_pool(&beast(4), &f));
    }

    #[test]
    fn any_sub_pools_inherit_parent_fields() {
        let f = DrawPoolFilter {
            card_type: Some("MINION".to_owned()),
            any: Some(vec![
                DrawPoolFilter {
                    race: Some("BEAST".to_owned()),
                    ..DrawPoolFilter::default()
                },
                DrawPoolFilter {
                    race: Some("MURLOC".to_owned()),
                    ..DrawPoolFilter::default()
                },
            ]),
            ..DrawPoolFilter::default()
        };
        assert!(card_matches_draw_pool(&beast(2), &f));
        let mut spell = beast(2);
        spell.card_type = Some("SPELL".to_owned());
        assert!(!card_matches_draw_pool(&spell, &f));
    }

    /// `ids` 按剥前缀后的 id 比，与卡名（界面语言）无关；旧写法 `namePrefix` 不再认。
    #[test]
    fn exact_ids_ignore_names_and_normalize_prefix() {
        let f = DrawPoolFilter {
            ids: Some(vec!["BT_011".to_owned()]),
            ..DrawPoolFilter::default()
        };
        let mut card = beast(1);
        card.name = Some("正义圣契".to_owned());
        card.id = Some("CORE_BT_011".to_owned());
        assert!(card_matches_draw_pool(&card, &f));
        card.id = Some("BT_024".to_owned());
        assert!(!card_matches_draw_pool(&card, &f));
        card.id = None;
        assert!(!card_matches_draw_pool(&card, &f), "没有 id 的卡不命中 ids");
        let legacy: Result<DrawPoolFilter, _> =
            serde_json::from_value(serde_json::json!({ "namePrefix": "Libram of" }));
        assert!(legacy.is_err(), "namePrefix 已退役，装表时按未知键拒收");
    }

    /// [`super::DRAW_POOL_FILTER_KEYS`] 与结构体的序列化键同集（新增字段忘了加会红）。
    #[test]
    fn draw_pool_filter_keys_match_the_struct() {
        let full = DrawPoolFilter {
            card_type: Some("MINION".to_owned()),
            mechanic: Some("TAUNT".to_owned()),
            race: Some("BEAST".to_owned()),
            cost: Some(1),
            min_cost: Some(1),
            max_cost: Some(2),
            attack: Some(1),
            health: Some(1),
            has_race: Some(true),
            spell_school: Some("FIRE".to_owned()),
            ids: Some(vec!["X".to_owned()]),
            any: Some(Vec::new()),
            rarity: Some("LEGENDARY".to_owned()),
            exclude_self: Some(true),
            not_in_initial_deck: Some(true),
            highest_cost: Some(true),
            lowest_cost: Some(true),
            neutral: Some(true),
            odd_cost: Some(true),
            duplicates: Some(true),
            highest_cost_copies: Some(2),
            lowest_cost_copies: Some(2),
            played_this_game: Some(true),
            start_deck: Some(true),
        };
        let value = serde_json::to_value(&full).expect("序列化不应失败");
        let mut got: Vec<&str> = value
            .as_object()
            .expect("应是对象")
            .keys()
            .map(String::as_str)
            .collect();
        got.sort_unstable();
        let mut want = super::DRAW_POOL_FILTER_KEYS.to_vec();
        want.sort_unstable();
        assert_eq!(got, want);
    }

    fn card(id: &str, card_type: &str, cost: i64) -> crate::cards_db::CardData {
        crate::cards_db::CardData {
            id: id.to_owned(),
            card_type: Some(card_type.to_owned()),
            cost,
            ..crate::cards_db::CardData::default()
        }
    }

    fn ids(cards: &[crate::cards_db::CardData]) -> Vec<&str> {
        cards.iter().map(|c| c.id.as_str()).collect()
    }

    /// `card-support-questions.md` Q21：没有稀有度、带传说边框的衍生牌（如阿古斯传送门 `TIME_020t2`）按传说牌算，
    /// 抽牌池与生成池同口径；有稀有度的只看稀有度。
    #[test]
    fn rarity_less_elite_cards_count_as_legendary() {
        let legendary: DrawPoolFilter =
            serde_json::from_value(serde_json::json!({ "rarity": "LEGENDARY" })).expect("过滤器");
        let token = crate::cards_db::CardData {
            elite: true,
            ..card("TIME_020t2", "SPELL", 2)
        };
        let epic = crate::cards_db::CardData {
            rarity: Some("EPIC".to_owned()),
            elite: true,
            ..card("E_1", "MINION", 3)
        };
        let plain = card("T_1", "SPELL", 1);
        let hits = |c: &crate::cards_db::CardData| {
            card_matches_draw_pool(&super::draw_pool_card_of(c), &legendary)
        };
        assert!(hits(&token));
        assert!(!hits(&epic));
        assert!(!hits(&plain));
        let gen =
            |c: &crate::cards_db::CardData| super::super::gen_pool::gen_pool_card_of(c).rarity;
        assert_eq!(gen(&token).as_deref(), Some("LEGENDARY"));
        assert_eq!(gen(&epic).as_deref(), Some("EPIC"));
        assert_eq!(gen(&plain), None);
    }

    /// 集合键：最高 / 最低费按分支各自求（并列都留），排除自身按剥前缀身份，
    /// 来源账缺失时要求「不在起始套牌」的查询返回未知。
    #[test]
    fn select_draw_pool_applies_set_keys_per_branch() {
        use super::select_draw_pool;
        let initial = vec![
            card("M1", "MINION", 1),
            card("M5", "MINION", 5),
            card("M5B", "MINION", 5),
            card("S9", "SPELL", 9),
            card("QUERY", "SPELL", 2),
        ];
        let created = vec![card("C3", "SPELL", 3)];
        let parse = |v: serde_json::Value| -> DrawPoolFilter {
            serde_json::from_value(v).expect("过滤器应能反序列化")
        };
        let highest_minion = parse(serde_json::json!({ "type": "MINION", "highestCost": true }));
        let got = select_draw_pool("QUERY", &highest_minion, &initial, Some(&created));
        assert_eq!(got.as_deref().map(ids), Some(vec!["M5", "M5B"]));
        let both_ends =
            parse(serde_json::json!({ "any": [{ "lowestCost": true }, { "highestCost": true }] }));
        let got = select_draw_pool("QUERY", &both_ends, &initial, Some(&created));
        assert_eq!(got.as_deref().map(ids), Some(vec!["M1", "S9"]));
        let other_spell = parse(serde_json::json!({ "type": "SPELL", "excludeSelf": true }));
        let got = select_draw_pool("CORE_QUERY", &other_spell, &initial, Some(&created));
        assert_eq!(got.as_deref().map(ids), Some(vec!["S9", "C3"]));
        let created_only = parse(serde_json::json!({ "notInInitialDeck": true }));
        let got = select_draw_pool("QUERY", &created_only, &initial, Some(&created));
        assert_eq!(got.as_deref().map(ids), Some(vec!["C3"]));
        assert_eq!(
            select_draw_pool("QUERY", &created_only, &initial, None),
            None
        );
        let started = parse(serde_json::json!({ "type": "SPELL", "notInInitialDeck": false }));
        let got = select_draw_pool("QUERY", &started, &initial, None);
        assert_eq!(got.as_deref().map(ids), Some(vec!["S9", "QUERY"]));
        let empty: Vec<crate::cards_db::CardData> = Vec::new();
        let got = select_draw_pool("QUERY", &highest_minion, &empty, Some(&empty));
        assert_eq!(got.as_deref().map(ids), Some(Vec::new()));
    }

    /// 只有点名补充标签的分支、卡面上没有这个标签、其余条件过得了的未知牌才让抽牌池拿不准。
    #[test]
    fn draw_pool_depends_on_facts_only_through_supplement_tags() {
        use super::draw_pool_depends_on_facts;
        let parse = |v: serde_json::Value| -> DrawPoolFilter {
            serde_json::from_value(v).expect("过滤器应能反序列化")
        };
        let mut native = card("NATIVE", "MINION", 2);
        native.mechanics = Some(vec!["COMBO".into()]);
        let cards = vec![card("NEW", "MINION", 2), card("QUERY", "SPELL", 1), native];
        let unknown = |ids: &'static [&'static str]| {
            move |c: &crate::cards_db::CardData| ids.contains(&c.id.as_str())
        };
        let combo = parse(serde_json::json!({ "mechanic": "COMBO" }));
        assert!(draw_pool_depends_on_facts(
            "Q",
            &combo,
            &cards,
            &unknown(&["NEW"])
        ));
        assert!(
            !draw_pool_depends_on_facts("Q", &combo, &cards, &unknown(&["NATIVE"])),
            "卡面上已有这个标签"
        );
        let taunt = parse(serde_json::json!({ "mechanic": "TAUNT" }));
        assert!(
            !draw_pool_depends_on_facts("Q", &taunt, &cards, &unknown(&["NEW"])),
            "TAUNT 是原生标签"
        );
        let combo_spell = parse(serde_json::json!({ "type": "SPELL", "mechanic": "COMBO" }));
        assert!(
            !draw_pool_depends_on_facts("Q", &combo_spell, &cards, &unknown(&["NEW"])),
            "其余条件已排除"
        );
        let other =
            parse(serde_json::json!({ "excludeSelf": true, "any": [{ "mechanic": "COMBO" }] }));
        assert!(
            !draw_pool_depends_on_facts("QUERY", &other, &cards, &unknown(&["QUERY"])),
            "排除自身"
        );
        assert!(draw_pool_depends_on_facts(
            "Q",
            &other,
            &cards,
            &unknown(&["QUERY"])
        ));
    }

    fn classed(card_class: Option<&str>, classes: &[&str]) -> DrawPoolCard {
        DrawPoolCard {
            card_class: card_class.map(str::to_owned),
            classes: (!classes.is_empty())
                .then(|| classes.iter().map(|c| (*c).to_owned()).collect()),
            ..beast(1)
        }
    }

    /// 只属中立的才算中立；`cardClass` 写中立又列了几个职业的和只列职业的一样按职业牌（`card-support-questions.md` Q23 甲）。
    #[test]
    fn neutral_cards_are_read_from_class_fields() {
        use super::neutral_of;
        assert_eq!(neutral_of(&classed(Some("NEUTRAL"), &[])), Some(true));
        assert_eq!(neutral_of(&classed(Some("PALADIN"), &[])), Some(false));
        assert_eq!(
            neutral_of(&classed(Some("ROGUE"), &["ROGUE", "MAGE"])),
            Some(false)
        );
        assert_eq!(
            neutral_of(&classed(None, &["DEATHKNIGHT", "ROGUE"])),
            Some(false)
        );
        assert_eq!(
            neutral_of(&classed(Some("NEUTRAL"), &["HUNTER", "PALADIN", "WARRIOR"])),
            Some(false)
        );
        assert_eq!(neutral_of(&classed(None, &[])), None);
        let neutral = DrawPoolFilter {
            neutral: Some(true),
            ..DrawPoolFilter::default()
        };
        assert!(card_matches_draw_pool(
            &classed(Some("NEUTRAL"), &[]),
            &neutral
        ));
        assert!(!card_matches_draw_pool(
            &classed(Some("NEUTRAL"), &["HUNTER", "PALADIN"]),
            &neutral
        ));
        let even = DrawPoolFilter {
            odd_cost: Some(false),
            ..DrawPoolFilter::default()
        };
        assert!(
            card_matches_draw_pool(&beast(0), &even) && card_matches_draw_pool(&beast(4), &even)
        );
        assert!(!card_matches_draw_pool(&beast(3), &even));
    }

    fn deck(rows: &[(&str, &str, i64, i64)]) -> Vec<(crate::cards_db::CardData, i64)> {
        rows.iter()
            .map(|(id, card_type, cost, n)| (card(id, card_type, *cost), *n))
            .collect()
    }

    /// “有重复”数的是同一张牌的张数；同一张牌的 `CORE_X` 与 `X` 都在时拿不准算不算重复，整块不出
    /// （`card-support-questions.md` Q16）；单卡条件与排除同名照常。
    #[test]
    fn deck_list_duplicates_hide_when_both_prefix_forms_are_in_the_deck() {
        use super::select_deck_list;
        let dupes = DrawPoolFilter {
            duplicates: Some(true),
            ..DrawPoolFilter::default()
        };
        let plain = deck(&[
            ("M1", "MINION", 1, 2),
            ("S2", "SPELL", 2, 1),
            ("CORE_S3", "SPELL", 3, 2),
        ]);
        let got = select_deck_list("LOE_011", &dupes, &plain);
        assert_eq!(got.as_deref().map(ids), Some(vec!["M1", "CORE_S3"]));
        let d = deck(&[
            ("M1", "MINION", 1, 2),
            ("S2", "SPELL", 2, 1),
            ("CORE_S2", "SPELL", 2, 1),
            ("M3", "MINION", 3, 1),
        ]);
        assert_eq!(select_deck_list("LOE_011", &dupes, &d), None);
        let minions = DrawPoolFilter {
            card_type: Some("MINION".to_owned()),
            ..DrawPoolFilter::default()
        };
        let got = select_deck_list("TIME_449", &minions, &d);
        assert_eq!(got.as_deref().map(ids), Some(vec!["M1", "M3"]));
        let unsupported = DrawPoolFilter {
            highest_cost: Some(true),
            ..DrawPoolFilter::default()
        };
        assert_eq!(select_deck_list("X", &unsupported, &d), None);
    }

    /// 克洛诺戈尔：你先抽费用最高的两张、对手再抽剩下的里费用最低的两张，按张数取、末档同费都列。
    #[test]
    fn chronogor_branches_take_from_what_is_left() {
        use super::select_deck_list_branches;
        let highest = DrawPoolFilter {
            highest_cost_copies: Some(2),
            ..DrawPoolFilter::default()
        };
        let lowest = DrawPoolFilter {
            lowest_cost_copies: Some(2),
            ..DrawPoolFilter::default()
        };
        let both = [&highest, &lowest];
        let pick = |rows: &[(&str, &str, i64, i64)]| -> Vec<Vec<String>> {
            select_deck_list_branches("TIME_032", &both, &deck(rows))
                .expect("应能判定")
                .iter()
                .map(|b| b.iter().map(|c| c.id.clone()).collect())
                .collect()
        };
        // `card-support-questions.md` Q16 的例子：A 一定被你抽走，B、C 二选一；对手抽走两张 D，E 不在其中
        let got = pick(&[
            ("A", "MINION", 10, 1),
            ("B", "MINION", 8, 1),
            ("C", "SPELL", 8, 1),
            ("D", "SPELL", 1, 2),
            ("E", "SPELL", 3, 1),
        ]);
        assert_eq!(got, [vec!["A", "B", "C"], vec!["D"]]);
        // 你从两张 B 里随机抽走一张，剩下那张 B 是对手的第二张
        let got = pick(&[
            ("A", "MINION", 9, 1),
            ("B", "MINION", 5, 2),
            ("C", "SPELL", 1, 1),
        ]);
        assert_eq!(got, [vec!["A", "B"], vec!["C", "B"]]);
        // 三张同费：你随机抽走两张，剩下的那张归对手，可能是其中任何一张
        let got = pick(&[
            ("X", "MINION", 5, 1),
            ("Y", "MINION", 5, 1),
            ("Z", "MINION", 5, 1),
        ]);
        assert_eq!(got, [vec!["X", "Y", "Z"], vec!["X", "Y", "Z"]]);
        let got = pick(&[("X", "MINION", 5, 1)]);
        assert_eq!(got, [vec!["X"], Vec::<&str>::new()]);
        // 剩下的那格里有的符合后一支条件、有的不符合：拿不准
        let minion_low = DrawPoolFilter {
            card_type: Some("MINION".to_owned()),
            lowest_cost_copies: Some(1),
            ..DrawPoolFilter::default()
        };
        let mixed = deck(&[("M", "MINION", 5, 1), ("S", "SPELL", 5, 1)]);
        assert_eq!(
            select_deck_list_branches("X", &[&highest, &minion_low], &mixed).map(|b| b.len()),
            Some(2)
        );
        let one = DrawPoolFilter {
            highest_cost_copies: Some(1),
            ..DrawPoolFilter::default()
        };
        assert_eq!(
            select_deck_list_branches("X", &[&one, &minion_low], &mixed),
            None
        );
    }

    /// 只有牌库清单支持的键写进抽牌池会被丢弃；牌库清单与条件卡的形态不对同样丢弃并留痕；
    /// 「看起始卡组」只有条件卡的顶层认。
    #[test]
    fn deck_list_keys_stay_in_deck_lists() {
        let mut texts = indexmap::IndexMap::new();
        texts.insert(
            super::FILE.to_owned(),
            serde_json::json!({
                "schema": super::SCHEMA,
                "pool": { "src": "t", "verified": "2026-11-07", "rules": {} },
                "drawPool": { "src": "t", "verified": "2026-11-07", "rules": {
                    "OK_1": { "type": "MINION", "neutral": true },
                    "BAD_1": { "duplicates": true },
                    "BAD_6": { "type": "SPELL", "startDeck": true }
                } },
                "deckList": { "src": "t", "verified": "2026-11-07", "rules": {
                    "OK_2": { "title": "keptAfterDraw", "filter": { "type": "MINION" } },
                    "BAD_2": { "filter": { "type": "MINION" }, "branches": [] },
                    "BAD_3": { "filter": { "highestCost": true } },
                    "BAD_4": { "branches": [
                        { "label": "a", "filter": {} },
                        { "label": "a", "filter": {} }
                    ] },
                    "BAD_7": { "filter": { "startDeck": true, "type": "SPELL" } }
                } },
                "deckCondition": { "src": "t", "verified": "2026-11-07", "rules": {
                    "OK_3": { "oddCost": false },
                    "OK_4": { "startDeck": true, "duplicates": true },
                    "BAD_5": { "lowestCostCopies": 2 },
                    "BAD_8": { "any": [{ "startDeck": true }, { "type": "SPELL" }] }
                } }
            })
            .to_string(),
        );
        let mut loader = crate::rules::data::RuleLoader::from_texts(texts);
        let t = super::PoolTables::load(&mut loader);
        assert!(t.draw_pool_of("OK_1").is_some());
        for id in ["BAD_1", "BAD_6"] {
            assert!(t.draw_pool_of(id).is_none(), "{id}");
        }
        assert!(t.deck_list_of("OK_2").is_some());
        for id in ["BAD_2", "BAD_3", "BAD_4", "BAD_7"] {
            assert!(t.deck_list_of(id).is_none(), "{id}");
        }
        assert!(t.deck_condition_of("CORE_OK_3").is_some());
        assert_eq!(
            t.deck_condition_of("OK_4"),
            Some(&DrawPoolFilter {
                start_deck: Some(true),
                duplicates: Some(true),
                ..DrawPoolFilter::default()
            })
        );
        for id in ["BAD_5", "BAD_8"] {
            assert!(t.deck_condition_of(id).is_none(), "{id}");
        }
        assert_eq!(loader.issues().len(), 8, "{:?}", loader.issues());
    }

    /// 手牌条件（带 `conditionKind`）与牌库过滤器同登 `deckCondition` 段、各入各表、同登一张规则表；
    /// 参数与类型不配、未知键、未知类型的条目丢弃并留痕，学派归一成大写；`schoolThisTurn` 目前只收 `FIRE`
    /// （标题写死「火焰」），别的学派丢弃并留痕。
    #[test]
    fn hand_conditions_split_from_deck_filters() {
        use super::HandCondition;
        let mut texts = indexmap::IndexMap::new();
        texts.insert(
            super::FILE.to_owned(),
            serde_json::json!({
                "schema": super::SCHEMA,
                "pool": { "src": "t", "verified": "2026-11-07", "rules": {} },
                "drawPool": { "src": "t", "verified": "2026-11-07", "rules": {} },
                "deckList": { "src": "t", "verified": "2026-11-07", "rules": {} },
                "deckCondition": { "src": "t", "verified": "2026-11-07", "rules": {
                    "OK_1": { "type": "MINION" },
                    "OK_2": { "conditionKind": "playedThisGame" },
                    "OK_3": { "conditionKind": "schoolThisTurn", "school": "fire" },
                    "OK_4": { "conditionKind": "lastTurnNoMinion" },
                    "OK_5": { "conditionKind": "deckAtLeast", "min": 25 },
                    "OK_6": { "conditionKind": "startMinionCost", "total": 100 },
                    "BAD_1": { "conditionKind": "deckAtLeast" },
                    "BAD_2": { "conditionKind": "playedThisGame", "min": 1 },
                    "BAD_3": { "conditionKind": "schoolThisTurn", "school": "FIRE", "typo": true },
                    "BAD_4": { "conditionKind": "nope" },
                    "BAD_5": { "conditionKind": "deckAtLeast", "min": 0 },
                    "BAD_6": { "conditionKind": "schoolThisTurn", "school": "FROST" }
                } }
            })
            .to_string(),
        );
        let mut loader = crate::rules::data::RuleLoader::from_texts(texts);
        let t = super::PoolTables::load(&mut loader);
        assert!(t.deck_condition_of("OK_1").is_some() && t.hand_condition_of("OK_1").is_none());
        assert!(t.deck_condition_of("OK_2").is_none());
        assert_eq!(
            t.hand_condition_of("CORE_OK_2"),
            Some(&HandCondition::PlayedThisGame)
        );
        assert_eq!(
            t.hand_condition_of("OK_3"),
            Some(&HandCondition::SchoolThisTurn {
                school: "FIRE".to_owned()
            })
        );
        assert_eq!(
            t.hand_condition_of("OK_4"),
            Some(&HandCondition::LastTurnNoMinion)
        );
        assert_eq!(
            t.hand_condition_of("OK_5"),
            Some(&HandCondition::DeckAtLeast { min: 25 })
        );
        assert_eq!(
            t.hand_condition_of("OK_6"),
            Some(&HandCondition::StartMinionCost { total: 100 })
        );
        for id in ["BAD_1", "BAD_2", "BAD_3", "BAD_4", "BAD_5", "BAD_6"] {
            assert!(
                t.hand_condition_of(id).is_none() && t.deck_condition_of(id).is_none(),
                "{id}"
            );
        }
        assert_eq!(loader.issues().len(), 6, "{:?}", loader.issues());
        let table = t
            .rule_tables()
            .into_iter()
            .find_map(|r| r.ok().filter(|t| t.name == "DECK_CONDITION_RULES"))
            .expect("条件卡表");
        let mut ids: Vec<&str> = table.ids.iter().map(String::as_str).collect();
        ids.sort_unstable();
        assert_eq!(ids, ["OK_1", "OK_2", "OK_3", "OK_4", "OK_5", "OK_6"]);
    }
}
