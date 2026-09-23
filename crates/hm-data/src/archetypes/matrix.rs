//! 「对手原型 × 我的卡组」对阵矩阵（WP-4A / PR-02）的纯函数。
//!
//! 输入是战绩页当前范围里**已命中筛选**的记录（`MatchStore::archetype_matrix` 负责范围、筛选与
//! 卡组码 → 牌表指纹），这里只做分桶：
//!
//! - 只收构筑 PvP（天梯 / 休闲 / 好友，[`is_archetype_eligible`]）；
//! - 行 = 记录里的 `oppArchetype.id`，没有的记作「未识别」行（`id` 为空串，总在最后）；
//! - 列 = 我的卡组（同牌表合并），按场次取前 [`MATRIX_MAX_DECKS`] 套，其余并成一列「其他」；
//! - 每格是胜 / 负 / 平桶；另外数出每行里有几局是离线回填、几局判定存疑。
//!
//! 行名在这里按当前原型库解析（战绩里只存 id）；库里已经没有的 id 原样显示。

use hm_core::game_type::is_archetype_eligible;
use hm_core::types::{MatchRecord, MatchSummaryBucket};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use super::db::{ArchetypeLabel, ArchetypeOrigin};
use crate::matches::archive::add_summary_result;

/// 最多几列具名卡组（其余并入「其他」）。
pub const MATRIX_MAX_DECKS: usize = 8;
/// 「其他卡组」列的键。
pub const OTHER_DECKS_KEY: &str = "*";

/// 对阵矩阵（`get-archetype-matrix` IPC 的返回，裸对象）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchetypeMatrix {
    /// 列：我的卡组。
    pub decks: Vec<ArchetypeMatrixDeck>,
    /// 行：对手原型（按场次降序，「未识别」在最后）。
    pub rows: Vec<ArchetypeMatrixRow>,
    /// 进入统计的构筑 PvP 对局数。
    pub total: i64,
    /// 其中判出了原型的。
    pub identified: i64,
    /// 其中原型来自离线回填的。
    pub backfilled: i64,
    /// 统计范围：`active` / `all`（含归档）。
    pub scope: String,
    /// 当前原型库（界面写明来源与补丁号）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library: Option<ArchetypeLibraryInfo>,
}

/// 当前生效的原型库。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchetypeLibraryInfo {
    pub origin: ArchetypeOrigin,
    /// 原型条目数。
    pub count: i64,
    /// 标注的补丁号（如 `36.6`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<String>,
}

/// 矩阵的一列（一套卡组，同牌表的多个卡组码已合并）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchetypeMatrixDeck {
    /// 牌表指纹（解不出时是卡组码原文；没有卡组码时是 `name:<卡组名>`；都没有为空串）。
    pub key: String,
    /// 最近一局用的卡组名。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// 我方职业（最近一局）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub klass: Option<String>,
    /// 这套卡组在范围内的场次。
    pub games: i64,
    /// 「其他卡组」合并列。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other: Option<bool>,
}

/// 矩阵的一行（一个对手原型；`id` 为空串 = 未识别）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchetypeMatrixRow {
    pub id: String,
    /// 当前原型库里的名字；库里没有这个 id 时就是 id；未识别行为空串（界面给文案）。
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub klass: Option<String>,
    /// 这一行合计。
    pub total: MatchSummaryBucket,
    /// 与 `decks` 逐列对齐。
    pub cells: Vec<MatchSummaryBucket>,
    /// 其中离线回填的局数。
    pub backfilled: i64,
    /// 其中判定存疑的局数。
    pub ambiguous: i64,
}

/// 一条输入：记录 + 调用方算好的卡组键（牌表指纹）。
#[derive(Debug, Clone, Copy)]
pub struct MatrixInput<'a> {
    pub record: &'a MatchRecord,
    pub deck_key: &'a str,
}

#[derive(Default)]
struct DeckAcc {
    games: i64,
    last_ts: i64,
    name: Option<String>,
    klass: Option<String>,
}

#[derive(Default)]
struct RowAcc {
    total: MatchSummaryBucket,
    cells: Vec<MatchSummaryBucket>,
    backfilled: i64,
    ambiguous: i64,
    /// 没有库标签时用记录里最近一局的对手职业兜底。
    last_ts: i64,
    opp_class: Option<String>,
}

