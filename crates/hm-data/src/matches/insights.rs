//! 战绩的二次统计：留牌统计；单局「留牌对比」（[`match_mulligan_view`]）。
//!
//! 纯函数：输入是**已按页面筛选过**的战绩（[`super::MatchStore::summary`] 的同一遍循环里收集），
//! 输出进 `MatchSummary.mulligan`，随摘要一起按筛选键缓存。
//!
//! # 口径
//!
//! - 只统计带调度记录（`MatchRecord.mulligan`）的对局；分组是「卡组 × 对阵职业」，每套卡组另有
//!   一行「全部对手」合计（`oppClass` 缺省）。卡组键是牌表指纹（与 `byDeckList` 同键，同一副牌的
//!   多个卡组码并成一组），没有卡组码的对局归 [`MULLIGAN_NO_DECK_KEY`]；职业未知记 `_`；
//! - **张次**：起手里的每一张都是一次决策（两张同名是两次）。留下张次 = 起手张数 − 换掉张数；
//! - **局**：这一局至少留下一张 → 「留下的局」；出现在起手却一张没留 → 「换掉的局」。胜率 =
//!   赢 / 分出胜负（平局不进分母）；
//! - **与建议一致**：起手里带「建议留 / 建议换」的张次（中性不计）里，建议留且留下、建议换且换掉的
//!   张次（同名多张的建议相同，按张次计）；
//! - **样本不足**：分出胜负的局数低于 [`MULLIGAN_MIN_SAMPLE`] 时 `reliable = false`，界面灰显。

use hm_contract::game_type::{FormatType, GameType};
use hm_contract::mulligan::{
    MatchMulligan, MatchMulliganCard, MatchMulliganViewVM, MulliganAdvice, MulliganCardStat,
    MulliganDecisionVM, MulliganGroupStat, MulliganSummary,
};
use hm_contract::types::{CoinPlay, GameVM, MatchRecord};
use hm_core::collate::compare_card_name;
use indexmap::IndexMap;
use std::collections::HashMap;

/// 留牌统计的样本下限（分出胜负的局数）：低于它的行灰显「样本不足」。
///
/// 个人战绩的量级（一套卡组对一个职业往往只有十几局），取 10 让常用组合能出数、又不至于
/// 一两局就下结论；云端留牌率的「可靠」口径另见 `hm_data::cloud::parse`。
pub const MULLIGAN_MIN_SAMPLE: i64 = 10;

/// 没有卡组码的对局归到这个卡组键（与 `MulliganGroupStat.deckKey` 的约定一致）。
pub const MULLIGAN_NO_DECK_KEY: &str = "_";

/// 职业未知时的对阵职业键（与 `MatchSummary.vsClass` 的 `_` 同口径）。
const UNKNOWN_CLASS: &str = "_";

#[derive(Debug, Default)]
struct CardAcc {
    name: String,
    name_ts: i64,
    offered: i64,
    kept: i64,
    kept_wins: i64,
    kept_decided: i64,
    replaced_wins: i64,
    replaced_decided: i64,
    advice_n: i64,
    advice_agree: i64,
}

#[derive(Debug, Default)]
struct GroupAcc {
    deck_name: Option<String>,
    my_class: Option<String>,
    latest_ts: Option<i64>,
    games: i64,
    wins: i64,
    decided: i64,
    advice_n: i64,
    advice_agree: i64,
    cards: IndexMap<String, CardAcc>,
}

/// 一局里一张牌（按 cardId 合并同名）的决策。
struct CardDecision<'a> {
    card_id: &'a str,
    name: &'a str,
    offered: i64,
    kept: i64,
    advice: Option<MulliganAdvice>,
}

/// 战绩页和局内个人留牌统计都要求已记录起手。
pub(crate) fn counts_for_mulligan_stats(m: &MatchMulligan) -> bool {
    !m.initial.is_empty()
}

