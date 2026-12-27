//! 竞技场逐 pick 评分：Firestone overlay 口径 + 透明卡组修正。
//!
//! 三张候选只认内存侧车读到的 cardId，不从牌池或参考榜推断。
//! 分数只来自已拉取的 Firestone 公开统计；缺样本不下伪分、不推荐。
//!
//! 输出结构用 `hm_contract::types::{ArenaOfferCard, ArenaWrKind, ArenaRedraftCardVM}`（契约，直出 IPC）。

use crate::cards::firestone::related_synergy_hit;
use crate::cards::strip_set_prefix;
pub use crate::cloud::parse::arena_stat_id_keys;
use crate::cloud::parse::{
    wilson_lower_bound, ArenaCardCloudStat, ARENA_CLASS_CONTEXTS, ARENA_MIN_WR_SAMPLE,
    ARENA_OVERLAY_LOW_DATA, WILSON_Z95,
};
use crate::meta::MetaCardStats;
use hm_contract::types::{ArenaOfferCard, ArenaRedraftCardVM, ArenaWrKind};
use hm_core::deckstring::BASIC_HERO_CARD_ID;
use indexmap::{IndexMap, IndexSet};

/// `cardsDb.firestoneRelatedIds` 注入点。
pub type RelatedIdsFn<'a> = &'a dyn Fn(&str) -> Vec<String>;
/// 卡面查询注入点（`cardsDb.get` 的 lite 投影）。
pub type ArenaLookupFn<'a> = &'a dyn Fn(&str) -> Option<ArenaOfferLookupCard>;

/// 竞技场统计表所属模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArenaStatsMode {
    Normal,
    Underground,
}

/// 按模式挑表。**普通 / 地下统计表不可交叉回退**；
/// 模式未知时仅 live 选秀可选用「当前有数据的那张表」，**普通优先**（普通是默认入口，
/// 新一轮普通选秀在第一局 / 第一次重抽之前 `run.mode` 未知，旧口径先取地下表打分）。
#[must_use]
pub fn pick_arena_cloud_map<'a, T>(
    run_mode: Option<ArenaStatsMode>,
    normal: Option<&'a IndexMap<String, T>>,
    underground: Option<&'a IndexMap<String, T>>,
    fallback_when_unknown: bool,
) -> (Option<&'a IndexMap<String, T>>, Option<ArenaStatsMode>) {
    match run_mode {
        Some(ArenaStatsMode::Underground) => (underground, Some(ArenaStatsMode::Underground)),
        Some(ArenaStatsMode::Normal) => (normal, Some(ArenaStatsMode::Normal)),
        None if fallback_when_unknown => {
            if normal.is_some_and(|m| !m.is_empty()) {
                (normal, Some(ArenaStatsMode::Normal))
            } else if underground.is_some_and(|m| !m.is_empty()) {
                (underground, Some(ArenaStatsMode::Underground))
            } else {
                (None, None)
            }
        }
        None => (None, None),
    }
}

/// 一个模式下的全职业表 + 职业分表。
///
/// 两张表都是**借用**：旧实现 `by_class` 按值持有，调用方每帧 / 每次重建
/// 都把「职业 → 卡表」整张深拷贝两份（每职业约 1500–3000 行），只为了选出其中一张。
#[derive(Debug, Default)]
pub struct ArenaStatBundle<'a, T> {
    pub global: Option<&'a IndexMap<String, T>>,
    pub by_class: Option<&'a IndexMap<String, std::sync::Arc<IndexMap<String, T>>>>,
}

/// [`pick_arena_stat_bundle_with_power`] 的结果。
#[derive(Debug)]
pub struct ArenaStatPick<'a, T> {
    pub map: Option<&'a IndexMap<String, T>>,
    pub stats_mode: Option<ArenaStatsMode>,
    /// `global` 或职业键（`mage` 等）。
    pub stats_context: Option<String>,
}

/// 组合「职业-英雄技能」分表键（如 `mage-hero_08bp`），与 Firestone 地下/双职业分表同口径。
#[must_use]
pub fn arena_hero_power_context(
    hero_class: Option<&str>,
    hero_power_card_id: Option<&str>,
) -> Option<String> {
    let cls = arena_class_context(hero_class)?;
    let power = hero_power_card_id
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 40
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })?
        .to_ascii_lowercase();
    Some(format!("{cls}-{power}"))
}

/// 职业分表优先（与 Firestone overlay 同源），缺表回退 global。
#[cfg(test)]
#[must_use]
fn pick_arena_stat_bundle<'a, T>(
    run_mode: Option<ArenaStatsMode>,
    hero_class: Option<&str>,
    normal: &'a ArenaStatBundle<'a, T>,
    underground: &'a ArenaStatBundle<'a, T>,
    fallback_when_unknown: bool,
) -> ArenaStatPick<'a, T> {
    pick_arena_stat_bundle_with_power(
        run_mode,
        hero_class,
        &[],
        normal,
        underground,
        fallback_when_unknown,
    )
}

/// 按 `{class}-{heroPower}` → `{class}` → `global` 顺序选用竞技场卡表。
#[must_use]
pub fn pick_arena_stat_bundle_with_power<'a, T>(
    run_mode: Option<ArenaStatsMode>,
    hero_class: Option<&str>,
    power_contexts: &[String],
    normal: &'a ArenaStatBundle<'a, T>,
    underground: &'a ArenaStatBundle<'a, T>,
    fallback_when_unknown: bool,
) -> ArenaStatPick<'a, T> {
    let (mode_map, mode) = pick_arena_cloud_map(
        run_mode,
        normal.global,
        underground.global,
        fallback_when_unknown,
    );
    if mode.is_none() && mode_map.is_none() {
        return ArenaStatPick {
            map: None,
            stats_mode: None,
            stats_context: None,
        };
    }
    let bundle = match mode {
        Some(ArenaStatsMode::Underground) => Some(underground),
        Some(ArenaStatsMode::Normal) => Some(normal),
        None => None,
    };
    if let Some(by_class) = bundle.and_then(|b| b.by_class) {
        for pctx in power_contexts {
            if let Some(class_map) = by_class.get(pctx).filter(|m| !m.is_empty()) {
                return ArenaStatPick {
                    map: Some(class_map),
                    stats_mode: mode,
                    stats_context: Some(pctx.clone()),
                };
            }
        }
        if let Some(ctx) = arena_class_context(hero_class) {
            if let Some(class_map) = by_class.get(&ctx).filter(|m| !m.is_empty()) {
                return ArenaStatPick {
                    map: Some(class_map),
                    stats_mode: mode,
                    stats_context: Some(ctx),
                };
            }
        }
    }
    ArenaStatPick {
        map: mode_map,
        stats_mode: mode,
        stats_context: mode_map.map(|_| "global".to_string()),
    }
}

/// 英雄卡 → 职业码。卡库查得到且非中立时优先，否则按 `HERO_<两位数>` 在基础英雄表
/// （[`BASIC_HERO_CARD_ID`]）里反查。
#[must_use]
pub fn arena_hero_card_class(
    hero_card_id: Option<&str>,
    lookup_class: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    let hero_card_id = hero_card_id.filter(|s| !s.is_empty())?;
    let from_db = lookup_class(hero_card_id)
        .map(|c| c.to_ascii_uppercase())
        .filter(|c| !c.is_empty() && c != "NEUTRAL");
    if let Some(c) = from_db.clone() {
        return Some(c);
    }
    let num = hero_card_id
        .to_ascii_uppercase()
        .strip_prefix("HERO_")
        .map(|rest| rest.chars().take(2).collect::<String>())
        .filter(|n| n.len() == 2 && n.chars().all(|c| c.is_ascii_digit()));
    if let Some(num) = num {
        let hero = format!("HERO_{num}");
        if let Some((klass, _)) = BASIC_HERO_CARD_ID.iter().find(|(_, id)| *id == hero) {
            return Some((*klass).to_string());
        }
    }
    from_db
}

/// 职业码 → 云统计 context 键（`MAGE` → `mage`）；未知职业 `None`。
#[must_use]
pub fn arena_class_context(card_class: Option<&str>) -> Option<String> {
    let key: String = card_class?
        .to_ascii_uppercase()
        .chars()
        .filter(char::is_ascii_alphabetic)
        .collect();
    let lower = key.to_lowercase();
    ARENA_CLASS_CONTEXTS
        .contains(&lower.as_str())
        .then_some(lower)
}

/// 在一张云表里查一张卡（[`arena_stat_id_keys`] 的多键口径）。
#[must_use]
pub fn lookup_arena_stat<'a>(
    stats: &'a IndexMap<String, ArenaCardCloudStat>,
    card_id: &str,
) -> Option<&'a ArenaCardCloudStat> {
    arena_stat_id_keys(card_id)
        .iter()
        .find_map(|key| stats.get(key))
}

/// 直播三选一查表：职业分表有这条就用，缺卡才回退 global。
#[must_use]
pub fn lookup_arena_stat_for_offer<'a>(
    card_id: &str,
    stats: &'a IndexMap<String, ArenaCardCloudStat>,
    global_stats: Option<&'a IndexMap<String, ArenaCardCloudStat>>,
) -> (Option<&'a ArenaCardCloudStat>, bool) {
    if let Some(local) = lookup_arena_stat(stats, card_id) {
        return (Some(local), false);
    }
    if let Some(global) = global_stats {
        if let Some(fallback) = lookup_arena_stat(global, card_id) {
            return (Some(fallback), true);
        }
    }
    (None, false)
}

/// 主胜率行：`deckWr` 优先于 `drawnWr`，样本不足不下伪分。
fn wr_row(st: Option<&ArenaCardCloudStat>, min_n: f64) -> Option<(f64, ArenaWrKind, f64)> {
    let st = st?;
    if let (Some(wr), Some(n)) = (st.deck_wr, st.deck_n) {
        if wr.is_finite() && n.is_finite() && n >= min_n {
            return Some((wr, ArenaWrKind::Deck, n));
        }
    }
    if let (Some(wr), Some(n)) = (st.drawn_wr, st.drawn_n) {
        if wr.is_finite() && n.is_finite() && n >= min_n {
            return Some((wr, ArenaWrKind::Drawn, n));
        }
    }
    None
}

/// 对局中把竞技场云表合成 `meta.wr`，供牌库行展示每抓 / 入组胜率。
#[must_use]
pub fn arena_stats_as_meta(
    stats: Option<&IndexMap<String, ArenaCardCloudStat>>,
) -> IndexMap<String, MetaCardStats> {
    let mut out = IndexMap::new();
    let Some(stats) = stats else { return out };
    for (id, st) in stats {
        let Some((wr, _kind, n)) = wr_row(Some(st), ARENA_MIN_WR_SAMPLE) else {
            continue;
        };
        out.insert(
            id.clone(),
            MetaCardStats {
                wr: Some(wr),
                wr_n: Some(n),
                wr_reliable: Some(true),
                ..MetaCardStats::default()
            },
        );
    }
    out
}

