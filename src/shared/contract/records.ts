// 本文件由 ts-rs 从 Rust 契约类型生成（D-1），不要手改。
// 重新生成：HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract（生成物与提交内容不一致时该测试失败）。
// 持久化记录：战绩、战绩摘要、卡组库、竞技场三选一评分与轮次

import type { BgOfferKind } from './battlegrounds.js';
import type { CoinPlay, StreakVM } from './constructed.js';
import type { RankLabelVM, RankMedal } from './state.js';

export type MatchBgCombatMinion = { cost?: number, taunt?: boolean, divineShield?: boolean, poisonous?: boolean, venomous?: boolean, windfury?: boolean, reborn?: boolean, techLevel?: number, cleave?: boolean, megaWindfury?: boolean, enchantScriptNums?: Array<number>, enchantScriptNums2?: Array<number>, cardId: string, name?: string, atk: number, health: number, 
/**
 * 盘面导出 v2（B-10）：附加效果 cardId，pro 引擎 enchantments 来源
 */
enchantCardIds?: Array<string>, };

export type MatchBgCombat = { mine: Array<MatchBgCombatMinion>, opp: Array<MatchBgCombatMinion>, myHero?: string, oppHero?: string, myTier?: number, oppTier?: number, 
/**
 * 盘面导出 v2（B-10）：有效生命（生命 + 护甲）
 */
myHealth?: number, oppHealth?: number, anomaly?: string, availableRaces?: Array<string>, };

export type MatchPlayedCard = { cardId: string, name: string, count: number, };

export type MatchSide = "me" | "opp";

export type MatchTimelinePlay = { turn: number, side: MatchSide, cardId: string, name: string, };

export type MatchOppArchetype = { 
/**
 * 本地原型库条目 id（如 `druid-attack-2609`）
 */
id: string, 
/**
 * 云端（Firestone）原型 id；原型库条目没标时缺省
 */
cloudId?: number, 
/**
 * 判定置信度 0–1（3 位小数）
 */
confidence?: number, 
/**
 * 榜首与次名分差过小（判定存疑）
 */
ambiguous?: boolean, 
/**
 * 离线回填（不是结算当时判定的）
 */
backfilled?: boolean, };

export type MulliganAdvice = "keep" | "swap" | "mid";

export type MatchMulliganCard = { cardId: string, 
/**
 * 写入战绩时解析好的卡名（同 `MatchPlayedCard.name`）
 */
name: string, 
/**
 * 只在 `initial` 里填：调度时的云端建议；没有可信建议时缺省
 */
advice?: MulliganAdvice, };

export type MatchMulligan = { 
/**
 * 调度前的起手，按发牌顺序
 */
initial: Array<MatchMulliganCard>, 
/**
 * 换掉的牌（`initial` 的子序列）
 */
replaced: Array<MatchMulliganCard>, 
/**
 * 调度后的手牌：留下的起手 + 换入的牌
 */
final: Array<MatchMulliganCard>, 
/**
 * 后手（拿到幸运币）
 */
coin: boolean, };

export type MulliganDecisionVM = { cardId: string, name: string, 
/**
 * 留下（同名多张时前面的先记为换掉，换掉的张数与 `replaced` 一致）
 */
kept: boolean, 
/**
 * 调度时的云端建议；没有可信建议时缺省
 */
advice?: MulliganAdvice, 
/**
 * 与建议一致：建议留且留下 / 建议换且换掉；中性或无建议时缺省
 */
agree?: boolean, };

export type MatchMulliganViewVM = { 
/**
 * 起手逐张，按发牌顺序
 */
decisions: Array<MulliganDecisionVM>, 
/**
 * 换入的牌：调度后手牌减去留下的起手（多重集差，保序）
 */
drawn: Array<MatchMulliganCard>, 
/**
 * 与建议一致的张次
 */
adviceAgree: number, 
/**
 * 有「建议留 / 建议换」的张次（中性不计）；0 时不写这一句
 */
adviceN: number, };

export type MatchBgOfferPick = { kind: BgOfferKind, 
/**
 * 本次给出的候选（统计口径 id，按候选顺序）
 */
offered: Array<string>, 
/**
 * 选中的那个（统计口径 id）
 */
chosen: string, };

