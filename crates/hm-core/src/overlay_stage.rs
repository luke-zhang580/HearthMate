//! 悬浮层贴屏部件的内容：留牌贴牌舞台的逐格评分、对手手牌
//! 标记层的逐张胶囊、主播遮罩主贴片的 20 s 窗口。
//!
//! 契约形状在 `hm_contract::overlay_stage`（舞台 / 胶囊）与 `GameVM.streamer_mask_until`（遮罩），这里全量重导出
//! 前者并给出三个入口：
//!
//! | 入口 | 谁调 | 产出 |
//! | --- | --- | --- |
//! | [`crate::overlay_stage::mulligan_stage_vm`] | hm-app 帧装配（`panels.mulliganStage` 为真时；要读 `metaStats` 分片） | `OverlayVM.mulligan` |
//! | `opp_hand_markers_vm` | [`crate::overlay_vm::overlay_vm`]（`panels.oppHandMarkers` 为真时） | `OverlayVM.handMarkers` |
//! | [`crate::overlay_stage::StreamerMaskClock`] | hm-app 引擎（设置下发时记沿、出快照时算窗口） | `GameVM.streamerMaskUntil` |
//!
//! 显隐由 OverlayPanelsVM 决定，此处不重复判定；舞台矩形、扇形
//! 偏移、拥挤错排、胶囊字号）留给 `hm-ui::geometry`。
//!
//! # 主播遮罩：组帧不读时钟
//!
//! 两个起点均由宿主在事件发生时记录：本局开始使用 Tracker::game_start_wall，
//! 中途开启主播模式使用 [`crate::overlay_stage::StreamerMaskClock::observe`] 收到设置的时刻。
//! [`crate::overlay_stage::StreamerMaskClock::mask_until`] 只做比较与加法，组帧不重新读取墙钟；
//! 渲染层根据 streamerMaskUntil 与本机时间安排到期重绘。

pub use hm_contract::overlay_stage::*;

use indexmap::IndexMap;
use serde::Deserialize;
use serde_json::Value;

use crate::card_id::{card_id_lookup_keys, is_the_coin};
use crate::collate::compare_card_name;
use crate::deck_panel::{cloud_source_text, constructed_of, note_kind, MetaNoteKind};
use crate::game_turn::game_round;
use crate::tracker::mulligan::mulligan_advice_of_keep;
use hm_contract::jsfmt::{compact_count, js_number_to_string, js_round};
use hm_contract::mulligan::MulliganAdvice;
use hm_contract::presentation::UiText;
use hm_contract::types::{
    CardLiteVM, CloudConstructedVM, MetaStatEntry, MetaStatSource, MetaStatSourceEntry,
    MulliganDataSource, OppHandCardVM, OppHandOrigin,
};

/* ═════════════════════════ 留牌贴牌舞台 ═════════════════════════ */

/// 留牌舞台输入：本帧调度手牌与评分所需字段。
#[derive(Debug, Clone, Copy)]
pub struct MulliganStageInput<'a> {
    /// `deck.mulliganHand`（含幸运币，宿主按费用、卡名排过；这里再按 ZONE_POSITION 重排）
    pub hand: &'a [CardLiteVM],
    /// `AppState.metaStats` 分片（cardId → `MetaStatEntry`；无数据时 `null`）
    pub meta: &'a Value,
    /// `AppState.metaStatsSources` 分片（cardId → `MetaStatSourceEntry`；无数据时 `null`）
    pub sources: &'a Value,
    /// `AppState.metaStatsSample`：整份 meta 是内置演示样本
    pub sample: bool,
    /// `AppState.cloud` 分片原值（无数据时 `null` / `None`）：「留牌一句」的云统计来源句读其中的 `constructed`
    pub cloud: Option<&'a Value>,
    /// 同赛制、同队列、同牌表有历史起手记录。
    pub has_local: bool,
    pub personal: Option<&'a IndexMap<String, PersonalMulliganStageStat>>,
    /// 竞技场使用本局的竞技场统计，空表也不得回落至构筑数据。
    pub arena: Option<&'a IndexMap<String, ArenaMulliganStageStat>>,
    pub constructed_observations: Option<&'a IndexMap<String, ConstructedMulliganStageStat>>,
    /// 宿主已确认的取数状态，在所有卡都缺数据时显示。
    pub miss_key: Option<&'static str>,
    /// 展示来源筛选：双显 / 仅社区 / 仅个人。
    pub data_source: MulliganDataSource,
}

