//! 战绩与统计：对局记录与时间线、对手原型、汇总与分面、战棋汇总、分桶条与分享图投影、逐局序列与图表数值。

use super::*;

/* ═════════════════════════ 战绩 / 统计 / 卡组库 / 竞技场 ═════════════════════════ */

contract! {
    /// 对局中打出的牌（写入战绩时已解析好 name）。
    pub struct MatchPlayedCard {
        pub card_id: String,
        pub name: String,
        pub count: i64,
    }
}

/// `MatchTimelinePlay.side`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MatchSide {
    #[default]
    #[serde(rename = "me")]
    Me,
    #[serde(rename = "opp")]
    Opp,
}

contract! {
    /// 逐次打出（不是聚合计数）。旧记录可能缺失。
    pub struct MatchTimelinePlay {
        pub turn: i64,
        pub side: MatchSide,
        pub card_id: String,
        pub name: String,
    }
}

contract! {
    /// 一条战绩。
    pub struct MatchRecord {
        pub ts: i64,
        /// 日志会话目录 + CREATE_GAME 时间组成的稳定键，用于冷启动追赶幂等
        #[serde(skip_serializing_if = "Option::is_none")]
        pub source_key: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub game_type: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub format_type: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub scenario_id: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_class: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_class: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_name: Option<String>,
        pub result: String,
        pub turns: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck_name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub deck_code: Option<String>,
        pub duration_sec: i64,
        /// 我方本局打出的牌；旧记录可能缺失
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_played: Option<Vec<MatchPlayedCard>>,
        /// 对手本局打出的牌；旧记录可能缺失
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_played: Option<Vec<MatchPlayedCard>>,
        /// 构筑对局逐次打出；缺省=旧记录未采集，空数组=已采集但无打出
        #[serde(skip_serializing_if = "Option::is_none")]
        pub timeline: Option<Vec<MatchTimelinePlay>>,
        /// 用户笔记（文字版战斗回顾）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub note: Option<String>,
        /// 战棋：我方最终名次（1–8）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_place: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_hero_card_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_hero_name: Option<String>,
        /// 战棋：终局时内存侧车读到的 MMR；缺省表示未读到
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_rating: Option<i64>,
        /// 战棋：终局时上次战斗双方阵容（喂模拟器）；旧记录缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_last_combat: Option<MatchBgCombat>,
        /// 构筑：终局时内存侧车读到的段位；缺省表示未读到
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rank: Option<RankMedal>,
        /// 开局先后手；旧记录或缺证据时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub coin_play: Option<CoinPlay>,
        /// 对手原型：结算时按本地原型库判定写入；旧战绩升级后一次性重判（带 `backfilled`）。
        /// 旧记录、非构筑 PvP、证据不足或并列时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opp_archetype: Option<MatchOppArchetype>,
        /// 我方调度记录（起手 / 换掉 / 调度后 / 后手）；构筑对局才有，
        /// 旧记录与战棋缺省（旧战绩照读）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub mulligan: Option<MatchMulligan>,
        /// 战棋饰品 / 黑暗赠礼的选择记录（本机统计的来源）；非战棋局与没认出选择的局缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_offer_picks: Option<Vec<MatchBgOfferPick>>,
        /// 我方英雄的卡牌 id（日志里的英雄身份，可能是皮肤）：卡库暂缺这张英雄时 `myClass` 留空，
        /// 卡库更新后据它补上职业。战棋局与没认出英雄时缺省。
        /// 两个英雄字段须紧跟 `bgOfferPicks`：落盘记录里它们就在这个位置，读入再写出才逐字节不变
        #[serde(skip_serializing_if = "Option::is_none")]
        pub my_hero: Option<String>,
        /// 对手英雄的卡牌 id（同上，补 `oppClass`）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub opp_hero: Option<String>,
    }
}

contract! {
    /// 胜负桶。
    pub struct MatchSummaryBucket {
        pub w: i64,
        pub l: i64,
        pub tied: i64,
        pub total: i64,
    }
}

contract! {
    /// 筛选面（`MatchSummary.facets`）。
    pub struct MatchSummaryFacets {
        pub game_types: Vec<String>,
        pub my_classes: Vec<String>,
        pub format_types: Vec<String>,
        pub months: Vec<String>,
        pub opp_classes: Vec<String>,
    }
}

contract! {
    /// 战棋英雄统计（`MatchSummary.bg.heroes` 的值形状）。
    pub struct MatchSummaryBgHero {
        pub name: String,
        pub games: i64,
        pub place_n: i64,
        pub place_sum: i64,
        pub top4: i64,
        pub top1: i64,
        /// 前二的场次（只在 Duo 桶的英雄里填，Duo 以前二为胜）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub top2: Option<i64>,
    }
}