/// 把一局的起手按 cardId 合并：起手张数、留下张数（起手 − 换掉，按起手的首次出现保序）。
fn decisions_of(m: &MatchMulligan) -> Vec<CardDecision<'_>> {
    let mut out: Vec<CardDecision<'_>> = Vec::new();
    for card in &m.initial {
        if let Some(d) = out.iter_mut().find(|d| d.card_id == card.card_id) {
            d.offered += 1;
            d.advice = d.advice.or(card.advice);
        } else {
            out.push(CardDecision {
                card_id: &card.card_id,
                name: &card.name,
                offered: 1,
                kept: 0,
                advice: card.advice,
            });
        }
    }
    for d in &mut out {
        let replaced = m.replaced.iter().filter(|c| c.card_id == d.card_id).count() as i64;
        d.kept = (d.offered - replaced.min(d.offered)).max(0);
    }
    out
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PersonalMulliganCounts {
    pub offered: i64,
    pub kept: i64,
    pub kept_wins: i64,
    pub kept_decided: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct PersonalMulliganScope {
    pub opponent: Option<String>,
    pub coin: Option<bool>,
}

#[derive(Debug, Default)]
struct PersonalScopeBucket {
    cards: HashMap<String, PersonalMulliganCounts>,
    deck_wins: i64,
    deck_decided: i64,
}

impl PersonalScopeBucket {
    fn baseline_wr(&self) -> Option<f64> {
        (self.deck_decided > 0).then(|| 100.0 * self.deck_wins as f64 / self.deck_decided as f64)
    }
}

type PersonalMulliganDecks = HashMap<(FormatType, GameType, String), PersonalMulliganDeck>;
type PersonalMulliganDeck = HashMap<PersonalMulliganScope, PersonalScopeBucket>;

/// Active match history, partitioned by deck list, format and queue. Built with
/// the match snapshot so opening-hand frames only look up the offered cards.
#[derive(Debug, Default)]
pub struct PersonalMulliganIndex(PersonalMulliganDecks);

fn constructed_scope(format: Option<&str>, mode: Option<&str>) -> Option<(FormatType, GameType)> {
    let format = FormatType::of(format)?;
    let mode = GameType::of(mode)?;
    (matches!(format, FormatType::Standard | FormatType::Wild)
        && matches!(
            mode,
            GameType::Ranked | GameType::Casual | GameType::VsFriend
        ))
    .then_some((format, mode))
}

fn personal_scopes(
    opponent: Option<&str>,
    coin: Option<bool>,
) -> impl Iterator<Item = PersonalMulliganScope> {
    let opponent = opponent
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_uppercase);
    [
        opponent
            .as_ref()
            .zip(coin)
            .map(|(opponent, coin)| PersonalMulliganScope {
                opponent: Some(opponent.clone()),
                coin: Some(coin),
            }),
        opponent.map(|opponent| PersonalMulliganScope {
            opponent: Some(opponent),
            coin: None,
        }),
        coin.map(|coin| PersonalMulliganScope {
            opponent: None,
            coin: Some(coin),
        }),
        Some(PersonalMulliganScope::default()),
    ]
    .into_iter()
    .flatten()
}

/// 个人留牌查表结果：`card_id -> (起手留牌计数, 命中的最细维度, 该维度全局基线胜率)`。
pub type PersonalMulliganLookup =
    IndexMap<String, (PersonalMulliganCounts, PersonalMulliganScope, Option<f64>)>;

impl PersonalMulliganIndex {
    pub(crate) fn record(&mut self, record: &MatchRecord, fingerprint: Option<&str>) {
        let Some((format, mode)) =
            constructed_scope(record.format_type.as_deref(), record.game_type.as_deref())
        else {
            return;
        };
        let Some(deck_key) = fingerprint
            .or(record.deck_code.as_deref())
            .filter(|s| !s.is_empty())
        else {
            return;
        };
        let Some(mulligan) = record
            .mulligan
            .as_ref()
            .filter(|m| counts_for_mulligan_stats(m))
        else {
            return;
        };
        let decisions = decisions_of(mulligan);
        let coin = record
            .coin_play
            .map(|p| p == CoinPlay::Coin)
            .or(mulligan.coin.then_some(true));
        let deck = self
            .0
            .entry((format, mode, deck_key.to_owned()))
            .or_default();
        let won = i64::from(record.result == "WON");
        let decided = i64::from(matches!(record.result.as_str(), "WON" | "LOST"));
        for scope in personal_scopes(record.opp_class.as_deref(), coin) {
            let bucket = deck.entry(scope).or_default();
            bucket.deck_wins += won;
            bucket.deck_decided += decided;
            for decision in &decisions {
                let counts = bucket.cards.entry(decision.card_id.to_owned()).or_default();
                counts.offered += decision.offered;
                counts.kept += decision.kept;
                if decision.kept > 0 {
                    counts.kept_wins += won;
                    counts.kept_decided += decided;
                }
            }
        }
    }