#[derive(Debug, Clone)]
pub struct ArenaMulliganStageStat {
    pub entry: MetaStatEntry,
    pub source: UiText,
    /// Win rate and game count for the card sample's player class and opponent scope.
    pub baseline: Option<(f64, i64)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConstructedMulliganStageStat {
    pub entry: MetaStatEntry,
    /// Win rate and game count from the same archetype scope as the card rows.
    pub baseline: Option<(f64, i64)>,
}

#[derive(Debug, Clone)]
pub struct PersonalMulliganStageStat {
    pub offered: i64,
    pub kept: i64,
    pub kept_wins: i64,
    pub kept_decided: i64,
    pub baseline_wr: Option<f64>,
    pub source: UiText,
}

/// 留牌贴牌舞台的逐格内容。候选不足 3 张时 `None`
/// （与 `panels.mulliganStage` 的门同口径；门由调用方先看）。
#[must_use]
pub fn mulligan_stage_vm(i: &MulliganStageInput<'_>) -> Option<MulliganStageVM> {
    let offer = mulligan_offer_cards(i.hand);
    if offer.is_empty() {
        return None;
    }
    // 云统计构筑摘要整帧只解一次（只有来源是云端的格子用得到）
    let constructed = i.cloud.and_then(constructed_of);
    let cards: Vec<MulliganStageCardVM> = offer
        .into_iter()
        .map(|c| stage_card(c, i, constructed.as_ref()))
        .collect();
    // 样本量写进格子：有一格有就都出头行
    let with_head = cards.iter().any(|c| c.sample.is_some());
    let miss = miss_reason(
        &cards,
        constructed.is_some(),
        i.has_local,
        i.miss_key,
        i.data_source,
    );
    Some(MulliganStageVM {
        cards,
        with_head,
        miss,
        deck: Vec::new(),
        slice: None,
        slice_key: None,
        slice_next: None,
        filters: Vec::new(),
        sample_pill: None,
    })
}

/// 生成「全卡组留牌一览」抽屉行：按当前模式同口径计算每张主牌的留牌率与胜率影响，并标记起手在手 / 已换走状态。
#[must_use]
pub fn mulligan_deck_rows(
    deck: &hm_contract::types::DeckVM,
    i: &MulliganStageInput<'_>,
) -> Vec<MulliganDeckRowVM> {
    if deck.cards.is_empty() {
        return Vec::new();
    }
    let constructed = i.cloud.and_then(constructed_of);
    let offer_ids: std::collections::HashSet<&str> = i
        .hand
        .iter()
        .filter(|c| !is_the_coin(&c.card_id))
        .map(|c| crate::card_id::strip_set_prefix(&c.card_id))
        .collect();
    let cur_hand_ids: std::collections::HashSet<&str> = deck
        .hand
        .iter()
        .flatten()
        .map(|h| h.card_id.as_str())
        .filter(|s| !s.is_empty())
        .map(crate::card_id::strip_set_prefix)
        .collect();
    let has_scoped_constructed = constructed.as_ref().is_some_and(|src| !src.aggregate)
        && i.constructed_observations.is_some();
    deck.cards
        .iter()
        .filter(|c| c.initial > 0)
        .map(|c| {
            let base = crate::card_id::strip_set_prefix(&c.card_id);
            let offered = offer_ids.contains(base);
            let now_in_hand = if deck.hand.is_some() {
                cur_hand_ids.contains(base)
            } else {
                offered
            };
            let mulliganed = offered && !now_in_hand;
            let lite = CardLiteVM {
                card_id: c.card_id.clone(),
                name: c.name.clone(),
                cost: c.cost,
                rarity: c.rarity.clone(),
                ..CardLiteVM::default()
            };
            let cell = stage_card(&lite, i, constructed.as_ref());
            let constructed_row =
                constructed
                    .as_ref()
                    .filter(|src| !src.aggregate)
                    .and_then(|_| {
                        let rows = i.constructed_observations?;
                        card_id_lookup_keys(&c.card_id)
                            .into_iter()
                            .find_map(|id| rows.get(id.as_str()))
                    });
            let show_community = i.data_source != MulliganDataSource::Personal;
            let show_personal = i.data_source != MulliganDataSource::Community;
            let (wr, baseline, drawn_wr, sample) = if !show_community {
                (None, None, None, None)
            } else {
                match i.arena {
                    Some(stats) => stats.get(&c.card_id).map_or((None, None, None, None), |r| {
                        (
                            r.entry.mull_wr,
                            r.baseline.map(|b| b.0),
                            r.entry.wr,
                            r.entry.mull_keep_n.or(r.entry.mull_wr_n).or(r.entry.wr_n),
                        )
                    }),
                    None => {
                        let fallback_meta = (!has_scoped_constructed)
                            .then(|| meta_entry(i.meta, &c.card_id))
                            .flatten();
                        let wr = constructed_row
                            .and_then(|r| r.entry.mull_wr)
                            .or_else(|| fallback_meta.as_ref().and_then(|e| e.mull_wr));
                        let base_wr = constructed_row.and_then(|r| r.baseline.map(|b| b.0));
                        let drawn_wr = constructed_row
                            .and_then(|r| r.entry.wr)
                            .or_else(|| fallback_meta.as_ref().and_then(|e| e.wr));
                        let sample = constructed_row
                            .and_then(|r| {
                                r.entry.mull_keep_n.or(r.entry.mull_wr_n).or(r.entry.wr_n)
                            })
                            .or_else(|| {
                                fallback_meta
                                    .as_ref()
                                    .and_then(|e| e.mull_keep_n.or(e.mull_wr_n).or(e.wr_n))
                            });
                        (wr, base_wr, drawn_wr, sample)
                    }
                }
            };
            let wr_impact = wr
                .zip(baseline)
                .map(|(w, b)| ((w - b) * 100.0).round() / 100.0);
            let p_row = show_personal
                .then(|| {
                    i.personal
                        .and_then(|stats| stats.get(&c.card_id))
                        .filter(|row| row.offered > 0)
                })
                .flatten();
            let personal_keep = p_row
                .map(|row| ((100.0 * row.kept as f64 / row.offered as f64) * 10.0).round() / 10.0);
            let personal_wr_impact = p_row.and_then(|row| {
                if row.kept_decided <= 0 {
                    return None;
                }
                let base = row.baseline_wr?;
                let kept_wr = 100.0 * row.kept_wins as f64 / row.kept_decided as f64;
                Some(((kept_wr - base) * 10.0).round() / 10.0)
            });
            let (keep_pct, wr_impact, personal_keep, personal_wr_impact, drawn_wr, row_sample) =
                if !show_community {
                    (
                        personal_keep.or(cell.keep_pct),
                        personal_wr_impact,
                        None,
                        None,
                        None,
                        p_row.map(|row| row.offered),
                    )
                } else {
                    (
                        cell.keep_pct,
                        wr_impact,
                        personal_keep,
                        personal_wr_impact,
                        drawn_wr,
                        sample.or_else(|| p_row.map(|row| row.offered)),
                    )
                };
            MulliganDeckRowVM {
                card_id: c.card_id.clone(),
                name: c.name.clone(),
                cost: c.cost,
                rarity: c.rarity.clone(),
                count: c.initial,
                keep_pct,
                wr_impact,
                personal_keep,
                personal_wr_impact,
                drawn_wr,
                sample: row_sample,
                tip: cell.tip,
                in_hand: now_in_hand.then_some(true),
                mulliganed: mulliganed.then_some(true),
            }
        })
        .collect()
}

/// 整排都没有留牌率时的原因（真机缺陷 #9：狂野自定义卡组对阵画面四格全是「无统计 + —」，读不出为什么）：
/// 云统计分片里没有构筑摘要 = 本局环境的云端构筑数据没取到（换环境 / 换卡组后作废重拉中、拉取失败或云统计关闭）；
/// 有摘要但这几张都不在表里 = 云端数据未收录。有一格有个人或云端留牌率就不显示整排提示。
/// 同牌表有历史、当前起手无样本时补充说明（`has_local`）。
fn miss_reason(
    cards: &[MulliganStageCardVM],
    has_constructed: bool,
    has_local: bool,
    miss_key: Option<&str>,
    data_source: MulliganDataSource,
) -> Option<UiText> {
    if cards
        .iter()
        .any(|c| c.keep_pct.is_some() || c.keep_wr.is_some() || c.personal_keep.is_some())
    {
        return None;
    }
    if data_source == MulliganDataSource::Personal {
        return Some(UiText::key(if has_local {
            "overlay.mullMissLocal"
        } else {
            "overlay.mullMissPersonal"
        }));
    }
    let reason = UiText::key(miss_key.unwrap_or(if has_constructed {
        "overlay.mullMissCards"
    } else {
        "overlay.mullMissCloud"
    }));
    Some(if has_local {
        UiText::join(vec![reason, UiText::key("overlay.mullMissLocal")], " · ")
    } else {
        reason
    })
}

/// 贴在游戏展示牌上的调度候选：去掉幸运币（后手币不在换牌区），按 ZONE_POSITION
/// （缺省记 99）、费用、卡名排；3 张或 4 张即可出，多的截到 4，不足 3 张不出。
fn mulligan_offer_cards(hand: &[CardLiteVM]) -> Vec<&CardLiteVM> {
    let mut cards: Vec<&CardLiteVM> = hand.iter().filter(|c| !is_the_coin(&c.card_id)).collect();
    cards.sort_by(|a, b| {
        a.pos
            .unwrap_or(99)
            .cmp(&b.pos.unwrap_or(99))
            .then_with(|| a.cost.cmp(&b.cost))
            .then_with(|| compare_card_name(&a.name, &b.name))
    });
    match cards.len() {
        4.. => {
            cards.truncate(4);
            cards
        }
        3 => cards,
        _ => Vec::new(),
    }
}

/// 留牌建议的一格（U-7 R4 / R5）：
///
/// - 无留牌率：格子只留卡位（`cardId` / `name` / `pos`，与游戏换牌位对齐），不带任何可显示内容——徽章、两格数值
///   都是空文案，样本量与悬停提示缺省；
/// - 有留牌率：两格数值照常（没有留牌胜率时那一格是空文案），样本量（头行）写 `mullKeepN`；
/// - 有留牌率就按 55 / 45 给色阶与建议；演示数据、云端跨原型聚合、未标可靠、无样本数、从非切片总表补回的格子
///   形状照旧：不写原因、不挂样本少标记、不置灰。
///
/// 悬停提示整段（[`cell_tip`]）：卡名 · 「留牌一句」（[`keep_title`]）。
fn stage_card(
    c: &CardLiteVM,
    i: &MulliganStageInput<'_>,
    constructed: Option<&CloudConstructedVM>,
) -> MulliganStageCardVM {
    let mut card = MulliganStageCardVM {
        card_id: c.card_id.clone(),
        name: c.name.clone(),
        pos: c.pos,
        ..MulliganStageCardVM::default()
    };
    let show_community = i.data_source != MulliganDataSource::Personal;
    let show_personal = i.data_source != MulliganDataSource::Community;
    let personal = show_personal
        .then(|| {
            i.personal
                .and_then(|stats| stats.get(&c.card_id))
                .filter(|row| row.offered > 0)
        })
        .flatten();
    let personal_tip = personal.map(|row| {
        let keep_rate = 100.0 * row.kept as f64 / row.offered as f64;
        let keep = pct_text(keep_rate);
        card.personal_keep = Some(UiText::with_vars(
            "overlay.mullPersonalValue",
            [
                ("rate", keep),
                ("n", UiText::raw(compact_count(row.offered as f64))),
            ],
        ));
        let mut lines = vec![
            row.source.clone(),
            UiText::with_vars(
                "overlay.mullPersonalCounts",
                [
                    ("kept", UiText::raw(row.kept.to_string())),
                    ("offered", UiText::raw(row.offered.to_string())),
                ],
            ),
        ];
        if row.kept_decided > 0 {
            lines.push(UiText::with_vars(
                "overlay.mullPersonalWins",
                [
                    ("wins", UiText::raw(row.kept_wins.to_string())),
                    ("games", UiText::raw(row.kept_decided.to_string())),
                ],
            ));
        }
        UiText::join(lines, "\n")
    });
    if !show_community {
        if let Some(row) = personal {
            let keep_rate = 100.0 * row.kept as f64 / row.offered as f64;
            card.keep_pct = Some(keep_rate);
            card.keep_text = pct_text(keep_rate);
            card.sample = Some(UiText::with_vars(
                "meta.sampleN",
                [("n", UiText::raw(compact_count(row.offered as f64)))],
            ));
            let mut p_impact = None;
            if row.kept_decided > 0 {
                let kept_wr = 100.0 * row.kept_wins as f64 / row.kept_decided as f64;
                card.keep_wr = Some(kept_wr);
                card.wr_text = pct_text(kept_wr);
                if let Some(base_wr) = row.baseline_wr {
                    let diff = ((kept_wr - base_wr) * 10.0).round() / 10.0;
                    p_impact = Some(diff);
                    let val = if diff == 0.0 {
                        "0.0".to_owned()
                    } else {
                        format!("{diff:+.1}")
                    };
                    card.wr_impact = Some(UiText::with_vars(
                        "overlay.mullArenaImpactValue",
                        [("value", UiText::raw(val))],
                    ));
                }
            }
            let tone = if let Some(diff) = p_impact {
                if diff >= 0.8 {
                    MulliganAdvice::Keep
                } else if diff <= -0.8 {
                    MulliganAdvice::Swap
                } else {
                    MulliganAdvice::Mid
                }
            } else {
                mulligan_advice_of_keep(keep_rate)
            };
            card.tone = Some(tone);
            card.advice = UiText::key(match tone {
                MulliganAdvice::Keep => "overlay.mullAdvKeep",
                MulliganAdvice::Swap => "overlay.mullAdvSwap",
                MulliganAdvice::Mid => "overlay.mullAdvMid",
            });
            card.personal_keep = None;
        }
        card.tip = personal_tip.map(|tip| cell_tip(c, tip));
        return card;
    }
    let constructed_row = constructed.filter(|src| !src.aggregate).and_then(|_| {
        let rows = i.constructed_observations?;
        card_id_lookup_keys(&c.card_id)
            .into_iter()
            .find_map(|id| rows.get(id.as_str()))
    });
    let has_scoped_constructed =
        constructed.is_some_and(|src| !src.aggregate) && i.constructed_observations.is_some();
    let (meta, arena_row) = match i.arena {
        Some(stats) => {
            let Some(row) = stats.get(&c.card_id) else {
                return card;
            };
            (row.entry.clone(), Some(row))
        }
        None => (
            constructed_row
                .map(|row| row.entry.clone())
                .or_else(|| {
                    (!has_scoped_constructed)
                        .then(|| meta_entry(i.meta, &c.card_id))
                        .flatten()
                })
                .unwrap_or_default(),
            None,
        ),
    };
    let constructed_row = constructed_row.filter(|_| i.arena.is_none());
    let arena_source = arena_row.map(|row| &row.source);
    if meta.mull_keep.is_none() && (constructed_row.is_none() || meta.mull_wr.is_none()) {
        card.tip = personal_tip.map(|tip| cell_tip(c, tip));
        return card;
    }
    card.keep_pct = meta.mull_keep;
    if let Some(keep) = meta.mull_keep {
        card.keep_text = pct_text(keep);
    }
    let scoped = arena_row.is_some() || constructed_row.is_some();
    let wr_label = if scoped {
        "overlay.mullArenaOpeningWr"
    } else {
        "overlay.mullWrLabel"
    };
    let weak_observation = constructed_row.is_some() && meta.mull_keep_reliable == Some(false);
    // 构筑原型的换入牌也计入在手胜率，即使这张牌没有起手出现过。
    if let Some(wr) = meta.mull_wr {
        card.keep_wr = Some(wr);
        card.wr_text = pct_text(wr);
        card.wr_label = scoped.then(|| UiText::key(wr_label));
    }
    card.sample = meta
        .mull_keep_n
        .filter(|&n| n != 0)
        .map(|n| {
            UiText::with_vars(
                if weak_observation {
                    "overlay.mullLowSample"
                } else {
                    "meta.sampleN"
                },
                [("n", UiText::raw(compact_count(n as f64)))],
            )
        })
        .or_else(|| {
            let n = meta.mull_wr.and(meta.mull_wr_n).filter(|&n| n > 0)?;
            (constructed_row.is_some() && meta.mull_keep.is_none()).then(|| {
                UiText::with_vars(
                    if meta.mull_wr_reliable == Some(false) {
                        "overlay.mullLowOpeningSample"
                    } else {
                        "overlay.mullOpeningSample"
                    },
                    [("n", UiText::raw(compact_count(n as f64)))],
                )
            })
        });
    let note = arena_source
        .cloned()
        .or_else(|| {
            constructed_row.and_then(|row| {
                constructed.map(|src| {
                    cloud_source_text(
                        src,
                        row.entry.mull_keep_sliced.or(row.entry.mull_wr_sliced) == Some(true),
                    )
                })
            })
        })
        .or_else(|| {
            let unsliced = meta.mull_keep_sliced == Some(false)
                || (meta.mull_wr.is_some() && meta.mull_wr_sliced == Some(false));
            note_kind(
                keep_source_of(i.sources, &c.card_id),
                unsliced.then_some(false),
                i.sample,
                constructed.is_some(),
            )
            .and_then(|kind| match kind {
                MetaNoteKind::Sample => Some(UiText::key("meta.sampleTag")),
                MetaNoteKind::Cloud => constructed.map(|src| cloud_source_text(src, true)),
                MetaNoteKind::CloudUnsliced => constructed.map(|src| cloud_source_text(src, false)),
            })
        });
    let mut tip = keep_title(&meta, note, wr_label);
    let baseline = arena_row
        .and_then(|row| row.baseline)
        .or_else(|| constructed_row.and_then(|row| row.baseline));
    let mut impact_pp: Option<f64> = None;
    if let Some((wr, (baseline_wr, baseline_n))) = meta.mull_wr.zip(baseline) {
        let precision = if arena_row.is_some() { 1 } else { 2 };
        let scale = 10f64.powi(precision as i32);
        let impact = ((wr - baseline_wr) * scale).round() / scale;
        impact_pp = Some(impact);
        let value = if impact == 0.0 {
            format!("{:.precision$}", 0.0)
        } else {
            format!("{impact:+.precision$}")
        };
        card.wr_impact_label =
            constructed_row.map(|_| UiText::key("overlay.mullConstructedImpactLabel"));
        card.wr_impact = Some(UiText::with_vars(
            "overlay.mullArenaImpactValue",
            [("value", UiText::raw(value))],
        ));
        tip = UiText::join(
            vec![
                tip,
                UiText::with_vars(
                    if arena_row.is_some() {
                        "overlay.mullArenaBaseline"
                    } else {
                        "overlay.mullConstructedBaseline"
                    },
                    [
                        ("wr", pct_text(baseline_wr)),
                        ("n", UiText::raw(baseline_n.to_string())),
                    ],
                ),
            ],
            "\n",
        );
    }
    if let Some(personal_tip) = personal_tip {
        tip = UiText::join(vec![tip, personal_tip], "\n\n");
    }
    card.tip = Some(cell_tip(c, tip));
    let reliable_for_advice = !scoped
        || meta.mull_keep_reliable == Some(true)
        || (impact_pp.is_some() && meta.mull_wr_reliable == Some(true));
    if !reliable_for_advice {
        return card;
    }
    // 优先按胜率影响（wr_impact，±0.8 百分点阈值）给留/换建议，缺失时回落到留牌率（55/45）
    let tone = if let Some(impact) = impact_pp {
        if impact >= 0.8 {
            MulliganAdvice::Keep
        } else if impact <= -0.8 {
            MulliganAdvice::Swap
        } else {
            MulliganAdvice::Mid
        }
    } else if let Some(keep) = meta.mull_keep {
        mulligan_advice_of_keep(keep)
    } else {
        return card;
    };
    card.tone = Some(tone);
    card.advice = UiText::key(match tone {
        MulliganAdvice::Keep => "overlay.mullAdvKeep",
        MulliganAdvice::Swap => "overlay.mullAdvSwap",
        MulliganAdvice::Mid => "overlay.mullAdvMid",
    });
    card
}

/// 按 card_id_lookup_keys 顺序取 metaStats 中第一个存在的条目。
fn meta_entry(meta: &Value, card_id: &str) -> Option<MetaStatEntry> {
    let map = meta.as_object()?;
    let hit = card_id_lookup_keys(card_id)
        .into_iter()
        .find_map(|key| map.get(key.as_str()))?;
    MetaStatEntry::deserialize(hit).ok()
}

/// 按卡牌查询键顺序取第一个来源条目的 mullKeep 来源。
fn keep_source_of(sources: &Value, card_id: &str) -> Option<MetaStatSource> {
    let map = sources.as_object()?;
    card_id_lookup_keys(card_id)
        .into_iter()
        .find_map(|key| map.get(key.as_str()).filter(|v| v.is_object()))
        .and_then(|v| MetaStatSourceEntry::deserialize(v).ok())
        .and_then(|s| s.mull_keep)
}

/// 悬停提示将卡名（为空时用 cardId）与留牌一句以“ · ”连接；两者都无身份文本时只给留牌一句。
fn cell_tip(c: &CardLiteVM, keep_line: UiText) -> UiText {
    let label = if c.name.is_empty() {
        c.card_id.as_str()
    } else {
        c.name.as_str()
    };
    if label.is_empty() {
        keep_line
    } else {
        UiText::join(vec![UiText::raw(label), keep_line], " · ")
    }
}

/// 悬停提示的留牌一句（U-7 R4 / R5）：
///
/// - 正文：「留牌率 x%」，有留牌胜率时以 ` · ` 接「留牌胜率 y%」（标签与格内同一组键，缺的那项不写），数值走
///   `overlayMetaNum`；
/// - 来源注记（`metaSampleSuffix(keepSource, { sliced })`）：换行接示例数据或云统计来源句；这一行同时写留牌率与留牌
///   胜率，两项有一项是从非切片总表补回的就不按切片标，分支与卡组面板胜率行同一份
///   （[`crate::deck_panel::note_kind`] / [`crate::deck_panel::cloud_source_text`]）；
/// - 有样本数（非 0）时再接 ` · ` + `meta.sampleN`（原值，不压缩——格子头行那一份才压缩）；
/// - 留牌胜率有样本数（非 0）时换行接「留牌胜率 · 样本 N」。不写样本少一类的后缀。
fn keep_title(meta: &MetaStatEntry, note: Option<UiText>, wr_label: &str) -> UiText {
    let stat = |label: &str, v: f64| {
        UiText::join(
            vec![
                UiText::key(label),
                UiText::raw(format!(" {}%", meta_num(v))),
            ],
            "",
        )
    };
    let mut stats: Vec<_> = meta
        .mull_keep
        .map(|keep| stat("overlay.mullKeepLabel", keep))
        .into_iter()
        .collect();
    stats.extend(meta.mull_wr.map(|wr| stat(wr_label, wr)));
    let line = UiText::join(stats, " · ");
    let sample_n = meta.mull_keep_n.filter(|&n| n != 0);
    let wr_sample_n = meta.mull_wr.and(meta.mull_wr_n).filter(|&n| n != 0);
    if note.is_none() && sample_n.is_none() && wr_sample_n.is_none() {
        return line;
    }
    let sample_text =
        |n: i64| UiText::with_vars("meta.sampleN", [("n", UiText::raw(n.to_string()))]);
    let mut parts = vec![line];
    if let Some(note) = note {
        parts.push(UiText::raw("\n"));
        parts.push(note);
    }
    if let Some(n) = sample_n {
        parts.push(UiText::raw(" · "));
        parts.push(sample_text(n));
    }
    if let Some(n) = wr_sample_n {
        parts.push(UiText::raw("\n"));
        parts.push(UiText::key(wr_label));
        parts.push(UiText::raw(" · "));
        parts.push(sample_text(n));
    }
    UiText::join(parts, "")
}

/// 百分数格：格式化数值后追加百分号。
fn pct_text(v: f64) -> UiText {
    UiText::raw(format!("{}%", meta_num(v)))
}

/// 数值展示：整数原样，否则四舍五入到一位小数。
fn meta_num(n: f64) -> String {
    if n.fract() == 0.0 {
        js_number_to_string(n)
    } else {
        js_number_to_string(js_round(n * 10.0) / 10.0)
    }
}

/* ═════════════════════════ 对手手牌标记层 ═════════════════════════ */

/// 拥挤口径：≥7 张时相邻两张牌只隔约 4vh，带卡名或角标的胶囊会把邻居整枚盖住。
const MARKER_COMPACT_AT: usize = 7;

/// 卡名宽度预算以半字计：全宽字占 1，其余占 0.5，总预算为 4。
const MARKER_NAME_BUDGET_HALVES: u32 = 8;

/// 对手手牌标记胶囊的内容，不含几何；调用方先判显隐。
/// 主播模式下张数少也用拥挤态：直播画面上每枚只留入手回合与宝石 / 来源，卡名、预备、增益进悬停提示。
pub(crate) fn opp_hand_markers_vm(hand: &[OppHandCardVM], streamer_mode: bool) -> OppHandMarkersVM {
    let compact = streamer_mode || hand.len() >= MARKER_COMPACT_AT;
    OppHandMarkersVM {
        compact,
        chips: hand
            .iter()
            .map(|c| marker_chip(c, compact, streamer_mode))
            .collect(),
    }
}

/// 一枚胶囊。拥挤态：已知牌只留回合与宝石，未知牌只留回合与来源；
/// 卡名、预备、增益与已知牌的来源角标都进悬停提示。
///
/// 身份已知（`known`：cardId 与卡名都有）与久持（`aged`）读 tracker 组装手牌时已算好的两个字段
/// （[`crate::game_view::decorate_opp_hand`]），不按原始字段再算一遍。
fn marker_chip(c: &OppHandCardVM, compact: bool, streamer_mode: bool) -> OppHandMarkerChipVM {
    let known = c.known == Some(true);
    OppHandMarkerChipVM {
        turn: marker_turn(c),
        badge: marker_badge(c).filter(|_| !(compact && known)),
        prepared: (c.prepared == Some(true) && !compact).then_some(true),
        prepare_discount: c
            .prepare_discount
            .filter(|&d| d > 0 && c.prepared == Some(true) && !compact),
        health_payment: c.health_payment,
        temporary: c.temporary,
        cost: c.visible_cost(),
        name: if known && !streamer_mode && (c.coin == Some(true) || c.opening_coin == Some(true)) {
            c.name.clone()
        } else {
            c.name
                .as_deref()
                .filter(|_| known && !compact)
                .map(marker_name)
        },
        buffs: c
            .buffs
            .as_ref()
            .filter(|b| !b.is_empty() && !compact)
            .map(|b| i64::try_from(b.len()).unwrap_or(i64::MAX)),
        aged: c.aged.filter(|aged| *aged),
        round: marker_round(c),
        sequence_info: c
            .sequence_info
            .as_deref()
            .filter(|s| !s.is_empty() && !compact)
            .map(str::to_owned),
        immolate_turns: c.immolate_turns,
    }
}

/// 入手游戏回合，与 [`marker_turn`] 同一判定；调度期省略，供详情键值行使用。
fn marker_round(c: &OppHandCardVM) -> Option<i64> {
    (c.origin != OppHandOrigin::Start && c.opening_coin != Some(true) && c.turn > 0)
        .then(|| game_round(c.turn))
}

/// 来源角标：偷取优先于锻造、礼品与生成。
fn marker_badge(c: &OppHandCardVM) -> Option<OppHandMarkerBadge> {
    if c.stolen == Some(true) {
        Some(OppHandMarkerBadge::Stolen)
    } else if c.forged == Some(true) {
        Some(OppHandMarkerBadge::Forged)
    } else if c.gift == Some(true) {
        Some(OppHandMarkerBadge::Gift)
    } else if c.source_kind == hm_contract::opp_panel::OppHandSource::Recovered {
        Some(OppHandMarkerBadge::Recovered)
    } else if c.dredged == Some(true) {
        Some(OppHandMarkerBadge::Dredged)
    } else if c.origin == OppHandOrigin::Created && c.opening_coin != Some(true) {
        Some(OppHandMarkerBadge::Created)
    } else {
        None
    }
}

/// 左端入手回合：起手与回合标签还没落的牌（`turn <= 0`）归调度期，写「回合 0」是假精度；
/// 其余写游戏回合（TURN 是半回合，过 [`game_round`]）。后手幸运币不写回合（空文案）：胶囊只留卡名，来源在悬停提示里。
fn marker_turn(c: &OppHandCardVM) -> UiText {
    if c.opening_coin == Some(true) {
        return UiText::default();
    }
    match marker_round(c) {
        None => UiText::key("overlay.oppHandMarkMull"),
        Some(round) => UiText::with_vars(
            "overlay.oppHandMarkTurn",
            [("n", UiText::raw(round.to_string()))],
        ),
    }
}

/// 胶囊上的卡名缩写：按全宽字记 1、其余记 0.5 的宽度预算裁剪（中文四字、英文八字符
/// 各自正好用满），裁过补省略号；至少留一个字。
fn marker_name(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut used = 0_u32;
    let mut cut = 0_usize;
    for &ch in &chars {
        let w = if marker_wide(ch) { 2 } else { 1 };
        if used + w > MARKER_NAME_BUDGET_HALVES {
            break;
        }
        used += w;
        cut += 1;
    }
    if cut >= chars.len() {
        return name.to_owned();
    }
    let mut out: String = chars[..cut.max(1)].iter().collect();
    out.push('…');
    out
}

/// 全宽区间：谚文字母、CJK 表意文字与假名、谚文音节、兼容表意文字、竖排与全角标点。
/// BMP 外字符按 UTF-16 代理码元计半宽，保留既定码元匹配口径。
fn marker_wide(ch: char) -> bool {
    matches!(
        ch,
        '\u{1100}'..='\u{115F}'
            | '\u{2E80}'..='\u{A4CF}'
            | '\u{AC00}'..='\u{D7A3}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{FE30}'..='\u{FE4F}'
            | '\u{FF00}'..='\u{FF60}'
            | '\u{FFE0}'..='\u{FFE6}'
    )
}

/* ═════════════════════════ 主播遮罩窗口 ═════════════════════════ */

/// 默认档遮罩显示时长：对局开始起约 20 秒，覆盖 VS 加载画面。
const STREAMER_MASK_SHOW_MS: i64 = 20_000;

/// 主播遮罩主贴片的窗口起点。
///
/// 起点的四种状态迁移：
///
/// - `set`（对局开始）：起点取本局开始的墙钟，由引擎在 `CREATE_GAME` 时记（`Tracker::game_start_wall`），不在这里存；
/// - `reset`（对局中途把主播模式由关切开）：[`Self::observe`] 在设置下发时记下那一刻；
/// - `clear`（离局）：[`Self::mask_until`] 局外恒 `None`；
/// - keep：其余情形不动；首次下发不算中途开启，关闭开关也不清除起点。
///
/// 两个起点取较晚的那个：中途打开早于本局开始（上一局或局外打开的）时自然让位给本局开始。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StreamerMaskClock {
    /// 上次下发的开关值；`None` = 还没下发过
    last_on: Option<bool>,
    /// 最近一次由关切开的时刻（epoch ms）
    switched_on_at: Option<i64>,
}