/// 列：按场次取前 `max_decks` 套，其余并成「其他」；返回（列，卡组键 → 列下标，「其他」列下标）。
fn deck_columns<'a>(
    eligible: &[&MatrixInput<'a>],
    max_decks: usize,
) -> (
    Vec<ArchetypeMatrixDeck>,
    IndexMap<&'a str, usize>,
    Option<usize>,
) {
    let mut decks: IndexMap<&'a str, DeckAcc> = IndexMap::new();
    for i in eligible {
        let acc = decks.entry(i.deck_key).or_default();
        acc.games += 1;
        if i.record.ts < acc.last_ts {
            continue;
        }
        acc.last_ts = i.record.ts;
        if let Some(name) = i.record.deck_name.as_deref().filter(|s| !s.is_empty()) {
            acc.name = Some(name.to_string());
        }
        if let Some(k) = i.record.my_class.as_deref().filter(|s| !s.is_empty()) {
            acc.klass = Some(k.to_string());
        }
    }
    let mut order: Vec<(&'a str, DeckAcc)> = decks.into_iter().collect();
    order.sort_by(|a, b| {
        b.1.games
            .cmp(&a.1.games)
            .then(b.1.last_ts.cmp(&a.1.last_ts))
            .then_with(|| a.0.cmp(b.0))
    });
    let mut columns: Vec<ArchetypeMatrixDeck> = Vec::new();
    let mut column_of: IndexMap<&'a str, usize> = IndexMap::new();
    let mut other_games = 0i64;
    for (idx, (key, acc)) in order.into_iter().enumerate() {
        if idx >= max_decks {
            other_games += acc.games;
            continue;
        }
        column_of.insert(key, columns.len());
        columns.push(ArchetypeMatrixDeck {
            key: key.to_string(),
            name: acc.name,
            klass: acc.klass,
            games: acc.games,
            other: None,
        });
    }
    let mut other_col = None;
    if other_games > 0 {
        columns.push(ArchetypeMatrixDeck {
            key: OTHER_DECKS_KEY.to_string(),
            name: None,
            klass: None,
            games: other_games,
            other: Some(true),
        });
        other_col = Some(columns.len() - 1);
    }
    (columns, column_of, other_col)
}

/// 行累加一局。
fn add_to_row(row: &mut RowAcc, rec: &MatchRecord, col: Option<usize>) {
    add_summary_result(&mut row.total, &rec.result);
    if let Some(col) = col {
        add_summary_result(&mut row.cells[col], &rec.result);
    }
    if rec.ts >= row.last_ts {
        row.last_ts = rec.ts;
        if let Some(k) = rec.opp_class.as_deref().filter(|s| !s.is_empty()) {
            row.opp_class = Some(k.to_string());
        }
    }
}

/// 分桶（见模块头）。`label_of` 按原型 id 取当前库里的名字 / 职业。
pub fn build_archetype_matrix(
    inputs: &[MatrixInput<'_>],
    label_of: &dyn Fn(&str) -> Option<ArchetypeLabel>,
    max_decks: usize,
) -> ArchetypeMatrix {
    let eligible: Vec<&MatrixInput<'_>> = inputs
        .iter()
        .filter(|i| is_archetype_eligible(i.record.game_type.as_deref()))
        .collect();
    let (columns, column_of, other_col) = deck_columns(&eligible, max_decks);
    let n_cols = columns.len();

    // 行：按原型 id 分桶
    let mut rows: IndexMap<&str, RowAcc> = IndexMap::new();
    let mut identified = 0i64;
    let mut backfilled = 0i64;
    for i in &eligible {
        let rec = i.record;
        let arch = rec.opp_archetype.as_ref().filter(|a| !a.id.is_empty());
        let id = arch.map_or("", |a| a.id.as_str());
        let row = rows.entry(id).or_insert_with(|| RowAcc {
            cells: vec![MatchSummaryBucket::default(); n_cols],
            ..RowAcc::default()
        });
        add_to_row(row, rec, column_of.get(i.deck_key).copied().or(other_col));
        let Some(a) = arch else {
            continue;
        };
        identified += 1;
        if a.backfilled == Some(true) {
            row.backfilled += 1;
            backfilled += 1;
        }
        if a.ambiguous == Some(true) {
            row.ambiguous += 1;
        }
    }
    let mut out_rows: Vec<ArchetypeMatrixRow> = rows
        .into_iter()
        .map(|(id, acc)| {
            let label = if id.is_empty() { None } else { label_of(id) };
            let name = label
                .as_ref()
                .map_or_else(|| id.to_string(), |l| l.name.clone());
            ArchetypeMatrixRow {
                id: id.to_string(),
                name,
                klass: label.map(|l| l.klass).or(acc.opp_class),
                total: acc.total,
                cells: acc.cells,
                backfilled: acc.backfilled,
                ambiguous: acc.ambiguous,
            }
        })
        .collect();
    // 场次降序；同场次按 id 定序；未识别行总在最后
    out_rows.sort_by(|a, b| {
        a.id.is_empty()
            .cmp(&b.id.is_empty())
            .then(b.total.total.cmp(&a.total.total))
            .then_with(|| a.id.cmp(&b.id))
    });

    ArchetypeMatrix {
        decks: columns,
        rows: out_rows,
        total: eligible.len() as i64,
        identified,
        backfilled,
        scope: String::new(),
        library: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_core::types::MatchOppArchetype;

    fn rec(ts: i64, gt: &str, deck: &str, arch: Option<(&str, bool)>, result: &str) -> MatchRecord {
        MatchRecord {
            ts,
            result: result.into(),
            game_type: Some(gt.into()),
            deck_name: Some(deck.into()),
            my_class: Some("MAGE".into()),
            opp_class: Some("HUNTER".into()),
            opp_archetype: arch.map(|(id, back)| MatchOppArchetype {
                id: id.into(),
                backfilled: back.then_some(true),
                ..MatchOppArchetype::default()
            }),
            ..MatchRecord::default()
        }
    }

    fn label(id: &str) -> Option<ArchetypeLabel> {
        (id == "face").then(|| ArchetypeLabel {
            name: "快攻猎".into(),
            klass: "HUNTER".into(),
        })
    }

    fn build(recs: &[(MatchRecord, &str)], max_decks: usize) -> ArchetypeMatrix {
        let inputs: Vec<MatrixInput<'_>> = recs
            .iter()
            .map(|(r, k)| MatrixInput {
                record: r,
                deck_key: k,
            })
            .collect();
        build_archetype_matrix(&inputs, &label, max_decks)
    }

    #[test]
    fn buckets_archetype_by_deck_and_keeps_unknown_last() {
        let recs = vec![
            (
                rec(1, "GT_RANKED", "D1", Some(("face", false)), "WON"),
                "k1",
            ),
            (
                rec(2, "GT_RANKED", "D1", Some(("face", true)), "LOST"),
                "k1",
            ),
            (
                rec(3, "GT_CASUAL", "D2", Some(("face", false)), "WON"),
                "k2",
            ),
            (rec(4, "GT_RANKED", "D2", None, "WON"), "k2"),
            (
                rec(5, "GT_RANKED", "D1", Some(("gone", false)), "TIED"),
                "k1",
            ),
            // 不计：竞技场 / 战棋
            (rec(6, "GT_ARENA", "D1", Some(("face", false)), "WON"), "k1"),
            (rec(7, "GT_BATTLEGROUNDS", "D1", None, "WON"), "k1"),
        ];
        let m = build(&recs, MATRIX_MAX_DECKS);
        assert_eq!(m.total, 5);
        assert_eq!(m.identified, 4);
        assert_eq!(m.backfilled, 1);
        assert_eq!(
            m.decks.iter().map(|d| d.key.as_str()).collect::<Vec<_>>(),
            vec!["k1", "k2"],
            "场次降序"
        );
        assert_eq!(m.decks[0].name.as_deref(), Some("D1"));
        let ids: Vec<&str> = m.rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec!["face", "gone", ""], "未识别行在最后");
        let face = &m.rows[0];
        assert_eq!(face.name, "快攻猎");
        assert_eq!((face.total.w, face.total.l, face.total.total), (2, 1, 3));
        assert_eq!(
            (face.cells[0].w, face.cells[0].l),
            (1, 1),
            "D1 对快攻猎 1-1"
        );
        assert_eq!((face.cells[1].w, face.cells[1].l), (1, 0));
        assert_eq!(face.backfilled, 1);
        let gone = &m.rows[1];
        assert_eq!(gone.name, "gone", "库里没有的 id 原样显示");
        assert_eq!(
            gone.klass.as_deref(),
            Some("HUNTER"),
            "职业退回记录里的对手职业"
        );
        assert_eq!(gone.total.tied, 1);
        assert_eq!(m.rows[2].name, "");
        assert_eq!(m.rows[2].total.total, 1);
    }

    #[test]
    fn extra_decks_fold_into_other_column() {
        let recs = vec![
            (rec(1, "GT_RANKED", "A", Some(("face", false)), "WON"), "a"),
            (rec(2, "GT_RANKED", "A", Some(("face", false)), "WON"), "a"),
            (rec(3, "GT_RANKED", "B", Some(("face", false)), "LOST"), "b"),
            (rec(4, "GT_RANKED", "C", Some(("face", false)), "LOST"), "c"),
        ];
        let m = build(&recs, 1);
        assert_eq!(m.decks.len(), 2);
        assert_eq!(m.decks[0].key, "a");
        assert_eq!(m.decks[1].key, OTHER_DECKS_KEY);
        assert_eq!(m.decks[1].other, Some(true));
        assert_eq!(m.decks[1].games, 2);
        let face = &m.rows[0];
        assert_eq!(face.cells[0].w, 2);
        assert_eq!(face.cells[1].l, 2, "B、C 并入「其他」");
        assert_eq!(face.cells.len(), m.decks.len(), "每行格数与列数一致");
    }

    #[test]
    fn empty_input_gives_empty_matrix() {
        let m = build(&[], MATRIX_MAX_DECKS);
        assert_eq!(m.total, 0);
        assert!(m.rows.is_empty());
        assert!(m.decks.is_empty());
    }
}
