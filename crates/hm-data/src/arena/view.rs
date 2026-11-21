//! 竞技场轮次展示服务：逐抓评分、备牌区、参考榜、重抽与赛季投影。
//!
//! 输入只借用轮次、卡库和云统计；竞技场服务负责状态快照与缓存发布，本模块不取锁、不做 IO。
//! 从领域输入直接构造契约行，避免持久化 JSON → 插键 → IPC 反序列化的中间表示。

use hm_contract::ipc::{ArenaRunRow, ArenaRunSideboardRow};
use hm_contract::presentation::UiText;
use hm_contract::types::{
    ArenaDeckEntry, ArenaMode, ArenaRedraftVM, ArenaRun, ArenaSeasonModeVM, ArenaSeasonVM,
    ArenaStatContext, ArenaStatsMode,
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

impl ArenaViewBuilder<'_> {
    fn basic_power_skin_key(&self, id: &str) -> Option<String> {
        let skin = self.cards.get(id)?;
        let root = hm_contract::deck_rules::basic_hero_card_id(skin.card_class.as_deref()?)?;
        let suffix = id.strip_prefix(root)?.strip_suffix("bp")?;
        let base = self.cards.get(&format!("{root}bp"))?;
        (skin.set.as_deref() == Some("HERO_SKINS")
            && skin.card_type.as_deref() == Some("HERO_POWER")
            && !suffix.is_empty()
            && suffix.bytes().all(|b| b.is_ascii_alphabetic())
            && skin.cost == base.cost
            && skin.name == base.name)
            .then(|| base.id.to_ascii_uppercase())
    }

    pub(super) fn attach_ready_deck_stats(
        &self,
        run: &ArenaRun,
        rows: &mut [hm_contract::arena_draft::ArenaDraftedCardVM],
    ) {
        let Some(mode) = run.mode else { return };
        let (bundle, overview) = match mode {
            ArenaMode::Normal => (&self.normal, self.classes_normal),
            ArenaMode::Underground => (&self.underground, self.classes_underground),
        };
        let class =
            score::arena_hero_card_class(run.hero_card_id.as_deref(), |id| self.cards.class_of(id));
        let Some(context) = score::arena_class_context(class.as_deref()) else {
            return;
        };
        let Some(stats) = bundle.by_class.and_then(|tables| tables.get(&context)) else {
            return;
        };
        let baseline = cloud::arena_class_row(overview, Some(&context)).map(|row| {
            let power = run.hero_power_card_id.as_deref().and_then(|id| {
                let card = self.cards.get_by_alias(id)?;
                let sample = row
                    .hero_powers
                    .get(&id.to_ascii_uppercase())
                    .or_else(|| row.hero_powers.get(&self.basic_power_skin_key(id)?))?;
                (sample.games > 0.0).then_some((sample, card.name.as_str()))
            });
            power.map_or((row.wr, row.games, None), |(sample, name)| {
                (100.0 * sample.wins / sample.games, sample.games, Some(name))
            })
        });
        for row in rows {
            if let Some(stat) = score::lookup_arena_stat(stats, &row.card_id) {
                row.pick_rate = stat.pick_rate_high_wins.or(stat.pick_rate);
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
                                ("wr", UiText::raw(format!("{wr:.2}%"))),
                                ("deckN", UiText::raw(format!("{deck_n:.0}"))),
                                ("label", base_label),
                                ("base", UiText::raw(format!("{base:.2}%"))),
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
        let picked = score::pick_arena_stat_bundle(
            mode,
            hero_class.as_deref(),
            &self.normal,
            &self.underground,
            true,
        );
        let stats = picked.map.unwrap_or(&empty);
        let overview = match picked.stats_mode {
            Some(score::ArenaStatsMode::Underground) => self.classes_underground,
            _ => self.classes_normal,
        };
        let class_wr = cloud::arena_class_row(overview, hero_class.as_deref()).map(|row| row.wr);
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
                        cards.get(&p.card_id).map(|c| c.name.as_str()),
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
                let card = cards.get(&sb.card_id);
                let owner = cards.get(&sb.owner_card_id);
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
                cloud::top_arena_cards_for_class(
                    stats,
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
    Some(match context {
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
    let c = cards.get(id)?;
    Some(score::ArenaOfferLookupCard {
        name: Some(c.name.clone()),
        cost: Some(c.cost as f64),
        card_class: c.card_class.clone(),
        classes: c.classes.clone().unwrap_or_default(),
        card_type: c.card_type.clone(),
        races: c.races.clone().unwrap_or_default(),
        rarity: c.rarity.clone(),
    })
}

fn arena_lookup_info(cards: &CardsDb, id: &str) -> Option<cloud::ArenaCardLookupInfo> {
    let c = cards.get(id)?;
    Some(cloud::ArenaCardLookupInfo {
        name: Some(c.name.clone()),
        cost: Some(c.cost as f64),
        card_class: c.card_class.clone(),
        classes: c.classes.clone().unwrap_or_default(),
        card_type: c.card_type.clone(),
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
        let active = crate::arena::live::arena_active_draft_run(run);
        let hero_class = score_mod::arena_hero_card_class(
            active.and_then(|r| r.hero_card_id.as_deref()),
            |id: &str| cards.get(id).and_then(|c| c.card_class.clone()),
        );
        let empty: IndexMap<String, ArenaCardCloudStat> = IndexMap::new();
        let normal_bundle = &self.normal;
        let ug_bundle = &self.underground;
        let stats_mode = run.and_then(|r| r.mode).map(|m| match m {
            hm_contract::types::ArenaMode::Underground => score_mod::ArenaStatsMode::Underground,
            hm_contract::types::ArenaMode::Normal => score_mod::ArenaStatsMode::Normal,
        });
        let picked = score_mod::pick_arena_stat_bundle(
            stats_mode,
            hero_class.as_deref(),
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
        let class_row = |klass: Option<&str>| {
            let table = match picked.stats_mode {
                Some(score_mod::ArenaStatsMode::Underground) => self.classes_underground,
                _ => self.classes_normal,
            };
            crate::cloud::parse::arena_class_row(table, klass)
        };
        let class_wr = class_row(hero_class.as_deref()).map(|row| row.wr);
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
                class_winrate: class_wr,
                lookup: &|id: &str| arena_lookup_card(cards, id),
                related_ids_of: Some(&|id: &str| cards.firestone_related_ids(id).to_vec()),
            })
        };
        let offer_vm = |list: Vec<hm_contract::types::ArenaOfferCard>| {
            Some(hm_contract::types::ArenaOfferVM {
                cards: list,
                source: hm_contract::types::ArenaOfferSource::Memory,
                hero_power_choice: None,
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
                if list.iter().all(score_mod::arena_offer_recommendable) {
                    if let Some(best) = list.iter_mut().max_by(|a, b| {
                        a.wr.unwrap_or_default()
                            .total_cmp(&b.wr.unwrap_or_default())
                    }) {
                        best.recommended = Some(true);
                    }
                }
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
            .filter(|c| c.len() == 3 && c.iter().all(|id| id.starts_with("HERO_")))
        {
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
                        n: row.map(|r| r.games as i64),
                        ..hm_contract::types::ArenaOfferCard::default()
                    }
                })
                .collect();
            let best = list
                .iter()
                .enumerate()
                .filter_map(|(i, c)| c.wr.map(|wr| (i, wr)))
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i);
            for (i, c) in list.iter_mut().enumerate() {
                c.recommended = Some(best == Some(i));
            }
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
            return offer_vm(list);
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
                    offer_vm(list)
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
                    let mut seen: indexmap::IndexSet<String> =
                        list.iter().map(|c| c.card_id.clone()).collect();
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
                offer_vm(list)
            }
            Some(_) => None,
        }
    }
}