contract! {
    /// 战棋汇总（`MatchSummary.bg`）。
    pub struct MatchSummaryBg {
        pub games: i64,
        pub place_n: i64,
        pub place_sum: i64,
        pub top4: i64,
        pub top1: i64,
        /// 名次墙（索引 0..7 = 第 1..8 名的场次；Duo 桶 4 档），服务端全量口径
        pub places: Vec<i64>,
        pub heroes: IndexMap<String, MatchSummaryBgHero>,
        /// 前二的场次（只在 Duo 桶里填，Duo 以前二为胜）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub top2: Option<i64>,
    }
}

/// `MatchSummary.scope`：统计范围。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MatchSummaryScope {
    /// 仅活动集
    #[default]
    #[serde(rename = "active")]
    Active,
    /// 含已归档历史
    #[serde(rename = "all")]
    All,
}

/* ───────────── 分桶条与分享图的展示投影（宿主从摘要派生） ───────────── */

contract! {
    /// 战棋名次指标：单人桶有名次时取单人，
    /// 否则取 Duo 桶。
    pub struct BgPlaceHeadlineVM {
        /// 场均名次
        pub avg: f64,
        /// 单人前四率 / Duo 前二率，0–100 整数
        pub rate: i64,
        /// 有名次的局数
        pub n: i64,
        pub duo: bool,
        /// `avg` 的色档（指标卡④ 的形状通道）
        pub avg_tone: PlaceTone,
    }
}

contract! {
    /// 分享图下半幅（只有战棋局时）的一行英雄。
    pub struct MatchShareBgHeroVM {
        pub name: String,
        pub games: i64,
        /// 场均名次
        pub avg: f64,
        /// 前四率（Duo 前二率），0–100 整数
        pub rate: i64,
        /// 过半（≥50）画绿条，否则红条（分享图这一栏不设中档）
        pub good: bool,
    }
}

contract! {
    /// 分享图要画的数字，由宿主
    /// 从同一份摘要派生；渲染层只管绘制、日期格式与取词。
    pub struct MatchShareCardVM {
        /// 非战棋胜率 0–100（平局不进分母，无胜负记 0）
        pub rate: i64,
        /// 战棋局数（单人 + Duo）
        pub bg_games: i64,
        /// 只有战棋局（非战棋 0 局且战棋有局）：两块大数写「—」，下半幅换成战棋内容
        pub bg_only: bool,
        /// 战棋名次指标；单人、Duo 都没有名次时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_head: Option<BgPlaceHeadlineVM>,
        /// 分职业前 5（按局数降序，同局数保持摘要顺序）
        pub classes: Vec<WlBarRowVM>,
        /// 最近 8 个月（月份升序）
        pub months: Vec<WlBarRowVM>,
        /// 只有战棋局时：英雄按局数前 5（只算有名次的英雄，桶随 `bgHead.duo` 取 Duo 或单人）；否则为空
        pub bg_heroes: Vec<MatchShareBgHeroVM>,
        /// 只有战棋局时：名次墙（单人 8 档 / Duo 4 档，缺档补 0）；否则为空
        pub bg_places: Vec<i64>,
        /// 名次墙的胜线（单人前四 = 4 / Duo 前二 = 2）：名次大于它的柱子画红
        pub bg_win_cut: i64,
        /// `rate` 的色阶（战绩页指标卡① 胜率大数的形状 / 颜色通道）
        pub rate_tone: WrTone,
    }
}

/* ───────────── 战绩页的逐局序列与图表数值（宿主从摘要同一份筛选范围派生） ───────────── */

contract! {
    /// 段位折线上的一个点。
    pub struct MatchRankPointVM {
        pub ts: i64,
        /// 折线分：非传说 = StarLevel 1–50，传说 = 20051 − 名次（恒高于任何非传说）
        pub score: i64,
        /// 数据表与提示使用可读段位；不向用户暴露折线内部的排序分。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub label: Option<RankLabelVM>,
    }
}