/// 竞技场表里这张牌是否有够样本的胜率（[`arena_stats_as_meta`] 同口径：`deckWr` 优先、再 `drawnWr`，
/// 样本 ≥ [`ARENA_MIN_WR_SAMPLE`]）。查表按 [`lookup_arena_stat`] 的多键口径。
#[must_use]
pub fn arena_wr_covered(
    stats: Option<&IndexMap<String, ArenaCardCloudStat>>,
    card_id: &str,
) -> bool {
    let hit = stats.and_then(|s| lookup_arena_stat(s, card_id));
    wr_row(hit, ARENA_MIN_WR_SAMPLE).is_some()
}

/// 竞技场对局的 meta 合并：`wr` 一列**只留竞技场口径**。
///
/// - 竞技场表里样本够的牌：`wr / wrN / wrReliable` 换成竞技场入组（或每抓）胜率；
/// - 其余牌（表里没有，或样本 < [`ARENA_MIN_WR_SAMPLE`]）：**不再保留构筑 `wr`**——清空 `wr`、标
///   `wrReliable = false`（界面显示「—」并注明「竞技场样本不足」），表里有样本时 `wrN` 记竞技场样本数；
/// - 竞技场表缺席（云统计关 / 还没拉到 / 空表）：构筑 `wr` 同样不给，但不标样本不足
///   （没有数据不等于样本不够）。
///
/// 旧实现（`merge_arena_meta_into`）只覆盖表内够样本的牌，其余牌保留构筑 `wr` 与云端注记：同一列混着
/// 竞技场入组胜率与构筑天梯胜率。留牌 / 抽到胜率等其余指标原样保留。
#[must_use]
pub fn merge_arena_meta_exclusive(
    base: Option<&IndexMap<String, MetaCardStats>>,
    arena: Option<&IndexMap<String, ArenaCardCloudStat>>,
) -> Option<IndexMap<String, MetaCardStats>> {
    let arena = arena.filter(|m| !m.is_empty());
    let overlay = arena_stats_as_meta(arena);
    if base.is_none() && overlay.is_empty() {
        return None;
    }
    let mut out = base.cloned().unwrap_or_default();
    for (id, entry) in &mut out {
        let hit = arena.and_then(|stats| lookup_arena_stat(stats, id));
        entry.wr_sliced = None;
        if let Some((wr, _kind, n)) = wr_row(hit, ARENA_MIN_WR_SAMPLE) {
            entry.wr = Some(wr);
            entry.wr_n = Some(n);
            entry.wr_reliable = Some(true);
            continue;
        }
        entry.wr = None;
        entry.wr_reliable = arena.map(|_| false);
        entry.wr_n = hit
            .and_then(|st| st.deck_n.or(st.drawn_n))
            .filter(|n| n.is_finite() && *n > 0.0);
    }
    for (id, row) in overlay {
        if !out.contains_key(&id) {
            out.insert(id, row);
        }
    }
    Some(out)
}

/// 0–1 / 2 / 3 / 4 / 5 / 6 / 7+ ；权重合计 1，贴近经典竞技场曲线。
const ARENA_CURVE_WEIGHTS: [f64; 7] = [0.1, 0.16, 0.18, 0.16, 0.14, 0.12, 0.14];

/// 费用 → 曲线桶（0–1 合一桶，7+ 合一桶）。
#[must_use]
pub fn arena_curve_bin(cost: f64) -> usize {
    let c = if cost.is_finite() {
        cost.floor().max(0.0)
    } else {
        0.0
    };
    if c <= 1.0 {
        0
    } else if c >= 7.0 {
        6
    } else {
        (c as usize) - 1
    }
}

fn clamp_adj(n: f64, lo: f64, hi: f64) -> f64 {
    if n > hi {
        return hi;
    }
    if n < lo {
        return lo;
    }
    let rounded = (n * 10.0).round() / 10.0;
    if rounded == 0.0 {
        0.0
    } else {
        rounded
    }
}

/// 一张候选牌的卡面信息。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArenaOfferLookupCard {
    pub name: Option<String>,
    pub cost: Option<f64>,
    pub card_class: Option<String>,
    pub classes: Vec<String>,
    pub card_type: Option<String>,
    pub races: Vec<String>,
    /// 稀有度（卡库原值）：只透传到 [`ArenaOfferCard::rarity`] 给宝石着色，不参与打分
    pub rarity: Option<String>,
    /// 是否携带 `CAN_NOT_BE_REDRAFTED`（tag 4620）不可重抽替换标记。
    pub can_not_be_redrafted: bool,
}

fn cost_of(info: Option<&ArenaOfferLookupCard>) -> f64 {
    info.and_then(|i| i.cost)
        .filter(|c| c.is_finite())
        .unwrap_or(0.0)
}

/// 透明卡组修正（加在 Wilson 入组胜率上，单位「胜率百分点」）。
///
/// 单卡强度仍以云端 `deckWr` 为准；这里只表达相对已有牌的曲线 / 重复 / 同族 / 类型。
/// 总修正限制在 ±2.5，避免盖过 3+ 点的单卡差距。
pub fn arena_deck_adj(
    card_id: &str,
    info: Option<&ArenaOfferLookupCard>,
    picked_card_ids: &[String],
    lookup: &dyn Fn(&str) -> Option<ArenaOfferLookupCard>,
) -> (f64, Vec<String>) {
    if picked_card_ids.is_empty() {
        return (0.0, Vec::new());
    }
    let cost = cost_of(info);
    let ty = info
        .and_then(|i| i.card_type.clone())
        .unwrap_or_default()
        .to_ascii_uppercase();
    let want = strip_set_prefix(card_id);
    let mut copies = 0usize;
    let mut minions = 0usize;
    let mut race_counts: IndexMap<String, usize> = IndexMap::new();
    let mut bins = [0usize; 7];
    for picked in picked_card_ids {
        if strip_set_prefix(picked) == want {
            copies += 1;
        }
        let p = lookup(picked);
        let p_type = p
            .as_ref()
            .and_then(|x| x.card_type.clone())
            .unwrap_or_default()
            .to_ascii_uppercase();
        if p_type == "MINION" {
            minions += 1;
        }
        bins[arena_curve_bin(cost_of(p.as_ref()))] += 1;
        for race in p.as_ref().map(|x| x.races.clone()).unwrap_or_default() {
            let key = race.to_ascii_uppercase();
            if key.is_empty() {
                continue;
            }
            *race_counts.entry(key).or_insert(0) += 1;
        }
    }
    let n = picked_card_ids.len();
    let next_n = n + 1;
    let bin = arena_curve_bin(cost);
    let expected = next_n as f64 * ARENA_CURVE_WEIGHTS[bin];
    let mut adj = clamp_adj((expected - (bins[bin] + 1) as f64) * 0.9, -1.2, 1.2);

    if copies >= 2 {
        adj -= 2.2;
    } else if copies == 1 {
        adj -= 0.9;
    }

    let mut synergies: Vec<String> = Vec::new();
    for race in info.map(|i| i.races.clone()).unwrap_or_default() {
        let key = race.to_ascii_uppercase();
        if key.is_empty() {
            continue;
        }
        let have = race_counts.get(&key).copied().unwrap_or(0);
        if have >= 3 {
            adj += 1.4;
            synergies.push(key);
        } else if have == 2 {
            adj += 0.9;
            synergies.push(key);
        } else if have == 1 {
            adj += 0.35;
            synergies.push(key);
        }
    }

    if n >= 6 {
        let ratio = minions as f64 / n as f64;
        if ty == "MINION" && ratio < 0.45 {
            adj += 0.5;
        } else if ty == "SPELL" && ratio > 0.72 {
            adj += 0.4;
        }
    }

    (clamp_adj(adj, -2.5, 2.5), synergies)
}

/// 选后卡组 impact 只用入组胜率（Firestone draft-manager）；缺入组样本不加伪 0。
fn included_deck_wr(st: Option<&ArenaCardCloudStat>) -> Option<f64> {
    let st = st?;
    match (st.deck_wr, st.deck_n) {
        (Some(wr), Some(n)) if wr.is_finite() && n.is_finite() && n > 0.0 => Some(wr),
        _ => None,
    }
}

/// Firestone overlay 有分母就展示；推荐另走样本门槛。
const OVERLAY_WR_MIN_N: f64 = 1.0;

pub(crate) fn arena_offer_recommendable(card: &ArenaOfferCard) -> bool {
    card.wr.is_some_and(f64::is_finite) && card.n.unwrap_or(0) as f64 >= ARENA_MIN_WR_SAMPLE
}

fn round1(v: f64) -> f64 {
    let rounded = (v * 10.0).round() / 10.0;
    if rounded == 0.0 {
        0.0
    } else {
        rounded
    }
}

/// [`score_arena_offer`] 的输入。
pub struct ScoreArenaOfferInput<'a> {
    pub card_ids: &'a [String],
    pub picked_card_ids: &'a [String],
    pub stats: &'a IndexMap<String, ArenaCardCloudStat>,
    pub global_stats: Option<&'a IndexMap<String, ArenaCardCloudStat>>,
    /// 职业平均入组胜率 0–100。
    pub class_winrate: Option<f64>,
    pub lookup: ArenaLookupFn<'a>,
    pub related_ids_of: Option<RelatedIdsFn<'a>>,
}

impl std::fmt::Debug for ScoreArenaOfferInput<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScoreArenaOfferInput")
            .field("card_ids", &self.card_ids)
            .field("picked_card_ids", &self.picked_card_ids)
            .field("class_winrate", &self.class_winrate)
            .finish_non_exhaustive()
    }
}

fn arena_offer_samples<'a>(
    card_id: &str,
    input: &ScoreArenaOfferInput<'a>,
) -> (
    Option<&'a ArenaCardCloudStat>,
    Option<&'a ArenaCardCloudStat>,
) {
    let (row, from_global) = lookup_arena_stat_for_offer(card_id, input.stats, input.global_stats);
    let performance = if !from_global
        && row.is_some_and(|row| {
            row.offered_n.is_some()
                && row.deck_n.is_none()
                && row.drawn_n.is_none()
                && row.played_n.is_none()
                && row.in_starting_deck.is_none()
                && row.mulligan.is_none()
                && row.mulligan_matchups.is_empty()
        }) {
        input
            .global_stats
            .and_then(|stats| lookup_arena_stat(stats, card_id))
    } else {
        row
    };
    (performance, row)
}