    /// 个人留牌查表单项：(起手留牌计数, 命中的最细维度, 该维度全局基线胜率)。
    #[expect(
        clippy::too_many_arguments,
        reason = "个人留牌按模式、牌表、对手与先后手筛选条件及严格模式查表"
    )]
    pub fn for_opening_filtered<'a>(
        &self,
        game: &GameVM,
        code: &str,
        opponent: Option<&str>,
        coin: Option<bool>,
        exact_opp: bool,
        exact_coin: bool,
        cards: impl IntoIterator<Item = &'a str>,
    ) -> Option<PersonalMulliganLookup> {
        let (format, mode) =
            constructed_scope(game.format_type.as_deref(), game.game_type.as_deref())?;
        let key = hm_core::deckstring::deck_list_fingerprint(Some(code))
            .unwrap_or_else(|| code.to_owned());
        let deck = self.0.get(&(format, mode, key))?;
        let scopes: Vec<_> = if exact_opp || exact_coin {
            let opp = opponent
                .filter(|s| !s.is_empty())
                .map(str::to_ascii_uppercase);
            let mut candidates = Vec::new();
            let primary = PersonalMulliganScope {
                opponent: opp.clone(),
                coin,
            };
            candidates.push(primary);
            if !exact_coin && coin.is_some() {
                candidates.push(PersonalMulliganScope {
                    opponent: opp.clone(),
                    coin: None,
                });
            }
            if !exact_opp && opp.is_some() {
                candidates.push(PersonalMulliganScope {
                    opponent: None,
                    coin,
                });
            }
            if !exact_opp && !exact_coin {
                candidates.push(PersonalMulliganScope::default());
            }
            candidates
                .into_iter()
                .filter_map(|scope| Some((deck.get(&scope)?, scope)))
                .collect()
        } else {
            personal_scopes(opponent, coin)
                .filter_map(|scope| Some((deck.get(&scope)?, scope)))
                .collect()
        };
        Some(
            cards
                .into_iter()
                .filter_map(|card| {
                    let (counts, scope, base_wr) = scopes.iter().find_map(|(bucket, scope)| {
                        Some((*bucket.cards.get(card)?, scope, bucket.baseline_wr()))
                    })?;
                    Some((card.to_owned(), (counts, scope.clone(), base_wr)))
                })
                .collect(),
        )
    }
}