contract! {
    /// 段位折线（打分与标注按 StarLevel 口径）：只取天梯（`GT_RANKED`）的标准 / 狂野局与缺赛制的旧记录，只画一个赛制
    /// ——最近一局所在赛制不足 2 点时改画「自己最近一局」最晚、且点数够的那个。
    /// 输入是摘要的全部筛选范围（不再只看渲染层已加载的页）。
    pub struct MatchRankSeriesVM {
        /// 画的赛制（`FT_STANDARD` / `FT_WILD`；缺赛制的旧记录为空串）
        pub format: String,
        /// 最近一局有段位的天梯局所在赛制；与 `format` 不同即改画（说明行用 `matches.rankTrendFallback`）
        pub latest_format: String,
        /// 其余赛制的点数（> 0 时写说明行：`matches.rankTrendOtherFormats` / `matches.rankTrendFallback`）
        pub other_formats: i64,
        /// 本赛制超出点数上限（2000）而没下发的更早点数；0 = 全部下发
        pub omitted: i64,
        /// 按时间升序；少于 2 个点时不画（整块收起）
        pub points: Vec<MatchRankPointVM>,
        /// 末点的段位标注；没有点时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub last: Option<RankLabelVM>,
    }
}

contract! {
    /// MMR 曲线上的一个点（一局结算时侧车读到的分）。
    pub struct MatchRatingPointVM {
        pub ts: i64,
        pub rating: i64,
    }
}

contract! {
    /// 一条 MMR 曲线的首末 / 区间变化 / 最低最高。
    pub struct MatchRatingStatsVM {
        pub first: i64,
        pub last: i64,
        /// `last − first`（界面写带符号整数：+86 / -50 / 0）
        pub delta: i64,
        pub min: i64,
        pub max: i64,
    }
}

contract! {
    /// 一条战棋 MMR 曲线。
    pub struct MatchRatingCurveVM {
        /// 超出点数上限（2000）而没下发的更早点数；0 = 全部下发
        pub omitted: i64,
        /// 按时间升序；少于 2 个点时不画
        pub points: Vec<MatchRatingPointVM>,
        /// 按下发的点算；没有点时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub stats: Option<MatchRatingStatsVM>,
    }
}

contract! {
    /// 战棋 MMR 曲线：单人 / Duo 是两套分，
    /// 各一条；没读到分（缺省 / ≤ 0）的局跳过。
    pub struct MatchBgRatingSeriesVM {
        pub solo: MatchRatingCurveVM,
        pub duo: MatchRatingCurveVM,
    }
}

contract! {
    /// 月度趋势图的一条纵轴刻度。
    pub struct TrendTickVM {
        /// 距柱图顶的比例：0 = 顶（`max`）、1 = 底（0）
        pub frac: f64,
        /// 刻度值（场次）
        pub value: i64,
    }
}

contract! {
    /// 月度趋势图的一根柱：柱高 = 场次，柱内按负 / 平 / 胜分段。
    pub struct MatchMonthBarVM {
        /// `YYYY-MM`
        pub ym: String,
        pub w: i64,
        pub l: i64,
        pub tied: i64,
        pub total: i64,
        /// 胜率百分数 0–100（平局不进分母，无胜负记 0）
        pub rate: i64,
        /// 柱高占纵轴的百分数：`max(6, round(total / max × 100))`
        pub height_pct: i64,
        /// 与上一根柱不同年（跨年首月）：标签补「'YY」
        pub year_mark: bool,
    }
}

contract! {
    /// 月度趋势图：只算非战棋局（摘要 `months` 同口径）。
    pub struct MatchMonthTrendVM {
        /// 纵轴上限 = 最多那个月的场次（至少 1）；没有月份时为 0
        pub max: i64,
        /// 纵轴刻度（顶 → 底）；没有月份时为空
        pub ticks: Vec<TrendTickVM>,
        /// 按月份升序；为空时写「暂无统计数据」
        pub bars: Vec<MatchMonthBarVM>,
    }
}

contract! {
    /// 只有战棋局时顶部的战棋四格：
    /// 单人桶有局时看单人（前四率），否则看 Duo 桶（前二率）。**选桶按「有局」**，与分享图 / 指标卡④ 的
    /// `bgPlaceHeadline`（按「有名次」）不完全相同。
    pub struct MatchBgOnlyMetricsVM {
        /// 看的是 Duo 桶（标签随之换成 Duo 局数 / 前二率）
        pub duo: bool,
        /// 局数
        pub games: i64,
        /// 看单人桶时另有的 Duo 局数（局数副行注明）；看 Duo 桶时为 0
        pub duo_extra: i64,
        /// 有名次的局数
        pub place_n: i64,
        /// 场均名次；没有名次时缺省（写「—」）
        #[serde(skip_serializing_if = "Option::is_none")]
        pub avg: Option<f64>,
        /// 前四率（Duo 前二率），0–100 整数；没有名次时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub rate: Option<i64>,
        /// 最佳名次（名次墙第一个非零档；没有名次墙时有第一名记 1）；判不出时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub best: Option<i64>,
        /// `avg` 的色档；`avg` 缺省时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub avg_tone: Option<PlaceTone>,
    }
}

