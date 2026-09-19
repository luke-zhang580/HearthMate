/**
 * Firestone 官方战棋战斗模拟封装（@firestone-hs/simulate-bgs-battle，MIT）。
 * 简化引擎 `bgSim` 作兜底；本模块优先，任何异常/未就绪返回 null。
 *
 * 【包 API 形状】（以 1.1.x 实际导出为准）
 * - `simulateBattle(battleInfo, cards, cardsData)` → Generator<SimulationResult>
 * - 需 `AllCardsService`（@firestone-hs/reference-data）+ `CardsData`
 * - 输入：`BgsBattleInfo`（playerBoard / opponentBoard / options / gameState）
 *
 * 【卡数据加载方案 · 最轻】
 * - 不用我们的 CardsDb：缓存字段被裁剪（无 isBaconPool / battlegrounds*DbfId 等），
 *   `CardsData.inititialize` 建池会空，随机召唤类亡语会失真。
 * - 用 `AllCardsService.initializeCardsDb()` 拉 Firestone CDN 完整 ReferenceCard；
 *   成功后写入本地 `firestone-cards-enUS.json`，之后离线优先读缓存。
 * - Worker 内懒加载一次，主进程只做映射 + 派发，避免阻塞 80ms 广播节流。
 *
 * 【结果标记】本模块出口的 SimResult.engine 恒为 'pro'；简化引擎为 'basic'。
 * Solo tracker 先展示 basic 占位（UI 显示「估算中」），pro 完成后覆盖；
 * pro 失败/超时返回 null：Solo 可回退 full basic，Duo 必须隐藏结果，不能伪装 1v1。
 *
 * 【线程治理】worker 超时采用 generation 代次方案：先递增代次使旧线程
 * 全部后续事件失效，terminate 完成后才放行队列，过期结果一律丢弃，
 * 避免新旧线程并存时 inflight 结果串扰（见 armJobTimeout / ensureWorker）。
 *
 * 【请求流】自动模拟（tracker.refreshBgSim）与交互重摆（IPC）是两条独立请求流（B-04）：
 * 「新任务作废旧任务」只在同一条流内生效，各流各有一个排队槽；否则先提交的一方
 * 会被另一条流静默作废（已复现：重摆一次即丢掉正在跑的自动模拟）。
 */

import { Worker } from 'node:worker_threads';
import * as fs from 'node:fs';
import * as path from 'node:path';
import type { BoardEntity } from '@firestone-hs/simulate-bgs-battle/dist/board-entity';
import type { BgsBattleInfo } from '@firestone-hs/simulate-bgs-battle/dist/bgs-battle-info';
import type { BgsBoardInfo } from '@firestone-hs/simulate-bgs-battle/dist/bgs-board-info';
import type { BgsPlayerEntity } from '@firestone-hs/simulate-bgs-battle/dist/bgs-player-entity';
import { setBgSimPlaceholderMode, type SimMinion, type SimResult } from './bgSim';
import { setBgEngineCardIds } from './bgEngineCards';
import { BG_SIM_ITERS } from '../shared/bgView.js';
import { writeFileAtomic } from './fsSafe';

/**
 * 【超时双轨语义 · 交互线】IPC 手动重摆的等待上限：用户在等结果，超过即回退
 * basic。与 DEFAULT_JOB_TIMEOUT_MS（worker 侧硬上限）是两条不同语义的超时线，
 * 数值有意不同，不存在「与 worker 一致」的约束。
 * 由 simulateBattleProRaced 实现：超时只「放弃等待」（排队中出队、执行中结 null
 * 并让迟到结果按 jobId 丢弃），**不** terminate 热 worker（B-05）——终止会丢掉
 * 已加载的 22 MB 卡库，冷启动 1.0–1.2 s 纯属浪费；单次作业实测远短于 2.5 s，
 * 真正卡死只由 DEFAULT_JOB_TIMEOUT_MS 兜底线回收。
 */
export const BG_SIM_PRO_TIMEOUT_MS = 2500;

/** B8：迭代数单源在 shared/bgView（渲染层标题的「· N 次」用同一个值） */
const DEFAULT_ITERS = BG_SIM_ITERS;
/** B6：引擎生成器的 yield 间隔 = worker 侧的取消检查粒度（2000 次约 8 个检查点） */
export const BG_SIM_CANCEL_CHECK_ITERS = 250;
/** 缺省英雄（无英雄快照时占位；英雄技能/任务未建模） */
const DEFAULT_HERO = 'TB_BaconShop_HERO_08';
const DEFAULT_HP = 40;
const CARDS_CACHE_NAME = 'firestone-cards-enUS.json';
/**
 * 【超时双轨语义 · 兜底线】worker 侧单作业硬上限：防 promise/线程挂死的最后
 * 防线，略高于引擎 maxAcceptableDuration（60s）。自动模拟（tracker.refreshBgSim）
 * 不设交互超时，仅由本上限兜底；交互路径的 2.5s 见 BG_SIM_PRO_TIMEOUT_MS。
 */