impl GroupAcc {
    fn add(&mut self, record: &MatchRecord, decisions: &[CardDecision<'_>]) {
        if self.latest_ts.is_none_or(|ts| record.ts >= ts) {
            self.latest_ts = Some(record.ts);
            self.deck_name = record.deck_name.clone().filter(|s| !s.is_empty());
            self.my_class = record.my_class.clone().filter(|s| !s.is_empty());
        }
        let won = record.result == "WON";
        let decided = won || record.result == "LOST";
        self.games += 1;
        if decided {
            self.decided += 1;
        }
        if won {
            self.wins += 1;
        }
        for d in decisions {
            let acc = self.cards.entry(d.card_id.to_string()).or_default();
            if acc.name.is_empty() || record.ts >= acc.name_ts {
                acc.name = d.name.to_string();
                acc.name_ts = record.ts;
            }
            acc.offered += d.offered;
            acc.kept += d.kept;
            if d.kept > 0 {
                if decided {
                    acc.kept_decided += 1;
                }
                if won {
                    acc.kept_wins += 1;
                }
            } else {
                if decided {
                    acc.replaced_decided += 1;
                }
                if won {
                    acc.replaced_wins += 1;
                }
            }
            let agree = match d.advice {
                Some(MulliganAdvice::Keep) => Some(d.kept),
                Some(MulliganAdvice::Swap) => Some(d.offered - d.kept),
                Some(MulliganAdvice::Mid) | None => None,
            };
            if let Some(agree) = agree {
                acc.advice_n += d.offered;
                acc.advice_agree += agree;
                self.advice_n += d.offered;
                self.advice_agree += agree;
            }
        }
    }

    fn finish(self, deck_key: &str, opp_class: Option<&str>) -> MulliganGroupStat {
        let mut cards: Vec<MulliganCardStat> = self
            .cards
            .into_iter()
            .map(|(card_id, c)| MulliganCardStat {
                card_id,
                name: c.name,
                offered: c.offered,
                kept: c.kept,
                kept_wins: c.kept_wins,
                kept_decided: c.kept_decided,
                replaced_wins: c.replaced_wins,
                replaced_decided: c.replaced_decided,
                advice_n: c.advice_n,
                advice_agree: c.advice_agree,
                reliable: c.kept_decided >= MULLIGAN_MIN_SAMPLE,
                // 百分比是展示投影：摘要本体不带，`get-match-summary` 回包经 `panels::attach_mulligan_rates` 附上
                keep_rate: None,
                kept_wr: None,
                replaced_wr: None,
                advice_rate: None,
            })
            .collect();
        cards.sort_by(|a, b| {
            b.offered
                .cmp(&a.offered)
                .then_with(|| compare_card_name(&a.name, &b.name))
                .then_with(|| a.card_id.cmp(&b.card_id))
        });
        MulliganGroupStat {
            deck_key: deck_key.to_string(),
            deck_name: self.deck_name,
            my_class: self.my_class,
            opp_class: opp_class.map(str::to_string),
            games: self.games,
            wins: self.wins,
            decided: self.decided,
            advice_n: self.advice_n,
            advice_agree: self.advice_agree,
            reliable: self.decided >= MULLIGAN_MIN_SAMPLE,
            cards,
            win_rate: None,
            advice_rate: None,
        }
    }
}

/// 留牌统计（见模块文档的口径）。没有任何带调度记录的对局时 `None`。
///
/// `deck_key_of` 把卡组码映到牌表指纹（摘要里已算好的 `deckListKeys`，解不出时回落原码）。
#[must_use]
pub fn mulligan_summary<'a>(
    records: impl IntoIterator<Item = &'a MatchRecord>,
    deck_key_of: impl Fn(&str) -> String,
) -> Option<MulliganSummary> {
    // 卡组键 → （全部对手，对阵职业 → 组）
    let mut decks: IndexMap<String, (GroupAcc, IndexMap<String, GroupAcc>)> = IndexMap::new();
    let mut games = 0;
    for record in records {
        let Some(m) = record
            .mulligan
            .as_ref()
            .filter(|m| counts_for_mulligan_stats(m))
        else {
            continue;
        };
        let decisions = decisions_of(m);
        games += 1;
        let deck_key = record
            .deck_code
            .as_deref()
            .filter(|c| !c.is_empty())
            .map_or_else(|| MULLIGAN_NO_DECK_KEY.to_string(), &deck_key_of);
        let opp = record
            .opp_class
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(UNKNOWN_CLASS);
        let (all, by_opp) = decks.entry(deck_key).or_default();
        all.add(record, &decisions);
        by_opp
            .entry(opp.to_string())
            .or_default()
            .add(record, &decisions);
    }
    if games == 0 {
        return None;
    }
    let mut deck_rows: Vec<(String, GroupAcc, IndexMap<String, GroupAcc>)> = decks
        .into_iter()
        .map(|(key, (all, by_opp))| (key, all, by_opp))
        .collect();
    deck_rows.sort_by(|a, b| b.1.games.cmp(&a.1.games).then_with(|| a.0.cmp(&b.0)));
    let mut groups = Vec::new();
    for (deck_key, all, by_opp) in deck_rows {
        groups.push(all.finish(&deck_key, None));
        let mut opp_rows: Vec<(String, GroupAcc)> = by_opp.into_iter().collect();
        opp_rows.sort_by(|a, b| b.1.games.cmp(&a.1.games).then_with(|| a.0.cmp(&b.0)));
        for (opp, acc) in opp_rows {
            groups.push(acc.finish(&deck_key, Some(opp.as_str())));
        }
    }
    Some(MulliganSummary {
        games,
        min_sample: MULLIGAN_MIN_SAMPLE,
        groups,
    })
}

