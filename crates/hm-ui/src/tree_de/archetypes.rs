//! 原型矩阵与刷新预览共用字段读取器；列行顺序、草稿身份、差异与来源信息完整保留。

use hm_contract::ipc::{
    ArchetypeDiffReport, ArchetypeLibraryInfo, ArchetypeMatrix, ArchetypeMatrixDeck,
    ArchetypeMatrixRow, ArchetypeRefreshApplied, ArchetypeRefreshReport, ArchetypeRefreshReverted,
    DraftAddition, DraftAdditionCard, DraftSkipped, DraftSlice, MissingLocal, StaleLocal,
    UnknownCoreCard,
};
use hm_contract::match_views::ArchetypeCellVM;
use hm_contract::types::MatchSummaryBucket;
use serde_json::{Error, Value};

use crate::value_de::{seq_with, Fields};

use super::enums;

pub(crate) fn archetype_matrix(v: &Value) -> Result<ArchetypeMatrix, Error> {
    let f = Fields::of(v, "ArchetypeMatrix")?;
    Ok(ArchetypeMatrix {
        decks: f.req_with("decks", |v| seq_with(v, matrix_deck))?,
        rows: f.req_with("rows", |v| seq_with(v, matrix_row))?,
        total: f.req("total")?,
        identified: f.req("identified")?,
        backfilled: f.req("backfilled")?,
        scope: f.req("scope")?,
        library: f.opt_with("library", library)?,
        thin_min: f.opt("thinMin")?,
    })
}

fn matrix_deck(v: &Value) -> Result<ArchetypeMatrixDeck, Error> {
    let f = Fields::of(v, "ArchetypeMatrixDeck")?;
    Ok(ArchetypeMatrixDeck {
        key: f.req("key")?,
        name: f.opt("name")?,
        klass: f.opt("klass")?,
        games: f.req("games")?,
        other: f.opt("other")?,
    })
}

fn matrix_row(v: &Value) -> Result<ArchetypeMatrixRow, Error> {
    let f = Fields::of(v, "ArchetypeMatrixRow")?;
    Ok(ArchetypeMatrixRow {
        id: f.req("id")?,
        name: f.req("name")?,
        klass: f.opt("klass")?,
        total: f.req_with("total", bucket)?,
        cells: f.req_with("cells", |v| seq_with(v, bucket))?,
        backfilled: f.req("backfilled")?,
        ambiguous: f.req("ambiguous")?,
        cell_views: f.opt_with("cellViews", |v| seq_with(v, cell))?,
        total_view: f.opt_with("totalView", cell)?,
    })
}

pub(super) fn bucket(v: &Value) -> Result<MatchSummaryBucket, Error> {
    let f = Fields::of(v, "MatchSummaryBucket")?;
    Ok(MatchSummaryBucket {
        w: f.req("w")?,
        l: f.req("l")?,
        tied: f.req("tied")?,
        total: f.req("total")?,
    })
}

fn cell(v: &Value) -> Result<ArchetypeCellVM, Error> {
    let f = Fields::of(v, "ArchetypeCellVM")?;
    Ok(ArchetypeCellVM {
        rate: f.opt("rate")?,
        rate_tone: f.opt_with("rateTone", enums::wr_tone)?,
        thin: f.req("thin")?,
    })
}

fn library(v: &Value) -> Result<ArchetypeLibraryInfo, Error> {
    let f = Fields::of(v, "ArchetypeLibraryInfo")?;
    Ok(ArchetypeLibraryInfo {
        origin: f.req_with("origin", enums::archetype_origin)?,
        count: f.req("count")?,
        patch: f.opt("patch")?,
    })
}

pub(crate) fn archetype_report(v: &Value) -> Result<ArchetypeRefreshReport, Error> {
    let f = Fields::of(v, "ArchetypeRefreshReport")?;
    Ok(ArchetypeRefreshReport {
        ok: f.req("ok")?,
        draft_id: f.req("draftId")?,
        generated_at: f.req("generatedAt")?,
        source: f.req("source")?,
        slice: f.req_with("slice", slice)?,
        base_patch: f.opt("basePatch")?,
        upstream_patch: f.opt("upstreamPatch")?,
        local_count: f.req("localCount")?,
        cloud_count: f.req("cloudCount")?,
        report: f.req_with("report", diff_report)?,
        additions: f.req_with("additions", |v| seq_with(v, addition))?,
        skipped: f.req_with("skipped", |v| seq_with(v, skipped))?,
        detail_failures: f.req("detailFailures")?,
    })
}

fn slice(v: &Value) -> Result<DraftSlice, Error> {
    let f = Fields::of(v, "DraftSlice")?;
    Ok(DraftSlice {
        format: f.req("format")?,
        rank: f.req("rank")?,
        time: f.req("time")?,
    })
}

fn diff_report(v: &Value) -> Result<ArchetypeDiffReport, Error> {
    let f = Fields::of(v, "ArchetypeDiffReport")?;
    Ok(ArchetypeDiffReport {
        likely_stale: f.req_with("likelyStale", |v| seq_with(v, stale))?,
        missing_locally: f.req_with("missingLocally", |v| seq_with(v, missing))?,
        unknown_core_cards: f.req_with("unknownCoreCards", |v| seq_with(v, unknown_card))?,
    })
}

fn stale(v: &Value) -> Result<StaleLocal, Error> {
    let f = Fields::of(v, "StaleLocal")?;
    Ok(StaleLocal {
        id: f.req("id")?,
        name_en: f.opt("nameEn")?,
    })
}

fn missing(v: &Value) -> Result<MissingLocal, Error> {
    let f = Fields::of(v, "MissingLocal")?;
    Ok(MissingLocal {
        cloud_id: f.req("cloudId")?,
        name: f.req("name")?,
        total_games: f.req("totalGames")?,
    })
}

