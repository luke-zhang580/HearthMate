// 本文件由 ts-rs 从 Rust 契约类型生成（D-1），不要手改。
// 重新生成：HM_TS_BLESS=1 cargo test -p hm-app --test ts_contract（生成物与提交内容不一致时该测试失败）。
// 酒馆战棋：英雄行、阵容、面板与随从池

import type { CardLiteVM } from './cards.js';
import type { PanelAlertVM } from './deckPanel.js';
import type { SessionBgBucket, UiText } from './state.js';

export type BgBoardCardVM = { cardId: string, name: string, 
/**
 * 费用（必填；战绩快照里同名字段是可选）
 */
cost: number, atk?: number, health?: number, };

export type BgBoardSnapVM = { turn: number, cards: Array<BgBoardCardVM>, };

export type BgDuoBoardVM = { heroCardId?: string, heroName?: string, board: BgBoardSnapVM, };

export type BgCardRefVM = { cardId: string, name: string, };

export type BgDuoBoardsVM = { myTeammate?: BgDuoBoardVM, oppTeammate?: BgDuoBoardVM, };

export type BgHpCurvePointVM = { turn: number, mine: number, opp?: number, };

export type BgOppMmrVM = { name: string, rating: number, rank?: number, 
/**
 * B9：只按 `#` 前昵称匹配上，UI 必须标「疑似」
 */
approx?: boolean, };

export type BgTierUpVM = { tier: number, turn: number, };

export type BgHeroPickVM = { heroCardId: string, name: string, 
/**
 * Firestone 公开统计：场均名次（可选）
 */
avgPlace?: number, 
/**
 * Firestone 公开统计：前四率百分比 0–100（可选）
 */
top4Pct?: number, 
/**
 * Firestone 公开统计：冠军率百分比 0–100（可选）
 */
top1Pct?: number, 
/**
 * Firestone 公开统计样本量
 */
cloudN?: number, };

export type BgHeroVM = { heroCardId: string, name: string, 
/**
 * 展示用剩余生命（HEALTH − DAMAGE，不含护甲）
 */
health: number, armor: number, techLevel?: number, place?: number, 
/**
 * 当前本地玩家；用于重摆时选择正确英雄/等级/生命
 */
isMine?: boolean, isNextOpponent?: boolean, isLastCombatOpponent?: boolean, lastBoard?: Array<BgBoardCardVM>, 
/**
 * 与该英雄的交手阵容历史（最近若干次）
 */
boards?: Array<BgBoardSnapVM>, 
/**
 * 该英雄已获得的饰品（若日志可见）
 */
trinkets?: Array<BgCardRefVM>, 
/**
 * 酒馆升级时机（等级升高时的回合）
 */
tierUps?: Array<BgTierUpVM>, avgPlace?: number, top4Pct?: number, top1Pct?: number, cloudN?: number, 
/**
 * Duo：我方队友那一行（IR-B-07）
 */
isTeammate?: boolean, };

export type BgOfferKind = "trinket" | "darkGift";

export type BgOfferCandidateVM = { cardId: string, name: string, 
/**
 * 统计口径 id：饰品 = 饰品 cardId；黑暗赠礼 = 礼品法术 cardId（识别不出时缺省）
 */
statId?: string, 
/**
 * 黑暗赠礼：礼品名（识别不出时缺省）
 */
giftName?: string, 
/**
 * Firestone 公开统计：选取后的平均名次（云统计开关下才有）
 */
cloudAvgPlace?: number, 
/**
 * Firestone 公开统计：选取率百分比 0–100
 */
cloudPickPct?: number, 
/**
 * Firestone 公开统计样本量
 */
cloudN?: number, 
/**
 * 本机战绩（同模式）：它出现在候选里的次数
 */
myOffered?: number, 
/**
 * 本机战绩（同模式）：选了它的次数
 */
myPicked?: number, 
/**
 * 本机战绩（同模式）：选了它的那几局的平均名次（有名次的局才计）
 */
myAvgPlace?: number, };

export type BgOfferVM = { kind: BgOfferKind, candidates: Array<BgOfferCandidateVM>, };

