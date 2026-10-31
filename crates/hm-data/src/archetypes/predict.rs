//! 对手剩余牌逐张推测（WP-4A / F1-09 / PR-05）的**纯函数**。
//!
//! 原型命中之后，旧界面只列核心签名卡的「已见 / 未见」，判断不了对手下回合可能打什么。
//! 这里把两路信息合成逐张概率：
//!
//! 1. **原型核心牌**（人工策展的 `coreCards`）：没有本机历史时按先验给一个基线；
//! 2. **本机历史**：本机战绩里被判为同一原型的对局中，对手出过哪些牌、各在几局里出现过。
//!
//! # 口径（写死在这里，界面标「推测」）
//!
//! 对原型 A 的第 c 张牌，`n` = 本机 A 的对局数，`k` = 其中对手出过 c 的局数：
//!
//! - 核心牌：`p = (k + S × prior) / (n + S)`，`prior` 取 [`CORE_PRIOR`]（权重 ≥ 2 的招牌卡取
//!   [`CORE_PRIOR_SIGNATURE`]），`S` = [`PRIOR_STRENGTH`]。没有历史时就是先验本身，历史越多越接近实际频率。
//! - 历史里学到的非核心牌：本机 A 至少 [`EXTRA_MIN_GAMES`] 局、该牌至少出现 [`EXTRA_MIN_CARD_GAMES`] 局，
//!   且 `p = k / (n + S)` ≥ [`EXTRA_MIN_PROB`] 才列出（发现 / 随机生成的牌多半过不了这道门槛）。
//!
//! 这是「出现频率」，不是牌库里有没有这张牌的精确概率（带了没抽到、抽到没打都数不进来），
//! 所以界面一律写「推测」。已经见过的牌不再给概率：核心牌照旧列出并标已见，非核心牌已在
//! 「已使用」里，不重复列。

use hm_core::game_type::is_archetype_eligible;
use hm_core::types::MatchRecord;
use indexmap::{IndexMap, IndexSet};

/// 普通核心牌（权重 1）的先验出现率。
pub const CORE_PRIOR: f64 = 0.7;
/// 招牌核心牌（权重 ≥ 2）的先验出现率。
pub const CORE_PRIOR_SIGNATURE: f64 = 0.85;
/// 先验的「伪局数」：本机历史有这么多局时，先验与实际频率各占一半。
pub const PRIOR_STRENGTH: f64 = 3.0;
/// 本机该原型至少这么多局，才从历史里补非核心牌。
pub const EXTRA_MIN_GAMES: u32 = 3;
/// 非核心牌至少在这么多局里出现过才列出。
pub const EXTRA_MIN_CARD_GAMES: u32 = 2;
/// 非核心牌的推测概率下限。
pub const EXTRA_MIN_PROB: f64 = 0.25;
/// 未见的牌最多列几张（按概率取前若干）。
pub const MAX_GUESS_CARDS: usize = 15;

/// 本机历史里某原型的出牌频率。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ArchetypeHistory {
    /// 该原型的对局数（带 `oppPlayed` 的构筑 PvP 记录）。
    pub games: u32,
    /// 归一 id → 这张牌（原始 id 取第一次见到的写法）与它出现过的局数。
    pub cards: IndexMap<String, HistoryCard>,
}

/// [`ArchetypeHistory::cards`] 的值。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HistoryCard {
    pub card_id: String,
    pub games: u32,
}

/// 从战绩建本机历史索引：只收构筑 PvP、带 `oppArchetype` 与 `oppPlayed` 的记录；
/// 一局里同一张牌出几次都只算 1 局（`CORE_` / `VAN_` 前缀归一后去重）。
pub fn build_archetype_history<'a>(
    records: impl IntoIterator<Item = &'a MatchRecord>,
) -> IndexMap<String, ArchetypeHistory> {
    let mut out: IndexMap<String, ArchetypeHistory> = IndexMap::new();
    for rec in records {
        if !is_archetype_eligible(rec.game_type.as_deref()) {
            continue;
        }
        let Some(arch) = rec.opp_archetype.as_ref().filter(|a| !a.id.is_empty()) else {
            continue;
        };
        let Some(played) = rec.opp_played.as_ref() else {
            continue;
        };
        let entry = out.entry(arch.id.clone()).or_default();
        entry.games += 1;
        let mut seen: IndexSet<&str> = IndexSet::new();
        for p in played {
            if p.card_id.is_empty() {
                continue;
            }
            let norm = super::normalize_card_id(&p.card_id);
            if !seen.insert(norm) {
                continue;
            }
            let card = entry
                .cards
                .entry(norm.to_string())
                .or_insert_with(|| HistoryCard {
                    card_id: p.card_id.clone(),
                    games: 0,
                });
            card.games += 1;
        }
    }
    out
}

/// 原型的一张核心牌（[`super::db::ArchetypeDb::predict_cards`] 从编译好的原型里摘出来）。
#[derive(Debug, Clone, PartialEq)]
pub struct CoreCardRef {
    /// 数据文件里的写法。
    pub card_id: String,
    /// 归一后的 id。
    pub norm: String,
    pub weight: f64,
}

