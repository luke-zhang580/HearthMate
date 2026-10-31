//! 对手原型判定（WP-4A / F1-03）：结算写入战绩与历史离线回填**共用**的纯函数。
//!
//! 输入只有三样：对手职业、对手已打出的牌、原型表（[`ArchetypeDb`]）。评分沿用原型库的
//! v3 口径（`super::db` 模块头），在它之上只多做两条入库判断：
//!
//! | 情形 | 结论 | 入库 |
//! | --- | --- | --- |
//! | 没职业 / 没打牌 / 牌太少（没过 `minMatches`、单卡权重或置信门槛） | [`ArchetypeVerdict::Unknown`] | 不写（战绩页记作「未识别」） |
//! | 榜首与次名**分数与置信都相同** | [`ArchetypeVerdict::Tied`] | 不写：按数据文件顺序挑一个等于掷硬币，会把对阵矩阵带偏 |
//! | 榜首领先但分差小于 `AMBIGUOUS_SCORE_MARGIN` | [`ArchetypeVerdict::Matched`]，`ambiguous = true` | 写，带存疑标记 |
//! | 其余 | [`ArchetypeVerdict::Matched`] | 写 |
//!
//! 悬浮层的实时「疑似」提示仍走 `ArchetypeDb::match_archetype`（并列时照样给首名并标存疑）；
//! 两边用同一套评分，只是入库更保守。

use hm_core::game_type::is_archetype_eligible;
use hm_core::types::{MatchOppArchetype, MatchRecord};

use super::db::{ArchetypeDb, AMBIGUOUS_SCORE_MARGIN};

/// 判定结论。
#[derive(Debug, Clone, PartialEq)]
pub enum ArchetypeVerdict {
    /// 证据不足（见模块头表格第一行）。
    Unknown,
    /// 并列第一的原型 id（按数据文件顺序）。
    Tied(Vec<String>),
    /// 命中。
    Matched(MatchOppArchetype),
}

impl ArchetypeVerdict {
    /// 能写进战绩的那份；未知 / 并列为 `None`。
    #[must_use]
    pub fn into_record(self) -> Option<MatchOppArchetype> {
        match self {
            Self::Matched(hit) => Some(hit),
            Self::Unknown | Self::Tied(_) => None,
        }
    }
}