impl StreamerMaskClock {
    /// 设置下发时调（引擎的 `apply_settings`）：开关由关切开才读一次时钟。
    pub fn observe(&mut self, streamer_mode: bool, now: impl FnOnce() -> i64) {
        if streamer_mode && self.last_on == Some(false) {
            self.switched_on_at = Some(now());
        }
        self.last_on = Some(streamer_mode);
    }

    /// `GameVM.streamerMaskUntil`：主播模式开着且对局中才给；起点取本局开始（`game_start_wall`，0 = 未知）与
    /// 最近一次中途打开两者较晚的那个，加 20 秒。纯比较，不读时钟。
    #[must_use]
    pub fn mask_until(
        &self,
        in_game: bool,
        streamer_mode: bool,
        game_start_wall: i64,
    ) -> Option<i64> {
        if !in_game || !streamer_mode {
            return None;
        }
        let game_start = (game_start_wall > 0).then_some(game_start_wall);
        let start = game_start.into_iter().chain(self.switched_on_at).max()?;
        Some(start.saturating_add(STREAMER_MASK_SHOW_MS))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_contract::types::{CardBuffVM, PossibleCardVM};
    use serde_json::json;

    /* ───────── 调度候选排序与截断 ───────── */

    fn lite(card_id: &str, name: &str, cost: i64, pos: Option<i64>) -> CardLiteVM {
        CardLiteVM {
            card_id: card_id.to_string(),
            name: name.to_string(),
            cost,
            pos,
            ..CardLiteVM::default()
        }
    }

    fn ids(cards: &[&CardLiteVM]) -> Vec<String> {
        cards.iter().map(|c| c.card_id.clone()).collect()
    }

    #[test]
    fn offer_drops_coin_sorts_by_pos_and_clamps_to_four() {
        let hand = [
            lite("GAME_005", "幸运币", 0, None),
            lite("A1", "甲", 1, Some(2)),
            lite("B2", "乙", 2, Some(1)),
            lite("C3", "丙", 3, Some(3)),
        ];
        assert_eq!(ids(&mulligan_offer_cards(&hand)), ["B2", "A1", "C3"]);
        // 没有 pos 时按费用排
        let by_cost = [
            lite("C3", "丙", 3, None),
            lite("A1", "甲", 1, None),
            lite("B2", "乙", 2, None),
        ];
        assert_eq!(ids(&mulligan_offer_cards(&by_cost)), ["A1", "B2", "C3"]);
        // 4 张原样、5 张截到 4、去币后不足 3 张不出
        let four = [
            lite("A1", "甲", 1, None),
            lite("B2", "乙", 2, None),
            lite("C3", "丙", 3, None),
            lite("D4", "丁", 4, None),
        ];
        assert_eq!(mulligan_offer_cards(&four).len(), 4);
        let mut five = four.to_vec();
        five.push(lite("E5", "戊", 0, Some(1)));
        assert_eq!(ids(&mulligan_offer_cards(&five)), ["E5", "A1", "B2", "C3"]);
        let short = [
            lite("GAME_005", "幸运币", 0, None),
            lite("A1", "甲", 1, None),
            lite("B2", "乙", 2, None),
        ];
        assert!(mulligan_offer_cards(&short).is_empty());
    }

    /* ───────── 逐格评分（`mulliganAdvice` 的各分支） ───────── */

    fn three() -> Vec<CardLiteVM> {
        vec![
            lite("A1", "甲", 1, Some(1)),
            lite("B2", "乙", 2, Some(2)),
            lite("C3", "丙", 3, Some(3)),
        ]
    }

    fn stage(meta: &Value, sources: &Value, sample: bool) -> MulliganStageVM {
        mulligan_stage_vm(&MulliganStageInput {
            hand: &three(),
            meta,
            sources,
            sample,
            cloud: None,
            has_local: false,
            personal: None,
            arena: None,
            constructed_observations: None,
            miss_key: None,
            data_source: MulliganDataSource::Both,
        })
        .expect("三张候选应出舞台")
    }

    fn reliable(keep: f64) -> Value {
        json!({ "mullKeep": keep, "mullKeepN": 80, "mullKeepReliable": true })
    }

    /// `overlayCounters`：mullKeepTone 55 → high、45 → low、50 → mid；徽章给建议、keep 的格子带推荐色阶。
    #[test]
    fn cells_follow_the_55_45_tone() {
        let meta = json!({ "A1": reliable(55.0), "B2": reliable(45.0), "C3": reliable(50.0) });
        let vm = stage(&meta, &Value::Null, false);
        let tones: Vec<Option<MulliganAdvice>> = vm.cards.iter().map(|c| c.tone).collect();
        assert_eq!(
            tones,
            [
                Some(MulliganAdvice::Keep),
                Some(MulliganAdvice::Swap),
                Some(MulliganAdvice::Mid)
            ]
        );
        let advice: Vec<Option<&str>> = vm.cards.iter().map(|c| c.advice.key.as_deref()).collect();
        assert_eq!(
            advice,
            [
                Some("overlay.mullAdvKeep"),
                Some("overlay.mullAdvSwap"),
                Some("overlay.mullAdvMid")
            ]
        );
        assert_eq!(vm.cards[0].keep_text, UiText::raw("55%"));
        assert_eq!(vm.cards[0].keep_pct, Some(55.0));
        // 没有留牌胜率：那一格是空文案，不写占位
        assert_eq!(vm.cards[0].wr_text, UiText::default());
        assert_eq!(vm.cards[0].keep_wr, None);
    }

    /// 有胜率影响（wr_impact）时优先以 ±0.8 百分点判定 Keep / Swap / Mid，而非仅看留牌率 55/45。
    #[test]
    fn r7_04_wr_impact_drives_mulligan_advice_before_keep_pct() {
        let mut arena = IndexMap::new();
        arena.insert(
            "A1".to_owned(),
            ArenaMulliganStageStat {
                entry: MetaStatEntry {
                    mull_keep: Some(48.0), // 留牌率不高但胜率影响 +1.5 pp → Keep
                    mull_keep_n: Some(500),
                    mull_keep_reliable: Some(true),
                    mull_wr: Some(53.5),
                    mull_wr_n: Some(300),
                    ..Default::default()
                },
                source: UiText::raw("Firestone"),
                baseline: Some((52.0, 2000)),
            },
        );
        arena.insert(
            "B2".to_owned(),
            ArenaMulliganStageStat {
                entry: MetaStatEntry {
                    mull_keep: Some(62.0), // 留牌率偏高但胜率影响 -1.2 pp → Swap
                    mull_keep_n: Some(500),
                    mull_keep_reliable: Some(true),
                    mull_wr: Some(50.8),
                    mull_wr_n: Some(300),
                    ..Default::default()
                },
                source: UiText::raw("Firestone"),
                baseline: Some((52.0, 2000)),
            },
        );
        arena.insert(
            "C3".to_owned(),
            ArenaMulliganStageStat {
                entry: MetaStatEntry {
                    mull_keep: Some(70.0), // 胜率影响 +0.3 pp（在 ±0.8 内）→ Mid
                    mull_keep_n: Some(500),
                    mull_keep_reliable: Some(true),
                    mull_wr: Some(52.3),
                    mull_wr_n: Some(300),
                    ..Default::default()
                },
                source: UiText::raw("Firestone"),
                baseline: Some((52.0, 2000)),
            },
        );
        let vm = mulligan_stage_vm(&MulliganStageInput {
            hand: &three(),
            meta: &Value::Null,
            sources: &Value::Null,
            sample: false,
            cloud: None,
            has_local: false,
            personal: None,
            arena: Some(&arena),
            constructed_observations: None,
            miss_key: None,
            data_source: MulliganDataSource::Both,
        })
        .expect("三张候选应出舞台");
        let tones: Vec<Option<MulliganAdvice>> = vm.cards.iter().map(|c| c.tone).collect();
        assert_eq!(
            tones,
            [
                Some(MulliganAdvice::Keep),
                Some(MulliganAdvice::Swap),
                Some(MulliganAdvice::Mid),
            ]
        );
    }

    /// 样本不可靠（演示 / 非切片补回 / 未标可靠或无样本数 / 云端来源）的格子形状照旧：建议徽章与色阶照常，
    /// 不写原因、不挂样本少标记，数值与样本量照常。
    #[test]
    fn unreliable_cells_show_numbers_without_markers() {
        let one = |entry: Value, sources: Value, sample: bool| {
            let meta = json!({ "A1": entry });
            stage(&meta, &sources, sample).cards[0].clone()
        };
        let same_shape = |c: &MulliganStageCardVM| {
            assert_eq!(c.tone, Some(MulliganAdvice::Keep), "色阶照常：{c:?}");
            assert_eq!(
                c.advice,
                UiText::key("overlay.mullAdvKeep"),
                "建议照常：{c:?}"
            );
            assert_eq!(c.keep_text, UiText::raw("60%"), "数值照常：{c:?}");
        };
        let demo = one(reliable(60.0), Value::Null, true);
        same_shape(&demo);
        assert_eq!(
            demo.sample,
            Some(UiText::with_vars(
                "meta.sampleN",
                [("n", UiText::raw("80"))]
            )),
            "样本量照常写进头行"
        );

        let mut sliced = reliable(60.0);
        sliced["mullKeepSliced"] = json!(false);
        same_shape(&one(sliced, Value::Null, false));

        let mut unreliable = reliable(60.0);
        unreliable["mullKeepReliable"] = json!(false);
        same_shape(&one(unreliable, Value::Null, false));
        same_shape(&one(
            json!({ "mullKeep": 60.0, "mullKeepReliable": true }),
            Value::Null,
            false,
        ));
        let cloud = json!({ "A1": { "mullKeep": "cloud" } });
        same_shape(&one(reliable(60.0), cloud, false));

        // 留牌胜率样本不足也只是照常显示
        let wr_thin = json!({ "A1": {
            "mullKeep": 60.0, "mullKeepN": 80, "mullKeepReliable": true,
            "mullWr": 48.0, "mullWrN": 3, "mullWrReliable": false,
        }});
        let c = stage(&wr_thin, &Value::Null, false).cards[0].clone();
        assert_eq!((c.keep_wr, c.wr_text), (Some(48.0), UiText::raw("48%")));
    }

    /// 无留牌数据的格子只留卡位：徽章与两格数值都是空文案，样本量与悬停提示缺省（即便有 mullKeepN / mullWr）；
    /// 头行只看有留牌率的格子的样本量。
    #[test]
    fn cells_without_keep_data_stay_blank() {
        let meta = json!({
            "A1": { "mullKeepN": 12_345, "mullWr": 50.0 },
            "B2": { "mullKeep": 52.25, "mullWr": 61.04, "mullKeepN": 0, "mullKeepReliable": true },
        });
        let vm = stage(&meta, &Value::Null, false);
        assert!(!vm.with_head, "没有留牌率的格子不贡献头行");
        let a = &vm.cards[0];
        assert_eq!(
            (a.card_id.as_str(), a.name.as_str(), a.pos),
            ("A1", "甲", Some(1)),
            "卡位照旧，与游戏换牌位对齐"
        );
        assert!(a.tone.is_none());
        assert_eq!((a.keep_pct, a.keep_wr), (None, None));
        assert_eq!(
            (&a.advice, &a.keep_text, &a.wr_text),
            (&UiText::default(), &UiText::default(), &UiText::default())
        );
        assert_eq!((&a.sample, &a.tip), (&None, &None));
        // 样本数 0 不算有样本量；数值一位小数
        let b = &vm.cards[1];
        assert_eq!(b.sample, None);
        assert_eq!(b.keep_text, UiText::raw("52.3%"));
        assert_eq!(b.wr_text, UiText::raw("61%"));
        assert_eq!(b.tone, Some(MulliganAdvice::Mid));
        assert_eq!(b.advice, UiText::key("overlay.mullAdvMid"));
        // 第三格无任何数据
        assert_eq!((&vm.cards[2].sample, &vm.cards[2].tip), (&None, &None));
        // 有留牌率的格子带样本量：出头行
        let headed = stage(
            &json!({ "A1": { "mullKeepN": 999 }, "B2": reliable(52.0) }),
            &Value::Null,
            false,
        );
        assert!(headed.with_head);
        assert_eq!(headed.cards[0].sample, None);
        assert!(headed.cards[1].sample.is_some());
        // 整份没有样本量：不出头行
        let bare = stage(&json!({ "A1": { "mullKeep": 60.0 } }), &Value::Null, false);
        assert!(!bare.with_head);
        // 线上形状：空文案是空对象，缺省字段不写出
        let wire = serde_json::to_value(a).expect("序列化");
        assert_eq!(
            wire,
            json!({
                "cardId": "A1", "name": "甲", "pos": 1,
                "advice": {}, "keepText": {}, "wrText": {},
            })
        );
    }

    /// 真机缺陷 #9：整排没有留牌率时写明原因——没有构筑摘要 = 云端数据未取得；有摘要 = 未收录这几张；
    /// 有一格有留牌率就不给。四格本身是空白卡位，收起与否归渲染层。
    #[test]
    fn wp18_whole_row_without_keep_names_the_reason() {
        let empty = stage(&Value::Null, &Value::Null, false);
        assert_eq!(empty.miss, Some(UiText::key("overlay.mullMissCloud")));
        let blank = empty
            .cards
            .iter()
            .all(|c| c.keep_pct.is_none() && c.advice == UiText::default() && c.tip.is_none());
        assert!(blank);
        let cloud = json!({ "constructed": {
            "source": "Firestone", "format": "wild", "rank": "legend", "time": "last-patch",
            "aggregate": true,
        }});
        let hand = three();
        let uncovered_with = |has_local: bool| {
            mulligan_stage_vm(&MulliganStageInput {
                hand: &hand,
                meta: &json!({ "ZZZ_999": { "mullKeep": 50.0 } }),
                sources: &Value::Null,
                sample: false,
                cloud: Some(&cloud),
                has_local,
                personal: None,
                arena: None,
                constructed_observations: None,
                miss_key: None,
                data_source: MulliganDataSource::Both,
            })
            .expect("三张候选应出舞台")
        };
        assert_eq!(
            uncovered_with(false).miss,
            Some(UiText::key("overlay.mullMissCards"))
        );
        // 战绩页有这套卡组的本机留牌统计 → 原因后面接一句去那里看
        assert_eq!(
            uncovered_with(true).miss,
            Some(UiText::join(
                vec![
                    UiText::key("overlay.mullMissCards"),
                    UiText::key("overlay.mullMissLocal"),
                ],
                " · "
            ))
        );
        let one = stage(&json!({ "B2": { "mullKeep": 52.0 } }), &Value::Null, false);
        assert_eq!(one.miss, None, "有一格有留牌率就不给整排原因");
        assert_eq!(
            miss_reason(&one.cards, false, true, None, MulliganDataSource::Both),
            None,
            "有一格有留牌率时本机提示也不出"
        );
        // 序列化：缺省时不出键（热帧与旧夹具不变）
        let v = serde_json::to_value(&one).expect("序列化");
        assert!(v.get("miss").is_none(), "{v}");
    }

    /// `metaOf` / `metaSourceOf` 的多键回查：CORE_ / 去前缀的键都能命中；来源取第一个有值的条目。
    #[test]
    fn meta_lookup_uses_card_id_lookup_keys() {
        let meta = json!({ "CORE_A1": reliable(58.0) });
        assert_eq!(
            meta_entry(&meta, "A1").and_then(|m| m.mull_keep),
            Some(58.0)
        );
        let meta = json!({ "A1": reliable(42.0) });
        assert_eq!(
            meta_entry(&meta, "CORE_A1").and_then(|m| m.mull_keep),
            Some(42.0)
        );
        assert_eq!(meta_entry(&Value::Null, "A1"), None);
        let sources = json!({ "CORE_A1": null, "A1": { "mullKeep": "cloud" } });
        assert_eq!(
            keep_source_of(&sources, "CORE_A1"),
            Some(MetaStatSource::Cloud)
        );
        assert_eq!(
            keep_source_of(&json!({ "A1": { "wr": "cloud" } }), "A1"),
            None
        );
        assert_eq!(keep_source_of(&Value::Null, "A1"), None);
    }

    /// `overlayMetaNum` / `compactCount` / `toFixed(1)` 的口径（JS 平局朝绝对值大的一侧）。
    #[test]
    fn number_formats_match_ts() {
        assert_eq!(meta_num(55.0), "55");
        assert_eq!(meta_num(52.25), "52.3");
        assert_eq!(meta_num(61.04), "61");
        assert_eq!(meta_num(0.05), "0.1");
        // `Math.round(-0.4)` 是 `-0`，`String(-0)` 仍写 `0`
        assert_eq!(meta_num(-0.04), "0");
        assert_eq!(meta_num(-0.25), "-0.2");
        assert_eq!(compact_count(999.0), "999");
        assert_eq!(compact_count(1000.0), "1k");
        assert_eq!(compact_count(1250.0), "1.3k");
        assert_eq!(compact_count(12_345.0), "12.3k");
        assert_eq!(compact_count(1_500_000.0), "1.5M");
        assert_eq!(compact_count(2_000_000.0), "2M");
        // `toFixed(1)` 恰好一半取大（逐值用例在 hm-contract `jsfmt::tests`）：2250 → 2.25 → 2.3k（Rust `{:.1}` 会写 2.2k）
        assert_eq!(compact_count(2_250.0), "2.3k");
    }

    /* ───────── 胶囊（平移 `overlayOppHandMarkersDom` / `overlayOppHandDenseDom` / `overlayCounters`） ───────── */

    fn opp_card(turn: i64, origin: OppHandOrigin) -> OppHandCardVM {
        OppHandCardVM {
            turn,
            origin,
            ..OppHandCardVM::default()
        }
    }

    fn known(mut c: OppHandCardVM, id: &str, name: &str, cost: i64) -> OppHandCardVM {
        c.card_id = Some(id.to_string());
        c.name = Some(name.to_string());
        c.cost = Some(cost);
        c
    }

    /// 胶囊读的是 tracker 组装手牌时算好的 `known` / `aged`：用例里手写的牌先过同一份
    /// `game_view::decorate_opp_hand`，再进标记层。
    fn markers(hand: &[OppHandCardVM], streamer_mode: bool) -> OppHandMarkersVM {
        let mut hand = hand.to_vec();
        crate::game_view::decorate_opp_hand(&mut hand);
        opp_hand_markers_vm(&hand, streamer_mode)
    }

    fn turn_text(n: &str) -> UiText {
        UiText::with_vars("overlay.oppHandMarkTurn", [("n", UiText::raw(n))])
    }

    /// 「oppHandMarkerTurn / oppHandMarkerName：调度期口径与卡名宽度预算」逐条平移。
    #[test]
    fn marker_turn_and_name_budget() {
        let mull = UiText::key("overlay.oppHandMarkMull");
        assert_eq!(marker_turn(&opp_card(0, OppHandOrigin::Start)), mull);
        assert_eq!(marker_turn(&opp_card(0, OppHandOrigin::Created)), mull);
        // 起手牌即使 turn 落了也不写回合
        assert_eq!(marker_turn(&opp_card(4, OppHandOrigin::Start)), mull);
        // TURN tag 是半回合：5 → 第 3 回合
        assert_eq!(
            marker_turn(&opp_card(5, OppHandOrigin::Drawn)),
            turn_text("3")
        );

        assert_eq!(marker_name("火球术"), "火球术");
        assert_eq!(marker_name("炉石传说"), "炉石传说");
        assert_eq!(marker_name("Fireball"), "Fireball");
        assert_eq!(marker_name("暴风城勇士"), "暴风城勇…");
        assert_eq!(marker_name("Twisting Nether"), "Twisting…");
        // 混排：两个汉字（2）+ 四个字母（2）正好用满
        assert_eq!(marker_name("火球Bolt"), "火球Bolt");
        assert_eq!(marker_name("火球Bolts"), "火球Bolt…");
    }

    /// 后手幸运币的胶囊：不出回合标签（空文案）、不出入手回合与「生成」角标，身份已知照常给宝石与卡名。
    #[test]
    fn opening_coin_chip_has_no_turn_label() {
        let mut coin = known(opp_card(3, OppHandOrigin::Created), "GAME_005", "幸运币", 0);
        coin.opening_coin = Some(true);
        assert_eq!(marker_turn(&coin), UiText::default());
        let vm = markers(&[coin.clone(), opp_card(5, OppHandOrigin::Drawn)], false);
        let chip = &vm.chips[0];
        assert_eq!(chip.turn, UiText::default());
        assert_eq!(
            serde_json::to_value(&chip.turn).expect("胶囊文案"),
            serde_json::json!({}),
            "线上是空对象，界面渲染成空串"
        );
        assert_eq!((chip.round, chip.badge), (None, None));
        assert_eq!((chip.cost, chip.name.as_deref()), (Some(0), Some("幸运币")));
        assert_eq!(vm.chips[1].turn, turn_text("3"), "其余胶囊照常写回合");
        // 同一张币在调度期（回合标签未落）也一样
        coin.turn = 0;
        assert_eq!(marker_turn(&coin), UiText::default());
    }

    /// 仅回合型入手标签提供 round，数值与胶囊左侧回合文案一致。
    #[test]
    fn marker_round_matches_the_chip_turn() {
        assert_eq!(marker_round(&opp_card(0, OppHandOrigin::Created)), None);
        assert_eq!(marker_round(&opp_card(4, OppHandOrigin::Start)), None);
        assert_eq!(marker_round(&opp_card(5, OppHandOrigin::Drawn)), Some(3));
        assert_eq!(marker_round(&opp_card(2, OppHandOrigin::Created)), Some(1));
        let vm = opp_hand_markers_vm(
            &[
                opp_card(0, OppHandOrigin::Start),
                opp_card(5, OppHandOrigin::Drawn),
            ],
            false,
        );
        let rounds: Vec<Option<i64>> = vm.chips.iter().map(|c| c.round).collect();
        assert_eq!(rounds, [None, Some(3)]);
        assert_eq!(
            vm.chips[1].turn,
            turn_text("3"),
            "胶囊文字与 round 同一个数"
        );
    }

    /// 悬停提示包含卡名、留牌率与留牌胜率（缺项省略，U-7 R5），以及来源和样本数。
    /// 不为样本少添加额外后缀（U-7 R4）。
    #[test]
    fn tip_carries_name_keep_line_source_note_and_sample() {
        let stat = |label: &str, v: &str| {
            UiText::join(vec![UiText::key(label), UiText::raw(format!(" {v}%"))], "")
        };
        let keep_line = |keep: &str, wr: Option<&str>| {
            let mut stats = vec![stat("overlay.mullKeepLabel", keep)];
            stats.extend(wr.map(|wr| stat("overlay.mullWrLabel", wr)));
            UiText::join(stats, " · ")
        };
        let sample_n = |n: &str| UiText::with_vars("meta.sampleN", [("n", UiText::raw(n))]);
        let one = |entry: Value, sources: Value, sample: bool, cloud: Option<&Value>| {
            let meta = json!({ "A1": entry });
            mulligan_stage_vm(&MulliganStageInput {
                hand: &three(),
                meta: &meta,
                sources: &sources,
                sample,
                cloud,
                has_local: false,
                personal: None,
                arena: None,
                constructed_observations: None,
                miss_key: None,
                data_source: MulliganDataSource::Both,
            })
            .expect("三张候选应出舞台")
            .cards[0]
                .tip
                .clone()
        };
        // 第一格是「甲」：卡名在前，` · ` 接留牌一句
        let named = |keep: UiText| Some(UiText::join(vec![UiText::raw("甲"), keep], " · "));

        // 本地来源、无样本数：只有正文；没有留牌胜率就不写那一项
        assert_eq!(
            one(
                json!({ "mullKeep": 61.5 }),
                json!({ "A1": { "mullKeep": "local" } }),
                false,
                None
            ),
            named(keep_line("61.5", None))
        );
        // 演示数据（来源缺省 + 整表示例）：换行接示例注记，再接样本 N（原值 12345，不压缩成 12.3k）
        assert_eq!(
            one(
                json!({ "mullKeep": 52.25, "mullWr": 61.04, "mullKeepN": 12_345 }),
                Value::Null,
                true,
                None
            ),
            named(UiText::join(
                vec![
                    keep_line("52.3", Some("61")),
                    UiText::raw("\n"),
                    UiText::key("meta.sampleTag"),
                    UiText::raw(" · "),
                    sample_n("12345"),
                ],
                ""
            ))
        );
        // 样本数 0 不写样本段
        assert_eq!(
            one(
                json!({ "mullKeep": 55.0, "mullKeepN": 0, "mullWr": 50.0, "mullWrN": 0 }),
                Value::Null,
                false,
                None
            ),
            named(keep_line("55", Some("50")))
        );

        // 留牌率与留牌胜率的样本数独立；胜率样本少也只写样本数，不加样本少后缀。
        assert_eq!(
            one(
                json!({ "mullKeep": 55.0, "mullWr": 60.0, "mullWrN": 9, "mullWrReliable": false }),
                Value::Null,
                false,
                None
            ),
            named(UiText::join(
                vec![
                    keep_line("55", Some("60")),
                    UiText::raw("\n"),
                    UiText::key("overlay.mullWrLabel"),
                    UiText::raw(" · "),
                    sample_n("9"),
                ],
                ""
            ))
        );
        // 胜率标了不可靠但没有样本数：只有正文
        assert_eq!(
            one(
                json!({ "mullKeep": 55.0, "mullWr": 60.0, "mullWrReliable": false }),
                Value::Null,
                false,
                None
            ),
            named(keep_line("55", Some("60")))
        );

        // 云端来源：来源句与卡组面板胜率行同一份（`cloud_source_text`），按切片标记决定带不带切片
        let cloud = json!({ "constructed": {
            "source": "Firestone", "format": "standard", "rank": "legend", "time": "last-patch",
            "aggregate": false, "coinPlay": "coin",
        }});
        let src: CloudConstructedVM =
            serde_json::from_value(cloud["constructed"].clone()).expect("构筑摘要");
        let cloud_src = json!({ "A1": { "mullKeep": "cloud" } });
        let titled = |sliced_note: UiText| {
            named(UiText::join(
                vec![keep_line("58", Some("51")), UiText::raw("\n"), sliced_note],
                "",
            ))
        };
        assert_eq!(
            one(
                json!({ "mullKeep": 58.0, "mullWr": 51.0 }),
                cloud_src.clone(),
                false,
                Some(&cloud)
            ),
            titled(cloud_source_text(&src, true))
        );
        // 留牌胜率从非切片总表补回（mullWrSliced: false）：整行不带切片
        assert_eq!(
            one(
                json!({ "mullKeep": 58.0, "mullWr": 51.0, "mullWrSliced": false }),
                cloud_src.clone(),
                false,
                Some(&cloud)
            ),
            titled(cloud_source_text(&src, false))
        );
        // 没有留牌胜率时 mullWrSliced 不算数
        assert_eq!(
            one(
                json!({ "mullKeep": 58.0, "mullWrSliced": false }),
                cloud_src.clone(),
                false,
                Some(&cloud)
            ),
            named(UiText::join(
                vec![
                    keep_line("58", None),
                    UiText::raw("\n"),
                    cloud_source_text(&src, true),
                ],
                ""
            ))
        );
        // 云端来源但没有构筑摘要（云统计关着）：不挂来源句
        assert_eq!(
            one(json!({ "mullKeep": 58.0 }), cloud_src, false, None),
            named(keep_line("58", None))
        );
        // 没有留牌率：格子只留卡位，没有悬停提示
        assert_eq!(
            one(json!({ "mullKeepN": 80 }), Value::Null, false, None),
            None
        );
        // 卡名空时用 cardId；两样都空时只有留牌一句
        let nameless = lite("X9", "", 1, None);
        assert_eq!(
            cell_tip(&nameless, keep_line("50", None)),
            UiText::join(vec![UiText::raw("X9"), keep_line("50", None)], " · ")
        );
        let blank = lite("", "", 1, None);
        assert_eq!(
            cell_tip(&blank, keep_line("50", None)),
            keep_line("50", None)
        );
    }

    /// `overlayOppHandMarkersDom`「逐张胶囊……」③ 的胶囊内容：5 张（起手已知 / 抽到已知 / 生成带候选池 /
    /// 偷走的 / 无 pos 且久持带增益），非拥挤态。
    #[test]
    fn chips_match_the_dom_contract() {
        let mut created = opp_card(7, OppHandOrigin::Created);
        created.pos = Some(3);
        created.creator_card_id = Some("CRE".to_string());
        created.possible_cards = Some(vec![PossibleCardVM {
            card_id: "P1".to_string(),
            name: "导弹".to_string(),
            cost: 5,
            ..PossibleCardVM::default()
        }]);
        let mut stolen = known(opp_card(9, OppHandOrigin::Drawn), "D", "奥术飞弹", 1);
        stolen.stolen = Some(true);
        let mut aged = opp_card(3, OppHandOrigin::Drawn);
        aged.turns_in_hand = Some(6);
        aged.buffs = Some(vec![CardBuffVM {
            card_id: "BF".to_string(),
            name: "强化".to_string(),
        }]);
        let hand = [
            known(opp_card(0, OppHandOrigin::Start), "A", "火球术", 4),
            known(opp_card(5, OppHandOrigin::Drawn), "B", "暴风城勇士", 7),
            created,
            stolen,
            aged,
        ];
        let vm = markers(&hand, false);
        assert!(!vm.compact);
        assert_eq!(vm.chips.len(), 5);
        let [start, drawn, created, stolen, aged] = &vm.chips[..] else {
            panic!("5 枚胶囊");
        };
        assert_eq!(start.turn, UiText::key("overlay.oppHandMarkMull"));
        assert_eq!(
            (start.cost, start.name.as_deref(), start.badge),
            (Some(4), Some("火球术"), None)
        );
        assert_eq!(drawn.turn, turn_text("3"));
        assert_eq!(
            (drawn.cost, drawn.name.as_deref()),
            (Some(7), Some("暴风城勇…"))
        );
        assert_eq!(created.turn, turn_text("4"));
        assert_eq!(
            (created.cost, created.name.as_deref()),
            (None, None),
            "未知生成牌不得标成已知"
        );
        assert_eq!(created.badge, Some(OppHandMarkerBadge::Created));
        assert_eq!(stolen.badge, Some(OppHandMarkerBadge::Stolen));
        assert_eq!(stolen.name.as_deref(), Some("奥术飞弹"));
        assert_eq!((aged.buffs, aged.aged), (Some(1), Some(true)));
        assert_eq!((aged.cost, aged.badge), (None, None));
        assert!(vm.chips[..4].iter().all(|c| c.aged.is_none()));
    }

    /// `overlayOppHandDenseDom`：≥7 张进拥挤态——已知牌只留回合 + 宝石，未知生成牌只留回合 + 来源；
    /// 6 张时照常带卡名、预备与增益角标。
    #[test]
    fn compact_hand_keeps_turn_and_gem_or_source() {
        let mut rich = known(opp_card(5, OppHandOrigin::Drawn), "K", "血法师萨尔诺斯", 2);
        rich.forged = Some(true);
        rich.prepared = Some(true);
        rich.buffs = Some(vec![CardBuffVM::default()]);
        let mut gift = opp_card(6, OppHandOrigin::Created);
        gift.gift = Some(true);
        let filler = || opp_card(2, OppHandOrigin::Drawn);
        let hand_of = |n: usize| {
            let mut hand = vec![rich.clone(), gift.clone()];
            hand.resize_with(n, filler);
            hand
        };

        let six = markers(&hand_of(6), false);
        assert!(!six.compact);
        let k = &six.chips[0];
        assert_eq!(k.name.as_deref(), Some("血法师萨…"));
        assert_eq!(
            (k.badge, k.prepared, k.buffs),
            (Some(OppHandMarkerBadge::Forged), Some(true), Some(1))
        );

        for n in [7, 9, 12] {
            let vm = markers(&hand_of(n), false);
            assert!(vm.compact, "{n} 张应进拥挤态");
            let k = &vm.chips[0];
            assert_eq!(k.cost, Some(2), "拥挤态已知牌留宝石");
            assert_eq!(
                (k.name.as_deref(), k.badge, k.prepared, k.buffs),
                (None, None, None, None),
                "拥挤态已知牌只留回合 + 宝石：{k:?}"
            );
            let g = &vm.chips[1];
            assert_eq!(
                g.badge,
                Some(OppHandMarkerBadge::Gift),
                "未知牌的来源是它唯一的信息"
            );
            assert_eq!(g.cost, None);
        }
    }

    /// 主播模式下张数少也进拥挤态（与 ≥7 张同一套取舍），关掉恢复。
    #[test]
    fn streamer_mode_collapses_a_short_hand() {
        let mut rich = known(opp_card(5, OppHandOrigin::Drawn), "K", "血法师萨尔诺斯", 2);
        rich.prepared = Some(true);
        rich.buffs = Some(vec![CardBuffVM::default()]);
        let mut gift = opp_card(6, OppHandOrigin::Created);
        gift.gift = Some(true);
        let hand = [rich, gift, opp_card(2, OppHandOrigin::Drawn)];

        let on = markers(&hand, true);
        assert!(on.compact, "3 张也收起");
        assert_eq!(on.chips.len(), 3, "每张牌仍各有一枚");
        let k = &on.chips[0];
        assert_eq!((k.turn.clone(), k.cost), (turn_text("3"), Some(2)));
        assert_eq!((k.name.as_deref(), k.prepared, k.buffs), (None, None, None));
        assert_eq!(on.chips[1].badge, Some(OppHandMarkerBadge::Gift));

        let off = markers(&hand, false);
        assert!(!off.compact);
        let k = &off.chips[0];
        assert_eq!(k.name.as_deref(), Some("血法师萨…"));
        assert_eq!((k.prepared, k.buffs), (Some(true), Some(1)));
    }

    /// 久持与身份已知只读 `aged` / `known` 两个字段（由 `game_view::decorate_opp_hand` 算，阈值的用例在那边）：
    /// 字段没标就不按 `turnsInHand` / `cardId` / 卡名自己再算一遍。
    #[test]
    fn chips_read_known_and_aged_instead_of_recomputing() {
        let mut aged = opp_card(3, OppHandOrigin::Drawn);
        aged.turns_in_hand = Some(9);
        assert_eq!(
            marker_chip(&aged, false, false).aged,
            None,
            "没标 aged 就不算久持"
        );
        aged.aged = Some(true);
        assert_eq!(marker_chip(&aged, false, false).aged, Some(true));
        aged.aged = Some(false);
        assert_eq!(marker_chip(&aged, false, false).aged, None);

        let mut card = known(opp_card(3, OppHandOrigin::Drawn), "EX1_277", "奥术飞弹", 1);
        let chip = marker_chip(&card, false, false);
        assert_eq!(
            (chip.cost, chip.name),
            (None, None),
            "没标 known 就按未知牌画"
        );
        card.known = Some(true);
        let chip = marker_chip(&card, false, false);
        assert_eq!(
            (chip.cost, chip.name.as_deref()),
            (Some(1), Some("奥术飞弹"))
        );
        // 公开卡名与公开费用是两条独立的信息。
        card.cost = None;
        assert_eq!(marker_chip(&card, false, false).cost, None);
        card.cost = Some(0);
        assert_eq!(marker_chip(&card, false, false).cost, Some(0));

        // 经 decorate 的整条链：只有 cardId 没卡名、空串 cardId 都算未知，满 4 回合才久持
        let mut id_only = opp_card(3, OppHandOrigin::Drawn);
        id_only.card_id = Some("EX1_277".to_string());
        id_only.cost = Some(1);
        let mut young = known(opp_card(3, OppHandOrigin::Drawn), "X", "某牌", 2);
        young.turns_in_hand = Some(3);
        let mut old = known(opp_card(3, OppHandOrigin::Drawn), "Y", "某牌", 2);
        old.turns_in_hand = Some(4);
        let vm = markers(
            &[
                id_only,
                known(opp_card(3, OppHandOrigin::Drawn), "", "奥术飞弹", 1),
                young,
                old,
            ],
            false,
        );
        assert_eq!(vm.chips[0].cost, None, "只有 cardId 没卡名算未知");
        assert_eq!(vm.chips[1].cost, None, "空串 cardId 按 JS 真值不算");
        assert_eq!((vm.chips[2].cost, vm.chips[2].aged), (Some(2), None));
        assert_eq!((vm.chips[3].cost, vm.chips[3].aged), (Some(2), Some(true)));
    }

    /* ───────── 主播遮罩起点迁移与窗口期 ───────── */

    #[test]
    fn streamer_mask_start_reset_clear_keep() {
        let mut clock = StreamerMaskClock::default();
        // 首次设置下发不算中途开启，只使用已有对局起点。
        clock.observe(true, || panic!("首次下发不该读时钟"));
        // set：起点 = 本局开始；右开区间由渲染层按 now < until 判
        assert_eq!(clock.mask_until(true, true, 1_000), Some(21_000));
        // clear：离局恒无；主播模式关着也无
        assert_eq!(clock.mask_until(false, true, 1_000), None);
        assert_eq!(clock.mask_until(true, false, 1_000), None);
        // reset：对局中途由关切开，即使已过 20 秒也立即重新计时
        clock.observe(false, || panic!("关掉开关不读时钟"));
        clock.observe(true, || 50_000);
        assert_eq!(clock.mask_until(true, true, 1_000), Some(70_000));
        // keep：开着再下发一次不动
        clock.observe(true, || panic!("没有沿不读时钟"));
        assert_eq!(clock.mask_until(true, true, 1_000), Some(70_000));
        // 关掉开关不重置起点（只是暂时不给）
        clock.observe(false, || panic!("关掉开关不读时钟"));
        assert_eq!(clock.mask_until(true, false, 1_000), None);
        // 局外再打开、随后开下一局：本局开始晚于这次打开，起点让位给本局开始
        clock.observe(true, || 90_000);
        assert_eq!(clock.mask_until(false, true, 0), None);
        assert_eq!(clock.mask_until(true, true, 100_000), Some(120_000));
        // 同一局里又一次中途打开：晚于本局开始，重新计时
        clock.observe(false, || panic!("关掉开关不读时钟"));
        clock.observe(true, || 130_000);
        assert_eq!(clock.mask_until(true, true, 100_000), Some(150_000));
        // 本局开始未知、也没中途打开过：没有窗口（只剩常驻档）
        assert_eq!(StreamerMaskClock::default().mask_until(true, true, 0), None);
    }
}
