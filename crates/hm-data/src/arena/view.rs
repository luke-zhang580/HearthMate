//! 竞技场轮次展示服务：逐抓评分、备牌区、参考榜、重抽与赛季投影。
//!
//! 输入只借用轮次、卡库和云统计；竞技场服务负责状态快照与缓存发布，本模块不取锁、不做 IO。
//! 从领域输入直接构造契约行，避免持久化 JSON → 插键 → IPC 反序列化的中间表示。

use hm_contract::ipc::{ArenaRunRow, ArenaRunSideboardRow};
use hm_contract::presentation::UiText;
use hm_contract::types::{
    ArenaDeckEntry, ArenaMode, ArenaOfferCard, ArenaRedraftVM, ArenaRun, ArenaSeasonModeVM,
    ArenaSeasonVM, ArenaStatContext, ArenaStatsMode,
};
use indexmap::IndexMap;

use super::{runs, season};
use crate::arena_pick_score::{self as score, ArenaStatBundle};
use crate::cards::CardsDb;
use crate::cloud::parse::{self as cloud, ArenaCardCloudStat, ArenaClassCloudStat};

/// 当拍侧车候选与场景；评分不依赖内存读取协议或宿主状态。
#[derive(Debug, Clone, Default)]
pub struct ArenaOfferInput {
    pub choices: Option<Vec<String>>,
    pub packages: Option<Vec<Vec<String>>>,
    pub package_popup: Option<Vec<String>>,
    /// 当前客户端选秀赛制，和候选来自同一帧。
    pub selected_mode: Option<ArenaMode>,
    pub scene: Option<String>,
}

/// 一批轮次共用的只读评分输入。关闭云统计时由调用方传入空统计束与职业表。
#[derive(Debug)]
pub struct ArenaViewBuilder<'a> {
    pub cards: &'a CardsDb,
    pub normal: ArenaStatBundle<'a, ArenaCardCloudStat>,
    pub underground: ArenaStatBundle<'a, ArenaCardCloudStat>,
    pub classes_normal: Option<&'a IndexMap<String, ArenaClassCloudStat>>,
    pub classes_underground: Option<&'a IndexMap<String, ArenaClassCloudStat>>,
}

/// 同一模式各职业等权，按总体标准差分档。样本不足或无职业差异时不分档。
fn arena_class_spread(table: &IndexMap<String, ArenaClassCloudStat>) -> Option<(f64, f64)> {
    let rates = table
        .values()
        .filter(|row| {
            cloud::ARENA_CLASS_CONTEXTS.contains(&row.player_class.as_str())
                && row.games >= cloud::ARENA_MIN_WR_SAMPLE
                && row.wr.is_finite()
        })
        .map(|row| row.wr);
    let count = rates.clone().count();
    if count < 2 {
        return None;
    }
    let mean = rates.clone().sum::<f64>() / count as f64;
    let deviation = (rates.map(|wr| (wr - mean).powi(2)).sum::<f64>() / count as f64).sqrt();
    (deviation > 0.0).then_some((mean, deviation))
}

fn recommend_hero_choice(cards: &mut [ArenaOfferCard]) {
    let qualified: Vec<f64> = cards
        .iter()
        .filter(|card| score::arena_offer_recommendable(card))
        .filter_map(|card| card.wr)
        .collect();
    if qualified.len() < 2 {
        return;
    }
    let best = qualified.into_iter().max_by(f64::total_cmp);
    if cards
        .iter()
        .filter(|card| score::arena_offer_recommendable(card) && card.wr == best)
        .count()
        == 1
    {
        for card in cards {
            card.recommended = Some(score::arena_offer_recommendable(card) && card.wr == best);
        }
    }
}

fn arena_class_tier(wr: f64, mean: f64, deviation: f64) -> &'static str {
    if wr >= mean + 1.5 * deviation {
        "S"
    } else if wr >= mean + deviation {
        "A"
    } else if wr >= mean {
        "B"
    } else if wr >= mean - deviation {
        "C"
    } else if wr >= mean - 1.5 * deviation {
        "D"
    } else {
        "E"
    }
}

/// 将 `HERO_SKINS`（及经典 `CS2_102_H3`）异画基础英雄技能（`*bp` / `*hp` / `CS2_*_H*` / `_gold` / `_Copy` 等）
/// 归一化回对应职业基础技能卡号大写（如 `HERO_08BP`），同时排除升级 2 级技能（`*bp2` / `*hp2` / `*_AT_132`）。
fn basic_power_skin_key(cards: &CardsDb, id: &str) -> Option<String> {
    let skin = cards.get(id)?;
    let root = hm_contract::deck_rules::basic_hero_card_id(skin.card_class.as_deref()?)?;
    let base = cards.get(&format!("{root}bp"))?;
    let lower_id = id.to_ascii_lowercase();
    let upgraded = lower_id.ends_with("bp2")
        || lower_id.ends_with("hp2")
        || lower_id.contains("bp2_")
        || lower_id.contains("hp2_")
        || lower_id.contains("_at_132");
    (skin.card_type.as_deref() == Some("HERO_POWER")
        && matches!(skin.set.as_deref(), Some("HERO_SKINS" | "LEGACY"))
        && !skin.id.eq_ignore_ascii_case(&base.id)
        && !upgraded
        && skin.cost == base.cost
        && skin.name == base.name)
        .then(|| base.id.to_ascii_uppercase())
}

/// 归一化后的竞技场「职业-英雄技能」分表键（异画皮肤先映射回基础技能，避免 404）。
#[must_use]
pub fn normalized_arena_hero_power_context(
    cards: &CardsDb,
    hero_class: Option<&str>,
    hero_power_card_id: Option<&str>,
) -> Option<String> {
    let power = hero_power_card_id.filter(|s| !s.is_empty())?;
    let normalized = basic_power_skin_key(cards, power);
    score::arena_hero_power_context(hero_class, Some(normalized.as_deref().unwrap_or(power)))
}