export const DEFAULT_JOB_TIMEOUT_MS = 90_000;

/**
 * 官方引擎已实现战斗语义的异常白名单（2026-08-15 核实自
 * @firestone-hs/simulate-bgs-battle dist 源码，引擎按这些 cardId 显式分支）：
 * - BG27_Anomaly_100 / 800 / 801：随从池过滤（cards-data），801 另影响亡语召唤
 * - BG27_Anomaly_504 / 802：战吼/亡语结算分支（802 = 双倍战吼与亡语）
 * - BG27_Anomaly_560 / 726：开战动作处理器分支
 * - BG31_Anomaly_112：无种族局的部落回退（utils）
 * - BG33_Anomaly_005：伙伴（Buddy）启用分支
 * 名单之外的异常无法确认引擎支持度 → tracker 按 Dark Gift 先例 fail-close
 * （隐藏概率 + 原因标签 'anomaly'），绝不带着未建模的异常出伪精确概率。
 * 【赛季维护】新异常上线时：先在引擎源码核实分支再入名单，宁缺勿滥。
 */
export const BG_SIM_PRO_SUPPORTED_ANOMALIES: ReadonlySet<string> = new Set([
  'BG27_Anomaly_100',
  'BG27_Anomaly_504',
  'BG27_Anomaly_560',
  'BG27_Anomaly_726',
  'BG27_Anomaly_800',
  'BG27_Anomaly_801',
  'BG27_Anomaly_802',
  'BG31_Anomaly_112',
  'BG33_Anomaly_005',
]);

/** 异常是否在官方引擎白名单内；名单外一律 fail-close（见 BG_SIM_PRO_SUPPORTED_ANOMALIES） */
export function isBgSimProSupportedAnomaly(cardId: string): boolean {
  return BG_SIM_PRO_SUPPORTED_ANOMALIES.has(cardId);
}

export interface SimProContext {
  myHero?: string;
  oppHero?: string;
  myTier?: number;
  oppTier?: number;
  /** 当前有效生命（生命 + 护甲）；缺省时只用于胜率，不对外宣称致死率 */
  myHealth?: number;
  oppHealth?: number;
  currentTurn?: number;
  numberOfPlayersAlive?: number;
  damageCapKnown?: boolean;
  /**
   * 本局异常 cardId（P0-2）：填入引擎 gameState.anomalies。
   * 调用方（tracker）负责只传白名单内的异常；名单外应整体 fail-close 而非降级传入。
   */
  anomalies?: string[];
  /**
   * 本局可用部落（@firestone-hs/reference-data Race 整型）。
   * 空/未知不传：引擎 CardsData.isValidTribe 把空数组与 undefined 都当「全落」。
   */
  validTribes?: readonly number[];
  myTeammate?: {
    board: SimMinion[];
    hero?: string;
    tier?: number;
    health?: number;
    extras?: SimSideExtras;
  };
  oppTeammate?: {
    board: SimMinion[];
    hero?: string;
    tier?: number;
    health?: number;
    extras?: SimSideExtras;
  };
  /** D5：我方增强输入（英雄技能/任务奖励/手牌/血宝石）；缺省时输入与旧版完全一致 */
  myExtras?: SimSideExtras;
  /** D5：对手增强输入（手牌日志不可见，通常无 hand） */
  oppExtras?: SimSideExtras;
  /**
   * 要一条样本回放（引擎 includeOutcomeSamples）。
   * 代价是引擎在主循环结束后额外重跑若干场（每种已出现的结局各录一条即停，
   * 上限 500，实测通常个位数），因此只在真要展示样本的路径上打开。
   */
  includeSamples?: boolean;
}

/**
 * 单侧模拟增强输入（D5，全部日志来源、fail-safe）：
 * 读不到的项缺省即可——buildPlayer 对缺省项零改动，保持既有 fail-close 行为。
 * 注意 startOfCombatDone=true：开战型英雄技能已在冻结盘面里结算，引擎不会重放；
 * 这里的收益主要在战斗中持续生效的技能/任务与 cards-in-hand 类结算。
 */
export interface SimSideExtras {
  heroPower?: { cardId: string; used: boolean };
  questRewards?: string[];
  /** 手牌（仅我方可见）；随从用卡库基础身材，手牌内 buff 日志不可见 */
  hand?: SimMinion[];
  /** 血宝石加成（BACON_BLOODGEMBUFF* 标签；引擎 globalInfo 口径为超出 1/1 的加值） */
  bloodGem?: { atk: number; health: number };
  /**
   * B2：该侧饰品。调用方必须只传引擎 cardMappings 里有实现的饰品（见 bgEngineCards），
   * 未建模的饰品应整局 fail-close 而不是悄悄丢弃——丢弃会让胜率看着精确却系统性偏乐观。
   * scriptDataNum1 取日志 TAG_SCRIPT_DATA_NUM_1（如储蓄型饰品的累计值），读不到即 0。
   */
  trinkets?: { cardId: string; scriptDataNum1?: number }[];
  /**
   * B5：引擎全局计数（`BgsPlayerGlobalInfo` 子集）。只填日志可得的项，其余留空由引擎按 0 处理。
   * 血宝石加成仍走 bloodGem，避免两处口径。
   */
  globalInfo?: BgsPlayerGlobalInfoPatch;
}

