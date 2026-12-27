//! 竞技场选秀悬浮层的展示投影：本帧 `hs.arenaOffer` /
//! `hs.arenaRedraft` / 侧车状态 + 两项设置 → [`ArenaDraftVM`]（`AppState.arenaDraft`）。
//!
//! 契约形状在 `hm_contract::arena_draft`，这里是唯一的判定入口
//! [`arena_draft_vm`]；宿主帧装配（`hm-app` 的 `compose_frame`）在选秀界面进行中且不在对局时每帧调一次。
//! WASM 悬浮层直接渲染这里的展示结论。
//!
//! 已在宿主的不再重复：胜率色阶（`ArenaOfferCard.wrTone`）、稀有度（`ArenaOfferCard.rarity`）、
//! 选秀判定（`arena_pick_score::{arena_draft_active, arena_draft_panel_visible}`，调用方用它决定给不给本 VM）。
//!
//! # 数字口径
//!
//! 数字格式统一使用 `jsfmt` 的
//! [`js_number_to_string`] / [`js_round`] / [`js_to_fixed`] / [`compact_count`]，不本地另写（`toFixed` 恰好一半时取大的
//! 那个，Rust `{:.N}` 取偶数——`52.25` 写 `52.3` 而不是 `52.2`；`Math.round` 得到的 −0 由 `js_number_to_string` 写成 `0`）。

use hm_contract::arena_draft::{
    ArenaDraftConditionalOption, ArenaDraftListKind, ArenaDraftListVM, ArenaDraftRedraftRowVM,
    ArenaDraftRedraftVM, ArenaDraftRowVM, ArenaDraftStageKind, ArenaDraftStageVM, ArenaDraftStatVM,
    ArenaDraftVM, ArenaDraftWidgetVM, ArenaDraftedCardVM, ArenaStatTone,
};
use hm_contract::jsfmt::{compact_count, js_number_to_string, js_round, js_to_fixed};
use hm_contract::presentation::UiText;
use hm_contract::types::{
    ArenaChoiceKind, ArenaOfferCard, ArenaOfferVM, ArenaRedraftCardVM, ArenaRedraftVM, ArenaRun,
    ArenaStatContext, ArenaStatsMode, ArenaWrKind, MemReaderVM,
};

/// 提示 / 注记 / 建议行各段之间的分隔。
const SEP: &str = " · ";

/// [`arena_draft_vm`] 的输入：本帧 `hs` 的三片 + 两项设置（帧装配从下发给渲染层的设置分片里读）。
#[derive(Debug, Clone, Copy, Default)]
pub struct ArenaDraftInput<'a> {
    /// `hs.arenaOffer`
    pub offer: Option<&'a ArenaOfferVM>,
    /// `hs.arenaRedraft`
    pub redraft: Option<&'a ArenaRedraftVM>,
    /// `hs.memReader`
    pub mem_reader: Option<&'a MemReaderVM>,
    /// `settings.memoryReaderEnabled`：缺省按关。
    pub memory_reader_enabled: bool,
    /// `settings.cloudStatsEnabled`：只认显式的 `false`，缺省按开。
    pub cloud_stats_enabled: bool,
    /// 卡库（选英雄阶段按真实卡库识别无 `HERO_<两位数>` 前缀的异画皮肤职业）。
    pub cards: Option<&'a crate::cards::CardsDb>,
}

/// 本帧的竞技场选秀悬浮层展示（`AppState.arenaDraft`）。纯函数：同输入同输出、不读时钟。
///
/// 只回答「选秀界面在屏上时画什么」；给不给（选秀进行中且不在对局）由调用方按
/// `arena_pick_score::{arena_draft_active, arena_draft_panel_visible}` 判定。
#[must_use]
pub fn arena_draft_vm(input: &ArenaDraftInput<'_>) -> ArenaDraftVM {
    let redraft_hint = redraft_hint(input.redraft);
    let kind = input
        .offer
        .map_or(ArenaChoiceKind::Card, ArenaOfferVM::choice_kind);
    ArenaDraftVM {
        stage: stage_vm(input, redraft_hint, kind),
        list: list_vm(input, kind),
        drafted: Vec::new(),
        runes: None,
    }
}

pub(super) fn drafted_cards(
    run: &ArenaRun,
    options: &[&str],
    cards: &crate::cards::CardsDb,
    rules: Option<&hm_core::rules::RuleSet>,
) -> Vec<ArenaDraftedCardVM> {
    use hm_core::rules::arena_draft::{
        arena_draft_cards_link, arena_draft_condition, arena_draft_discard_link,
        ArenaDraftGeneration,
    };

    let deck = super::view::arena_run_effective_deck(run);
    let mut counts = indexmap::IndexMap::<String, i64>::new();
    for id in super::live::arena_live_deck_card_ids(&run.picks, deck.as_deref()) {
        *counts.entry(id).or_default() += 1;
    }
    let hero_class = run
        .hero_card_id
        .as_deref()
        .and_then(|id| cards.class_of(id));
    let drafted_ids: Vec<_> = counts.keys().map(String::as_str).collect();
    let generation =
        ArenaDraftGeneration::new(cards, rules, hero_class.as_deref(), &drafted_ids, options);
    let mut rows = Vec::with_capacity(counts.len());
    for (card_id, count) in &counts {
        let card = cards.get_by_alias(card_id);
        let linked_options = options
            .iter()
            .copied()
            .filter(|option| arena_draft_cards_link(cards, rules, option, card_id))
            .map(str::to_owned)
            .collect();
        let discard_options = options
            .iter()
            .copied()
            .filter(|option| arena_draft_discard_link(cards, option, card_id))
            .map(str::to_owned)
            .collect();
        let conditional_options = options
            .iter()
            .filter_map(|option| {
                let condition = arena_draft_condition(cards, rules, option, card_id)
                    .or_else(|| generation.condition(cards, option, card_id))?;
                Some(ArenaDraftConditionalOption {
                    card_id: (*option).to_owned(),
                    condition,
                })
            })
            .collect();
        rows.push(ArenaDraftedCardVM {
            name: card.map_or_else(|| card_id.clone(), |card| card.name.clone()),
            cost: card.map_or(0, |card| card.cost),
            rarity: card.and_then(|card| card.rarity.clone()),
            card_type: card.and_then(|card| card.card_type.clone()),
            pick_rate: None,
            pick_rate_tip: None,
            deck_impact: None,
            deck_impact_tip: None,
            card_id: card_id.clone(),
            count: *count,
            linked_options,
            discard_options,
            conditional_options,
        });
    }
    rows.sort_by(|a, b| {
        a.cost
            .cmp(&b.cost)
            .then_with(|| hm_core::collate::compare_card_name(&a.name, &b.name))
            .then_with(|| a.card_id.cmp(&b.card_id))
    });
    rows
}

/* ───────────────────────── 舞台 ───────────────────────── */

/// 全屏舞台：三张父卡且有统计 → 评分格；三张父卡统计全缺 →
/// 原因胶囊（不带参考榜指引，那张榜吃同一份云统计）；没有三张父卡但重抽有可标的牌 → 建议行；
/// 否则 → 五档原因胶囊 + 主窗参考榜指引。
fn stage_vm(
    input: &ArenaDraftInput<'_>,
    redraft_hint: Option<UiText>,
    kind: ArenaChoiceKind,
) -> ArenaDraftStageVM {
    if let Some(offer) = input.offer {
        let parents = parent_cards(&offer.cards);
        if parents.len() == 3 && kind == ArenaChoiceKind::HeroPower {
            return hero_power_stage_vm(offer, &parents, input.cloud_stats_enabled);
        }
        if kind == ArenaChoiceKind::Hero {
            return hero_stage_vm(offer, &parents, input.cloud_stats_enabled, input.cards);
        }
        // 弹层可以和三张父卡同时存在。用弹层的实际顺序摆放子卡，关闭后恢复父卡。
        let popup = input
            .mem_reader
            .and_then(|mem| mem.arena_package_popup.as_deref())
            .filter(|ids| !ids.is_empty());
        let (visible, is_popup) = if let Some(ids) = popup {
            let children: Option<Vec<_>> = ids
                .iter()
                .map(|id| {
                    offer
                        .cards
                        .iter()
                        .find(|c| c.is_package_card == Some(true) && &c.card_id == id)
                })
                .collect();
            if let Some(children) = children {
                (children, true)
            } else if parents.len() == 3 {
                // 弹层帧未对齐但三张父卡就绪时先退回父卡，不把整块舞台降成 Miss 胶囊。
                (parents, false)
            } else {
                (Vec::new(), false)
            }
        } else if parents.len() == 3 {
            (parents, false)
        } else {
            (Vec::new(), false)
        };
        if !visible.is_empty() {
            if stats_missing(&visible) {
                return ArenaDraftStageVM {
                    kind: ArenaDraftStageKind::Miss,
                    miss: Some(stats_miss_reason(input.cloud_stats_enabled)),
                    ..ArenaDraftStageVM::default()
                };
            }
            let with_head = visible.iter().any(|c| c.n.is_some());
            return ArenaDraftStageVM {
                kind: ArenaDraftStageKind::Offer,
                cards: visible
                    .iter()
                    .map(|c| widget_vm(c, with_head, is_popup))
                    .collect(),
                with_head,
                note: stage_note(offer),
                redraft: redraft_hint,
                miss: None,
                package_popup: is_popup.then_some(true),
            };
        }
    }
    if let Some(hint) = redraft_hint {
        return ArenaDraftStageVM {
            kind: ArenaDraftStageKind::Redraft,
            redraft: Some(hint),
            ..ArenaDraftStageVM::default()
        };
    }
    ArenaDraftStageVM {
        kind: ArenaDraftStageKind::Miss,
        miss: Some(UiText::join(
            vec![draft_miss_reason(input), UiText::key("arena.missRefHint")],
            SEP,
        )),
        ..ArenaDraftStageVM::default()
    }
}