impl ArenaViewBuilder<'_> {
    fn basic_power_skin_key(&self, id: &str) -> Option<String> {
        basic_power_skin_key(self.cards, id)
    }

    /// 优先使用主职业和已选技能的胜负记录；没有这组记录时使用主职业全部对局。
    fn scoring_baseline<'a>(
        &'a self,
        row: &ArenaClassCloudStat,
        power_id: Option<&'a str>,
    ) -> (f64, f64, Option<&'a str>) {
        let power = power_id.and_then(|id| {
            let sample = row
                .hero_powers
                .get(&id.to_ascii_uppercase())
                .or_else(|| row.hero_powers.get(&self.basic_power_skin_key(id)?))?;
            let name = self
                .cards
                .get_by_alias(id)
                .map_or(id, |card| card.name.as_str());
            (sample.games.is_finite()
                && sample.wins.is_finite()
                && sample.games >= cloud::ARENA_MIN_WR_SAMPLE)
                .then_some((100.0 * sample.wins / sample.games, sample.games, Some(name)))
        });
        power.unwrap_or((row.wr, row.games, None))
    }

    fn power_stat_contexts(
        &self,
        hero_class: Option<&str>,
        hero_power_card_id: Option<&str>,
    ) -> Vec<String> {
        let mut out = Vec::new();
        let Some(power) = hero_power_card_id.filter(|s| !s.is_empty()) else {
            return out;
        };
        if let Some(ctx) = score::arena_hero_power_context(hero_class, Some(power)) {
            out.push(ctx);
        }
        if let Some(base) = self.basic_power_skin_key(power) {
            if let Some(ctx) = score::arena_hero_power_context(hero_class, Some(&base)) {
                if !out.contains(&ctx) {
                    out.push(ctx);
                }
            }
        }
        out
    }

    pub(super) fn attach_ready_deck_stats(
        &self,
        run: &ArenaRun,
        selected_mode: Option<ArenaMode>,
        rows: &mut [hm_contract::arena_draft::ArenaDraftedCardVM],
    ) {
        let stats_mode = selected_mode.or(run.mode).map(|m| match m {
            ArenaMode::Underground => score::ArenaStatsMode::Underground,
            ArenaMode::Normal => score::ArenaStatsMode::Normal,
        });
        let class =
            score::arena_hero_card_class(run.hero_card_id.as_deref(), |id| self.cards.class_of(id));
        let power_ctxs =
            self.power_stat_contexts(class.as_deref(), run.hero_power_card_id.as_deref());
        let picked = score::pick_arena_stat_bundle_with_power(
            stats_mode,
            class.as_deref(),
            &power_ctxs,
            &self.normal,
            &self.underground,
            true,
        );
        let Some(stats) = picked.map else { return };
        let global_stats = match picked.stats_context.as_deref() {
            Some(ctx) if ctx != "global" => match picked.stats_mode {
                Some(score::ArenaStatsMode::Underground) => self.underground.global,
                _ => self.normal.global,
            },
            _ => None,
        };
        let overview = match picked.stats_mode {
            Some(score::ArenaStatsMode::Underground) => self.classes_underground,
            _ => self.classes_normal,
        };
        let baseline = cloud::arena_class_row(overview, class.as_deref())
            .map(|row| self.scoring_baseline(row, run.hero_power_card_id.as_deref()));
        for row in rows {
            if let (Some(stat), _) =
                score::lookup_arena_stat_for_offer(&row.card_id, stats, global_stats)
            {
                row.pick_rate = stat.pick_rate_high_wins.or(stat.pick_rate);
                row.pick_rate_tip = if stat.pick_rate_high_wins.is_some() {
                    Some(hm_contract::arena_draft::high_pick_rate_label(
                        stat.high_win_threshold,
                    ))
                } else {
                    stat.pick_rate.map(|_| UiText::key("arena.pickRateAllRuns"))
                };
                if let Some((wr, (base, games, power))) = stat.deck_wr.zip(baseline) {
                    row.deck_impact = Some(wr - base);
                    if let Some(deck_n) = stat.deck_n {
                        let base_label = power.map_or_else(
                            || UiText::key("arena.readyDeckClassBaseline"),
                            UiText::raw,
                        );
                        row.deck_impact_tip = Some(UiText::with_vars(
                            "arena.readyDeckImpactSamples",
                            [
                                (
                                    "wr",
                                    UiText::raw(format!(
                                        "{}%",
                                        hm_contract::jsfmt::js_to_fixed(wr, 2)
                                    )),
                                ),
                                ("deckN", UiText::raw(format!("{deck_n:.0}"))),
                                ("label", base_label),
                                (
                                    "base",
                                    UiText::raw(format!(
                                        "{}%",
                                        hm_contract::jsfmt::js_to_fixed(base, 2)
                                    )),
                                ),
                                ("baseN", UiText::raw(format!("{games:.0}"))),
                            ],
                        ));
                    }
                }
            }
        }
    }

    /// 一轮的展示行及进行中重抽的整副排序，两者使用同一份统计口径。
    #[must_use]
    pub fn run_row(
        &self,
        run: &ArenaRun,
        record: &runs::ArenaRunRecord,
    ) -> (ArenaRunRow, Option<ArenaRedraftVM>) {
        let cards = self.cards;
        let empty = IndexMap::new();
        let format = season::arena_run_format(
            run.mode.or(record.observed_mode),
            record.wins,
            record.losses,
        );
        let hero_class = score::arena_hero_card_class(run.hero_card_id.as_deref(), |id| {
            cards.get(id).and_then(|c| c.card_class.clone())
        });
        let mode = record.observed_mode.map(|m| match m {
            ArenaMode::Underground => score::ArenaStatsMode::Underground,
            ArenaMode::Normal => score::ArenaStatsMode::Normal,
        });
        let power_ctxs =
            self.power_stat_contexts(hero_class.as_deref(), run.hero_power_card_id.as_deref());
        let picked = score::pick_arena_stat_bundle_with_power(
            mode,
            hero_class.as_deref(),
            &power_ctxs,
            &self.normal,
            &self.underground,
            true,
        );
        let stats = picked.map.unwrap_or(&empty);
        let overview = match picked.stats_mode {
            Some(score::ArenaStatsMode::Underground) => self.classes_underground,
            _ => self.classes_normal,
        };
        let class_wr = cloud::arena_class_row(overview, hero_class.as_deref()).map(|row| {
            self.scoring_baseline(row, run.hero_power_card_id.as_deref())
                .0
        });
        // 权威主牌区优先，组卡时并入的备牌区按份数合并；否则退回选牌流水。
        let effective_deck = arena_run_effective_deck(run);
        let rows = runs::arena_run_pick_rows(&run.picks, effective_deck.as_deref());
        let named: Vec<_> = rows
            .iter()
            .map(|p| {
                (
                    p.card_id.clone(),
                    Some(runs::arena_pick_display_name(
                        &p.name,
                        cards.get_by_printing(&p.card_id).map(|c| c.name.as_str()),
                        &p.card_id,
                    )),
                )
            })
            .collect();
        // 第 i 张只看前 i-1 张，和选秀当时的三选一评分保持一致。
        let picks = score::score_arena_picks_sequential(
            &named,
            stats,
            None,
            class_wr,
            &|id| arena_lookup_card(cards, id),
            Some(&|id| cards.firestone_related_ids(id).to_vec()),
        );
        let deck_score = season::arena_run_score_avg(
            &picks
                .iter()
                .map(|c| (c.projected_deck_score, c.rank_score))
                .collect::<Vec<_>>(),
        );
        // 重抽换掉主人后，不再展示开局码里残留的备牌区。
        let sideboards: Vec<_> = run
            .sideboards
            .as_deref()
            .unwrap_or_default()
            .iter()
            .filter(|sb| rows.iter().any(|p| p.card_id == sb.owner_card_id))
            .map(|sb| {
                let card = cards.get_by_printing(&sb.card_id);
                let owner = cards.get_by_printing(&sb.owner_card_id);
                ArenaRunSideboardRow {
                    owner_card_id: sb.owner_card_id.clone(),
                    owner_name: owner.map_or_else(|| sb.owner_card_id.clone(), |c| c.name.clone()),
                    card_id: sb.card_id.clone(),
                    name: card.map_or_else(|| sb.card_id.clone(), |c| c.name.clone()),
                    cost: card.map_or(0, |c| c.cost),
                    count: sb.count,
                    merge_copies: sb.merge_copies,
                }
            })
            .collect();
        let ref_cards = if run.done != Some(true) && picked.map.is_some() {
            hero_class.as_deref().map(|klass| {
                let class_context = score::arena_class_context(Some(klass));
                cloud::top_arena_cards_for_class(
                    stats.iter().filter(|(id, _)| {
                        !cards.arena_draft_reference_excludes(id, class_context.as_deref())
                    }),
                    |id| arena_lookup_info(cards, id),
                    Some(klass),
                    30,
                )
            })
        } else {
            None
        };
        let ref_klass = ref_cards.as_ref().and_then(|refs| {
            score::arena_ref_klass(
                &refs
                    .iter()
                    .map(|c| Some(c.klass.clone()))
                    .collect::<Vec<_>>(),
            )
        });
        let row = ArenaRunRow {
            id: run.id.clone(),
            run_key: run.run_key.clone(),
            run_key_aliases: run.run_key_aliases.clone(),
            start_ts: run.start_ts,
            hero_card_id: run.hero_card_id.clone(),
            hero_name: run
                .hero_card_id
                .as_deref()
                .and_then(|id| cards.get(id))
                .map(|c| c.name.clone()),
            deck: run.deck.clone(),
            redrafting: run.redrafting,
            redrafted: run.redrafted,
            deck_codes: run.deck_codes.clone(),
            mode: run.mode,
            done: run.done,
            wins: record.wins,
            losses: record.losses,
            format,
            score: deck_score,
            stats_mode: picked.map.and(picked.stats_mode).map(arena_stats_mode_vm),
            stats_context: picked
                .map
                .and(picked.stats_context.as_deref())
                .and_then(arena_stats_context_vm),
            ref_cards,
            sideboards: (!sideboards.is_empty()).then_some(sideboards),
            offer: None,
            tone: season::arena_record_tone(format, record.wins, run.done.unwrap_or(false)),
            curve: crate::cards::analysis::mana_curve(picks.iter().map(|p| p.cost as f64)),
            display_count: picks.len() as i64,
            ref_klass,
            high_win_rank: None,
            picks,
        };
        let redraft = self.redraft(run, &picked, class_wr);
        (row, redraft)
    }

    /// 重抽只列并入前的主牌区：贝阿特丽克丝生成的复制不是能单独替换的牌。
    fn redraft(
        &self,
        run: &ArenaRun,
        picked: &score::ArenaStatPick<'_, ArenaCardCloudStat>,
        class_wr: Option<f64>,
    ) -> Option<ArenaRedraftVM> {
        if run.done == Some(true) || run.redrafting != Some(true) {
            return None;
        }
        let stats = picked.map?;
        let global_stats = match picked.stats_context.as_deref() {
            Some(context) if context != "global" => match picked.stats_mode {
                Some(score::ArenaStatsMode::Underground) => self.underground.global,
                _ => self.normal.global,
            },
            _ => None,
        };
        let deck_ids = super::live::arena_live_deck_card_ids(&run.picks, run.deck.as_deref());
        let cards = score::rank_arena_redraft(&score::ArenaRedraftInput {
            deck_card_ids: &deck_ids,
            stats,
            global_stats,
            class_winrate: class_wr,
            lookup: &|id| arena_lookup_card(self.cards, id),
            replace_n: score::ARENA_REDRAFT_REPLACE_N,
        });
        (!cards.is_empty()).then(|| ArenaRedraftVM {
            run_id: run.id.clone(),
            cards,
            replace_n: score::ARENA_REDRAFT_REPLACE_N as i64,
            stats_mode: picked.stats_mode.map(arena_stats_mode_vm),
            stats_context: picked
                .stats_context
                .as_deref()
                .and_then(arena_stats_context_vm),
        })
    }
}

