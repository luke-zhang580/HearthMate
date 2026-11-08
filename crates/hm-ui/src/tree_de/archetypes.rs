//! 原型矩阵与刷新预览共用字段读取器；列行顺序、草稿身份、差异与来源信息完整保留。

use hm_contract::ipc::{
    ArchetypeDiffReport, ArchetypeLibraryInfo, ArchetypeMatrix, ArchetypeMatrixDeck,
    ArchetypeMatrixRow, ArchetypeRefreshApplied, ArchetypeRefreshReport, ArchetypeRefreshReverted,
    DraftAddition, DraftAdditionCard, DraftSkipped, DraftSlice, MissingLocal, StaleLocal,
    UnknownCoreCard,
};
use hm_contract::match_views::ArchetypeCellVM;
use hm_contract::types::MatchSummaryBucket;

use crate::value_de::{seq_with, struct_readers};

use super::enums;

struct_readers! {
    pub(crate) fn archetype_matrix -> ArchetypeMatrix {
        req decks: |v| seq_with(v, matrix_deck),
        req rows: |v| seq_with(v, matrix_row),
        req total,
        req identified,
        req backfilled,
        req scope,
        opt library: library,
    }

    fn matrix_deck -> ArchetypeMatrixDeck {
        req key,
        opt name,
        opt klass,
        req games,
        opt other,
    }

    fn matrix_row -> ArchetypeMatrixRow {
        req id,
        req name,
        opt klass,
        req total: bucket,
        req cells: |v| seq_with(v, bucket),
        req backfilled,
        opt cell_views: |v| seq_with(v, cell),
        opt total_view: cell,
    }

    pub(super) fn bucket -> MatchSummaryBucket {
        req w,
        req l,
        req tied,
        req total,
    }

    fn cell -> ArchetypeCellVM {
        opt rate,
        opt rate_tone: enums::wr_tone,
    }

    fn library -> ArchetypeLibraryInfo {
        req origin: enums::archetype_origin,
        req count,
        opt patch,
    }

    pub(crate) fn archetype_report -> ArchetypeRefreshReport {
        req ok,
        req draft_id,
        req generated_at,
        req source,
        req slice: slice,
        opt base_patch,
        opt upstream_patch,
        req local_count,
        req cloud_count,
        req report: diff_report,
        req additions: |v| seq_with(v, addition),
        req skipped: |v| seq_with(v, skipped),
        req detail_failures,
    }

    fn slice -> DraftSlice {
        req format,
        req rank,
        req time,
    }

    fn diff_report -> ArchetypeDiffReport {
        req likely_stale: |v| seq_with(v, stale),
        req missing_locally: |v| seq_with(v, missing),
        req unknown_core_cards: |v| seq_with(v, unknown_card),
    }

    fn stale -> StaleLocal {
        req id,
        opt name_en,
    }

    fn missing -> MissingLocal {
        req cloud_id,
        req name,
        req total_games,
    }

    fn unknown_card -> UnknownCoreCard {
        req archetype_id,
        req card_id,
    }

    fn addition -> DraftAddition {
        req id,
        req cloud_id,
        req klass,
        req name,
        req core_cards: |v| seq_with(v, addition_card),
        req total_games,
        opt winrate,
        opt dropped_overlap,
    }

    fn addition_card -> DraftAdditionCard {
        req id,
        opt name,
        req per_game,
    }

    fn skipped -> DraftSkipped {
        req cloud_id,
        req name,
        req total_games,
        req reason: enums::draft_skip_reason,
    }

    pub(crate) fn archetype_applied -> ArchetypeRefreshApplied {
        req ok,
        req added,
        req count,
    }

    pub(crate) fn archetype_reverted -> ArchetypeRefreshReverted {
        req ok,
        req origin: enums::archetype_origin,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value_de::parity::check_tree_with;
    use hm_contract::ipc::ArchetypeRefreshReply;
    use serde_json::{json, Value};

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
