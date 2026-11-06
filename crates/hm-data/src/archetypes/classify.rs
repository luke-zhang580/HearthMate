//! 对手原型判定（WP-4A / F1-03）：结算写入战绩与历史离线回填**共用**的纯函数。
//!
//! 和悬浮层实时显示是同一个判定（[`ArchetypeDb::match_archetype`]，口径见 `super::db` 模块头
//! 「叫名字」）：局末叫得出名字才写进战绩；叫不出、或中途撤下过，就不写（战绩页记作「未识别」）。

use hm_core::game_type::is_archetype_eligible;
use hm_core::types::{MatchOppArchetype, MatchRecord};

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
#[must_use]
pub fn record_classify_input(rec: &MatchRecord) -> Option<(Option<&str>, Vec<String>)> {
    if !is_archetype_eligible(rec.game_type.as_deref()) {
        return None;
    }
    let played = rec.opp_played.as_ref()?;
    let ids: Vec<String> = played
        .iter()
        .filter(|p| !p.card_id.is_empty())
        .map(|p| p.card_id.clone())
        .collect();
    Some((rec.opp_class.as_deref(), ids))
}

/// 离线回填一条（**只补缺**）：已有 `oppArchetype` / 不适用 / 判不出 → `None`；判出的标 `backfilled`。
///
/// 记录里没有补丁号，这里当它就是原型库标注的补丁来判；旧对局可能是别的补丁打的，所以不在启动时自动跑。
#[must_use]
pub fn backfill_opp_archetype(db: &ArchetypeDb, rec: &MatchRecord) -> Option<MatchOppArchetype> {
    if rec.opp_archetype.is_some() {
        return None;
    }
    let (klass, played) = record_classify_input(rec)?;
    let mut hit = classify_opp_archetype(db, klass, &played, db.patch_tag())?;
    hit.backfilled = Some(true);
    Some(hit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_core::types::MatchPlayedCard;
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

    #[test]
    fn backfill_only_fills_missing_and_marks_backfilled() {
        let db = sample_db();
        let rec = record("GT_RANKED", "HUNTER", &["A", "B", "C"]);
        let hit = backfill_opp_archetype(&db, &rec).expect("应回填");
        assert_eq!(hit.id, "hunter-face");
        assert_eq!(hit.backfilled, Some(true));

        // 已有字段：不改写（哪怕现在的库会判成别的）
        let mut kept = rec.clone();
        kept.opp_archetype = Some(MatchOppArchetype {
            id: "old-id".into(),
            ..MatchOppArchetype::default()
        });
        assert_eq!(backfill_opp_archetype(&db, &kept), None);

        // 不适用：竞技场 / 战棋 / 没有出牌记录
        assert_eq!(
            backfill_opp_archetype(&db, &record("GT_ARENA", "HUNTER", &["A", "B", "C"])),
            None
        );
        let mut no_played = rec.clone();
        no_played.opp_played = None;
        assert_eq!(backfill_opp_archetype(&db, &no_played), None);
        assert_eq!(record_classify_input(&no_played), None);
    }

    /// 结算与回填是同一个判定：同样的输入给出同一个 id。
    #[test]
    fn settlement_and_backfill_agree() {
        let db = sample_db();
        let rec = record("GT_CASUAL", "HUNTER", &["A", "B", "D"]);
        let (klass, played) = record_classify_input(&rec).expect("输入");
        let live = classify_opp_archetype(&db, klass, &played, PATCH).expect("结算判定");
        let back = backfill_opp_archetype(&db, &rec).expect("回填");
        assert_eq!(live.id, back.id);
        assert_eq!(live.cloud_id, back.cloud_id);
    }
}