export type MatchRecord = { ts: number, 
/**
 * 日志会话目录 + CREATE_GAME 时间组成的稳定键，用于冷启动追赶幂等
 */
sourceKey?: string, gameType?: string, formatType?: string, scenarioId?: number, myClass?: string, oppClass?: string, myName?: string, oppName?: string, result: string, turns: number, deckName?: string, deckCode?: string, durationSec: number, 
/**
 * 我方本局打出的牌；旧记录可能缺失
 */
myPlayed?: Array<MatchPlayedCard>, 
/**
 * 对手本局打出的牌；旧记录可能缺失
 */
oppPlayed?: Array<MatchPlayedCard>, 
/**
 * 构筑对局逐次打出；缺省=旧记录未采集，空数组=已采集但无打出
 */
timeline?: Array<MatchTimelinePlay>, 
/**
 * 用户笔记（文字版战斗回顾）
 */
note?: string, 
/**
 * 战棋：我方最终名次（1–8）
 */
bgPlace?: number, bgHeroCardId?: string, bgHeroName?: string, 
/**
 * 战棋：终局时内存侧车读到的 MMR；缺省表示未读到
 */
bgRating?: number, 
/**
 * 战棋：终局时上次战斗双方阵容（喂模拟器）；旧记录缺省
 */
bgLastCombat?: MatchBgCombat, 
/**
 * 构筑：终局时内存侧车读到的段位；缺省表示未读到
 */
rank?: RankMedal, 
/**
 * 开局先后手；旧记录或缺证据时缺省
 */
coinPlay?: CoinPlay, 
/**
 * 对手原型（WP-4A / F1-03）：结算时按本地原型库判定写入；历史记录离线回填（带 `backfilled`）。
 * 旧记录、非构筑 PvP、证据不足或并列时缺省
 */
oppArchetype?: MatchOppArchetype, 
/**
 * WP-4B（F1-02）：我方调度记录（起手 / 换掉 / 调度后 / 后手）；构筑对局才有，
 * 旧记录与战棋缺省（R2：旧战绩照读）
 */
mulligan?: MatchMulligan, 
/**
 * WP-4C（F1-07）：战棋饰品 / 黑暗赠礼的选择记录（本机统计的来源）；旧记录与非战棋局缺省
 */
bgOfferPicks?: Array<MatchBgOfferPick>, };

export type MatchSummaryBucket = { w: number, l: number, tied: number, total: number, };

export type MatchSummaryFacets = { gameTypes: Array<string>, myClasses: Array<string>, formatTypes: Array<string>, months: Array<string>, oppClasses: Array<string>, };

export type MatchSummaryBgHero = { name: string, games: number, placeN: number, placeSum: number, top4: number, top1: number, 
/**
 * IR-B-06：前二的场次（只在 Duo 桶的英雄里填，Duo 以前二为胜）
 */
top2?: number, };

export type MatchSummaryBg = { games: number, placeN: number, placeSum: number, top4: number, top1: number, 
/**
 * 名次墙（索引 0..7 = 第 1..8 名的场次），服务端全量口径；
 * 缺省时渲染层退回本地已加载记录并在提示里标明样本范围（R-18）
 */
places?: Array<number>, heroes: Record<string, MatchSummaryBgHero>, 
/**
 * 前二的场次（B3-11：只在 Duo 桶里填，Duo 以前二为胜）
 */
top2?: number, };

export type MatchSummaryScope = "active" | "all";

export type MulliganCardStat = { cardId: string, name: string, 
/**
 * 在起手里出现的张次
 */
offered: number, 
/**
 * 留下的张次
 */
kept: number, 
/**
 * 留下的局里赢的局数
 */
keptWins: number, 
/**
 * 留下且分出胜负的局数
 */
keptDecided: number, 
/**
 * 换掉的局里赢的局数
 */
replacedWins: number, 
/**
 * 换掉且分出胜负的局数
 */
replacedDecided: number, 
/**
 * 有「建议留 / 建议换」的决策张次（中性不计）
 */
adviceN: number, 
/**
 * 其中与建议一致的张次
 */
adviceAgree: number, 
/**
 * `kept_decided` 达到样本下限（`MulliganSummary.minSample`）；否则界面灰显「样本不足」
 */
reliable: boolean, 
/**
 * 留牌率 `kept / offered`，0–100 整数（r10 补缺，TS `mulligan.ts` 的 `pctOrNull`；`get-match-summary`
 * 回包附上，下同）；分母为 0 时缺省（写「—」）
 */
keepRate?: number, 
/**
 * 留下时胜率 `keptWins / keptDecided`；分母为 0 时缺省
 */
keptWr?: number, 
/**
 * 换掉时胜率 `replacedWins / replacedDecided`；分母为 0 时缺省
 */
replacedWr?: number, 
/**
 * 与建议一致率 `adviceAgree / adviceN`；没有建议（`adviceN = 0`）时缺省
 */
adviceRate?: number, };