/**
 * 可从日志推导的引擎全局计数子集（B5）。刻意不铺满引擎的 50 余个字段：
 * 只收「我方出牌流水可数、且引擎确有卡牌读取」的几项，猜不到的宁可留 0。
 */
export type BgsPlayerGlobalInfoPatch = Pick<
  NonNullable<BgsPlayerEntity['globalInfo']>,
  | 'BloodGemAttackBonus'
  | 'BloodGemHealthBonus'
  | 'TavernSpellsCastThisGame'
  | 'TavernSpellsCastThisTurn'
  | 'CardsPlayedThisTurn'
  | 'ElementalsPlayedThisTurn'
  | 'PiratesPlayedThisGame'
  | 'BeastsSummonedThisGame'
  | 'GoldenMinionsPlayedThisGame'
  | 'MagnetizedThisGame'
>;

/** 单侧最多带入引擎的饰品数（游戏内上限 2，留冗余防日志异常撑大消息体） */
const MAX_SIM_TRINKETS = 4;

let cacheDir = path.join(process.cwd(), '.hm-bg-sim-cache');
/** 默认关闭：避免单测里 tracker 无意义拉卡/起 worker；main 启动时开启 */
let proEnabled = false;
let shuttingDown = false;
let nextJobId = 0;
/**
 * 请求流（B-04）：'auto'=tracker 自动模拟，'interactive'=IPC 手动重摆 / 最佳站位。
 * 「新任务作废旧任务」与排队槽都按流分组，两条流互不作废。
 */
export type SimStream = 'auto' | 'interactive';
/** 各流当前生效任务 id；同流内更新时旧任务结果丢弃 */
const activeJobByStream = new Map<SimStream, number>();
/** jobId → 所属流（settle 时查同流 active） */
const jobStream = new Map<number, SimStream>();
/** worker 正在执行的作业 id；0=空闲。兜底超时只回收仍在执行的那一个作业 */
let runningJobId = 0;
let worker: Worker | null = null;
let workerBusy = false;
/**
 * worker 代次。不变量：任何「放弃」一个 worker 的路径（超时终止 / 崩溃 /
 * shutdown）都必须先递增代次；每个 worker 的事件回调闭包记住自己的代次，
 * 与当前代次不符的事件一律视为过期 → 旧线程迟到的结果不可能串扰新任务。
 */
let workerGeneration = 0;
let jobTimeoutMs = DEFAULT_JOB_TIMEOUT_MS;
interface QueuedJob {
  jobId: number;
  battleInfo: BgsBattleInfo;
  resolve: (r: SimResult | null) => void;
}
/** 每条流一个排队槽：同流新任务顶掉旧的排队任务，不同流互不影响（B-04） */
const queued = new Map<SimStream, QueuedJob>();
/** 出队优先级：用户正在等的交互流优先 */
const STREAM_FLUSH_ORDER: readonly SimStream[] = ['interactive', 'auto'];
const inflight = new Map<number, (r: SimResult | null) => void>();
const jobTimers = new Map<number, ReturnType<typeof setTimeout>>();

/** 由 main 在启动时注入 userData/cards，便于与 CardsDb 同目录缓存 */
export function setBgSimProCacheDir(dir: string): void {
  cacheDir = dir;
}

export function setBgSimProEnabled(on: boolean): void {
  proEnabled = on;
  // 双轨成本：pro 可用时 basic 只作「估算中」即时占位，缺省迭代数联动降低
  setBgSimPlaceholderMode(on);
}

/** 测试可注入更短超时；生产保持默认 */
export function setBgSimProJobTimeoutMs(ms: number): void {
  jobTimeoutMs = Math.max(1, ms | 0);
}

export function getBgSimProCardsCachePath(): string {
  return path.join(cacheDir, CARDS_CACHE_NAME);
}

/**
 * SimMinion → BoardEntity。
 * enchantCardIds 映射为 { cardId, timing }；未知 id 引擎按 cardMappings 查找失败即跳过（不抛）。
 * 无附魔时保持 []。
 */
