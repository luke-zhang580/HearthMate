//! `archive/electron-ts:src/main/trackerRelated.ts` 的机械翻译：`dynamicRelated` 的纯函数。
//!
//! 早期只落地了**不依赖规则层入参形状**的那些（费用分桶、生成池排序、
//! Fizzle 手牌预览、按 id 取卡）；其余的已补齐：`remainingDrawPoolCards` /
//! `handAffectCards` / `resolveDeckAffectRelated` / `excludeGenPoolSelf` /
//! `zoneMatchesGenPool` / `refineDiedGenPool` / `diedAfterMyLastTurn` /
//! `collectGraveGenPoolCards` / `tessOracleCards` / `mixtapeOracleCards`。
//! 它们的入参形状（[`GenPoolFilter`] / [`DrawPoolFilter`] / [`DeckAffectRule`]）
//! 现在直接用规则层自己的类型。
//!
//! 卡库查询一律走 [`CardsDb`] 而不是闭包：TS 里传的 `(id) => this.cardsDb.get(id)`
//! 只是为了绕开 `this` 绑定，Rust 侧没有这个问题。

use indexmap::{IndexMap, IndexSet};

use crate::card_id::strip_set_prefix;
use crate::cards_db::{CardData, CardsDb};
use crate::collate::compare_card_name;
use crate::rules::deck_affect::{
    card_matches_deck_affect, entity_matches_deck_affect, DeckAffectRule, DeckAffectSource,
    HandAffectEntity,
};
use crate::rules::gen_pool::{
    card_matches_gen_pool, card_matches_gen_pool_shape, gen_pool_card_of, GenPoolFilter,
    GenPoolSource,
};
use crate::rules::pools::{card_matches_draw_pool, draw_pool_card_of, DrawPoolFilter};
use crate::types::{
    AffectKind, CardLiteVM, DynamicRelatedKind, DynamicRelatedVM, GraveKind, MatchSide, OracleKind,
    PoolSource,
};

use super::model::{DeckEntry, GraveEntry};

pub(super) fn other_side(side: MatchSide) -> MatchSide {
    match side {
        MatchSide::Me => MatchSide::Opp,
        MatchSide::Opp => MatchSide::Me,
    }
}

/// 规则中的「对手」相对于被查询卡牌的控制方，而不是固定的客户端对手。
pub(super) fn relative_source_side(source: GenPoolSource, query: MatchSide) -> MatchSide {
    match source {
        GenPoolSource::OppDeck
        | GenPoolSource::OppDied
        | GenPoolSource::OppCast
        | GenPoolSource::OppPlayed
        | GenPoolSource::OppClass => other_side(query),
        _ => query,
    }
}

/// 同一隐藏区域被 OR / 多分支反复引用只计一次；各区域的未知张数分别相加。
/// 根契约没有逐分支未知数，这里表示整项查询涉及的未知范围，非某分支的命中数。
#[derive(Default)]
pub(super) struct PoolUnknowns {
    counts: [[i64; 3]; 2],
    hand_entities: [IndexSet<i64>; 2],
}

impl PoolUnknowns {
    pub(super) fn add(&mut self, source: GenPoolSource, side: MatchSide, count: i64) {
        let zone = match source {
            GenPoolSource::Hand => 0,
            GenPoolSource::Deck | GenPoolSource::OppDeck => 1,
            GenPoolSource::SecretsTriggered => 2,
            _ => return,
        };
        let entry = &mut self.counts[usize::from(side == MatchSide::Opp)][zone];
        *entry = (*entry).max(count);
    }

    pub(super) fn add_hand_entity(&mut self, side: MatchSide, entity_id: i64) {
        self.hand_entities[usize::from(side == MatchSide::Opp)].insert(entity_id);
    }

    pub(super) fn merge(&mut self, other: Self) {
        for (ours, theirs) in self
            .counts
            .iter_mut()
            .flatten()
            .zip(other.counts.iter().flatten())
        {
            *ours = (*ours).max(*theirs);
        }
        for (ours, theirs) in self.hand_entities.iter_mut().zip(other.hand_entities) {
            ours.extend(theirs);
        }
    }