fn hero_power_stage_vm(
    offer: &ArenaOfferVM,
    parents: &[&ArenaOfferCard],
    cloud_stats_enabled: bool,
) -> ArenaDraftStageVM {
    let with_head = parents.iter().any(|card| card.n.is_some());
    let cards = parents
        .iter()
        .map(|card| {
            let name = display_name(&card.name, &card.card_id);
            let mut stats = vec![ArenaDraftStatVM {
                label: UiText::raw(name),
                value: card.wr.map_or_else(
                    || "—".to_owned(),
                    |wr| format!("{}%", js_to_fixed(snap_zero(wr, 1), 1)),
                ),
                tone: None,
            }];
            if let Some(global) = &card.hero_power_global {
                stats.push(ArenaDraftStatVM {
                    label: UiText::key("arena.statsGlobal"),
                    value: format!("{}%", js_to_fixed(snap_zero(global.wr, 1), 1)),
                    tone: None,
                });
            }
            ArenaDraftWidgetVM {
                card_id: card.card_id.clone(),
                recommended: card.recommended == Some(true),
                tip: hero_power_tip(card),
                sample: card.n.map(|n| sample_text(compact_count(n as f64))),
                stats,
                package: None,
                low_data: card.low_data.filter(|&v| v),
                synergy_count: None,
                hero_tip: None,
            }
        })
        .collect();
    let note = join_present([
        Some(UiText::key("arena.heroPower")),
        offer.stats_mode.map(mode_text),
        offer.stats_context.and_then(class_stats_text),
        stats_missing(parents).then(|| hero_power_stats_miss(cloud_stats_enabled)),
    ]);
    ArenaDraftStageVM {
        kind: ArenaDraftStageKind::Offer,
        cards,
        with_head,
        note,
        ..ArenaDraftStageVM::default()
    }
}

/// 选英雄三选一：卡牌统计表里没有英雄，宿主按职业总表填了 `wr` / `n`（皮肤卡号按卡库 /
/// `HERO_<两位数>` 归到职业）。每张一格「职业名 → 职业胜率」，没有胜率的那张不出格；三张都没有统计时
/// 与普通三选一统计全缺同口径，整块换成原因胶囊。
fn hero_stage_vm(
    offer: &ArenaOfferVM,
    parents: &[&ArenaOfferCard],
    cloud_stats_enabled: bool,
    cards_db: Option<&crate::cards::CardsDb>,
) -> ArenaDraftStageVM {
    if stats_missing(parents) {
        return ArenaDraftStageVM {
            kind: ArenaDraftStageKind::Miss,
            miss: Some(stats_miss_reason(cloud_stats_enabled)),
            ..ArenaDraftStageVM::default()
        };
    }
    let with_head = parents.iter().any(|c| c.n.is_some());
    let cards = parents
        .iter()
        .map(|c| {
            let klass =
                crate::arena_pick_score::arena_hero_card_class(Some(c.card_id.as_str()), |id| {
                    cards_db.and_then(|db| db.class_of(id))
                });
            let label = klass
                .as_deref()
                .map_or_else(|| "arena.hero".to_string(), |k| format!("class.{k}"));
            let mut stats: Vec<_> = rate_cell(UiText::key(label), c.wr).into_iter().collect();
            if let Some(tier) = &c.class_tier {
                let tier_tone = match tier.trim().to_ascii_uppercase().as_str() {
                    "S" => Some(ArenaStatTone::TierS),
                    "A" => Some(ArenaStatTone::TierA),
                    "B" => Some(ArenaStatTone::TierB),
                    "C" => Some(ArenaStatTone::TierC),
                    "D" => Some(ArenaStatTone::TierD),
                    "E" | "F" => Some(ArenaStatTone::TierE),
                    _ => None,
                };
                stats.push(ArenaDraftStatVM {
                    label: UiText::key("arena.classTier"),
                    value: tier.clone(),
                    tone: tier_tone,
                });
            }
            let strategy_tip = klass
                .as_deref()
                .map(|k| UiText::key(format!("arena.heroTip.{k}")));
            ArenaDraftWidgetVM {
                card_id: c.card_id.clone(),
                recommended: c.recommended == Some(true),
                tip: hero_tip(c),
                sample: c
                    .n
                    .filter(|_| with_head)
                    .map(|n| sample_text(compact_count(n as f64))),
                stats,
                package: None,
                low_data: c.low_data.filter(|&v| v),
                synergy_count: None,
                hero_tip: strategy_tip,
            }
        })
        .collect();
    let note = join_present([
        offer.stats_mode.map(mode_text),
        Some(UiText::key("matches.byClass")),
    ]);
    ArenaDraftStageVM {
        kind: ArenaDraftStageKind::Offer,
        cards,
        with_head,
        note,
        redraft: None,
        miss: None,
        package_popup: None,
    }
}

/// 直播三选一只取父卡（不含礼包子卡），最多 3 张。
fn parent_cards(cards: &[ArenaOfferCard]) -> Vec<&ArenaOfferCard> {
    cards
        .iter()
        .filter(|c| c.is_package_card != Some(true))
        .take(3)
        .collect()
}

/// 舞台上的一张父卡（`renderArenaDraftUnderCards` 循环体 + `appendArenaCardHead` + `appendArenaPackageStat`）。
/// 礼包子卡弹窗（`is_popup == true`）处于 `32vh` 紧凑横条内，只保留最高信号的前两项指标，避免 4 项带标题指标横向溢出。
fn widget_vm(card: &ArenaOfferCard, with_head: bool, is_popup: bool) -> ArenaDraftWidgetVM {
    // 仅纳入当前候选项实际可用的统计字段。
    let mut tip = vec![UiText::raw(display_name(&card.name, &card.card_id))];
    tip.extend(offer_tip_parts(card));
    let mut stats: Vec<_> = if is_popup {
        [
            impact_cell("arena.offerDrawnImpactLabel", card.drawn_impact),
            impact_cell("arena.offerDeckImpactLabel", card.deck_impact)
                .or_else(|| rate_cell(UiText::key("arena.offerPickRateLabel"), card.pick_rate)),
        ]
        .into_iter()
        .flatten()
        .collect()
    } else {
        [
            impact_cell("arena.offerDrawnImpactLabel", card.drawn_impact),
            impact_cell("arena.offerDeckImpactLabel", card.deck_impact),
            rate_cell(UiText::key("arena.offerPickRateLabel"), card.pick_rate),
            rate_cell(
                hm_contract::arena_draft::high_pick_rate_label(card.high_win_threshold),
                card.pick_rate_high_wins,
            ),
        ]
        .into_iter()
        .flatten()
        .collect()
    };
    if stats.is_empty() {
        let label = if card.wr_kind == Some(ArenaWrKind::Drawn) {
            "arena.refDrawnWr"
        } else {
            "arena.refDeckWr"
        };
        stats.extend(rate_cell(UiText::key(label), card.wr));
        stats.extend(score_label(card.rank_score).map(|value| ArenaDraftStatVM {
            label: UiText::key("arena.scoreLabel"),
            value,
            tone: None,
        }));
    }
    ArenaDraftWidgetVM {
        card_id: card.card_id.clone(),
        recommended: card.recommended == Some(true),
        tip: UiText::join(tip, SEP),
        // 格头左：舞台穿透、tip 弹不出，样本量直接写进格子（大样本压成 2.4k）
        sample: card
            .n
            .filter(|_| with_head)
            .map(|n| sample_text(compact_count(n as f64))),
        stats,
        package: package_cell(card),
        low_data: card.low_data.filter(|&v| v),
        synergy_count: card
            .synergies
            .as_ref()
            .filter(|s| !s.is_empty())
            .map(|s| s.len() as i64),
        hero_tip: None,
    }
}

/// 避免 `-0.004` / `+0.004` 在四舍五入显示为 `0.00` 时仍保留负号或红绿着色。
fn snap_zero(v: f64, decimals: i32) -> f64 {
    let threshold = 0.5 * 10_f64.powi(-decimals);
    if v.abs() < threshold {
        0.0
    } else {
        v
    }
}

/// 影响值格：有限值写两位小数并按正负零上色；没有值时整格不出。
fn impact_cell(label_key: &str, value: Option<f64>) -> Option<ArenaDraftStatVM> {
    let v = snap_zero(value.filter(|v| v.is_finite())?, 2);
    Some(ArenaDraftStatVM {
        label: UiText::key(label_key),
        value: js_to_fixed(v, 2),
        tone: Some(impact_tone(v)),
    })
}

/// 影响值色阶：正 / 负 / 零。
fn impact_tone(v: f64) -> ArenaStatTone {
    if v > 0.0 {
        ArenaStatTone::ImpactPos
    } else if v < 0.0 {
        ArenaStatTone::ImpactNeg
    } else {
        ArenaStatTone::ImpactMid
    }
}

/// 选取率格：有限值写一位小数加 `%`；没有值时整格不出。
fn rate_cell(label: UiText, value: Option<f64>) -> Option<ArenaDraftStatVM> {
    let v = value.filter(|v| v.is_finite())?;
    Some(ArenaDraftStatVM {
        label,
        value: format!("{}%", js_to_fixed(v, 1)),
        tone: None,
    })
}

/// 舞台下方注记（`arenaDraftNote`）：统计模式 · 样本口径（`global` 写「全职业样本」，职业表写「{职业} 职业样本」）。
fn stage_note(offer: &ArenaOfferVM) -> Option<UiText> {
    let ctx = match offer.stats_context {
        Some(ArenaStatContext::Global) => Some(UiText::key("arena.statsGlobal")),
        Some(ctx) => class_stats_text(ctx),
        None => None,
    };
    join_present([
        offer.stats_mode.map(mode_text),
        ctx,
        offer.power_baseline.clone(),
    ])
}

/* ───────────────────────── 独立竞技场窗列表 ───────────────────────── */