export function simMinionToBoardEntity(
  m: SimMinion,
  entityId: number,
  friendly: boolean,
): BoardEntity {
  const atk = Math.max(0, m.atk | 0);
  const health = Math.max(0, m.health | 0);
  return {
    entityId,
    cardId: m.cardId || '',
    attack: atk,
    health,
    maxHealth: health,
    maxAttack: atk,
    // timing 仅用于亡语结算先后；缺日志时间戳时用列表序。未知 cardId 不抛错。
    // B5：tagScriptDataNum1 / 2 逐下标对齐（长度不符时上游已丢弃整份数值数组）。
    // 两个数各自独立判空：血宝石附魔可以只加血不加攻，把 num2 绑在 num1 有值上会漏掉那一档。
    enchantments: (m.enchantCardIds ?? []).slice(0, 8).map((cardId, i) => {
      const n1 = m.enchantScriptNums?.[i];
      const n2 = m.enchantScriptNums2?.[i];
      return {
        cardId,
        timing: i + 1,
        ...(n1 != null && n1 > 0 ? { tagScriptDataNum1: n1 } : {}),
        ...(n2 != null && n2 > 0 ? { tagScriptDataNum2: n2 } : {}),
      };
    }),
    friendly,
    taunt: !!m.taunt,
    divineShield: !!m.divineShield,
    poisonous: !!m.poisonous,
    venomous: !!m.venomous,
    reborn: !!m.reborn,
    // 该版本引擎按 windfury 固定打 2 次且 BoardEntity 无 megaWindfury 字段。
    // 契约（B-19）：带超级风怒的盘面在上游（simProAllowed / tracker proUnsupported）
    // 一律早拒，手牌侧由 sanitizeSimExtras 剥掉该字段；这里不再做「折叠为风怒」
    // 的死映射，避免让读者以为 pro 会以 2 次攻击近似超级风怒。
    windfury: !!m.windfury,
    definitelyDead: false,
    stealth: false,
    cleave: !!m.cleave,
    // 优先真实酒馆等级；旧快照无 techLevel 时退回 cost 兜底
    tavernTier: Math.max(1, (m.techLevel ?? m.cost ?? 0) | 0) || 1,
  };
}

function buildPlayer(
  heroCardId: string | undefined,
  tier: number,
  health: number | undefined,
  friendly: boolean,
  extras?: SimSideExtras,
  allocId?: () => number,
): BgsPlayerEntity {
  const quests = (extras?.questRewards ?? []).filter((id) => !!id).slice(0, 4);
  const hand = (extras?.hand ?? []).slice(0, 10);
  const gem = extras?.bloodGem;
  const trinkets = (extras?.trinkets ?? []).filter((t) => !!t.cardId).slice(0, MAX_SIM_TRINKETS);
  // 血宝石与其余全局计数合成一份：两处来源合并时以显式 bloodGem 为准（单一口径）
  const globalInfo: BgsPlayerGlobalInfoPatch = {
    ...extras?.globalInfo,
    ...(gem
      ? {
          BloodGemAttackBonus: Math.max(0, gem.atk | 0),
          BloodGemHealthBonus: Math.max(0, gem.health | 0),
        }
      : {}),
  };
  return {
    cardId: heroCardId && heroCardId.length > 0 ? heroCardId : DEFAULT_HERO,
    hpLeft: Number.isFinite(health) ? Math.max(0, Number(health) | 0) : DEFAULT_HP,
    tavernTier: Math.max(1, tier | 0) || 1,
    // D5：英雄技能只带 cardId/used，info* 日志不可见填 0（引擎对未知走保守分支）
    heroPowers: extras?.heroPower?.cardId
      ? [
          {
            cardId: extras.heroPower.cardId,
            entityId: allocId?.() ?? 0,
            used: !!extras.heroPower.used,
            info: 0,
            info2: 0,
            info3: 0,
            info4: 0,
            info5: 0,
            info6: 0,
          },
        ]
      : [],
    ...(extras?.heroPower?.cardId ? { heroPowerId: extras.heroPower.cardId } : {}),
    questEntities: [],
    ...(quests.length ? { questRewards: quests } : {}),
    ...(hand.length && allocId
      ? { hand: hand.map((m) => simMinionToBoardEntity(m, allocId(), friendly)) }
      : {}),
    friendly,
    // B2：饰品实体 id 与随从同一发号器，避免与盘面实体撞号让引擎认错宿主
    ...(trinkets.length
      ? {
          trinkets: trinkets.map((t) => ({
            cardId: t.cardId,
            entityId: allocId?.() ?? 0,
            scriptDataNum1: Math.max(0, t.scriptDataNum1 ?? 0),
          })),
        }
      : {}),
    globalInfo,
    // Tracker 冻结的是首攻前实战盘面，开战效果已经结算；禁止官方引擎再次触发。
    startOfCombatDone: true,
  };
}

function buildBoard(
  minions: SimMinion[],
  heroCardId: string | undefined,
  tier: number,
  health: number | undefined,
  friendly: boolean,
  idStart: number,
  extras?: SimSideExtras,
): { board: BgsBoardInfo; nextId: number } {
  let id = idStart;
  const board: BoardEntity[] = [];
  for (const m of minions) {
    if ((m.health | 0) <= 0) continue;
    board.push(simMinionToBoardEntity(m, id++, friendly));
  }
  return {
    board: {
      player: buildPlayer(heroCardId, tier, health, friendly, extras, () => id++),
      board,
      secrets: [],
    },
    nextId: id,
  };
}

