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

// 查询条件由卡库接口定义；保留规则模块的既有公开路径。
pub use crate::cards_db::pool_filter::{
    GenPoolBranch, GenPoolCostSource, GenPoolCostState, GenPoolFilter, GenPoolRelativeCost,
    GenPoolSource, GenPoolTargeting,
};

/// `CardsDb` 卡 → 生成池判定用的投影（TS 里直接传 `CardData`）。
#[must_use]
pub fn gen_pool_card_of(c: &crate::cards_db::CardData) -> GenPoolCard {
    GenPoolCard {
        id: Some(c.id.clone()),
        card_type: c.card_type.clone(),
        mechanics: c.mechanics.clone(),
        races: c.races.clone(),
        spell_school: c.spell_school.clone(),
        rune_cost: c.rune_cost.map(|r| [r.blood, r.frost, r.unholy]),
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
    if filter.ids.as_deref().is_some_and(|ids| !ids.is_empty()) {
        return filter.exclude_player_class == Some(true) || filter.class_only == Some(true);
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

/// 形态匹配：类型 / 机制 / 种族 / 学派 / 稀有度 / 费用 / 攻血 / 精确 id，**不看职业**。
///
/// 对局内集合（牌库 / 手牌 / 墓地 …）只用这一半（`trackerRelated.zoneMatchesGenPool`）。
#[must_use]
pub fn card_matches_gen_pool_shape(card: &GenPoolCard, filter: &GenPoolFilter) -> bool {
    // 状态费用须先由 Tracker 解出，卡库查询不能把缺少状态的条件当作不限费用。
    if filter.cost_state.is_some()
        || filter.relative_cost.is_some()
        || filter.cast_target.is_some()
        || filter.not_in_initial_deck.is_some()
        || filter.source == Some(GenPoolSource::Past)
    {
        return false;
    }
    if filter.exclude_ids.as_ref().is_some_and(|excluded| {
        card.id.as_deref().is_some_and(|id| {
            excluded
                .iter()
                .any(|other| strip_set_prefix(other) == strip_set_prefix(id))
        })
    }) {
        return false;
    }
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
    if filter.exclude_mechanic.as_ref().is_some_and(|excluded| {
        card.mechanics
            .as_deref()
            .unwrap_or_default()
            .contains(excluded)
    }) {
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
    if filter.odd_attack == Some(true) && !card.attack.is_some_and(|a| a % 2 == 1) {
        return false;
    }
    true
}

/// 职业匹配：`poolClasses` > `excludePlayerClass` > `anyClass` > 玩家职业 + 中立
///（`classOnly` 不含中立）。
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
    card_matches_gen_pool_shape(card, filter) && card_matches_gen_pool_class(card, filter, klass)
}

pub(super) const FILE: &str = "genPool.json";
/// 规则文件的 schema 标识。
pub const SCHEMA: &str = "hearthmate.rules.genPool/1";

/// 生成池表（`data/rules/genPool.json`）：`generated` 段 + 手写 `manual` 段。
#[derive(Debug, Clone, Default)]
pub struct GenPoolTables {
    generated: IndexMap<String, GenPoolFilter>,
    manual: IndexMap<String, GenPoolFilter>,
    rules: IndexMap<String, GenPoolFilter>,
    generated_src: String,
    /// 两段的 `verified` 在文件没装上时都为 `None`：表不登记。
    generated_verified: Option<String>,
    manual_src: String,
    manual_verified: Option<String>,
}

/// 来源卡与过滤器显式引用的卡都属于规则表；递归覆盖 OR 子池和互斥分支。
fn rule_card_ids(rules: &IndexMap<String, GenPoolFilter>) -> IndexSet<String> {
    fn collect(filter: &GenPoolFilter, ids: &mut IndexSet<String>) {
        ids.extend(filter.ids.iter().flatten().cloned());
        ids.extend(filter.exclude_ids.iter().flatten().cloned());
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
            generated_src: generated_src.unwrap_or_default(),
            generated_verified: raw.map(|_| generated_verified.unwrap_or_default()),
            manual_src: manual_src.unwrap_or_default(),
            manual_verified: raw.map(|_| manual_verified.unwrap_or_default()),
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

    /// 规则表登记（C-12）：生成表的核对日期由 `cargo xtask build-genpool` 写入。
    pub(super) fn rule_tables(&self, game_build: &str) -> Vec<Result<RuleTable, RuleMetaError>> {
        let (Some(generated_verified), Some(manual_verified)) = (
            self.generated_verified.as_deref(),
            self.manual_verified.as_deref(),
        ) else {
            return Vec::new();
        };
        vec![
            rule_table(
                "GENERATED_GENPOOL",
                &self.generated_src,
                generated_verified,
                rule_card_ids(&self.generated),
                None,
                None,
                game_build,
            ),
            rule_table(
                "MANUAL_GENPOOL",
                &self.manual_src,
                manual_verified,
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
        // 幼虫：精确 id 集去掉玩家职业那张，职业未知不能整集照列
        assert!(gen_pool_needs_klass(&GenPoolFilter {
            ids: Some(vec!["EX1_001".to_owned()]),
            exclude_player_class: Some(true),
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
            generated_verified: Some("2026-10-18".to_owned()),
            manual_verified: Some("2026-10-18".to_owned()),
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
