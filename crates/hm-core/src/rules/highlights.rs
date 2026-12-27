//! 协同高亮（`data/rules/highlights.json`）：悬停查询卡 A 时，我方手牌 / 牌库 / 场上符合过滤器的牌 B 点亮。
//!
//! 来源是 Firestone 19.3.2 `libs/game-state/src/lib/card-highlight/card-id-selectors.ts` 的逐卡 `selector` switch 与各卡模块
//! `libs/game-state/src/lib/services/cards/*.ts` 的 `selector:` 钩子，谓词翻译成 [`GenPoolFilter`] 的键。表里只收**静态卡面
//! 谓词**（类型 / 种族 / 机制 / 学派 / 稀有度 / 费用 / 攻血 / 精确 id / 职业集）：派生标签由独立高亮事实表提供。少量对局条件由 tracker 的具名上下文处理，逐卡原因见
//! `docs/card-support-questions.md` Q28。Firestone `highlightConditions(a, b, …)` 任一分支命中即亮，写成 `branches`，
//! 宿主合并成一个集合、不分强弱。
//!
//! 键是精确卡号（`CORE_X` 与 `X` 各自登记——Firestone 的 switch 也是逐卡号写的）；查询按 [`card_id_lookup_keys`] 依次试
//! 精确 id、剥前缀 id 与其它系列前缀。只描述「哪些牌符合」，哪一侧、哪一区能不能看由 tracker 决定
//! （`tracker/highlights.rs`：只亮我方；卡组模型不可靠时不亮牌库；只收可确定命中的候选）。

use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};

use crate::card_id::{card_id_lookup_keys, strip_set_prefix};
use crate::cards_db::CardData;

use super::data::RuleLoader;
#[cfg(any(test, feature = "test-support"))]
use super::data::TableSource;
use super::gen_pool::GenPoolFilter;
#[cfg(any(test, feature = "test-support"))]
use super::meta::{rule_table, RuleExpect, RuleMetaError, RuleTable};

pub(super) const FILE: &str = "highlights.json";
/// 规则文件的 schema 标识。
pub const SCHEMA: &str = "hearthmate.rules.highlights/1";

/// 高亮扫描的我方区域（Firestone `inHand` / `inDeck` / `inPlay`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HighlightZone {
    Hand,
    Deck,
    Play,
    Graveyard,
    /// 上游的其他区域；当前只扫描已确认属于其中的我方场上随从。
    Other,
}

/// 需要可靠对局事实的高亮规则。通用卡面过滤器仍保持纯静态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HighlightContext {
    OpposingDeck,
    OpposingZones,
    OpponentMinionsPlayedLastTurn,
    StartingDeck,
    SideboardCopies,
    FriendlyZones,
    /// Only cards already in hand can currently satisfy the interaction.
    FriendlyHandPartners,
    /// Spells cast on the supplier itself, subject to its current target restrictions.
    SpellsOnSelf,
    /// Healing producers in their current zone, including live Lifesteal gained or lost.
    HealingPartners,
    /// Spell doubling while equipped and the Medivh discount before equipping.
    Atiesh,
    /// 碧蓝幼龙仅在己方另有其他在场龙类随从配合时才强化奥术法术。
    ArcaneDragons,
    /// Spells cast on minions can change from targeted to untargeted during a match.
    MinionTargetSpells,
    /// Held spells the player can aim at an enemy before playing Chatty Macaw.
    EnemyTargetSpells,
    /// Prospective partners for a card before it is played. A resolved entity no longer needs them.
    BeforePlay,
    FriendlyPartnersAndSpellTargets,
    FriendlyReborn,
    FriendlyRush,
    ImpFormants,
    EntireHand,
    /// Board ability partners. Silence on either minion leaves only the printed relationship.
    FriendlyBoardAbility,
    CurrentDeckCost,
    PlayedCopiesInDeck,
    /// 本局已经打出过的牌（可配静态 filter，支持手牌与牌库，如 Twisted Webweaver `EDR_540`）。
    PlayedCopies,
    /// 牌库中费用最高的符合静态条件的牌（主高亮最高费，次高亮其余符合条件的牌，如 Taelan Fordring `CS3_024`）。
    HighestCostInDeck,
    CopiedHand,
    BottomThree,
    OtherClass,
    RemainingSpellSchools,
    /// 本局尚未施放过的法术派系（如西芙 / 多派系收益牌）。
    UncastSpellSchools,
    LastFriendlyMinionSpell,
    ExcludeSourceEntity,
    OpponentKnown,
    OpponentNoninitial,
    Noninitial,
    NoninitialAboveOne,
    CurrentHandCost,
    TemporaryCards,
    ActiveBoardAura,
}

/// Firestone `highlightConditions` 的一支：任一支命中即亮。`label` 只为给人读、保证分支可区分，不进界面。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HighlightBranch {
    pub label: String,
    /// 该支独立区域；缺省时沿用整条规则的区域。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zones: Option<Vec<HighlightZone>>,
    /// 命中时用次级描边。目标同时命中主分支时仍按主分支显示。
    #[serde(default)]
    pub secondary: bool,
    pub filter: GenPoolFilter,
}