/** 构造官方引擎入参（纯函数，供单测） */
export function buildBattleInfo(
  mine: SimMinion[],
  opp: SimMinion[],
  ctx: SimProContext = {},
  iterations: number = DEFAULT_ITERS,
): BgsBattleInfo {
  // 当前引擎在 Duo 主盘为空时会直接结束该侧，忽略仍有随从的 teammateBoard。
  // 将仍能出战的队友完整提升为主盘（连同英雄/等级/生命），原空盘降为 teammate。
  const myPromote =
    !!ctx.myTeammate &&
    !mine.some((minion) => (minion.health | 0) > 0) &&
    ctx.myTeammate.board.some((minion) => (minion.health | 0) > 0);
  const oppPromote =
    !!ctx.oppTeammate &&
    !opp.some((minion) => (minion.health | 0) > 0) &&
    ctx.oppTeammate.board.some((minion) => (minion.health | 0) > 0);
  const myMain = myPromote ? ctx.myTeammate!.board : mine;
  const oppMain = oppPromote ? ctx.oppTeammate!.board : opp;
  // D5：extras 随所属玩家走——Duo 提升队友为主盘时，队友的技能/任务一并提升
  const my = buildBoard(
    myMain,
    myPromote ? ctx.myTeammate!.hero : ctx.myHero,
    myPromote ? (ctx.myTeammate!.tier ?? 1) : (ctx.myTier ?? 1),
    myPromote ? ctx.myTeammate!.health : ctx.myHealth,
    true,
    1,
    myPromote ? ctx.myTeammate!.extras : ctx.myExtras,
  );
  const their = buildBoard(
    oppMain,
    oppPromote ? ctx.oppTeammate!.hero : ctx.oppHero,
    oppPromote ? (ctx.oppTeammate!.tier ?? 1) : (ctx.oppTier ?? 1),
    oppPromote ? ctx.oppTeammate!.health : ctx.oppHealth,
    false,
    my.nextId,
    oppPromote ? ctx.oppTeammate!.extras : ctx.oppExtras,
  );
  const myMateInput = myPromote
    ? {
        board: mine,
        hero: ctx.myHero,
        tier: ctx.myTier,
        health: ctx.myHealth,
        extras: ctx.myExtras,
      }
    : ctx.myTeammate;
  const oppMateInput = oppPromote
    ? {
        board: opp,
        hero: ctx.oppHero,
        tier: ctx.oppTier,
        health: ctx.oppHealth,
        extras: ctx.oppExtras,
      }
    : ctx.oppTeammate;
  const myTeammate = myMateInput
    ? buildBoard(
        myMateInput.board,
        myMateInput.hero,
        myMateInput.tier ?? 1,
        myMateInput.health,
        true,
        their.nextId,
        myMateInput.extras,
      )
    : undefined;
  const oppTeammate = oppMateInput
    ? buildBoard(
        oppMateInput.board,
        oppMateInput.hero,
        oppMateInput.tier ?? 1,
        oppMateInput.health,
        false,
        myTeammate?.nextId ?? their.nextId,
        oppMateInput.extras,
      )
    : undefined;
  return {
    playerBoard: my.board,
    opponentBoard: their.board,
    ...(myTeammate ? { playerTeammateBoard: myTeammate.board } : {}),
    ...(oppTeammate ? { opponentTeammateBoard: oppTeammate.board } : {}),
    options: {
      numberOfSimulations: Math.max(1, iterations | 0),
      skipInfoLogs: true,
      includeOutcomeSamples: ctx.includeSamples === true,
      // B6：引擎只在这些中间点 yield；为 0 就没有任何取消检查点，作废的任务也要跑满。
      // 取值是「取消粒度」与「每次 yield 的 updateSimulationResult 开销」的折中。
      intermediateResults: BG_SIM_CANCEL_CHECK_ITERS,
      // 静音引擎自带的超时长警告。引擎把 hide 标志与 60s 早停绑在同一条件上，
      // 因此这里的 maxAcceptableDuration 不会真正截断；实际上限是下方 90s worker 超时。
      hideMaxSimulationDurationWarning: true,
      maxAcceptableDuration: 60_000,
      applyDamageCap: ctx.damageCapKnown === true,
    },
    gameState: {
      currentTurn: Math.max(1, ctx.currentTurn ?? 1),
      // 异常入引擎（P0-2）：引擎按 cardId 分支（池过滤/战吼亡语/开战动作等）。
      // 去空去重防御；一局至多 1~2 个，截断到 4 防异常输入撑大消息体。
      anomalies: [...new Set((ctx.anomalies ?? []).filter((id) => !!id))].slice(0, 4),
      // 可用部落：只在非空时写入。空数组与 undefined 在 CardsData.isValidTribe
      // 都是「全落」，但空数组易被误读成「无部落」，故保持缺省。
      ...(ctx.validTribes && ctx.validTribes.length ? { validTribes: [...ctx.validTribes] } : {}),
      ...(ctx.numberOfPlayersAlive != null
        ? { numberOfPlayersAlive: Math.max(1, ctx.numberOfPlayersAlive | 0) }
        : {}),
    },
  };
}