export type BgVM = { heroes: Array<BgHeroVM>, 
/**
 * 上次战斗开始时我方场上随从快照
 */
myCombatBoard?: BgBoardSnapVM, 
/**
 * Duo 队友与对方队友的冻结盘面
 */
duoBoards?: BgDuoBoardsVM, 
/**
 * 本局异常（开局进入 PLAY/SETASIDE 的异常实体）
 */
anomaly?: BgCardRefVM, 
/**
 * 我方已获得饰品
 */
myTrinkets?: Array<BgCardRefVM>, 
/**
 * 本局已见随从种族集合（渐进近似）
 */
seenRaces?: Array<string>, 
/**
 * 本局可用部落（内存侧车 GameState.AvailableRaces；B3-07 起日志侧不再给，侧车关闭时缺省）
 */
availableRaces?: Array<string>, 
/**
 * 差一张三连（场+手，不含商店）
 */
triplesNear?: Array<BgCardRefVM>, 
/**
 * 当前金币（RESOURCES，仅战棋）
 */
gold?: number, 
/**
 * 下回合金币净调整：`BACON_PLAYER_EXTRA_GOLD_NEXT_TURN` − `BACON_PLAYER_OVERDRAWN_GOLD_NEXT_TURN`（B3-16；两个都没有时缺省）
 */
goldNext?: number, bloodGemAtk?: number, bloodGemHealth?: number, 
/**
 * 本局英雄有效生命曲线（按回合）
 */
hpCurve?: Array<BgHpCurvePointVM>, 
/**
 * 酒馆商店随从：商店阶段座位新进 PLAY 的随从；内存侧车读到商店时以内存为准
 */
shop?: Array<CardLiteVM>, 
/**
 * 官方榜命中的对手 MMR；未命中或缺网缺省
 */
oppMmr?: Array<BgOppMmrVM>, 
/**
 * 英雄选择阶段的候选英雄（叠云端 avgPlace/top4/top1）
 */
heroPicks?: Array<BgHeroPickVM>, 
/**
 * WP-4C（F1-07）：饰品 / 黑暗赠礼选择时刻的候选与统计；选择窗口关闭即缺省
 */
offer?: BgOfferVM, 
/**
 * Duo 局（名次是队伍名次、前二为胜，IR-B-07）；单人局缺省
 */
isDuo?: boolean, };

export type BgPoolMinionVM = { cardId: string, name: string, races: Array<string>, 
/**
 * B1：**我方当前占用**的份数（金卡算 3），不是「本局见过的份数」
 */
seen?: number, 
/**
 * 份数表未知（表外等级）或口径不可信（见 remainingDoubt）时缺省
 */
remaining?: number, };

export type BgPoolTierVM = { tier: number, minions: Array<BgPoolMinionVM>, };

export type BgPoolRemainingDoubt = "duo";

export type BgPoolVM = { tiers: Array<BgPoolTierVM>, remainingDoubt?: BgPoolRemainingDoubt, };

export type BgPinKind = "minion" | "race";

export type BgPinOp = "toggle" | "remember";

export type BgSubChipKind = "turn" | "tier" | "gold";

export type BgPlaceTone = "top1" | "top4" | "bottom";

export type BgCombatSide = "mine" | "myTeammate" | "opp" | "oppTeammate";

export type BgKvRowVM = { key: UiText, value: UiText, };

export type BgKvTipVM = { title: UiText, rows: Array<BgKvRowVM>, };

export type BgPinsVM = { 
/**
 * 置顶随从（根 id：剥 CORE_ / VAN_ 与金色 _G），按置顶顺序
 */
minions: Array<string>, 
/**
 * 置顶种族（战棋部落口径：MECHANICAL 记成 MECH），按置顶顺序
 */
races: Array<string>, 
/**
 * 「记住置顶」开着：上面两份来自设置（跨局）；关着时来自宿主内存里的本局置顶
 */
remember: boolean, };