/// 独立竞技场窗的列表面板（`renderArenaDraftListPanel`）：没有候选但有重抽参考 → 只给重抽分节；没有候选 →
/// 等待卡（五档原因）；有候选 → 逐行（统计全缺时顶上一行说明），重抽中尾部再接重抽分节。
fn list_vm(input: &ArenaDraftInput<'_>, kind: ArenaChoiceKind) -> ArenaDraftListVM {
    let cards = input.offer.map_or(&[][..], |o| o.cards.as_slice());
    let redraft = input.redraft.filter(|r| !r.cards.is_empty());
    let sub = list_sub(input.offer, kind);
    if cards.is_empty() {
        return match redraft {
            Some(r) => ArenaDraftListVM {
                kind: ArenaDraftListKind::Redraft,
                sub,
                redraft: Some(redraft_section(r)),
                ..ArenaDraftListVM::default()
            },
            None => ArenaDraftListVM {
                kind: ArenaDraftListKind::Waiting,
                sub,
                waiting: Some(draft_miss_reason(input)),
                ..ArenaDraftListVM::default()
            },
        };
    }
    let all: Vec<&ArenaOfferCard> = cards.iter().collect();
    ArenaDraftListVM {
        kind: ArenaDraftListKind::Offer,
        sub,
        waiting: None,
        stats_miss: stats_missing(&all).then(|| {
            if kind == ArenaChoiceKind::HeroPower {
                hero_power_stats_miss(input.cloud_stats_enabled)
            } else {
                stats_miss_reason(input.cloud_stats_enabled)
            }
        }),
        rows: cards.iter().map(|card| row_vm(card, kind)).collect(),
        redraft: redraft.map(redraft_section),
    }
}

/// 列表副标题：统计模式 · 样本口径。与舞台注记差一处——职业表之外，只要有候选就写「全职业样本」
/// （`statsContext` 缺省时也写），没有候选时整句为空。
fn list_sub(offer: Option<&ArenaOfferVM>, kind: ArenaChoiceKind) -> Option<UiText> {
    let mode = offer.and_then(|o| o.stats_mode).map(mode_text);
    if kind == ArenaChoiceKind::Hero {
        return join_present([mode, Some(UiText::key("matches.byClass"))]);
    }
    if let Some(offer) = offer.filter(|_| kind == ArenaChoiceKind::HeroPower) {
        return join_present([
            Some(UiText::key("arena.heroPower")),
            mode,
            offer.stats_context.and_then(class_stats_text),
        ]);
    }
    let ctx = match offer.and_then(|o| o.stats_context) {
        Some(ctx) if ctx != ArenaStatContext::Global => class_stats_text(ctx),
        _ if offer.is_some_and(|o| !o.cards.is_empty()) => Some(UiText::key("arena.statsGlobal")),
        _ => None,
    };
    join_present([mode, ctx, offer.and_then(|o| o.power_baseline.clone())])
}

/// 列表里的一行候选（`renderArenaDraftListPanel` 循环体）。
fn row_vm(card: &ArenaOfferCard, kind: ArenaChoiceKind) -> ArenaDraftRowVM {
    let right = if card.recommended == Some(true) {
        Some(UiText::key("arena.offerRecommended"))
    } else {
        score_label(card.rank_score).map(|label| fmt_n("arena.offerScore", label))
    };
    ArenaDraftRowVM {
        card_id: card.card_id.clone(),
        right,
        pct: card.wr.map(wr_text).or_else(|| {
            let sample = card.hero_power_global.as_ref()?;
            Some(UiText::join(
                vec![UiText::key("arena.statsGlobal"), wr_text(sample.wr)],
                SEP,
            ))
        }),
        tip: (card.wr.is_some()
            || card.hero_power_global.is_some()
            || card.pick_rate.is_some()
            || card.pick_rate_high_wins.is_some())
        .then(|| {
            if kind == ArenaChoiceKind::HeroPower {
                hero_power_tip(card)
            } else if kind == ArenaChoiceKind::Hero {
                hero_tip(card)
            } else {
                UiText::join(offer_tip_parts(card), SEP)
            }
        }),
        package: package_score_text(card),
    }
}

fn hero_tip(card: &ArenaOfferCard) -> UiText {
    let mut parts = vec![UiText::raw(display_name(&card.name, &card.card_id))];
    if let Some(wr) = card.wr {
        parts.extend([UiText::key("matches.byClass"), wr_text(wr)]);
    }
    parts.extend(card.n.map(|n| sample_text(n.to_string())));
    if let Some(tier) = &card.class_tier {
        parts.extend([UiText::key("arena.classTier"), UiText::raw(tier)]);
    }
    UiText::join(parts, SEP)
}

fn hero_power_tip(card: &ArenaOfferCard) -> UiText {
    let mut parts = vec![UiText::raw(display_name(&card.name, &card.card_id))];
    if let Some(wr) = card.wr {
        parts.extend([UiText::key("arena.powerClassRate"), wr_text(wr)]);
    }
    parts.extend(card.n.map(|n| sample_text(n.to_string())));
    if let Some(sample) = &card.hero_power_global {
        parts.extend([
            UiText::key("arena.statsGlobal"),
            wr_text(sample.wr),
            sample_text(sample.n.to_string()),
        ]);
    }
    UiText::join(parts, SEP)
}

/// 重抽参考分节（`appendArenaRedraftSection`）。
fn redraft_section(redraft: &ArenaRedraftVM) -> ArenaDraftRedraftVM {
    ArenaDraftRedraftVM {
        sub: fmt_n("arena.redraftSub", redraft.replace_n.to_string()),
        rows: redraft.cards.iter().map(redraft_row).collect(),
    }
}

/// 重抽参考里的一行：右侧替换建议、分数格、整行提示。
fn redraft_row(card: &ArenaRedraftCardVM) -> ArenaDraftRedraftRowVM {
    let replace = card.replace_count.unwrap_or(0);
    let right = (replace > 0).then(|| {
        if card.count > 1 {
            fmt_n("arena.redraftReplaceN", replace.to_string())
        } else {
            UiText::key("arena.redraftReplace")
        }
    });
    let pct = card.score.filter(|s| s.is_finite()).map_or_else(
        || UiText::key("arena.redraftNoScore"),
        |s| UiText::raw(js_to_fixed(s, 1)),
    );
    let mut bits = Vec::new();
    if let Some(wr) = card.wr {
        bits.push(wr_text(wr));
    }
    if let Some(n) = card.n {
        bits.push(sample_text(n.to_string()));
    }
    if replace > 0 {
        bits.push(UiText::key("arena.redraftTip"));
    }
    ArenaDraftRedraftRowVM {
        card_id: card.card_id.clone(),
        right,
        pct,
        tip: (!bits.is_empty()).then(|| UiText::join(bits, SEP)),
    }
}

/* ───────────────────────── 原因与共用文案 ───────────────────────── */

/// 选秀期没有可用候选时的原因（`arenaDraftMissReason`）：按可操作性排——没开内存读取 → 权限被拒 →
/// 偏移可能失配 → 读不到候选 → 仍在等待。
fn draft_miss_reason(input: &ArenaDraftInput<'_>) -> UiText {
    let mr = input.mem_reader;
    let key = if !input.memory_reader_enabled {
        "overlay.arenaDraftNeedMemory"
    } else if mr.is_some_and(|m| m.access_denied == Some(true)) {
        "arena.missAccessDenied"
    } else if mr.is_some_and(|m| m.offsets_suspect == Some(true)) {
        "arena.missOffsets"
    } else if mr.is_some_and(|m| m.arena_miss.as_deref().is_some_and(|s| !s.is_empty())) {
        "arena.missNoCandidates"
    } else {
        "arena.offerWaiting"
    };
    UiText::key(key)
}

/// 统计全缺的原因（`arenaStatsMissReason`）：云统计关着 → 指向开关；开着 → 没拉到 / 本池无样本。
fn stats_miss_reason(cloud_stats_enabled: bool) -> UiText {
    UiText::key(if cloud_stats_enabled {
        "arena.statsMissNoData"
    } else {
        "arena.offerNeedCloud"
    })
}

fn hero_power_stats_miss(cloud_stats_enabled: bool) -> UiText {
    UiText::key(if cloud_stats_enabled {
        "arena.heroPowerNoData"
    } else {
        "arena.heroPowerNeedCloud"
    })
}

/// 候选的统计是不是全缺（`arenaOfferStatsMissing`）：一张都没有任何一项统计。空列表不算全缺。
fn stats_missing(cards: &[&ArenaOfferCard]) -> bool {
    !cards.is_empty() && cards.iter().all(|c| !card_has_stats(c))
}

/// 舞台四格、列表胜率 / 评分、整组分，任一项是有限数即「有统计」。
fn card_has_stats(card: &ArenaOfferCard) -> bool {
    [
        card.drawn_impact,
        card.deck_impact,
        card.pick_rate,
        card.pick_rate_high_wins,
        card.wr,
        card.hero_power_global.as_ref().map(|sample| sample.wr),
        card.rank_score,
        card.package_avg,
    ]
    .into_iter()
    .any(|v| v.is_some_and(f64::is_finite))
}