    pub(super) fn count(&self) -> Option<i64> {
        let count = self
            .counts
            .iter()
            .flatten()
            .fold(0_i64, |n, count| n.saturating_add(*count));
        let count = self
            .hand_entities
            .iter()
            .fold(count, |n, ids| n.saturating_add(ids.len() as i64));
        (count > 0).then_some(count)
    }

    /// 隐藏身份的牌是否确定都在池里（U-7）：只有手牌 / 牌库来源、且池子不附加任何卡牌条件时
    /// 才确定；卡库查不到的已触发奥秘连身份和去重都不明。
    pub(super) fn certainly_in(&self, filter: &GenPoolFilter) -> bool {
        if self.count().is_none() {
            return true;
        }
        if self.counts.iter().any(|zones| zones[2] > 0) {
            return false;
        }
        GenPoolFilter {
            source: None,
            exclude_self: None,
            any_class: None,
            ..filter.clone()
        } == GenPoolFilter::default()
    }
}

pub(super) fn hand_pool_filter(filter: &DrawPoolFilter) -> GenPoolFilter {
    GenPoolFilter {
        card_type: filter.card_type.clone(),
        mechanic: filter.mechanic.clone(),
        race: filter.race.clone(),
        cost: filter.cost,
        min_cost: filter.min_cost,
        max_cost: filter.max_cost,
        attack: filter.attack,
        health: filter.health,
        has_race: filter.has_race,
        spell_school: filter.spell_school.clone(),
        ids: filter.ids.clone(),
        rarity: filter.rarity.clone(),
        any: filter
            .any
            .as_ref()
            .map(|any| any.iter().map(hand_pool_filter).collect()),
        source: Some(GenPoolSource::Hand),
        ..GenPoolFilter::default()
    }
}

/// 状态费用 / 相对费用解析后同样按费用筛选，未解析的过滤器与解析后的判定一致。
pub(super) fn hand_pool_needs_cost(filter: &GenPoolFilter) -> bool {
    filter.cost.is_some()
        || filter.cost_state.is_some()
        || filter.relative_cost.is_some()
        || filter.min_cost.is_some()
        || filter.max_cost.is_some()
        || filter.highest_cost == Some(true)
        || filter.highest_distinct.is_some()
        || filter
            .any
            .as_ref()
            .is_some_and(|any| any.iter().any(hand_pool_needs_cost))
}

pub(super) fn hand_pool_needs_attack(filter: &GenPoolFilter) -> bool {
    filter.attack.is_some()
        || filter.min_attack.is_some()
        || filter.odd_attack == Some(true)
        || filter
            .any
            .as_ref()
            .is_some_and(|any| any.iter().any(hand_pool_needs_attack))
}

pub(super) fn hand_pool_needs_health(filter: &GenPoolFilter) -> bool {
    filter.health.is_some()
        || filter
            .any
            .as_ref()
            .is_some_and(|any| any.iter().any(hand_pool_needs_health))
}

// TS `genPoolCostBuckets`（费用 → 张数）随 IR-G1c-11 删除：渲染层生成池弹层按 `genPoolCostKey`
// 就地分桶，宿主算好的 `costBuckets` 从来没有读者。

/// TS `sortGenPool`：按费用 → 卡名。
#[must_use]
pub fn sort_gen_pool(mut cards: Vec<CardData>) -> Vec<CardData> {
    cards.sort_by(|a, b| {
        a.cost
            .cmp(&b.cost)
            .then_with(|| compare_card_name(&a.name, &b.name))
    });
    cards
}

/// TS `lastPlayedTurnOf`：该侧上一完整回合号。
///
/// TURN 每名玩家各加 1：我方回合看 `turn-2`，对方回合看 `turn-1`。
#[must_use]
pub fn last_played_turn_of(side_is_me: bool, game_turn: i64, my_turn: bool) -> Option<i64> {
    let back = if side_is_me == my_turn { 2 } else { 1 };
    let t = game_turn - back;
    (t >= 1).then_some(t)
}