export type BgRaceChipVM = { 
/**
 * 种族原名（随从池筛选的取值）
 */
race: string, 
/**
 * 显示名：`race.<race>`，字典里没有时写原名
 */
text: UiText, 
/**
 * 该种族被置顶（随从池 chip 挂 `.pinned`；部落条恒 false）
 */
pinned: boolean, };

export type BgSubChipVM = { kind: BgSubChipKind, text: UiText, 
/**
 * 保留优先级：放不下时从小的开始摘（回合 1 < 酒馆 2 < 金币 3）
 */
prio: number, };

export type BgTribesVM = { 
/**
 * 标签：权威 `bg.tribes`，推导 `bg.races`
 */
label: UiText, 
/**
 * 推导口径的说明（`bg.racesApprox`），标签与整行都挂；权威口径缺省
 */
tip?: UiText, 
/**
 * 按已见随从推导（行挂 `.approx`）
 */
approx: boolean, 
/**
 * 部落 chips，按名字排序（白名单外的不出，`ALL` 不出）
 */
races: Array<BgRaceChipVM>, };

export type BgShopChipVM = { cardId: string, name: string, 
/**
 * 补齐「差一张三连」（挂 `.want`）
 */
want: boolean, 
/**
 * 置顶命中（挂 `.pinned`）：随从本身被置顶为 minion，它的种族被置顶为 race；都没有时缺省
 */
pin?: BgPinKind, 
/**
 * 提示：`bg.shopTriple` 与 `bg.pin.shopMinion` / `bg.pin.shopRace` 以 ` · ` 连接；都没有时缺省
 */
tip?: UiText, };

export type BgEnvVM = { 
/**
 * 部落条；没有可显示的部落时缺省
 */
tribes?: BgTribesVM, 
/**
 * 商店 chips；空 = 商店行不出
 */
shop: Array<BgShopChipVM>, 
/**
 * 对手 MMR 一行（`bg.oppMmr`，只按昵称匹配上的套 `misc.withNote` 标疑似），` · ` 连接；无数据时缺省
 */
oppMmr?: UiText, };

export type BgHpCurveVM = { 
/**
 * 我方折线的 points
 */
minePoints: string, 
/**
 * 对手折线的 points；任何一个回合都没有对手值时缺省（不画对手线、图例不出对手项）
 */
oppPoints?: string, 
/**
 * 图例「我方」项（`bg.myBoard` + 最新值）
 */
mineLegend: UiText, 
/**
 * 图例「对手」项（`bg.oppBoard` + 最新的对手值）；没有对手线时缺省
 */
oppLegend?: UiText, 
/**
 * 键值表：标题 `bg.hpCurve`，最近 8 个回合 [回合标签, 「我方 / 对手」或「我方」]
 */
tip: BgKvTipVM, };

export type BgHeroPickRowVM = { heroCardId: string, name: string, 
/**
 * 「场均 · 前四 · 冠军 · 样本」；没有云端场均时写 `bg.heroPickNoData`
 */
stat: UiText, };

export type BgOfferRowVM = { cardId: string, 
/**
 * 名字，同时是悬停全文（黑暗赠礼：`名字 · 礼品名`，礼品认不出写 `bg.offer.giftUnknown`）
 */
label: UiText, 
/**
 * 云端一栏（关 / 无数据 / `Firestone · 场均 · 选取率 · 样本 · 样本少`）
 */
cloud: UiText, 
/**
 * 本机一栏（没见过 / 不足 3 次只报次数 / `本机 · 场均 · 选取率 · 次数`）
 */
mine: UiText, 
/**
 * 本机一栏没见过或不足 3 次（挂 `.low`）
 */
mineLow: boolean, };

export type BgOfferPanelVM = { kind: BgOfferKind, 
/**
 * 标题：`bg.offer.trinket` / `bg.offer.darkGift`
 */
title: UiText, 
/**
 * 标题提示：云统计开 = `bg.offer.hint{mmr,time}`，关 = `bg.offer.hintCloudOff`
 */
hint: UiText, rows: Array<BgOfferRowVM>, };

export type BgPlaceVM = { tone: BgPlaceTone, 
/**
 * `matches.bgPlace{n}`
 */
tip: UiText, };

