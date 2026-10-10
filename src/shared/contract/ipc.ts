// 本文件由 ts-rs 从 Rust 契约类型生成（D-1），不要手改。
// 重新生成：HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract（生成物与提交内容不一致时该测试失败）。
// IPC 返回形状（宿主自己拼的那些；返回裸契约类型的命令直接用上面各模块的类型）

import type { ArenaDeckEntry, ArenaMode, ArenaOfferCard, ArenaOfferVM, ArenaStatContext, ArenaStatsMode, MatchMulliganViewVM, MatchRecord, MatchSide, MatchSummaryBucket, WlBarRowVM, WrTone } from './records.js';
import type { CounterVis, SkinIssueVM, SpecialCounterId, UiMode } from './settings.js';
import type { UiText } from './state.js';

export type IpcResult = { ok: boolean, error: string | null, 
/**
 * 失败短因（r13，b2-09）：宿主按错误原文判定的一句短因，与 TS `ui/errText.ts` 的 `userErrText` 同口径——认得出的
 * 写 `err.kind.*` 键、像系统错误串的写 `err.kind.other`、其余写原文（`raw`）。只有宿主手上有原文的失败才给
 *（`refresh-cards` 本次强制下载失败），渲染层把它拼进自己的失败句子；缺省不写，线上字节与旧版相同。装箱：本信封
 * 嵌在多个回包枚举里（`IpcReply::Failed` / `ArchetypeRefreshReply::Failed`），不让它把枚举撑大
 */
reason?: UiText, };

export type IpcApplied = { ok: boolean, error: string | null, applyErrors?: Array<string>, 
/**
 * 被宿主皮肤闸摘掉的 `skinAdvancedJson` 的原因（该键没写）；缺省 = 没摘
 */
skinIssues?: Array<SkinIssueVM>, 
/**
 * 设置没写成（`error: "write"`）时的短因（外审 U5，口径同 [`IpcResult::reason`]）：落盘 IO 错误原文换成
 * `err.kind.*` 键，启动时读失败、本次会话拒写为 `err.kind.readOnly`；缺省不写，线上字节与旧版相同
 */
reason?: UiText, };

export type IpcSavedPath = { ok: boolean, path?: string, error?: string, };

export type IpcOpenResult = { ok: boolean, error?: string, };

export type MatchPageRow = MatchRecord & { recordKey?: string, archived?: boolean, mulliganView?: MatchMulliganViewVM, bgHeroBaseId?: string };

export type MatchPageReply = { 
/**
 * 当前范围内命中筛选的总条数
 */
total: number, records: Array<MatchPageRow>, 
/**
 * 归档局数；**只在不含归档时出现**——「加载更早」据此判断后面还有没有东西可翻
 */
archived?: number, };

export type SearchCardRow = { cardId: string, name: string, cost: number, 
/**
 * 宿主每行都给；渲染层旧声明是可选，保持可选
 */
dbfId?: number, rarity?: string, cardClass?: string, type?: string, 
/**
 * 多职业牌的全部职业（卡库 `classes`，NEW-w2-deck-matches-01）；单职业 / 中立牌缺省
 */
classes?: Array<string>, };

export type SearchCardsReply = { cards: Array<SearchCardRow>, 
/**
 * 宿主按上限截断了结果（还有更多匹配）
 */
truncated: boolean, };

export type HeroDbfReply = { ok: boolean, error: string | null, dbfId?: number, };

export type ReplayCardVM = { cardId: string, name: string, 
/**
 * 随从攻击（场上 / 阵容才有）
 */
atk?: number, 
/**
 * 随从剩余生命（HEALTH − DAMAGE）
 */
health?: number, };

export type ReplaySideVM = { 
/**
 * 英雄剩余生命（HEALTH − DAMAGE，不含护甲）；缺标签时缺省
 */
heroHp?: number, heroArmor?: number, 
/**
 * 手牌张数
 */
hand: number, 
/**
 * 牌库张数
 */
deck: number, 
/**
 * 法力水晶（RESOURCES）
 */
manaMax?: number, 
/**
 * 回合末场上随从（入场序）
 */
board: Array<ReplayCardVM>, 
/**
 * 本回合打出的牌（按打出顺序；只在行动方一侧有值）
 */
played: Array<ReplayCardVM>, };