/// 判定（纯函数）。`played` 是对手本局打出的牌（原始 id，内部按 `CORE_` / `VAN_` 归一）。
#[must_use]
pub fn classify_opp_archetype(
    db: &ArchetypeDb,
    klass: Option<&str>,
    played: &[String],
) -> ArchetypeVerdict {
    let picks = db.ranked_picks(klass, played);
    let Some(best) = picks.first() else {
        return ArchetypeVerdict::Unknown;
    };
    let tied: Vec<String> = picks
        .iter()
        .take_while(|p| p.score == best.score && p.confidence == best.confidence)
        .map(|p| p.id.clone())
        .collect();
    if tied.len() > 1 {
        return ArchetypeVerdict::Tied(tied);
    }
    let ambiguous = picks
        .get(1)
        .is_some_and(|runner| best.score - runner.score < AMBIGUOUS_SCORE_MARGIN);
    ArchetypeVerdict::Matched(MatchOppArchetype {
        id: best.id.clone(),
        cloud_id: best.cloud_id,
        confidence: Some(best.confidence),
        ambiguous: ambiguous.then_some(true),
        backfilled: None,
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
#[must_use]
pub fn backfill_opp_archetype(db: &ArchetypeDb, rec: &MatchRecord) -> Option<MatchOppArchetype> {
    if rec.opp_archetype.is_some() {
        return None;
    }
    let (klass, played) = record_classify_input(rec)?;
    let mut hit = classify_opp_archetype(db, klass, &played).into_record()?;
    hit.backfilled = Some(true);
    Some(hit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_core::types::MatchPlayedCard;
    use serde_json::{json, Value};

    fn arch(id: &str, klass: &str, cards: Value, min_matches: i64) -> Value {
        json!({
            "id": id,
            "klass": klass,
            "name": { "zh": format!("中-{id}"), "en": format!("en-{id}") },
            "coreCards": cards,
            "minMatches": min_matches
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
        assert_eq!(
            classify_opp_archetype(&db, Some("HUNTER"), &[]),
            ArchetypeVerdict::Unknown,
            "一张没打"
        );
        assert_eq!(
            classify_opp_archetype(&db, Some("HUNTER"), &ids(&["A"])),
            ArchetypeVerdict::Unknown,
            "只见一张普通核心卡：没过 minMatches / 单卡权重"
        );
        assert_eq!(
            classify_opp_archetype(&db, Some("HUNTER"), &ids(&["X", "Y", "Z"])),
            ArchetypeVerdict::Unknown,
            "打了牌但一张核心卡都没中"
        );
        assert_eq!(
            classify_opp_archetype(&db, None, &ids(&["A", "B"])),
            ArchetypeVerdict::Unknown,
            "没有职业"
        );
        assert_eq!(
            classify_opp_archetype(&db, Some("PRIEST"), &ids(&["A", "B"])),
            ArchetypeVerdict::Unknown,
            "职业里没有原型"
        );
    }

    #[test]
    fn clear_hit_is_matched_with_id_and_cloud_id() {
        let db = sample_db();
        let v = classify_opp_archetype(&db, Some("HUNTER"), &ids(&["QUEST"]));
        let ArchetypeVerdict::Matched(hit) = v else {
            panic!("任务卡单卡应判定：{v:?}");
        };
        assert_eq!(hit.id, "hunter-quest");
        assert_eq!(hit.cloud_id, Some(733));
        assert!(hit.confidence.is_some_and(|c| c > 0.0 && c <= 1.0));
        assert_eq!(hit.ambiguous, None);
        assert_eq!(hit.backfilled, None, "结算判定不带回填标记");

        let v = classify_opp_archetype(&db, Some("HUNTER"), &ids(&["A", "B", "C"]));
        assert!(matches!(&v, ArchetypeVerdict::Matched(h) if h.id == "hunter-face"));
        let v = classify_opp_archetype(&db, Some("HUNTER"), &ids(&["CORE_A", "VAN_B"]));
        assert!(
            matches!(&v, ArchetypeVerdict::Matched(h) if h.id == "hunter-face"),
            "CORE_/VAN_ 归一后同样命中：{v:?}"
        );
    }

    #[test]
    fn exact_tie_is_not_recorded() {
        let db = db_with(vec![
            arch("a", "MAGE", json!(["X", "Y"]), 2),
            arch("b", "MAGE", json!(["X", "Y"]), 2),
        ]);
        let v = classify_opp_archetype(&db, Some("MAGE"), &ids(&["X", "Y"]));
        assert_eq!(
            v,
            ArchetypeVerdict::Tied(ids(&["a", "b"])),
            "分数与置信都相同：并列，不按文件顺序硬挑"
        );
        assert_eq!(v.into_record(), None);
        // 实时提示照旧给首名（只是标存疑）
        let live = db
            .match_archetype(Some("MAGE"), &ids(&["X", "Y"]), "zh")
            .expect("实时提示仍给首名");
        assert!(live.ambiguous);
    }

    #[test]
    fn near_tie_is_recorded_as_ambiguous() {
        // a：命中 X+Y（分 2，覆盖 2/2）；b：命中 X+Y（分 2，覆盖 2/3）——同分不同置信
        let db = db_with(vec![
            arch("a", "MAGE", json!(["X", "Y"]), 2),
            arch("b", "MAGE", json!(["X", "Y", "Z"]), 2),
        ]);
        let v = classify_opp_archetype(&db, Some("MAGE"), &ids(&["X", "Y"]));
        let ArchetypeVerdict::Matched(hit) = v else {
            panic!("置信不同就不算并列：{v:?}");
        };
        assert_eq!(hit.id, "a", "覆盖率高的置信更高");
        assert_eq!(hit.ambiguous, Some(true), "分差 < 1 标存疑");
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

    /// 结算与回填是同一个判定：同样的输入给出同一个 id / 置信。
    #[test]
    fn settlement_and_backfill_agree() {
        let db = sample_db();
        let rec = record("GT_CASUAL", "HUNTER", &["A", "B", "D"]);
        let (klass, played) = record_classify_input(&rec).expect("输入");
        let live = classify_opp_archetype(&db, klass, &played)
            .into_record()
            .expect("结算判定");
        let back = backfill_opp_archetype(&db, &rec).expect("回填");
        assert_eq!(live.id, back.id);
        assert_eq!(live.confidence, back.confidence);
        assert_eq!(live.ambiguous, back.ambiguous);
    }
}