export type BgHeroTierVM = { 
/**
 * 最近一次升本的游戏回合（胶囊右侧小字）；没升过时缺省
 */
lastUpRound?: number, 
/**
 * 提示：标题 `bg.tier{n}`；升过本时带全部历史 [`T<档>`, `bg.turnLabel{n}`]
 */
tip: BgKvTipVM, };

export type BgHeroCloudVM = { 
/**
 * `cloud.avgPlace{n: 两位小数}`
 */
text: UiText, 
/**
 * 「前四 · 冠军 · 样本 · 切片」以 ` · ` 连接（前四 / 冠军只在有限数时出）
 */
tip: UiText, };

export type BgRecentBoardVM = { 
/**
 * `bg.heroes[i].boards` 的下标
 */
index: number, 
/**
 * `bg.turnLabel{n: 游戏回合}`
 */
label: UiText, };

export type BgHeroBoardVM = { 
/**
 * 最新一次阵容：缺省 = 画 `lastBoard`；有值 = 画 `boards[latest]`（lastBoard 为空时取回合最大的那份）
 */
latest?: number, 
/**
 * 最近几次的历史（随从名以 ` · ` 连接，空盘写「—」）
 */
recent: Array<BgRecentBoardVM>, 
/**
 * 交手次数 `bg.encounters{n}`
 */
encounters: UiText, };

export type BgHeroRowVM = { heroCardId: string, 
/**
 * 名次 tile；名次未解析时缺省（不建 tile）
 */
place?: BgPlaceVM, 
/**
 * 血量文案：有护甲写 `生命+护甲`，否则只写生命
 */
hpText: string, 
/**
 * 有效生命（生命 + 护甲）低于 15（挂 `.low`）
 */
hpLow: boolean, 
/**
 * 酒馆等级胶囊；等级未知时缺省
 */
tier?: BgHeroTierVM, 
/**
 * 云端场均胶囊；没有有限的场均时缺省
 */
cloud?: BgHeroCloudVM, 
/**
 * 已获得饰品名（` · ` 连接），整行与名字的键值提示用（键 `bg.trinkets`，标题是英雄名）；没有时缺省
 */
trinkets?: string, 
/**
 * 悬停展开的交手阵容
 */
board?: BgHeroBoardVM, };

export type BgCombatColumnVM = { side: BgCombatSide, 
/**
 * 列标题：`bg.myBoard` / `bg.myTeammateBoard · 英雄名` / `bg.oppBoard · 英雄名` / `bg.oppTeammateBoard · 英雄名`，
 * 盘面带回合时再接 ` · bg.turnLabel{n}`
 */
title: UiText, };

export type BgLastCombatVM = { 
/**
 * 对手那一列的盘面（最近交手 → 下个对手 → 任一有盘英雄 → lastBoard）；都没有时缺省（列照出、写「—」）
 */
oppBoard?: BgBoardSnapVM, 
/**
 * 列，页面顺序：我方、我方队友、对手、对手队友（Duo 队友列只在有冻结盘面时出）
 */
columns: Array<BgCombatColumnVM>, };

export type BgSessionMetricVM = { 
/**
 * 文案键：单人 `session.bgAvg` / `bgTop1` / `bgTop4` / `bgRating`，Duo `session.duoAvg` / `duoTop1` / `duoTop2` / `duoRating`
 */
labelKey: string, 
/**
 * 值（JS `String(n)`；段位变化带正号）
 */
value: string, 
/**
 * 键文案是带 `{n}` 占位的行内短句：键值表的键去掉 `{n}` 与句尾的 `×` 再修剪（空串时回退原文；TS `overlayBg/session.ts`
 * 的 `label`、`overlayHud.ts` 的 `tLabel`）；同 [`crate::deck_panel::SessionPillRowVM::label_template`]（r13 追加，恒 `true`）
 */
labelTemplate?: boolean, };

