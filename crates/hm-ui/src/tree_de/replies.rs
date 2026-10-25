//! 大型 IPC 对象直接读字段，避免为已有 Value 树再生成一套多字段 Visitor。

use crate::app::MainArenaRun;
use hm_contract::ipc::{ArchetypeRefreshReport, ArenaRefCard, ArenaRunSideboardRow};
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

pub(crate) fn arena_runs(v: &Value) -> Result<Vec<MainArenaRun>, Error> {
    seq_with(v, arena_run)
}

pub(crate) fn arena_run(v: &Value) -> Result<MainArenaRun, Error> {
    let f = Fields::of(v, "MainArenaRun")?;
    let out = MainArenaRun {
        id: f.req("id")?,
        start_ts: f.req("startTs")?,
        hero_card_id: f.opt("heroCardId")?,
        hero_name: f.opt("heroName")?,
        picks: f.req_with("picks", super::cards::arena_offer_cards)?,
        redrafting: f.opt("redrafting")?,
        mode: f.opt("mode")?,
        done: f.opt("done")?,
        wins: f.req("wins")?,
        losses: f.req("losses")?,
        score: f.opt("score")?,
        stats_mode: f.opt("statsMode")?,
        ref_cards: f.opt_with("refCards", |v| seq_with(v, arena_ref_card))?,
        sideboards: f.opt_with("sideboards", |v| seq_with(v, arena_sideboard))?,
        offer: f.opt_with("offer", super::cards::arena_offer)?,
        tone: f.opt("tone")?,
        curve: f.opt("curve")?,
        display_count: f.opt("displayCount")?,
        ref_klass: f.opt("refKlass")?,
        high_win_rank: f.opt("highWinRank")?,
    };
    Ok(out)
}

fn arena_ref_card(v: &Value) -> Result<ArenaRefCard, Error> {
    let f = Fields::of(v, "ArenaRefCard")?;
    Ok(ArenaRefCard {
        card_id: f.req("cardId")?,
        name: f.req("name")?,
        cost: f.req("cost")?,
        klass: f.req("klass")?,
        wr: f.req("wr")?,
        wr_tone: f.opt("wrTone")?,
        pick_rate: f.opt("pickRate")?,
        wr_kind: f.req("wrKind")?,
        n: f.req("n")?,
        deck_n: f.opt("deckN")?,
        drawn_n: f.opt("drawnN")?,
        offered_n: f.req("offeredN")?,
        wr_lower_bound: f.req("wrLowerBound")?,
    })
}

fn arena_sideboard(v: &Value) -> Result<ArenaRunSideboardRow, Error> {
    let f = Fields::of(v, "ArenaRunSideboardRow")?;
    Ok(ArenaRunSideboardRow {
        owner_card_id: f.req("ownerCardId")?,
        owner_name: f.req("ownerName")?,
        card_id: f.req("cardId")?,
        name: f.req("name")?,
        cost: f.req("cost")?,
        count: f.req("count")?,
        merge_copies: f.opt("mergeCopies")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_de::parity::check_tree_with;
    use serde_json::json;

    #[test]
    fn arena_readers_preserve_reference_samples_and_sideboard_merge_metadata() {
        let reference = json!({"cardId":"A","name":"参考牌","cost":2.5,"klass":"MAGE",
            "wr":57.125,"wrTone":"wr-high","pickRate":0.125,"wrKind":"drawn",
            "n":1234.5,"deckN":1000.0,"drawnN":1234.5,"offeredN":2000.25,
            "wrLowerBound":56.0625});
        let sideboard = json!({"ownerCardId":"OWNER","ownerName":"Owner","cardId":"B",
            "name":"备牌","cost":3,"count":2,"mergeCopies":3});
        let wire = json!({"id":"run","startTs":42,"picks":[],"wins":3,"losses":1,
            "refCards":[reference],"sideboards":[sideboard]});
        let decoded = arena_run(&wire).expect("参考榜与备牌");
        assert_eq!(decoded.ref_cards.as_ref().unwrap()[0].n, 1234.5);
        assert_eq!(
            decoded.ref_cards.as_ref().unwrap()[0].wr_lower_bound,
            56.0625
        );
        assert_eq!(
            decoded.sideboards.as_ref().unwrap()[0].merge_copies,
            Some(3)
        );
        check_tree_with(wire.clone(), arena_run);
        check_tree_with(json!([wire]), arena_runs);
    }
}