/// TS `fizzleHandPreview`：打出前快照口径，只去掉一张 Fizzle（`ETC_113`）。
#[must_use]
pub fn fizzle_hand_preview(
    hand: impl Iterator<Item = String>,
    oracle_base_id: &dyn Fn(&str) -> String,
) -> Vec<String> {
    let mut skipped = false;
    let mut out = Vec::new();
    for id in hand {
        if id.is_empty() {
            continue;
        }
        if !skipped && oracle_base_id(&id) == "ETC_113" {
            skipped = true;
            continue;
        }
        out.push(id);
    }
    out
}

/// TS `oracleCardsFromIds`：按 id 取卡，空 id 与查不到的只计入 `unknownCount`。
///
/// 两处按 oracle 种类分叉（TS 同名函数的 `keepDupes` / `preserveOrder`）：
///
/// - `held3` / `fizzle` **保留重复**（同名法术施放两次要显示两次 / 手牌里两张同名牌）；
/// - `fizzle` **保持原序**（它是手牌快照，顺序即手牌序），其余按（费用，卡名）排序。
#[must_use]
pub fn oracle_cards_from_ids(
    oracle_kind: OracleKind,
    ids: &[String],
    lookup: &dyn Fn(&str) -> Option<CardLiteVM>,
) -> DynamicRelatedVM {
    let keep_dupes = matches!(oracle_kind, OracleKind::Held3 | OracleKind::Fizzle);
    let preserve_order = oracle_kind == OracleKind::Fizzle;
    let mut cards: Vec<CardLiteVM> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut unknown = 0;
    for id in ids {
        if id.is_empty() {
            unknown += 1;
            continue;
        }
        let Some(c) = lookup(id) else {
            unknown += 1;
            continue;
        };
        if !keep_dupes && seen.contains(&c.card_id) {
            continue;
        }
        seen.push(c.card_id.clone());
        cards.push(c);
    }
    if !preserve_order {
        cards.sort_by(|a, b| {
            a.cost
                .cmp(&b.cost)
                .then_with(|| compare_card_name(&a.name, &b.name))
        });
    }
    DynamicRelatedVM {
        kind: DynamicRelatedKind::Oracle,
        oracle_kind: Some(oracle_kind),
        cards,
        unknown_count: (unknown > 0).then_some(unknown),
        ..DynamicRelatedVM::default()
    }
}

/* ══════════════ 抽牌池 / 牌库加成 ══════════════ */

/// TS `remainingDrawPoolCards`：已导入卡组中 `remaining > 0` 且符合抽牌过滤的牌。
///
/// 不猜测未知离库：`remaining` 是卡组模型算出来的确定值。
#[must_use]
pub fn remaining_draw_pool_cards<'a>(
    entries: impl Iterator<Item = &'a DeckEntry>,
    cards: &dyn CardsDb,
    filter: &DrawPoolFilter,
) -> Vec<CardData> {
    let mut out = Vec::new();
    for e in entries {
        if e.remaining <= 0 {
            continue;
        }
        let Some(c) = cards.get_by_dbf(e.dbf_id) else {
            continue;
        };
        if card_matches_draw_pool(&draw_pool_card_of(c), filter) {
            out.push(c.clone());
        }
    }
    sort_gen_pool(out)
}