export type BgSessionLineVM = { bucket: SessionBgBucket, 
/**
 * 行内文案（有值的几项以 ` · ` 连接）
 */
text: UiText, 
/**
 * 有值的几项（页面顺序），键值表逐行（标题 `session.title`）
 */
metrics: Array<BgSessionMetricVM>, 
/**
 * 名次分布（`1×2 · 3×1`），只进键值表（键 `session.bgPlaces`）；全 0 / 缺省时缺省
 */
places?: string, };

export type BgPoolPinnedVM = { 
/**
 * 该随从所在的酒馆等级（行的宝石）
 */
tier: number, 
/**
 * 池里的原 cardId
 */
cardId: string, };

export type BgPoolPanelVM = { 
/**
 * 种族筛选 chips（池里出现过的种族原名，按名字排序；「全部」按钮不在内），`pinned` = 该种族被置顶
 */
races: Array<BgRaceChipVM>, 
/**
 * 「已置顶」分组；空 = 不出分组
 */
pinned: Array<BgPoolPinnedVM>, 
/**
 * 挂 `.pinned` 的随从行（随从本身或它的任一种族被置顶），池里的原 cardId、池序
 */
pinnedRows: Array<string>, 
/**
 * 图钉按钮按下态（随从本身被置顶），池里的原 cardId、池序
 */
pinnedMinions: Array<string>, };

export type BgPanelVM = { 
/**
 * 头部胶囊（页面顺序：回合、酒馆、金币）
 */
sub: Array<BgSubChipVM>, 
/**
 * 金币胶囊的说明（金币 · 下回合额外 · 血宝石）；没有金币时缺省
 */
goldTip?: UiText, 
/**
 * 环境区；异常 / 饰品 / 部落 / 三连 / 血线 / 商店 / MMR 全无时缺省（整块不出）
 */
env?: BgEnvVM, 
/**
 * 生命曲线行；没有曲线时缺省
 */
hpCurve?: BgHpCurveVM, 
/**
 * 选人阶段候选表；没有候选时缺省
 */
heroPicks?: Array<BgHeroPickRowVM>, 
/**
 * 饰品 / 黑暗赠礼候选块
 */
offer?: BgOfferPanelVM, 
/**
 * 英雄行（与 `bg.heroes` 逐下标对齐；英雄列表为空时渲染层画等待卡）
 */
heroes: Array<BgHeroRowVM>, 
/**
 * 「上次战斗」区块
 */
lastCombat?: BgLastCombatVM, 
/**
 * 「今日战棋」一行
 */
session?: BgSessionLineVM, 
/**
 * 生效的置顶
 */
pins: BgPinsVM, 
/**
 * 随从池的置顶 / 种族派生；本帧没有随从池时缺省
 */
pool?: BgPoolPanelVM, 
/**
 * 告警行（IR-F-07，TS `overlayBg.ts` `renderBgAlert`，`#bg-alert`）：「整局视图可能不可信」三条——本地玩家未解析（err）/
 * 追赶丢事件（warn）/ 日志摄入异常（err），口径与卡组面板告警行的同名三条单源（`ingestAlertKeys`），已按紧要程度排好
 *（渲染层同卡组面板：上行第一条、其余计入「+n」）；一条都没有时缺省 = 收起告警行（r13 追加，NEW-r10-panels-06）
 */
alerts?: Array<PanelAlertVM>, };

export type BgPinRequest = { op: BgPinOp, 
/**
 * toggle：置顶哪一类
 */
kind?: BgPinKind, 
/**
 * toggle：随从 cardId（金卡 / CORE_ 前缀按根 id 归一）或种族名（MECHANICAL 记成 MECH）
 */
id?: string, 
/**
 * remember：打开 / 关掉「记住置顶」
 */
on?: boolean, };

export type BgPinReply = { ok: true, 
/**
 * 这次之后生效的置顶：宿主写完后在设置串行闸内重读的「提交时快照」，与随后那一帧的 `bgPanel.pins` 同口径（同键被更晚
 * 到达的写覆盖时即那次写的值，r13）
 */
pins: BgPinsVM, 
/**
 * 设置已落盘、但没生效的副作用名（同 `IpcApplied.applyErrors`）
 */
applyErrors?: Array<string>, };