export type ReplayBgVM = { 
/**
 * 剩余生命（不含护甲）
 */
health?: number, armor?: number, techLevel?: number, 
/**
 * 当时的排行榜名次
 */
place?: number, 
/**
 * 本轮战斗开始时的我方阵容
 */
board: Array<ReplayCardVM>, 
/**
 * 本轮交手的对手英雄名
 */
opponent?: string, };

export type ReplayTurnVM = { 
/**
 * 日志 TURN（构筑是半回合计数；战棋是本轮战斗的 TURN）
 */
turn: number, 
/**
 * 游戏回合（双方各走一次 = 1；战棋 = 第几轮）
 */
round: number, 
/**
 * 本回合行动方（战棋恒 `me`）
 */
side: MatchSide, me: ReplaySideVM, opp: ReplaySideVM, 
/**
 * 战棋专有部分；构筑缺省
 */
bg?: ReplayBgVM, };

export type MatchReplayVM = { bgMode: boolean, turns: Array<ReplayTurnVM>, gameType?: string, 
/**
 * `WON` / `LOST` / `TIED`；片段里没有结算时缺省
 */
result?: string, 
/**
 * 战棋最终名次
 */
bgPlace?: number, 
/**
 * 片段保存时超出上限被截断（后半局缺失）
 */
truncated?: boolean, 
/**
 * 快照数到了上限，之后的回合没有列出
 */
turnsCapped?: boolean, 
/**
 * 重放的日志行数
 */
lines: number, 
/**
 * 文字战报（本地逐回合叙述，不含 AI；按界面语言）
 */
report: Array<string>, };

export type MetaDeckVM = { deckCode: string, 
/**
 * 大写职业码（与 `MatchRecord.myClass` 同口径，如 `DEATHKNIGHT`）
 */
klass: string, 
/**
 * 上游原型 id；缺省为 0
 */
archetypeId: number, 
/**
 * 上游原型名（英文短名，如 `dragon-warrior`）；缺省为空串
 */
archetypeName: string, 
/**
 * 胜率 0–100
 */
winrate: number, 
/**
 * 场次
 */
games: number, };

export type MetaDecksVM = { decks: Array<MetaDeckVM>, 
/**
 * `standard` / `wild`
 */
format: string, 
/**
 * 段位切片（云统计设置里的构筑段位）
 */
rank: string, 
/**
 * 时间窗切片（云统计设置里的构筑时间窗）
 */
time: string, 
/**
 * 数据源自报的更新时间（epoch ms）
 */
updatedAt?: number, 
/**
 * 本地抓取 / 缓存落盘时间（epoch ms）
 */
fetchedAt: number, 
/**
 * 网络失败、用的是过期缓存
 */
stale: boolean, 
/**
 * 数据来源标注（恒 `firestone`，界面按它写出处与「未获授权、仅供个人使用」）
 */
source: string, };

export type ArchiveSummaryReply = { 
/**
 * 全部归档局数（含战棋；与「含归档」范围同口径按键去重，IR-C-07）
 */
total: number, 
/**
 * 按月胜负，键 `YYYY-MM` 升序：只算非战棋局（IR-H2-04③，战棋按名次统计、不计胜负）
 */
months: Record<string, MatchSummaryBucket>, 
/**
 * 非战棋归档局数（`months` 各桶 `total` 之和）
 */
nonBgTotal: number, 
/**
 * 战棋归档局数（`total − nonBgTotal`，单人与 Duo 合计）
 */
bgTotal: number, 
/**
 * `months` 里最早的月份；没有非战棋归档时缺省
 */
firstMonth?: string, 
/**
 * `months` 里最晚的月份；没有非战棋归档时缺省
 */
lastMonth?: string, 
/**
 * 非战棋归档的总胜率 0–100（平局不进分母；r10 补缺，TS `renderArchiveOverview`）；没有分出胜负的局时缺省
 */
rate?: number, 
/**
 * 非战棋归档的胜负平合计（`months` 各桶之和；胜率格的悬停说明用，r10 补缺）；`get-archive-summary` 恒给
 */
nonBgWl?: MatchSummaryBucket, 
/**
 * 按月横条（新 → 旧，同战绩表；胜率 / 色阶 / 低样本已算好，r10 补缺）；`get-archive-summary` 恒给
 */
monthRows?: Array<WlBarRowVM>, };