function settleJob(jobId: number, result: SimResult | null): void {
  const t = jobTimers.get(jobId);
  if (t) {
    clearTimeout(t);
    jobTimers.delete(jobId);
  }
  if (runningJobId === jobId) runningJobId = 0;
  const resolve = inflight.get(jobId);
  inflight.delete(jobId);
  const stream = jobStream.get(jobId);
  jobStream.delete(jobId);
  if (!resolve) return;
  // 同流内已被更新的任务：丢弃结果（另一条流的新任务不作废本任务，B-04）
  if (stream && jobId !== activeJobByStream.get(stream)) resolve(null);
  else resolve(result);
}

function rejectAll(result: SimResult | null): void {
  for (const id of [...inflight.keys()]) settleJob(id, result);
  for (const job of queued.values()) {
    jobStream.delete(job.jobId);
    job.resolve(null);
  }
  queued.clear();
}

function ensureWorker(): Worker {
  if (worker) return worker;
  shuttingDown = false;
  const workerPath = path.join(__dirname, 'bgSimPro.worker.js');
  const w = new Worker(workerPath);
  // 本线程的代次；见 workerGeneration 注释的不变量
  const gen = ++workerGeneration;
  worker = w;
  w.on('message', (msg: { type?: string; jobId: number; result: SimResult | null }) => {
    if (msg.type === 'warm') {
      // B2：引擎卡表键集只在预热时回传一次；过期代次的回传同样可用（卡表与线程无关）
      const ids = (msg as { cardIds?: unknown }).cardIds;
      if (Array.isArray(ids) && ids.length) setBgEngineCardIds(ids as string[]);
      return;
    }
    if (gen !== workerGeneration) {
      // 过期代次（已超时终止/被替换）的迟到结果：丢弃，不得覆盖新任务
      settleJob(msg.jobId, null);
      return;
    }
    // 归一 engine 标记：官方引擎结果必须与 basic 占位可区分
    settleJob(msg.jobId, msg.result ? { ...msg.result, engine: 'pro' as const } : null);
    workerBusy = false;
    flushQueue();
  });
  w.on('error', (err) => {
    console.warn('[bgSimPro] worker error', err);
    if (gen !== workerGeneration) return;
    workerGeneration++; // 废弃该代次：其后续 message/exit 全部失效
    worker = null;
    workerBusy = false;
    runningJobId = 0;
    rejectAll(null);
  });
  w.on('exit', (code) => {
    if (!shuttingDown && code !== 0) console.warn('[bgSimPro] worker exit', code);
    if (gen !== workerGeneration) return;
    workerGeneration++;
    worker = null;
    workerBusy = false;
    runningJobId = 0;
    // exit 不一定伴随 error：必须把挂起的 promise 结掉，否则永不 resolve
    rejectAll(null);
  });
  return w;
}

function flushQueue(): void {
  if (workerBusy) return;
  for (const stream of STREAM_FLUSH_ORDER) {
    const job = queued.get(stream);
    if (!job) continue;
    queued.delete(stream);
    dispatch(job.jobId, job.battleInfo, job.resolve);
    return;
  }
}

/**
 * 回收一个疑似卡死的作业（仅 DEFAULT_JOB_TIMEOUT_MS 兜底线调用）：
 * 结 null 并升代次 + terminate。调用方立即拿到 null；Tracker 的 Solo 可回退 basic，
 * Duo 必须 fail-closed。交互超时不走这里（B-05，见 expireJob）。
 */
function expireInflightJob(jobId: number): void {
  settleJob(jobId, null);
  // 视为卡住/放弃。先递增代次使旧线程一切后续事件失效；workerBusy 保持 true，
  // terminate 完成后才 flushQueue —— 新任务此间只排队，绝不与旧线程并存，
  // 旧线程 inflight 的迟到结果按代次丢弃（修复超时竞态串扰）。
  const staleGen = ++workerGeneration;
  const hung = worker;
  worker = null;
  runningJobId = 0;
  if (!hung) {
    workerBusy = false;
    flushQueue();
    return;
  }
  // terminate 理论上可能永不 settle（原生线程卡死）：加 5s 看门狗兜底放行队列，
  // 二者谁先到都只放行一次；迟到的另一方因 released 标志跳过。
  let released = false;
  const releaseStale = (): void => {
    if (released) return;
    released = true;
    // 等待期间代次又变了（如 shutdown / 崩溃路径）：由新状态自行管理
    if (workerGeneration !== staleGen) return;
    workerBusy = false;
    flushQueue();
  };
  const guard = setTimeout(releaseStale, 5000);
  guard.unref?.();
  void hung
    .terminate()
    .catch(() => undefined)
    .then(() => {
      clearTimeout(guard);
      releaseStale();
    });
}