fn unknown_card(v: &Value) -> Result<UnknownCoreCard, Error> {
    let f = Fields::of(v, "UnknownCoreCard")?;
    Ok(UnknownCoreCard {
        archetype_id: f.req("archetypeId")?,
        card_id: f.req("cardId")?,
    })
}

fn addition(v: &Value) -> Result<DraftAddition, Error> {
    let f = Fields::of(v, "DraftAddition")?;
    Ok(DraftAddition {
        id: f.req("id")?,
        cloud_id: f.req("cloudId")?,
        klass: f.req("klass")?,
        name: f.req("name")?,
        core_cards: f.req_with("coreCards", |v| seq_with(v, addition_card))?,
        total_games: f.req("totalGames")?,
        winrate: f.opt("winrate")?,
        dropped_overlap: f.opt("droppedOverlap")?,
    })
}

fn addition_card(v: &Value) -> Result<DraftAdditionCard, Error> {
    let f = Fields::of(v, "DraftAdditionCard")?;
    Ok(DraftAdditionCard {
        id: f.req("id")?,
        name: f.opt("name")?,
        per_game: f.req("perGame")?,
    })
}

fn skipped(v: &Value) -> Result<DraftSkipped, Error> {
    let f = Fields::of(v, "DraftSkipped")?;
    Ok(DraftSkipped {
        cloud_id: f.req("cloudId")?,
        name: f.req("name")?,
        total_games: f.req("totalGames")?,
        reason: f.req_with("reason", enums::draft_skip_reason)?,
    })
}

pub(crate) fn archetype_applied(v: &Value) -> Result<ArchetypeRefreshApplied, Error> {
    let f = Fields::of(v, "ArchetypeRefreshApplied")?;
    Ok(ArchetypeRefreshApplied {
        ok: f.req("ok")?,
        added: f.req("added")?,
        count: f.req("count")?,
    })
}

pub(crate) fn archetype_reverted(v: &Value) -> Result<ArchetypeRefreshReverted, Error> {
    let f = Fields::of(v, "ArchetypeRefreshReverted")?;
    Ok(ArchetypeRefreshReverted {
        ok: f.req("ok")?,
        origin: f.req_with("origin", enums::archetype_origin)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_de::parity::check_tree_with;
    use hm_contract::ipc::ArchetypeRefreshReply;
    use serde_json::json;

    #[test]
    fn archetype_report_preserves_draft_identity_diff_samples_and_skip_reasons() {
        let mut wire = json!({"ok":true,"draftId":"sha256:草稿/~","generatedAt":i64::MAX,
            "source":"cloud","slice":{"format":"standard","rank":"legend","time":"current"},
            "basePatch":"32.4","upstreamPatch":"32.6","localCount":3,"cloudCount":4,
            "report":{"likelyStale":[{"id":"stale","nameEn":"Old Name"},{"id":"nameless"}],
                "missingLocally":[{"cloudId":i64::MAX,"name":"新原型","totalGames":1234.5}],
                "unknownCoreCards":[{"archetypeId":"stale","cardId":"UNKNOWN/~"}]},
            "additions":[{"id":"new","cloudId":123,"klass":"MAGE","name":"新原型",
                "coreCards":[{"id":"A","name":"核心牌","perGame":1.125},{"id":"B","perGame":0.0625}],
                "totalGames":456.25,"winrate":56.875,"droppedOverlap":["CORE_C","D"]}],
            "skipped":[],"detailFailures":[i64::MIN,i64::MAX]});
        wire["skipped"] = Value::Array(["detail", "class", "cores", "invalid"].into_iter()
            .map(|reason| json!({"cloudId":17,"name":"待核对","totalGames":100.5,"reason":reason})).collect());
        let decoded = archetype_report(&wire).unwrap();
        assert_eq!(decoded.draft_id, "sha256:草稿/~");
        assert_eq!(decoded.report.missing_locally[0].cloud_id, i64::MAX);
        assert_eq!(decoded.additions[0].core_cards[0].per_game, 1.125);
        assert_eq!(decoded.skipped.len(), 4);
        assert_eq!(
            crate::bridge::archetype_refresh_from_tree(&wire),
            Ok(ArchetypeRefreshReply::Report(decoded)),
        );
        check_tree_with(wire, archetype_report);
    }

    /// 写入 / 撤销两种成功回包：逐层删键、换类型与 derive 同成败；整条回包仍按报告 → 写入 → 撤销 → 失败信封的顺序认。
    #[test]
    fn refresh_applied_and_reverted_decode_like_the_derive() {
        let applied = json!({"ok":true,"added":i64::MAX,"count":0});
        check_tree_with(applied.clone(), archetype_applied);
        assert_eq!(
            crate::bridge::archetype_refresh_from_tree(&applied),
            Ok(ArchetypeRefreshReply::Applied(
                archetype_applied(&applied).expect("写入")
            )),
        );
        for origin in ["none", "bundled", "user", "refreshed"] {
            let reverted = json!({"ok":true,"origin":origin});
            check_tree_with(reverted.clone(), archetype_reverted);
            assert_eq!(
                crate::bridge::archetype_refresh_from_tree(&reverted),
                Ok(ArchetypeRefreshReply::Reverted(
                    archetype_reverted(&reverted).expect("撤销")
                )),
            );
        }
        for bad in [
            json!({"ok":true,"origin":"cloud"}),
            json!({"ok":true,"added":1}),
        ] {
            assert_eq!(
                crate::bridge::archetype_refresh_from_tree(&bad).ok(),
                serde_json::from_value::<ArchetypeRefreshReply>(bad.clone()).ok(),
                "{bad}"
            );
        }
    }
}
