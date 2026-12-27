//! OutFinder 式生成 / 发现池。
//!
//! 查询卡 → 符合规则的确定集合。`source` 缺省为收藏；牌库 / 手牌 / 已亡 / 对手已亡 /
//! 对手牌库 / 对手职业 / 本局已打出 / 对手已打出 / 本局弃牌为对局内集合。
//! 不是抽牌池剩余过滤器（见 [`super::pools::DrawPoolFilter`]），也不是 Oracle 已观测集合。
//! id 不含 `CORE_` / `VAN_`（查询时归一化）。无名称启发式；无规则则调用方隐藏。
//!
//! Discover 默认池：玩家职业 + 中立。`anyClass` 才跨职业；`classOnly` 仅本职业不含中立。
//! `poolClasses` 为固定职业集合（不含中立），不看玩家职业。
//! 精确 id 集（`ids`）缺省整集照列、不看职业；写了 `playerClassOrNeutral` 才按同一发现口径逐张裁剪
//!（米米尔隆 `BE_588`，H 01:21 (b)），`excludePlayerClass` / `classOnly` 同样逐张生效。
//! 职业未解析且非 `anyClass` / `poolClasses` 时不猜测。
//! 复刻 ID（`WON_` / `Core_` 等）单独入表，不把未核实的同名卡猜进来。
//! `REV_373t` / `REV_373e` 故意不登记；与 Firestone 19.3.2 一致，影子 token 不显示绑定法术（B002）。

use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};

use crate::card_id::strip_set_prefix;
use crate::cards_db::{matches_minion_race, CardData, CardsDb};

use super::data::RuleLoader;
#[cfg(any(test, feature = "test-support"))]
use super::data::TableSource;
#[cfg(any(test, feature = "test-support"))]
use super::meta::{rule_table, RuleMetaError, RuleTable};

// 查询条件由卡库接口定义；保留规则模块的既有公开路径。
pub use crate::cards_db::pool_filter::{
    GenPoolBranch, GenPoolCostSource, GenPoolCostState, GenPoolFilter, GenPoolFormat,
    GenPoolRelativeCost, GenPoolSet, GenPoolSource, GenPoolTargeting,
};

/// 除非 `excludeSelf: false`，否则剔掉查询卡自身。
#[must_use]
pub fn exclude_gen_pool_self(
    card_id: &str,
    filter: &GenPoolFilter,
    cards: Vec<CardData>,
) -> Vec<CardData> {
    if filter.exclude_self == Some(false) {
        return cards;
    }
    let source = strip_set_prefix(card_id);
    cards
        .into_iter()
        .filter(|c| strip_set_prefix(&c.id) != source)
        .collect()
}

/// An empty class Discover pool can retry using the source card's single class.
/// Check emptiness after self-exclusion and preserve the other pool criteria.
pub(crate) fn discover_source_class_on_empty_pool<'a>(
    db: &'a dyn CardsDb,
    source: &str,
    filter: &GenPoolFilter,
    klass: Option<&str>,
    cards: &[CardData],
) -> Option<&'a str> {
    let source_id = strip_set_prefix(source);
    if !discover_class_fallback_applies(filter)
        || cards
            .iter()
            .any(|card| strip_set_prefix(&card.id) != source_id)
    {
        return None;
    }
    let card = db.get_by_alias(source)?;
    let fallback = match card
        .classes
        .as_deref()
        .filter(|classes| !classes.is_empty())
    {
        Some([fallback]) => Some(fallback.as_str()),
        None => card.card_class.as_deref(),
        _ => None,
    };
    fallback.filter(|c| *c != "NEUTRAL" && Some(*c) != klass.filter(|k| !k.is_empty()))
}

fn discover_class_fallback_applies(filter: &GenPoolFilter) -> bool {
    matches!(
        filter.source.unwrap_or(GenPoolSource::Collectible),
        GenPoolSource::Collectible | GenPoolSource::Past
    ) && filter.exclude_self != Some(false)
        && filter.no_class_fallback != Some(true)
        && filter.any_class != Some(true)
        && filter.exclude_player_class != Some(true)
        && filter
            .pool_classes
            .as_deref()
            .is_none_or(|classes| classes.is_empty())
        && filter
            .any
            .iter()
            .flatten()
            .all(|sub| discover_class_fallback_applies(&filter.merged_for_any_branch(sub)))
}