/// 给一组候选牌打分。只有最优的一张标 `recommended`。
#[must_use]
pub fn score_arena_offer(input: &ScoreArenaOfferInput<'_>) -> Vec<ArenaOfferCard> {
    let class_wr = input.class_winrate.filter(|w| w.is_finite());
    let mut existing_impacts: Vec<f64> = Vec::new();
    if let Some(class_wr) = class_wr {
        for id in input.picked_card_ids {
            let (stat, _) = arena_offer_samples(id, input);
            if let Some(wr) = included_deck_wr(stat) {
                existing_impacts.push(wr - class_wr);
            }
        }
    }

    let mut cards: Vec<ArenaOfferCard> = Vec::with_capacity(input.card_ids.len());
    for card_id in input.card_ids {
        let info = (input.lookup)(card_id);
        let (st, draft) = arena_offer_samples(card_id, input);
        let mut row = ArenaOfferCard {
            card_id: card_id.clone(),
            name: info
                .as_ref()
                .and_then(|i| i.name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| card_id.clone()),
            cost: cost_of(info.as_ref()) as i64,
            // 竞技场选牌行 / 三选一候选的宝石按稀有度着色（此前全灰，含传说）
            rarity: info
                .as_ref()
                .and_then(|i| i.rarity.clone())
                .filter(|r| !r.is_empty()),
            ..ArenaOfferCard::default()
        };
        if let Some((wr, wr_kind, n)) = wr_row(st, OVERLAY_WR_MIN_N) {
            row.wr = Some(wr);
            // 色阶随行下发（选牌格 / 候选行的 pct 类名与形状），渲染层不再比阈值；
            // `wr_row` 只放行有限值。
            row.wr_tone = Some(hm_core::match_stats::wr_tone(wr));
            row.wr_kind = Some(wr_kind);
            row.n = Some(n as i64);
            row.wr_lower_bound = Some(wilson_lower_bound(wr, n, WILSON_Z95));
            let (adj, mut synergies) =
                arena_deck_adj(card_id, info.as_ref(), input.picked_card_ids, input.lookup);
            let mut deck_adj = adj;
            if let Some(related_ids_of) = input.related_ids_of {
                let cache: IndexMap<String, Vec<String>> = std::iter::once(card_id.clone())
                    .chain(input.picked_card_ids.iter().cloned())
                    .map(|id| {
                        let ids = related_ids_of(&id);
                        (id, ids)
                    })
                    .collect();
                let hit = related_synergy_hit(card_id, input.picked_card_ids, |id| {
                    cache.get(id).map(Vec::as_slice)
                });
                if hit {
                    deck_adj = clamp_adj(deck_adj + 0.6, -2.5, 2.5);
                    synergies.push("RELATED".into());
                }
            }
            if deck_adj != 0.0 {
                row.deck_adj = Some(deck_adj);
            }
            if !synergies.is_empty() {
                row.synergies = Some(synergies);
            }
            if let Some(class_wr) = class_wr {
                // Firestone 卡下同时展示「抽到影响 / 对套牌影响」
                let deck_wr = included_deck_wr(st);
                if let Some(deck_wr) = deck_wr {
                    row.deck_impact = Some(deck_wr - class_wr);
                } else if wr_kind == ArenaWrKind::Deck {
                    row.deck_impact = Some(wr - class_wr);
                }
                if let Some(drawn_wr) = st.and_then(|s| s.drawn_wr).filter(|w| w.is_finite()) {
                    row.drawn_impact = Some(drawn_wr - class_wr);
                }
                let self_impact = deck_wr.unwrap_or(wr) - class_wr;
                let mut impacts = existing_impacts.clone();
                impacts.push(self_impact);
                let avg = impacts.iter().sum::<f64>() / impacts.len() as f64;
                row.projected_deck_score = Some(round1(class_wr + avg));
            }
            // Firestone overlay 主数字是入组 / 抽到胜率；推荐看 impact
            row.rank_score = Some(row.projected_deck_score.unwrap_or(wr));
        }
        if let Some(st) = st {
            if let (Some(played_wr), Some(played_n)) = (st.played_wr, st.played_n) {
                if played_wr.is_finite() && played_n.is_finite() && played_n >= ARENA_MIN_WR_SAMPLE
                {
                    row.played_wr = Some(played_wr);
                    row.played_n = Some(played_n as i64);
                }
            }
            let data_points = st.in_starting_deck.or(st.deck_n).or(st.drawn_n);
            if data_points.is_some_and(|d| d < ARENA_OVERLAY_LOW_DATA) {
                row.low_data = Some(true);
            }
        }
        if let Some(draft) = draft {
            row.pick_rate = draft.pick_rate.filter(|p| p.is_finite());
            row.pick_rate_high_wins = draft.pick_rate_high_wins.filter(|p| p.is_finite());
            row.high_win_threshold = row.pick_rate_high_wins.and(draft.high_win_threshold);
            if let (Some(base), Some(high)) = (row.pick_rate, row.pick_rate_high_wins) {
                row.pick_rate_impact = Some(round1(high - base));
            }
            if let Some(offered_n) = draft.offered_n.filter(|n| n.is_finite() && *n > 0.0) {
                row.offered_n = Some(offered_n as i64);
            }
        }
        cards.push(row);
    }

    // 推荐排序：样本可靠 → rankScore（impact 口径）→ 样本量 → 胜率
    // → 入组口径优先 → 高胜挑选率差。`wrKind` 只作末位平手键。
    let mut best: Option<usize> = None;
    let mut best_reliable = -1i32;
    let mut best_kind = -1i32;
    let mut best_score = f64::NEG_INFINITY;
    let mut best_n = -1f64;
    let mut best_wr = -1f64;
    let mut best_impact = f64::NEG_INFINITY;
    for (i, card) in cards.iter().enumerate() {
        if !arena_offer_recommendable(card) {
            continue;
        }
        let reliable = i32::from(card.low_data != Some(true));
        let kind = i32::from(card.wr_kind == Some(ArenaWrKind::Deck));
        let Some(score) = card
            .projected_deck_score
            .or(card.deck_impact)
            .or(card.wr)
            .filter(|s| s.is_finite())
        else {
            continue;
        };
        let n = card.n.unwrap_or(0) as f64;
        let wr = card.wr.unwrap_or(0.0);
        let impact = card.pick_rate_impact.unwrap_or(f64::NEG_INFINITY);
        let cmp = cmp_chain(&[
            f64::from(reliable - best_reliable),
            if (score - best_score).abs() <= 1e-9 {
                0.0
            } else {
                score - best_score
            },
            n - best_n,
            wr - best_wr,
            f64::from(kind - best_kind),
            impact - best_impact,
        ]);
        if cmp > 0.0 {
            best_reliable = reliable;
            best_kind = kind;
            best_score = score;
            best_n = n;
            best_wr = wr;
            best_impact = impact;
            best = Some(i);
        }
    }
    if let Some(best) = best {
        cards[best].recommended = Some(true);
    }
    cards
}

/// JS 的 `a || b || c` 数值链（0 视为「平手，看下一项」）。
fn cmp_chain(values: &[f64]) -> f64 {
    for v in values {
        if v.is_nan() {
            continue;
        }
        if *v != 0.0 {
            return *v;
        }
    }
    0.0
}

/// 按选牌顺序逐张打分：第 `i` 张只看见 `0..i-1`，与当时三选一的卡组修正同口径。
///
/// 不标推荐（历史每抓，不是本手三选一）。
#[must_use]
pub fn score_arena_picks_sequential(
    picks: &[(String, Option<String>)],
    stats: &IndexMap<String, ArenaCardCloudStat>,
    global_stats: Option<&IndexMap<String, ArenaCardCloudStat>>,
    class_winrate: Option<f64>,
    lookup: ArenaLookupFn<'_>,
    related_ids_of: Option<RelatedIdsFn<'_>>,
) -> Vec<ArenaOfferCard> {
    let mut seen: Vec<String> = Vec::new();
    let mut out: Vec<ArenaOfferCard> = Vec::with_capacity(picks.len());
    for (card_id, name) in picks {
        let ids = [card_id.clone()];
        let scored = score_arena_offer(&ScoreArenaOfferInput {
            card_ids: &ids,
            picked_card_ids: &seen,
            stats,
            global_stats,
            class_winrate,
            lookup,
            related_ids_of,
        });
        let mut card = scored.into_iter().next().unwrap_or(ArenaOfferCard {
            card_id: card_id.clone(),
            name: name.clone().unwrap_or_else(|| card_id.clone()),
            cost: 0,
            ..ArenaOfferCard::default()
        });
        if let Some(name) = name.clone().filter(|n| !n.is_empty()) {
            card.name = name;
        }
        card.recommended = Some(false);
        out.push(card);
        seen.push(card_id.clone());
    }
    out
}

/* ─────────────────── 地下竞技场辅助 ─────────────────── */

/// 一张已打分候选的「评分」：`rankScore`（有职业均值时即选后卡组投影）优先，缺则退到主胜率。
fn offer_card_score(card: &ArenaOfferCard) -> Option<f64> {
    card.rank_score.or(card.wr).filter(|s| s.is_finite())
}

