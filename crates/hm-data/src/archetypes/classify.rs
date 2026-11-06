//! 对手原型判定（WP-4A / F1-03）：结算写入战绩与旧战绩离线重判**共用**的纯函数。
//!
//! 和悬浮层实时显示是同一个判定（[`ArchetypeDb::match_archetype`]，口径见 `super::db` 模块头
//! 「叫名字」）：局末叫得出名字才写进战绩；叫不出、或中途撤下过，就不写（战绩页记作「未识别」）。

use hm_core::game_type::{archetype_names_apply, is_archetype_eligible};
use hm_core::types::{MatchOppArchetype, MatchRecord, MatchSide};

use super::db::ArchetypeDb;

/// 判定（纯函数）。`played` 是对手本局打出的牌，按出牌顺序（原始 id，内部按 `CORE_` / `VAN_` 归一）；
/// `current_patch` 是当前构筑补丁的版本串，不知道时传 `None`（一律不写）。
#[must_use]
pub fn classify_opp_archetype(
    db: &ArchetypeDb,
    klass: Option<&str>,
    played: &[String],
    current_patch: Option<&str>,
) -> Option<MatchOppArchetype> {
    let hit = db.match_archetype(klass, played, "en", current_patch)?;
    Some(MatchOppArchetype {
        id: hit.id,
        cloud_id: hit.cloud_id,
        ..MatchOppArchetype::default()
    })
}

/// 战绩记录 → 判定输入（对手职业 + 对手出过的牌）；非构筑 PvP、没有 `oppPlayed` 的旧记录返回 `None`。
///
/// 判定要按出牌顺序：`oppPlayed` 是按次数 / 费用排过序的，所以先取逐次打出（`timeline`）里对手的牌，
/// 再补上 `timeline` 里没有的。
#[must_use]
pub fn record_classify_input(rec: &MatchRecord) -> Option<(Option<&str>, Vec<String>)> {
    if !is_archetype_eligible(rec.game_type.as_deref()) {
        return None;
    }
    let played = rec.opp_played.as_ref()?;
    let mut ids: Vec<String> = rec
        .timeline
        .iter()
        .flatten()
        .filter(|p| p.side == MatchSide::Opp && !p.card_id.is_empty())
        .map(|p| p.card_id.clone())
        .collect();
    for p in played.iter().filter(|p| !p.card_id.is_empty()) {
        if !ids.contains(&p.card_id) {
            ids.push(p.card_id.clone());
        }
    }
    Some((rec.opp_class.as_deref(), ids))
}