export type ArchetypeOrigin = "none" | "bundled" | "user" | "refreshed";

export type ArchetypeLibraryInfo = { origin: ArchetypeOrigin, 
/**
 * 原型条目数。
 */
count: number, 
/**
 * 标注的补丁号（如 `36.6`）。
 */
patch?: string, };

export type ArchetypeMatrixDeck = { 
/**
 * 牌表指纹（解不出时是卡组码原文；没有卡组码时是 `name:<卡组名>`；都没有为空串）。
 */
key: string, 
/**
 * 最近一局用的卡组名。
 */
name?: string, 
/**
 * 我方职业（最近一局）。
 */
klass?: string, 
/**
 * 这套卡组在范围内的场次。
 */
games: number, 
/**
 * 「其他卡组」合并列。
 */
other?: boolean, };

export type ArchetypeCellVM = { 
/**
 * 胜率 0–100（平局不进分母）；没有分出胜负的局时缺省（格里不写胜率、说明里写「—」）
 */
rate?: number, 
/**
 * `rate` 的色阶；`rate` 缺省时缺省
 */
rateTone?: WrTone, 
/**
 * 样本少（0 < 局数 < `ArchetypeMatrix.thinMin`）：格挂 `.matrix-thin` 并叠 ○ 样本标记
 */
thin: boolean, };

export type ArchetypeMatrixRow = { id: string, 
/**
 * 当前原型库里的名字；库里没有这个 id 时就是 id；未识别行为空串（界面给文案）。
 */
name: string, klass?: string, 
/**
 * 这一行合计。
 */
total: MatchSummaryBucket, 
/**
 * 与 `decks` 逐列对齐。
 */
cells: Array<MatchSummaryBucket>, 
/**
 * 其中离线回填的局数。
 */
backfilled: number, 
/**
 * 其中判定存疑的局数。
 */
ambiguous: number, 
/**
 * 与 `cells` 逐格对齐的展示投影（胜率 / 色阶 / 样本少；r10 补缺，TS `archetypeMatrix.ts` 的
 * `rateOf` / `fillBucketCell`）。宿主恒给。
 */
cellViews?: Array<ArchetypeCellVM>, 
/**
 * 合计列的展示投影（同上）。宿主恒给。
 */
totalView?: ArchetypeCellVM, };

export type ArchetypeMatrix = { 
/**
 * 列：我的卡组。
 */
decks: Array<ArchetypeMatrixDeck>, 
/**
 * 行：对手原型（按场次降序，「未识别」在最后）。
 */
rows: Array<ArchetypeMatrixRow>, 
/**
 * 进入统计的构筑 PvP 对局数。
 */
total: number, 
/**
 * 其中判出了原型的。
 */
identified: number, 
/**
 * 其中原型来自离线回填的。
 */
backfilled: number, 
/**
 * 统计范围：`active` / `all`（含归档）。
 */
scope: string, 
/**
 * 当前原型库（界面写明来源与补丁号）。
 */
library?: ArchetypeLibraryInfo, 
/**
 * 样本少的阈值（局；r10 补缺，TS `MATRIX_SAMPLE_MIN`）：格局数低于它挂 ○，说明里写这个数。宿主恒给。
 */
thinMin?: number, };

export type DraftSlice = { format: string, rank: string, time: string, };

export type DraftAdditionCard = { id: string, name?: string, perGame: number, };

export type DraftAddition = { id: string, cloudId: number, klass: string, name: string, coreCards: Array<DraftAdditionCard>, totalGames: number, winrate?: number, 
/**
 * 因与同职业已有原型重叠而去掉的核心卡；没有时缺省（原为「空数组不写出」的 `Vec`，
 * IR2-C-05 改 `Option` 让生成物是 `droppedOverlap?: Array<string>`，线上字节不变）。
 */
droppedOverlap?: Array<string>, };

export type DraftSkipReason = "detail" | "class" | "cores" | "invalid";

export type DraftSkipped = { cloudId: number, name: string, totalGames: number, reason: DraftSkipReason, };

export type StaleLocal = { id: string, nameEn?: string, };

export type MissingLocal = { cloudId: number, name: string, totalGames: number, };

export type UnknownCoreCard = { archetypeId: string, cardId: string, };

