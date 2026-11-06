//! 墓地机制池与抽牌池规则表（TS: `archive/electron-ts:src/main/hs/poolRules.ts`）。
//!
//! 白名单覆盖「查询墓地的牌」（复活术 / 恩佐斯 / 任何鳍等），不是池内成员本身。
//! 未知新卡用名称启发式兜底（恩佐斯 / Anyfin / 明确复活法术名），
//! 宁可漏匹配也不把「复生」随从算进复活查询。
//!
//! 表级不变量（C-01）：已在 `GENPOOL_RULES` / `DRAW_POOL_RULES` 里有声明式规则的 id
//! **永不走名称兜底**——`DMF_002`「恩佐斯，深海之神」要弹「各种族一只」的生成池，
//! 不是恩佐斯正则命中的亡语池；`WON_057` 玛瑙主教复刻同理。名称兜底也只对随从 / 法术
//! 生效，英雄皮肤 `HERO_07at`「恩佐斯，最后的手段」不查墓地。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `PoolKind` | [`PoolKind`] |
//! | `POOL_RULES` | [`PoolTables::pool_rules`] |
//! | `DRAW_POOL_RULES` | [`PoolTables::draw_pool_rules`] |
//! | `DrawPoolFilter` / `DrawPoolCard` | [`DrawPoolFilter`] / [`DrawPoolCard`] |
//! | `drawPoolOf` | [`PoolTables::draw_pool_of`] |
//! | `hasDeclaredPoolRule` | [`super::RuleSet::has_declared_pool_rule`]（需并查生成池） |
//! | `poolKindOf` | [`super::RuleSet::pool_kind_of`]（同上） |
//! | `cardMatchesDrawPool` | [`card_matches_draw_pool`] |

use std::sync::OnceLock;

use indexmap::IndexMap;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::card_id::strip_set_prefix;
use crate::cards_db::matches_minion_race;

use super::data::RuleLoader;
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
/// 拒未知键（IR-A-07）：`"minCosts"` 这类拼错不是丢条目而是**丢约束**——过滤器静默放宽成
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
    /// 取代原先的 `namePrefix`（IR-A2-04）：卡库按界面语言装卡名，英文前缀比本地化卡名在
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
}

/// [`DrawPoolFilter`] 在 JSON 里的全部键名（与结构体同集，单测锁住）。
///
/// `deckAffect.json` 用 `#[serde(flatten)]` 把过滤器平铺进联动规则，serde 的
/// `deny_unknown_fields` 与 `flatten` 不能同用，拒未知键只能按这张表手查（IR-A-07）。
pub const DRAW_POOL_FILTER_KEYS: [&str; 17] = [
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
];

/// 只能对整个候选集合判定的键（单卡匹配看不到）。手牌来源的联动规则没有这些集合，装表时拒收。
#[must_use]
pub fn uses_set_keys(filter: &DrawPoolFilter) -> bool {
    filter.exclude_self.is_some()
        || filter.not_in_initial_deck.is_some()
        || filter.highest_cost.is_some()
        || filter.lowest_cost.is_some()
        || filter.any.iter().flatten().any(uses_set_keys)
}

impl DrawPoolFilter {
    /// 复刻 TS 的 `{ ...filter, any: undefined, ...sub }`：父过滤器去掉 `any` 后，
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
}

/// `CardsDb` 卡 → 抽牌池 / 联动判定用的投影（TS 里直接传 `CardData`）。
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
        rarity: c.rarity.clone(),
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
    true
}

/// 只匹配恩佐斯本体（名字以「恩佐斯，」/ `N'Zoth,` 开头），不误伤「恩佐斯的 xx」衍生随从。
fn nzoth_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^恩佐斯[，,]|^n['’]zoth,").expect("内置正则必然可编译"))
}

fn anyfin_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)任何鳍|anyfin").expect("内置正则必然可编译"))
}

/// 明确的复活查询法术名，避免「复生」随从误入。
fn resurrect_name_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)复活术|群体复活|永恒服役|玛瑙主教|^复活$|^resurrect$|mass resurrection")
            .expect("内置正则必然可编译")
    })
}

/// 名称兜底只对这两类查询卡生效；类型未知（卡库缺卡）时仍允许兜底。
const NAME_FALLBACK_TYPES: [&str; 2] = ["MINION", "SPELL"];

/// 名称启发式兜底（已确认无声明式规则后才调用）。
pub(super) fn pool_kind_by_name(name: Option<&str>, card_type: Option<&str>) -> Option<PoolKind> {
    if let Some(t) = card_type.filter(|t| !t.is_empty()) {
        if !NAME_FALLBACK_TYPES.contains(&t.to_uppercase().as_str()) {
            return None;
        }
    }
    let n = name.unwrap_or_default();
    if nzoth_re().is_match(n) {
        return Some(PoolKind::Deathrattle);
    }
    if anyfin_re().is_match(n) {
        return Some(PoolKind::Murloc);
    }
    if resurrect_name_re().is_match(n) {
        return Some(PoolKind::Resurrect);
    }
    None
}

