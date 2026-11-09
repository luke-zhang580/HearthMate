//! 战绩命令的回包：分页、单局详情、存档汇总、清空战绩与对局回放。

use super::*;

ipc_contract! {
    /// 战绩列表的轻量行。持久化记录、备注正文与回放数组只在展开时按键读取。
    pub struct MatchPageRow {
        pub record_key: String,
        pub ts: i64,
        pub result: String,
        pub turns: i64,
        pub duration_sec: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub game_type: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_class: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_class: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_place: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_hero_name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_hero_base_id: Option<String>,
        /// 归档行只读；活动集不下发。
        #[serde(skip_serializing_if = "Option::is_none")]
        pub archived: Option<bool>,
        pub has_note: bool,
    }
}

ipc_contract! {
    /// `get-match-page`：首页、向前分页或有界增量。`reset` 时完全替换旧列表。
    pub struct MatchPageReply {
        /// 当前范围内命中筛选的总条数
        pub total: i64,
        pub records: Vec<MatchPageRow>,
        /// 与本次查询同一存储快照的内容版本。
        pub revision: u64,
        pub reset: bool,
        /// 增量先删除这些键，再按 `(ts, recordKey)` 插入 records；同键可同时出现在两处。
        pub removed_keys: Vec<String>,
        /// 归档局数；**只在不含归档时出现**——「加载更早」据此判断后面还有没有东西可翻
        #[serde(skip_serializing_if = "Option::is_none")]
        pub archived: Option<i64>,
    }
}

/// `get-match-page` 入参缺 `limit`（或不是有限数）时的单页条数。
pub const MATCH_PAGE_DEFAULT_LIMIT: i64 = 500;
/// `get-match-page` 的单页条数上限：宿主入参校验与存储分页按同一个数夹紧。
pub const MATCH_PAGE_MAX_LIMIT: i64 = 1000;

ipc_contract! {
    /// `get-match-detail`：按稳定键读取活动集或归档明细，未知持久化字段不向渲染层透传。
    pub struct MatchDetailReply {
        pub record_key: String,
        pub revision: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck_name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub format_type: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub coin_play: Option<CoinPlay>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub note: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub mulligan_view: Option<MatchMulliganViewVM>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub timeline: Option<Vec<MatchTimelinePlay>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_played: Option<Vec<MatchPlayedCard>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_played: Option<Vec<MatchPlayedCard>>,
        pub has_replay_source: bool,
    }
}

ipc_contract! {
    /// `get-archive-summary` 的返回：战绩页「归档概览」。
    ///
    /// 数据只来自归档按月聚合索引（`matches.archive.index.json`，size 即指纹，不重读整份归档）。
    /// 字段只增不减：`total` / `months` 是既有形状，后四个由这两项派生。索引不记战棋局的月份，
    /// 所以月份范围只覆盖非战棋局，只有战棋归档时缺省。
    pub struct ArchiveSummaryReply {
        /// 全部归档局数（含战棋；与「含归档」范围同口径按键去重）
        pub total: i64,
        /// 按月胜负，键 `YYYY-MM` 升序：只算非战棋局（战棋按名次统计、不计胜负）
        pub months: IndexMap<String, MatchSummaryBucket>,
        /// 非战棋归档局数（`months` 各桶 `total` 之和）
        pub non_bg_total: i64,
        /// 战棋归档局数（`total − nonBgTotal`，单人与 Duo 合计）
        pub bg_total: i64,
        /// `months` 里最早的月份；没有非战棋归档时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub first_month: Option<String>,
        /// `months` 里最晚的月份；没有非战棋归档时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub last_month: Option<String>,
        /// 非战棋归档的总胜率 0–100（平局不进分母）；没有分出胜负的局时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub rate: Option<i64>,
        /// 非战棋归档的胜负平合计（`months` 各桶之和；胜率格的悬停说明用）；`get-archive-summary` 恒给
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub non_bg_wl: Option<MatchSummaryBucket>,
        /// 按月横条（新 → 旧，同战绩表；胜率 / 色阶已算好）；`get-archive-summary` 恒给
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub month_rows: Option<Vec<WlBarRowVM>>,
    }
}

ipc_contract! {
    /// `clear-matches` 的回包：hm-data `ClearMatchesResult` 的线上形状（键序同它，路径转成字符串）。
    /// 失败时 `error` 为 `backup` / `write` / `flush`，并带上已执行的步骤与备份路径；越权是不带 `cleared` 的
    /// `{ ok: false, error: "forbidden" }`，走 [`IpcReply::Failed`]。
    pub struct ClearMatchesReply {
        pub ok: bool,
        /// 清掉的条数（失败恒 0）
        pub cleared: i64,
        /// 失败原因：`backup` / `write` / `flush`；成功时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub error: Option<String>,
        /// 主备份路径
        #[serde(skip_serializing_if = "Option::is_none")]
        pub backup_path: Option<String>,
        /// 全部备份路径（主备份在前，去重保序）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub backups: Option<Vec<String>>,
        /// store 事务走到的步骤
        #[serde(skip_serializing_if = "Option::is_none")]
        pub steps: Option<Vec<String>>,
        /// 失败细节
        #[serde(skip_serializing_if = "Option::is_none")]
        pub detail: Option<String>,
        /// 清除前自动写的标准备份包：toast 的「撤销」恢复它
        #[serde(skip_serializing_if = "Option::is_none")]
        pub undo_backup: Option<String>,
    }
}

/// `get-match-replay` 成功：`{ ok: true, error: null, replay }`。失败走 [`IpcReply::Failed`]：
/// `notFound`（旧记录 / 没存下 / 已淘汰）、`corrupt`（片段损坏）、`io`、`forbidden`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchReplayReply {
    /// 恒 `true`
    pub ok: bool,
    /// 恒 `null`（恒写出：渲染层按键存在判定）
    pub error: Option<String>,
    pub replay: crate::types::MatchReplayVM,
}

impl MatchReplayReply {
    /// `{ ok: true, error: null, replay }`
    #[must_use]
    pub fn of(replay: crate::types::MatchReplayVM) -> Self {
        Self {
            ok: true,
            error: None,
            replay,
        }
    }
}