export type ArchetypeDiffReport = { 
/**
 * 本地条目在云端 top 中找不到同名者——环境版本可能已翻篇。
 */
likelyStale: Array<StaleLocal>, 
/**
 * 云端 top 中本地没有的原型——候选新增。
 */
missingLocally: Array<MissingLocal>, 
/**
 * 本地 `coreCards` 里 HSJSON 查不到的 id——多半是笔误或已轮换。
 */
unknownCoreCards: Array<UnknownCoreCard>, };

export type ArchetypeRefreshReport = { 
/**
 * 恒 `true`（TS 生成字面量，渲染层按 `ok` 区分成功报告与失败信封）
 */
ok: true, 
/**
 * 候选库内容的摘要（确认时核对：界面看到的就是要写入的）。
 */
draftId: string, generatedAt: number, source: string, slice: DraftSlice, 
/**
 * 刷新前原型库标注的补丁号。
 */
basePatch?: string, 
/**
 * 上游当前构筑补丁号（写进候选库的 `patch`）。
 */
upstreamPatch?: string, 
/**
 * 刷新前的原型数。
 */
localCount: number, 
/**
 * 这次看了云端多少个原型。
 */
cloudCount: number, report: ArchetypeDiffReport, additions: Array<DraftAddition>, skipped: Array<DraftSkipped>, 
/**
 * 明细拉取失败的云端原型 id。
 */
detailFailures: Array<number>, };

export type ArchetypeRefreshApplied = { 
/**
 * 恒 `true`
 */
ok: true, added: number, count: number, };

export type ArchetypeRefreshReverted = { 
/**
 * 恒 `true`
 */
ok: true, origin: ArchetypeOrigin, };

export type DeckStats = { 
/**
 * 始终基于活动集（`active`），不复用战绩页当前筛选。
 */
scope: string, 
/**
 * 活动集上限（前端据此解释 scope）。
 */
activeLimit: number, 
/**
 * 牌表指纹；解不出时回退卡组码原文。
 */
listKey: string, 
/**
 * 胜。
 */
w: number, 
/**
 * 负。
 */
l: number, 
/**
 * 平。
 */
tied: number, 
/**
 * 总场次。
 */
total: number, 
/**
 * 胜率（百分比整数）。
 */
rate: number, 
/**
 * 按对手职业分桶。
 */
byOpp: Record<string, MatchSummaryBucket>, 
/**
 * 命中记录里有多少是靠卡组名聚进来的（牌表指纹对不上）；0 表示纯精确匹配。
 */
byNameCount: number, 
/**
 * `byOpp` 的展示行（WASM 批 1，卡组页「本套对阵」分桶条）：按局数降序，胜率 / 色阶 / 低样本已算好。
 */
byOppRows?: Array<WlBarRowVM>, 
/**
 * `rate` 的色阶（r10 补缺：卡组库行战绩胶囊的形状 / 颜色通道，TS `fillDeckRecord` 的
 * `wrShapeClass` / `wrTone`）；宿主恒给
 */
rateTone?: WrTone, 
/**
 * 样本少（0 < total < 200，§3.6）：卡组库行叠 ○「样本 n」（r10 补缺，TS `fillDeckRecord`）；宿主恒给
 */
lowSample?: boolean, };

export type DeckStatsReply = { 
/**
 * 恒 `true`
 */
ok: true, 
/**
 * 恒 `null`（恒写出：渲染层按键存在判定）
 */
error: null, stats: DeckStats, };

export type ArenaRefCard = { cardId: string, name: string, cost: number, klass: string, wr: number, 
/**
 * `wr` 的色阶（WASM 批 1，参考榜的胜率胶囊）；宿主恒给
 */
wrTone?: WrTone, pickRate?: number, 
/**
 * `wr` 来自 `deckWr` 还是 `drawnWr`（deck 优先）：`deck` / `drawn`。
 */
wrKind: string, 
/**
 * 当前 `wr` 对应的真实样本数。
 */
n: number, deckN?: number, drawnN?: number, offeredN: number, 
/**
 * 排序使用的 95% Wilson 下界（0–100）。
 */
wrLowerBound: number, };

export type ArenaRunSideboardRow = { ownerCardId: string, 
/**
 * 主人卡名（卡库查不到时是主人卡 id）
 */
ownerName: string, cardId: string, 
/**
 * 卡名（卡库查不到时是卡 id）
 */
name: string, cost: number, count: number, 
/**
 * 「组卡时并入牌库」类（指挥官贝阿特丽克丝）每张并入的份数（已按份数并进本行 `picks`，只供写出处说明）；其余类型缺省
 */
mergeCopies?: number, };