/// 单局「留牌对比」：随 `get-match-detail` 下发（`MatchDetailReply.mulliganView`）。
///
/// - 逐张决策按起手顺序；同名多张时前面的先记为换掉，换掉的张数与 `replaced` 一致；
/// - 换入 = 调度后手牌减去留下的起手（多重集差，保序）；
/// - 与建议一致只看「建议留 / 建议换」的张次（中性不计）。
///
/// 与上面按局归并的 [`mulligan_summary`] 不同：这里逐**张**给结论，界面逐张画留 / 换。
/// 起手为空（旧记录 / 战棋）时 `None`（界面此时不画这一块）。
#[must_use]
pub fn match_mulligan_view(m: &MatchMulligan) -> Option<MatchMulliganViewVM> {
    if m.initial.is_empty() {
        return None;
    }
    let mut to_replace: IndexMap<&str, i64> = IndexMap::new();
    for card in &m.replaced {
        *to_replace.entry(card.card_id.as_str()).or_default() += 1;
    }
    let mut decisions: Vec<MulliganDecisionVM> = Vec::with_capacity(m.initial.len());
    for card in &m.initial {
        let left = to_replace.get(card.card_id.as_str()).copied().unwrap_or(0);
        let kept = left <= 0;
        if !kept {
            to_replace.insert(card.card_id.as_str(), left - 1);
        }
        let agree = match card.advice {
            Some(MulliganAdvice::Keep) => Some(kept),
            Some(MulliganAdvice::Swap) => Some(!kept),
            Some(MulliganAdvice::Mid) | None => None,
        };
        decisions.push(MulliganDecisionVM {
            card_id: card.card_id.clone(),
            name: card.name.clone(),
            kept,
            advice: card.advice,
            agree,
        });
    }
    let mut kept_left: IndexMap<&str, i64> = IndexMap::new();
    for d in decisions.iter().filter(|d| d.kept) {
        *kept_left.entry(d.card_id.as_str()).or_default() += 1;
    }
    let mut drawn: Vec<MatchMulliganCard> = Vec::new();
    for card in &m.final_hand {
        let left = kept_left.get(card.card_id.as_str()).copied().unwrap_or(0);
        if left > 0 {
            kept_left.insert(card.card_id.as_str(), left - 1);
            continue;
        }
        drawn.push(MatchMulliganCard {
            card_id: card.card_id.clone(),
            name: card.name.clone(),
            advice: None,
        });
    }
    let advice_n = decisions.iter().filter(|d| d.agree.is_some()).count() as i64;
    let advice_agree = decisions.iter().filter(|d| d.agree == Some(true)).count() as i64;
    Some(MatchMulliganViewVM {
        decisions,
        drawn,
        advice_agree,
        advice_n,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        counts_for_mulligan_stats, match_mulligan_view, mulligan_summary, MULLIGAN_MIN_SAMPLE,
        MULLIGAN_NO_DECK_KEY,
    };
    use hm_contract::mulligan::{
        MatchMulligan, MatchMulliganCard, MulliganAdvice, MulliganGroupStat,
    };
    use hm_contract::types::MatchRecord;

    fn card(id: &str, advice: Option<MulliganAdvice>) -> MatchMulliganCard {
        MatchMulliganCard {
            card_id: id.to_string(),
            name: format!("{id}名"),
            advice,
        }
    }

    /// 一局：起手 `initial`（可带建议）、换掉 `replaced`，结果 `result`。
    fn game(
        ts: i64,
        deck: Option<&str>,
        opp: &str,
        result: &str,
        initial: Vec<MatchMulliganCard>,
        replaced: &[&str],
    ) -> MatchRecord {
        let replaced: Vec<MatchMulliganCard> = replaced.iter().map(|id| card(id, None)).collect();
        MatchRecord {
            ts,
            result: result.to_string(),
            deck_code: deck.map(str::to_string),
            deck_name: deck.map(|d| format!("{d}-deck")),
            my_class: Some("MAGE".to_string()),
            opp_class: Some(opp.to_string()),
            mulligan: Some(MatchMulligan {
                initial,
                replaced,
                final_hand: Vec::new(),
                coin: false,
            }),
            ..MatchRecord::default()
        }
    }

    fn find<'a>(
        groups: &'a [MulliganGroupStat],
        deck: &str,
        opp: Option<&str>,
    ) -> &'a MulliganGroupStat {
        groups
            .iter()
            .find(|g| g.deck_key == deck && g.opp_class.as_deref() == opp)
            .unwrap_or_else(|| panic!("缺组 {deck} × {opp:?}"))
    }

    #[test]
    fn no_mulligan_records_means_no_summary() {
        let plain = MatchRecord {
            ts: 1,
            result: "WON".to_string(),
            ..MatchRecord::default()
        };
        assert!(mulligan_summary([&plain], str::to_string).is_none());
        assert!(mulligan_summary(std::iter::empty(), str::to_string).is_none());
    }

    /// 计入门槛（战绩页留牌统计卡与悬浮层的本机提示共用）：有调度记录但起手为空的局不计。
    #[test]
    fn only_games_with_an_opening_hand_count() {
        let counted = game(1, Some("D1"), "HUNTER", "WON", vec![card("A", None)], &[]);
        let mut empty = counted.clone();
        if let Some(m) = empty.mulligan.as_mut() {
            m.initial.clear();
        }
        let gate = |r: &MatchRecord| r.mulligan.as_ref().is_some_and(counts_for_mulligan_stats);
        assert!(gate(&counted));
        assert!(!gate(&empty));
        assert!(
            mulligan_summary([&empty], str::to_string).is_none(),
            "汇总同一门槛"
        );
        assert_eq!(
            mulligan_summary([&counted, &empty], str::to_string).map(|s| s.games),
            Some(1)
        );
    }

    /// 留下 / 换掉的张次与局、胜率分母不含平局；同名两张各算一次决策。
    #[test]
    fn keep_rate_and_win_rates_follow_the_decision() {
        let recs = [
            // 留 A（两张都留）、换 B：赢
            game(
                1,
                Some("D1"),
                "HUNTER",
                "WON",
                vec![card("A", None), card("A", None), card("B", None)],
                &["B"],
            ),
            // 两张 A 换掉一张（仍算留下的局）、B 留：输
            game(
                2,
                Some("D1"),
                "HUNTER",
                "LOST",
                vec![card("A", None), card("A", None), card("B", None)],
                &["A"],
            ),
            // A 全换：平局（不进分母）
            game(
                3,
                Some("D1"),
                "HUNTER",
                "TIED",
                vec![card("A", None)],
                &["A"],
            ),
        ];
        let s = mulligan_summary(recs.iter(), str::to_string).expect("有统计");
        assert_eq!(s.games, 3);
        assert_eq!(s.min_sample, MULLIGAN_MIN_SAMPLE);
        let g = find(&s.groups, "D1", Some("HUNTER"));
        assert_eq!((g.games, g.wins, g.decided), (3, 1, 2));
        let a = g.cards.iter().find(|c| c.card_id == "A").expect("A");
        assert_eq!((a.offered, a.kept), (5, 3), "张次：2+2+1 张里留下 2+1+0");
        assert_eq!(
            (a.kept_wins, a.kept_decided),
            (1, 2),
            "留下的局：第 1 局赢、第 2 局输"
        );
        assert_eq!(
            (a.replaced_wins, a.replaced_decided),
            (0, 0),
            "全换的那局是平局"
        );
        let b = g.cards.iter().find(|c| c.card_id == "B").expect("B");
        assert_eq!((b.offered, b.kept), (2, 1));
        assert_eq!((b.kept_wins, b.kept_decided), (0, 1));
        assert_eq!((b.replaced_wins, b.replaced_decided), (1, 1));
        assert_eq!(g.cards[0].card_id, "A", "按起手张次降序");
    }

    /// 与建议一致：建议留且留下、建议换且换掉；中性与无建议不计。
    #[test]
    fn advice_agreement_counts_copies() {
        let keep = Some(MulliganAdvice::Keep);
        let swap = Some(MulliganAdvice::Swap);
        let recs = [
            game(
                1,
                Some("D1"),
                "MAGE",
                "WON",
                vec![
                    card("A", keep),
                    card("A", keep),
                    card("B", swap),
                    card("C", Some(MulliganAdvice::Mid)),
                    card("E", None),
                ],
                &["A", "C"],
            ),
            game(2, Some("D1"), "MAGE", "WON", vec![card("B", swap)], &["B"]),
        ];
        let s = mulligan_summary(recs.iter(), str::to_string).expect("有统计");
        let g = find(&s.groups, "D1", Some("MAGE"));
        let a = g.cards.iter().find(|c| c.card_id == "A").expect("A");
        assert_eq!(
            (a.advice_n, a.advice_agree),
            (2, 1),
            "两张建议留、只留下一张"
        );
        let b = g.cards.iter().find(|c| c.card_id == "B").expect("B");
        assert_eq!(
            (b.advice_n, b.advice_agree),
            (2, 1),
            "第 1 局没换、第 2 局换了"
        );
        let c = g.cards.iter().find(|c| c.card_id == "C").expect("C");
        assert_eq!(c.advice_n, 0, "中性不计");
        assert_eq!((g.advice_n, g.advice_agree), (4, 2));
    }

    /// 分组：卡组码按牌表指纹合并；每套卡组先出「全部对手」再按职业；没卡组码归 `_`。
    #[test]
    fn groups_merge_codes_by_fingerprint_and_add_all_opponents_row() {
        let recs = [
            game(
                1,
                Some("codeA1"),
                "HUNTER",
                "WON",
                vec![card("A", None)],
                &[],
            ),
            game(
                2,
                Some("codeA2"),
                "HUNTER",
                "LOST",
                vec![card("A", None)],
                &[],
            ),
            game(
                3,
                Some("codeA1"),
                "PRIEST",
                "WON",
                vec![card("A", None)],
                &[],
            ),
            game(4, None, "ROGUE", "WON", vec![card("A", None)], &[]),
        ];
        // codeA1 / codeA2 是同一副牌的两个码
        let s = mulligan_summary(recs.iter(), |code| {
            if code.starts_with("codeA") {
                "fpA".to_string()
            } else {
                code.to_string()
            }
        })
        .expect("有统计");
        let keys: Vec<(String, Option<String>)> = s
            .groups
            .iter()
            .map(|g| (g.deck_key.clone(), g.opp_class.clone()))
            .collect();
        assert_eq!(
            keys,
            vec![
                ("fpA".to_string(), None),
                ("fpA".to_string(), Some("HUNTER".to_string())),
                ("fpA".to_string(), Some("PRIEST".to_string())),
                (MULLIGAN_NO_DECK_KEY.to_string(), None),
                (MULLIGAN_NO_DECK_KEY.to_string(), Some("ROGUE".to_string())),
            ]
        );
        let all = find(&s.groups, "fpA", None);
        assert_eq!(all.games, 3);
        assert_eq!(
            all.deck_name.as_deref(),
            Some("codeA1-deck"),
            "卡组名取最近一局"
        );
    }

    /// 样本不足：分出胜负的局数低于下限的组 / 牌 `reliable = false`；达到下限才可信。
    #[test]
    fn small_samples_are_flagged_unreliable() {
        let mut recs: Vec<MatchRecord> = (0..MULLIGAN_MIN_SAMPLE - 1)
            .map(|i| game(i, Some("D1"), "HUNTER", "WON", vec![card("A", None)], &[]))
            .collect();
        let s = mulligan_summary(recs.iter(), str::to_string).expect("有统计");
        let g = find(&s.groups, "D1", Some("HUNTER"));
        assert!(!g.reliable, "{} 局不够", g.decided);
        assert!(!g.cards[0].reliable);

        recs.push(game(
            99,
            Some("D1"),
            "HUNTER",
            "LOST",
            vec![card("A", None)],
            &[],
        ));
        let s = mulligan_summary(recs.iter(), str::to_string).expect("有统计");
        let g = find(&s.groups, "D1", Some("HUNTER"));
        assert!(g.reliable);
        assert!(g.cards[0].reliable);
        // 平局不算样本
        let tied: Vec<MatchRecord> = (0..MULLIGAN_MIN_SAMPLE)
            .map(|i| game(i, Some("D2"), "HUNTER", "TIED", vec![card("A", None)], &[]))
            .collect();
        let s = mulligan_summary(tied.iter(), str::to_string).expect("有统计");
        assert!(!find(&s.groups, "D2", None).reliable);
    }

    fn named(id: &str, name: &str, advice: Option<MulliganAdvice>) -> MatchMulliganCard {
        MatchMulliganCard {
            card_id: id.to_string(),
            name: name.to_string(),
            advice,
        }
    }

    /// 逐张决策与建议一致，同名多张按张次扣换掉的数量：留 / 换、是否与建议一致、换入的牌、
    /// 一致张次 / 有建议张次。
    #[test]
    fn match_mulligan_view_matches_ts_decisions() {
        use MulliganAdvice::{Keep, Swap};
        let one_swap = MatchMulligan {
            initial: vec![
                named("A", "甲", Some(Keep)),
                named("B", "乙", Some(Keep)),
                named("C", "丙", Some(Swap)),
                named("D", "丁", None),
            ],
            replaced: vec![named("B", "乙", None), named("C", "丙", None)],
            final_hand: vec![
                named("A", "甲", None),
                named("D", "丁", None),
                named("E", "戊", None),
                named("F", "己", None),
            ],
            coin: true,
        };
        let view = match_mulligan_view(&one_swap).expect("有起手");
        let rows: Vec<(&str, bool, Option<bool>)> = view
            .decisions
            .iter()
            .map(|d| (d.card_id.as_str(), d.kept, d.agree))
            .collect();
        assert_eq!(
            rows,
            [
                ("A", true, Some(true)),
                ("B", false, Some(false)),
                ("C", false, Some(true)),
                ("D", true, None),
            ]
        );
        assert_eq!(view.decisions[2].advice, Some(Swap));
        assert_eq!(view.decisions[3].advice, None);
        let drawn: Vec<(&str, &str)> = view
            .drawn
            .iter()
            .map(|c| (c.card_id.as_str(), c.name.as_str()))
            .collect();
        assert_eq!(drawn, [("E", "戊"), ("F", "己")], "换入：戊 / 己");
        assert!(view.drawn.iter().all(|c| c.advice.is_none()));
        assert_eq!((view.advice_agree, view.advice_n), (2, 3), "与建议一致 2/3");

        // 同名两张换一张：前面那张记为换掉、后面那张留下；留下的 A 不算换入
        let twins = MatchMulligan {
            initial: vec![named("A", "甲", Some(Keep)), named("A", "甲", Some(Keep))],
            replaced: vec![named("A", "甲", None)],
            final_hand: vec![named("A", "甲", None), named("X", "叉", None)],
            coin: false,
        };
        let view = match_mulligan_view(&twins).expect("有起手");
        let kept: Vec<bool> = view.decisions.iter().map(|d| d.kept).collect();
        assert_eq!(kept, [false, true]);
        let drawn: Vec<&str> = view.drawn.iter().map(|c| c.card_id.as_str()).collect();
        assert_eq!(drawn, ["X"]);
        assert_eq!((view.advice_agree, view.advice_n), (1, 2));

        // 中性建议照样带出，但不计入一致率
        let mid = MatchMulligan {
            initial: vec![named("M", "中", Some(MulliganAdvice::Mid))],
            ..MatchMulligan::default()
        };
        let view = match_mulligan_view(&mid).expect("有起手");
        assert_eq!(
            (view.decisions[0].advice, view.decisions[0].agree),
            (Some(MulliganAdvice::Mid), None)
        );
        assert_eq!(view.advice_n, 0);

        // 旧记录 / 战棋：起手为空不占行
        assert!(match_mulligan_view(&MatchMulligan::default()).is_none());
    }

    #[test]
    fn r10_personal_mulligan_filtered_baseline_and_exact_filters() {
        use super::PersonalMulliganIndex;
        use hm_contract::types::{CoinPlay, GameVM};

        let mut g1 = game(1, Some("D1"), "MAGE", "WON", vec![card("C1", None)], &[]);
        g1.format_type = Some("FT_STANDARD".into());
        g1.game_type = Some("GT_RANKED".into());
        g1.coin_play = Some(CoinPlay::Play);
        g1.mulligan.as_mut().expect("m1").coin = false;

        let mut g2 = game(
            2,
            Some("D1"),
            "MAGE",
            "LOST",
            vec![card("C1", None)],
            &["C1"],
        );
        g2.format_type = Some("FT_STANDARD".into());
        g2.game_type = Some("GT_RANKED".into());
        g2.coin_play = Some(CoinPlay::Play);
        g2.mulligan.as_mut().expect("m2").coin = false;

        let mut g3 = game(3, Some("D1"), "WARRIOR", "WON", vec![card("C1", None)], &[]);
        g3.format_type = Some("FT_STANDARD".into());
        g3.game_type = Some("GT_RANKED".into());
        g3.coin_play = Some(CoinPlay::Coin);
        g3.mulligan.as_mut().expect("m3").coin = true;

        let mut idx = PersonalMulliganIndex::default();
        idx.record(&g1, Some("D1"));
        idx.record(&g2, Some("D1"));
        idx.record(&g3, Some("D1"));

        let gm = GameVM {
            format_type: Some("FT_STANDARD".into()),
            game_type: Some("GT_RANKED".into()),
            coin_play: Some(CoinPlay::Play),
            ..GameVM::default()
        };

        // 精确筛选 MAGE + 先手：1 胜 1 负 → 基线 50%，C1 留 1 胜 1 → 留牌胜率 100%
        let exact = idx
            .for_opening_filtered(&gm, "D1", Some("MAGE"), Some(false), true, true, ["C1"])
            .expect("exact bucket");
        let (counts, scope, base_wr) = exact.get("C1").expect("C1");
        assert_eq!(scope.opponent.as_deref(), Some("MAGE"));
        assert_eq!(scope.coin, Some(false));
        assert_eq!(counts.offered, 2);
        assert_eq!(counts.kept, 1);
        assert_eq!(counts.kept_wins, 1);
        assert_eq!(*base_wr, Some(50.0));

        // 精确筛选不存在的对阵 PRIEST：不回退
        let miss = idx
            .for_opening_filtered(&gm, "D1", Some("PRIEST"), Some(false), true, true, ["C1"])
            .expect("deck exists");
        assert!(miss.is_empty(), "exact_opp=true 不应回退到全局");

        // 全局维度（全部对阵 + 全部先后手）：2 胜 1 负 → 基线 ≈ 66.7%
        let all = idx
            .for_opening_filtered(&gm, "D1", None, None, false, false, ["C1"])
            .expect("all bucket");
        let (all_c, _, all_base) = all.get("C1").expect("C1 all");
        assert_eq!(all_c.offered, 3);
        assert!((all_base.expect("base") - (200.0 / 3.0)).abs() < 1e-6);
    }
}