/// 卡库卡面投影成生成池判定所需字段。
#[must_use]
pub fn gen_pool_card_of(c: &crate::cards_db::CardData) -> GenPoolCard {
    GenPoolCard {
        id: Some(c.id.clone()),
        card_type: c.card_type.clone(),
        set: c.set.clone(),
        mechanics: c.mechanics.clone(),
        races: c.races.clone(),
        spell_school: c.spell_school.clone(),
        rune_cost: c.rune_cost.map(|r| [r.blood, r.frost, r.unholy]),
        rarity: c.rule_rarity(),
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
    pub set: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mechanics: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub races: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spell_school: Option<String>,
    /// Blood, Frost, Unholy 的实际符文要求，缺失与零均不匹配符文池。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rune_cost: Option<[i64; 3]>,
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
    if let Some(all) = filter.all.as_deref().filter(|a| !a.is_empty()) {
        let base = GenPoolFilter {
            all: None,
            ..filter.clone()
        };
        return gen_pool_needs_klass(&base)
            || all
                .iter()
                .any(|sub| gen_pool_needs_klass(&base.merged_with(sub)));
    }
    if filter.ids.as_deref().is_some_and(|ids| !ids.is_empty()) {
        // 精确 id 集只在写了职业条件时逐张按职业筛：职业拿不准 → 整块不出，不能整集照列
        return filter.exclude_player_class == Some(true)
            || filter.class_only == Some(true)
            || filter.player_class_or_neutral == Some(true);
    }
    if filter.exclude_player_class == Some(true) || filter.class_only == Some(true) {
        return true;
    }
    if filter
        .source
        .is_some_and(|s| !matches!(s, GenPoolSource::Collectible | GenPoolSource::Past))
    {
        return false;
    }
    filter.any_class != Some(true)
        && !filter
            .pool_classes
            .as_deref()
            .is_some_and(|c| !c.is_empty())
}

/// 过滤器含只有 Tracker 才能解出的条件（状态费用 / 相对费用 / 施法目标 / 起始牌库 / 过去来源）：
/// 光看卡面判不了这张卡在不在池里。
fn shape_needs_game_state(filter: &GenPoolFilter) -> bool {
    filter.cost_state.is_some()
        || filter.relative_cost.is_some()
        || filter.cast_target.is_some()
        || filter.not_in_initial_deck.is_some()
        || filter.exclude_starting_deck == Some(true)
        || filter.exclude_opponent_deck == Some(true)
        || filter.source == Some(GenPoolSource::Past)
        || filter.card_set == Some(GenPoolSet::LatestExpansion)
}

/// 形态匹配：类型 / 机制 / 种族 / 学派 / 稀有度 / 费用 / 攻血 / 精确 id，**不看职业**。
///
/// 对局内集合（牌库 / 手牌 / 墓地 …）只用这一半（`trackerRelated.zoneMatchesGenPool`）。
/// 状态费用须先由 Tracker 解出，卡库查询不能把缺少状态的条件当作不限费用：
/// [`card_matches_gen_pool_shape_known`] 判不了的（`None`）这里一律不命中。
#[must_use]
pub fn card_matches_gen_pool_shape(card: &GenPoolCard, filter: &GenPoolFilter) -> bool {
    card_matches_gen_pool_shape_known(card, filter) == Some(true)
}

/// 三值形态匹配：`Some(true)` 命中；`Some(false)` 光看卡面就能断定不在池里；`None` 判不了——
/// 过滤器含 `shape_needs_game_state` 那几类条件，而卡面能判的条件都没把它排除。
///
/// 按创建者池排除对手奥秘候选时只拿 `Some(false)` 排除：按当时状态定费的来源
///（`MIS_303` / `YOP_029` / `EDR_520` / `RLK_545` …）不能用现在的状态倒推，
/// 更不能因为判不了就把该职业的奥秘整列划掉。
/// `any` 子池按三值「或」合并：任一子池命中即 `Some(true)`；全部子池都能断定不中才 `Some(false)`。
#[must_use]
pub fn card_matches_gen_pool_shape_known(
    card: &GenPoolCard,
    filter: &GenPoolFilter,
) -> Option<bool> {
    if filter.exclude_ids.as_ref().is_some_and(|excluded| {
        card.id.as_deref().is_some_and(|id| {
            excluded
                .iter()
                .any(|other| strip_set_prefix(other) == strip_set_prefix(id))
        })
    }) {
        return Some(false);
    }
    if let Some(ids) = filter.ids.as_deref().filter(|i| !i.is_empty()) {
        let id = card.id.as_deref().map(strip_set_prefix).unwrap_or_default();
        if id.is_empty() || !ids.iter().any(|x| strip_set_prefix(x) == id) {
            return Some(false);
        }
    }
    if let Some(any) = filter.any.as_deref().filter(|a| !a.is_empty()) {
        let mut undecided = false;
        for sub in any {
            match card_matches_gen_pool_shape_known(card, &filter.merged_with(sub)) {
                Some(true) => return Some(true),
                Some(false) => {}
                None => undecided = true,
            }
        }
        return (!undecided).then_some(false);
    }
    if let Some(all) = filter.all.as_deref().filter(|a| !a.is_empty()) {
        let base = GenPoolFilter {
            all: None,
            ..filter.clone()
        };
        let mut unknown = false;
        for result in std::iter::once(card_matches_gen_pool_shape_known(card, &base)).chain(
            all.iter()
                .map(|sub| card_matches_gen_pool_shape_known(card, sub)),
        ) {
            match result {
                Some(false) => return Some(false),
                None => unknown = true,
                Some(true) => {}
            }
        }
        return (!unknown).then_some(true);
    }
    if !card_matches_gen_pool_fields(card, filter) {
        return Some(false);
    }
    (!shape_needs_game_state(filter)).then_some(true)
}

/// 卡面字段逐项核对：类型 / 机制 / 种族 / 学派 / 符文 / 职业数 / 稀有度 / 费用 / 攻血
///（不含 id 集与 `any`，也不看 [`shape_needs_game_state`] 的条件）。
fn card_matches_gen_pool_fields(card: &GenPoolCard, filter: &GenPoolFilter) -> bool {
    if filter.card_type.is_some() && card.card_type != filter.card_type {
        return false;
    }
    if let Some(GenPoolSet::Ids(sets)) = &filter.card_set {
        if card.set.as_ref().is_none_or(|set| !sets.contains(set)) {
            return false;
        }
    }
    if let Some(excluded) = &filter.exclude_type {
        if card
            .card_type
            .as_ref()
            .is_none_or(|kind| kind.is_empty() || kind == "INVALID" || kind == excluded)
        {
            return false;
        }
    }
    let mechanics = card.mechanics.as_deref().unwrap_or_default();
    if filter.random_to_board == Some(true)
        && (mechanics.iter().any(|tag| tag == "COLOSSAL")
            || matches!(
                card.id.as_deref().map(strip_set_prefix),
                Some("BT_850" | "LOOT_526")
            ))
    {
        // 两张休眠牌都依靠自身战吼建立唤醒条件。普通发现及入手、入库不受这个限制。
        return false;
    }
    if filter
        .exclude_mechanic
        .as_ref()
        .is_some_and(|excluded| mechanics.contains(excluded))
    {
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
    if let Some(any_of) = filter.mechanics.as_deref().filter(|m| !m.is_empty()) {
        if !card
            .mechanics
            .as_deref()
            .unwrap_or_default()
            .iter()
            .any(|m| any_of.contains(m))
        {
            return false;
        }
    }
    if let Some(race) = &filter.race {
        if !matches_minion_race(card.races.as_deref().unwrap_or_default(), race) {
            return false;
        }
    }
    if let Some(any_of) = filter.races.as_deref().filter(|r| !r.is_empty()) {
        let races = card.races.as_deref().unwrap_or_default();
        if !any_of.iter().any(|race| matches_minion_race(races, race)) {
            return false;
        }
    }
    if filter.has_race == Some(true) && !card.races.as_deref().is_some_and(|r| !r.is_empty()) {
        return false;
    }
    if filter.spell_school.is_some() && card.spell_school != filter.spell_school {
        return false;
    }
    if let Some(excluded) = filter.exclude_spell_school.as_deref() {
        if card.spell_school.as_deref() == Some(excluded) {
            return false;
        }
    }
    if let Some(rune) = filter.rune.as_deref() {
        let cost = card.rune_cost.unwrap_or_default();
        let present = match rune {
            "BLOOD" => cost[0] > 0,
            "FROST" => cost[1] > 0,
            "UNHOLY" => cost[2] > 0,
            _ => false,
        };
        if !present {
            return false;
        }
    }
    if filter.multiple_races == Some(true) {
        let races = card.races.as_deref().unwrap_or_default();
        if !races.iter().any(|r| r == "ALL") && !races.iter().any(|a| races.iter().any(|b| a != b))
        {
            return false;
        }
    }
    if let Some(count) = filter.class_count {
        let classes: IndexSet<_> = card.classes.iter().flatten().collect();
        if classes.len() != count {
            return false;
        }
    }
    if filter.rarity.is_some() && card.rarity != filter.rarity {
        return false;
    }
    if filter.exclude_rarity.is_some() && card.rarity == filter.exclude_rarity {
        return false;
    }
    if filter
        .exclude_classes
        .as_deref()
        .is_some_and(|excluded| card_in_classes(card, excluded))
    {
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
    // 上限只对带攻击 / 生命的牌成立：法术没有攻击力，不算「攻击力小于 n」
    if filter
        .max_attack
        .is_some_and(|a| !card.attack.is_some_and(|x| x <= a))
    {
        return false;
    }
    if filter.health.is_some() && card.health != filter.health {
        return false;
    }
    if filter
        .max_health
        .is_some_and(|h| !card.health.is_some_and(|x| x <= h))
    {
        return false;
    }
    if filter.odd_attack == Some(true) && !card.attack.is_some_and(|a| a % 2 == 1) {
        return false;
    }
    if let Some(odd) = filter.odd_cost {
        if (card.cost.rem_euclid(2) == 1) != odd {
            return false;
        }
    }
    true
}

/// 这张卡属于 `classes` 里的任一职业：多职业卡看 `classes`，单职业卡看 `cardClass`（中立牌即 `NEUTRAL`）。
fn card_in_classes(card: &GenPoolCard, classes: &[String]) -> bool {
    let own: Vec<&str> = card
        .classes
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(String::as_str)
        .filter(|c| !c.is_empty())
        .collect();
    if !own.is_empty() {
        return own.iter().any(|c| classes.iter().any(|x| x == c));
    }
    card.card_class
        .as_deref()
        .filter(|c| !c.is_empty())
        .is_some_and(|cc| classes.iter().any(|x| x == cc))
}

/// 职业匹配：`poolClasses` > `excludePlayerClass` > `anyClass` > 玩家职业 + 中立
///（`classOnly` 不含中立）。`playerClassOrNeutral` 不另开分支：它只是让精确 id 集也走到
/// 末尾这条缺省口径（调用方 `tracker/pools.rs` 的 `ids` 分支按它决定要不要逐张判职业）。
///
/// 多职业卡只属于 `classes` 明列职业；即使兼容字段写成 `NEUTRAL` 也不能泄漏给其它职业。
pub(crate) fn card_matches_gen_pool_class(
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
    if let Some(all) = filter.all.as_deref().filter(|a| !a.is_empty()) {
        let base = GenPoolFilter {
            all: None,
            ..filter.clone()
        };
        return card_matches_gen_pool(card, &base, klass)
            && all
                .iter()
                .all(|sub| card_matches_gen_pool(card, &base.merged_with(sub), klass));
    }
    card_matches_gen_pool_shape(card, filter) && card_matches_gen_pool_class(card, filter, klass)
}

pub(super) const FILE: &str = "genPool.json";
/// 规则文件的 schema 标识。
pub const SCHEMA: &str = "hearthmate.rules.genPool/1";

/// 生成池表（`data/rules/genPool.json`）：`generated` 段 + 手写 `manual` 段。
#[derive(Debug, Clone, Default)]
pub struct GenPoolTables {
    /// 两段各自的原表：查询只走合并后的 `rules`，这两份只给用例核对与规则表登记。
    #[cfg(any(test, feature = "test-support"))]
    generated: IndexMap<String, GenPoolFilter>,
    #[cfg(any(test, feature = "test-support"))]
    manual: IndexMap<String, GenPoolFilter>,
    rules: IndexMap<String, GenPoolFilter>,
    /// 两段各自的登记头 `(generated, manual)`；文件没装上时为 `None`：表不登记。
    #[cfg(any(test, feature = "test-support"))]
    sources: Option<(TableSource, TableSource)>,
}

/// 来源卡与过滤器显式引用的卡都属于规则表；递归覆盖 OR 子池和互斥分支。
#[cfg(any(test, feature = "test-support"))]
fn rule_card_ids(rules: &IndexMap<String, GenPoolFilter>) -> IndexSet<String> {
    fn collect(filter: &GenPoolFilter, ids: &mut IndexSet<String>) {
        ids.extend(filter.ids.iter().flatten().cloned());
        ids.extend(filter.exclude_ids.iter().flatten().cloned());
        for sub in filter.any.iter().chain(&filter.all).flatten() {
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

        // 段形态不对（整段不是对象）同样留痕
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
        // 合并生成段与手写段，同 id 由手写段覆盖，
        // 键序为「生成段原序 + 手写段新增键」。
        let mut rules = generated.clone();
        for (id, filter) in &manual {
            rules.insert(id.clone(), filter.clone());
        }
        // 两段不重叠：生成段里被手写段覆盖的那份是死条目，内容还可能是旧口径
        // （如没有巨型禁配的 `AV_107`），重跑生成器或删掉手写条目时会复活。覆盖照旧生效，
        // 只留痕让 `repo_rules_load_clean` 红；`cargo xtask build-genpool` 已跳过手写段有的 id。
        let overlap: Vec<&str> = generated
            .keys()
            .filter(|id| manual.contains_key(*id))
            .map(String::as_str)
            .collect();
        if !overlap.is_empty() {
            loader.note(
                FILE,
                format!(
                    "generated.rules 与 manual.rules 同 id {overlap:?}：生成段的那份是死条目，删掉它（手写段覆盖照旧生效）"
                ),
            );
        }

        if raw.is_some() {
            loader.verified_noted(FILE, Some("generated"), gen_section);
            loader.verified_noted(FILE, Some("manual"), man_section);
        }
        Self {
            #[cfg(any(test, feature = "test-support"))]
            generated,
            #[cfg(any(test, feature = "test-support"))]
            manual,
            rules,
            #[cfg(any(test, feature = "test-support"))]
            sources: raw.map(|doc| {
                (
                    TableSource::of(doc, gen_section),
                    TableSource::of(doc, man_section),
                )
            }),
        }
    }

    /// 由 `cargo xtask build-genpool` 从 HSJSON 扫出的声明式生成 / 发现池。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn generated(&self) -> &IndexMap<String, GenPoolFilter> {
        &self.generated
    }

    /// 手写补充规则（对局内集合 / token 固定集）。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn manual(&self) -> &IndexMap<String, GenPoolFilter> {
        &self.manual
    }

    /// 两段合并后的查询表（手写段覆盖同 id 的生成段）；整表只给用例核对，查询走 [`GenPoolTables::gen_pool_of`]。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn rules(&self) -> &IndexMap<String, GenPoolFilter> {
        &self.rules
    }

    /// 查询卡 → 生成池过滤器（id 归一化）。
    ///
    /// `CORE_`/`VAN_` 剥前缀后同名不代表同一张卡（如 `CORE_EDR_001`
    /// 呓语魔橱 ≠ `EDR_001` 满怀希望的树妖），先精确 id 查表，查不到再退到剥前缀，
    /// 这样碰撞的两张卡各自按精确 id 登记后就不会互相覆盖。
    #[must_use]
    pub fn gen_pool_of(&self, card_id: &str) -> Option<&GenPoolFilter> {
        self.rules
            .get(card_id)
            .or_else(|| self.rules.get(strip_set_prefix(card_id)))
    }

    /// 规则表登记：生成表的核对日期由 `cargo xtask build-genpool` 写入。
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn rule_tables(&self) -> Vec<Result<RuleTable, RuleMetaError>> {
        let Some((generated, manual)) = &self.sources else {
            return Vec::new();
        };
        vec![
            rule_table(
                "GENERATED_GENPOOL",
                &generated.src,
                &generated.verified,
                rule_card_ids(&self.generated),
                None,
                &generated.game_build,
            ),
            rule_table(
                "MANUAL_GENPOOL",
                &manual.src,
                &manual.verified,
                rule_card_ids(&self.manual),
                None,
                &manual.game_build,
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::{
        card_matches_gen_pool, card_matches_gen_pool_shape, card_matches_gen_pool_shape_known,
        gen_pool_needs_klass, GenPoolCard, GenPoolFilter, GenPoolSource, GenPoolTables,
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
        // 幼虫：精确 id 集去掉玩家职业那张，职业未知不能整集照列
        assert!(gen_pool_needs_klass(&GenPoolFilter {
            ids: Some(vec!["EX1_001".to_owned()]),
            exclude_player_class: Some(true),
            ..GenPoolFilter::default()
        }));
        // 米米尔隆：精确 id 集按「本方职业 + 中立」裁剪，职业未知同样整块不出
        assert!(gen_pool_needs_klass(&GenPoolFilter {
            ids: Some(vec!["EX1_001".to_owned()]),
            player_class_or_neutral: Some(true),
            ..GenPoolFilter::default()
        }));
    }

    /// `playerClassOrNeutral` 让精确 id 集走缺省的发现口径：中立与本职业命中、他职业不中、职业未知不中；
    /// 多职业卡按 `classes` 判（`END_025` 法师 / 牧师在法师局命中、在战士局不中）。
    #[test]
    fn exact_ids_with_player_class_or_neutral_follow_the_discover_class_rule() {
        let f: GenPoolFilter = serde_json::from_value(serde_json::json!({
            "playerClassOrNeutral": true,
            "ids": ["EX1_001"]
        }))
        .unwrap();
        assert!(card_matches_gen_pool(
            &card("NEUTRAL", None),
            &f,
            Some("MAGE")
        ));
        assert!(card_matches_gen_pool(&card("MAGE", None), &f, Some("MAGE")));
        assert!(!card_matches_gen_pool(
            &card("PRIEST", None),
            &f,
            Some("MAGE")
        ));
        assert!(!card_matches_gen_pool(
            &card("WARRIOR", None),
            &f,
            Some("MAGE")
        ));
        assert!(!card_matches_gen_pool(&card("NEUTRAL", None), &f, None));
        let dual = card("MAGE", Some(vec!["MAGE", "PRIEST"]));
        assert!(card_matches_gen_pool(&dual, &f, Some("MAGE")));
        assert!(card_matches_gen_pool(&dual, &f, Some("PRIEST")));
        assert!(!card_matches_gen_pool(&dual, &f, Some("WARRIOR")));
        // 名单外的牌仍由 id 集挡住，与职业无关
        let mut other = card("NEUTRAL", None);
        other.id = Some("EX1_002".to_owned());
        assert!(!card_matches_gen_pool(&other, &f, Some("MAGE")));
        // 父子合并时子池没写就沿用父值
        let sub = GenPoolFilter::default();
        assert_eq!(f.merged_with(&sub).player_class_or_neutral, Some(true));
    }

    /// `any` 子池按运行期口径合并（`merged_for_any_branch`）时，父级的 `ids` 与只对它有意义的
    /// `playerClassOrNeutral` 一起清掉：子池没写 `ids` 就不该继承到一个悬空的开关（否则 `rule_tables` 护栏会把
    /// 合并后的子池判成「没有 ids 却写该键」）；子池自己写了两者则照常生效。
    #[test]
    fn any_branch_merge_drops_player_class_or_neutral_with_the_parent_ids() {
        let parent: GenPoolFilter = serde_json::from_value(serde_json::json!({
            "playerClassOrNeutral": true,
            "ids": ["EX1_001"],
            "any": [
                { "type": "SPELL" },
                { "ids": ["EX1_002"], "playerClassOrNeutral": true }
            ]
        }))
        .unwrap();
        let subs = parent.any.as_deref().unwrap();
        let plain = parent.merged_for_any_branch(&subs[0]);
        assert_eq!(plain.ids, None, "父级 ids 不下沉");
        assert_eq!(
            plain.player_class_or_neutral, None,
            "随 ids 一起清，子池不继承悬空的开关"
        );
        assert_eq!(
            plain.card_type.as_deref(),
            Some("SPELL"),
            "子池自己的键照常"
        );
        let own = parent.merged_for_any_branch(&subs[1]);
        assert_eq!(own.ids.as_deref(), Some(&["EX1_002".to_owned()][..]));
        assert_eq!(
            own.player_class_or_neutral,
            Some(true),
            "子池自己写的 ids + 开关照常生效"
        );
        // 普通父子合并（`merged_with`）不受影响：子池没写就沿用父值
        assert_eq!(
            parent.merged_with(&subs[0]).player_class_or_neutral,
            Some(true)
        );
    }

    /// 按状态定费 / 相对费用 / 施法目标 / 起始牌库 / 过去来源的条件光看卡面判不了——
    /// 三值给 `None`，布尔口径仍按「不命中」（卡库查询不能把缺少状态的条件当作不限费用）；
    /// 卡面条件已经把它排除的照样是 `Some(false)`。
    #[test]
    fn undecidable_conditions_are_none_not_false() {
        let filter =
            |json: serde_json::Value| -> GenPoolFilter { serde_json::from_value(json).unwrap() };
        let mut spell = card("MAGE", None);
        spell.card_type = Some("SPELL".to_owned());
        let minion = card("MAGE", None);
        for undecidable in [
            serde_json::json!({"costState": "remainingMana"}),
            serde_json::json!({"type": "SPELL", "costState": "remainingMana", "anyClass": true}),
            serde_json::json!({"type": "SPELL", "relativeCost": {"source": "handSpells", "offset": 1}}),
            serde_json::json!({"type": "SPELL", "castTarget": "enemy"}),
            serde_json::json!({"type": "SPELL", "notInInitialDeck": true}),
            serde_json::json!({"type": "SPELL", "source": "past"}),
        ] {
            let f = filter(undecidable);
            assert_eq!(card_matches_gen_pool_shape_known(&spell, &f), None, "{f:?}");
            assert!(!card_matches_gen_pool_shape(&spell, &f), "{f:?}");
        }
        // 类型不对：不用知道状态就能断定不在池里
        let f = filter(serde_json::json!({"type": "SPELL", "costState": "remainingMana"}));
        assert_eq!(card_matches_gen_pool_shape_known(&minion, &f), Some(false));
        // 普通池照旧两值
        let f = filter(serde_json::json!({"type": "SPELL", "cost": 3}));
        assert_eq!(card_matches_gen_pool_shape_known(&spell, &f), Some(true));
        assert!(card_matches_gen_pool_shape(&spell, &f));
        let f = filter(serde_json::json!({"type": "SPELL", "cost": 4}));
        assert_eq!(card_matches_gen_pool_shape_known(&spell, &f), Some(false));
        // any：任一子池命中即命中；全部能断定不中才是不中；否则判不了
        let f = filter(serde_json::json!({
            "any": [{"type": "MINION"}, {"type": "SPELL", "costState": "remainingMana"}]
        }));
        assert_eq!(card_matches_gen_pool_shape_known(&minion, &f), Some(true));
        assert_eq!(card_matches_gen_pool_shape_known(&spell, &f), None);
        let f = filter(serde_json::json!({"any": [{"type": "MINION"}, {"type": "WEAPON"}]}));
        assert_eq!(card_matches_gen_pool_shape_known(&spell, &f), Some(false));
    }

    /// 任一命中的机制 / 种族集、攻血上限、排除稀有度 / 职业：Firestone 选择器 `or(battlecry, deathrattle)` /
    /// `or(beast, undead)` / `attackLessThan(n)` / `healthLessThan(n)` / `not(legendary)` / `not(paladin)` 的卡面口径。
    #[test]
    fn any_of_lists_and_upper_bounds_match_card_faces() {
        let filter =
            |json: serde_json::Value| -> GenPoolFilter { serde_json::from_value(json).unwrap() };
        let shape = card_matches_gen_pool_shape;
        let mut minion = card("NEUTRAL", None);
        minion.mechanics = Some(vec!["DEATHRATTLE".to_owned()]);
        minion.races = Some(vec!["UNDEAD".to_owned()]);
        minion.attack = Some(2);
        minion.health = Some(1);
        minion.rarity = Some("LEGENDARY".to_owned());
        let mut spell = card("MAGE", None);
        spell.card_type = Some("SPELL".to_owned());

        let f = filter(serde_json::json!({ "mechanics": ["BATTLECRY", "DEATHRATTLE"] }));
        assert!(shape(&minion, &f));
        assert!(!shape(&spell, &f), "没有任一机制");
        let f = filter(serde_json::json!({ "mechanics": ["BATTLECRY"] }));
        assert!(!shape(&minion, &f));
        // 与 `mechanic` 并写时两者都要满足
        let f = filter(
            serde_json::json!({ "mechanic": "TAUNT", "mechanics": ["BATTLECRY", "DEATHRATTLE"] }),
        );
        assert!(!shape(&minion, &f));

        let f = filter(serde_json::json!({ "races": ["BEAST", "UNDEAD"] }));
        assert!(shape(&minion, &f));
        assert!(!shape(&spell, &f));
        let mut amalgam = minion.clone();
        amalgam.races = Some(vec!["ALL".to_owned()]);
        assert!(shape(&amalgam, &f), "ALL 命中任一种族");
        let f = filter(serde_json::json!({ "races": ["BEAST", "MECHANICAL"] }));
        assert!(!shape(&minion, &f));

        let f = filter(serde_json::json!({ "type": "MINION", "maxAttack": 2 }));
        assert!(shape(&minion, &f));
        let f = filter(serde_json::json!({ "type": "MINION", "maxAttack": 1 }));
        assert!(!shape(&minion, &f));
        let f = filter(serde_json::json!({ "maxAttack": 2 }));
        assert!(!shape(&spell, &f), "没有攻击力的牌不算小于");
        let f = filter(serde_json::json!({ "type": "MINION", "maxHealth": 1 }));
        assert!(shape(&minion, &f));
        let f = filter(serde_json::json!({ "type": "MINION", "maxHealth": 0 }));
        assert!(!shape(&minion, &f));
        let f = filter(serde_json::json!({ "maxHealth": 1 }));
        assert!(!shape(&spell, &f));

        let f = filter(serde_json::json!({ "type": "MINION", "excludeRarity": "LEGENDARY" }));
        assert!(!shape(&minion, &f));
        let f = filter(serde_json::json!({ "type": "MINION", "excludeRarity": "EPIC" }));
        assert!(shape(&minion, &f));

        // 排除职业是卡面事实：中立不被 PALADIN 排除，单职业看 cardClass，多职业看 classes
        let f = filter(serde_json::json!({ "type": "MINION", "excludeClasses": ["PALADIN"] }));
        assert!(shape(&minion, &f));
        assert!(!shape(&card("PALADIN", None), &f));
        assert!(!shape(
            &card("NEUTRAL", Some(vec!["PALADIN", "PRIEST"])),
            &f
        ));
        assert!(shape(&card("NEUTRAL", Some(vec!["ROGUE", "PRIEST"])), &f));
        let f = filter(serde_json::json!({ "excludeClasses": ["NEUTRAL"] }));
        assert!(!shape(&card("NEUTRAL", None), &f));
        assert!(shape(&card("MAGE", None), &f));

        // 子池合并沿用父值
        let parent = filter(serde_json::json!({
            "races": ["BEAST"], "mechanics": ["BATTLECRY"], "maxAttack": 3, "maxHealth": 3,
            "excludeRarity": "LEGENDARY", "excludeClasses": ["PALADIN"]
        }));
        let merged = parent.merged_with(&GenPoolFilter::default());
        assert_eq!(merged.races, parent.races);
        assert_eq!(merged.mechanics, parent.mechanics);
        assert_eq!(merged.max_attack, Some(3));
        assert_eq!(merged.max_health, Some(3));
        assert_eq!(merged.exclude_rarity.as_deref(), Some("LEGENDARY"));
        assert_eq!(merged.exclude_classes, parent.exclude_classes);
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
        let source = crate::rules::data::TableSource {
            src: "t".to_owned(),
            verified: "2026-10-18".to_owned(),
            game_build: "244584".to_owned(),
        };
        let tables = GenPoolTables {
            generated: rules.clone(),
            manual: rules,
            sources: Some((source.clone(), source)),
            ..GenPoolTables::default()
        };
        for table in tables.rule_tables() {
            let table = table.unwrap();
            assert_eq!(table.game_build.as_deref(), Some("244584"));
            assert_eq!(
                table.ids,
                ["SOURCE", "DIRECT", "ANY", "NESTED", "BE_153t", "INNER_ANY"],
                "generated / manual 都递归收集并去重"
            );
        }
    }

    #[test]
    fn conjunction_preserves_unknown_and_parent_constraints() {
        let c = GenPoolCard {
            card_type: Some("MINION".into()),
            mechanics: Some(vec!["BATTLECRY".into(), "DISCOVER".into()]),
            ..GenPoolCard::default()
        };
        let run =
            |value| card_matches_gen_pool_shape_known(&c, &serde_json::from_value(value).unwrap());
        assert_eq!(
            run(serde_json::json!({"all":[{"mechanic":"BATTLECRY"},{"mechanic":"DISCOVER"}]})),
            Some(true)
        );
        assert_eq!(
            run(serde_json::json!({"type":"SPELL","all":[{"mechanic":"BATTLECRY"}]})),
            Some(false)
        );
        assert_eq!(
            run(serde_json::json!({"all":[{"costState":"remainingMana"},{"type":"MINION"}]})),
            None
        );
        assert_eq!(
            run(serde_json::json!({"all":[{"costState":"remainingMana"},{"type":"SPELL"}]})),
            Some(false)
        );
        let parent: GenPoolFilter = serde_json::from_value(serde_json::json!({"all":[{"mechanic":"BATTLECRY"}],"any":[{"all":[{"mechanic":"DISCOVER"}]}]})).unwrap();
        let child = &parent.any.as_ref().unwrap()[0];
        assert_eq!(
            parent
                .merged_for_any_branch(child)
                .all
                .as_ref()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(card_matches_gen_pool_shape_known(&c, &parent), Some(true));
    }
}