/**
 * 放弃等待指定作业（simulateBattleProRaced 交互超时用，B-05）：
 * 仍在排队 → 直接出队结 null；
 * 正在执行 → 只结 null 放弃等待，worker 继续算完（其结果因 inflight 已删而丢弃），
 *   随后照常 flushQueue；热 worker 与 22 MB 卡库保留，不 terminate；
 * 已结算 → 无操作。
 * 真正卡死的作业仍由 armJobTimeout 的 90 s 兜底线回收（runningJobId 仍是它时）。
 */
function expireJob(jobId: number): void {
  for (const [stream, job] of queued) {
    if (job.jobId !== jobId) continue;
    queued.delete(stream);
    jobStream.delete(jobId);
    job.resolve(null);
    return;
  }
  if (!inflight.has(jobId)) return;
  const resolve = inflight.get(jobId);
  inflight.delete(jobId);
  jobStream.delete(jobId);
  // 交互超时：用户已不等结果，让 worker 别把剩下的迭代跑完（B6）
  cancelWorkerJob(jobId);
  resolve?.(null);
}

/**
 * B6：通知 worker 放弃某个作业。只有**正在跑**的那个值得通知（排队中的由主进程出队），
 * 通知本身是尽力而为：worker 不在 / postMessage 抛错都只是白跑一轮，不影响正确性。
 */
function cancelWorkerJob(jobId: number): void {
  if (runningJobId !== jobId || !worker) return;
  try {
    worker.postMessage({ type: 'cancel', jobId });
  } catch {
    /* worker 正在回收：作业结果本就会被丢弃 */
  }
}

function armJobTimeout(jobId: number): void {
  const prev = jobTimers.get(jobId);
  if (prev) clearTimeout(prev);
  const t = setTimeout(() => {
    jobTimers.delete(jobId);
    // 作业已被结算 / 放弃等待后 worker 早已跑完：不得因过期计时器误杀热 worker
    if (runningJobId !== jobId) return;
    expireInflightJob(jobId);
  }, jobTimeoutMs);
  t.unref?.();
  jobTimers.set(jobId, t);
}

function dispatch(
  jobId: number,
  battleInfo: BgsBattleInfo,
  resolve: (r: SimResult | null) => void,
): void {
  try {
    const w = ensureWorker();
    workerBusy = true;
    runningJobId = jobId;
    inflight.set(jobId, resolve);
    armJobTimeout(jobId);
    w.postMessage({
      type: 'run',
      jobId,
      battleInfo,
      cachePath: getBgSimProCardsCachePath(),
    });
  } catch (e) {
    console.warn('[bgSimPro] dispatch failed', e);
    // inflight 已登记则 settleJob 负责 resolve；未登记（ensureWorker 抛错）才直接 resolve
    if (inflight.has(jobId)) settleJob(jobId, null);
    else {
      jobStream.delete(jobId);
      resolve(null);
    }
    runningJobId = 0;
    workerBusy = false;
  }
}

/** 提交作业内核：返回作业 id（供 raced 版按 id 作废）与结果 promise */
function submitBattle(
  stream: SimStream,
  mine: SimMinion[],
  opp: SimMinion[],
  ctx: SimProContext,
  iterations: number,
): { jobId: number; promise: Promise<SimResult | null> } | null {
  if (!proEnabled) return null;
  try {
    const jobId = ++nextJobId;
    activeJobByStream.set(stream, jobId);
    jobStream.set(jobId, stream);
    const battleInfo = buildBattleInfo(mine, opp, ctx, iterations);
    const promise = new Promise<SimResult | null>((resolve) => {
      if (workerBusy) {
        // 只顶掉同流排队中的旧任务；另一条流的排队任务保留（B-04）
        const prev = queued.get(stream);
        if (prev) {
          jobStream.delete(prev.jobId);
          prev.resolve(null);
        }
        // 同流的新任务意味着在跑的那个已无人要结果（B6）：让 worker 提前收工
        const running = runningJobId;
        if (running && jobStream.get(running) === stream) cancelWorkerJob(running);
        queued.set(stream, { jobId, battleInfo, resolve });
        return;
      }
      dispatch(jobId, battleInfo, resolve);
    });
    return { jobId, promise };
  } catch (e) {
    console.warn('[bgSimPro] simulateBattlePro', e);
    return null;
  }
}

