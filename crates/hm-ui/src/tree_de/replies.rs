//! 大型 IPC 对象直接读字段，避免为已有 Value 树再生成一套多字段 Visitor。

use crate::app::MainMatchSummary as MatchSummary;
use hm_contract::ipc::{ArchetypeRefreshReport, ArenaRunRow};
use serde_json::{Error, Value};

use crate::value_de::{seq_with, Fields};

pub(crate) fn saved_decks(v: &Value) -> Result<Vec<hm_contract::types::SavedDeck>, Error> {
    seq_with(v, saved_deck)
}

pub(super) fn saved_deck(v: &Value) -> Result<hm_contract::types::SavedDeck, Error> {
    let f = Fields::of(v, "SavedDeck")?;
    let mut deck = hm_contract::types::SavedDeck {
        id: f.req("id")?,
        name: f.req("name")?,
        code: f.req("code")?,
        klass: f.opt("klass")?,
        tags: f.req("tags")?,
        notes: f.req("notes")?,
        created_at: f.req("createdAt")?,
        updated_at: f.req("updatedAt")?,
        extra: Default::default(),
    };
    // 对象已由 Fields 验证。未知键与 flatten 同样保留顺序和值，不再经 Content 暂存已知字段。
    if let Some(fields) = v.as_object() {
        for (key, value) in fields {
            if !matches!(
                key.as_str(),
                "id" | "name" | "code" | "klass" | "tags" | "notes" | "createdAt" | "updatedAt"
            ) {
                deck.extra.insert(key.clone(), value.clone());
            }
        }
    }
    Ok(deck)
}

pub(crate) fn match_summary(v: &Value) -> Result<MatchSummary, Error> {
    let f = Fields::of(v, "MatchSummary")?;
    let out = MatchSummary {
        w: f.req("w")?,
        l: f.req("l")?,
        tied: f.req("tied")?,
        total: f.req("total")?,
        facets: f.req("facets")?,
        first_ts: f.opt("firstTs")?,
        last_ts: f.opt("lastTs")?,
        streak: f.opt("streak")?,
        bg: f.req("bg")?,
        bg_duo: f.opt("bgDuo")?,
        scope: f.opt("scope")?,
        mulligan: f.opt("mulligan")?,
        share_card: f.opt("shareCard")?,
        rank_series: f.opt("rankSeries")?,
        bg_rating_series: f.opt("bgRatingSeries")?,
        month_trend: f.opt("monthTrend")?,
        filter_options: f.opt("filterOptions")?,
        bg_only_metrics: f.opt("bgOnlyMetrics")?,
        bar_rows: f.opt("barRows")?,
        bg_stats: f.opt("bgStats")?,
    };
    Ok(out)
}

pub(crate) fn archetype_report(v: &Value) -> Result<ArchetypeRefreshReport, Error> {
    let f = Fields::of(v, "ArchetypeRefreshReport")?;
    let out = ArchetypeRefreshReport {
        ok: f.req("ok")?,
        draft_id: f.req("draftId")?,
        generated_at: f.req("generatedAt")?,
        source: f.req("source")?,
        slice: f.req("slice")?,
        base_patch: f.opt("basePatch")?,
        upstream_patch: f.opt("upstreamPatch")?,
        local_count: f.req("localCount")?,
        cloud_count: f.req("cloudCount")?,
        report: f.req("report")?,
        additions: f.req("additions")?,
        skipped: f.req("skipped")?,
        detail_failures: f.req("detailFailures")?,
    };
    Ok(out)
}

pub(crate) fn arena_runs(v: &Value) -> Result<Vec<ArenaRunRow>, Error> {
    seq_with(v, arena_run)
}

pub(crate) fn arena_run(v: &Value) -> Result<ArenaRunRow, Error> {
    let f = Fields::of(v, "ArenaRunRow")?;
    let out = ArenaRunRow {
        id: f.req("id")?,
        run_key: f.opt("runKey")?,
        run_key_aliases: f.opt("runKeyAliases")?,
        start_ts: f.req("startTs")?,
        hero_card_id: f.opt("heroCardId")?,
        hero_name: f.opt("heroName")?,
        picks: f.req_with("picks", super::cards::arena_offer_cards)?,
        deck: f.opt("deck")?,
        redrafting: f.opt("redrafting")?,
        redrafted: f.opt("redrafted")?,
        deck_codes: f.opt("deckCodes")?,
        mode: f.opt("mode")?,
        done: f.opt("done")?,
        wins: f.req("wins")?,
        losses: f.req("losses")?,
        format: f.req("format")?,
        score: f.opt("score")?,
        stats_mode: f.opt("statsMode")?,
        stats_context: f.opt("statsContext")?,
        ref_cards: f.opt("refCards")?,
        sideboards: f.opt("sideboards")?,
        offer: f.opt_with("offer", super::cards::arena_offer)?,
        tone: f.opt("tone")?,
        curve: f.opt("curve")?,
        display_count: f.opt("displayCount")?,
        ref_klass: f.opt("refKlass")?,
        high_win_rank: f.opt("highWinRank")?,
    };
    Ok(out)
}