export type MulliganGroupStat = { 
/**
 * 卡组键：牌表指纹（与 `MatchSummary.byDeckList` 同键）；没有卡组码的对局归 `_`
 */
deckKey: string, 
/**
 * 该卡组最近一局的卡组名
 */
deckName?: string, 
/**
 * 该卡组最近一局的我方职业
 */
myClass?: string, 
/**
 * 对阵职业；缺省 = 全部对手（同卡组各职业的合计行）；职业未知记 `_`
 */
oppClass?: string, 
/**
 * 带调度记录的局数
 */
games: number, wins: number, 
/**
 * 分出胜负的局数
 */
decided: number, 
/**
 * 全组有建议的决策张次 / 与建议一致的张次
 */
adviceN: number, adviceAgree: number, 
/**
 * `decided` 达到样本下限
 */
reliable: boolean, 
/**
 * 按起手张次降序
 */
cards: Array<MulliganCardStat>, 
/**
 * 胜率 `wins / decided`，0–100 整数（r10 补缺，TS `renderGroupLine`；`get-match-summary` 回包附上）；
 * 没有分出胜负的局时缺省（写「—」）
 */
winRate?: number, 
/**
 * 全组与建议一致率 `adviceAgree / adviceN`；没有建议时缺省（写「没有可对比的云端建议」）
 */
adviceRate?: number, };

export type MulliganSummary = { 
/**
 * 筛选范围内带调度记录的局数
 */
games: number, 
/**
 * 样本下限（局，分出胜负的）：低于它的行 `reliable = false`
 */
minSample: number, 
/**
 * 按局数降序；同一卡组的「全部对手」行排在该卡组各职业行之前
 */
groups: Array<MulliganGroupStat>, };

export type WlBarRowVM = { 
/**
 * 桶键（对手职业 / 我方职业 / 月份 `YYYY-MM`；`_` = 未知）
 */
key: string, w: number, l: number, tied: number, total: number, 
/**
 * 胜率百分数 0–100（平局不进分母，无胜负记 0）
 */
rate: number, 
/**
 * `rate` 的色阶（条的颜色与形状通道）
 */
rateTone: WrTone, 
/**
 * 样本少（0 < total < 200）：悬停说明补「样本少」一行
 */
lowSample: boolean, };

export type BgPlaceHeadlineVM = { 
/**
 * 场均名次
 */
avg: number, 
/**
 * 单人前四率 / Duo 前二率，0–100 整数
 */
rate: number, 
/**
 * 有名次的局数
 */
n: number, duo: boolean, 
/**
 * `avg` 的色档（r10 补缺：指标卡④ 的形状通道，TS `placeShape`）；宿主恒给
 */
avgTone?: PlaceTone, };

export type MatchShareBgHeroVM = { name: string, games: number, 
/**
 * 场均名次
 */
avg: number, 
/**
 * 前四率（Duo 前二率），0–100 整数
 */
rate: number, 
/**
 * 过半（≥50）画绿条，否则红条（分享图这一栏不设中档）
 */
good: boolean, };