/// 按现行口径重判一条已落库的战绩：不是天梯 / 休闲 / 好友的对局返回 `None`（原样不动）；
/// 其余返回重判后的字段——标准赛制、有出牌记录且叫得出名字时带 `backfilled`，狂野 / 缺赛制 /
/// 缺出牌记录 / 判不出一律为「未识别」（`Some(None)`）。
///
/// 记录里没有补丁号，按原型库自己的补丁判。
#[must_use]
pub fn rejudge_opp_archetype(
    db: &ArchetypeDb,
    rec: &MatchRecord,
) -> Option<Option<MatchOppArchetype>> {
    if !is_archetype_eligible(rec.game_type.as_deref()) {
        return None;
    }
    if !archetype_names_apply(rec.game_type.as_deref(), rec.format_type.as_deref()) {
        return Some(None);
    }
    let Some((klass, played)) = record_classify_input(rec) else {
        return Some(None);
    };
    Some(
        classify_opp_archetype(db, klass, &played, db.patch_tag()).map(|mut hit| {
            hit.backfilled = Some(true);
            hit
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_core::types::{MatchPlayedCard, MatchTimelinePlay};
    use serde_json::{json, Value};

    const PATCH: Option<&str> = Some("36.6");

    fn arch(id: &str, klass: &str, cards: Value, min_matches: i64) -> Value {
        let signature: Vec<Value> = cards
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c.as_str().or_else(|| c["id"].as_str()))
            .map(Value::from)
            .collect();
        json!({
            "id": id,
            "klass": klass,
            "name": { "zh": format!("中-{id}"), "en": format!("en-{id}") },
            "coreCards": cards,
            "minMatches": min_matches,
            "evidencePatch": "36.6",
            "signatureCards": signature
        })
    }

    fn db_with(list: Vec<Value>) -> ArchetypeDb {
        let mut db = ArchetypeDb::new();
        db.load_from_values(&[json!({ "patch": "36.6", "archetypes": list })]);
        db
    }

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_string()).collect()
    }

    fn sample_db() -> ArchetypeDb {
        let mut quest = arch(
            "hunter-quest",
            "HUNTER",
            json!([{ "id": "QUEST", "weight": 3 }]),
            1,
        );
        quest["cloudId"] = json!(733);
        db_with(vec![
            arch("hunter-face", "HUNTER", json!(["A", "B", "C", "D"]), 2),
            quest,
            arch("mage-x", "MAGE", json!(["M1", "M2", "M3"]), 2),
        ])
    }

    #[test]
    fn too_few_cards_is_unknown() {
        let db = sample_db();
        let classify = |klass: Option<&str>, played: &[&str]| {
            classify_opp_archetype(&db, klass, &ids(played), PATCH)
        };
        assert_eq!(classify(Some("HUNTER"), &[]), None, "一张没打");
        assert_eq!(
            classify(Some("HUNTER"), &["A"]),
            None,
            "只见一张普通核心卡：没过 minMatches / 单卡权重"
        );
        assert_eq!(
            classify(Some("HUNTER"), &["X", "Y", "Z"]),
            None,
            "打了牌但一张核心卡都没中"
        );
        assert_eq!(classify(None, &["A", "B"]), None, "没有职业");
        assert_eq!(
            classify(Some("PRIEST"), &["A", "B"]),
            None,
            "职业里没有原型"
        );
    }

    #[test]
    fn clear_hit_is_recorded_with_id_and_cloud_id_only() {
        let db = sample_db();
        let hit = classify_opp_archetype(&db, Some("HUNTER"), &ids(&["QUEST"]), PATCH)
            .expect("任务卡单卡应判定");
        assert_eq!(hit.id, "hunter-quest");
        assert_eq!(hit.cloud_id, Some(733));
        assert_eq!(hit.confidence, None, "不写置信");
        assert_eq!(hit.ambiguous, None, "不再有存疑");
        assert_eq!(hit.backfilled, None, "结算判定不带回填标记");

        let hit = classify_opp_archetype(&db, Some("HUNTER"), &ids(&["CORE_A", "VAN_B"]), PATCH);
        assert_eq!(
            hit.map(|h| h.id).as_deref(),
            Some("hunter-face"),
            "CORE_/VAN_ 归一后同样命中"
        );
    }

    #[test]
    fn competing_or_withdrawn_names_are_not_recorded() {
        let db = db_with(vec![
            arch("a", "MAGE", json!(["X", "Y"]), 2),
            arch("b", "MAGE", json!(["X", "Y", "Z"]), 2),
        ]);
        assert_eq!(
            classify_opp_archetype(&db, Some("MAGE"), &ids(&["X", "Y"]), PATCH),
            None,
            "两个原型同时过门槛：不写"
        );
        let db = sample_db();
        assert_eq!(
            classify_opp_archetype(&db, Some("HUNTER"), &ids(&["A", "B", "QUEST"]), PATCH),
            None,
            "局中叫过 hunter-face、后来出了任务卡：撤下过就不写"
        );
    }

    #[test]
    fn known_other_patch_is_not_recorded_but_unknown_patch_is() {
        let db = sample_db();
        let played = ids(&["A", "B", "C"]);
        assert_eq!(
            classify_opp_archetype(&db, Some("HUNTER"), &played, Some("37.0")),
            None,
            "已知补丁与原型库主版本不一致：不写"
        );
        assert_eq!(
            classify_opp_archetype(&db, Some("HUNTER"), &played, None).map(|h| h.id),
            Some("hunter-face".to_owned()),
            "补丁不知道：按原型库照常判"
        );
    }

    fn record(game_type: &str, opp_class: &str, played: &[&str]) -> MatchRecord {
        MatchRecord {
            ts: 1,
            result: "WON".into(),
            game_type: Some(game_type.into()),
            format_type: Some("FT_STANDARD".into()),
            opp_class: Some(opp_class.into()),
            opp_played: Some(
                played
                    .iter()
                    .map(|id| MatchPlayedCard {
                        card_id: (*id).into(),
                        name: (*id).into(),
                        count: 1,
                    })
                    .collect(),
            ),
            ..MatchRecord::default()
        }
    }

    fn timeline(plays: &[(MatchSide, &str)]) -> Option<Vec<MatchTimelinePlay>> {
        Some(
            plays
                .iter()
                .map(|(side, id)| MatchTimelinePlay {
                    turn: 1,
                    side: *side,
                    card_id: (*id).into(),
                    name: (*id).into(),
                })
                .collect(),
        )
    }

    #[test]
    fn rejudge_relabels_old_records_by_the_current_rules() {
        let db = sample_db();
        let mut old = record("GT_RANKED", "HUNTER", &["A", "B", "C"]);
        old.opp_archetype = Some(MatchOppArchetype {
            id: "old-id".into(),
            confidence: Some(0.4),
            ambiguous: Some(true),
            ..MatchOppArchetype::default()
        });
        let hit = rejudge_opp_archetype(&db, &old).expect("构筑对战要重判");
        let hit = hit.expect("叫得出名字");
        assert_eq!(hit.id, "hunter-face", "旧标签按现行口径改写");
        assert_eq!(hit.backfilled, Some(true), "离线判出的带回填标记");
        assert_eq!((hit.confidence, hit.ambiguous), (None, None));

        let mut few = old.clone();
        few.opp_played = record("GT_RANKED", "HUNTER", &["A"]).opp_played;
        assert_eq!(
            rejudge_opp_archetype(&db, &few),
            Some(None),
            "判不出：改记未识别"
        );
        let mut wild = old.clone();
        wild.format_type = Some("FT_WILD".into());
        assert_eq!(
            rejudge_opp_archetype(&db, &wild),
            Some(None),
            "狂野：未识别"
        );
        let mut no_format = old.clone();
        no_format.format_type = None;
        assert_eq!(rejudge_opp_archetype(&db, &no_format), Some(None));
        let mut no_played = old.clone();
        no_played.opp_played = None;
        assert_eq!(rejudge_opp_archetype(&db, &no_played), Some(None));
        assert_eq!(
            rejudge_opp_archetype(&db, &record("GT_ARENA", "HUNTER", &["A", "B", "C"])),
            None,
            "竞技场原样不动"
        );
    }

    /// 重判按出牌顺序：`oppPlayed` 是排过序的，先看逐次打出里对手的牌。
    #[test]
    fn rejudge_follows_the_play_order_from_the_timeline() {
        let db = sample_db();
        let mut rec = record("GT_RANKED", "HUNTER", &["QUEST", "A", "B"]);
        rec.timeline = timeline(&[
            (MatchSide::Opp, "A"),
            (MatchSide::Me, "M1"),
            (MatchSide::Opp, "B"),
            (MatchSide::Opp, "QUEST"),
        ]);
        let (_, played) = record_classify_input(&rec).expect("输入");
        assert_eq!(played, ids(&["A", "B", "QUEST"]));
        assert_eq!(
            rejudge_opp_archetype(&db, &rec),
            Some(None),
            "先叫出 hunter-face、后出任务卡：撤下过，未识别"
        );
        rec.timeline = timeline(&[(MatchSide::Opp, "QUEST"), (MatchSide::Opp, "A")]);
        let hit = rejudge_opp_archetype(&db, &rec).flatten().map(|h| h.id);
        assert_eq!(
            hit.as_deref(),
            Some("hunter-quest"),
            "任务卡先出；timeline 里没有的 B 补在后面"
        );
    }

    /// 结算与重判是同一个判定：同样的出牌给出同一个 id。
    #[test]
    fn settlement_and_rejudge_agree() {
        let db = sample_db();
        let rec = record("GT_CASUAL", "HUNTER", &["A", "B", "D"]);
        let (klass, played) = record_classify_input(&rec).expect("输入");
        let live = classify_opp_archetype(&db, klass, &played, PATCH).expect("结算判定");
        let again = rejudge_opp_archetype(&db, &rec).flatten().expect("重判");
        assert_eq!(live.id, again.id);
        assert_eq!(live.cloud_id, again.cloud_id);
    }
}