/// 展示 / 评分的主牌区，按规则并入备牌区复制；缺少权威牌集时由调用方退回选牌流水。
#[must_use]
pub fn arena_run_effective_deck(run: &ArenaRun) -> Option<Vec<ArenaDeckEntry>> {
    run.deck.as_deref().map(|deck| {
        super::arena_deck_with_sideboards(deck, run.sideboards.as_deref().unwrap_or_default())
    })
}

#[must_use]
pub fn arena_season_row_of(row: &ArenaRunRow) -> season::ArenaSeasonRow {
    season::ArenaSeasonRow {
        start_ts: row.start_ts,
        wins: row.wins,
        losses: row.losses,
        done: row.done.unwrap_or(false),
        score: row.score,
        format: row.format,
    }
}

/// 输入是页面顺序（赛季内、新轮在前），相同胜场 / 分数时以此顺序决胜。
pub fn attach_arena_high_win_ranks(rows: &mut [ArenaRunRow]) {
    let seasons: Vec<_> = rows.iter().map(arena_season_row_of).collect();
    for (row, rank) in rows.iter_mut().zip(season::arena_high_win_ranks(&seasons)) {
        row.high_win_rank = rank;
    }
}

#[must_use]
pub fn arena_season_vm(recap: &season::ArenaSeasonRecap) -> ArenaSeasonVM {
    let mode = |m: &season::ArenaSeasonModeRecap| ArenaSeasonModeVM {
        games: m.games,
        wins: m.wins,
        losses: m.losses,
        avg_wins: m.avg_wins,
        high_wins: m.high_wins,
    };
    ArenaSeasonVM {
        start_ts: recap.start_ts,
        normal: recap.normal.as_ref().map(mode),
        underground: recap.underground.as_ref().map(mode),
    }
}

#[must_use]
pub fn arena_stats_mode_vm(mode: score::ArenaStatsMode) -> ArenaStatsMode {
    match mode {
        score::ArenaStatsMode::Underground => ArenaStatsMode::Underground,
        score::ArenaStatsMode::Normal => ArenaStatsMode::Normal,
    }
}

#[must_use]
pub fn arena_stats_context_vm(context: &str) -> Option<ArenaStatContext> {
    let base = context.split('-').next().unwrap_or(context);
    Some(match base {
        "global" => ArenaStatContext::Global,
        "deathknight" => ArenaStatContext::Deathknight,
        "demonhunter" => ArenaStatContext::Demonhunter,
        "druid" => ArenaStatContext::Druid,
        "hunter" => ArenaStatContext::Hunter,
        "mage" => ArenaStatContext::Mage,
        "paladin" => ArenaStatContext::Paladin,
        "priest" => ArenaStatContext::Priest,
        "rogue" => ArenaStatContext::Rogue,
        "shaman" => ArenaStatContext::Shaman,
        "warlock" => ArenaStatContext::Warlock,
        "warrior" => ArenaStatContext::Warrior,
        _ => return None,
    })
}

/// 轮次、重抽和直播三选一共用的卡面投影。
#[must_use]
pub fn arena_lookup_card(cards: &CardsDb, id: &str) -> Option<score::ArenaOfferLookupCard> {
    let c = cards.get_by_printing(id)?;
    Some(score::ArenaOfferLookupCard {
        name: Some(c.name.clone()),
        cost: Some(c.cost as f64),
        card_class: c.card_class.clone(),
        classes: c.classes.clone().unwrap_or_default(),
        card_type: c.card_type.clone(),
        races: c.races.clone().unwrap_or_default(),
        rarity: c.rarity.clone(),
        can_not_be_redrafted: c.has_mechanic("CAN_NOT_BE_REDRAFTED") || c.has_mechanic("4620"),
    })
}

fn arena_lookup_info(cards: &CardsDb, id: &str) -> Option<cloud::ArenaCardLookupInfo> {
    let c = cards.get_by_printing(id)?;
    Some(cloud::ArenaCardLookupInfo {
        canonical_card_id: (c.id != id).then(|| c.id.clone()),
        name: Some(c.name.clone()),
        cost: Some(c.cost as f64),
        card_class: c.card_class.clone(),
        classes: c.classes.clone().unwrap_or_default(),
        card_type: c.card_type.clone(),
        is_deck_card: c.is_constructed_card(),
    })
}