export type MatchShareCardVM = { 
/**
 * 非战棋胜率 0–100（平局不进分母，无胜负记 0）
 */
rate: number, 
/**
 * 战棋局数（单人 + Duo）
 */
bgGames: number, 
/**
 * 只有战棋局（非战棋 0 局且战棋有局）：两块大数写「—」，下半幅换成战棋内容
 */
bgOnly: boolean, 
/**
 * 战棋名次指标；单人、Duo 都没有名次时缺省
 */
bgHead?: BgPlaceHeadlineVM, 
/**
 * 分职业前 5（按局数降序，同局数保持摘要顺序）
 */
classes: Array<WlBarRowVM>, 
/**
 * 最近 8 个月（月份升序）
 */
months: Array<WlBarRowVM>, 
/**
 * 只有战棋局时：英雄按局数前 5（只算有名次的英雄，桶随 `bgHead.duo` 取 Duo 或单人）；否则为空
 */
bgHeroes: Array<MatchShareBgHeroVM>, 
/**
 * 只有战棋局时：名次墙（单人 8 档 / Duo 4 档，缺档补 0）；否则为空
 */
bgPlaces: Array<number>, 
/**
 * 名次墙的胜线（单人前四 = 4 / Duo 前二 = 2）：名次大于它的柱子画红
 */
bgWinCut: number, 
/**
 * `rate` 的色阶（r10 补缺：战绩页指标卡① 胜率大数的形状 / 颜色通道，TS `renderMatchMetrics` 的
 * `wrShape` / `wrTone`）；宿主恒给
 */
rateTone?: WrTone, 
/**
 * 胜率样本少（非战棋有局且分出胜负的局数 < 200，§3.6）：指标卡① 副行叠 ○「样本 n」（r10 补缺，
 * TS `renderMatchMetrics`）；宿主恒给
 */
lowSample?: boolean, };

export type MatchRankPointVM = { ts: number, 
/**
 * 折线分（TS `matchRankScore`）：非传说 = StarLevel 1–50，传说 = 20051 − 名次（恒高于任何非传说）
 */
score: number, };

export type MatchRankSeriesVM = { 
/**
 * 画的赛制（`FT_STANDARD` / `FT_WILD`；缺赛制的旧记录为空串）
 */
format: string, 
/**
 * 最近一局有段位的天梯局所在赛制；与 `format` 不同即改画（说明行用 `matches.rankTrendFallback`）
 */
latestFormat: string, 
/**
 * 其余赛制的点数（> 0 时写说明行：`matches.rankTrendOtherFormats` / `matches.rankTrendFallback`）
 */
otherFormats: number, 
/**
 * 本赛制超出点数上限（2000）而没下发的更早点数；0 = 全部下发
 */
omitted: number, 
/**
 * 按时间升序；少于 2 个点时不画（整块收起）
 */
points: Array<MatchRankPointVM>, 
/**
 * 末点的段位标注；没有点时缺省
 */
last?: RankLabelVM, };

export type MatchRatingPointVM = { ts: number, rating: number, };

export type MatchRatingStatsVM = { first: number, last: number, 
/**
 * `last − first`（界面写带符号整数：+86 / -50 / 0）
 */
delta: number, min: number, max: number, };

export type MatchRatingCurveVM = { 
/**
 * 超出点数上限（2000）而没下发的更早点数；0 = 全部下发
 */
omitted: number, 
/**
 * 按时间升序；少于 2 个点时不画
 */
points: Array<MatchRatingPointVM>, 
/**
 * 按下发的点算；没有点时缺省
 */
stats?: MatchRatingStatsVM, };

export type MatchBgRatingSeriesVM = { solo: MatchRatingCurveVM, duo: MatchRatingCurveVM, };

export type TrendTickVM = { 
/**
 * 距柱图顶的比例：0 = 顶（`max`）、1 = 底（0）
 */
frac: number, 
/**
 * 刻度值（场次）
 */
value: number, };

export type MatchMonthBarVM = { 
/**
 * `YYYY-MM`
 */
ym: string, w: number, l: number, tied: number, total: number, 
/**
 * 胜率百分数 0–100（平局不进分母，无胜负记 0）
 */
rate: number, 
/**
 * 柱高占纵轴的百分数：`max(6, round(total / max × 100))`
 */
heightPct: number, 
/**
 * 与上一根柱不同年（跨年首月）：标签补「'YY」
 */
yearMark: boolean, };

export type MatchMonthTrendVM = { 
/**
 * 纵轴上限 = 最多那个月的场次（至少 1）；没有月份时为 0
 */
max: number, 
/**
 * 纵轴刻度（顶 → 底）；没有月份时为空
 */
ticks: Array<TrendTickVM>, 
/**
 * 按月份升序；为空时写「暂无统计数据」
 */
bars: Array<MatchMonthBarVM>, };