export type ArenaRecordTone = "ok" | "err";

export type ArenaRunRow = { id: string, 
/**
 * Arena.log 派生的稳定键（宿主自用：轮次绑定；渲染层不读）
 */
runKey?: string, 
/**
 * 同一轮的其他稳定 ID（宿主自用）
 */
runKeyAliases?: Array<string>, startTs: number, heroCardId?: string, 
/**
 * 英雄卡名（卡库里查得到时）
 */
heroName?: string, 
/**
 * 逐抓评分（第 i 张只看见前 i-1 张；有权威牌集时按它展示，「组卡时并入牌库」类备牌区按份数并入）
 */
picks: Array<ArenaOfferCard>, 
/**
 * 权威牌集快照（并入前的主牌区，IR2-I-08）
 */
deck?: Array<ArenaDeckEntry>, 
/**
 * 地下竞技场重抽进行中
 */
redrafting?: boolean, 
/**
 * 本轮发生过重抽（宿主自用）
 */
redrafted?: boolean, 
/**
 * 本轮用过的开局卡组码（宿主自用：归轮）
 */
deckCodes?: Array<string>, mode?: ArenaMode, done?: boolean, wins: number, losses: number, 
/**
 * 赛制（D-15）：轮次模式 → 对局 gameType → 战绩推断
 */
format: ArenaMode, 
/**
 * 本地三选一投影套分均值；无评分缺省
 */
score?: number, 
/**
 * 实际使用的云统计模式；缺失表示没有可用统计表
 */
statsMode?: ArenaStatsMode, 
/**
 * 实际使用的统计表：`global` 全职业表或职业分表
 */
statsContext?: ArenaStatContext, 
/**
 * 进行中轮次的云端高胜率参考（职业 + 中立，按 wr 降序最多 30）
 */
refCards?: Array<ArenaRefCard>, 
/**
 * 开局码里的备牌区（IR2-I-08，[`ArenaRunSideboardRow`]）；没有时缺省
 */
sideboards?: Array<ArenaRunSideboardRow>, 
/**
 * 当前三选一评分（仅进行中且内存读到候选）
 */
offer?: ArenaOfferVM, 
/**
 * W-L 胶囊判色（D-15）：普通满 5 胜 / 地下 ≥7 胜为 `ok`，已结束且普通 ≤1 胜 / 地下 ≤3 胜为 `err`，
 * 其余不上色（缺省）
 */
tone?: ArenaRecordTone, 
/**
 * 已选牌法力曲线：8 档（0–6 各一档、7+ 一档），按本行 `picks` 的费用分桶；宿主恒给
 */
curve?: Array<number>, 
/**
 * 标题「选牌 N 张」/「已选 N 张」的张数 = 牌表行数 = `picks` 张数（有权威牌集时含按份数并入的备牌区复制，
 * NEW-core-data-03）；宿主恒给
 */
displayCount?: number, 
/**
 * 参考副标题的职业：`refCards` 里第一张非中立牌的职业；全中立或没有参考榜时缺省
 */
refKlass?: string, 
/**
 * 在「高胜场次」列表里的名次（0 起；胜场降序、同胜场套分降序、再同按本列表顺序）；
 * 门槛与赛季摘要 `highWins` 相同（普通满 5 胜 / 地下 10 胜以上），未入选时缺省
 */
highWinRank?: number, };

export type EncodeDeckReply = { ok: boolean, error: string | null, 
/**
 * 编好的卡组码（只在成功时出现）
 */
code?: string, };

export type DecodedDeckCard = { dbfId: number, count: number, cardId: string, name: string, cost: number, rarity?: string, cardClass?: string, 
/**
 * 多职业牌的全部职业（卡库 `classes`，NEW-w2-deck-matches-01）；单职业 / 中立牌与卡库查不到时缺省
 */
classes?: Array<string>, };

export type DeckSideboardCard = { card: number, owner: number, count: number, };

export type DecodeDeckReply = { ok: boolean, error: string | null, format?: number, heroes?: Array<number>, cards?: Array<DecodedDeckCard>, sideboards?: Array<DeckSideboardCard>, 
/**
 * 首个英雄的职业（卡库查得到时）
 */
heroClass?: string, };