/// TS `handAffectCards`：当前手牌中仍受减费 / 加成影响的牌（按 cardId 去重）。
///
/// 入参是**实体级**上下文而不是一串 cardId：来源谓词（`gained` / `foreign` /
/// `includeDeck`）问的是「这一张是怎么到我手里的」，只有实体答得上来。
/// 形态判定仍走 [`card_matches_deck_affect`]，两道筛都过才算受影响。
#[must_use]
pub fn hand_affect_cards<'a>(
    entities: impl Iterator<Item = &'a HandAffectEntity>,
    cards: &dyn CardsDb,
    rule: &DeckAffectRule,
) -> Vec<CardData> {
    let mut out: Vec<CardData> = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for entity in entities {
        let id = entity.card_id.as_str();
        if id.is_empty() || seen.contains(&id) {
            continue;
        }
        if !entity_matches_deck_affect(entity, rule) {
            continue;
        }
        let Some(c) = cards.get_by_alias(id) else {
            continue;
        };
        if card_matches_deck_affect(&draw_pool_card_of(c), rule) {
            seen.push(id);
            out.push(c.clone());
        }
    }
    sort_gen_pool(out)
}

/// [`resolve_deck_affect_related`] 的产物：`affected` 或 `drawpool` 一块。
#[derive(Debug, Clone, PartialEq)]
pub struct DeckAffectRelated {
    pub kind: DynamicRelatedKind,
    pub affect_kind: Option<AffectKind>,
    pub cards: Vec<CardData>,
    /// 确定在块内、但身份隐藏的张数（界面画背面牌）。成员资格拿不准时整块不出，不在这里计数（U-7）。
    pub unknown_count: Option<i64>,
    /// 只有手牌来源的加成类填 `Hand`（界面据此用“会加成的手牌”标题）；减费类不填，保留原措辞。
    pub pool_source: Option<PoolSource>,
}

/// 手牌来源规则的 `pool_source`：只有加成类标出手牌。
#[must_use]
pub fn hand_affect_pool_source(affect: AffectKind) -> Option<PoolSource> {
    (affect == AffectKind::Buff).then_some(PoolSource::Hand)
}

/// TS `resolveDeckAffectRelated`：手牌减费 / 加成优先于抽牌池。
///
/// **三态返回**，与 TS 的 `undefined | null | object` 一一对应：
///
/// | Rust | TS | 含义 |
/// | --- | --- | --- |
/// | `None` | `undefined` | 不是减费 / 抽牌查询卡，调用方继续走 genpool / oracle |
/// | `Some(None)` | `null` | 是这类卡，但当前无从展开（没导入卡组 / 手牌里一张都不受影响）→ 隐藏 |
/// | `Some(Some(x))` | 对象 | 展示 |
///
/// `hand_unknown` 只对 `includeDeck` 规则返回 `Some`：那类卡（神秘访客）连牌库里
/// 身份未知的复制也影响。未知数 > 0 时拿不准它们是否受影响，整块不出（U-7）。
/// `remaining_draw` 回 `None`：补充事实未知的牌让池的成员拿不准（CDB-2），同样整块不出。
#[must_use]
pub fn resolve_deck_affect_related(
    affect: Option<&DeckAffectRule>,
    draw_filter: Option<&DrawPoolFilter>,
    has_imported_deck: bool,
    remaining_draw: &dyn Fn(&DrawPoolFilter) -> Option<Vec<CardData>>,
    hand_cards: &dyn Fn(&DeckAffectRule) -> Vec<CardData>,
    hand_unknown: &dyn Fn(&DeckAffectRule) -> Option<i64>,
) -> Option<Option<DeckAffectRelated>> {
    if let Some(rule) = affect.filter(|a| a.source == DeckAffectSource::Hand) {
        // 牌库里身份未知的牌拿不准是否受影响，只列已知的会把部分结果当成完整列表（U-7）
        if hand_unknown(rule).is_some_and(|n| n > 0) {
            return Some(None);
        }
        let cards = hand_cards(rule);
        if !cards.is_empty() {
            return Some(Some(DeckAffectRelated {
                kind: DynamicRelatedKind::Affected,
                affect_kind: rule.affect,
                cards,
                unknown_count: None,
                pool_source: rule.affect.and_then(hand_affect_pool_source),
            }));
        }
        if let Some(draw) = draw_filter.filter(|_| has_imported_deck) {
            return Some(remaining_draw(draw).map(|cards| DeckAffectRelated {
                kind: DynamicRelatedKind::Drawpool,
                affect_kind: None,
                cards,
                unknown_count: None,
                pool_source: None,
            }));
        }
        return Some(None);
    }
    if let Some(draw) = draw_filter {
        if !has_imported_deck {
            return Some(None);
        }
        return Some(remaining_draw(draw).map(|cards| DeckAffectRelated {
            kind: DynamicRelatedKind::Drawpool,
            affect_kind: affect.and_then(|a| a.affect),
            cards,
            unknown_count: None,
            pool_source: None,
        }));
    }
    if let Some(rule) = affect.filter(|a| a.source == DeckAffectSource::Deck) {
        if !has_imported_deck {
            return Some(None);
        }
        // 空表也交出去：只剩身份隐藏的洗入牌时，调用方按背面朝上补张数，与抽牌池同口径（复审 H-9）
        let Some(cards) = remaining_draw(&rule.filter) else {
            return Some(None);
        };
        return Some(Some(DeckAffectRelated {
            kind: DynamicRelatedKind::Affected,
            affect_kind: rule.affect,
            cards,
            unknown_count: None,
            pool_source: None,
        }));
    }
    None
}