contract! {
    /// 战绩汇总（`get-match-summary` IPC）。
    ///
    /// `MatchSummaryBucket` 的字段在此平铺。
    pub struct MatchSummary {
        // ── MatchSummaryBucket ──
        // w / l / tied / total 与 months / byCoin / byDuration / byClass / vsClass / streak
        // 只统计非战棋局（战棋前四不算胜）；战棋只进 bg / bgDuo。全部局数 = total + bg.games + bgDuo.games。
        pub w: i64,
        pub l: i64,
        pub tied: i64,
        pub total: i64,
        // ── 自有字段 ──
        pub by_class: IndexMap<String, MatchSummaryBucket>,
        pub vs_class: IndexMap<String, MatchSummaryBucket>,
        pub months: IndexMap<String, MatchSummaryBucket>,
        /// 先后手（只计写入了 coinPlay 的记录）
        pub by_coin: IndexMap<String, MatchSummaryBucket>,
        /// 时长桶 short / mid / long
        pub by_duration: IndexMap<String, MatchSummaryBucket>,
        // 按卡组的战绩通过 `get-deck-stats` 查询，并在该路径按同牌表聚合。
        pub facets: MatchSummaryFacets,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub first_ts: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub last_ts: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub streak: Option<StreakVM>,
        /// 战棋单人局（不含 Duo）
        pub bg: MatchSummaryBg,
        /// 战棋 Duo 局：4 队、名次 1–4、以前二为胜；`places` 长 4，`top4` 即全部有名次的局，
        /// 胜场看 `top2`。没有 Duo 局时缺省
        #[serde(skip_serializing_if = "Option::is_none")]
        pub bg_duo: Option<MatchSummaryBg>,
        /// 统计范围
        pub scope: MatchSummaryScope,
        /// 留牌统计（卡组 × 对阵职业）；筛选范围内没有带调度记录的对局时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub mulligan: Option<MulliganSummary>,
        /// 分享图要画的数字：`get-match-summary` 回包由宿主从本摘要派生附上；
        /// 存储层的摘要本体（与金标）不带
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub share_card: Option<MatchShareCardVM>,
        /// 段位折线：`get-match-summary` 回包由宿主按本摘要的筛选范围派生附上（恒给）；
        /// 存储层的摘要本体（与金标）不带，下同
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub rank_series: Option<MatchRankSeriesVM>,
        /// 战棋 MMR 曲线（恒给）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub bg_rating_series: Option<MatchBgRatingSeriesVM>,
        /// 月度趋势图的柱与刻度（恒给；由 `months` 派生）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub month_trend: Option<MatchMonthTrendVM>,
        /// 筛选下拉的选项（恒给）：`facets` 全集并上本次查询的选中值（不在全集里时补进去再排序，
        /// 免得下拉把当前选中值清掉）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub filter_options: Option<MatchSummaryFacets>,
        /// 只有战棋局时顶部的战棋四格：非战棋 0 局且所选战棋桶有局时给，否则缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub bg_only_metrics: Option<MatchBgOnlyMetricsVM>,
        /// 「分桶统计」四宫格的展示行（恒给）：分职业 / 对阵职业 / 先后手 / 时长，行序、胜率、色阶由宿主从
        /// `byClass` / `vsClass` / `byCoin` / `byDuration` 派生
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub bar_rows: Option<MatchBarRowsVM>,
        /// 战棋统计卡的总览 / 名次墙 / 英雄表（恒给）：场均与百分比由宿主从 `bg` / `bgDuo` 派生；
        /// 两桶都缺省时整卡收起
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub bg_stats: Option<MatchBgStatsVM>,
    }
}

/* ═════════════════════════ 对手原型 ═════════════════════════ */

contract! {
    /// 对局记录里的对手原型（`MatchRecord.oppArchetype`）。
    ///
    /// 只存稳定的原型库条目 id：显示名在读取时按当前原型库与界面语言解析（库里已没有这个 id
    /// 就显示 id 本身）。判定口径见 `hm_data::archetypes::classify`（结算与升级后的一次性重判共用）。
    pub struct MatchOppArchetype {
        /// 本地原型库条目 id（如 `druid-attack-2609`）
        pub id: String,
        /// 云端（Firestone）原型 id；原型库条目没标时缺省
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub cloud_id: Option<i64>,
        /// 升级后按现行口径一次性重判得出的（不是结算当时判定的）
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub backfilled: Option<bool>,
    }
}