export type MatchBgOnlyMetricsVM = { 
/**
 * 看的是 Duo 桶（标签随之换成 Duo 局数 / 前二率）
 */
duo: boolean, 
/**
 * 局数
 */
games: number, 
/**
 * 看单人桶时另有的 Duo 局数（局数副行注明）；看 Duo 桶时为 0
 */
duoExtra: number, 
/**
 * 有名次的局数
 */
placeN: number, 
/**
 * 场均名次；没有名次时缺省（写「—」）
 */
avg?: number, 
/**
 * 前四率（Duo 前二率），0–100 整数；没有名次时缺省
 */
rate?: number, 
/**
 * 最佳名次（名次墙第一个非零档；没有名次墙时有第一名记 1）；判不出时缺省
 */
best?: number, 
/**
 * `avg` 的色档（r10 补缺：TS `placeShape`）；`avg` 缺省时缺省
 */
avgTone?: PlaceTone, };

export type PlaceTone = "good" | "neutral" | "bad";

export type MatchBarRowsVM = { 
/**
 * 我方职业：局数降序（同局数保持摘要顺序）
 */
byClass: Array<WlBarRowVM>, 
/**
 * 对手职业：同上
 */
vsClass: Array<WlBarRowVM>, 
/**
 * 先后手（键 `play` / `coin`）：同上
 */
byCoin: Array<WlBarRowVM>, 
/**
 * 时长（键 `short` / `mid` / `long`）：固定短 / 中 / 长，其余未知键按摘要顺序跟在后面（IR2-E-25）
 */
byDuration: Array<WlBarRowVM>, };

export type MatchBgHeroRowVM = { 
/**
 * 基础英雄 id（摘要按基础英雄聚合的键，B3-10）：单人表据此悬停出英雄大图
 */
cardId: string, name: string, games: number, 
/**
 * 场均名次；没有名次时缺省（写「—」）
 */
avg?: number, 
/**
 * 前四率（Duo 表为前二率），0–100 整数；没有名次（或 Duo 英雄缺前二计数）时缺省
 */
topRate?: number, 
/**
 * 第一率，0–100 整数；没有名次时缺省
 */
top1Rate?: number, };

export type MatchBgBucketStatsVM = { games: number, 
/**
 * 有名次的局数
 */
placeN: number, 
/**
 * 场均名次；没有名次时缺省（写「—」）
 */
avg?: number, 
/**
 * 前四率（Duo 为前二率），0–100 整数；没有名次（或 Duo 桶缺前二计数）时缺省
 */
topRate?: number, 
/**
 * 第一率，0–100 整数；没有名次时缺省
 */
top1Rate?: number, 
/**
 * 名次墙（索引 0 = 第 1 名的局数；单人 8 档 / Duo 4 档，负数记 0）；摘要的名次墙档数不对或
 * 全为 0 时为空（不画）
 */
wall: Array<number>, 
/**
 * 英雄按局数降序（同局数保持摘要顺序）
 */
heroes: Array<MatchBgHeroRowVM>, };

export type MatchBgStatsVM = { 
/**
 * 单人桶；单人 0 局时缺省（总览与英雄表整块收起，IR2-E-23 / IR-B-06-r1）
 */
solo?: MatchBgBucketStatsVM, 
/**
 * Duo 桶；Duo 0 局时缺省
 */
duo?: MatchBgBucketStatsVM, };