/* ══════════════ 生成池纯函数 ══════════════ */

/// TS `excludeGenPoolSelf`：除非 `excludeSelf: false`，否则剔掉查询卡自身。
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

/// TS `zoneMatchesGenPool`：对局内集合（牌库 / 手牌 / 墓地 / 时间线）的匹配口径。
///
/// 无职业限定时只做形态匹配——牌已经在这一区里了，再按「玩家职业 + 中立」裁一遍
/// 会把偷来 / 发现来的异职业牌误删。`classOnly` / `excludePlayerClass` /
/// `poolClasses` 三者任一存在时职业仍是规则的一部分，走完整匹配。
#[must_use]
pub fn zone_matches_gen_pool(card: &CardData, filter: &GenPoolFilter, klass: Option<&str>) -> bool {
    let class_locked = filter.class_only == Some(true)
        || filter.exclude_player_class == Some(true)
        || filter
            .pool_classes
            .as_deref()
            .is_some_and(|c| !c.is_empty());
    let projected = gen_pool_card_of(card);
    if class_locked {
        card_matches_gen_pool(&projected, &filter.without_source_and_any_class(), klass)
    } else {
        card_matches_gen_pool_shape(&projected, &filter.without_source())
    }
}

/// 对局内集合的相对过滤器：最高费 / 前 N 张不同卡，保留末档同费的所有候选。
#[must_use]
pub fn refine_died_gen_pool(cards: Vec<CardData>, filter: &GenPoolFilter) -> Vec<CardData> {
    let mut out = cards;
    if filter.highest_cost == Some(true) && !out.is_empty() {
        let max = out.iter().map(|c| c.cost).max().unwrap_or(0);
        out.retain(|c| c.cost == max);
    }
    if let Some(n) = filter.highest_distinct.filter(|n| *n > 0) {
        let take = usize::try_from(n).unwrap_or(usize::MAX).min(out.len());
        out.sort_by(|a, b| {
            b.cost
                .cmp(&a.cost)
                .then_with(|| compare_card_name(&a.name, &b.name))
        });
        if take > 0 {
            // 同费时游戏会随机选择；候选池不能按本地化名称替游戏选定其中几张。
            let cutoff = out[take - 1].cost;
            out.retain(|c| c.cost >= cutoff);
        }
    }
    out
}

/// TS `diedAfterMyLastTurn`：对手回合 + 当前你的回合（「你上一个回合之后」）。
#[must_use]
pub fn died_after_my_last_turn(turns: Option<&[i64]>, game_turn: i64, my_turn: bool) -> bool {
    let Some(turns) = turns.filter(|t| !t.is_empty()) else {
        return false;
    };
    let min_turn = if my_turn {
        (game_turn - 1).max(1)
    } else {
        game_turn
    };
    turns.iter().any(|x| *x >= min_turn)
}