export type ArenaModeSetResult = "ok" | "unchanged" | "notfound";

export type BackupDataReply = { ok: boolean, 
/**
 * 进包的文件（白名单顺序）；失败恒为空数组
 */
copied: Array<string>, 
/**
 * 发布后的备份包目录（只在成功时出现）
 */
path?: string, error?: string, };

export type RestoreDataReply = { ok: boolean, 
/**
 * 已暂存的文件名
 */
restored?: Array<string>, 
/**
 * 恒 `true`：宿主据此排定自动重启（渲染层只看 `ok` / `restored`）
 */
restarting?: boolean, error?: string, 
/**
 * `write` 失败的短因（r13，b2-09；口径同 [`IpcResult::reason`]）：暂存备份时的 IO 错误原文由宿主换成
 * `err.kind.perm` / `busy` / `disk` / `missing` / `other` 或原文，渲染层写 `status.restoreFailedWhy{err}`；
 * 其余失败与认不出原文时缺省（照旧 `status.restoreFailed`）
 */
reason?: UiText, };

export type ClearMatchesReply = { ok: boolean, 
/**
 * 清掉的条数（失败恒 0）
 */
cleared: number, 
/**
 * 失败原因：`backup` / `write` / `flush`；成功时缺省
 */
error?: string, 
/**
 * 主备份路径
 */
backupPath?: string, 
/**
 * 全部备份路径（主备份在前，去重保序）
 */
backups?: Array<string>, 
/**
 * store 事务走到的步骤（N07）
 */
steps?: Array<string>, 
/**
 * 失败细节
 */
detail?: string, 
/**
 * 清除前自动写的标准备份包（F2-13）：toast 的「撤销」恢复它
 */
undoBackup?: string, };

export type DiagnosticsExportReply = { ok: boolean, 
/**
 * 落地的诊断包目录（只在成功时出现）
 */
path?: string, 
/**
 * 包里的文件名（只在成功时出现）
 */
files?: Array<string>, error?: string, };

export type MatchReplayReply = { 
/**
 * 恒 `true`
 */
ok: true, 
/**
 * 恒 `null`（恒写出：渲染层按键存在判定）
 */
error: null, replay: MatchReplayVM, };

export type MetaDecksReply = { 
/**
 * 恒 `true`
 */
ok: true, 
/**
 * 恒 `null`（恒写出：渲染层按键存在判定）
 */
error: null, data: MetaDecksVM, };

export type AboutInfo = { version: string, 
/**
 * 构建期注入的提交号；拿不到 git 时为 `unknown`
 */
commit: string, 
/**
 * 构建日期（UTC，`YYYY-MM-DD`）
 */
buildDate: string, dataDir: string, logsDir: string, 
/**
 * LICENSE / NOTICE / THIRD-PARTY-NOTICES.txt 所在目录（IR-G3-04）；解析不出时为空串
 */
licensesDir: string, 
/**
 * 形状合法（`owner/repo`）的发布源；未配置为空串（D3）
 */
updateRepo: string, };

export type RecheckLogConfigReply = { 
/**
 * 恒 `true`
 */
ok: true, 
/**
 * log.config 写入失败的原因；没有时 `null`（恒写出）
 */
error: string | null, 
/**
 * 炉石仍需重启（进程创建早于写入）
 */
changed: boolean, 
/**
 * log.config 的路径；取不到 `%LOCALAPPDATA%` 时 `null`（恒写出）
 */
path: string | null, 
/**
 * 所需的最小配置全文（写入失败时「复制配置」给玩家手动粘贴）
 */
config: string, };

export type PickHsInstallDirReply = { ok: boolean, 
/**
 * 失败原因码；成功时 `null`（恒写出）
 */
error: string | null, 
/**
 * 成功时是写进设置的目录；不合格时是选中的原始路径；其余缺省
 */
path?: string, };

export type RotateHttpOverlayTokenReply = { 
/**
 * 恒 `true`
 */
ok: true, 
/**
 * 换 token 之后的完整地址；服务尚未监听时 `null`（恒写出）
 */
url: string | null, 
/**
 * 恒 `null`（恒写出）
 */
error: null, };

export type SkinPickImageReply = { 
/**
 * 恒 `true`
 */
ok: true, url: string, };