export type MatchSummary = { w: number, l: number, tied: number, total: number, byClass: Record<string, MatchSummaryBucket>, vsClass: Record<string, MatchSummaryBucket>, months: Record<string, MatchSummaryBucket>, 
/**
 * 先后手（只计写入了 coinPlay 的记录）
 */
byCoin: Record<string, MatchSummaryBucket>, 
/**
 * 时长桶 short / mid / long
 */
byDuration: Record<string, MatchSummaryBucket>, facets: MatchSummaryFacets, firstTs?: number, lastTs?: number, streak?: StreakVM, 
/**
 * 战棋单人局（B3-11 起不含 Duo）
 */
bg: MatchSummaryBg, 
/**
 * 战棋 Duo 局（B3-11）：4 队、名次 1–4、以前二为胜；`places` 长 4，`top4` 即全部有名次的局，
 * 胜场看 `top2`。没有 Duo 局时缺省
 */
bgDuo?: MatchSummaryBg, 
/**
 * 统计范围（D4）；缺省按 `active` 解读
 */
scope?: MatchSummaryScope, 
/**
 * WP-4B（F1-02）：留牌统计（卡组 × 对阵职业）；筛选范围内没有带调度记录的对局时缺省
 */
mulligan?: MulliganSummary, 
/**
 * 分享图要画的数字（WASM 批 1）：`get-match-summary` 回包由宿主从本摘要派生附上；
 * 存储层的摘要本体（与金标）不带
 */
shareCard?: MatchShareCardVM, 
/**
 * 段位折线（WASM 批 2）：`get-match-summary` 回包由宿主按本摘要的筛选范围派生附上（恒给）；
 * 存储层的摘要本体（与金标）不带，下同
 */
rankSeries?: MatchRankSeriesVM, 
/**
 * 战棋 MMR 曲线（WASM 批 2，恒给）
 */
bgRatingSeries?: MatchBgRatingSeriesVM, 
/**
 * 月度趋势图的柱与刻度（WASM 批 2，恒给；由 `months` 派生）
 */
monthTrend?: MatchMonthTrendVM, 
/**
 * 筛选下拉的选项（WASM 批 2，恒给）：`facets` 全集并上本次查询的选中值（不在全集里时补进去再排序，
 * 免得下拉把当前选中值清掉，R-05）
 */
filterOptions?: MatchSummaryFacets, 
/**
 * 只有战棋局时顶部的战棋四格（WASM 批 2）：非战棋 0 局且所选战棋桶有局时给，否则缺省
 */
bgOnlyMetrics?: MatchBgOnlyMetricsVM, 
/**
 * 「分桶统计」四宫格的展示行（r10 补缺，恒给）：分职业 / 对阵职业 / 先后手 / 时长，行序、胜率、色阶、
 * 低样本由宿主从 `byClass` / `vsClass` / `byCoin` / `byDuration` 派生
 */
barRows?: MatchBarRowsVM, 
/**
 * 战棋统计卡的总览 / 名次墙 / 英雄表（r10 补缺，恒给）：场均与百分比由宿主从 `bg` / `bgDuo` 派生；
 * 两桶都缺省时整卡收起
 */
bgStats?: MatchBgStatsVM, };

export type SavedDeck = { id: string, name: string, code: string, klass?: string, tags: Array<string>, notes: string, createdAt: number, updatedAt: number, };

export type ArenaWrKind = "deck" | "drawn";

export type WrTone = "wr-high" | "wr-mid" | "wr-low";

export type ArenaOfferCard = { cardId: string, name: string, cost: number, wr?: number, wrKind?: ArenaWrKind, 
/**
 * `wr` 的色阶（WASM 批 1）；`wr` 缺省时缺省
 */
wrTone?: WrTone, n?: number, pickRate?: number, pickRateHighWins?: number, 
/**
 * Firestone pickRateImpact = 高胜选率 − 0 胜选率（百分点）
 */
pickRateImpact?: number, offeredN?: number, wrLowerBound?: number, playedWr?: number, playedN?: number, 
/**
 * 入组胜率 − 职业平均（Firestone overlay deckImpact，百分点）
 */
deckImpact?: number, 
/**
 * 抽到胜率 − 职业平均
 */
drawnImpact?: number, 
/**
 * 若选这张：职业胜率 + 当前卡组（含这张）平均 impact
 */
projectedDeckScore?: number, 
/**
 * 相对已选牌的透明修正（曲线 / 同族 / 重复 / 类型），不进入推荐分
 */
deckAdj?: number, rankScore?: number, recommended?: boolean, synergies?: Array<string>, lowData?: boolean, 
/**
 * Firestone overlay：礼包子卡
 */
isPackageCard?: boolean, 
/**
 * 父选项 cardId（三选一里的那张礼包）
 */
packageOf?: string, 
/**
 * 整组（父卡 + 礼包子卡）评分的均值，与 `rankScore` 同口径；组里没有一张有评分时缺省
 */
packageAvg?: number, 
/**
 * 整组评分最低的那一张
 */
packageMin?: number, 
/**
 * 整组张数（父卡 + 子卡）
 */
packageSize?: number, 
/**
 * 其中有评分的张数；小于 `packageSize` 时均值 / 最低只按有数据的几张算
 */
packageScored?: number, 
/**
 * 稀有度（卡库原值 `LEGENDARY` / `EPIC` / `RARE` / `COMMON` / `FREE`，IR2-E-19）：宝石按它着色；卡库查不到时缺省
 */
rarity?: string, };