/// 推测出的一张牌。
#[derive(Debug, Clone, PartialEq)]
pub struct GuessedCard {
    pub card_id: String,
    /// 推测概率 0–1（3 位小数）。
    pub prob: f64,
    /// 原型核心牌（否则是本机历史学到的）。
    pub core: bool,
    /// 本局已经见过。
    pub seen: bool,
}

/// 一次推测的结果。
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ArchetypePrediction {
    /// 未见的在前（按概率降序），已见的核心牌在后（按数据文件顺序）。
    pub cards: Vec<GuessedCard>,
    /// 用到的本机历史局数（0 = 只按核心牌先验）。
    pub history_games: u32,
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// 逐张推测（见模块头口径）。`played_norm` 是本局对手已打出的牌（已归一）。
#[must_use]
pub fn predict_archetype_cards(
    core: &[CoreCardRef],
    history: Option<&ArchetypeHistory>,
    played_norm: &IndexSet<String>,
) -> ArchetypePrediction {
    let n = history.map_or(0, |h| h.games);
    let n_f = f64::from(n);
    let k_of = |norm: &str| -> f64 {
        history
            .and_then(|h| h.cards.get(norm))
            .map_or(0.0, |c| f64::from(c.games))
    };
    let mut unseen: Vec<GuessedCard> = Vec::new();
    let mut seen: Vec<GuessedCard> = Vec::new();
    let mut core_norms: IndexSet<&str> = IndexSet::new();
    for c in core {
        if !core_norms.insert(c.norm.as_str()) {
            continue;
        }
        let prior = if c.weight >= 2.0 {
            CORE_PRIOR_SIGNATURE
        } else {
            CORE_PRIOR
        };
        let p = ((k_of(&c.norm) + PRIOR_STRENGTH * prior) / (n_f + PRIOR_STRENGTH)).clamp(0.0, 1.0);
        let card = GuessedCard {
            card_id: c.card_id.clone(),
            prob: round3(p),
            core: true,
            seen: played_norm.contains(&c.norm),
        };
        if card.seen {
            seen.push(card);
        } else {
            unseen.push(card);
        }
    }
    if let Some(h) = history.filter(|h| h.games >= EXTRA_MIN_GAMES) {
        for (norm, hc) in &h.cards {
            if core_norms.contains(norm.as_str())
                || played_norm.contains(norm)
                || hc.games < EXTRA_MIN_CARD_GAMES
            {
                continue;
            }
            let p = (f64::from(hc.games) / (n_f + PRIOR_STRENGTH)).clamp(0.0, 1.0);
            if p < EXTRA_MIN_PROB {
                continue;
            }
            unseen.push(GuessedCard {
                card_id: hc.card_id.clone(),
                prob: round3(p),
                core: false,
                seen: false,
            });
        }
    }
    // 概率降序；同概率核心牌在前，再按 id 定序（结果与 IndexMap 插入顺序无关，指纹稳定）
    unseen.sort_by(|a, b| {
        b.prob
            .partial_cmp(&a.prob)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(b.core.cmp(&a.core))
            .then_with(|| a.card_id.cmp(&b.card_id))
    });
    unseen.truncate(MAX_GUESS_CARDS);
    unseen.extend(seen);
    ArchetypePrediction {
        cards: unseen,
        history_games: n,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_core::types::{MatchOppArchetype, MatchPlayedCard};

    fn core(ids: &[(&str, f64)]) -> Vec<CoreCardRef> {
        ids.iter()
            .map(|(id, w)| CoreCardRef {
                card_id: (*id).to_string(),
                norm: crate::archetypes::normalize_card_id(id).to_string(),
                weight: *w,
            })
            .collect()
    }

    fn played(ids: &[&str]) -> IndexSet<String> {
        ids.iter().map(|s| (*s).to_string()).collect()
    }

    fn hist(games: u32, cards: &[(&str, u32)]) -> ArchetypeHistory {
        ArchetypeHistory {
            games,
            cards: cards
                .iter()
                .map(|(id, g)| {
                    (
                        (*id).to_string(),
                        HistoryCard {
                            card_id: (*id).to_string(),
                            games: *g,
                        },
                    )
                })
                .collect(),
        }
    }

    fn rec(game_type: &str, arch: Option<&str>, opp_played: Option<&[&str]>) -> MatchRecord {
        MatchRecord {
            ts: 1,
            result: "WON".into(),
            game_type: Some(game_type.into()),
            opp_archetype: arch.map(|id| MatchOppArchetype {
                id: id.into(),
                ..MatchOppArchetype::default()
            }),
            opp_played: opp_played.map(|ids| {
                ids.iter()
                    .map(|id| MatchPlayedCard {
                        card_id: (*id).into(),
                        name: (*id).into(),
                        count: 1,
                    })
                    .collect()
            }),
            ..MatchRecord::default()
        }
    }

    #[test]
    fn without_history_core_cards_get_the_prior() {
        let out = predict_archetype_cards(
            &core(&[("A", 1.0), ("B", 2.0), ("C", 1.0)]),
            None,
            &played(&["C"]),
        );
        assert_eq!(out.history_games, 0);
        let ids: Vec<(&str, f64, bool)> = out
            .cards
            .iter()
            .map(|c| (c.card_id.as_str(), c.prob, c.seen))
            .collect();
        assert_eq!(
            ids,
            vec![("B", 0.85, false), ("A", 0.7, false), ("C", 0.7, true)],
            "招牌卡先验更高；已见的核心牌沉底"
        );
        assert!(out.cards.iter().all(|c| c.core));
    }

    #[test]
    fn history_pulls_core_probability_toward_observed_frequency() {
        // n = 9：A 每局都出、B 一局没出
        let h = hist(9, &[("A", 9)]);
        let out = predict_archetype_cards(&core(&[("A", 1.0), ("B", 1.0)]), Some(&h), &played(&[]));
        let a = out.cards.iter().find(|c| c.card_id == "A").expect("A");
        let b = out.cards.iter().find(|c| c.card_id == "B").expect("B");
        // (9 + 3×0.7) / 12 = 0.925；(0 + 2.1) / 12 = 0.175
        assert_eq!(a.prob, 0.925);
        assert_eq!(b.prob, 0.175);
        assert_eq!(out.history_games, 9);
    }

    #[test]
    fn extra_cards_need_enough_games_and_frequency() {
        let core = core(&[("A", 1.0)]);
        // 本机只有 2 局：不补非核心牌
        let few = hist(2, &[("X", 2)]);
        let out = predict_archetype_cards(&core, Some(&few), &played(&[]));
        assert!(out.cards.iter().all(|c| c.core), "样本太少不学非核心牌");
        // 7 局：X 出现 5 局（5/10 = 0.5 入选）、Y 只 1 局（门槛 2 局）、Z 2 局（2/10 = 0.2 < 0.25）
        let h = hist(7, &[("X", 5), ("Y", 1), ("Z", 2)]);
        let out = predict_archetype_cards(&core, Some(&h), &played(&[]));
        let extra: Vec<(&str, f64)> = out
            .cards
            .iter()
            .filter(|c| !c.core)
            .map(|c| (c.card_id.as_str(), c.prob))
            .collect();
        assert_eq!(extra, vec![("X", 0.5)]);
        // 已打出的非核心牌不再列（已在「已使用」里）
        let out = predict_archetype_cards(&core, Some(&h), &played(&["X"]));
        assert!(out.cards.iter().all(|c| c.card_id != "X"));
    }

    #[test]
    fn unseen_list_is_capped_and_sorted_deterministically() {
        let many: Vec<(String, u32)> = (0..30).map(|i| (format!("E{i:02}"), 6)).collect();
        let mut refs: Vec<(&str, u32)> = many.iter().map(|(id, g)| (id.as_str(), *g)).collect();
        refs.push(("A", 8));
        let h = hist(8, &refs);
        let out = predict_archetype_cards(&core(&[("A", 1.0)]), Some(&h), &played(&[]));
        assert_eq!(out.cards.len(), MAX_GUESS_CARDS);
        // A：(8 + 2.1) / 11 ≈ 0.918；E**：6 / 11 ≈ 0.545
        assert_eq!(out.cards[0].card_id, "A", "每局都出的核心牌概率最高");
        // 同概率按 id 升序
        assert_eq!(out.cards[1].card_id, "E00");
        assert_eq!(out.cards[2].card_id, "E01");
    }

    #[test]
    fn history_index_counts_games_not_copies() {
        let recs = vec![
            rec("GT_RANKED", Some("a"), Some(&["X", "CORE_X", "Y"])),
            rec("GT_CASUAL", Some("a"), Some(&["X"])),
            rec("GT_VS_FRIEND", Some("b"), Some(&["Z"])),
            // 不计：竞技场、没判出原型、没出牌记录
            rec("GT_ARENA", Some("a"), Some(&["X"])),
            rec("GT_RANKED", None, Some(&["X"])),
            rec("GT_RANKED", Some("a"), None),
        ];
        let idx = build_archetype_history(&recs);
        assert_eq!(idx.len(), 2);
        let a = &idx["a"];
        assert_eq!(a.games, 2, "竞技场与缺字段的不算");
        assert_eq!(a.cards["X"].games, 2, "同局 X 与 CORE_X 只算一局");
        assert_eq!(a.cards["X"].card_id, "X");
        assert_eq!(a.cards["Y"].games, 1);
        assert_eq!(idx["b"].games, 1);
    }

    #[test]
    fn backfilled_records_feed_the_history_too() {
        let mut r = rec("GT_RANKED", Some("a"), Some(&["X"]));
        if let Some(a) = r.opp_archetype.as_mut() {
            a.backfilled = Some(true);
        }
        let idx = build_archetype_history(std::slice::from_ref(&r));
        assert_eq!(idx["a"].games, 1);
    }
}