/// 评分说明（`arenaOfferTip`）的各段依次排列；空段不出。
fn offer_tip_parts(card: &ArenaOfferCard) -> Vec<UiText> {
    let mut parts = Vec::new();
    if let Some(wr) = card.wr {
        parts.push(UiText::key(if card.wr_kind == Some(ArenaWrKind::Drawn) {
            "arena.refDrawnWr"
        } else {
            "arena.refDeckWr"
        }));
        parts.push(wr_text(wr));
    }
    if let Some(n) = card.n {
        parts.push(sample_text(n.to_string()));
    }
    if let Some(played) = card.played_wr {
        // `${t('arena.refPlayedWr')} ${Math.round(playedWr)}%${playedN != null ? ` (${playedN})` : ''}`
        let pct = js_number_to_string(js_round(played));
        let tail = match card.played_n {
            Some(played_n) => format!(" {pct}% ({played_n})"),
            None => format!(" {pct}%"),
        };
        parts.push(UiText::join(
            vec![UiText::key("arena.refPlayedWr"), UiText::raw(tail)],
            "",
        ));
    }
    if let Some(rate) = card.pick_rate {
        parts.push(UiText::join(
            vec![
                UiText::key("arena.pickRateAllRuns"),
                UiText::raw(format!("{}%", js_to_fixed(rate, 1))),
            ],
            " ",
        ));
    }
    if let Some(rate) = card.pick_rate_high_wins {
        parts.push(UiText::join(
            vec![
                hm_contract::arena_draft::high_pick_rate_label(card.high_win_threshold),
                UiText::raw(format!("{}%", js_to_fixed(rate, 1))),
            ],
            " ",
        ));
    }
    if let Some(v) = card.pick_rate_impact {
        parts.push(fmt_n(
            "arena.offerPickRateImpact",
            js_to_fixed(snap_zero(v, 1), 1),
        ));
    }
    if let Some(v) = card.projected_deck_score {
        parts.push(fmt_n(
            "arena.offerProjected",
            js_to_fixed(snap_zero(v, 1), 1),
        ));
    }
    if let Some(label) = score_label(card.rank_score) {
        parts.push(fmt_n("arena.offerScore", label));
    }
    // 牌组修正为 0 或 NaN 时不出说明。
    if let Some(adj) = card.deck_adj.filter(|a| *a != 0.0 && !a.is_nan()) {
        parts.push(fmt_n("arena.offerDeckAdj", js_number_to_string(adj)));
    }
    if let Some(synergies) = card.synergies.as_ref().filter(|s| !s.is_empty()) {
        let names = synergies.iter().map(|s| synergy_text(s.as_str())).collect();
        parts.push(UiText::with_vars(
            "arena.offerSynergy",
            [("n", UiText::join(names, ", "))],
        ));
    }
    if let Some(package) = package_score_text(card) {
        parts.push(package);
    }
    parts
}

/// 协同标签（`arenaSynergyI18nKey` + `tOr`）：`RELATED` 有专门的键，其余种族走 `race.*`，缺键写原 slug。
fn synergy_text(slug: &str) -> UiText {
    let key = if slug == "RELATED" {
        "arena.synergy.RELATED".to_string()
    } else {
        format!("race.{slug}")
    };
    UiText::key(key).or_missing(UiText::raw(slug))
}

/// 整组分的两个数与「部分组员有数据」的 `m/n`（`arenaPackageScoreText` / `appendArenaPackageStat` 共用）；
/// 没有整组分（普通三选一 / 子卡）时 `None`。
fn package_numbers(card: &ArenaOfferCard) -> Option<(String, String, Option<String>)> {
    let avg = card.package_avg.filter(|v| v.is_finite())?;
    let min = card.package_min.unwrap_or(avg);
    let partial = match (card.package_scored, card.package_size) {
        (Some(scored), Some(size)) if scored < size => Some(format!("{scored}/{size}")),
        _ => None,
    };
    Some((js_to_fixed(avg, 1), js_to_fixed(min, 1), partial))
}

/// 列表行尾 / 提示末段的整组分：「整组 均 55.2 · 低 51.0」，部分组员有数据时补「 · 3/4」。
fn package_score_text(card: &ArenaOfferCard) -> Option<UiText> {
    let (avg, min, partial) = package_numbers(card)?;
    let text = UiText::with_vars(
        "arena.packageScore",
        [("avg", UiText::raw(avg)), ("min", UiText::raw(min))],
    );
    Some(match partial {
        Some(partial) => UiText::join(vec![text, UiText::raw(partial)], SEP),
        None => text,
    })
}

/// 舞台整组分格的数值：`52.3 / 47.0`，部分组员有数据时补 ` · 2/3`。
fn package_cell(card: &ArenaOfferCard) -> Option<String> {
    let (avg, min, partial) = package_numbers(card)?;
    Some(match partial {
        Some(partial) => format!("{avg} / {min}{SEP}{partial}"),
        None => format!("{avg} / {min}"),
    })
}

/// 重抽建议行（`arenaRedraftCandidates` + `arenaRedraftLine`）：标了「可考虑替换」的牌按分从低到高，
/// 一张两份只标一份时写「×1」；没有可标的牌时 `None`。
fn redraft_hint(redraft: Option<&ArenaRedraftVM>) -> Option<UiText> {
    let names: Vec<String> = redraft?
        .cards
        .iter()
        .filter_map(|c| {
            let replace = c.replace_count.filter(|n| *n > 0)?;
            let name = display_name(&c.name, &c.card_id);
            Some(if c.count > 1 {
                format!("{name} ×{replace}")
            } else {
                name
            })
        })
        .collect();
    if names.is_empty() {
        return None;
    }
    Some(UiText::with_vars(
        "arena.redraftHint",
        [("names", UiText::raw(names.join(SEP)))],
    ))
}

/// 统计模式标签（`arena.mode.normal` / `arena.mode.underground`）。
fn mode_text(mode: ArenaStatsMode) -> UiText {
    UiText::key(match mode {
        ArenaStatsMode::Normal => "arena.mode.normal",
        ArenaStatsMode::Underground => "arena.mode.underground",
    })
}

/// 职业分表的样本口径：「{职业} 职业样本」（职业名 `class.<大写>`）；`global` 不在这里写。
fn class_stats_text(ctx: ArenaStatContext) -> Option<UiText> {
    let code = ctx.class_code()?;
    Some(UiText::with_vars(
        "arena.statsClass",
        [("klass", UiText::key(format!("class.{code}")))],
    ))
}

/// 有的几段以 ` · ` 连接；一段都没有时 `None`。
fn join_present<const N: usize>(bits: [Option<UiText>; N]) -> Option<UiText> {
    let bits: Vec<UiText> = bits.into_iter().flatten().collect();
    (!bits.is_empty()).then(|| UiText::join(bits, SEP))
}

/// `p.name || p.cardId`。
fn display_name(name: &str, card_id: &str) -> String {
    let shown = if name.is_empty() { card_id } else { name };
    shown.to_string()
}

/// `fmt(key, { n })`，`n` 是宿主已格式化好的数字串。
fn fmt_n(key: &str, n: String) -> UiText {
    UiText::with_vars(key, [("n", UiText::raw(n))])
}

/// `fmt('cloud.wr', { n: Math.round(wr) })`。
fn wr_text(wr: f64) -> UiText {
    fmt_n("cloud.wr", js_number_to_string(js_round(wr)))
}

/// `fmt('meta.sampleN', { n })`。
fn sample_text(n: String) -> UiText {
    fmt_n("meta.sampleN", n)
}

/// 评分标签（`arenaOfferScoreLabel`）：有限的 `rankScore` 写一位小数。
fn score_label(rank_score: Option<f64>) -> Option<String> {
    rank_score
        .filter(|s| s.is_finite())
        .map(|s| js_to_fixed(s, 1))
}

/// 验证传说组评分、低样本展示、形状与注记、统计缺失原因和独立窗等待卡。
/// 文案按 `locales/zh-CN.json` 渲染后比对。
#[cfg(test)]
mod tests {
    use super::*;
    use hm_contract::types::ArenaOfferSource;
    use std::collections::HashMap;

