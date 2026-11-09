//! 竞技场命令的回包：轮次行与参考榜条目、战绩色调、切换竞技场模式的结果。

use super::*;

/* ───────────── 竞技场轮次行（`get-arena-runs` 的元素） ───────────── */

/// 竞技场选牌参考条目（`wr` 已是 0–100；原 `hm_data::cloud::parse::ArenaRefCard`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaRefCard {
    pub card_id: String,
    pub name: String,
    pub cost: f64,
    pub klass: String,
    pub wr: f64,
    /// `wr` 的色阶（参考榜的胜率胶囊）
    pub wr_tone: crate::types::WrTone,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pick_rate: Option<f64>,
    /// `wr` 来自 `deckWr` 还是 `drawnWr`（deck 优先）：`deck` / `drawn`。
    pub wr_kind: String,
    /// 当前 `wr` 对应的真实样本数。
    pub n: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deck_n: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drawn_n: Option<f64>,
    pub offered_n: f64,
    /// 排序使用的 95% Wilson 下界（0–100）。
    pub wr_lower_bound: f64,
}

/// `get-arena-runs` 行上的一条备牌区：[`crate::types::ArenaSideboardEntry`] 补上宿主查到的
/// 卡名 / 费用 / 主人名，只列主人仍在这一轮牌表里的条目（`hm-data` 的 `ArenaViewBuilder`）。
/// 「组卡时并入牌库」类已按份数并进同一行的 `picks`，渲染层对它只写一行出处说明、不再重复列卡。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaRunSideboardRow {
    pub owner_card_id: String,
    /// 主人卡名（卡库查不到时是主人卡 id）
    pub owner_name: String,
    pub card_id: String,
    /// 卡名（卡库查不到时是卡 id）
    pub name: String,
    pub cost: i64,
    pub count: i64,
    /// 「组卡时并入牌库」类（指挥官贝阿特丽克丝）每张并入的份数（已按份数并进本行 `picks`，只供写出处说明）；其余类型缺省
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merge_copies: Option<i64>,
}

/// `get-arena-runs` 的一行：持久化的 [`crate::types::ArenaRun`] 各键，`picks` 换成逐抓评分，再挂上
/// 数据服务算的胜负、赛制、评分、统计口径与参考榜（`hm-data` 的 `ArenaViewBuilder`）；
/// 进行中且内存读到三选一时另挂 `offer`（`get-arena-runs` 命令体）。
///
/// 从领域输入直接构造本类型，宿主缓存、赛季过滤与 IPC 均使用类型化行；字段漂移由编译器检查。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArenaRunRow {
    pub id: String,
    /// Arena.log 派生的稳定键（宿主自用：轮次绑定；渲染层不读）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_key: Option<String>,
    /// 同一轮的其他稳定 ID（宿主自用）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_key_aliases: Option<Vec<String>>,
    pub start_ts: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hero_card_id: Option<String>,
    /// 英雄卡名（卡库里查得到时）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hero_name: Option<String>,
    /// 逐抓评分（第 i 张只看见前 i-1 张；有权威牌集时按它展示，「组卡时并入牌库」类备牌区按份数并入）
    pub picks: Vec<crate::types::ArenaOfferCard>,
    /// 权威牌集快照（并入前的主牌区）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deck: Option<Vec<crate::types::ArenaDeckEntry>>,
    /// 地下竞技场重抽进行中
    #[serde(skip_serializing_if = "Option::is_none")]
    pub redrafting: Option<bool>,
    /// 本轮发生过重抽（宿主自用）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub redrafted: Option<bool>,
    /// 本轮用过的开局卡组码（宿主自用：归轮）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deck_codes: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<crate::types::ArenaMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done: Option<bool>,
    pub wins: i64,
    pub losses: i64,
    /// 赛制：轮次模式 → 对局 gameType → 战绩推断
    pub format: crate::types::ArenaMode,
    /// 本地三选一投影套分均值；无评分缺省
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    /// 实际使用的云统计模式；缺失表示没有可用统计表
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stats_mode: Option<crate::types::ArenaStatsMode>,
    /// 实际使用的统计表：`global` 全职业表或职业分表
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stats_context: Option<crate::types::ArenaStatContext>,
    /// 进行中轮次的云端高胜率参考（职业 + 中立，按 wr 降序最多 30）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ref_cards: Option<Vec<ArenaRefCard>>,
    /// 开局码里的备牌区（[`ArenaRunSideboardRow`]）；没有时缺省
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sideboards: Option<Vec<ArenaRunSideboardRow>>,
    /// 当前三选一评分（仅进行中且内存读到候选）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offer: Option<crate::types::ArenaOfferVM>,
    // ── 竞技场页的展示派生，由宿主计算后随行下发 ──
    /// W-L 胶囊判色：普通满 5 胜 / 地下 ≥7 胜为 `ok`，已结束且普通 ≤1 胜 / 地下 ≤3 胜为 `err`，
    /// 其余不上色（缺省）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tone: Option<ArenaRecordTone>,
    /// 已选牌法力曲线：8 档（0–6 各一档、7+ 一档），按本行 `picks` 的费用分桶
    pub curve: Vec<i64>,
    /// 标题「选牌 N 张」/「已选 N 张」的张数 = 牌表行数 = `picks` 张数（有权威牌集时含按份数并入的备牌区复制）
    pub display_count: i64,
    /// 参考副标题的职业：`refCards` 里第一张非中立牌的职业；全中立或没有参考榜时缺省
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ref_klass: Option<String>,
    /// 在「高胜场次」列表里的名次（0 起；胜场降序、同胜场套分降序、再同按本列表顺序）；
    /// 门槛与赛季摘要 `highWins` 相同（普通满 5 胜 / 地下 10 胜以上），未入选时缺省
    #[serde(skip_serializing_if = "Option::is_none")]
    pub high_win_rank: Option<i64>,
}

/// 竞技场轮次 W-L 胶囊的判色（[`ArenaRunRow::tone`]）：线上字面量即渲染层 `.pill` 的类名。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArenaRecordTone {
    /// 好成绩（普通满 5 胜 / 地下 ≥7 胜回本）
    #[serde(rename = "ok")]
    Good,
    /// 已结束的差成绩（普通 ≤1 胜 / 地下 ≤3 胜）
    #[serde(rename = "err")]
    Bad,
}

/// `set-arena-mode` 的回包（**裸字符串**三态）：`ok` 已写入 / `unchanged` 轮次在但值没变 / `notFound`
/// 轮次不存在（渲染层据此回滚下拉）。越权是 `{ ok: false, error: "forbidden" }` 信封，走 [`IpcReply::Failed`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArenaModeSetResult {
    /// 已写入（宿主已抬版本号并广播）。
    #[serde(rename = "ok")]
    Ok,
    /// 轮次在，但模式本来就是这个。
    #[serde(rename = "unchanged")]
    Unchanged,
    /// 没有这一轮（或入参非法）。
    #[serde(rename = "notFound")]
    NotFound,
}