/// TS `collectGraveGenPoolCards`：从某侧墓地按 `kind` 取匹配集合。
#[must_use]
pub fn collect_grave_gen_pool_cards(
    grave: &IndexMap<String, GraveEntry>,
    filter: &GenPoolFilter,
    klass: Option<&str>,
    kind: GraveKind,
    cards_db: &dyn CardsDb,
    game_turn: i64,
    my_turn: bool,
) -> Vec<CardData> {
    let mut matched: Vec<(CardData, i64)> = Vec::new();
    for e in grave.values() {
        if e.kind != kind {
            continue;
        }
        if kind == GraveKind::Died {
            if filter.died_this_turn == Some(true)
                && !e
                    .died_turns
                    .as_deref()
                    .is_some_and(|t| t.contains(&game_turn))
            {
                continue;
            }
            if filter.died_after_my_last_turn == Some(true)
                && !died_after_my_last_turn(e.died_turns.as_deref(), game_turn, my_turn)
            {
                continue;
            }
        }
        let Some(c) = cards_db.get_by_alias(&e.card_id) else {
            continue;
        };
        if !zone_matches_gen_pool(c, filter, klass) {
            continue;
        }
        let seq = e.last_seq.unwrap_or(0);
        if let Some((_, previous)) = matched.iter_mut().find(|(card, _)| card.id == c.id) {
            *previous = (*previous).max(seq);
        } else {
            matched.push((c.clone(), seq));
        }
    }
    if kind == GraveKind::Died && filter.last_died == Some(true) {
        if matched.is_empty() {
            return Vec::new();
        }
        let max_seq = matched.iter().map(|(_, s)| *s).max().unwrap_or(0);
        if max_seq <= 0 {
            return Vec::new();
        }
        matched.retain(|(_, s)| *s == max_seq);
    }
    sort_gen_pool(refine_died_gen_pool(
        matched.into_iter().map(|(c, _)| c).collect(),
        filter,
    ))
}

/* ══════════════ 两个 oracle 的取卡（对齐 TS） ══════════════ */

/// TS `tessOracleCards`：本局我方打出的**其他职业**牌。
///
/// 三处易错点：`n <= 0` 的条目跳过；卡库没有职业信息时只计
/// `unknownCount += n`（**按张数，不是按条目**），绝不猜；
/// 多职业卡看 `classes` 数组（含我方职业即排除），单职业卡才看 `cardClass`。
#[must_use]
pub fn tess_oracle_cards(
    my_played: &IndexMap<String, i64>,
    my_klass: &str,
    cards_db: &dyn CardsDb,
) -> DynamicRelatedVM {
    let mut cards: Vec<CardData> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut unknown = 0;
    for (id, n) in my_played {
        if *n <= 0 {
            continue;
        }
        let card = cards_db.get_by_alias(id);
        let Some((card, other)) =
            card.and_then(|c| card_is_other_class(c, my_klass).map(|o| (c, o)))
        else {
            unknown += *n;
            continue;
        };
        if !other || seen.contains(&card.id) {
            continue;
        }
        seen.push(card.id.clone());
        cards.push(card.clone());
    }
    let cards = sort_gen_pool(cards);
    DynamicRelatedVM {
        kind: DynamicRelatedKind::Oracle,
        oracle_kind: Some(OracleKind::Tess),
        cards: cards.iter().map(CardData::to_lite).collect(),
        unknown_count: (unknown > 0).then_some(unknown),
        ..DynamicRelatedVM::default()
    }
}