/// Whether selecting an enemy requires Quickdraw to be active (or inactive).
pub(crate) fn enemy_target_quickdraw(card_id: &str) -> Option<bool> {
    match strip_set_prefix(card_id) {
        "WW_348" => Some(true),
        "WW_377" => Some(false),
        _ => None,
    }
}

/// 一张查询卡的高亮规则：扫哪些区域 + 一个过滤器或若干分支（恰好写其一）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HighlightRule {
    pub zones: Vec<HighlightZone>,
    /// A card in hand matching this filter can also point back to the source.
    #[serde(
        default,
        rename = "reverseHand",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub reverse_hand: bool,
    /// A held card can trigger this supplier's ongoing ability while it is on the board.
    #[serde(
        default,
        rename = "reverseActiveMinion",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub reverse_active_minion: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<HighlightContext>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<GenPoolFilter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branches: Option<Vec<HighlightBranch>>,
}

#[derive(Debug, thiserror::Error)]
enum HighlightRuleError {
    #[error("{0}")]
    Shape(&'static str),
    #[error("分支 label {0} 重复")]
    DuplicateLabel(String),
    #[error("过滤器用了对局状态键 {0}")]
    NonStatic(&'static str),
    #[error("{0} 子池为空")]
    EmptyChild(&'static str),
    #[error("分支 {label}：{source}")]
    Branch {
        label: String,
        source: Box<HighlightRuleError>,
    },
}

impl HighlightRule {
    /// Targets depend on the current zones and must never leak onto a historical play.
    pub(crate) fn live_zones_only(&self) -> bool {
        use HighlightContext::*;
        matches!(
            self.context,
            Some(
                BottomThree
                    | OpposingDeck
                    | OpposingZones
                    | StartingDeck
                    | SideboardCopies
                    | OpponentMinionsPlayedLastTurn
                    | FriendlyZones
                    | FriendlyHandPartners
                    | SpellsOnSelf
                    | MinionTargetSpells
                    | EnemyTargetSpells
                    | BeforePlay
                    | FriendlyBoardAbility
                    | HealingPartners
                    | Atiesh
                    | ArcaneDragons
                    | FriendlyPartnersAndSpellTargets
                    | FriendlyReborn
                    | FriendlyRush
                    | ImpFormants
                    | EntireHand
                    | CurrentDeckCost
                    | PlayedCopiesInDeck
                    | CopiedHand
            )
        )
    }

    /// 参与判定的过滤器：单过滤器就一个，分支则逐支（任一命中即亮）。
    pub fn filters(&self) -> impl Iterator<Item = &GenPoolFilter> {
        self.filter
            .iter()
            .chain(self.branches.iter().flatten().map(|b| &b.filter))
    }

    /// 当前区域可用的分支；不同分支的区域不互相扩张。
    pub fn filters_in(&self, zone: HighlightZone) -> impl Iterator<Item = (&GenPoolFilter, bool)> {
        self.filter.iter().map(|filter| (filter, false)).chain(
            self.branches
                .iter()
                .flatten()
                .filter(move |b| b.zones.as_ref().unwrap_or(&self.zones).contains(&zone))
                .map(|b| (&b.filter, b.secondary)),
        )
    }

    /// 多分支规则为各分支分配 1..=5 语义色槽；单分支或单过滤器返回 `None`（交由多条件过滤器细分）。
    pub fn filters_in_channeled(
        &self,
        zone: HighlightZone,
    ) -> impl Iterator<Item = (&GenPoolFilter, bool, Option<u8>)> {
        let multi = self.branches.as_ref().is_some_and(|b| b.len() > 1);
        self.filter
            .iter()
            .map(|filter| (filter, false, None))
            .chain(
                self.branches
                    .iter()
                    .flatten()
                    .enumerate()
                    .filter(move |(_, b)| b.zones.as_ref().unwrap_or(&self.zones).contains(&zone))
                    .map(move |(idx, b)| {
                        let ch = multi.then_some(((idx % 5) + 1) as u8);
                        (&b.filter, b.secondary, ch)
                    }),
            )
    }

    /// 规则要扫这个区域。
    #[must_use]
    pub fn scans(&self, zone: HighlightZone) -> bool {
        self.zones.contains(&zone)
    }

    /// 装表前的形态检查：区域非空且不重复；`filter` / `branches` 恰好写其一；分支非空、label 非空且两两不同；
    /// 每个过滤器都是非空的静态卡面谓词。
    fn well_formed(&self) -> Result<(), HighlightRuleError> {
        if self.reverse_active_minion && !self.reverse_hand {
            return Err(HighlightRuleError::Shape(
                "场上随从反查需要可求值的手牌条件",
            ));
        }
        if self.reverse_hand
            && (!self.scans(HighlightZone::Hand)
                || !matches!(
                    self.context,
                    None | Some(
                        HighlightContext::FriendlyZones
                            | HighlightContext::FriendlyHandPartners
                            | HighlightContext::SpellsOnSelf
                            | HighlightContext::MinionTargetSpells
                            | HighlightContext::EnemyTargetSpells
                            | HighlightContext::BeforePlay
                            | HighlightContext::FriendlyPartnersAndSpellTargets
                            | HighlightContext::FriendlyBoardAbility
                            | HighlightContext::FriendlyReborn
                            | HighlightContext::FriendlyRush
                            | HighlightContext::ExcludeSourceEntity
                            | HighlightContext::CurrentHandCost
                            | HighlightContext::HealingPartners
                            | HighlightContext::Atiesh
                            | HighlightContext::ArcaneDragons
                            | HighlightContext::CopiedHand
                            | HighlightContext::EntireHand
                    )
                ))
        {
            return Err(HighlightRuleError::Shape(
                "反向手牌协同缺少可求值的手牌分支",
            ));
        }
        if self.zones.is_empty() {
            return Err(HighlightRuleError::Shape("zones 为空"));
        }
        if (1..self.zones.len()).any(|i| self.zones[..i].contains(&self.zones[i])) {
            return Err(HighlightRuleError::Shape("zones 有重复"));
        }
        if matches!(
            self.context,
            Some(HighlightContext::OpposingDeck | HighlightContext::PlayedCopiesInDeck)
        ) {
            return if self.zones == [HighlightZone::Deck]
                && self.filter.is_none()
                && self.branches.is_none()
            {
                Ok(())
            } else {
                Err(HighlightRuleError::Shape(
                    "动态牌库规则只接受 deck 区域，无额外过滤",
                ))
            };
        }
        if self.context == Some(HighlightContext::EntireHand) {
            return if self.zones == [HighlightZone::Hand]
                && self.filter.is_none()
                && self.branches.is_none()
            {
                Ok(())
            } else {
                Err(HighlightRuleError::Shape(
                    "整手牌规则只接受 hand 区域，无额外过滤",
                ))
            };
        }
        match (&self.filter, self.branches.as_deref()) {
            (Some(filter), None) => check_static_filter(filter),
            (None, Some(branches)) => {
                if branches.is_empty() {
                    return Err(HighlightRuleError::Shape("branches 为空"));
                }
                for (i, b) in branches.iter().enumerate() {
                    if let Some(zones) = &b.zones {
                        if zones.is_empty()
                            || zones.iter().any(|z| !self.zones.contains(z))
                            || (1..zones.len()).any(|i| zones[..i].contains(&zones[i]))
                        {
                            return Err(HighlightRuleError::Shape(
                                "分支区域为空、重复或超出规则区域",
                            ));
                        }
                    }
                    if b.label.is_empty() {
                        return Err(HighlightRuleError::Shape("分支 label 为空"));
                    }
                    if branches[..i].iter().any(|a| a.label == b.label) {
                        return Err(HighlightRuleError::DuplicateLabel(b.label.clone()));
                    }
                    check_static_filter(&b.filter).map_err(|why| HighlightRuleError::Branch {
                        label: b.label.clone(),
                        source: Box::new(why),
                    })?;
                }
                Ok(())
            }
            _ => Err(HighlightRuleError::Shape(
                "须恰好写 filter 或 branches 之一",
            )),
        }
    }
}

/// 过滤器只能是光看卡面就能判的条件，且不能为空（空过滤器 = 整区都亮）。
fn check_static_filter(filter: &GenPoolFilter) -> Result<(), HighlightRuleError> {
    if let Some(key) = non_static_key(filter) {
        return Err(HighlightRuleError::NonStatic(key));
    }
    if *filter == GenPoolFilter::default() {
        return Err(HighlightRuleError::Shape("过滤器为空（整区都亮）"));
    }
    for (kind, subs) in [("any", &filter.any), ("all", &filter.all)] {
        let Some(subs) = subs else { continue };
        if subs.is_empty() {
            return Err(HighlightRuleError::Shape("组合过滤器为空"));
        }
        for sub in subs {
            if *sub == GenPoolFilter::default() {
                return Err(HighlightRuleError::EmptyChild(kind));
            }
            check_static_filter(sub)?;
        }
    }
    Ok(())
}

/// 过滤器里第一个光看卡面判不了的键（取材来源、状态费用、时间线 / 墓地相对条件、职业口径、嵌套分支……）；
/// 全是卡面键时 `None`。`any` 子池递归查。
#[must_use]
pub fn non_static_key(filter: &GenPoolFilter) -> Option<&'static str> {
    let keys: [(&'static str, bool); 24] = [
        ("source", filter.source.is_some()),
        ("costState", filter.cost_state.is_some()),
        ("relativeCost", filter.relative_cost.is_some()),
        ("battlecryOnly", filter.battlecry_only.is_some()),
        ("excludeSelf", filter.exclude_self.is_some()),
        ("anyClass", filter.any_class.is_some()),
        ("classOnly", filter.class_only.is_some()),
        ("excludePlayerClass", filter.exclude_player_class.is_some()),
        (
            "playerClassOrNeutral",
            filter.player_class_or_neutral.is_some(),
        ),
        ("format", filter.format.is_some()),
        ("diedThisTurn", filter.died_this_turn.is_some()),
        (
            "diedAfterMyLastTurn",
            filter.died_after_my_last_turn.is_some(),
        ),
        ("highestCost", filter.highest_cost.is_some()),
        ("highestDistinct", filter.highest_distinct.is_some()),
        ("lastDied", filter.last_died.is_some()),
        ("lastPlayed", filter.last_played.is_some()),
        ("firstPlayed", filter.first_played.is_some()),
        ("playedThisTurn", filter.played_this_turn.is_some()),
        ("playedLastTurn", filter.played_last_turn.is_some()),
        ("castTarget", filter.cast_target.is_some()),
        ("notInInitialDeck", filter.not_in_initial_deck.is_some()),
        ("uncastSpellSchool", filter.uncast_spell_school.is_some()),
        ("unplayedMinionType", filter.unplayed_minion_type.is_some()),
        ("branches", filter.branches.is_some()),
    ];
    keys.iter()
        .find(|(_, set)| *set)
        .map(|(key, _)| *key)
        .or_else(|| {
            filter
                .any
                .iter()
                .chain(&filter.all)
                .flatten()
                .find_map(non_static_key)
        })
}

/// 过滤器点名的卡（`ids` / `excludeIds`，含 `any` 子池）：与来源卡一样登记，拼错 id 时对照夹具会红。
#[cfg(any(test, feature = "test-support"))]
fn named_ids(filter: &GenPoolFilter, out: &mut IndexSet<String>) {
    out.extend(filter.ids.iter().flatten().cloned());
    out.extend(filter.exclude_ids.iter().flatten().cloned());
    for sub in filter.any.iter().chain(&filter.all).flatten() {
        named_ids(sub, out);
    }
}

/// 协同高亮表。
#[derive(Debug, Clone, Default)]
pub struct HighlightTables {
    rules: IndexMap<String, HighlightRule>,
    /// 虚拟协同机制名 → 剥前缀卡号集合（如 `SUPPLIES_FRIENDLY_TREANT`、`GIVES_FRIENDLY_COIN`）。
    mechanic_sets: IndexMap<String, IndexSet<String>>,
    /// 经日志与卡面核实可指向敌方目标的法术剥前缀卡号集合（话痨鹦鹉等）。
    enemy_target_spells: IndexSet<String>,
    /// 文件没装上时为 `None`：表不登记。
    #[cfg(any(test, feature = "test-support"))]
    source: Option<TableSource>,
}

impl HighlightTables {
    pub(super) fn load(loader: &mut RuleLoader) -> Self {
        let file = loader.load_rule_file(FILE, SCHEMA);
        let raw = file.as_ref();
        let mut rules = IndexMap::new();
        for (key, obj) in
            loader.object_record_noted(FILE, "rules", raw.and_then(|v| v.get("rules")))
        {
            match serde_json::from_value::<HighlightRule>(serde_json::Value::Object(obj)) {
                Ok(rule) => match rule.well_formed() {
                    Ok(()) => {
                        rules.insert(key, rule);
                    }
                    Err(why) => loader.note(FILE, format!("条目 {key} {why}，已丢弃")),
                },
                Err(err) => loader.note(FILE, format!("条目 {key} 结构非法（{err}），已丢弃")),
            }
        }
        let explicit = rules.len();
        for (source, partners) in loader.string_list_record_noted(
            FILE,
            "sharedWith",
            raw.and_then(|v| v.get("sharedWith")),
        ) {
            let Some((_, _, rule)) = rules.get_full(&source).filter(|(i, _, _)| *i < explicit)
            else {
                loader.note(FILE, format!("sharedWith 的来源 {source} 没有独立规则"));
                continue;
            };
            let shared = rule.clone();
            for id in partners {
                if id.trim().is_empty() || rules.contains_key(&id) {
                    loader.note(FILE, format!("sharedWith 的卡号 {id:?} 为空或重复"));
                } else {
                    rules.insert(id, shared.clone());
                }
            }
        }
        let mut mechanic_sets = IndexMap::new();
        for (name, ids) in loader.string_list_record_noted(
            FILE,
            "mechanicSets",
            raw.and_then(|v| v.get("mechanicSets")),
        ) {
            mechanic_sets.insert(name, ids.into_iter().collect());
        }
        let enemy_target_spells = loader.string_set_noted(
            FILE,
            "enemyTargetSpells",
            raw.and_then(|v| v.get("enemyTargetSpells")),
        );
        if let Some(doc) = raw {
            loader.verified_noted(FILE, None, Some(doc));
        }
        Self {
            rules,
            mechanic_sets,
            enemy_target_spells,
            #[cfg(any(test, feature = "test-support"))]
            source: raw.map(|doc| TableSource::of(doc, Some(doc))),
        }
    }

    /// 外置表（键是精确卡号）；查询走 [`HighlightTables::highlight_of`]，整表只给规则表校验看。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn rules(&self) -> &IndexMap<String, HighlightRule> {
        &self.rules
    }

    /// 外置虚拟协同机制集合（`mechanicSets`）。
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn mechanic_sets(&self) -> &IndexMap<String, IndexSet<String>> {
        &self.mechanic_sets
    }

    /// 卡牌（剥系列前缀）是否属于指定的虚拟协同机制集合。
    #[must_use]
    pub fn mechanic_set_contains(&self, mechanic: &str, card_id: &str) -> bool {
        self.mechanic_sets
            .get(mechanic)
            .is_some_and(|set| set.contains(strip_set_prefix(card_id)))
    }

    /// 卡牌是否为经核实可指向敌方目标的法术（`enemyTargetSpells`）。
    #[must_use]
    pub fn is_enemy_target_spell(&self, card: &CardData) -> bool {
        card.card_type.as_deref() == Some("SPELL")
            && self
                .enemy_target_spells
                .contains(strip_set_prefix(&card.id))
    }

    /// 带外置 `mechanicSets` 的高亮过滤器三值匹配。
    #[must_use]
    pub fn filter_matches(
        &self,
        db: &dyn crate::cards_db::CardsDb,
        card: &CardData,
        filter: &GenPoolFilter,
    ) -> Option<bool> {
        highlight_filter_matches_with(db, card, filter, Some(&self.mechanic_sets))
    }

    /// 查询卡 → 高亮规则：先精确 id，再按 [`card_id_lookup_keys`] 试剥前缀 id 与其它系列前缀。
    #[must_use]
    pub fn highlight_of(&self, card_id: &str) -> Option<&HighlightRule> {
        card_id_lookup_keys(card_id)
            .into_iter()
            .find_map(|key| self.rules.get(&key))
    }

    /// 规则表登记：来源卡一张表（随从 / 法术 / 武器 / 地标 / 英雄技能 / 附魔都可能带高亮），过滤器点名的卡另一张，
    /// 以及 `mechanicSets` 与 `enemyTargetSpells` 清单。
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn rule_tables(&self) -> Vec<Result<RuleTable, RuleMetaError>> {
        let Some(source) = &self.source else {
            return Vec::new();
        };
        let mut named = IndexSet::new();
        for filter in self.rules.values().flat_map(HighlightRule::filters) {
            named_ids(filter, &mut named);
        }
        let mut tables = vec![rule_table(
            "HIGHLIGHT_RULES",
            &source.src,
            &source.verified,
            self.rules.keys().cloned(),
            Some(RuleExpect::types(&[
                "MINION",
                "SPELL",
                "WEAPON",
                "LOCATION",
                "HERO_POWER",
                "HERO",
                "ENCHANTMENT",
            ])),
            &source.game_build,
        )];
        if !named.is_empty() {
            tables.push(rule_table(
                "HIGHLIGHT_NAMED_IDS",
                &source.src,
                &source.verified,
                named,
                None,
                &source.game_build,
            ));
        }
        let mechanic_ids: IndexSet<String> = self
            .mechanic_sets
            .values()
            .flat_map(|set| set.iter().cloned())
            .collect();
        if !mechanic_ids.is_empty() {
            tables.push(rule_table(
                "HIGHLIGHT_MECHANIC_SETS",
                &source.src,
                &source.verified,
                mechanic_ids,
                None,
                &source.game_build,
            ));
        }
        if !self.enemy_target_spells.is_empty() {
            tables.push(rule_table(
                "HIGHLIGHT_ENEMY_TARGET_SPELLS",
                &source.src,
                &source.verified,
                self.enemy_target_spells.iter().cloned(),
                Some(RuleExpect::types(&["SPELL"])),
                &source.game_build,
            ));
        }
        tables
    }
}

/// 高亮专用三值匹配（不带外置虚拟机制集合）。有规则表时优先走 [`HighlightTables::filter_matches`]。
#[must_use]
pub fn highlight_filter_matches(
    db: &dyn crate::cards_db::CardsDb,
    card: &crate::cards_db::CardData,
    filter: &GenPoolFilter,
) -> Option<bool> {
    highlight_filter_matches_with(db, card, filter, None)
}

fn highlight_filter_matches_with(
    db: &dyn crate::cards_db::CardsDb,
    card: &crate::cards_db::CardData,
    filter: &GenPoolFilter,
    mechanic_sets: Option<&IndexMap<String, IndexSet<String>>>,
) -> Option<bool> {
    if let Some(any) = filter.any.as_deref().filter(|a| !a.is_empty()) {
        return known_any(any.iter().map(|sub| {
            highlight_filter_matches_with(db, card, &filter.merged_with(sub), mechanic_sets)
        }));
    }
    let plain = GenPoolFilter {
        mechanic: None,
        mechanics: None,
        exclude_mechanic: None,
        all: None,
        ..filter.clone()
    };
    let projected = super::gen_pool::gen_pool_card_of(card);
    let shape = super::gen_pool::card_matches_gen_pool_shape_known(&projected, &plain);
    let classes = super::gen_pool::card_matches_gen_pool_class(
        &projected,
        &GenPoolFilter {
            any_class: Some(true),
            ..plain
        },
        None,
    );
    let own = known_all([
        shape,
        Some(classes),
        filter.mechanic.as_deref().map_or(Some(true), |m| {
            highlight_mechanic(db, card, m, mechanic_sets)
        }),
        filter.exclude_mechanic.as_deref().map_or(Some(true), |m| {
            highlight_mechanic(db, card, m, mechanic_sets).map(|v| !v)
        }),
        filter
            .mechanics
            .as_deref()
            .filter(|m| !m.is_empty())
            .map_or(Some(true), |ms| {
                known_any(
                    ms.iter()
                        .map(|m| highlight_mechanic(db, card, m, mechanic_sets)),
                )
            }),
    ]);
    known_all(
        std::iter::once(own).chain(
            filter
                .all
                .iter()
                .flatten()
                .map(|sub| highlight_filter_matches_with(db, card, sub, mechanic_sets)),
        ),
    )
}

fn highlight_mechanic(
    db: &dyn crate::cards_db::CardsDb,
    card: &crate::cards_db::CardData,
    mechanic: &str,
    mechanic_sets: Option<&IndexMap<String, IndexSet<String>>>,
) -> Option<bool> {
    if let Some(set) = mechanic_sets.and_then(|sets| sets.get(mechanic)) {
        return Some(set.contains(strip_set_prefix(&card.id)));
    }
    if crate::cards_db::HIGHLIGHT_TAGS.contains(&mechanic) {
        return db
            .highlight_tags(&card.id)
            .map(|tags| tags.iter().any(|tag| tag == mechanic));
    }
    if super::pools::is_supplement_mechanic(mechanic)
        && db.mechanic_facts(&card.id) == crate::cards_db::MechanicFacts::Unknown
    {
        return None;
    }
    Some(card.mechanics.iter().flatten().any(|m| m == mechanic))
}

fn known_all(values: impl IntoIterator<Item = Option<bool>>) -> Option<bool> {
    let mut unknown = false;
    for value in values {
        match value {
            Some(false) => return Some(false),
            None => unknown = true,
            Some(true) => {}
        }
    }
    (!unknown).then_some(true)
}

fn known_any(values: impl IntoIterator<Item = Option<bool>>) -> Option<bool> {
    let mut unknown = false;
    for value in values {
        match value {
            Some(true) => return Some(true),
            None => unknown = true,
            Some(false) => {}
        }
    }
    (!unknown).then_some(false)
}

#[cfg(test)]
mod tests {
    use indexmap::IndexMap;

    use super::{
        check_static_filter, highlight_filter_matches, non_static_key, HighlightTables,
        HighlightZone, FILE, SCHEMA,
    };
    use crate::rules::data::RuleLoader;
    use crate::rules::gen_pool::GenPoolFilter;

    fn load(rules: &str) -> (HighlightTables, Vec<String>) {
        let text = format!(
            r#"{{"schema":"{SCHEMA}","gameBuild":"256589","src":"t","verified":"2026-11-08","rules":{rules}}}"#
        );
        let mut loader = RuleLoader::from_texts(IndexMap::from([(FILE.to_owned(), text)]));
        let tables = HighlightTables::load(&mut loader);
        let issues = loader.issues().iter().map(ToString::to_string).collect();
        (tables, issues)
    }

    #[test]
    fn loads_single_filters_and_branches_and_looks_up_by_prefix() {
        let (t, issues) = load(
            r#"{
                "CATA_111": { "zones": ["hand", "deck"], "filter": { "race": "DRAGON" } },
                "CORE_EX1_084": { "zones": ["hand", "deck"], "filter": { "type": "MINION", "maxAttack": 3 } },
                "JAIL_387": { "zones": ["hand", "deck"], "branches": [
                    { "label": "minion", "filter": { "type": "MINION" } },
                    { "label": "legendaryMinion", "filter": { "type": "MINION", "rarity": "LEGENDARY" } }
                ] }
            }"#,
        );
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(t.rules().len(), 3);
        let dragon = t.highlight_of("CATA_111").expect("精确 id");
        assert!(dragon.scans(HighlightZone::Hand) && dragon.scans(HighlightZone::Deck));
        assert!(!dragon.scans(HighlightZone::Play));
        assert_eq!(dragon.filters().count(), 1);
        assert!(
            t.highlight_of("CORE_CATA_111").is_some(),
            "复刻 id 剥前缀命中原版"
        );
        assert!(
            t.highlight_of("EX1_084").is_some(),
            "只登记了 CORE_ 版时原版按系列前缀命中"
        );
        assert!(t.highlight_of("EX1_085").is_none());
        let beasts = t.highlight_of("JAIL_387").expect("分支规则");
        assert_eq!(beasts.filters().count(), 2);
        let tables: Vec<_> = t.rule_tables().into_iter().map(Result::unwrap).collect();
        assert_eq!(tables.len(), 1, "没有点名 id 时只登记来源卡一张表");
        assert_eq!(tables[0].name, "HIGHLIGHT_RULES");
        assert_eq!(tables[0].ids, ["CATA_111", "CORE_EX1_084", "JAIL_387"]);
    }

    #[test]
    fn malformed_rules_are_dropped_with_a_note() {
        let (t, issues) = load(
            r#"{
                "OK": { "zones": ["play"], "filter": { "type": "MINION", "excludeClasses": ["PALADIN"] } },
                "NO_ZONE": { "zones": [], "filter": { "type": "MINION" } },
                "DUP_ZONE": { "zones": ["hand", "hand"], "filter": { "type": "MINION" } },
                "BAD_ZONE": { "zones": ["grave"], "filter": { "type": "MINION" } },
                "BOTH": { "zones": ["hand"], "filter": { "type": "MINION" }, "branches": [{ "label": "a", "filter": { "type": "SPELL" } }] },
                "NEITHER": { "zones": ["hand"] },
                "EMPTY": { "zones": ["hand"], "filter": {} },
                "EMPTY_ANY": { "zones": ["hand"], "filter": { "any": [{ "type": "SPELL" }, {}] } },
                "STATE": { "zones": ["hand", "deck"], "filter": { "race": "DEMON", "notInInitialDeck": true } },
                "SOURCE": { "zones": ["hand"], "filter": { "type": "SPELL", "source": "deck" } },
                "NESTED_STATE": { "zones": ["hand"], "filter": { "any": [{ "type": "SPELL", "costState": "remainingMana" }] } },
                "NO_BRANCH": { "zones": ["hand"], "branches": [] },
                "DUP_LABEL": { "zones": ["hand"], "branches": [{ "label": "a", "filter": { "type": "SPELL" } }, { "label": "a", "filter": { "type": "MINION" } }] },
                "BLANK_LABEL": { "zones": ["hand"], "branches": [{ "label": "", "filter": { "type": "SPELL" } }] },
                "TYPO": { "zones": ["hand"], "filter": { "spellschool": "FIRE" } },
                "NOT_OBJECT": 3
            }"#,
        );
        assert_eq!(t.rules().keys().collect::<Vec<_>>(), ["OK"]);
        assert_eq!(issues.len(), 15, "{issues:#?}");
        for needle in [
            "NO_ZONE zones 为空",
            "DUP_ZONE zones 有重复",
            "BAD_ZONE 结构非法",
            "BOTH 须恰好写 filter 或 branches 之一",
            "NEITHER 须恰好写 filter 或 branches 之一",
            "EMPTY 过滤器为空",
            "EMPTY_ANY any 子池为空",
            "STATE 过滤器用了对局状态键 notInInitialDeck",
            "SOURCE 过滤器用了对局状态键 source",
            "NESTED_STATE 过滤器用了对局状态键 costState",
            "NO_BRANCH branches 为空",
            "DUP_LABEL 分支 label a 重复",
            "BLANK_LABEL 分支 label 为空",
            "TYPO 结构非法",
            "NOT_OBJECT 应是对象",
        ] {
            assert!(
                issues.iter().any(|i| i.contains(needle)),
                "缺留痕「{needle}」：{issues:#?}"
            );
        }
    }