export type ArenaOfferSource = "memory";

export type ArenaStatsMode = "normal" | "underground";

export type ArenaStatContext = "global" | "deathknight" | "demonhunter" | "druid" | "hunter" | "mage" | "paladin" | "priest" | "rogue" | "shaman" | "warlock" | "warrior";

export type ArenaOfferVM = { cards: Array<ArenaOfferCard>, source: ArenaOfferSource, statsMode?: ArenaStatsMode, 
/**
 * global = 全职业表；mage 等 = Firestone 职业分表
 */
statsContext?: ArenaStatContext, 
/**
 * 职业平均入组胜率 0–100（Firestone class overview）
 */
classWr?: number, };

export type ArenaRedraftCardVM = { cardId: string, name: string, cost: number, 
/**
 * 当前牌组里的张数
 */
count: number, 
/**
 * 云端评分：与三选一 `rankScore` 同口径、按空牌组投影（有入组样本时即入组胜率）；无样本缺省
 */
score?: number, wr?: number, wrKind?: ArenaWrKind, n?: number, 
/**
 * 入组胜率 − 职业平均（百分点）
 */
deckImpact?: number, lowData?: boolean, 
/**
 * 标为「可考虑替换」的张数（1..=count）；不在建议之列时缺省。
 * 只是按分数给的建议：样本不足或无数据的牌一律不标
 */
replaceCount?: number, };

export type ArenaRedraftVM = { 
/**
 * 所属轮次（主窗据此挂到对应的轮次卡片上）
 */
runId: string, 
/**
 * 按评分从低到高；无样本的排在最后
 */
cards: Array<ArenaRedraftCardVM>, 
/**
 * 本次最多标出几张（地下竞技场每次重抽 5 张）
 */
replaceN: number, statsMode?: ArenaStatsMode, statsContext?: ArenaStatContext, };

export type ArenaPick = { cardId: string, name: string, };

export type ArenaDeckEntry = { cardId: string, count: number, };

export type ArenaMode = "normal" | "underground";

export type ArenaRun = { id: string, 
/**
 * Arena.log 中 Draft Deck ID 派生的稳定键；旧存档可缺省
 */
runKey?: string, 
/**
 * 同一轮在 OnBegin / OnChoicesAndContents 中出现的其他稳定 ID
 */
runKeyAliases?: Array<string>, startTs: number, heroCardId?: string, picks: Array<ArenaPick>, 
/**
 * 权威牌集快照（并入前的主牌区，IR2-I-08）
 */
deck?: Array<ArenaDeckEntry>, 
/**
 * 地下竞技场重抽进行中（OnRedraftBegin 置位）
 */
redrafting?: boolean, 
/**
 * 本轮发生过重抽。TS 声明是字面量 `true`，Rust 用 `Option<bool>`（只写 `Some(true)`）
 */
redrafted?: boolean, 
/**
 * 本轮排队进对局用过的开局卡组码（上限 `ARENA_RUN_MAX_DECK_CODES`）
 */
deckCodes?: Array<string>, mode?: ArenaMode, done?: boolean, 
/**
 * 本轮胜负的固化快照（IR2-I-05）：每局竞技场落库后按当时的活动集记一次，只增不减。
 * 活动集滚动归档之后，现算的胜负少于它时以它为准；旧存档缺省走现算。清除全部战绩时清零（撤销清除时恢复）
 */
tally?: ArenaRunTally, 
/**
 * 开局码里的备牌区（IR2-I-08）：主牌区之外、随主人一起带进对局的牌。`deck` 存并入前的主牌区，「组卡时并入牌库」类在取数时按份数并入牌表
 */
sideboards?: Array<ArenaSideboardEntry>, };

export type ArenaRunTally = { normalWins: number, normalLosses: number, undergroundWins: number, undergroundLosses: number, };

export type ArenaSideboardEntry = { ownerCardId: string, cardId: string, count: number, mergeCopies?: number, };