export type SkinImportReply = { 
/**
 * 恒 `true`
 */
ok: true, 
/**
 * 恒 `null`（恒写出）
 */
error: null, json: string, 
/**
 * 宿主皮肤闸不收这份文本的原因（非空）；缺省 = 闸收下
 */
issues?: Array<SkinIssueVM>, };

export type UserSkinPreset = { id: string, name: string, createdAt: number, updatedAt: number, };

export type SkinPresetListReply = { schemaVersion: number, presets: Array<UserSkinPreset>, 
/**
 * 恒 `true`
 */
ok: true, };

export type SkinPresetSelectionReply = { preset: UserSkinPreset, 
/**
 * 槽内的皮肤 JSON
 */
json: string, 
/**
 * 槽内底图的渲染层 URL；无底图时为空串
 */
image: string, 
/**
 * 恒 `true`
 */
ok: true, };

export type SkinPresetRenameReply = { 
/**
 * 恒 `true`
 */
ok: true, preset: UserSkinPreset, };

export type StateStreamSubscribed = { ok: boolean, format: number, };

export type UiModeSource = "onboarding" | "settings";

export type CounterSide = "mine" | "opp";

export type CounterModeOverride = { id: SpecialCounterId, side: CounterSide, vis: CounterVis, };

export type SetUiModeRequest = { mode: UiMode, source: UiModeSource, 
/**
 * 渲染层本会话已发出、尚未回流的「第 4 步预览完成」写入（TS `markedPreview`）；只在 `onboarding` 时读
 */
previewDone?: boolean, 
/**
 * 计数器表的待确认写入层（IR-E-22）；缺省为空
 */
pendingCounterModes: Array<CounterModeOverride>, };

export type SetUiModeReply = { ok: true, 
/**
 * 「恢复上次设置」快照超过 16 KB、这次没存（渲染层据此提示 `toast.snapshotTooLarge`）
 */
snapshotSkipped: boolean, 
/**
 * 设置已落盘、但没生效的副作用名（同 `IpcApplied.applyErrors`）
 */
applyErrors?: Array<string>, };

export type SettingsSnapshotKind = "mode" | "skin";

export type RestorePrevSettingsRequest = { kind: SettingsSnapshotKind, };

export type RestorePrevSettingsReply = { ok: true, 
/**
 * 写回了快照（渲染层据此 toast `toast.saved`）；`false` = 这一类没有可恢复的键，或整份补丁已被更晚到达的写覆盖
 */
restored: boolean, 
/**
 * 设置已落盘、但没生效的副作用名（同 `IpcApplied.applyErrors`）
 */
applyErrors?: Array<string>, 
/**
 * 快照里的 `skinAdvancedJson` 没过宿主皮肤闸、被摘掉的原因（该键没写，同 `IpcApplied.skinIssues`）；缺省 = 没摘
 */
skinIssues?: Array<SkinIssueVM>, };

export type TwitchAuthAction = "start" | "status" | "open" | "cancel" | "disconnect";

export type TwitchAuthPhase = "idle" | "waiting" | "success" | "expired" | "denied" | "error";

export type TwitchAuthRequest = { action: TwitchAuthAction, };

export type TwitchAuthReply = { 
/**
 * 动作本身是否办成（`open` 没开成、`start` 没拿到设备码时为 `false`，原因码在 `error`）
 */
ok: boolean, phase: TwitchAuthPhase, 
/**
 * 等待中：用户要在 Twitch 页面输入的代码
 */
userCode?: string, 
/**
 * 等待中：Twitch 授权页地址（只作展示；打开走 `open` 动作）
 */
verificationUri?: string, 
/**
 * 等待中：设备码剩余有效秒数
 */
expiresIn?: number, 
/**
 * 原因码：`no-client-id`（本构建没配 Twitch 应用 ID）/ `network` / `http` / `bad-reply` / `not-waiting` /
 * `open` / `write` / `secret`；`phase = error` 时也带
 * 续期线程记在流程槽的授权故障（`phase = error`）：`revoked`（refresh token 被撤销，令牌已清）/
 * `refresh-lost`（续期后记录没存下，令牌到期后要重新连接）
 */
error?: string, 
/**
 * 凭据管理器里有可续期的 Twitch 令牌（经本流程取得，过期前宿主自动续）
 */
autoRefresh: boolean, };
