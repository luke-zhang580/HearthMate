//! `archive/electron-ts:src/main/trackerRelated.ts` 的机械翻译：`dynamicRelated` 的纯函数。
//!
//! 波次 1 只落地了**不依赖规则层入参形状**的那些（费用分桶、生成池排序、
//! Fizzle 手牌预览、按 id 取卡）；W2-core 把其余的补齐：`remainingDrawPoolCards` /
//! `handAffectCards` / `resolveDeckAffectRelated` / `excludeGenPoolSelf` /
//! `zoneMatchesGenPool` / `refineDiedGenPool` / `diedAfterMyLastTurn` /
//! `collectGraveGenPoolCards` / `tessOracleCards` / `mixtapeOracleCards`。
//! 它们的入参形状（[`GenPoolFilter`] / [`DrawPoolFilter`] / [`DeckAffectRule`]）
//! 现在直接用规则层自己的类型。
//!
//! 卡库查询一律走 [`CardsDb`] 而不是闭包：TS 里传的 `(id) => this.cardsDb.get(id)`
//! 只是为了绕开 `this` 绑定，Rust 侧没有这个问题。

use indexmap::IndexMap;

use crate::card_id::strip_set_prefix;
use crate::cards_db::{CardData, CardsDb};
use crate::collate::compare_card_name;
use crate::rules::deck_affect::{
    card_matches_deck_affect, entity_matches_deck_affect, DeckAffectRule, DeckAffectSource,
    HandAffectEntity,
};
use crate::rules::gen_pool::{
    card_matches_gen_pool, card_matches_gen_pool_shape, gen_pool_card_of, GenPoolFilter,
};
use crate::rules::pools::{card_matches_draw_pool, draw_pool_card_of, DrawPoolFilter};
use crate::types::{
    AffectKind, CardLiteVM, DynamicRelatedKind, DynamicRelatedVM, GraveKind, OracleKind,
};

use super::model::{DeckEntry, GraveEntry};

/// TS `genPoolCostBuckets`：费用 → 张数（键是费用的字符串形式，按数值升序）。
#[must_use]
pub fn gen_pool_cost_buckets(cards: &[CardData]) -> IndexMap<String, i64> {
    let mut by_cost: Vec<(i64, i64)> = Vec::new();
    for c in cards {
        match by_cost.iter_mut().find(|(k, _)| *k == c.cost) {
            Some((_, n)) => *n += 1,
            None => by_cost.push((c.cost, 1)),
        }
    }
    by_cost.sort_by_key(|(k, _)| *k);
    by_cost
        .into_iter()
        .map(|(k, n)| (k.to_string(), n))
        .collect()
}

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

/* ══════════════ 抽牌池 / 牌库加成（W2-core 补） ══════════════ */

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
        let Some(c) = cards.get(id) else { continue };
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
    /// 牌库里身份未知、可能也受影响的张数（只有 `includeDeck` 规则给；
    /// 为 0 也要写出来——「已知 0 张未知」和「没这回事」不是一个意思）
    pub unknown_count: Option<i64>,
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
/// 身份未知的复制也影响，「一张已知的都没有」不等于「没得可说」——
/// 未知数 > 0 时照样出块。
#[must_use]
pub fn resolve_deck_affect_related(
    affect: Option<&DeckAffectRule>,
    draw_filter: Option<&DrawPoolFilter>,
    has_imported_deck: bool,
    remaining_draw: &dyn Fn(&DrawPoolFilter) -> Vec<CardData>,
    hand_cards: &dyn Fn(&DeckAffectRule) -> Vec<CardData>,
    hand_unknown: &dyn Fn(&DeckAffectRule) -> Option<i64>,
) -> Option<Option<DeckAffectRelated>> {
    if let Some(rule) = affect.filter(|a| a.source == DeckAffectSource::Hand) {
        let cards = hand_cards(rule);
        let unknown = hand_unknown(rule);
        if !cards.is_empty() || unknown.is_some_and(|n| n > 0) {
            return Some(Some(DeckAffectRelated {
                kind: DynamicRelatedKind::Affected,
                affect_kind: Some(rule.affect),
                cards,
                unknown_count: unknown,
            }));
        }
        if let Some(draw) = draw_filter.filter(|_| has_imported_deck) {
            return Some(Some(DeckAffectRelated {
                kind: DynamicRelatedKind::Drawpool,
                affect_kind: None,
                cards: remaining_draw(draw),
                unknown_count: None,
            }));
        }
        return Some(None);
    }
    if let Some(draw) = draw_filter {
        if !has_imported_deck {
            return Some(None);
        }
        return Some(Some(DeckAffectRelated {
            kind: DynamicRelatedKind::Drawpool,
            affect_kind: affect.map(|a| a.affect),
            cards: remaining_draw(draw),
            unknown_count: None,
        }));
    }
    if let Some(rule) = affect.filter(|a| a.source == DeckAffectSource::Deck) {
        if !has_imported_deck {
            return Some(None);
        }
        let cards = remaining_draw(&rule.filter);
        if cards.is_empty() {
            return Some(None);
        }
        return Some(Some(DeckAffectRelated {
            kind: DynamicRelatedKind::Affected,
            affect_kind: Some(rule.affect),
            cards,
            unknown_count: None,
        }));
    }
    None
}

/* ══════════════ 生成池纯函数（W2-core 补） ══════════════ */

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

/// TS `refineDiedGenPool`：对局内集合的相对过滤器（最高费 / 前 N 张不同卡）。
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
        out.truncate(take);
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
    let mut seen: Vec<String> = Vec::new();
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
        let Some(c) = cards_db.get(&e.card_id) else {
            continue;
        };
        if seen.contains(&c.id) || !zone_matches_gen_pool(c, filter, klass) {
            continue;
        }
        seen.push(c.id.clone());
        matched.push((c.clone(), e.last_seq.unwrap_or(0)));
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

/* ══════════════ 两个 oracle 的取卡（W2-core 对齐 TS） ══════════════ */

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
        let card = cards_db.get(id);
        let classes: Vec<&str> = card
            .and_then(|c| c.classes.as_deref())
            .map(|v| {
                v.iter()
                    .map(String::as_str)
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let klass = card.and_then(|c| c.card_class.as_deref()).unwrap_or("");
        let Some(card) = card.filter(|_| !klass.is_empty() || !classes.is_empty()) else {
            unknown += *n;
            continue;
        };
        let is_mine = if classes.is_empty() {
            klass == "NEUTRAL" || klass == my_klass
        } else {
            classes.contains(&my_klass)
        };
        if is_mine || seen.contains(&card.id) {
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
        let Some(card) = cards_db.get(id) else {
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
    use super::{fizzle_hand_preview, gen_pool_cost_buckets, last_played_turn_of, sort_gen_pool};
    use crate::cards_db::CardData;

    fn card(name: &str, cost: i64) -> CardData {
        CardData {
            id: name.into(),
            name: name.into(),
            cost,
            ..CardData::default()
        }
    }

    #[test]
    fn cost_buckets_are_numeric_ascending() {
        let b = gen_pool_cost_buckets(&[card("a", 3), card("b", 1), card("c", 3)]);
        assert_eq!(
            b.keys().cloned().collect::<Vec<_>>(),
            vec!["1".to_string(), "3".to_string()]
        );
        assert_eq!(b["3"], 2);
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