/// 传说组整组分：给每张带礼包子卡的父卡挂上整组（父卡 + 子卡）的均分 / 最低分，
/// 并按整组分改推荐。
///
/// 输入是 [`flatten_arena_offer_with_packages`] 摊平后的候选列表（子卡带 `isPackageCard` +
/// `packageOf`），纯函数、只改这份列表：
///
/// - 组内只算有评分的牌（评分口径是 `rankScore`，缺则主胜率）；
///   一张都没有时只挂张数、不挂分；
/// - 推荐门槛不变——父卡本身要样本够（与逐张推荐同一个门槛）。在够格且有整组分的父卡里按
///   「整组均分 → 整组最低分 → 父卡自己的评分」挑一张；一张都没有时保留逐张推荐不动。
///
/// 选传说组拿到的是整组牌，逐张比父卡会让「父卡强、配套弱」的一组压过整体更好的一组。
pub fn apply_arena_package_scores(cards: &mut [ArenaOfferCard]) {
    let parents: Vec<usize> = cards
        .iter()
        .enumerate()
        .filter(|(_, c)| c.is_package_card != Some(true))
        .map(|(i, _)| i)
        .collect();
    // 父卡下标 → (整组均分, 整组最低分)，未取整：比较用原值，展示挂一位小数
    let mut group_scores: Vec<(usize, f64, f64)> = Vec::new();
    for &pi in &parents {
        let face = cards[pi].card_id.clone();
        let children: Vec<usize> = cards
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                c.is_package_card == Some(true) && c.package_of.as_deref() == Some(face.as_str())
            })
            .map(|(i, _)| i)
            .collect();
        if children.is_empty() {
            continue;
        }
        let scores: Vec<f64> = std::iter::once(pi)
            .chain(children.iter().copied())
            .filter_map(|i| offer_card_score(&cards[i]))
            .collect();
        let parent = &mut cards[pi];
        parent.package_size = Some(1 + children.len() as i64);
        parent.package_scored = Some(scores.len() as i64);
        if scores.is_empty() {
            continue;
        }
        let avg = scores.iter().sum::<f64>() / scores.len() as f64;
        let min = scores.iter().copied().fold(f64::INFINITY, f64::min);
        parent.package_avg = Some(round1(avg));
        parent.package_min = Some(round1(min));
        group_scores.push((pi, avg, min));
    }
    let mut best: Option<(usize, f64, f64, f64)> = None;
    for &(pi, avg, min) in &group_scores {
        if !arena_offer_recommendable(&cards[pi]) {
            continue;
        }
        let own = offer_card_score(&cards[pi]).unwrap_or(f64::NEG_INFINITY);
        let better = match best {
            None => true,
            Some((_, b_avg, b_min, b_own)) => {
                cmp_chain(&[avg - b_avg, min - b_min, own - b_own]) > 0.0
            }
        };
        if better {
            best = Some((pi, avg, min, own));
        }
    }
    let Some((best, ..)) = best else {
        return;
    };
    for &pi in &parents {
        cards[pi].recommended = None;
    }
    cards[best].recommended = Some(true);
}

/// 地下竞技场每次输后重抽的张数（「可考虑替换」最多标这么多张）。
pub const ARENA_REDRAFT_REPLACE_N: usize = 5;

/// [`rank_arena_redraft`] 的输入。
pub struct ArenaRedraftInput<'a> {
    /// 当前牌组：逐张展开（同 id 出现几次就是几张）；空串忽略。
    pub deck_card_ids: &'a [String],
    pub stats: &'a IndexMap<String, ArenaCardCloudStat>,
    /// 职业分表缺卡时的 global 回落（与三选一同口径）
    pub global_stats: Option<&'a IndexMap<String, ArenaCardCloudStat>>,
    /// 职业平均入组胜率 0–100。
    pub class_winrate: Option<f64>,
    pub lookup: ArenaLookupFn<'a>,
    /// 最多标几张「可考虑替换」（通常是 [`ARENA_REDRAFT_REPLACE_N`]）。
    pub replace_n: usize,
}

impl std::fmt::Debug for ArenaRedraftInput<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArenaRedraftInput")
            .field("deck_card_ids", &self.deck_card_ids)
            .field("class_winrate", &self.class_winrate)
            .field("replace_n", &self.replace_n)
            .finish_non_exhaustive()
    }
}

/// 重抽排序：有评分的按分从低到高（同分看胜率、再看 cardId，结果确定）；无评分的沉底按费用。
fn redraft_order(a: &ArenaRedraftCardVM, b: &ArenaRedraftCardVM) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (a.score, b.score) {
        (Some(x), Some(y)) => x
            .total_cmp(&y)
            .then_with(|| a.wr.unwrap_or(0.0).total_cmp(&b.wr.unwrap_or(0.0)))
            .then_with(|| a.card_id.cmp(&b.card_id)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => a.cost.cmp(&b.cost).then_with(|| a.card_id.cmp(&b.card_id)),
    }
}

/// 能不能标「可考虑替换」：要有评分、样本够（与三选一推荐同一个门槛）、不是「样本少」、且非不可重抽牌（tag 4620）。
/// 缺样本不下伪分，也不拿它劝人砍牌。
fn redraft_replace_eligible(row: &ArenaRedraftCardVM) -> bool {
    row.unredraftable != Some(true)
        && row.score.is_some()
        && row.low_data != Some(true)
        && row.n.unwrap_or(0) as f64 >= ARENA_MIN_WR_SAMPLE
}

/// 地下竞技场输后重抽的整副排序。
///
/// 每张牌在**真实其余套牌语境**下打分（传其余牌作 `picked_card_ids`，带曲线 / 重复 / 同族修正，
/// 同时保留云端主胜率 / 入组影响与稀有度 / 色阶），跳过携带 `CAN_NOT_BE_REDRAFTED`（tag 4620）的牌，
/// 按分从低到高给够格牌标「可考虑替换」，累计张数到 `replace_n` 为止。
#[must_use]
pub fn rank_arena_redraft(input: &ArenaRedraftInput<'_>) -> Vec<ArenaRedraftCardVM> {
    let mut all_ids: Vec<String> = Vec::with_capacity(input.deck_card_ids.len());
    let mut counts: IndexMap<String, i64> = IndexMap::new();
    for id in input.deck_card_ids {
        let id = id.trim();
        if id.is_empty() {
            continue;
        }
        all_ids.push(id.to_string());
        *counts.entry(id.to_string()).or_insert(0) += 1;
    }
    let mut rows: Vec<ArenaRedraftCardVM> = counts
        .into_iter()
        .map(|(card_id, count)| {
            let ids = [card_id.clone()];
            // 传入真实套牌其余牌（移除自身一份）以评估保留本牌时的曲线 / 重复 / 协同语境
            let mut removed_one = false;
            let others: Vec<String> = all_ids
                .iter()
                .filter(|id| {
                    if !removed_one && *id == &card_id {
                        removed_one = true;
                        false
                    } else {
                        true
                    }
                })
                .cloned()
                .collect();
            let lookup_info = (input.lookup)(&card_id);
            let unredraftable = lookup_info.as_ref().is_some_and(|i| i.can_not_be_redrafted);
            let card = score_arena_offer(&ScoreArenaOfferInput {
                card_ids: &ids,
                picked_card_ids: &others,
                stats: input.stats,
                global_stats: input.global_stats,
                class_winrate: input.class_winrate,
                lookup: input.lookup,
                related_ids_of: None,
            })
            .into_iter()
            .next()
            .unwrap_or_default();
            let base_score = card
                .deck_impact
                .and_then(|imp| {
                    input
                        .class_winrate
                        .filter(|w| w.is_finite())
                        .map(|cw| cw + imp)
                })
                .or(card.wr);
            let score = base_score.map(|base| {
                let adj = if lookup_info.is_some() {
                    card.deck_adj.unwrap_or(0.0)
                } else {
                    0.0
                };
                round1(base + adj)
            });
            ArenaRedraftCardVM {
                name: if card.name.is_empty() {
                    card_id.clone()
                } else {
                    card.name.clone()
                },
                cost: card.cost,
                count,
                score,
                wr: card.wr,
                wr_kind: card.wr_kind,
                n: card.n,
                deck_impact: card.deck_impact,
                low_data: card.low_data,
                replace_count: None,
                rarity: card.rarity,
                wr_tone: card.wr_tone,
                unredraftable: unredraftable.then_some(true),
                card_id,
            }
        })
        .collect();
    rows.sort_by(redraft_order);
    let mut left = i64::try_from(input.replace_n).unwrap_or(i64::MAX);
    for row in &mut rows {
        if left <= 0 {
            break;
        }
        if !redraft_replace_eligible(row) {
            continue;
        }
        let take = row.count.min(left);
        row.replace_count = Some(take);
        left -= take;
    }
    rows
}

/* ───────────────────────── 内存侧车候选解析 ───────────────────────── */

/// `^[A-Za-z][A-Za-z0-9_]{2,80}$` 且不是英雄技能。
#[must_use]
pub fn is_arena_card_id(id: &str) -> bool {
    arena_id_shape(id) && !is_arena_hero_power_id(id)
}