    /// `locales/<lang>.json`（扁平键 → 文案）。
    fn dict(lang: &str) -> HashMap<String, String> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../locales")
            .join(format!("{lang}.json"));
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("读 {} 失败：{e}", path.display()));
        serde_json::from_str(&text).expect("字典不是扁平的 JSON 对象")
    }

    /// 测试用渲染（`UiText` 规则）：`parts` 以分隔连接；`key` 查字典，缺键走
    /// `fallback`、再缺写键名，`vars` 逐个替换 `{name}`；否则 `raw`。
    fn render(text: &UiText, dict: &HashMap<String, String>) -> String {
        if let Some(parts) = &text.parts {
            let sep = match &text.sep_key {
                Some(k) => dict.get(k).cloned().unwrap_or_else(|| k.clone()),
                None => text.sep.clone().unwrap_or_default(),
            };
            return parts
                .iter()
                .map(|p| render(p, dict))
                .collect::<Vec<_>>()
                .join(&sep);
        }
        if let Some(key) = &text.key {
            let Some(template) = dict.get(key) else {
                return text
                    .fallback
                    .as_deref()
                    .map_or_else(|| key.clone(), |f| render(f, dict));
            };
            let mut out = template.clone();
            for (name, value) in text.vars.iter().flatten() {
                out = out.replace(&format!("{{{name}}}"), &render(value, dict));
            }
            return out;
        }
        text.raw.clone().unwrap_or_default()
    }

    fn zh_render(text: &UiText) -> String {
        render(text, &dict("zh-CN"))
    }

    /// 字典里的一条（缺键直接红：用例引用的键必须真实存在）。
    fn zh_key(key: &str) -> String {
        dict("zh-CN")
            .get(key)
            .cloned()
            .unwrap_or_else(|| panic!("zh-CN 缺键 {key}"))
    }

    /// 测试候选默认 cost 为 1、n 为 5000；各用例可覆盖字段。
    fn card(id: &str, name: &str) -> ArenaOfferCard {
        ArenaOfferCard {
            card_id: id.into(),
            name: name.into(),
            cost: 1,
            ..ArenaOfferCard::default()
        }
    }

    fn offer(cards: Vec<ArenaOfferCard>) -> ArenaOfferVM {
        ArenaOfferVM {
            cards,
            source: ArenaOfferSource::Memory,
            ..ArenaOfferVM::default()
        }
    }

    /// 内存读取与云统计都开着，侧车无异常。
    fn input<'a>(
        offer: Option<&'a ArenaOfferVM>,
        redraft: Option<&'a ArenaRedraftVM>,
    ) -> ArenaDraftInput<'a> {
        ArenaDraftInput {
            offer,
            redraft,
            mem_reader: None,
            memory_reader_enabled: true,
            cloud_stats_enabled: true,
            cards: None,
        }
    }

    /// 两张标了替换（一张两份全标）、一张强卡不标。
    fn redraft_fixture() -> ArenaRedraftVM {
        let row =
            |id: &str, name: &str, cost: i64, count: i64, score: f64, replace: Option<i64>| {
                ArenaRedraftCardVM {
                    card_id: id.into(),
                    name: name.into(),
                    cost,
                    count,
                    score: Some(score),
                    replace_count: replace,
                    ..ArenaRedraftCardVM::default()
                }
            };
        ArenaRedraftVM {
            run_id: "r1".into(),
            replace_n: 5,
            cards: vec![
                row("W1", "弱卡一", 2, 2, 41.0, Some(2)),
                row("W2", "弱卡二", 3, 1, 42.0, Some(1)),
                row("S1", "强卡", 4, 1, 60.0, None),
            ],
            ..ArenaRedraftVM::default()
        }
    }

    /// 三选一：三张传说组父卡（C 只有 2/3 组员有数据）+ 一张 A 的礼包子卡。
    fn assist_offer() -> ArenaOfferVM {
        let package = |c: ArenaOfferCard, avg: f64, min: f64, scored: i64| ArenaOfferCard {
            package_avg: Some(avg),
            package_min: Some(min),
            package_size: Some(3),
            package_scored: Some(scored),
            ..c
        };
        let with_n = |c: ArenaOfferCard| ArenaOfferCard { n: Some(5000), ..c };
        ArenaOfferVM {
            stats_mode: Some(ArenaStatsMode::Underground),
            stats_context: Some(ArenaStatContext::Global),
            ..offer(vec![
                package(with_n(card("LEG_A", "传说 A")), 52.3, 47.0, 3),
                ArenaOfferCard {
                    is_package_card: Some(true),
                    package_of: Some("LEG_A".into()),
                    ..with_n(card("A_1", "A1"))
                },
                package(
                    ArenaOfferCard {
                        recommended: Some(true),
                        ..with_n(card("LEG_B", "传说 B"))
                    },
                    57.0,
                    56.0,
                    3,
                ),
                package(with_n(card("LEG_C", "传说 C")), 54.5, 54.0, 2),
            ])
        }
    }

    /// 传说组整组分与重抽「可考虑替换」提示同时投影到悬浮层。
    #[test]
    fn assist_package_cells_and_redraft_line() {
        let offer = assist_offer();
        let redraft = redraft_fixture();

        // ① 三选一舞台：每张父卡一格整组分，子卡不上舞台
        let vm = arena_draft_vm(&input(Some(&offer), Some(&redraft)));
        assert_eq!(vm.stage.kind, ArenaDraftStageKind::Offer);
        let ids: Vec<&str> = vm.stage.cards.iter().map(|w| w.card_id.as_str()).collect();
        assert_eq!(ids, ["LEG_A", "LEG_B", "LEG_C"], "三张父卡");
        let cells: Vec<Option<&str>> = vm
            .stage
            .cards
            .iter()
            .map(|w| w.package.as_deref())
            .collect();
        assert_eq!(
            cells,
            [
                Some("52.3 / 47.0"),
                Some("57.0 / 56.0"),
                Some("54.5 / 54.0 · 2/3"),
            ],
            "只有部分组员有数据时写明"
        );
        assert!(vm.stage.cards[1].recommended && !vm.stage.cards[0].recommended);

        // ② 重抽中：三选一下面多一行建议，只列标了的牌，措辞是建议
        let line = zh_render(
            vm.stage
                .redraft
                .as_ref()
                .expect("重抽中舞台缺「可考虑替换」一行"),
        );
        assert!(
            line.contains("弱卡一 ×2") && line.contains("弱卡二"),
            "{line}"
        );
        assert!(!line.contains("强卡"), "没标的牌不进建议：{line}");
        assert!(line.contains("可考虑替换"), "措辞必须是建议：{line}");

        // ③ 改牌阶段（没有三选一）：舞台给重抽建议，不再挂「读不到候选」
        let vm = arena_draft_vm(&input(None, Some(&redraft)));
        assert_eq!(vm.stage.kind, ArenaDraftStageKind::Redraft);
        assert!(vm.stage.redraft.is_some() && vm.stage.miss.is_none());
        assert!(vm.stage.cards.is_empty());

        // 重抽参考没了（例如云统计关）：退回原因胶囊。
        let vm = arena_draft_vm(&input(None, None));
        assert_eq!(vm.stage.kind, ArenaDraftStageKind::Miss);
        assert!(vm.stage.redraft.is_none() && vm.stage.miss.is_some());
    }

    /// 同一组夹具在独立竞技场窗：候选逐行（与 `hs.arenaOffer.cards` 同序）、行尾整组分、重抽分节接在后面；
    /// 改牌阶段只给重抽分节（`renderArenaDraftListPanel` / `appendArenaRedraftSection`）。
    #[test]
    fn assist_list_rows_and_redraft_section() {
        let offer = assist_offer();
        let redraft = redraft_fixture();
        let vm = arena_draft_vm(&input(Some(&offer), Some(&redraft)));
        let list = &vm.list;
        assert_eq!(list.kind, ArenaDraftListKind::Offer);
        let ids: Vec<&str> = list.rows.iter().map(|r| r.card_id.as_str()).collect();
        assert_eq!(
            ids,
            ["LEG_A", "A_1", "LEG_B", "LEG_C"],
            "行与候选同序一一对应"
        );
        let packages: Vec<Option<String>> = list
            .rows
            .iter()
            .map(|r| r.package.as_ref().map(zh_render))
            .collect();
        assert_eq!(
            packages,
            [
                Some("整组 均 52.3 · 低 47.0".to_string()),
                None,
                Some("整组 均 57.0 · 低 56.0".to_string()),
                Some("整组 均 54.5 · 低 54.0 · 2/3".to_string()),
            ]
        );
        // 推荐行右侧写「推荐」；没有评分的行右侧空、没有胜率的行没有胜率格与提示
        assert_eq!(
            list.rows[2].right.as_ref().map(zh_render),
            Some(zh_key("arena.offerRecommended"))
        );
        assert!(list.rows[0].right.is_none() && list.rows[0].pct.is_none());
        assert!(list.rows[0].tip.is_none());
        assert!(list.stats_miss.is_none(), "有整组分就不算统计全缺");
        assert_eq!(
            list.sub.as_ref().map(zh_render).as_deref(),
            Some("地下竞技场统计 · 全职业样本")
        );

        let section = list.redraft.as_ref().expect("重抽中列表尾部缺重抽分节");
        assert_eq!(
            zh_render(&section.sub),
            zh_key("arena.redraftSub").replace("{n}", "5")
        );
        let rights: Vec<Option<String>> = section
            .rows
            .iter()
            .map(|r| r.right.as_ref().map(zh_render))
            .collect();
        assert_eq!(
            rights,
            [
                Some(zh_key("arena.redraftReplaceN").replace("{n}", "2")),
                Some(zh_key("arena.redraftReplace")),
                None,
            ]
        );
        let pcts: Vec<String> = section.rows.iter().map(|r| zh_render(&r.pct)).collect();
        assert_eq!(pcts, ["41.0", "42.0", "60.0"]);
        // 只有替换说明一项的行也有提示；什么都没有的行（强卡：无胜率 / 样本 / 不标）没有提示
        assert_eq!(
            section.rows[0].tip.as_ref().map(zh_render),
            Some(zh_key("arena.redraftTip"))
        );
        assert!(section.rows[2].tip.is_none());
        // 入组样本少的行照常出分与胜率 / 样本，不加「样本少」。
        let low = redraft_row(&ArenaRedraftCardVM {
            wr: Some(48.0),
            n: Some(30),
            low_data: Some(true),
            ..redraft_fixture().cards[2].clone()
        });
        assert_eq!(zh_render(&low.pct), "60.0");
        assert_eq!(
            low.tip.as_ref().map(zh_render),
            Some(format!(
                "48% · {}",
                zh_key("meta.sampleN").replace("{n}", "30")
            ))
        );

        // 改牌阶段：没有三选一，只给重抽参考
        let vm = arena_draft_vm(&input(None, Some(&redraft)));
        assert_eq!(vm.list.kind, ArenaDraftListKind::Redraft);
        assert!(vm.list.redraft.is_some() && vm.list.rows.is_empty());
        assert!(vm.list.waiting.is_none() && vm.list.sub.is_none());
    }

    /// 舞台：样本量写进格子，影响值带 ▲▼，舞台下方出来源注记；入组样本少的牌照常出分，不挂「样本少」。
    #[test]
    fn stage_low_sample_head_shapes_and_note() {
        let offer = ArenaOfferVM {
            stats_mode: Some(ArenaStatsMode::Normal),
            stats_context: Some(ArenaStatContext::Global),
            ..offer(vec![
                ArenaOfferCard {
                    n: Some(2400),
                    drawn_impact: Some(1.2),
                    deck_impact: Some(0.8),
                    pick_rate: Some(71.0),
                    recommended: Some(true),
                    ..card("CS2_029", "火球术")
                },
                ArenaOfferCard {
                    n: Some(1800),
                    drawn_impact: Some(-0.4),
                    deck_impact: Some(0.0),
                    ..card("CS2_033", "水元素")
                },
                ArenaOfferCard {
                    n: Some(37),
                    drawn_impact: Some(0.3),
                    low_data: Some(true),
                    ..card("LOOT_062", "狗头人地卜师")
                },
            ])
        };
        let vm = arena_draft_vm(&input(Some(&offer), None));
        let stage = &vm.stage;
        assert_eq!(stage.kind, ArenaDraftStageKind::Offer);
        assert_eq!(stage.cards.len(), 3, "三选一舞台没出来");
        assert!(stage.with_head, "三格里有一格要头行就三格都出");
        let low = &stage.cards[2];
        assert_eq!(
            low.sample.as_ref().map(zh_render),
            Some(zh_key("meta.sampleN").replace("{n}", "37")),
            "样本量没写进格子"
        );
        assert_eq!(
            zh_render(&low.tip),
            format!(
                "狗头人地卜师 · {}",
                zh_key("meta.sampleN").replace("{n}", "37")
            ),
            "只有样本量时，提示仅显示牌名和样本数"
        );
        // 大样本压缩成 2.4k
        let first = &stage.cards[0];
        assert_eq!(
            first.sample.as_ref().map(zh_render),
            Some(zh_key("meta.sampleN").replace("{n}", "2.4k"))
        );
        // 影响值形状通道：正 ▲ 负 ▼，零不挂；没有值的格整格不出。
        let tones = |w: &ArenaDraftWidgetVM| -> Vec<Option<ArenaStatTone>> {
            w.stats.iter().map(|c| c.tone).collect()
        };
        assert_eq!(
            tones(first),
            [
                Some(ArenaStatTone::ImpactPos),
                Some(ArenaStatTone::ImpactPos),
                None,
            ]
        );
        assert_eq!(
            tones(&stage.cards[1]),
            [
                Some(ArenaStatTone::ImpactNeg),
                Some(ArenaStatTone::ImpactMid)
            ]
        );
        let values: Vec<&str> = first.stats.iter().map(|c| c.value.as_str()).collect();
        assert_eq!(values, ["1.20", "0.80", "71.0%"]);
        let values: Vec<&str> = stage.cards[1]
            .stats
            .iter()
            .map(|c| c.value.as_str())
            .collect();
        assert_eq!(values, ["-0.40", "0.00"]);
        let labels: Vec<String> = first.stats.iter().map(|c| zh_render(&c.label)).collect();
        assert_eq!(
            labels,
            [
                zh_key("arena.offerDrawnImpactLabel"),
                zh_key("arena.offerDeckImpactLabel"),
                zh_key("arena.offerPickRateLabel"),
            ]
        );
        // 只有 6+ 胜选取率：剩下的那一格带自己的标签
        let only_high = widget_vm(
            &ArenaOfferCard {
                pick_rate_high_wins: Some(12.5),
                drawn_impact: Some(f64::NAN),
                ..card("X1", "X")
            },
            false,
            false,
        );
        assert_eq!(
            only_high
                .stats
                .iter()
                .map(|c| (zh_render(&c.label), c.value.as_str()))
                .collect::<Vec<_>>(),
            [(zh_key("arena.refPickRateHigh"), "12.5%")]
        );
        let no_placeholder = stage
            .cards
            .iter()
            .flat_map(|w| &w.stats)
            .all(|c| c.value != "—");
        assert!(no_placeholder);
        // 舞台下方注记：统计模式 + 样本口径
        let note = zh_render(stage.note.as_ref().expect("舞台下方没有注记"));
        assert!(note.contains(&zh_key("arena.mode.normal")), "{note}");
        assert!(note.contains(&zh_key("arena.statsGlobal")), "{note}");
        // 线上形状：格类名即 CSS 类名
        assert_eq!(
            serde_json::to_value(&first.stats[0]).expect("序列化"),
            serde_json::json!({
                "label": { "key": "arena.offerDrawnImpactLabel" },
                "value": "1.20",
                "tone": "impact-pos",
            })
        );
        assert_eq!(
            serde_json::to_value(&first.stats[2]).expect("序列化"),
            serde_json::json!({ "label": { "key": "arena.offerPickRateLabel" }, "value": "71.0%" })
        );
    }

    /// 三张都没有样本量、也都不是样本少：不出格头行，`sample` 一律缺省。
    #[test]
    fn stage_without_samples_has_no_head() {
        let cards = (0..3_i32)
            .map(|i| ArenaOfferCard {
                drawn_impact: Some(0.1 * f64::from(i)),
                ..card(&format!("C{i}"), "X")
            })
            .collect();
        let offer = offer(cards);
        let vm = arena_draft_vm(&input(Some(&offer), None));
        assert!(!vm.stage.with_head);
        assert!(vm.stage.cards.iter().all(|w| w.sample.is_none()));
        assert!(vm.stage.note.is_none(), "统计模式与口径都缺省时没有注记");
    }

    /// 竞技场选秀没有候选：舞台出原因胶囊 + 主窗参考榜指引，不整片消失。
    #[test]
    fn stage_miss_reasons_follow_actionability() {
        let miss_with = |mem: Option<MemReaderVM>, memory_on: bool| -> String {
            let vm = arena_draft_vm(&ArenaDraftInput {
                mem_reader: mem.as_ref(),
                memory_reader_enabled: memory_on,
                ..input(None, None)
            });
            assert_eq!(vm.stage.kind, ArenaDraftStageKind::Miss);
            zh_render(vm.stage.miss.as_ref().expect("缺原因胶囊"))
        };
        let text = miss_with(
            Some(MemReaderVM {
                attached: true,
                arena_miss: Some("DraftDisplay:noInst".into()),
                ..MemReaderVM::default()
            }),
            true,
        );
        assert!(text.contains(&zh_key("arena.missNoCandidates")), "{text}");
        assert!(
            text.contains(&zh_key("arena.missRefHint")),
            "缺主窗参考榜指引：{text}"
        );
        let text = miss_with(
            Some(MemReaderVM {
                access_denied: Some(true),
                arena_miss: Some("DraftDisplay:noInst".into()),
                ..MemReaderVM::default()
            }),
            true,
        );
        assert!(text.contains(&zh_key("arena.missAccessDenied")), "{text}");
        let text = miss_with(
            Some(MemReaderVM {
                attached: true,
                offsets_suspect: Some(true),
                ..MemReaderVM::default()
            }),
            true,
        );
        assert!(text.contains(&zh_key("arena.missOffsets")), "{text}");
        // 没开内存读取压过一切
        let text = miss_with(
            Some(MemReaderVM {
                access_denied: Some(true),
                ..MemReaderVM::default()
            }),
            false,
        );
        assert!(
            text.contains(&zh_key("overlay.arenaDraftNeedMemory")),
            "{text}"
        );
        // 什么异常都没有：仍在等待；空串的 arenaMiss 不算读不到。
        let text = miss_with(
            Some(MemReaderVM {
                attached: true,
                arena_miss: Some(String::new()),
                ..MemReaderVM::default()
            }),
            true,
        );
        assert_eq!(
            text,
            format!(
                "{} · {}",
                zh_key("arena.offerWaiting"),
                zh_key("arena.missRefHint")
            )
        );
    }

    /// 三选一舞台统计全缺（云统计关 / 拉取失败）时出一枚原因胶囊，不画三格全「—」。
    #[test]
    fn stage_stats_missing_pill() {
        let bare = || {
            vec![
                ArenaOfferCard {
                    cost: 4,
                    ..card("CS2_029", "火球术")
                },
                ArenaOfferCard {
                    cost: 4,
                    ..card("CS2_033", "水元素")
                },
                ArenaOfferCard {
                    cost: 2,
                    ..card("LOOT_062", "狗头人地卜师")
                },
            ]
        };
        let drafting = |cloud: bool, cards: Vec<ArenaOfferCard>| {
            let offer = ArenaOfferVM {
                stats_mode: Some(ArenaStatsMode::Normal),
                ..offer(cards)
            };
            arena_draft_vm(&ArenaDraftInput {
                cloud_stats_enabled: cloud,
                ..input(Some(&offer), None)
            })
        };
        // ① 云统计关着：原因胶囊指向开关（不带参考榜指引），三格「—」不再画
        let vm = drafting(false, bare());
        assert_eq!(vm.stage.kind, ArenaDraftStageKind::Miss);
        assert_eq!(
            vm.stage.miss.as_ref().map(zh_render),
            Some(zh_key("arena.offerNeedCloud"))
        );
        assert!(vm.stage.cards.is_empty(), "统计全缺时不该再画三格全「—」");
        // ② 云统计开着但没拉到 / 本池无样本：换一句原因
        let vm = drafting(true, bare());
        assert_eq!(
            vm.stage.miss.as_ref().map(zh_render),
            Some(zh_key("arena.statsMissNoData"))
        );
        // ③ 有统计：照常三格评分，不挂原因胶囊
        let scored = bare()
            .into_iter()
            .enumerate()
            .map(|(i, c)| {
                let i = f64::from(u8::try_from(i).expect("三张"));
                ArenaOfferCard {
                    n: Some(1200),
                    drawn_impact: Some(0.5 - i),
                    pick_rate: Some(40.0 + i),
                    ..c
                }
            })
            .collect();
        let vm = drafting(true, scored);
        assert_eq!(vm.stage.kind, ArenaDraftStageKind::Offer);
        assert_eq!(vm.stage.cards.len(), 3, "有统计时三格评分没回来");
        assert!(vm.stage.miss.is_none(), "有统计时不该挂原因胶囊");
    }

    /// 礼包弹层只有子卡（父卡不足 3 张）：舞台不画评分格，退回原因胶囊；列表照常逐行。
    /// 真机缺陷 #11（2026-10-14 `draft:9536685330`）：选英雄三选一是皮肤卡号，卡牌统计表里没有——
    /// 舞台按职业总表画「职业名 → 职业胜率」；云统计缺失时与普通三选一统计全缺同口径出原因胶囊（不画「—」），
    /// 只缺一张时那张不出格。
    #[test]
    fn hero_choice_stage_draws_class_cells() {
        let heroes = || {
            vec![
                card("HERO_01q", "冬天爷爷麦格尼"),
                card("HERO_09aa", "勇士泰兰德"),
                card("HERO_04bs", "芬利与梅森"),
            ]
        };
        let labels = |vm: &ArenaDraftVM| -> Vec<String> {
            vm.stage
                .cards
                .iter()
                .flat_map(|w| &w.stats)
                .map(|c| zh_render(&c.label))
                .collect()
        };
        // ① 云统计缺失：整块换成原因胶囊，不画三格「—」
        let bare = offer(heroes());
        let vm = arena_draft_vm(&input(Some(&bare), None));
        assert_eq!(vm.stage.kind, ArenaDraftStageKind::Miss);
        assert!(vm.stage.cards.is_empty() && vm.stage.note.is_none());
        assert_eq!(
            vm.stage.miss.as_ref().map(zh_render),
            Some(zh_key("arena.statsMissNoData"))
        );
        let off = arena_draft_vm(&ArenaDraftInput {
            cloud_stats_enabled: false,
            ..input(Some(&bare), None)
        });
        assert_eq!(
            off.stage.miss.as_ref().map(zh_render),
            Some(zh_key("arena.offerNeedCloud"))
        );
        // 只缺一张的胜率：那张不出格，其余照画
        let partial = offer(
            heroes()
                .into_iter()
                .zip([Some(48.2), None, Some(50.0)])
                .map(|(c, wr)| ArenaOfferCard { wr, ..c })
                .collect(),
        );
        let vm = arena_draft_vm(&input(Some(&partial), None));
        assert_eq!(vm.stage.kind, ArenaDraftStageKind::Offer);
        let counts: Vec<usize> = vm.stage.cards.iter().map(|w| w.stats.len()).collect();
        assert_eq!(counts, [1, 0, 1]);
        assert_eq!(labels(&vm), vec!["战士", "圣骑士"]);
        // ② 宿主按职业总表填了胜率 / 场次：格内写职业胜率，最高的挂推荐
        let scored = ArenaOfferVM {
            stats_mode: Some(ArenaStatsMode::Normal),
            ..offer(
                heroes()
                    .into_iter()
                    .zip([(48.2, false), (53.75, true), (50.0, false)])
                    .map(|(c, (wr, best))| ArenaOfferCard {
                        wr: Some(wr),
                        n: Some(120_000),
                        recommended: Some(best),
                        ..c
                    })
                    .collect(),
            )
        };
        let vm = arena_draft_vm(&input(Some(&scored), None));
        assert_eq!(vm.stage.kind, ArenaDraftStageKind::Offer);
        let values: Vec<&str> = vm
            .stage
            .cards
            .iter()
            .map(|w| w.stats[0].value.as_str())
            .collect();
        assert_eq!(values, vec!["48.2%", "53.8%", "50.0%"]);
        assert!(vm.stage.cards[1].recommended);
        assert_eq!(vm.list.sub, vm.stage.note);
        assert_eq!(vm.list.rows[1].tip.as_ref(), Some(&vm.stage.cards[1].tip));
        assert!(zh_render(&vm.stage.cards[1].tip).contains(&zh_key("matches.byClass")));
        assert_eq!(
            vm.stage.note.as_ref().map(zh_render),
            Some(format!(
                "{}{SEP}{}",
                zh_key("arena.mode.normal"),
                zh_key("matches.byClass")
            ))
        );
    }

    #[test]
    fn opened_package_stage_follows_visible_slots_and_restores_parents() {
        let mut offer = assist_offer();
        offer.cards.push(ArenaOfferCard {
            card_id: "B_2".into(),
            is_package_card: Some(true),
            wr: Some(51.2),
            wr_kind: Some(ArenaWrKind::Drawn),
            ..Default::default()
        });
        let mem = MemReaderVM {
            arena_package_popup: Some(vec!["B_2".into(), "A_1".into(), "B_2".into()]),
            ..Default::default()
        };
        let stage_for = |offer: &ArenaOfferVM, mem| {
            arena_draft_vm(&ArenaDraftInput {
                mem_reader: mem,
                ..input(Some(offer), None)
            })
            .stage
        };
        let ids = |stage: &ArenaDraftStageVM| {
            stage
                .cards
                .iter()
                .map(|w| w.card_id.clone())
                .collect::<Vec<_>>()
        };
        let opened = stage_for(&offer, Some(&mem));
        assert_eq!(ids(&opened), ["B_2", "A_1", "B_2"]);
        assert_eq!(opened.cards[0].stats[0].value, "51.2%");
        assert_eq!(
            zh_render(&opened.cards[0].stats[0].label),
            zh_key("arena.refDrawnWr")
        );
        assert!(opened.cards.iter().all(|w| !w.recommended));
        assert_eq!(ids(&stage_for(&offer, None)), ["LEG_A", "LEG_B", "LEG_C"]);
        offer.cards.retain(|c| c.is_package_card == Some(true));
        assert_eq!(ids(&stage_for(&offer, Some(&mem))), ids(&opened));
        offer.cards.pop();
        assert!(stage_for(&offer, Some(&mem)).cards.is_empty());
    }

    #[test]
    fn stage_needs_exactly_three_parents() {
        let offer = offer(
            (0..4)
                .map(|i| ArenaOfferCard {
                    is_package_card: Some(true),
                    wr: Some(50.0),
                    ..card(&format!("P{i}"), "子卡")
                })
                .collect(),
        );
        let vm = arena_draft_vm(&input(Some(&offer), None));
        assert_eq!(vm.stage.kind, ArenaDraftStageKind::Miss);
        assert_eq!(vm.list.kind, ArenaDraftListKind::Offer);
        assert_eq!(vm.list.rows.len(), 4);
    }

    /// 独立竞技场窗复用舞台的五档等待原因；候选统计全缺时在列表顶出原因。
    #[test]
    fn list_waiting_reason_and_stats_missing_note() {
        // ① 还没读到候选：等待卡写的是舞台同一套原因（无权读取炉石进程），不带参考榜指引
        let mem = MemReaderVM {
            attached: true,
            access_denied: Some(true),
            ..MemReaderVM::default()
        };
        let vm = arena_draft_vm(&ArenaDraftInput {
            mem_reader: Some(&mem),
            ..input(None, None)
        });
        assert_eq!(vm.list.kind, ArenaDraftListKind::Waiting);
        assert_eq!(
            vm.list.waiting.as_ref().map(zh_render),
            Some(zh_key("arena.missAccessDenied")),
            "独立窗等待原因与舞台口径不一"
        );
        assert!(vm.list.sub.is_none() && vm.list.rows.is_empty());
        // 没有任何异常：等待选牌界面
        let vm = arena_draft_vm(&input(None, None));
        assert_eq!(
            vm.list.waiting.as_ref().map(zh_render),
            Some(zh_key("arena.offerWaiting"))
        );
        // ② 读到三张候选但统计全缺（云统计关）：照常列牌，顶上一行说明
        let offer = offer(vec![
            card("CS2_029", "火球术"),
            card("CS2_033", "水元素"),
            card("LOOT_062", "狗头人地卜师"),
        ]);
        let vm = arena_draft_vm(&ArenaDraftInput {
            cloud_stats_enabled: false,
            ..input(Some(&offer), None)
        });
        assert_eq!(vm.list.kind, ArenaDraftListKind::Offer);
        assert_eq!(vm.list.rows.len(), 3, "前置：三张候选照常成行");
        assert_eq!(
            vm.list.stats_miss.as_ref().map(zh_render),
            Some(zh_key("arena.offerNeedCloud"))
        );
        assert!(vm.list.redraft.is_none());
    }

    /// 评分说明（`arenaOfferTip`）逐段：顺序、`Math.round`、`toFixed(1)` 平局取大、`String(deckAdj)`、
    /// 协同标签 `tOr` 回退原 slug；入组样本少不加说明；舞台整块提示前面多一段名字，列表胜率格提示没有。
    #[test]
    fn offer_tip_parts_follow_ts_order_and_number_formats() {
        let c = ArenaOfferCard {
            wr: Some(55.5),
            wr_kind: Some(ArenaWrKind::Drawn),
            n: Some(5000),
            played_wr: Some(52.4),
            played_n: Some(300),
            pick_rate_impact: Some(5.5),
            projected_deck_score: Some(54.25),
            rank_score: Some(54.25),
            deck_adj: Some(-1.2),
            synergies: Some(vec!["MURLOC".into(), "RELATED".into(), "ZZZ".into()]),
            low_data: Some(true),
            ..card("CS2_029", "火球术")
        };
        let expect = [
            zh_key("arena.refDrawnWr"),
            "56%".to_string(),
            zh_key("meta.sampleN").replace("{n}", "5000"),
            format!("{} 52% (300)", zh_key("arena.refPlayedWr")),
            zh_key("arena.offerPickRateImpact").replace("{n}", "5.5"),
            zh_key("arena.offerProjected").replace("{n}", "54.3"),
            zh_key("arena.offerScore").replace("{n}", "54.3"),
            zh_key("arena.offerDeckAdj").replace("{n}", "-1.2"),
            zh_key("arena.offerSynergy").replace(
                "{n}",
                &format!(
                    "{}, {}, ZZZ",
                    zh_key("race.MURLOC"),
                    zh_key("arena.synergy.RELATED")
                ),
            ),
        ]
        .join(" · ");
        let row = row_vm(&c, ArenaChoiceKind::Card);
        assert_eq!(row.tip.as_ref().map(zh_render), Some(expect.clone()));
        assert_eq!(row.pct.as_ref().map(zh_render).as_deref(), Some("56%"));
        assert_eq!(
            row.right.as_ref().map(zh_render),
            Some(zh_key("arena.offerScore").replace("{n}", "54.3"))
        );
        let widget = widget_vm(&c, true, false);
        assert_eq!(zh_render(&widget.tip), format!("火球术 · {expect}"));

        // 缺省口径：wrKind 缺省按入组；deckAdj 为 0 不出；没有名字时用 cardId
        let bare = ArenaOfferCard {
            deck_adj: Some(0.0),
            ..card("CS2_033", "")
        };
        assert_eq!(zh_render(&widget_vm(&bare, false, false).tip), "CS2_033");
        assert!(
            row_vm(&bare, ArenaChoiceKind::Card).tip.is_none(),
            "没有胜率时列表不挂提示"
        );
    }

    /// 舞台注记与列表副标题的口径差（`arenaDraftNote` vs `renderArenaDraftListPanel` 的 `ctxLabel`）。
    #[test]
    fn stage_note_and_list_sub_differ_when_context_missing() {
        let scored = |id: &str| ArenaOfferCard {
            wr: Some(50.0),
            ..card(id, "X")
        };
        // 统计模式 / 口径都缺省、有候选：舞台不写注记，列表写「全职业样本」
        let plain = offer(vec![scored("A"), scored("B"), scored("C")]);
        let vm = arena_draft_vm(&input(Some(&plain), None));
        assert!(vm.stage.note.is_none());
        assert_eq!(
            vm.list.sub.as_ref().map(zh_render),
            Some(zh_key("arena.statsGlobal"))
        );
        // 职业分表：两处同为「{职业} 职业样本」
        let class_offer = ArenaOfferVM {
            stats_mode: Some(ArenaStatsMode::Underground),
            stats_context: Some(ArenaStatContext::Mage),
            ..plain.clone()
        };
        let vm = arena_draft_vm(&input(Some(&class_offer), None));
        let want = format!(
            "{} · {}",
            zh_key("arena.mode.underground"),
            zh_key("arena.statsClass").replace("{klass}", &zh_key("class.MAGE"))
        );
        assert_eq!(vm.stage.note.as_ref().map(zh_render), Some(want.clone()));
        assert_eq!(vm.list.sub.as_ref().map(zh_render), Some(want));
        // 候选为空：列表的样本口径整段不写，只剩统计模式
        let empty = ArenaOfferVM {
            stats_mode: Some(ArenaStatsMode::Normal),
            stats_context: Some(ArenaStatContext::Global),
            ..offer(Vec::new())
        };
        let vm = arena_draft_vm(&input(Some(&empty), None));
        assert_eq!(vm.list.kind, ArenaDraftListKind::Waiting);
        assert_eq!(
            vm.list.sub.as_ref().map(zh_render),
            Some(zh_key("arena.mode.normal"))
        );
    }

    /// 宿主下发的每个文案键在两份字典里都有（带 `fallback` 的 `race.*` 协同标签除外：缺键本来就回退原 slug）。
    #[test]
    fn emitted_keys_exist_in_both_locales() {
        fn keys_of(text: &UiText, out: &mut Vec<String>) {
            if let Some(key) = &text.key {
                if text.fallback.is_none() {
                    out.push(key.clone());
                }
            }
            for value in text.vars.iter().flat_map(|m| m.values()) {
                keys_of(value, out);
            }
            for part in text.parts.iter().flatten() {
                keys_of(part, out);
            }
        }
        fn vm_texts(vm: &ArenaDraftVM) -> Vec<&UiText> {
            let mut texts: Vec<&UiText> = Vec::new();
            for w in &vm.stage.cards {
                texts.push(&w.tip);
                texts.extend(&w.sample);
                texts.extend(w.stats.iter().map(|c| &c.label));
            }
            texts.extend(&vm.stage.note);
            texts.extend(&vm.stage.redraft);
            texts.extend(&vm.stage.miss);
            texts.extend(&vm.list.sub);
            texts.extend(&vm.list.waiting);
            texts.extend(&vm.list.stats_miss);
            for r in &vm.list.rows {
                texts.extend(&r.right);
                texts.extend(&r.pct);
                texts.extend(&r.tip);
                texts.extend(&r.package);
            }
            if let Some(section) = &vm.list.redraft {
                texts.push(&section.sub);
                for r in &section.rows {
                    texts.extend(&r.right);
                    texts.push(&r.pct);
                    texts.extend(&r.tip);
                }
            }
            texts
        }
        let assist = assist_offer();
        let redraft = ArenaRedraftVM {
            cards: redraft_fixture()
                .cards
                .into_iter()
                .map(|c| ArenaRedraftCardVM {
                    wr: Some(50.0),
                    n: Some(80),
                    low_data: Some(true),
                    ..c
                })
                .chain(std::iter::once(ArenaRedraftCardVM {
                    card_id: "N1".into(),
                    count: 1,
                    ..ArenaRedraftCardVM::default()
                }))
                .collect(),
            ..redraft_fixture()
        };
        let rich = ArenaOfferVM {
            stats_context: Some(ArenaStatContext::Deathknight),
            stats_mode: Some(ArenaStatsMode::Normal),
            ..offer(vec![
                ArenaOfferCard {
                    wr: Some(55.0),
                    wr_kind: Some(ArenaWrKind::Drawn),
                    n: Some(80),
                    played_wr: Some(50.0),
                    played_n: Some(40),
                    pick_rate: Some(30.0),
                    pick_rate_high_wins: Some(35.0),
                    pick_rate_impact: Some(5.0),
                    projected_deck_score: Some(53.0),
                    rank_score: Some(53.0),
                    deck_adj: Some(0.6),
                    synergies: Some(vec!["RELATED".into(), "DRAGON".into()]),
                    low_data: Some(true),
                    drawn_impact: Some(1.0),
                    deck_impact: Some(-1.0),
                    ..card("R1", "一")
                },
                card("R2", "二"),
                card("R3", "三"),
            ])
        };
        let mem = MemReaderVM {
            offsets_suspect: Some(true),
            ..MemReaderVM::default()
        };
        let vms = [
            arena_draft_vm(&input(Some(&assist), Some(&redraft))),
            arena_draft_vm(&input(Some(&rich), None)),
            arena_draft_vm(&input(None, Some(&redraft))),
            arena_draft_vm(&ArenaDraftInput {
                mem_reader: Some(&mem),
                ..input(None, None)
            }),
            arena_draft_vm(&ArenaDraftInput {
                memory_reader_enabled: false,
                ..input(None, None)
            }),
            arena_draft_vm(&ArenaDraftInput {
                cloud_stats_enabled: false,
                ..input(
                    Some(&offer(vec![card("A", "a"), card("B", "b"), card("C", "c")])),
                    None,
                )
            }),
        ];
        let mut keys = Vec::new();
        for vm in &vms {
            for text in vm_texts(vm) {
                keys_of(text, &mut keys);
            }
        }
        keys.sort();
        keys.dedup();
        assert!(keys.len() >= 30, "覆盖面太窄：只收集到 {} 个键", keys.len());
        for lang in ["zh-CN", "en-US"] {
            let d = dict(lang);
            let missing: Vec<&String> = keys.iter().filter(|k| !d.contains_key(*k)).collect();
            assert!(missing.is_empty(), "{lang} 缺键：{missing:?}");
        }
    }

    /// 胜率数字串按 JS `String(Math.round(wr))`：超出定点区间写指数，`Math.round` 得到的 −0 写 0。
    #[test]
    fn win_rates_print_like_js_string() {
        assert_eq!(zh_render(&wr_text(1e21)), "1e+21%");
        assert_eq!(zh_render(&wr_text(-0.3)), "0%");
        assert_eq!(zh_render(&wr_text(55.5)), "56%");
    }

    #[test]
    fn near_zero_impact_snaps_to_unsigned_neutral_zero() {
        for raw in [-0.004, -1e-15, 0.0, 0.004] {
            let cell = impact_cell("arena.offerDeckImpactLabel", Some(raw)).unwrap();
            assert_eq!(cell.value, "0.00", "raw={raw}");
            assert_eq!(cell.tone, Some(ArenaStatTone::ImpactMid), "raw={raw}");
        }
        let neg = impact_cell("arena.offerDeckImpactLabel", Some(-0.006)).unwrap();
        assert_eq!(neg.value, "-0.01");
        assert_eq!(neg.tone, Some(ArenaStatTone::ImpactNeg));
        let pos = impact_cell("arena.offerDeckImpactLabel", Some(0.006)).unwrap();
        assert_eq!(pos.value, "0.01");
        assert_eq!(pos.tone, Some(ArenaStatTone::ImpactPos));
    }

    #[test]
    fn r10_hero_tier_tones_strategy_tip_and_package_popup() {
        let mut h1 = card("HERO_08", "吉安娜");
        h1.class_tier = Some("S".into());
        h1.wr = Some(56.0);
        let mut h2 = card("HERO_01", "加尔鲁什");
        h2.class_tier = Some("D".into());
        h2.wr = Some(45.0);
        let mut h3 = card("HERO_04", "乌瑟尔");
        h3.class_tier = Some("B".into());
        h3.wr = Some(51.0);
        let hero_offer = offer(vec![h1, h2, h3]);
        let vm = arena_draft_vm(&input(Some(&hero_offer), None));
        assert_eq!(vm.stage.cards[0].stats[1].tone, Some(ArenaStatTone::TierS));
        assert_eq!(
            vm.stage.cards[0]
                .hero_tip
                .as_ref()
                .and_then(|t| t.key.as_deref()),
            Some("arena.heroTip.MAGE")
        );
        assert_eq!(vm.stage.cards[1].stats[1].tone, Some(ArenaStatTone::TierD));
        assert_eq!(
            vm.stage.cards[1]
                .hero_tip
                .as_ref()
                .and_then(|t| t.key.as_deref()),
            Some("arena.heroTip.WARRIOR")
        );

        let mut p1 = card("P1", "甲");
        p1.is_package_card = Some(true);
        p1.wr = Some(55.0);
        let mut p2 = card("P2", "乙");
        p2.is_package_card = Some(true);
        p2.wr = Some(54.0);
        let mut p3 = card("P3", "丙");
        p3.is_package_card = Some(true);
        p3.wr = Some(53.0);
        let pkg_offer = offer(vec![
            card("L1", "传说一"),
            card("L2", "传说二"),
            card("L3", "传说三"),
            p1,
            p2,
            p3,
        ]);
        let mem = MemReaderVM {
            arena_package_popup: Some(vec!["P1".into(), "P2".into(), "P3".into()]),
            ..MemReaderVM::default()
        };
        let pvm = arena_draft_vm(&ArenaDraftInput {
            mem_reader: Some(&mem),
            ..input(Some(&pkg_offer), None)
        });
        assert_eq!(pvm.stage.package_popup, Some(true));
        assert_eq!(pvm.stage.cards.len(), 3);
    }
}