    #[test]
    fn named_ids_register_in_their_own_table_and_missing_file_registers_nothing() {
        let (t, issues) = load(
            r#"{
                "ETC_068": { "zones": ["hand", "deck"], "filter": { "ids": ["ETC_070", "ETC_069"] } },
                "CATA_472": { "zones": ["hand", "deck"], "filter": { "type": "MINION", "mechanic": "END_OF_TURN_TRIGGER", "excludeIds": ["TIME_706"] } },
                "X": { "zones": ["hand"], "filter": { "any": [{ "ids": ["ETC_069", "A_1"] }, { "type": "SPELL" }] } }
            }"#,
        );
        assert!(issues.is_empty(), "{issues:?}");
        let tables: Vec<_> = t.rule_tables().into_iter().map(Result::unwrap).collect();
        let names: Vec<&str> = tables.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["HIGHLIGHT_RULES", "HIGHLIGHT_NAMED_IDS"]);
        assert_eq!(tables[1].ids, ["ETC_070", "ETC_069", "TIME_706", "A_1"]);
        assert_eq!(tables[0].game_build.as_deref(), Some("256589"));
        assert!(tables[0].expect.as_ref().is_some_and(|e| {
            e.types
                .as_deref()
                .is_some_and(|types| types.iter().any(|t| t == "HERO_POWER"))
        }));

        let mut missing = RuleLoader::from_texts(IndexMap::new());
        let t = HighlightTables::load(&mut missing);
        assert!(t.rules().is_empty());
        assert!(t.highlight_of("ETC_068").is_none());
        assert!(t.rule_tables().is_empty(), "文件没装上时不登记");
        assert_eq!(missing.issues().len(), 1);
        assert_eq!(missing.issues()[0].file, "highlights.json");
        assert_eq!(missing.issues()[0].reason, "not found");
    }

    #[test]
    fn non_static_key_names_the_first_state_key() {
        let f =
            |json: serde_json::Value| -> GenPoolFilter { serde_json::from_value(json).unwrap() };
        assert_eq!(
            non_static_key(&f(serde_json::json!({ "race": "DRAGON", "maxCost": 3 }))),
            None
        );
        assert_eq!(
            non_static_key(&f(
                serde_json::json!({ "type": "MINION", "poolClasses": ["PALADIN"], "excludeClasses": ["MAGE"] })
            )),
            None,
            "固定职业集是卡面事实"
        );
        assert_eq!(
            non_static_key(&f(
                serde_json::json!({ "type": "SPELL", "costState": "remainingMana" })
            )),
            Some("costState")
        );
        assert_eq!(
            non_static_key(&f(serde_json::json!({ "type": "SPELL", "anyClass": true }))),
            Some("anyClass")
        );
        assert_eq!(
            non_static_key(&f(
                serde_json::json!({ "any": [{ "type": "SPELL" }, { "type": "MINION", "lastPlayed": true }] })
            )),
            Some("lastPlayed")
        );
        assert_eq!(
            non_static_key(&f(
                serde_json::json!({ "branches": [{ "label": "x", "filter": { "type": "SPELL" } }] })
            )),
            Some("branches")
        );
    }

    #[test]
    fn derived_facts_are_independent_and_three_valued() {
        use crate::cards_db::CardData;
        use crate::test_support::MapCardsDb;
        let card = CardData {
            id: "C".into(),
            card_type: Some("MINION".into()),
            mechanics: Some(vec!["BATTLECRY".into()]),
            ..CardData::default()
        };
        let mut db = MapCardsDb::from_cards([card.clone()]);
        let run = |db: &MapCardsDb, value| {
            highlight_filter_matches(db, &card, &serde_json::from_value(value).unwrap())
        };
        assert_eq!(run(&db, serde_json::json!({"mechanic":"PREPARE"})), None);
        assert_eq!(
            run(&db, serde_json::json!({"excludeMechanic":"PREPARE"})),
            None
        );
        assert_eq!(
            run(
                &db,
                serde_json::json!({"any":[{"mechanic":"PREPARE"},{"type":"MINION"}]})
            ),
            Some(true)
        );
        assert_eq!(
            run(
                &db,
                serde_json::json!({"any":[{"mechanic":"PREPARE"},{"type":"SPELL"}]})
            ),
            None
        );
        assert_eq!(
            run(
                &db,
                serde_json::json!({"all":[{"mechanic":"PREPARE"},{"type":"SPELL"}]})
            ),
            Some(false)
        );
        assert_eq!(
            run(
                &db,
                serde_json::json!({"all":[{"mechanic":"PREPARE"},{"type":"MINION"}]})
            ),
            None
        );
        db.highlight_tags.insert("C".into(), vec!["PREPARE".into()]);
        db.unknown_facts.push("C".into());
        assert_eq!(
            run(
                &db,
                serde_json::json!({"all":[{"mechanic":"PREPARE"},{"mechanic":"BATTLECRY"}]})
            ),
            Some(true)
        );
        assert_eq!(
            run(&db, serde_json::json!({"excludeMechanic":"PREPARE"})),
            Some(false)
        );
        let filter = serde_json::from_value(serde_json::json!({"mechanic":"PREPARE"})).unwrap();
        assert!(
            !crate::rules::gen_pool::card_matches_gen_pool_shape(
                &crate::rules::gen_pool::gen_pool_card_of(&card),
                &filter
            ),
            "highlight tags cannot enter ordinary generation mechanics"
        );
        db.highlight_tags.insert("C".into(), Vec::new());
        assert_eq!(
            run(&db, serde_json::json!({"mechanic":"PREPARE"})),
            Some(false)
        );
        assert_eq!(
            run(&db, serde_json::json!({"excludeMechanic":"PREPARE"})),
            Some(true)
        );
    }

    #[test]
    fn nested_non_static_and_empty_conjunctions_are_rejected() {
        for value in [
            serde_json::json!({"all":[]}),
            serde_json::json!({"all":[{}]}),
            serde_json::json!({"all":[{"any":[{"costState":"remainingMana"}]}]}),
        ] {
            let filter = serde_json::from_value(value).unwrap();
            assert!(check_static_filter(&filter).is_err());
        }
    }
}