fn arena_id_shape(id: &str) -> bool {
    let len = id.chars().count();
    if !(3..=81).contains(&len) {
        return false;
    }
    let mut chars = id.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub(crate) use hm_contract::types::is_arena_hero_power_id;

/// 三位竞技场英雄头像（含异画皮肤）；基础英雄技能共用 `HERO_` 前缀。
#[must_use]
pub fn is_arena_hero_choice(ids: &[String]) -> bool {
    ids.len() == 3
        && ids
            .iter()
            .all(|id| id.starts_with("HERO_") && !is_arena_hero_power_id(id))
}

/// 全有或全无：任一项不是合法竞技场卡 id 就整表否决。
fn arena_id_list_strict(ids: &[String]) -> Option<Vec<String>> {
    ids.iter()
        .map(|id| {
            let id = id.trim();
            is_arena_card_id(id).then(|| id.to_string())
        })
        .collect()
}

const ARENA_PACKAGE_MAX: usize = 12;

/// 进程内侧车帧的三选一候选：只接受恰好 3 张、全部合法（与 HDT `Choices.Count is 0 or 3` 同闸）。
#[must_use]
pub fn sanitize_arena_draft_choices(ids: &[String]) -> Option<Vec<String>> {
    if ids.len() != 3 {
        return None;
    }
    if ids
        .iter()
        .map(|id| id.trim())
        .all(|id| arena_id_shape(id) && is_arena_hero_power_id(id))
    {
        return Some(ids.iter().map(|id| id.trim().to_owned()).collect());
    }
    arena_id_list_strict(ids)
}

/// 进程内侧车帧的礼包子卡：与三选一对齐的恰好 3 组、组长 ≤12；组内非法 id 逐张丢、不整组否决。
#[must_use]
pub fn sanitize_arena_draft_packages(groups: &[Vec<String>]) -> Option<Vec<Vec<String>>> {
    if groups.len() != 3 || groups.iter().any(|g| g.len() > ARENA_PACKAGE_MAX) {
        return None;
    }
    Some(
        groups
            .iter()
            .map(|g| {
                g.iter()
                    .map(|id| id.trim())
                    .filter(|id| is_arena_card_id(id))
                    .map(str::to_owned)
                    .collect()
            })
            .collect(),
    )
}

/// 进程内侧车帧的礼包弹层（Firestone `ArenaPackageCardOptions`）：1–16 张、全部合法。
#[must_use]
pub fn sanitize_arena_package_popup(ids: &[String]) -> Option<Vec<String>> {
    (1..=16)
        .contains(&ids.len())
        .then(|| arena_id_list_strict(ids))
        .flatten()
}

/// 把礼包子卡摊进候选列表（父卡在前，子卡紧随其后并标 `isPackageCard`）。
#[must_use]
pub fn flatten_arena_offer_with_packages(
    parents: Vec<ArenaOfferCard>,
    packages: Option<&[Vec<String>]>,
    score_child: &dyn Fn(&str) -> ArenaOfferCard,
) -> Vec<ArenaOfferCard> {
    let Some(packages) = packages.filter(|p| p.len() == parents.len()) else {
        return parents;
    };
    let mut out: Vec<ArenaOfferCard> = Vec::new();
    for (i, parent) in parents.into_iter().enumerate() {
        // 去重只限当前礼包；通用卡同时属于多个礼包时，每组都要计入评分。
        let mut seen: IndexSet<String> = IndexSet::new();
        seen.insert(parent.card_id.clone());
        let parent_id = parent.card_id.clone();
        out.push(parent);
        for child_id in packages.get(i).map_or(&[][..], Vec::as_slice) {
            if child_id.is_empty() || seen.contains(child_id) {
                continue;
            }
            seen.insert(child_id.clone());
            let mut child = score_child(child_id);
            child.recommended = Some(false);
            child.is_package_card = Some(true);
            child.package_of = Some(parent_id.clone());
            out.push(child);
        }
    }
    out
}

/// 直播 offer 生命周期。
///
/// 有本帧内存候选用计算值；仅 `DRAFT` 场景允许回放上一帧（防侧车漏帧）；
/// Arena.log 离开选秀态（DRAFTING / REDRAFTING 之外）或离开 `DRAFT` 场景必须清空——
/// Mono 常残留上次 `m_choices`，不能只靠侧车候选。
#[must_use]
pub fn resolve_arena_live_offer<T: Clone>(
    computed: Option<&T>,
    live_offer: Option<&T>,
    has_memory_draft: bool,
    scene: Option<&str>,
    draft_mode: Option<&str>,
) -> Option<T> {
    if !hm_core::log::arena::arena_offer_ui_drafting(draft_mode) {
        return None;
    }
    if let Some(computed) = computed {
        return Some(computed.clone());
    }
    if has_memory_draft {
        return None;
    }
    if scene == Some("DRAFT") {
        return live_offer.cloned();
    }
    None
}

/// 选秀中判定，与 `hm_domain::policy::overlay_scene_flags` 第二项同义。
///
/// 生产读点：`hm-app` 帧装配的悬浮层阶段机（`AppState.overlay`），入参取本帧 `hs`。
#[must_use]
pub fn arena_draft_active(
    scene: Option<&str>,
    offer_cards_len: usize,
    draft_mode: Option<&str>,
) -> bool {
    if !hm_core::log::arena::arena_offer_ui_drafting(draft_mode) {
        return false;
    }
    scene == Some("DRAFT") || offer_cards_len > 0
}

/// 选秀面板是否可见。
#[must_use]
pub fn arena_draft_panel_visible(drafting: bool, in_game: bool) -> bool {
    drafting && !in_game
}

/// 参考副标题职业：第一张非中立；全中立则 `None`。
#[must_use]
pub fn arena_ref_klass(ref_cards: &[Option<String>]) -> Option<String> {
    ref_cards
        .iter()
        .flatten()
        .find(|k| !k.is_empty() && *k != "NEUTRAL")
        .cloned()
}

/// 主窗竞技场列表默认只渲染前 N 条。
pub const ARENA_LIST_LIMIT: usize = 50;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn stat(deck_wr: f64, deck_n: f64) -> ArenaCardCloudStat {
        ArenaCardCloudStat {
            deck_wr: Some(deck_wr),
            deck_n: Some(deck_n),
            offered_n: Some(1000.0),
            in_starting_deck: Some(5000.0),
            ..ArenaCardCloudStat::default()
        }
    }

    fn stats_of(rows: &[(&str, ArenaCardCloudStat)]) -> IndexMap<String, ArenaCardCloudStat> {
        rows.iter()
            .map(|(id, st)| ((*id).to_string(), st.clone()))
            .collect()
    }

    fn lookup_none(_: &str) -> Option<ArenaOfferLookupCard> {
        None
    }

    #[test]
    fn hero_class_prefers_db_then_number() {
        assert_eq!(
            arena_hero_card_class(Some("HERO_08"), |_| Some("MAGE".into())).as_deref(),
            Some("MAGE")
        );
        assert_eq!(
            arena_hero_card_class(Some("HERO_11x"), |_| None).as_deref(),
            Some("DEATHKNIGHT"),
            "卡库未就绪时按编号兜底"
        );
        assert_eq!(
            arena_hero_card_class(Some("HERO_08"), |_| Some("NEUTRAL".into())).as_deref(),
            Some("MAGE"),
            "中立不作数"
        );
        assert!(arena_hero_card_class(Some("WHATEVER"), |_| None).is_none());
        assert!(arena_hero_card_class(None, |_| None).is_none());
    }

    /// 编号兜底覆盖基础英雄表的全部 11 个职业（大小写不敏感）；表外编号判不出。
    #[test]
    fn hero_number_fallback_covers_every_basic_hero() {
        for (klass, hero) in BASIC_HERO_CARD_ID {
            assert_eq!(
                arena_hero_card_class(Some(hero), |_| None).as_deref(),
                Some(klass)
            );
            assert_eq!(
                arena_hero_card_class(Some(hero.to_ascii_lowercase().as_str()), |_| None)
                    .as_deref(),
                Some(klass)
            );
        }
        assert!(arena_hero_card_class(Some("HERO_12"), |_| None).is_none());
        assert!(arena_hero_card_class(Some("HERO_1"), |_| None).is_none());
    }

    #[test]
    fn class_context_normalizes_and_whitelists() {
        assert_eq!(
            arena_class_context(Some("DEATHKNIGHT")).as_deref(),
            Some("deathknight")
        );
        assert_eq!(
            arena_class_context(Some("demon-hunter")).as_deref(),
            Some("demonhunter")
        );
        assert!(arena_class_context(Some("NEUTRAL")).is_none());
        assert!(arena_class_context(None).is_none());
    }

    #[test]
    fn stat_id_keys_add_mixed_case_core_variant() {
        let keys = arena_stat_id_keys("CS2_029");
        assert!(keys.contains(&"CORE_CS2_029".to_string()));
        assert!(
            keys.contains(&"Core_CS2_029".to_string()),
            "竞技场上游混写变体"
        );
        assert_eq!(
            &arena_stat_id_keys("CORE_LOE_115")[..3],
            ["CORE_LOE_115", "Core_LOE_115", "LOE_115"]
        );
        assert_eq!(arena_stat_id_keys("Core_EDR_001"), ["Core_EDR_001"]);
        assert!(arena_stat_id_keys("  ").is_empty());
    }

    #[test]
    fn mode_maps_never_cross_fall_back() {
        let normal = stats_of(&[("A", stat(55.0, 5000.0))]);
        let ug = stats_of(&[("B", stat(60.0, 5000.0))]);
        let (map, mode) =
            pick_arena_cloud_map(Some(ArenaStatsMode::Normal), Some(&normal), Some(&ug), true);
        assert_eq!(mode, Some(ArenaStatsMode::Normal));
        assert!(map.expect("map").contains_key("A"));
        // 模式已知但那张表没有 → 不得跨模式回退
        let (missing, mode) =
            pick_arena_cloud_map(Some(ArenaStatsMode::Normal), None, Some(&ug), true);
        assert!(missing.is_none());
        assert_eq!(mode, Some(ArenaStatsMode::Normal));
        // 模式未知 + 允许回退 → 普通优先（新一轮普通选秀还没有对局也没有重抽时
        // run.mode 未知，普通是默认入口；旧实现先取地下表，普通三选一拿地下胜率打分）
        let (fallback, mode) = pick_arena_cloud_map(None, Some(&normal), Some(&ug), true);
        assert_eq!(mode, Some(ArenaStatsMode::Normal));
        assert!(fallback.expect("map").contains_key("A"));
        // 普通表空着才退到地下表
        let empty = stats_of(&[]);
        let (only_ug, mode) = pick_arena_cloud_map(None, Some(&empty), Some(&ug), true);
        assert_eq!(mode, Some(ArenaStatsMode::Underground));
        assert!(only_ug.expect("map").contains_key("B"));
        // 模式未知且不允许回退
        let (none, none_mode) = pick_arena_cloud_map(None, Some(&normal), Some(&ug), false);
        assert!(none.is_none() && none_mode.is_none());
    }

    #[test]
    fn class_bundle_prefers_class_table() {
        let global = stats_of(&[("A", stat(50.0, 5000.0))]);
        let mage = stats_of(&[("A", stat(60.0, 5000.0))]);
        let by_class = IndexMap::from([("mage".to_string(), std::sync::Arc::new(mage))]);
        let ug = ArenaStatBundle {
            global: Some(&global),
            by_class: Some(&by_class),
        };
        let normal = ArenaStatBundle::default();
        let pick = pick_arena_stat_bundle(
            Some(ArenaStatsMode::Underground),
            Some("MAGE"),
            &normal,
            &ug,
            false,
        );
        assert_eq!(pick.stats_context.as_deref(), Some("mage"));
        assert_eq!(pick.map.expect("map")["A"].deck_wr, Some(60.0));
        // 职业表缺失 → 回退 global
        let pick2 = pick_arena_stat_bundle(
            Some(ArenaStatsMode::Underground),
            Some("PRIEST"),
            &normal,
            &ug,
            false,
        );
        assert_eq!(pick2.stats_context.as_deref(), Some("global"));
    }

    #[test]
    fn curve_bins_merge_low_and_high_ends() {
        assert_eq!(arena_curve_bin(0.0), 0);
        assert_eq!(arena_curve_bin(1.0), 0);
        assert_eq!(arena_curve_bin(2.0), 1);
        assert_eq!(arena_curve_bin(6.0), 5);
        assert_eq!(arena_curve_bin(7.0), 6);
        assert_eq!(arena_curve_bin(12.0), 6);
        assert_eq!(arena_curve_bin(f64::NAN), 0);
    }

    #[test]
    fn deck_adj_penalizes_duplicates_and_rewards_tribes() {
        let beast = ArenaOfferLookupCard {
            cost: Some(3.0),
            card_type: Some("MINION".into()),
            races: vec!["BEAST".into()],
            ..ArenaOfferLookupCard::default()
        };
        let lookup = |_: &str| Some(beast.clone());
        // 三张同族已选 → +1.4
        let picked: Vec<String> = vec!["P1".into(), "P2".into(), "P3".into()];
        let (adj, synergies) = arena_deck_adj("NEW", Some(&beast), &picked, &lookup);
        assert!(adj > 0.0, "{adj}");
        assert_eq!(synergies, vec!["BEAST".to_string()]);
        // 重复两张 → 重罚
        let dup: Vec<String> = vec!["NEW".into(), "NEW".into()];
        let (dup_adj, _) = arena_deck_adj("NEW", Some(&beast), &dup, &lookup);
        assert!(dup_adj < 0.0, "{dup_adj}");
        // 无已选牌 → 0
        assert_eq!(
            arena_deck_adj("NEW", Some(&beast), &[], &lookup),
            (0.0, Vec::new())
        );
        // 钳位 ±2.5
        assert!((-2.5..=2.5).contains(&dup_adj));
    }

    #[test]
    fn score_offer_marks_single_recommendation() {
        let stats = stats_of(&[
            ("GOOD", stat(60.0, 5000.0)),
            ("OK", stat(52.0, 5000.0)),
            ("THIN", stat(90.0, 5.0)),
        ]);
        let ids: Vec<String> = vec!["GOOD".into(), "OK".into(), "THIN".into()];
        let cards = score_arena_offer(&ScoreArenaOfferInput {
            card_ids: &ids,
            picked_card_ids: &[],
            stats: &stats,
            global_stats: None,
            class_winrate: None,
            lookup: &lookup_none,
            related_ids_of: None,
        });
        assert_eq!(cards.len(), 3);
        assert_eq!(cards[0].recommended, Some(true));
        assert!(cards[1].recommended.is_none());
        assert!(
            cards[2].recommended.is_none(),
            "样本不足（n=5 < 100）不得推荐"
        );
        assert_eq!(cards[2].wr, Some(90.0), "有分母就展示，只是不推荐");
        assert_eq!(cards[0].wr_kind, Some(ArenaWrKind::Deck));
        assert!(cards[0].wr_lower_bound.expect("wlb") < 60.0);
    }

    #[test]
    fn arena_draft_offer_preserves_local_pick_rate_and_global_winrate() {
        let draft = ArenaCardCloudStat {
            offered_n: Some(82.0),
            picked_n: Some(0.0),
            pick_rate: Some(0.0),
            ..ArenaCardCloudStat::default()
        };
        let stats = stats_of(&[("A", draft.clone()), ("B", draft)]);
        let mut global = stat(55.0, 5000.0);
        global.pick_rate = Some(48.0);
        let global = stats_of(&[("A", global)]);
        let cards = score_arena_offer(&ScoreArenaOfferInput {
            card_ids: &["A".into(), "B".into()],
            picked_card_ids: &[],
            stats: &stats,
            global_stats: Some(&global),
            class_winrate: None,
            lookup: &lookup_none,
            related_ids_of: None,
        });
        assert_eq!(cards[0].wr, Some(55.0));
        assert_eq!(cards[0].pick_rate, Some(0.0));
        assert_eq!(cards[0].offered_n, Some(82));
        assert_eq!(cards[1].wr, None);
        assert_eq!(cards[1].pick_rate, Some(0.0));
        assert_eq!(cards[1].recommended, None);
    }

    #[test]
    fn score_offer_computes_impacts_with_class_winrate() {
        let mut st = stat(50.03125, 5000.0);
        st.drawn_wr = Some(49.96875);
        st.drawn_n = Some(5000.0);
        st.pick_rate = Some(40.0);
        st.pick_rate_high_wins = Some(55.0);
        let stats = stats_of(&[("A", st)]);
        let ids: Vec<String> = vec!["A".into()];
        let cards = score_arena_offer(&ScoreArenaOfferInput {
            card_ids: &ids,
            picked_card_ids: &[],
            stats: &stats,
            global_stats: None,
            class_winrate: Some(50.0),
            lookup: &lookup_none,
            related_ids_of: None,
        });
        let card = &cards[0];
        assert_eq!(card.deck_impact, Some(0.03125));
        assert_eq!(card.drawn_impact, Some(-0.03125));
        assert_eq!(card.projected_deck_score, Some(50.0));
        assert_eq!(card.rank_score, Some(50.0));
        assert_eq!(card.pick_rate_impact, Some(15.0));
        assert_eq!(card.offered_n, Some(1000));
    }

    #[test]
    fn low_data_flag_uses_starting_deck_sample() {
        let mut st = stat(60.0, 5000.0);
        st.in_starting_deck = Some(10.0);
        let stats = stats_of(&[("A", st)]);
        let ids: Vec<String> = vec!["A".into()];
        let cards = score_arena_offer(&ScoreArenaOfferInput {
            card_ids: &ids,
            picked_card_ids: &[],
            stats: &stats,
            global_stats: None,
            class_winrate: None,
            lookup: &lookup_none,
            related_ids_of: None,
        });
        assert_eq!(cards[0].low_data, Some(true));
    }

    #[test]
    fn unknown_card_gets_no_score() {
        let stats = stats_of(&[]);
        let ids: Vec<String> = vec!["MISSING".into()];
        let cards = score_arena_offer(&ScoreArenaOfferInput {
            card_ids: &ids,
            picked_card_ids: &[],
            stats: &stats,
            global_stats: None,
            class_winrate: Some(50.0),
            lookup: &lookup_none,
            related_ids_of: None,
        });
        assert_eq!(cards[0].name, "MISSING", "缺卡面用 id");
        assert!(cards[0].wr.is_none(), "缺样本不下伪分");
        assert!(cards[0].recommended.is_none());
    }

    /// 候选与逐抓评分都带卡库稀有度（渲染层宝石据此出 `r-legendary` 等类与传说星标）；
    /// 卡库查不到 / 稀有度为空串时缺省（不下发空串）。修前 `ArenaOfferCard` 没有这个字段，
    /// 竞技场选牌行与三选一候选的宝石一律按普通卡的灰底画，传说也没有星标。
    #[test]
    fn offer_and_sequential_picks_carry_card_rarity() {
        let lookup = |id: &str| -> Option<ArenaOfferLookupCard> {
            let rarity = match id {
                "LEG" => "LEGENDARY",
                "EPI" => "EPIC",
                "BLANK" => "",
                _ => return None,
            };
            Some(ArenaOfferLookupCard {
                name: Some(format!("卡 {id}")),
                cost: Some(5.0),
                rarity: Some(rarity.to_string()),
                ..ArenaOfferLookupCard::default()
            })
        };
        let stats = stats_of(&[("LEG", stat(58.0, 5000.0))]);
        let ids: Vec<String> = ["LEG", "EPI", "BLANK", "MISSING"]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        let cards = score_arena_offer(&ScoreArenaOfferInput {
            card_ids: &ids,
            picked_card_ids: &[],
            stats: &stats,
            global_stats: None,
            class_winrate: None,
            lookup: &lookup,
            related_ids_of: None,
        });
        let rarities: Vec<Option<&str>> = cards.iter().map(|c| c.rarity.as_deref()).collect();
        assert_eq!(
            rarities,
            vec![Some("LEGENDARY"), Some("EPIC"), None, None],
            "有样本、无样本的候选都带稀有度；空串与查不到都缺省"
        );
        assert_eq!(
            serde_json::to_value(&cards[0]).expect("序列化")["rarity"],
            json!("LEGENDARY"),
            "线上键名 rarity"
        );
        assert!(
            serde_json::to_value(&cards[3])
                .expect("序列化")
                .get("rarity")
                .is_none(),
            "缺省时不出现这个键"
        );
        let picks: Vec<(String, Option<String>)> =
            vec![("EPI".to_string(), None), ("LEG".to_string(), None)];
        let rows = score_arena_picks_sequential(&picks, &stats, None, None, &lookup, None);
        assert_eq!(
            rows[0].rarity.as_deref(),
            Some("EPIC"),
            "逐抓评分行同样带上"
        );
        assert_eq!(rows[1].rarity.as_deref(), Some("LEGENDARY"));
    }

    #[test]
    fn sequential_scoring_only_sees_earlier_picks() {
        let stats = stats_of(&[("A", stat(55.0, 5000.0)), ("B", stat(55.0, 5000.0))]);
        let picks = vec![
            ("A".to_string(), Some("卡 A".to_string())),
            ("A".to_string(), None),
        ];
        let out = score_arena_picks_sequential(&picks, &stats, None, None, &lookup_none, None);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].name, "卡 A");
        assert!(out.iter().all(|c| c.recommended == Some(false)));
        // 第二张看到了第一张的重复 → 有负修正
        assert!(out[1].deck_adj.is_some_and(|a| a < 0.0));
        assert!(out[0].deck_adj.is_none(), "第一张没有已选牌");
    }

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn draft_choices_require_exactly_three_valid_ids() {
        assert_eq!(
            sanitize_arena_draft_choices(&ids(&["CS2_029", " EX1_294 ", "AAA_1"])),
            Some(ids(&["CS2_029", "EX1_294", "AAA_1"]))
        );
        assert!(sanitize_arena_draft_choices(&ids(&["A", "B"])).is_none());
        assert!(
            sanitize_arena_draft_choices(&ids(&["CS2_029", "EX1_294", "HERO_08bp"])).is_none(),
            "英雄技能不是可选牌"
        );
    }

    #[test]
    fn packages_drop_bad_ids_without_vetoing_group() {
        let packages = sanitize_arena_draft_packages(&[
            ids(&["CS2_029", "HERO_08bp"]),
            Vec::new(),
            ids(&["EX1_294"]),
        ])
        .expect("packages");
        assert_eq!(packages[0], ids(&["CS2_029"]));
        assert!(packages[1].is_empty());
        assert!(
            sanitize_arena_draft_packages(&[Vec::new(), Vec::new()]).is_none(),
            "必须是 3 组"
        );
        assert!(
            sanitize_arena_draft_packages(&[ids(&["CS2_029"; 13]), Vec::new(), Vec::new()])
                .is_none(),
            "组长不超过 12"
        );
    }

    #[test]
    fn package_popup_is_all_or_nothing() {
        assert_eq!(
            sanitize_arena_package_popup(&ids(&["CS2_029"])).map(|v| v.len()),
            Some(1)
        );
        assert!(sanitize_arena_package_popup(&[]).is_none());
        assert!(sanitize_arena_package_popup(&ids(&["CS2_029", "!"])).is_none());
    }

    #[test]
    fn flatten_packages_marks_children() {
        let parent = ArenaOfferCard {
            card_id: "P".into(),
            name: "父".into(),
            recommended: Some(true),
            ..ArenaOfferCard::default()
        };
        let child_of = |id: &str| ArenaOfferCard {
            card_id: id.to_string(),
            name: id.to_string(),
            recommended: Some(true),
            ..ArenaOfferCard::default()
        };
        let out = flatten_arena_offer_with_packages(
            vec![parent],
            Some(&[vec!["C1".to_string(), "P".to_string()]]),
            &child_of,
        );
        assert_eq!(out.len(), 2, "与父卡同 id 的子卡去重");
        assert_eq!(out[1].card_id, "C1");
        assert_eq!(out[1].is_package_card, Some(true));
        assert_eq!(out[1].package_of.as_deref(), Some("P"));
        assert_eq!(out[1].recommended, Some(false));
        // 组数对不上 → 原样返回
        let single = flatten_arena_offer_with_packages(vec![child_of("X")], None, &child_of);
        assert_eq!(single.len(), 1);
    }

    #[test]
    fn live_offer_lifecycle() {
        assert_eq!(
            resolve_arena_live_offer(Some(&1), Some(&2), false, Some("DRAFT"), Some("DRAFTING")),
            Some(1)
        );
        assert_eq!(
            resolve_arena_live_offer(None::<&i32>, Some(&2), false, Some("DRAFT"), None),
            Some(2),
            "DRAFT 场景允许回放上一帧"
        );
        assert_eq!(
            resolve_arena_live_offer(None::<&i32>, Some(&2), true, Some("DRAFT"), None),
            None,
            "本帧有内存候选但算不出来 → 不回放"
        );
        assert_eq!(
            resolve_arena_live_offer(Some(&1), Some(&2), false, Some("DRAFT"), Some("PREPARING")),
            None,
            "非 DRAFTING 必须清空"
        );
        assert_eq!(
            resolve_arena_live_offer(None::<&i32>, Some(&2), false, Some("HUB"), None),
            None
        );
    }

    /// 地下竞技场输后重抽先打 `SetDraftMode - REDRAFTING` 再打 `Client chooses`
    /// （35.2 真实日志）。重抽的 5 抓也要评分：三选一不清空、仍算选秀态。
    #[test]
    fn redrafting_counts_as_drafting() {
        assert_eq!(
            resolve_arena_live_offer(Some(&1), Some(&2), false, Some("DRAFT"), Some("REDRAFTING")),
            Some(1)
        );
        assert!(arena_draft_active(Some("DRAFT"), 0, Some("REDRAFTING")));
        assert!(arena_draft_active(Some("HUB"), 3, Some("REDRAFTING")));
    }

    #[test]
    fn draft_active_and_panel_visibility() {
        assert!(arena_draft_active(Some("DRAFT"), 0, None));
        assert!(arena_draft_active(Some("HUB"), 3, Some("DRAFTING")));
        assert!(!arena_draft_active(Some("DRAFT"), 3, Some("PREPARING")));
        assert!(arena_draft_panel_visible(true, false));
        assert!(!arena_draft_panel_visible(true, true));
    }

    #[test]
    fn ref_klass_skips_neutral() {
        assert_eq!(
            arena_ref_klass(&[Some("NEUTRAL".into()), Some("MAGE".into())]).as_deref(),
            Some("MAGE")
        );
        assert!(arena_ref_klass(&[Some("NEUTRAL".into()), None]).is_none());
    }

    #[test]
    fn arena_meta_merge_only_touches_wr_fields() {
        let stats = stats_of(&[("A", stat(60.0, 5000.0)), ("THIN", stat(90.0, 5.0))]);
        let arena = arena_stats_as_meta(Some(&stats));
        assert_eq!(arena.len(), 1, "样本不足的不进 meta");
        assert_eq!(arena["A"].wr, Some(60.0));
        assert_eq!(arena["A"].wr_reliable, Some(true));
        let base: IndexMap<String, MetaCardStats> = IndexMap::from([(
            "A".to_string(),
            MetaCardStats {
                wr: Some(1.0),
                mull_keep: Some(30.0),
                ..MetaCardStats::default()
            },
        )]);
        let merged = merge_arena_meta_exclusive(Some(&base), Some(&stats)).expect("merged");
        assert_eq!(merged["A"].wr, Some(60.0));
        assert_eq!(merged["A"].mull_keep, Some(30.0), "留牌率不得被覆盖");
        assert!(
            merged.get("THIN").is_none(),
            "表内样本不足、构筑表也没有的牌不凭空加条目"
        );
    }

    /// 竞技场对局里表外 / 样本不足的牌不再给构筑 `wr`——清空并标
    /// `wrReliable = false`（界面「—」+「竞技场样本不足」），有样本时 `wrN` 记竞技场样本数；
    /// 竞技场表缺席时同样清掉构筑 `wr`，但不标样本不足。旧口径保留构筑值（同一列混两种胜率）。
    #[test]
    fn arena_meta_merge_drops_constructed_wr_outside_the_table() {
        let stats = stats_of(&[("A", stat(60.0, 5000.0)), ("THIN", stat(90.0, 40.0))]);
        let constructed = |wr: f64| MetaCardStats {
            wr: Some(wr),
            wr_n: Some(800.0),
            wr_reliable: Some(true),
            wr_sliced: Some(true),
            mull_keep: Some(30.0),
            ..MetaCardStats::default()
        };
        let base: IndexMap<String, MetaCardStats> = IndexMap::from([
            ("A".to_string(), constructed(50.0)),
            ("THIN".to_string(), constructed(52.0)),
            ("MISSING".to_string(), constructed(48.0)),
        ]);
        let merged = merge_arena_meta_exclusive(Some(&base), Some(&stats)).expect("merged");
        assert_eq!(merged["A"].wr, Some(60.0));
        assert_eq!(merged["A"].wr_sliced, None, "竞技场胜率不是构筑切片");
        for id in ["THIN", "MISSING"] {
            assert_eq!(merged[id].wr, None, "{id}：不再给构筑 wr");
            assert_eq!(merged[id].wr_reliable, Some(false), "{id}：标样本不足");
            assert_eq!(merged[id].wr_sliced, None);
            assert_eq!(merged[id].mull_keep, Some(30.0), "{id}：其余指标不动");
        }
        assert_eq!(
            merged["THIN"].wr_n,
            Some(40.0),
            "表内样本不足：wrN 记竞技场样本数"
        );
        assert_eq!(merged["MISSING"].wr_n, None, "表外：没有样本数");

        let empty: IndexMap<String, ArenaCardCloudStat> = IndexMap::new();
        for absent in [None, Some(&empty)] {
            let off = merge_arena_meta_exclusive(Some(&base), absent).expect("base");
            assert_eq!(off["MISSING"].wr, None, "没有竞技场表也不给构筑 wr");
            assert_eq!(off["MISSING"].wr_reliable, None, "没有数据 ≠ 样本不足");
            assert_eq!(off["MISSING"].wr_n, None);
        }
        assert!(merge_arena_meta_exclusive(None, None).is_none());
        assert!(arena_wr_covered(Some(&stats), "A"));
        assert!(!arena_wr_covered(Some(&stats), "THIN"));
        assert!(!arena_wr_covered(None, "A"));
    }

    #[test]
    fn related_synergy_adds_bonus_and_tag() {
        let stats = stats_of(&[("A", stat(55.0, 5000.0))]);
        let related = |id: &str| -> Vec<String> {
            if id == "A" {
                vec!["P1".to_string()]
            } else {
                Vec::new()
            }
        };
        let ids: Vec<String> = vec!["A".into()];
        let picked: Vec<String> = vec!["P1".into()];
        let cards = score_arena_offer(&ScoreArenaOfferInput {
            card_ids: &ids,
            picked_card_ids: &picked,
            stats: &stats,
            global_stats: None,
            class_winrate: None,
            lookup: &lookup_none,
            related_ids_of: Some(&related),
        });
        assert!(cards[0]
            .synergies
            .as_ref()
            .is_some_and(|s| s.contains(&"RELATED".to_string())));
    }

    /* ───────── 传说组整组分 ───────── */

    fn score_plain(
        stats: &IndexMap<String, ArenaCardCloudStat>,
        ids: &[String],
    ) -> Vec<ArenaOfferCard> {
        score_arena_offer(&ScoreArenaOfferInput {
            card_ids: ids,
            picked_card_ids: &[],
            stats,
            global_stats: None,
            class_winrate: None,
            lookup: &lookup_none,
            related_ids_of: None,
        })
    }

    /// 给定评分表即可复现：父卡 A 逐张最强、但配套弱；整组看 B 最好，推荐改到 B。
    /// C 的一张子卡没有样本，均分 / 最低只按有数据的两张算（scored 2 / size 3）。
    #[test]
    fn package_scores_rank_legendary_groups_as_a_whole() {
        let stats = stats_of(&[
            ("LEG_A", stat(62.0, 5000.0)),
            ("A1", stat(48.0, 5000.0)),
            ("A2", stat(47.0, 5000.0)),
            ("LEG_B", stat(58.0, 5000.0)),
            ("B1", stat(57.0, 5000.0)),
            ("B2", stat(56.0, 5000.0)),
            ("LEG_C", stat(55.0, 5000.0)),
            ("C1", stat(54.0, 5000.0)),
        ]);
        let parent_ids: Vec<String> = vec!["LEG_A".into(), "LEG_B".into(), "LEG_C".into()];
        let parents = score_plain(&stats, &parent_ids);
        assert_eq!(parents[0].recommended, Some(true), "逐张比：父卡 A 最强");
        let packages = vec![
            vec!["A1".to_string(), "A2".to_string()],
            vec!["B1".to_string(), "B2".to_string()],
            vec!["C1".to_string(), "C2".to_string()],
        ];
        let mut list =
            flatten_arena_offer_with_packages(parents, Some(packages.as_slice()), &|id: &str| {
                score_plain(&stats, std::slice::from_ref(&id.to_string()))
                    .into_iter()
                    .next()
                    .unwrap_or_default()
            });
        apply_arena_package_scores(&mut list);
        let row = |id: &str| list.iter().find(|c| c.card_id == id).expect(id).clone();

        let a = row("LEG_A");
        assert_eq!(a.package_avg, Some(52.3), "(62+48+47)/3");
        assert_eq!(a.package_min, Some(47.0));
        assert_eq!((a.package_size, a.package_scored), (Some(3), Some(3)));
        let b = row("LEG_B");
        assert_eq!((b.package_avg, b.package_min), (Some(57.0), Some(56.0)));
        let c = row("LEG_C");
        assert_eq!((c.package_avg, c.package_min), (Some(54.5), Some(54.0)));
        assert_eq!((c.package_size, c.package_scored), (Some(3), Some(2)));

        // 推荐按整组分：B；A 的逐张推荐撤掉；子卡永不推荐、不挂整组分
        assert_eq!(b.recommended, Some(true));
        assert!(a.recommended.is_none());
        assert!(c.recommended.is_none());
        let child = row("A1");
        assert_eq!(child.recommended, Some(false));
        assert!(child.package_avg.is_none() && child.package_size.is_none());
        assert_eq!(
            list.iter().filter(|c| c.recommended == Some(true)).count(),
            1,
            "只有一张推荐"
        );
    }

    /// 没有礼包（普通三选一）：不挂整组分，逐张推荐原样保留。
    #[test]
    fn package_scores_leave_plain_offers_alone() {
        let stats = stats_of(&[
            ("GOOD", stat(60.0, 5000.0)),
            ("OK", stat(52.0, 5000.0)),
            ("BAD", stat(45.0, 5000.0)),
        ]);
        let ids: Vec<String> = vec!["BAD".into(), "GOOD".into(), "OK".into()];
        let mut list = score_plain(&stats, &ids);
        let before = list.clone();
        apply_arena_package_scores(&mut list);
        assert_eq!(list, before);
        assert_eq!(list[1].recommended, Some(true));
    }

    fn scored_card(id: &str, wr: Option<f64>, n: i64) -> ArenaOfferCard {
        ArenaOfferCard {
            card_id: id.to_string(),
            name: id.to_string(),
            wr,
            n: wr.map(|_| n),
            rank_score: wr,
            ..ArenaOfferCard::default()
        }
    }

    fn package_child(id: &str, parent: &str, wr: Option<f64>) -> ArenaOfferCard {
        ArenaOfferCard {
            is_package_card: Some(true),
            package_of: Some(parent.to_string()),
            recommended: Some(false),
            ..scored_card(id, wr, 5000)
        }
    }

    /// 整组推荐仍守逐张推荐的样本门槛：父卡样本不足的一组分再高也不推荐；
    /// 整组一张有评分的都没有时只挂张数。
    #[test]
    fn package_recommendation_keeps_the_sample_gate() {
        let mut p1 = scored_card("P1", Some(50.0), 5000);
        p1.recommended = Some(true);
        let mut list = vec![
            p1,
            package_child("P1_A", "P1", Some(50.0)),
            // 父卡只有 20 个样本（< 100）：整组 65 分也不能推荐
            scored_card("P2", Some(60.0), 20),
            package_child("P2_A", "P2", Some(70.0)),
            scored_card("P3", Some(45.0), 5000),
            package_child("P3_A", "P3", Some(52.0)),
            scored_card("P4", None, 0),
            package_child("P4_A", "P4", None),
        ];
        apply_arena_package_scores(&mut list);
        assert_eq!(list[2].package_avg, Some(65.0));
        assert_eq!(
            list[0].recommended,
            Some(true),
            "P1 50 > P3 48.5，P2 不够格"
        );
        assert!(list[2].recommended.is_none());
        assert_eq!(list[6].package_size, Some(2));
        assert_eq!(list[6].package_scored, Some(0));
        assert!(list[6].package_avg.is_none() && list[6].package_min.is_none());

        // P3 的配套变强 → 整组 52.5 压过 P1 的 50
        list[5] = package_child("P3_A", "P3", Some(60.0));
        apply_arena_package_scores(&mut list);
        assert_eq!(list[4].package_avg, Some(52.5));
        assert_eq!(list[4].recommended, Some(true));
        assert!(list[0].recommended.is_none());
    }

    /* ───────── 地下竞技场重抽整副排序 ───────── */

    fn redraft(
        stats: &IndexMap<String, ArenaCardCloudStat>,
        deck: &[&str],
        class_winrate: Option<f64>,
        replace_n: usize,
    ) -> Vec<ArenaRedraftCardVM> {
        let ids: Vec<String> = deck.iter().map(|s| (*s).to_string()).collect();
        rank_arena_redraft(&ArenaRedraftInput {
            deck_card_ids: &ids,
            stats,
            global_stats: None,
            class_winrate,
            lookup: &lookup_none,
            replace_n,
        })
    }

    /// 给定评分表即可复现：按分从低到高，从最低的够格牌往上标满 5 张「可考虑替换」；
    /// 两份的牌按张数计；样本不足的牌排得再低也不标；没数据的沉底、不标。
    #[test]
    fn redraft_ranks_the_deck_and_marks_the_lowest_five() {
        let stats = stats_of(&[
            ("LOW2", stat(44.0, 5000.0)),
            ("LOW1", stat(45.0, 5000.0)),
            // 50 个样本：有分可排，但不够推荐门槛（100）
            ("THIN", stat(30.0, 50.0)),
            ("MID1", stat(49.0, 5000.0)),
            ("MID2", stat(50.0, 5000.0)),
            ("MID3", stat(51.0, 5000.0)),
            ("HIGH", stat(60.0, 5000.0)),
        ]);
        let rows = redraft(
            &stats,
            &[
                "HIGH", "LOW2", "MID1", "LOW2", "NODATA", "THIN", "MID2", "LOW1", "MID3", "",
            ],
            None,
            ARENA_REDRAFT_REPLACE_N,
        );
        let order: Vec<&str> = rows.iter().map(|r| r.card_id.as_str()).collect();
        assert_eq!(
            order,
            ["THIN", "LOW2", "LOW1", "MID1", "MID2", "MID3", "HIGH", "NODATA"]
        );
        let marks: Vec<Option<i64>> = rows.iter().map(|r| r.replace_count).collect();
        assert_eq!(
            marks,
            [None, Some(2), Some(1), Some(1), Some(1), None, None, None]
        );
        assert_eq!(rows[1].count, 2, "同 id 合并计数");
        assert_eq!(rows[1].score, Some(44.0));
        assert_eq!(rows[1].wr_kind, Some(ArenaWrKind::Deck));
        assert_eq!(rows[0].score, Some(30.0), "样本不足照样排序，只是不标");
        assert!(
            rows[7].score.is_none() && rows[7].wr.is_none(),
            "缺样本不下伪分"
        );
        assert_eq!(rows[7].name, "NODATA", "缺卡面用 id");
        let marked: i64 = rows.iter().filter_map(|r| r.replace_count).sum();
        assert_eq!(marked, 5);
    }

    /// 两份的牌只剩一个名额时只标一份；「样本少」不标；职业均值给出入组影响。
    #[test]
    fn redraft_splits_copies_and_skips_low_data() {
        let mut low_data = stat(40.0, 5000.0);
        low_data.in_starting_deck = Some(10.0);
        let stats = stats_of(&[
            ("LOWDATA", low_data),
            ("A", stat(44.0, 5000.0)),
            ("B", stat(46.0, 5000.0)),
            ("C", stat(58.0, 5000.0)),
        ]);
        let rows = redraft(&stats, &["C", "B", "B", "A", "LOWDATA"], Some(50.0), 2);
        let view: Vec<(&str, Option<i64>)> = rows
            .iter()
            .map(|r| (r.card_id.as_str(), r.replace_count))
            .collect();
        assert_eq!(
            view,
            [
                ("LOWDATA", None),
                ("A", Some(1)),
                ("B", Some(1)),
                ("C", None)
            ]
        );
        assert_eq!(rows[0].low_data, Some(true));
        assert_eq!(rows[1].deck_impact, Some(-6.0));
        assert_eq!(
            rows[1].score,
            Some(44.0),
            "空牌组投影 = 职业均值 + 入组影响 = 入组胜率"
        );
        assert_eq!(rows[2].count, 2);

        // 不标 / 空牌组
        assert!(redraft(&stats, &["A", "B"], None, 0)
            .iter()
            .all(|r| r.replace_count.is_none()));
        assert!(redraft(&stats, &[], None, 5).is_empty());
    }

    #[test]
    fn r7_04_redraft_propagates_rarity_tone_real_deck_context_and_skips_unredraftable() {
        let stats = stats_of(&[
            ("LOCKED_LOW", stat(41.0, 5000.0)),
            ("REPLACE_ME", stat(44.5, 5000.0)),
            ("KEEP_SYNERGY", stat(44.5, 5000.0)),
            ("TRIBE_MATE_1", stat(54.0, 5000.0)),
            ("TRIBE_MATE_2", stat(55.0, 5000.0)),
        ]);
        let lookup = |id: &str| {
            Some(match id {
                "LOCKED_LOW" => ArenaOfferLookupCard {
                    name: Some("不可重抽传说".into()),
                    cost: Some(5.0),
                    card_type: Some("MINION".into()),
                    rarity: Some("LEGENDARY".into()),
                    can_not_be_redrafted: true,
                    ..Default::default()
                },
                "REPLACE_ME" => ArenaOfferLookupCard {
                    name: Some("普通弱牌".into()),
                    cost: Some(3.0),
                    card_type: Some("MINION".into()),
                    rarity: Some("COMMON".into()),
                    ..Default::default()
                },
                "KEEP_SYNERGY" => ArenaOfferLookupCard {
                    name: Some("同族协同牌".into()),
                    cost: Some(3.0),
                    card_type: Some("MINION".into()),
                    races: vec!["MECH".into()],
                    rarity: Some("RARE".into()),
                    ..Default::default()
                },
                "TRIBE_MATE_1" | "TRIBE_MATE_2" => ArenaOfferLookupCard {
                    name: Some(id.into()),
                    cost: Some(2.0),
                    card_type: Some("MINION".into()),
                    races: vec!["MECH".into()],
                    rarity: Some("RARE".into()),
                    ..Default::default()
                },
                _ => return None,
            })
        };
        let deck: Vec<String> = [
            "LOCKED_LOW",
            "REPLACE_ME",
            "KEEP_SYNERGY",
            "TRIBE_MATE_1",
            "TRIBE_MATE_2",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let rows = rank_arena_redraft(&ArenaRedraftInput {
            deck_card_ids: &deck,
            stats: &stats,
            global_stats: None,
            class_winrate: Some(50.0),
            lookup: &lookup,
            replace_n: 1,
        });
        let locked = rows
            .iter()
            .find(|r| r.card_id == "LOCKED_LOW")
            .expect("LOCKED_LOW");
        assert_eq!(locked.unredraftable, Some(true));
        assert_eq!(locked.rarity.as_deref(), Some("LEGENDARY"));
        assert!(locked.wr_tone.is_some());
        assert_eq!(
            locked.replace_count, None,
            "携带 CAN_NOT_BE_REDRAFTED (tag 4620) 的牌分再低也不得标为替换"
        );
        let replaced = rows
            .iter()
            .find(|r| r.card_id == "REPLACE_ME")
            .expect("REPLACE_ME");
        assert_eq!(replaced.replace_count, Some(1), "顺延到下一张可重抽低分牌");
        let syn = rows
            .iter()
            .find(|r| r.card_id == "KEEP_SYNERGY")
            .expect("KEEP_SYNERGY");
        assert!(
            syn.score.unwrap() > replaced.score.unwrap(),
            "带真实牌组同族协同的牌评分应高于无协同牌"
        );
    }
}