impl ArenaViewBuilder<'_> {
    /// 实时候选与礼包打分；与轮次投影复用同一份卡库和统计束。
    pub fn score_offer(
        &self,
        input: &ArenaOfferInput,
        run: Option<&ArenaRun>,
    ) -> Option<hm_contract::types::ArenaOfferVM> {
        let cards = self.cards;

        use crate::arena_pick_score as score_mod;
        let active = crate::arena::live::arena_active_draft_run(run).filter(|run| {
            input
                .selected_mode
                .zip(run.mode)
                .is_none_or(|(selected, logged)| selected == logged)
        });
        let hero_class = score_mod::arena_hero_card_class(
            active.and_then(|r| r.hero_card_id.as_deref()),
            |id: &str| cards.get(id).and_then(|c| c.card_class.clone()),
        );
        let empty: IndexMap<String, ArenaCardCloudStat> = IndexMap::new();
        let normal_bundle = &self.normal;
        let ug_bundle = &self.underground;
        let stats_mode = input.selected_mode.or_else(|| run.and_then(|r| r.mode));
        let stats_mode = stats_mode.map(|m| match m {
            ArenaMode::Underground => score_mod::ArenaStatsMode::Underground,
            ArenaMode::Normal => score_mod::ArenaStatsMode::Normal,
        });
        let power_ctxs = self.power_stat_contexts(
            hero_class.as_deref(),
            active.and_then(|run| run.hero_power_card_id.as_deref()),
        );
        let picked = score_mod::pick_arena_stat_bundle_with_power(
            stats_mode,
            hero_class.as_deref(),
            &power_ctxs,
            normal_bundle,
            ug_bundle,
            true,
        );
        let stats = picked.map.unwrap_or(&empty);
        // 职业分表命中时再带一份 global 做回落
        let global_stats = match picked.stats_context.as_deref() {
            Some(ctx) if ctx != "global" => match picked.stats_mode {
                Some(score_mod::ArenaStatsMode::Underground) => ug_bundle.global,
                _ => normal_bundle.global,
            },
            _ => None,
        };
        let class_table = match picked.stats_mode {
            Some(score_mod::ArenaStatsMode::Underground) => self.classes_underground,
            _ => self.classes_normal,
        };
        let class_row = |klass: Option<&str>| cloud::arena_class_row(class_table, klass);
        let overview = class_row(hero_class.as_deref());
        let class_wr = overview.map(|row| row.wr);
        let baseline = overview.map(|row| {
            self.scoring_baseline(
                row,
                active.and_then(|run| run.hero_power_card_id.as_deref()),
            )
        });
        let power_baseline = baseline.and_then(|(wr, games, name)| {
            Some(UiText::plural(
                "arena.powerBaseline",
                games.round_ties_even() as i64,
                [
                    ("name", UiText::raw(name?)),
                    (
                        "wr",
                        UiText::raw(format!("{}%", hm_contract::jsfmt::js_to_fixed(wr, 2))),
                    ),
                ],
            ))
        });
        // 三选一的卡组修正看的是牌库里真有的牌：「组卡时并入牌库」类备牌区按份数算进去
        let picked_ids = active.map_or_else(Vec::new, |r| {
            let deck = arena_run_effective_deck(r);
            crate::arena::live::arena_live_deck_card_ids(&r.picks, deck.as_deref())
        });
        let score = |ids: &[String]| {
            score_mod::score_arena_offer(&score_mod::ScoreArenaOfferInput {
                card_ids: ids,
                picked_card_ids: &picked_ids,
                stats,
                global_stats,
                class_winrate: baseline.map(|(wr, _, _)| wr),
                lookup: &|id: &str| arena_lookup_card(cards, id),
                related_ids_of: Some(&|id: &str| cards.firestone_related_ids(id).to_vec()),
            })
        };
        let offer_vm = |list: Vec<hm_contract::types::ArenaOfferCard>,
                        power_baseline: Option<UiText>| {
            Some(hm_contract::types::ArenaOfferVM {
                cards: list,
                source: hm_contract::types::ArenaOfferSource::Memory,
                hero_power_choice: None,
                power_baseline,
                stats_mode: picked.stats_mode.map(arena_stats_mode_vm),
                // `global` / 职业键（`mage` …）→ 契约枚举；不认识的键不下发（与缺省同义）
                stats_context: picked
                    .stats_context
                    .as_deref()
                    .and_then(arena_stats_context_vm),
                class_wr,
            })
        };

        if let Some(choices) = input.choices.as_ref().filter(|choices| choices.len() == 3) {
            let power_count = choices
                .iter()
                .filter(|id| {
                    score_mod::is_arena_hero_power_id(id)
                        || cards
                            .get(id)
                            .is_some_and(|card| card.card_type.as_deref() == Some("HERO_POWER"))
                })
                .count();
            if power_count > 0 {
                if power_count != choices.len()
                    || input
                        .packages
                        .as_ref()
                        .is_some_and(|groups| groups.iter().any(|group| !group.is_empty()))
                {
                    return None;
                }
                let mode = stats_mode.or(picked.stats_mode);
                let table = match mode {
                    Some(score::ArenaStatsMode::Normal) => self.classes_normal,
                    Some(score::ArenaStatsMode::Underground) => self.classes_underground,
                    _ => None,
                };
                let class = cloud::arena_class_row(table, hero_class.as_deref());
                let mut list = choices
                    .iter()
                    .map(|id| {
                        let key = id.to_ascii_uppercase();
                        let basic = self.basic_power_skin_key(id);
                        let sample = class.and_then(|row| {
                            row.hero_powers
                                .get(&key)
                                .or_else(|| row.hero_powers.get(basic.as_deref()?))
                        });
                        let global = table.and_then(|rows| {
                            let counts = |power: &str| {
                                rows.values()
                                    .filter_map(|row| row.hero_powers.get(power))
                                    .fold((0.0, 0.0), |(n, w), value| {
                                        (n + value.games, w + value.wins)
                                    })
                            };
                            let (mut games, mut wins) = counts(&key);
                            if games == 0.0 {
                                (games, wins) = counts(basic.as_deref()?);
                            }
                            (games > 0.0).then(|| hm_contract::types::ArenaPowerSample {
                                wr: 100.0 * wins / games,
                                n: games as i64,
                            })
                        });
                        let card = cards.get(id);
                        hm_contract::types::ArenaOfferCard {
                            card_id: id.clone(),
                            name: card.map_or_else(|| id.clone(), |card| card.name.clone()),
                            cost: card.map_or(0, |c| c.cost),
                            wr: sample.map(|value| 100.0 * value.wins / value.games),
                            n: sample.map(|value| value.games as i64),
                            hero_power_global: global,
                            ..Default::default()
                        }
                    })
                    .collect::<Vec<_>>();
                recommend_hero_choice(&mut list);
                return Some(hm_contract::types::ArenaOfferVM {
                    cards: list,
                    source: hm_contract::types::ArenaOfferSource::Memory,
                    hero_power_choice: Some(true),
                    stats_mode: mode.map(arena_stats_mode_vm),
                    stats_context: score_mod::arena_class_context(hero_class.as_deref())
                        .as_deref()
                        .and_then(arena_stats_context_vm),
                    ..Default::default()
                });
            }
        }

        // 真机缺陷 #11：选英雄（三张都是英雄卡，含皮肤 `HERO_09aa`）——卡牌统计表里没有英雄，
        // 按卡库 `cardClass`（皮肤按 `HERO_<两位数>` 回落）查职业总胜率；舞台按英雄三格画（`draft_view`）
        if let Some(heroes) = input
            .choices
            .as_ref()
            .filter(|ids| score_mod::is_arena_hero_choice(ids))
        {
            let spread = class_table.and_then(arena_class_spread);
            let mut list: Vec<hm_contract::types::ArenaOfferCard> = heroes
                .iter()
                .map(|id| {
                    let klass = score_mod::arena_hero_card_class(Some(id.as_str()), |id: &str| {
                        cards.get(id).and_then(|c| c.card_class.clone())
                    });
                    let row = class_row(klass.as_deref());
                    hm_contract::types::ArenaOfferCard {
                        card_id: id.clone(),
                        name: cards.get(id).map_or_else(|| id.clone(), |c| c.name.clone()),
                        wr: row.map(|r| r.wr),
                        class_tier: row
                            .filter(|r| r.games >= cloud::ARENA_MIN_WR_SAMPLE)
                            .and_then(|r| {
                                let (mean, deviation) = spread?;
                                Some(arena_class_tier(r.wr, mean, deviation).to_owned())
                            }),
                        n: row.map(|r| r.games as i64),
                        ..hm_contract::types::ArenaOfferCard::default()
                    }
                })
                .collect();
            recommend_hero_choice(&mut list);
            // 记忆化之内（候选 / 云表变了才重算）：每组英雄候选至多一行
            tracing::info!(
                "[arena] 选英雄三选一：{}/3 张有职业胜率（云统计{}，职业表 普通 {} / 地下 {} 行）",
                list.iter().filter(|c| c.wr.is_some()).count(),
                if self.normal.global.is_some() || self.underground.global.is_some() {
                    "开"
                } else {
                    "关"
                },
                self.classes_normal.map_or(0, IndexMap::len),
                self.classes_underground.map_or(0, IndexMap::len),
            );
            return offer_vm(list, None);
        }

        let has_cards = cards.count() > 0;
        match input.choices.as_ref().filter(|c| c.len() == 3) {
            // 只有礼包弹层：整列都按「子卡」下发，不推荐任何一张
            None => input
                .package_popup
                .as_ref()
                .filter(|p| !p.is_empty() && has_cards)
                .and_then(|popup| {
                    let list = score(popup)
                        .into_iter()
                        .map(|mut c| {
                            c.recommended = Some(false);
                            c.is_package_card = Some(true);
                            c
                        })
                        .collect();
                    offer_vm(list, power_baseline)
                }),
            Some(choices) if has_cards => {
                let parents = score(choices);
                let mut list = score_mod::flatten_arena_offer_with_packages(
                    parents,
                    input.packages.as_deref(),
                    &|child_id: &str| {
                        score(std::slice::from_ref(&child_id.to_string()))
                            .into_iter()
                            .next()
                            .unwrap_or_else(|| hm_contract::types::ArenaOfferCard {
                                card_id: child_id.to_string(),
                                name: child_id.to_string(),
                                cost: 0,
                                ..hm_contract::types::ArenaOfferCard::default()
                            })
                    },
                );
                // 弹层里多出来的子卡补在末尾。
                if let Some(popup) = input.package_popup.as_ref() {
                    let mut seen: indexmap::IndexSet<String> = list
                        .iter()
                        .filter(|c| c.is_package_card == Some(true))
                        .map(|c| c.card_id.clone())
                        .collect();
                    for id in popup {
                        if !seen.insert(id.clone()) {
                            continue;
                        }
                        let mut row = score(std::slice::from_ref(id))
                            .into_iter()
                            .next()
                            .unwrap_or_else(|| hm_contract::types::ArenaOfferCard {
                                card_id: id.clone(),
                                name: id.clone(),
                                cost: 0,
                                ..hm_contract::types::ArenaOfferCard::default()
                            });
                        row.recommended = Some(false);
                        row.is_package_card = Some(true);
                        list.push(row);
                    }
                }
                // 传说组整组分：父卡挂整组均分 / 最低分，推荐按整组分
                score_mod::apply_arena_package_scores(&mut list);
                offer_vm(list, power_baseline)
            }
            Some(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_contract::types::ArenaPick;
    use serde_json::json;

    #[test]
    fn live_power_baseline_requires_min_sample_and_uses_each_mode_count() {
        let cache = tempfile::tempdir().unwrap();
        let mut cards = CardsDb::new(cache.path(), Default::default());
        let card_rows = json!([
            {"id":"HERO_08", "dbfId":637, "name":"Jaina", "cost":0, "type":"HERO", "cardClass":"MAGE"},
            {"id":"CS2_034", "dbfId":807, "name":"Fireblast", "cost":2, "type":"HERO_POWER", "cardClass":"MAGE"},
            {"id":"CORE_EX1_096", "dbfId":69606, "name":"Loot Hoarder", "cost":2, "type":"MINION", "cardClass":"NEUTRAL", "set":"CORE", "collectible":true},
            {"id":"CS2_029", "dbfId":315, "name":"Fireball", "cost":4, "type":"SPELL", "cardClass":"MAGE", "set":"LEGACY", "collectible":true},
            {"id":"CS2_032", "dbfId":457, "name":"Blizzard", "cost":6, "type":"SPELL", "cardClass":"MAGE", "set":"LEGACY", "collectible":true}
        ]);
        cards.load_from_array_with_build(serde_json::from_value(card_rows).unwrap(), Some(258_741));
        let classes = |games, wins| {
            IndexMap::from([(
                "mage".into(),
                ArenaClassCloudStat {
                    player_class: "mage".into(),
                    games: 500.0,
                    wins: 250.0,
                    wr: 50.0,
                    matchups: IndexMap::new(),
                    hero_powers: IndexMap::from([(
                        "CS2_034".into(),
                        cloud::ArenaClassMatchupStat { games, wins },
                    )]),
                },
            )])
        };
        let stats = cloud::parse_arena_card_stats(
            &json!({"stats":[{"cardId":"CORE_EX1_096", "stats":{"decksWithCard":500,"decksWithCardThenWin":250}}]}),
            None,
        );
        let stats_bundle = || ArenaStatBundle {
            global: Some(&stats),
            by_class: None,
        };
        // 低样本（1 局 100% 胜率）不得盖过职业基准：回退职业胜率 50%，不展示技能基准。
        let tiny_sample = classes(1.0, 1.0);
        let tiny_builder = ArenaViewBuilder {
            cards: &cards,
            normal: stats_bundle(),
            underground: stats_bundle(),
            classes_normal: Some(&tiny_sample),
            classes_underground: Some(&tiny_sample),
        };
        let run = ArenaRun {
            hero_card_id: Some("HERO_08".into()),
            hero_power_card_id: Some("CS2_034".into()),
            mode: Some(ArenaMode::Normal),
            ..Default::default()
        };
        let input = ArenaOfferInput {
            choices: Some(
                ["CORE_EX1_096", "CS2_029", "CS2_032"]
                    .map(str::to_owned)
                    .into(),
            ),
            selected_mode: Some(ArenaMode::Normal),
            scene: Some("DRAFT".into()),
            ..Default::default()
        };
        let tiny_offer = tiny_builder.score_offer(&input, Some(&run)).unwrap();
        assert!(tiny_offer.power_baseline.is_none());
        assert_eq!(tiny_offer.cards[0].deck_impact, Some(0.0));

        // 达到 ARENA_MIN_WR_SAMPLE（100 局）后按各自模式样本数生效。
        let normal = classes(100.0, 56.0);
        let underground = classes(250.0, 125.0);
        let builder = ArenaViewBuilder {
            cards: &cards,
            normal: stats_bundle(),
            underground: stats_bundle(),
            classes_normal: Some(&normal),
            classes_underground: Some(&underground),
        };
        for (mode, count, percentage) in [
            (ArenaMode::Normal, 100, "56.00%"),
            (ArenaMode::Underground, 250, "50.00%"),
        ] {
            let run = ArenaRun {
                hero_card_id: Some("HERO_08".into()),
                hero_power_card_id: Some("CS2_034".into()),
                mode: Some(mode),
                ..Default::default()
            };
            let input = ArenaOfferInput {
                choices: Some(
                    ["CORE_EX1_096", "CS2_029", "CS2_032"]
                        .map(str::to_owned)
                        .into(),
                ),
                selected_mode: Some(mode),
                scene: Some("DRAFT".into()),
                ..Default::default()
            };
            let baseline = builder
                .score_offer(&input, Some(&run))
                .unwrap()
                .power_baseline
                .unwrap();
            assert_eq!(baseline.key.as_deref(), Some("arena.powerBaseline"));
            assert_eq!(baseline.plural, Some(count));
            let vars = baseline.vars.unwrap();
            assert_eq!(vars["name"].raw.as_deref(), Some("Fireblast"));
            assert_eq!(vars["wr"].raw.as_deref(), Some(percentage));
        }
    }

    #[test]
    fn current_draft_reference_omits_reserved_core_printings() {
        let cache = tempfile::tempdir().unwrap();
        let mut cards = CardsDb::new(cache.path(), Default::default());
        let card_rows = json!([
            {"id":"HERO_04", "dbfId":671, "name":"Uther", "cost":0, "type":"HERO", "cardClass":"PALADIN"},
            {"id":"REV_947", "dbfId":78080, "name":"Muckborn Servant", "cost":3, "type":"MINION", "cardClass":"PALADIN", "set":"REVENDRETH", "collectible":true},
            {"id":"CORE_REV_947", "dbfId":118164, "name":"Muckborn Servant", "cost":3, "type":"MINION", "cardClass":"PALADIN", "set":"CORE_HIDDEN", "collectible":true},
            {"id":"CORE_EX1_096", "dbfId":69606, "name":"Loot Hoarder", "cost":2, "type":"MINION", "cardClass":"NEUTRAL", "set":"CORE", "collectible":true}
        ]);
        cards.load_from_array_with_build(serde_json::from_value(card_rows).unwrap(), Some(258_741));
        let match_stats = json!({"stats": [
            {"cardId":"CORE_REV_947", "stats":{"decksWithCard":900,"decksWithCardThenWin":590}},
            {"cardId":"Core_REV_947", "stats":{"decksWithCard":900,"decksWithCardThenWin":590}},
            {"cardId":"REV_947", "stats":{"decksWithCard":900,"decksWithCardThenWin":495}},
            {"cardId":"CORE_EX1_096", "stats":{"decksWithCard":900,"decksWithCardThenWin":500}}
        ]});
        let draft_stats = json!({"stats": [
            {"cardId":"REV_947", "statsByWins":{"0":{"offered":600,"picked":450}}},
            {"cardId":"CORE_EX1_096", "statsByWins":{"0":{"offered":850,"picked":680}}}
        ]});
        let stats = cloud::parse_arena_card_stats(&match_stats, Some(&draft_stats));
        assert_eq!(stats["CORE_REV_947"].offered_n, Some(600.0));
        assert_eq!(stats["Core_REV_947"].offered_n, Some(600.0));
        let stats_bundle = || ArenaStatBundle {
            global: Some(&stats),
            by_class: None,
        };
        let builder = ArenaViewBuilder {
            cards: &cards,
            normal: stats_bundle(),
            underground: stats_bundle(),
            classes_normal: None,
            classes_underground: None,
        };
        let observed = ["REV_947", "CORE_REV_947", "CORE_EX1_096"];

        for mode in [ArenaMode::Normal, ArenaMode::Underground] {
            let run = ArenaRun {
                hero_card_id: Some("HERO_04".into()),
                mode: Some(mode),
                picks: vec![ArenaPick {
                    card_id: "CORE_REV_947".into(),
                    name: "Muckborn Servant".into(),
                }],
                ..Default::default()
            };
            let record = runs::ArenaRunRecord {
                observed_mode: Some(mode),
                ..Default::default()
            };
            let (row, _) = builder.run_row(&run, &record);
            let reference = row.ref_cards.unwrap();
            assert_eq!(
                reference
                    .iter()
                    .map(|card| card.card_id.as_str())
                    .collect::<Vec<_>>(),
                ["CORE_EX1_096", "REV_947"],
                "{mode:?} reference"
            );
            assert_eq!(row.picks[0].card_id, "CORE_REV_947");
            let input = ArenaOfferInput {
                choices: Some(observed.map(str::to_owned).to_vec()),
                selected_mode: Some(mode),
                scene: Some("DRAFT".into()),
                ..Default::default()
            };
            let offer = builder.score_offer(&input, Some(&run)).unwrap();
            assert_eq!(
                offer
                    .cards
                    .iter()
                    .map(|card| card.card_id.as_str())
                    .collect::<Vec<_>>(),
                observed
            );
        }
    }

    #[test]
    fn current_draft_resolves_core_prefix_spelling_without_mixing_printings() {
        let cache = tempfile::tempdir().unwrap();
        let mut cards = CardsDb::new(cache.path(), Default::default());
        let card_rows = json!([
            {"id":"HERO_06", "dbfId":274, "name":"Malfurion", "cost":0, "type":"HERO", "cardClass":"DRUID"},
            {"id":"Core_LOE_115", "dbfId":113109, "name":"Raven Idol", "cost":1, "type":"SPELL", "cardClass":"DRUID", "set":"CORE", "collectible":true},
            {"id":"CS2_008", "dbfId":467, "name":"Moonfire", "cost":0, "type":"SPELL", "cardClass":"DRUID", "set":"LEGACY", "collectible":true},
            {"id":"Core_CS2_008", "dbfId":112918, "name":"Moonfire", "cost":0, "type":"SPELL", "cardClass":"DRUID", "set":"CORE_HIDDEN", "collectible":true}
        ]);
        cards.load_from_array_with_build(serde_json::from_value(card_rows).unwrap(), Some(258_741));
        let ids = ["CORE_LOE_115", "Core_LOE_115", "CORE_CS2_008", "CS2_008"];
        let stats: IndexMap<_, _> = ids
            .into_iter()
            .zip([80.0, 68.0, 91.0, 51.0])
            .map(|(id, wr)| {
                (
                    id.to_owned(),
                    ArenaCardCloudStat {
                        deck_wr: Some(wr),
                        deck_n: Some(1000.0),
                        offered_n: Some(800.0),
                        ..Default::default()
                    },
                )
            })
            .collect();
        let mut underground_stats = stats.clone();
        underground_stats["Core_LOE_115"].deck_n = Some(99.0);
        let builder = ArenaViewBuilder {
            cards: &cards,
            normal: ArenaStatBundle {
                global: Some(&stats),
                by_class: None,
            },
            underground: ArenaStatBundle {
                global: Some(&underground_stats),
                by_class: None,
            },
            classes_normal: None,
            classes_underground: None,
        };
        assert!(cards.arena_draft_reference_excludes("CORE_CS2_008", None));
        assert!(!cards.arena_draft_reference_excludes("CS2_008", None));
        for (mode, expected_wr) in [(ArenaMode::Normal, 68.0), (ArenaMode::Underground, 80.0)] {
            let run = ArenaRun {
                hero_card_id: Some("HERO_06".into()),
                mode: Some(mode),
                picks: vec![ArenaPick {
                    card_id: "CORE_LOE_115".into(),
                    name: "CORE_LOE_115".into(),
                }],
                ..Default::default()
            };
            let record = runs::ArenaRunRecord {
                observed_mode: Some(mode),
                ..Default::default()
            };
            let (row, _) = builder.run_row(&run, &record);
            let refs = row.ref_cards.unwrap();
            assert_eq!(
                refs.iter()
                    .map(|card| (card.card_id.as_str(), card.wr))
                    .collect::<Vec<_>>(),
                [("Core_LOE_115", expected_wr), ("CS2_008", 51.0)]
            );
            assert_eq!(row.picks[0].card_id, "CORE_LOE_115");
            assert_eq!(row.picks[0].name, "Raven Idol");
            assert_eq!(row.picks[0].cost, 1);

            let choices = ["CORE_LOE_115", "CORE_CS2_008", "CS2_008"];
            let offer = builder
                .score_offer(
                    &ArenaOfferInput {
                        choices: Some(choices.map(str::to_owned).to_vec()),
                        selected_mode: Some(mode),
                        scene: Some("DRAFT".into()),
                        ..Default::default()
                    },
                    Some(&run),
                )
                .unwrap();
            assert_eq!(
                offer
                    .cards
                    .iter()
                    .map(|card| (card.card_id.as_str(), card.name.as_str(), card.cost))
                    .collect::<Vec<_>>(),
                [
                    ("CORE_LOE_115", "Raven Idol", 1),
                    ("CORE_CS2_008", "Moonfire", 0),
                    ("CS2_008", "Moonfire", 0),
                ]
            );
        }
    }

    #[test]
    fn current_draft_reference_includes_hero_cards_with_draft_samples() {
        let cache = tempfile::tempdir().unwrap();
        let mut cards = CardsDb::new(cache.path(), Default::default());
        let card_rows = json!([
            {"id":"HERO_07", "dbfId":893, "name":"Gul'dan", "cost":0, "type":"HERO", "cardClass":"WARLOCK", "set":"HERO_SKINS", "collectible":true},
            {"id":"EX1_323", "dbfId":777, "name":"Lord Jaraxxus", "cost":8, "type":"HERO", "cardClass":"WARLOCK", "set":"EXPERT1", "collectible":true},
            {"id":"EX1_323h", "dbfId":492, "name":"Lord Jaraxxus", "cost":0, "type":"HERO", "cardClass":"WARLOCK", "set":"EXPERT1"},
            {"id":"WW_0700", "dbfId":103471, "name":"Reno, Lone Ranger", "cost":8, "type":"HERO", "cardClass":"NEUTRAL", "set":"WILD_WEST", "collectible":true},
            {"id":"CORE_EX1_096", "dbfId":69665, "name":"Loot Hoarder", "cost":2, "type":"MINION", "cardClass":"NEUTRAL", "set":"CORE", "collectible":true}
        ]);
        cards.load_from_array_with_build(serde_json::from_value(card_rows).unwrap(), Some(258_741));
        let table = |offered, picked, decks, wins| {
            let match_stats = json!({"stats": [
                {"cardId":"EX1_323", "stats":{"decksWithCard":decks,"decksWithCardThenWin":wins}},
                {"cardId":"EX1_323h", "stats":{"decksWithCard":800,"decksWithCardThenWin":700}},
                {"cardId":"HERO_07", "stats":{"decksWithCard":800,"decksWithCardThenWin":700}},
                {"cardId":"WW_0700", "stats":{"decksWithCard":800,"decksWithCardThenWin":700}},
                {"cardId":"CORE_EX1_096", "stats":{"decksWithCard":800,"decksWithCardThenWin":400}}
            ]});
            let draft_stats = json!({"stats": [
                {"cardId":"EX1_323", "statsByWins":{"0":{"offered":offered,"picked":picked}}},
                {"cardId":"EX1_323h", "statsByWins":{"0":{"offered":800,"picked":600}}},
                {"cardId":"HERO_07", "statsByWins":{"0":{"offered":800,"picked":600}}},
                {"cardId":"CORE_EX1_096", "statsByWins":{"0":{"offered":200,"picked":100}}}
            ]});
            cloud::parse_arena_card_stats(&match_stats, Some(&draft_stats))
        };
        let normal = table(1_671, 344, 1_580, 808);
        let underground = table(9_163, 1_669, 9_504, 4_369);
        let builder = ArenaViewBuilder {
            cards: &cards,
            normal: ArenaStatBundle {
                global: Some(&normal),
                by_class: None,
            },
            underground: ArenaStatBundle {
                global: Some(&underground),
                by_class: None,
            },
            classes_normal: None,
            classes_underground: None,
        };
        for (mode, offered) in [
            (ArenaMode::Normal, 1671.0),
            (ArenaMode::Underground, 9163.0),
        ] {
            let run = ArenaRun {
                hero_card_id: Some("HERO_07".into()),
                mode: Some(mode),
                picks: vec![ArenaPick {
                    card_id: "EX1_323".into(),
                    name: "Lord Jaraxxus".into(),
                }],
                ..Default::default()
            };
            let record = runs::ArenaRunRecord {
                observed_mode: Some(mode),
                ..Default::default()
            };
            let (row, _) = builder.run_row(&run, &record);
            let reference = row.ref_cards.unwrap();
            assert_eq!(reference.len(), 2);
            let hero_card = reference.iter().find(|c| c.card_id == "EX1_323").unwrap();
            assert_eq!(hero_card.cost, 8.0);
            assert_eq!(hero_card.offered_n, offered);
            assert!(reference.iter().any(|c| c.card_id == "CORE_EX1_096"));
            assert_eq!(row.picks[0].card_id, "EX1_323");
        }
    }

    #[test]
    fn patch_37_2_2_references_follow_hero_in_both_modes_and_keep_observed_cards() {
        let cache = tempfile::tempdir().unwrap();
        let mut cards = CardsDb::new(cache.path(), Default::default());
        let ids = ["BE_996", "WW_025", "WW_435"];
        let rows = json!([
            {"id":"BE_996", "dbfId":131432, "name":"锋线铁裔", "cost":5, "type":"MINION", "cardClass":"NEUTRAL", "set":"BE", "collectible":true},
            {"id":"WW_025", "dbfId":100234, "name":"艾泽里特巨人", "cost":8, "type":"MINION", "cardClass":"NEUTRAL", "set":"WILD_WEST", "collectible":true},
            {"id":"WW_435", "dbfId":101971, "name":"飞踏野兔", "cost":2, "type":"MINION", "cardClass":"NEUTRAL", "set":"WILD_WEST", "collectible":true}
        ]);
        cards.load_from_array_with_build(serde_json::from_value(rows).unwrap(), Some(260_747));
        let stats = IndexMap::from(ids.map(|id| {
            (
                id.to_owned(),
                ArenaCardCloudStat {
                    deck_wr: Some(56.0),
                    deck_n: Some(800.0),
                    offered_n: Some(200.0),
                    ..Default::default()
                },
            )
        }));
        let bundle = || ArenaStatBundle {
            global: Some(&stats),
            by_class: None,
        };
        let builder = ArenaViewBuilder {
            cards: &cards,
            normal: bundle(),
            underground: bundle(),
            classes_normal: None,
            classes_underground: None,
        };
        for mode in [ArenaMode::Normal, ArenaMode::Underground] {
            for (hero, expected) in [("HERO_08", "WW_025"), ("HERO_05", "WW_435")] {
                let run = ArenaRun {
                    hero_card_id: Some(hero.into()),
                    mode: Some(mode),
                    picks: vec![hm_contract::types::ArenaPick {
                        card_id: "BE_996".into(),
                        name: "锋线铁裔".into(),
                    }],
                    ..Default::default()
                };
                let record = runs::ArenaRunRecord {
                    observed_mode: Some(mode),
                    ..Default::default()
                };
                let (row, _) = builder.run_row(&run, &record);
                let refs = row.ref_cards.unwrap();
                assert_eq!(refs.len(), 1);
                assert_eq!(refs[0].card_id, expected);
                assert_eq!(row.picks[0].card_id, "BE_996");
                let input = ArenaOfferInput {
                    choices: Some(ids.map(str::to_owned).into()),
                    scene: Some("DRAFT".into()),
                    selected_mode: Some(mode),
                    ..Default::default()
                };
                let offer = builder.score_offer(&input, Some(&run)).unwrap();
                assert_eq!(offer.cards.len(), ids.len());
                for (card, id) in offer.cards.iter().zip(ids) {
                    assert_eq!(card.card_id, id);
                    assert_eq!(card.offered_n, Some(200));
                }
            }
        }
    }

    #[test]
    fn current_draft_reference_omits_kithix_without_hiding_observed_cards() {
        let cache = tempfile::tempdir().unwrap();
        let mut cards = CardsDb::new(cache.path(), Default::default());
        let card_rows = json!([
            {"id":"HERO_07", "dbfId":893, "name":"Gul'dan", "cost":0, "type":"HERO", "cardClass":"WARLOCK"},
            {"id":"BE_090", "dbfId":129824, "name":"Kith'ix", "cost":6, "type":"MINION", "cardClass":"WARLOCK", "set":"BE", "collectible":true},
            {"id":"BE_997", "dbfId":132135, "name":"Proto-Pandaren", "cost":2, "type":"MINION", "cardClass":"NEUTRAL", "set":"BE", "collectible":true},
            {"id":"DEEP_015", "dbfId":104524, "name":"Prosthetic Hand", "cost":3, "type":"MINION", "cardClass":"DEATHKNIGHT", "set":"WILD_WEST", "collectible":true}
        ]);
        let stat = |wr| ArenaCardCloudStat {
            deck_wr: Some(wr),
            deck_n: Some(800.0),
            offered_n: Some(200.0),
            ..Default::default()
        };
        let stats = IndexMap::from([("BE_090".into(), stat(66.0)), ("BE_997".into(), stat(53.0))]);

        for (build, excluded) in [(254_477, false), (256_589, true), (258_741, true)] {
            cards.load_from_array_with_build(
                serde_json::from_value(card_rows.clone()).unwrap(),
                Some(build),
            );
            let builder = ArenaViewBuilder {
                cards: &cards,
                normal: ArenaStatBundle {
                    global: Some(&stats),
                    by_class: None,
                },
                underground: ArenaStatBundle {
                    global: Some(&stats),
                    by_class: None,
                },
                classes_normal: None,
                classes_underground: None,
            };
            for mode in [ArenaMode::Normal, ArenaMode::Underground] {
                let run = ArenaRun {
                    hero_card_id: Some("HERO_07".into()),
                    mode: Some(mode),
                    picks: vec![hm_contract::types::ArenaPick {
                        card_id: "BE_090".into(),
                        name: "Kith'ix".into(),
                    }],
                    ..Default::default()
                };
                let record = runs::ArenaRunRecord {
                    observed_mode: Some(mode),
                    ..Default::default()
                };
                let (row, _) = builder.run_row(&run, &record);
                let reference = row.ref_cards.unwrap();
                assert_eq!(
                    reference[0].card_id,
                    if excluded { "BE_997" } else { "BE_090" }
                );
                assert_eq!(
                    reference.iter().any(|card| card.card_id == "BE_090"),
                    !excluded
                );
                assert_eq!(row.picks[0].card_id, "BE_090");

                let input = ArenaOfferInput {
                    choices: Some(vec!["BE_090".into(), "BE_997".into(), "DEEP_015".into()]),
                    scene: Some("DRAFT".into()),
                    ..Default::default()
                };
                let offer = builder.score_offer(&input, Some(&run)).unwrap();
                assert_eq!(offer.cards[0].card_id, "BE_090");
                assert_eq!(offer.cards[0].offered_n, Some(200));
            }
        }
    }

    #[test]
    fn basic_power_skin_key_normalizes_all_skin_families_and_excludes_upgraded() {
        let cache = tempfile::tempdir().unwrap();
        let mut cards = CardsDb::new(cache.path(), Default::default());
        let rows = serde_json::json!([
            { "id": "HERO_01bp", "dbfId": 1, "name": "Armor Up!", "cost": 2, "type": "HERO_POWER", "set": "LEGACY", "cardClass": "WARRIOR" },
            { "id": "HERO_01aabp", "dbfId": 2, "name": "Armor Up!", "cost": 2, "type": "HERO_POWER", "set": "HERO_SKINS", "cardClass": "WARRIOR" },
            { "id": "HERO_01aphp", "dbfId": 3, "name": "Armor Up!", "cost": 2, "type": "HERO_POWER", "set": "HERO_SKINS", "cardClass": "WARRIOR" },
            { "id": "HERO_01bkhp_gold", "dbfId": 4, "name": "Armor Up!", "cost": 2, "type": "HERO_POWER", "set": "HERO_SKINS", "cardClass": "WARRIOR" },
            { "id": "CS2_102_H1", "dbfId": 5, "name": "Armor Up!", "cost": 2, "type": "HERO_POWER", "set": "HERO_SKINS", "cardClass": "WARRIOR" },
            { "id": "CS2_102_H3", "dbfId": 6, "name": "Armor Up!", "cost": 2, "type": "HERO_POWER", "set": "LEGACY", "cardClass": "WARRIOR" },
            { "id": "HERO_01aphp2", "dbfId": 7, "name": "Tank Up!", "cost": 2, "type": "HERO_POWER", "set": "HERO_SKINS", "cardClass": "WARRIOR" },
            { "id": "HERO_01aabp2", "dbfId": 8, "name": "Armor Up!", "cost": 2, "type": "HERO_POWER", "set": "HERO_SKINS", "cardClass": "WARRIOR" },
            { "id": "HERO_08bp", "dbfId": 9, "name": "Fireblast", "cost": 2, "type": "HERO_POWER", "set": "LEGACY", "cardClass": "MAGE" },
            { "id": "CS2_034_H1", "dbfId": 10, "name": "Fireblast", "cost": 2, "type": "HERO_POWER", "set": "HERO_SKINS", "cardClass": "MAGE" },
            { "id": "HERO_08cshp_bigglesworth", "dbfId": 11, "name": "Fireblast", "cost": 2, "type": "HERO_POWER", "set": "HERO_SKINS", "cardClass": "MAGE" },
            { "id": "CS2_034_H1_AT_132", "dbfId": 12, "name": "Fireblast Rank 2", "cost": 2, "type": "HERO_POWER", "set": "HERO_SKINS", "cardClass": "MAGE" },
            { "id": "HERO_02bp", "dbfId": 13, "name": "Totemic Call", "cost": 2, "type": "HERO_POWER", "set": "LEGACY", "cardClass": "SHAMAN" },
            { "id": "HERO_02ajbp_Copy", "dbfId": 14, "name": "Totemic Call", "cost": 2, "type": "HERO_POWER", "set": "HERO_SKINS", "cardClass": "SHAMAN" }
        ]);
        cards.load_from_array_with_build(serde_json::from_value(rows).unwrap(), Some(258_741));

        for id in [
            "HERO_01aabp",
            "HERO_01aphp",
            "HERO_01bkhp_gold",
            "CS2_102_H1",
            "CS2_102_H3",
        ] {
            assert_eq!(
                basic_power_skin_key(&cards, id).as_deref(),
                Some("HERO_01BP"),
                "{id}"
            );
        }
        assert_eq!(
            basic_power_skin_key(&cards, "CS2_034_H1").as_deref(),
            Some("HERO_08BP")
        );
        assert_eq!(
            basic_power_skin_key(&cards, "HERO_08cshp_bigglesworth").as_deref(),
            Some("HERO_08BP")
        );
        assert_eq!(
            basic_power_skin_key(&cards, "HERO_02ajbp_Copy").as_deref(),
            Some("HERO_02BP")
        );
        for excluded in [
            "HERO_01bp",
            "HERO_01aphp2",
            "HERO_01aabp2",
            "CS2_034_H1_AT_132",
        ] {
            assert_eq!(basic_power_skin_key(&cards, excluded), None, "{excluded}");
        }
    }
}