/**
 * 官方引擎模拟。失败 / 超时 / 丢弃旧任务 → null；由调用方按模式决定：
 * Tracker Solo 回退 full basic，Duo 隐藏结果并 fail-closed。
 * 成功结果恒带 engine:'pro'。默认 2000 次；在 worker_threads 中执行。
 * 无交互超时：仅由 DEFAULT_JOB_TIMEOUT_MS 兜底（自动模拟路径）。
 */
export function simulateBattlePro(
  mine: SimMinion[],
  opp: SimMinion[],
  ctx: SimProContext = {},
  iterations: number = DEFAULT_ITERS,
): Promise<SimResult | null> {
  return submitBattle('auto', mine, opp, ctx, iterations)?.promise ?? Promise.resolve(null);
}

/**
 * 带交互超时的官方引擎模拟（IPC 手动重摆用，替代 main 侧裸 Promise.race）。
 * 走独立的 'interactive' 流，不作废自动模拟（B-04）。
 * 超时 → 返回 null 并放弃等待：排队中直接出队；执行中让 worker 算完后丢弃结果，
 * 不 terminate 热 worker（B-05）。
 */
export function simulateBattleProRaced(
  mine: SimMinion[],
  opp: SimMinion[],
  ctx: SimProContext = {},
  iterations: number = DEFAULT_ITERS,
  timeoutMs: number = BG_SIM_PRO_TIMEOUT_MS,
): Promise<SimResult | null> {
  const submitted = submitBattle('interactive', mine, opp, ctx, iterations);
  if (!submitted) return Promise.resolve(null);
  return new Promise((resolve) => {
    let done = false;
    const timer = setTimeout(
      () => {
        if (done) return;
        done = true;
        expireJob(submitted.jobId);
        resolve(null);
      },
      Math.max(1, timeoutMs | 0),
    );
    timer.unref?.();
    void submitted.promise.then((r) => {
      clearTimeout(timer);
      if (done) return;
      done = true;
      resolve(r);
    });
  });
}

/**
 * B6：进入战棋对局时预热 worker（起线程 + 后台加载 22 MB 卡库）并取回引擎卡表键集。
 * 不占 workerBusy、不排队：worker 侧 'warm' 在作业链之外立即回帧，随后把卡库加载挂进链里，
 * 因此预热与紧随其后的第一场战斗不会互相阻塞。pro 未启用时是空操作。
 */
export function prewarmBgSimPro(): void {
  // 不看 shuttingDown：那只表示上一次关停已发生，ensureWorker 会把它复位；
  // 重新进入战棋对局就该重新起线程。
  if (!proEnabled) return;
  try {
    ensureWorker().postMessage({ type: 'warm', cachePath: getBgSimProCardsCachePath() });
  } catch (e) {
    console.warn('[bgSimPro] prewarm failed', e);
  }
}

/**
 * 尝试在主进程预热卡牌缓存（可选；worker 内也会懒加载）。
 * 供测试探测离线可用性。
 */
export async function ensureBgSimProCards(): Promise<boolean> {
  const cachePath = getBgSimProCardsCachePath();
  try {
    if (fs.existsSync(cachePath)) {
      const raw = fs.readFileSync(cachePath, 'utf8');
      const parsed = JSON.parse(raw) as unknown[] | { cards?: unknown[] };
      const arr = Array.isArray(parsed) ? parsed : parsed.cards;
      if (Array.isArray(arr) && arr.length > 0) return true;
    }
  } catch {
    /* 继续网络拉取 */
  }
  try {
    const { AllCardsService } = await import('@firestone-hs/reference-data');
    const cards = new AllCardsService();
    await cards.initializeCardsDb();
    const all = cards.getCards();
    if (!all?.length) return false;
    // 原子写（内部会建目录）：防中途崩溃留下半截 JSON 毒化缓存
    writeFileAtomic(cachePath, JSON.stringify({ version: 1, fetchedAt: Date.now(), cards: all }));
    return true;
  } catch (e) {
    console.warn('[bgSimPro] ensureBgSimProCards failed', e);
    return false;
  }
}

/** 测试用：worker 池内部状态快照（不进业务逻辑/视图模型） */
export function debugBgSimProState(): {
  hasWorker: boolean;
  workerBusy: boolean;
  generation: number;
  inflight: number;
  queued: number;
} {
  return {
    hasWorker: !!worker,
    workerBusy,
    generation: workerGeneration,
    inflight: inflight.size,
    queued: queued.size,
  };
}

/** 测试结束后可关闭 worker，避免挂起 */
export async function shutdownBgSimPro(): Promise<void> {
  shuttingDown = true;
  activeJobByStream.clear();
  jobStream.clear();
  runningJobId = 0;
  workerGeneration++; // 使一切在途 worker 事件 / 迟到结果失效
  rejectAll(null);
  for (const t of jobTimers.values()) clearTimeout(t);
  jobTimers.clear();
  if (worker) {
    const w = worker;
    worker = null;
    await w.terminate();
  }
  workerBusy = false;
}