/// 「另一个职业的牌」的唯一判定（tess 与 `deckAffect` 的 `otherClass` 共用，IR-A2-06）。
///
/// 多职业卡看 `classes`（含我方职业即不是他职业；跨越时空的 `END_*` 在快照里 `cardClass`
/// 为空、只有 `classes`），单职业卡才看 `cardClass`（中立不算他职业）。
/// 卡库没有职业信息时返回 `None`，由调用方决定怎么计（tess 记「未知」，不猜）。
#[must_use]
pub fn card_is_other_class(card: &CardData, my_klass: &str) -> Option<bool> {
    let classes: Vec<&str> = card
        .classes
        .as_deref()
        .map(|v| {
            v.iter()
                .map(String::as_str)
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let klass = card.card_class.as_deref().unwrap_or("");
    if klass.is_empty() && classes.is_empty() {
        return None;
    }
    let is_mine = if classes.is_empty() {
        klass == "NEUTRAL" || klass == my_klass
    } else {
        classes.contains(&my_klass)
    };
    Some(!is_mine)
}

/// TS `mixtapeOracleCards`：本局对手打出过的牌。
///
/// 去重键是**剥前缀后的 id**（C-19：`X` 与 `CORE_X` 是同一张，不再各成一条），
/// 未知身份按张数累加进 `unknownCount`。
#[must_use]
pub fn mixtape_oracle_cards(
    opp_played: &IndexMap<String, i64>,
    cards_db: &dyn CardsDb,
) -> DynamicRelatedVM {
    let mut cards: Vec<CardData> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut unknown = 0;
    for (id, n) in opp_played {
        if *n <= 0 {
            continue;
        }
        let Some(card) = cards_db.get_by_alias(id) else {
            unknown += *n;
            continue;
        };
        let key = strip_set_prefix(&card.id).to_string();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        cards.push(card.clone());
    }
    let cards = sort_gen_pool(cards);
    DynamicRelatedVM {
        kind: DynamicRelatedKind::Oracle,
        oracle_kind: Some(OracleKind::Mixtape),
        cards: cards.iter().map(CardData::to_lite).collect(),
        unknown_count: (unknown > 0).then_some(unknown),
        ..DynamicRelatedVM::default()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        fizzle_hand_preview, hand_pool_needs_attack, hand_pool_needs_cost, last_played_turn_of,
        sort_gen_pool,
    };
    use crate::cards_db::CardData;
    use crate::rules::gen_pool::GenPoolFilter;

    #[test]
    fn hand_pool_needs_cover_resolved_costs_and_odd_attack() {
        let filter = |json| serde_json::from_value::<GenPoolFilter>(json).unwrap();
        let state = filter(serde_json::json!({ "costState": "remainingMana" }));
        let relative = filter(serde_json::json!({ "relativeCost": { "source": "handCards" } }));
        let odd = filter(serde_json::json!({ "any": [{ "oddAttack": true }] }));
        assert!(hand_pool_needs_cost(&state) && hand_pool_needs_cost(&relative));
        assert!(hand_pool_needs_attack(&odd) && !hand_pool_needs_attack(&state));
    }

    fn card(name: &str, cost: i64) -> CardData {
        CardData {
            id: name.into(),
            name: name.into(),
            cost,
            ..CardData::default()
        }
    }

    #[test]
    fn gen_pool_sorts_by_cost_then_name() {
        let out = sort_gen_pool(vec![card("b", 2), card("a", 2), card("z", 1)]);
        assert_eq!(
            out.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            vec!["z", "a", "b"]
        );
    }

    #[test]
    fn last_played_turn_looks_back_two_on_my_turn() {
        // 我方回合、turn=5：我上一回合是 3
        assert_eq!(last_played_turn_of(true, 5, true), Some(3));
        // 我方回合、turn=5：对方上一回合是 4
        assert_eq!(last_played_turn_of(false, 5, true), Some(4));
        assert_eq!(last_played_turn_of(true, 2, true), None);
    }

    #[test]
    fn fizzle_preview_drops_exactly_one_self() {
        let hand = ["ETC_113", "X", "CORE_ETC_113"].map(String::from);
        let base = |id: &str| crate::card_id::strip_set_prefix(id).to_string();
        assert_eq!(
            fizzle_hand_preview(hand.into_iter(), &base),
            vec!["X".to_string(), "CORE_ETC_113".to_string()]
        );
    }
}