const FILE: &str = "poolRules.json";
/// 规则文件的 schema 标识。
pub const SCHEMA: &str = "hearthmate.rules.poolRules/1";

/// 墓地池 + 抽牌池两张表（`data/rules/poolRules.json`）。
#[derive(Debug, Clone, Default)]
pub struct PoolTables {
    pool_rules: IndexMap<String, PoolKind>,
    draw_pool_rules: IndexMap<String, DrawPoolFilter>,
    pool_src: String,
    pool_verified: String,
    draw_src: String,
    draw_verified: String,
}

impl PoolTables {
    pub(super) fn load(loader: &mut RuleLoader) -> Self {
        let file = loader.load_rule_file(FILE, SCHEMA);
        let raw = file.as_ref();
        let pool_section = raw.and_then(|v| v.get("pool"));
        let draw_section = raw.and_then(|v| v.get("drawPool"));
        // 段形态不对（整段不是对象）同样留痕（IR2-I2-07）
        loader.object_section(FILE, "pool", pool_section);
        loader.object_section(FILE, "drawPool", draw_section);

        // 未知池种类一律丢弃：错的池比没有更坏。丢弃要留痕（IR-A-07）。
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
        let draw_pool_rules = loader.typed_record::<DrawPoolFilter>(
            FILE,
            "drawPool.rules",
            draw_section.and_then(|v| v.get("rules")),
        );

        let (pool_src, pool_verified) = super::data::src_and_verified(pool_section);
        let (draw_src, draw_verified) = super::data::src_and_verified(draw_section);
        Self {
            pool_rules,
            draw_pool_rules,
            pool_src: pool_src.unwrap_or_else(|| "HSJSON enUS cards.json".to_owned()),
            pool_verified: pool_verified.unwrap_or_else(|| "2026-09-09".to_owned()),
            draw_src: draw_src.unwrap_or_else(|| "HSJSON enUS cards.json".to_owned()),
            draw_verified: draw_verified.unwrap_or_else(|| "2026-09-09".to_owned()),
        }
    }

    /// 墓地池查询卡 → 池种类。
    #[must_use]
    pub fn pool_rules(&self) -> &IndexMap<String, PoolKind> {
        &self.pool_rules
    }

    /// 抽牌 / 牌库检索查询卡 → 声明式过滤器。
    #[must_use]
    pub fn draw_pool_rules(&self) -> &IndexMap<String, DrawPoolFilter> {
        &self.draw_pool_rules
    }

    /// 查询卡 → 抽牌池过滤器：先查精确 id，再查剥前缀后的 id。
    /// 只有复刻身份、没有原版的卡（`CORE_EDR_003`）只能按精确 id 登记。
    #[must_use]
    pub fn draw_pool_of(&self, card_id: &str) -> Option<&DrawPoolFilter> {
        self.draw_pool_rules
            .get(card_id)
            .or_else(|| self.draw_pool_rules.get(strip_set_prefix(card_id)))
    }

    /// 本模块规则表登记（C-12）：查询卡都是随从 / 法术 / 武器 / 英雄牌，池内成员不在表里。
    pub(super) fn rule_tables(&self, game_build: &str) -> Vec<Result<RuleTable, RuleMetaError>> {
        vec![
            rule_table(
                "POOL_RULES",
                &self.pool_src,
                &self.pool_verified,
                self.pool_rules.keys().cloned(),
                Some(RuleExpect::types(&["MINION", "SPELL"])),
                None,
                game_build,
            ),
            rule_table(
                "DRAW_POOL_RULES",
                &self.draw_src,
                &self.draw_verified,
                self.draw_pool_rules.keys().cloned(),
                Some(RuleExpect::types(&[
                    "MINION",
                    "SPELL",
                    "WEAPON",
                    "HERO",
                    "LOCATION",
                    "HERO_POWER",
                ])),
                None,
                game_build,
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::{
        card_matches_draw_pool, pool_kind_by_name, DrawPoolCard, DrawPoolFilter, PoolKind,
    };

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

    /// IR-A2-04：`ids` 按剥前缀后的 id 比，与卡名（界面语言）无关；旧写法 `namePrefix` 不再认。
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

    #[test]
    fn name_fallback_only_for_minion_and_spell() {
        assert_eq!(
            pool_kind_by_name(Some("恩佐斯，深海之神"), Some("MINION")),
            Some(PoolKind::Deathrattle)
        );
        assert_eq!(
            pool_kind_by_name(Some("恩佐斯，最后的手段"), Some("HERO")),
            None
        );
        assert_eq!(pool_kind_by_name(Some("恩佐斯的信徒"), None), None);
        assert_eq!(
            pool_kind_by_name(Some("任何鳍都行"), None),
            Some(PoolKind::Murloc)
        );
        assert_eq!(
            pool_kind_by_name(Some("群体复活术"), Some("SPELL")),
            Some(PoolKind::Resurrect)
        );
    }
}
